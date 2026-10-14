use crate::deadlock::dead_squares::{UNREACHABLE, compute_distances_to};
use crate::heuristic::{Heuristic, SuccessorHeuristic};
use crate::level::LevelData;
use crate::state::State;
use crate::state::expand::Successor;
use bevyban_core::Pos;
use fixedbitset::FixedBitSet;

/// Cost of a box-goal pair the box can't reach. Larger than any sum of real
/// distances, so a matching that needs such a pair means a deadlock.
const NO_PATH: i64 = 1 << 40;

/// The cheapest assignment of every box to its own goal, where a pair costs
/// the box's push distance to that goal (ignoring other boxes).
///
/// Admissible: every solution puts each box on a distinct goal, which is one
/// of the assignments. Consistent: the best matching after a push, applied to
/// the state before it, differs only in the moved box's distance, by at most
/// one. If no assignment avoids unreachable pairs, the state is a deadlock even
/// when every box alone could reach some goal.
/// see: http://sokobano.de/wiki/index.php?title=Solver#Minimum_Matching_Lower_Bound
pub(crate) struct MinMatching {
    goals: usize,
    /// `distance[cell * goals + goal]`: pushes from `cell` onto `goal`.
    distance: Vec<u32>,
    /// Cells of the last expanded state's boxes, one per row. A row keeps its
    /// cell until that box moves, so the matching can be carried over.
    boxes: Vec<usize>,
    /// `row_of_cell[cell]`: the row of the box on `cell`, for cells in `boxes`.
    row_of_cell: Vec<usize>,
    /// The boxes of `boxes` as a set, to diff against the next expanded state.
    solved_boxes: FixedBitSet,
    /// Solved matching of the last expanded state: the state whose successors
    /// are being estimated, and the starting point for the next one.
    parent: Hungarian,
    /// Cells of the evaluated state's boxes, one per row.
    evaluated_boxes: Vec<usize>,
    /// Matching of the evaluated state or successor.
    work: Hungarian,
}

/// Cost of assigning `boxes[b]` to goal `g`.
fn pair_cost<'a>(
    distance: &'a [u32],
    goals: usize,
    boxes: &'a [usize],
) -> impl Fn(usize, usize) -> i64 + 'a {
    move |b, g| match distance[boxes[b] * goals + g] {
        UNREACHABLE => NO_PATH,
        d => i64::from(d),
    }
}

/// The estimate for a matching of total `cost`, `None` for a deadlock.
fn estimate(cost: i64) -> Option<u32> {
    (cost < NO_PATH).then_some(cost as u32)
}

impl Heuristic for MinMatching {
    type Successors<'a> = MatchingSuccessors<'a>;

    fn new(data: &LevelData) -> Self {
        let level = &data.level;
        let per_goal: Vec<Vec<u32>> = level
            .goals
            .ones()
            .map(|goal| compute_distances_to(level, goal))
            .collect();
        let goals = per_goal.len();

        let mut distance = vec![UNREACHABLE; data.size() * goals];
        for (goal, distances) in per_goal.iter().enumerate() {
            for (cell, &d) in distances.iter().enumerate() {
                distance[cell * goals + goal] = d;
            }
        }

        Self {
            goals,
            distance,
            boxes: Vec::new(),
            row_of_cell: vec![0; data.size()],
            // No boxes solved yet, so the first expansion solves from scratch.
            solved_boxes: FixedBitSet::with_capacity(data.size()),
            parent: Hungarian::default(),
            evaluated_boxes: Vec::new(),
            work: Hungarian::default(),
        }
    }

    fn evaluate(&mut self, state: &State) -> Option<u32> {
        self.evaluated_boxes.clear();
        self.evaluated_boxes.extend(state.boxes().ones());
        if self.evaluated_boxes.len() > self.goals {
            return None;
        }

        let boxes = &self.evaluated_boxes;
        let cost = pair_cost(&self.distance, self.goals, boxes);
        estimate(self.work.solve(boxes.len(), self.goals, cost))
    }

    fn successors(&mut self, parent: &State) -> MatchingSuccessors<'_> {
        let boxes = parent.boxes();
        let rows = boxes.count_ones(..);
        debug_assert!(rows <= self.goals);

        // A* mostly expands a child or sibling of the last expanded state, so
        // usually only one or two boxes moved since then.
        let moved = boxes.difference(&self.solved_boxes).count();
        let total = if rows == self.goals && 2 * moved <= rows {
            self.repair_parent(boxes)
        } else {
            self.solve_parent(boxes)
        };
        self.solved_boxes.clone_from(boxes);

        let h = estimate(total).expect("expanded states have an estimate");
        MatchingSuccessors { matching: self, h }
    }

    type Snapshot = MatchingSnapshot;

    fn save(&self, snapshot: &mut MatchingSnapshot) {
        snapshot.boxes.clone_from(&self.boxes);
        snapshot.solved_boxes.clone_from(&self.solved_boxes);
        snapshot.parent.copy_solution(&self.parent);
    }

    fn warm_start(&mut self, snapshot: &MatchingSnapshot) {
        self.boxes.clone_from(&snapshot.boxes);
        for (row, &cell) in self.boxes.iter().enumerate() {
            self.row_of_cell[cell] = row;
        }
        self.solved_boxes.clone_from(&snapshot.solved_boxes);
        self.parent.copy_solution(&snapshot.parent);
    }
}

impl MinMatching {
    /// The goal of each box in the matching of the last state `evaluate`
    /// found an estimate for, as `(box cell, goal column, pushes)`. Goal
    /// columns count the level's goals in cell order.
    pub(crate) fn assignment(&self) -> impl Iterator<Item = (usize, usize, u32)> + '_ {
        self.evaluated_boxes.iter().enumerate().map(|(row, &cell)| {
            let goal = self.work.col_of(row + 1) - 1;
            (cell, goal, self.distance[cell * self.goals + goal])
        })
    }
}

/// A solved parent matching (see `Heuristic::save`): its rows' box cells and
/// the Hungarian potentials and assignment.
#[derive(Default)]
pub(crate) struct MatchingSnapshot {
    boxes: Vec<usize>,
    solved_boxes: FixedBitSet,
    parent: Hungarian,
}

impl MinMatching {
    /// Solves the matching of `boxes` from scratch into `parent`.
    fn solve_parent(&mut self, boxes: &FixedBitSet) -> i64 {
        self.boxes.clear();
        self.boxes.extend(boxes.ones());
        for (row, &cell) in self.boxes.iter().enumerate() {
            self.row_of_cell[cell] = row;
        }

        let cost = pair_cost(&self.distance, self.goals, &self.boxes);
        self.parent.solve(self.boxes.len(), self.goals, cost)
    }

    /// Turns the matching in `parent` into the one for `boxes` by
    /// re-solving only the rows whose box moved, one at a time with
    /// [`Hungarian::reassign`]. Square problems only.
    fn repair_parent(&mut self, boxes: &FixedBitSet) -> i64 {
        // Each new cell takes the row of a cell that lost its box. Which one
        // doesn't matter, since that row is solved again.
        let gone = self.solved_boxes.difference(boxes);
        let arrived = boxes.difference(&self.solved_boxes);
        for (old, new) in gone.zip(arrived) {
            let row = self.row_of_cell[old];
            self.boxes[row] = new;
            self.row_of_cell[new] = row;

            let cost = pair_cost(&self.distance, self.goals, &self.boxes);
            self.parent.reassign(row + 1, self.goals, &cost);
        }

        let cost = pair_cost(&self.distance, self.goals, &self.boxes);
        self.parent.total(self.goals, &cost)
    }
}

/// A push only changes the costs of the moved box's row, so a successor's
/// matching is repaired from the parent's instead of solved from scratch.
pub(crate) struct MatchingSuccessors<'a> {
    matching: &'a mut MinMatching,
    /// The parent's estimate.
    h: u32,
}

impl SuccessorHeuristic for MatchingSuccessors<'_> {
    fn evaluate(&mut self, successor: &Successor) -> Option<u32> {
        let MinMatching {
            goals,
            distance,
            boxes,
            row_of_cell,
            parent,
            work,
            ..
        } = &mut *self.matching;
        let goals = *goals;

        let row = row_of_cell[successor.box_from.0];
        debug_assert_eq!(boxes[row], successor.box_from.0);

        // Consistency keeps the successor's estimate at h - k or more after k
        // pushes, and the parent's assignment reaches h - k when the box got k
        // pushes closer to its assigned goal.
        let pushes = u32::from(successor.pushes.get());
        let goal = parent.col_of(row + 1) - 1;
        let to_goal = |cell: Pos| distance[cell.0 * goals + goal];
        if to_goal(successor.box_from).checked_sub(pushes) == Some(to_goal(successor.box_to)) {
            return Some(self.h - pushes);
        }

        boxes[row] = successor.box_to.0;

        let total = {
            let cost = pair_cost(distance, goals, boxes);
            if boxes.len() == goals {
                work.copy_solution(parent);
                work.reassign(row + 1, goals, &cost);
                work.total(goals, &cost)
            } else {
                work.solve(boxes.len(), goals, cost)
            }
        };

        boxes[row] = successor.box_from.0;
        estimate(total)
    }
}

/// Minimum-cost assignment of `rows` to distinct columns (rows <= columns) with
/// the Hungarian algorithm in O(rows² · columns). Keeps its buffers between
/// calls.
/// see: https://cp-algorithms.com/graph/hungarian-algorithm.html
#[derive(Default)]
struct Hungarian {
    /// Row potentials, 1-based.
    u: Vec<i64>,
    /// Column potentials, 1-based; `v[0]` ends up as minus the total cost
    /// after `solve`.
    v: Vec<i64>,
    /// `row_of[col]`: the row assigned to `col`, 0 for none.
    row_of: Vec<usize>,
    /// Previous column on the alternating path, for augmenting.
    way: Vec<usize>,
    /// Smallest reduced cost into each column from the visited rows.
    min_to: Vec<i64>,
    visited: Vec<bool>,
}

/// Clears `buf` and fills it with `len` copies of `value`.
fn refill<T: Clone>(buf: &mut Vec<T>, len: usize, value: T) {
    buf.clear();
    buf.resize(len, value);
}

impl Hungarian {
    fn solve(&mut self, rows: usize, cols: usize, cost: impl Fn(usize, usize) -> i64) -> i64 {
        debug_assert!(rows <= cols);
        self.reset(rows, cols);

        for row in 1..=rows {
            self.augment(row, cols, &cost);
        }

        -self.v[0]
    }

    /// Clears the potentials and the assignment for a `rows` x `cols` problem.
    fn reset(&mut self, rows: usize, cols: usize) {
        refill(&mut self.u, rows + 1, 0);
        refill(&mut self.v, cols + 1, 0);
        refill(&mut self.row_of, cols + 1, 0);
        refill(&mut self.way, cols + 1, 0);
    }

    /// Copies the potentials and the assignment of `other`.
    fn copy_solution(&mut self, other: &Hungarian) {
        self.u.clone_from(&other.u);
        self.v.clone_from(&other.v);
        self.row_of.clone_from(&other.row_of);
        self.way.clone_from(&other.way);
    }

    /// Repairs an optimal matching after the costs of `row` (1-based)
    /// changed: unassigns the row and adds it again with one augmenting path,
    /// in O(rows · columns) instead of a full solve.
    ///
    /// Only for square problems: in a rectangular one, the freed column can
    /// stay unassigned with a negative potential, and the result is no longer
    /// guaranteed optimal.
    /// see: Mills-Tettey, Stentz, Dias, "The Dynamic Hungarian Algorithm for
    /// the Assignment Problem with Changing Costs", CMU-RI-TR-07-27, 2007
    fn reassign(&mut self, row: usize, cols: usize, cost: &impl Fn(usize, usize) -> i64) {
        debug_assert_eq!(self.u.len(), self.v.len(), "square problems only");
        let col = self.col_of(row);
        self.row_of[col] = 0;

        // The row's old potential may not fit its new costs, but the first
        // step of `augment` only looks at this row and shifts its potential to
        // its smallest reduced cost, which makes it feasible again.
        self.augment(row, cols, cost);
    }

    /// The column assigned to `row` (1-based), 1-based.
    fn col_of(&self, row: usize) -> usize {
        (1..self.row_of.len())
            .find(|&col| self.row_of[col] == row)
            .expect("every row is assigned")
    }

    /// Total cost of the current assignment.
    fn total(&self, cols: usize, cost: &impl Fn(usize, usize) -> i64) -> i64 {
        (1..=cols)
            .filter(|&col| self.row_of[col] != 0)
            .map(|col| cost(self.row_of[col] - 1, col - 1))
            .sum()
    }

    /// Assigns the unassigned `row` (1-based) along the shortest augmenting
    /// path in reduced costs to a free column, keeping the matching of the
    /// other rows optimal.
    #[inline]
    fn augment(&mut self, row: usize, cols: usize, cost: &impl Fn(usize, usize) -> i64) {
        self.row_of[0] = row;
        let mut col0 = 0;
        refill(&mut self.min_to, cols + 1, i64::MAX);
        refill(&mut self.visited, cols + 1, false);

        loop {
            self.visited[col0] = true;
            let row0 = self.row_of[col0];
            let mut delta = i64::MAX;
            let mut col1 = 0;

            for col in 1..=cols {
                if self.visited[col] {
                    continue;
                }
                let reduced = cost(row0 - 1, col - 1) - self.u[row0] - self.v[col];
                if reduced < self.min_to[col] {
                    self.min_to[col] = reduced;
                    self.way[col] = col0;
                }
                if self.min_to[col] < delta {
                    delta = self.min_to[col];
                    col1 = col;
                }
            }

            for col in 0..=cols {
                if self.visited[col] {
                    self.u[self.row_of[col]] += delta;
                    self.v[col] -= delta;
                } else {
                    self.min_to[col] -= delta;
                }
            }

            col0 = col1;
            if self.row_of[col0] == 0 {
                break;
            }
        }

        // Flip the assignments along the path back to the new row.
        while col0 != 0 {
            let prev = self.way[col0];
            self.row_of[col0] = self.row_of[prev];
            col0 = prev;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Hungarian, MatchingSnapshot, MinMatching, NO_PATH};
    use crate::heuristic::{Heuristic, SimpleLowerBound};
    use crate::level::LevelData;
    use crate::state::State;
    use crate::state::expand::Expander;
    use bevyban_core::{LevelIR, parse_sok};
    use std::collections::HashSet;
    use std::sync::Arc;

    /// Tries every assignment of rows to distinct columns.
    fn brute_force(rows: usize, cols: usize, cost: &[i64]) -> i64 {
        fn go(row: usize, rows: usize, cols: usize, cost: &[i64], used: &mut [bool]) -> i64 {
            if row == rows {
                return 0;
            }
            let mut best = i64::MAX;
            for col in 0..cols {
                if !used[col] {
                    used[col] = true;
                    best = best.min(cost[row * cols + col] + go(row + 1, rows, cols, cost, used));
                    used[col] = false;
                }
            }
            best
        }
        go(0, rows, cols, cost, &mut vec![false; cols])
    }

    #[test]
    fn hungarian_matches_brute_force() {
        // Small deterministic pseudo-random matrices (64-bit LCG).
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as i64 % 20
        };

        let mut hungarian = Hungarian::default();
        for _ in 0..200 {
            let cols = 1 + next() as usize % 6;
            let rows = 1 + next() as usize % cols;
            let cost: Vec<i64> = (0..rows * cols).map(|_| next()).collect();

            let got = hungarian.solve(rows, cols, |r, c| cost[r * cols + c]);
            assert_eq!(
                got,
                brute_force(rows, cols, &cost),
                "{rows}x{cols} {cost:?}"
            );
        }
    }

    #[test]
    fn reassign_matches_brute_force() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as i64
        };
        // Mostly small costs, sometimes a deadlock pair.
        let random_cost = |next: &mut dyn FnMut() -> i64| match next() % 10 {
            0 => NO_PATH,
            _ => next() % 20,
        };

        let mut hungarian = Hungarian::default();
        for _ in 0..500 {
            let n = 1 + next() as usize % 6;
            let mut cost: Vec<i64> = (0..n * n).map(|_| random_cost(&mut next)).collect();
            hungarian.solve(n, n, |r, c| cost[r * n + c]);

            // Change one row at a time, as a push changes one box.
            for _ in 0..4 {
                let row = next() as usize % n;
                for col in 0..n {
                    cost[row * n + col] = random_cost(&mut next);
                }
                let cost_fn = |r, c| cost[r * n + c];
                hungarian.reassign(row + 1, n, &cost_fn);

                let got = hungarian.total(n, &cost_fn);
                assert_eq!(got, brute_force(n, n, &cost), "{n}x{n} {cost:?}");
            }
        }
    }

    /// Up to `limit` solvable states of the level, in breadth-first order.
    fn reachable_states(level: &LevelIR, limit: usize) -> (Expander, Vec<State>) {
        let (level, start) = level.to_solver_level();
        let mut expander = Expander::new(Arc::new(LevelData::new(&level)));
        let mut fresh = MinMatching::new(expander.shared_data());

        let init = expander.initial_state(&start);
        let mut seen = HashSet::from([init.zobrist.0]);
        let mut states = vec![init];
        let mut next = 0;
        while next < states.len() && states.len() < limit {
            let mut parent = states[next].clone();
            next += 1;
            let mut successors = Vec::new();
            expander.expand(&mut parent, &mut successors);
            for successor in &successors {
                let mut child = parent.clone();
                successor.apply(&mut child, &expander.shared_data().zobrist);
                if fresh.evaluate(&child).is_some() && seen.insert(child.zobrist.0) {
                    states.push(child);
                }
            }
        }

        (expander, states)
    }

    #[test]
    fn repaired_parents_match_fresh() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;

        for file in ["Microban_155.xsb", "XSokoban_90.xsb"] {
            let path = format!("../bevyban-game/assets/levels/{file}");
            for level in parse_sok(&std::fs::read_to_string(path).unwrap()).unwrap() {
                let (expander, mut states) = reachable_states(&level, 300);
                let mut repaired = MinMatching::new(expander.shared_data());
                let mut fresh = MinMatching::new(expander.shared_data());

                // Breadth-first order moves few boxes between parents, a
                // shuffled order many, which takes the full-solve fallback.
                for shuffle in [false, true] {
                    if shuffle {
                        for i in (1..states.len()).rev() {
                            seed = seed
                                .wrapping_mul(6_364_136_223_846_793_005)
                                .wrapping_add(1_442_695_040_888_963_407);
                            states.swap(i, (seed >> 33) as usize % (i + 1));
                        }
                    }
                    for state in &states {
                        let expected = fresh.evaluate(state);
                        assert_eq!(Some(repaired.successors(state).h), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn warm_starts_from_any_snapshot_match_fresh() {
        for file in ["Microban_155.xsb", "XSokoban_90.xsb"] {
            let path = format!("../bevyban-game/assets/levels/{file}");
            for level in parse_sok(&std::fs::read_to_string(path).unwrap()).unwrap() {
                let (expander, states) = reachable_states(&level, 100);
                let mut saver = MinMatching::new(expander.shared_data());
                let mut warm = MinMatching::new(expander.shared_data());
                let mut fresh = MinMatching::new(expander.shared_data());
                let mut snapshot = MatchingSnapshot::default();

                for (i, state) in states.iter().enumerate() {
                    // Start from a state near this one (the one before it in
                    // breadth-first order) or far from it (the first).
                    let from = &states[if i % 2 == 0 { i.saturating_sub(1) } else { 0 }];
                    let _ = saver.successors(from);
                    saver.save(&mut snapshot);

                    warm.warm_start(&snapshot);
                    assert_eq!(Some(warm.successors(state).h), fresh.evaluate(state));
                }
            }
        }
    }

    fn evaluate<H: Heuristic>(xsb: &str) -> Option<u32> {
        let levels = parse_sok(xsb).unwrap();
        let (level, start) = levels[0].to_solver_level();
        let data = LevelData::new(&level);
        let state = State::from_movestate(&start, &data.zobrist, start.player);
        H::new(&data).evaluate(&state)
    }

    #[test]
    fn boxes_must_use_distinct_goals() {
        // Both boxes are nearest to the left goal, but one has to take the
        // right one.
        let level = "\
##########
#.$$    .#
#   @    #
##########
";
        assert_eq!(evaluate::<SimpleLowerBound>(level), Some(1 + 2));
        assert_eq!(evaluate::<MinMatching>(level), Some(1 + 5));
    }

    #[test]
    fn unmatchable_boxes_are_a_deadlock() {
        // Each box can reach a goal on its own, but only the top goal is
        // reachable from either of them.
        let level = "\
######
#.$$ #
#  @ #
#### #
#.   #
######
";
        assert!(evaluate::<SimpleLowerBound>(level).is_some());
        assert_eq!(evaluate::<MinMatching>(level), None);
    }
}
