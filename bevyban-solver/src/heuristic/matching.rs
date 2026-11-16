use crate::deadlock::dead_squares::{UNREACHABLE, compute_distances_with_walls};
use crate::heuristic::linear_conflicts::improving_pushes;
use crate::heuristic::{Heuristic, SuccessorHeuristic};
use crate::level::LevelData;
use crate::state::State;
use crate::state::expand::Successor;
use bevyban_core::{Pos, StaticLevel};
use fixedbitset::FixedBitSet;
use std::sync::Arc;

/// Cost of a box-goal pair the box can't reach. Larger than any sum of real
/// distances, so a matching that needs such a pair means a deadlock.
const NO_PATH: i64 = 1 << 40;

/// Where `MinMatching` gets its push distances from: one table for the whole
/// search, or one per state class, such as the boxes frozen on goals.
pub(crate) trait GoalDistances {
    /// Which table a state uses. States with equal keys share a table.
    type Key: Default + Clone + PartialEq + Send + Sync;

    fn new(data: &Arc<LevelData>) -> Self;

    /// Sets `key` to the key of a state with `boxes`.
    fn key(&mut self, boxes: &FixedBitSet, key: &mut Self::Key);

    /// The table for `key`.
    fn table(&mut self, key: &Self::Key) -> Arc<GoalTable>;

    /// Remembers the boxes and key of the parent whose successors come next.
    fn set_parent(&mut self, boxes: &FixedBitSet, key: &Self::Key);

    /// Whether moving the parent's box from `from` to `to` changes the key,
    /// and if so, sets `key` to the successor's key. A successor's table never
    /// has smaller distances than its parent's.
    fn successor_key(&mut self, from: Pos, to: Pos, key: &mut Self::Key) -> bool;

    /// Whether every distance in the table of `key` is at least the one in
    /// the table of `of`.
    fn dominates(key: &Self::Key, of: &Self::Key) -> bool;
}

/// The distances with only walls in the way, the same for every state.
pub(crate) struct StaticDistances(Arc<GoalTable>);

impl GoalDistances for StaticDistances {
    type Key = ();

    fn new(data: &Arc<LevelData>) -> Self {
        let no_frozen = FixedBitSet::with_capacity(data.size());
        Self(Arc::new(GoalTable::new(&data.level, no_frozen)))
    }

    #[inline]
    fn key(&mut self, _: &FixedBitSet, _: &mut ()) {}

    fn table(&mut self, _: &()) -> Arc<GoalTable> {
        Arc::clone(&self.0)
    }

    #[inline]
    fn set_parent(&mut self, _: &FixedBitSet, _: &()) {}

    #[inline]
    fn successor_key(&mut self, _: Pos, _: Pos, _: &mut ()) -> bool {
        false
    }

    fn dominates(_: &(), _: &()) -> bool {
        true
    }
}

/// The cheapest assignment of every box to its own goal, where a pair costs
/// the box's push distance to that goal (ignoring other boxes), as `D` gives
/// it.
///
/// Admissible: every solution puts each box on a distinct goal, which is one
/// of the assignments. Consistent: the best matching after a push, applied to
/// the state before it, differs only in the moved box's distance, by at most
/// one. If no assignment avoids unreachable pairs, the state is a deadlock even
/// when every box alone could reach some goal.
/// see: http://sokobano.de/wiki/index.php?title=Solver#Minimum_Matching_Lower_Bound
pub(crate) struct MinMatching<D: GoalDistances = StaticDistances> {
    goals: usize,
    distances: D,
    /// The table of the states with key `key`, which includes the last
    /// expanded state.
    table: Arc<GoalTable>,
    key: D::Key,
    /// Cells of the last expanded state's boxes, one per row. A row keeps its
    /// cell until that box moves, so the matching can be carried over.
    boxes: Vec<Pos>,
    /// `row_of_cell[cell]`: the row of the box on `cell`, for cells in `boxes`.
    row_of_cell: Vec<usize>,
    /// The boxes of `boxes` as a set, to diff against the next expanded state.
    solved_boxes: FixedBitSet,
    /// Solved matching of the last expanded state: the state whose successors
    /// are being estimated, and the starting point for the next one.
    parent: Hungarian,
    /// Cells of the evaluated state's boxes, one per row.
    evaluated_boxes: Vec<Pos>,
    /// Key of the evaluated state or successor.
    evaluated_key: D::Key,
    /// Table of the state `evaluate` last found an estimate for.
    evaluated_table: Arc<GoalTable>,
    /// Table of the last successor estimated, if not the parent's.
    successor_table: Option<Arc<GoalTable>>,
    /// Rows (1-based) whose box moved, for `repair_parent`.
    moved_rows: Vec<usize>,
    /// Matching of the evaluated state or successor.
    work: Hungarian,
}

/// What the heuristics know about the boxes' ways to the goals, with the
/// boxes on `frozen`, all on goals, as walls: they can never be pushed again.
pub(crate) struct GoalTable {
    pub(crate) frozen: FixedBitSet,
    /// `distance[cell * goals + goal]`: pushes from `cell` onto `goal`, with
    /// goals counted in cell order. A frozen box can only be matched with its
    /// own goal, at no cost, and no other box can reach a frozen goal.
    pub(crate) distance: Box<[u32]>,
    /// See `improving_pushes`.
    pub(crate) improving: Box<[u8]>,
}

impl GoalTable {
    pub(crate) fn new(level: &StaticLevel, frozen: FixedBitSet) -> Self {
        let goals = level.goals.count_ones(..);
        let size = level.width * level.height;
        let mut walls = level.walls.clone();
        walls.union_with(&frozen);

        let mut distance = vec![UNREACHABLE; size * goals];
        for (goal, cell) in level.goals.ones().enumerate() {
            if frozen.contains(cell) {
                distance[cell * goals + goal] = 0;
                continue;
            }
            let distances = compute_distances_with_walls(level, &walls, Pos(cell));
            for (cell, &d) in distances.iter().enumerate() {
                distance[cell * goals + goal] = d;
            }
        }

        Self {
            improving: improving_pushes(level, &walls, &distance),
            distance: distance.into(),
            frozen,
        }
    }

    /// Table entries, to account for its memory.
    pub(crate) fn len(&self) -> usize {
        self.distance.len() + self.improving.len()
    }
}

/// Cost of assigning `boxes[b]` to goal `g`.
fn pair_cost<'a>(
    distance: &'a [u32],
    goals: usize,
    boxes: &'a [Pos],
) -> impl Fn(usize, usize) -> i64 + 'a {
    move |b, g| match distance[boxes[b].0 * goals + g] {
        UNREACHABLE => NO_PATH,
        d => i64::from(d),
    }
}

/// The estimate for a matching of total `cost`, `None` for a deadlock.
fn estimate(cost: i64) -> Option<u32> {
    (cost < NO_PATH).then_some(cost as u32)
}

impl<D: GoalDistances> Heuristic for MinMatching<D> {
    type Successors<'a>
        = MatchingSuccessors<'a, D>
    where
        D: 'a;

    fn new(data: &Arc<LevelData>) -> Self {
        let mut distances = D::new(data);
        let key = D::Key::default();
        let table = distances.table(&key);

        Self {
            goals: data.level.goals.count_ones(..),
            distances,
            evaluated_table: Arc::clone(&table),
            table,
            key,
            boxes: Vec::new(),
            row_of_cell: vec![0; data.size()],
            // No boxes solved yet, so the first expansion solves from scratch.
            solved_boxes: FixedBitSet::with_capacity(data.size()),
            parent: Hungarian::default(),
            evaluated_boxes: Vec::new(),
            evaluated_key: D::Key::default(),
            successor_table: None,
            moved_rows: Vec::new(),
            work: Hungarian::default(),
        }
    }

    fn evaluate(&mut self, state: &State) -> Option<u32> {
        self.evaluated_boxes.clear();
        self.evaluated_boxes.extend(state.boxes().ones().map(Pos));
        if self.evaluated_boxes.len() > self.goals {
            return None;
        }

        self.distances.key(state.boxes(), &mut self.evaluated_key);
        self.evaluated_table = if self.evaluated_key == self.key {
            Arc::clone(&self.table)
        } else {
            self.distances.table(&self.evaluated_key)
        };

        let boxes = &self.evaluated_boxes;
        let cost = pair_cost(&self.evaluated_table.distance, self.goals, boxes);
        estimate(self.work.solve(boxes.len(), self.goals, cost))
    }

    fn successors(&mut self, parent: &State) -> MatchingSuccessors<'_, D> {
        let boxes = parent.boxes();
        let rows = boxes.count_ones(..);
        debug_assert!(rows <= self.goals);

        // The matching can only be carried over to a table whose costs are
        // the same or higher.
        self.distances.key(boxes, &mut self.evaluated_key);
        let same_table = self.evaluated_key == self.key;
        let raised = !same_table && D::dominates(&self.evaluated_key, &self.key);
        if !same_table {
            self.key.clone_from(&self.evaluated_key);
            self.table = self.distances.table(&self.key);
        }
        self.distances.set_parent(boxes, &self.key);

        // A* mostly expands a child or sibling of the last expanded state, so
        // usually only one or two boxes moved since then.
        let moved = boxes.difference(&self.solved_boxes).count();
        let total = if (same_table || raised) && rows == self.goals && 2 * moved <= rows {
            self.repair_parent(boxes, raised)
        } else {
            self.solve_parent(boxes)
        };
        self.solved_boxes.clone_from(boxes);

        let h = estimate(total).expect("expanded states have an estimate");
        MatchingSuccessors { matching: self, h }
    }

    type Snapshot = MatchingSnapshot<D::Key>;

    fn save(&self, snapshot: &mut MatchingSnapshot<D::Key>) {
        snapshot.boxes.clone_from(&self.boxes);
        snapshot.solved_boxes.clone_from(&self.solved_boxes);
        snapshot.parent.copy_solution(&self.parent);
        snapshot.key.clone_from(&self.key);
    }

    fn warm_start(&mut self, snapshot: &MatchingSnapshot<D::Key>) {
        self.boxes.clone_from(&snapshot.boxes);
        for (row, &cell) in self.boxes.iter().enumerate() {
            self.row_of_cell[cell.0] = row;
        }
        self.solved_boxes.clone_from(&snapshot.solved_boxes);
        self.parent.copy_solution(&snapshot.parent);
        if snapshot.key != self.key {
            self.key.clone_from(&snapshot.key);
            self.table = self.distances.table(&self.key);
        }
    }
}

impl<D: GoalDistances> MinMatching<D> {
    /// The table of the state `evaluate` last found an estimate for.
    pub(crate) fn evaluated_table(&self) -> &Arc<GoalTable> {
        &self.evaluated_table
    }
}

impl MinMatching {
    /// The goal of each box in the matching of the last state `evaluate`
    /// found an estimate for, as `(box cell, goal column, pushes)`. Goal
    /// columns count the level's goals in cell order.
    pub(crate) fn assignment(&self) -> impl Iterator<Item = (Pos, usize, u32)> + '_ {
        self.evaluated_boxes.iter().enumerate().map(|(row, &cell)| {
            let goal = self.work.col_of(row + 1) - 1;
            (
                cell,
                goal,
                self.evaluated_table.distance[cell.0 * self.goals + goal],
            )
        })
    }
}

/// A solved parent matching (see `Heuristic::save`): its rows' box cells, the
/// Hungarian potentials and assignment, and the key of the table it used.
#[derive(Default)]
pub(crate) struct MatchingSnapshot<K = ()> {
    boxes: Vec<Pos>,
    solved_boxes: FixedBitSet,
    parent: Hungarian,
    key: K,
}

impl<D: GoalDistances> MinMatching<D> {
    /// Solves the matching of `boxes` from scratch into `parent`.
    fn solve_parent(&mut self, boxes: &FixedBitSet) -> i64 {
        self.boxes.clear();
        self.boxes.extend(boxes.ones().map(Pos));
        for (row, &cell) in self.boxes.iter().enumerate() {
            self.row_of_cell[cell.0] = row;
        }

        let cost = pair_cost(&self.table.distance, self.goals, &self.boxes);
        self.parent.solve(self.boxes.len(), self.goals, cost)
    }

    /// Turns the matching in `parent` into the one for `boxes` by
    /// re-solving only the rows whose box moved, one at a time with
    /// [`Hungarian::reassign`]. If the table was `raised` since `parent` was
    /// solved, also the rows whose assigned pair got more expensive, with
    /// [`Hungarian::reassign_raised`]. Square problems only.
    fn repair_parent(&mut self, boxes: &FixedBitSet, raised: bool) -> i64 {
        // Each new cell takes the row of a cell that lost its box. Which one
        // doesn't matter, since that row is solved again.
        let gone = self.solved_boxes.difference(boxes);
        let arrived = boxes.difference(&self.solved_boxes);
        self.moved_rows.clear();
        for (old, new) in gone.zip(arrived) {
            let row = self.row_of_cell[old];
            self.boxes[row] = Pos(new);
            self.row_of_cell[new] = row;

            if raised {
                self.moved_rows.push(row + 1);
            } else {
                let cost = pair_cost(&self.table.distance, self.goals, &self.boxes);
                self.parent.reassign(row + 1, self.goals, &cost);
            }
        }

        let cost = pair_cost(&self.table.distance, self.goals, &self.boxes);
        if raised {
            self.parent
                .reassign_raised(&self.moved_rows, self.goals, &cost);
        }
        self.parent.total(self.goals, &cost)
    }
}

/// A push only changes the costs of the moved box's row, so a successor's
/// matching is repaired from the parent's instead of solved from scratch,
/// unless the successor uses another table.
pub(crate) struct MatchingSuccessors<'a, D: GoalDistances = StaticDistances> {
    matching: &'a mut MinMatching<D>,
    /// The parent's estimate.
    h: u32,
}

impl<D: GoalDistances> MatchingSuccessors<'_, D> {
    /// The parent's table.
    pub(crate) fn table(&self) -> &Arc<GoalTable> {
        &self.matching.table
    }

    /// The table of the successor `evaluate` was last called for, if it isn't
    /// the parent's.
    pub(crate) fn successor_table(&self) -> Option<&Arc<GoalTable>> {
        self.matching.successor_table.as_ref()
    }
}

impl<D: GoalDistances> SuccessorHeuristic for MatchingSuccessors<'_, D> {
    fn evaluate(&mut self, successor: &Successor) -> Option<u32> {
        let MinMatching {
            goals,
            distances,
            table,
            boxes,
            row_of_cell,
            parent,
            evaluated_key,
            successor_table,
            work,
            ..
        } = &mut *self.matching;
        let goals = *goals;
        let distance = &table.distance;
        *successor_table = None;

        let row = row_of_cell[successor.box_from.0];
        debug_assert_eq!(boxes[row], successor.box_from);

        if distances.successor_key(successor.box_from, successor.box_to, evaluated_key) {
            let table = successor_table.insert(distances.table(evaluated_key));
            boxes[row] = successor.box_to;
            let total = {
                let cost = pair_cost(&table.distance, goals, boxes);
                if boxes.len() == goals {
                    work.copy_solution(parent);
                    work.reassign_raised(&[row + 1], goals, &cost);
                    work.total(goals, &cost)
                } else {
                    work.solve(boxes.len(), goals, cost)
                }
            };
            boxes[row] = successor.box_from;
            return estimate(total);
        }

        // Consistency keeps the successor's estimate at h - k or more after k
        // pushes, and the parent's assignment reaches h - k when the box got k
        // pushes closer to its assigned goal.
        let pushes = u32::from(successor.pushes.get());
        let goal = parent.col_of(row + 1) - 1;
        let to_goal = |cell: Pos| distance[cell.0 * goals + goal];
        if to_goal(successor.box_from).checked_sub(pushes) == Some(to_goal(successor.box_to)) {
            return Some(self.h - pushes);
        }

        boxes[row] = successor.box_to;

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

        boxes[row] = successor.box_from;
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
    /// Rows to add again in `reassign_raised`.
    pending: Vec<usize>,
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

    /// Like `reassign` for each of `rows` (1-based), but the other rows' costs
    /// may have changed too, as long as none went down: the potentials then
    /// stay feasible, and only rows whose assigned pair got more expensive
    /// lose their optimality. Those are unassigned along with `rows` and
    /// added again one by one. Square problems only.
    fn reassign_raised(
        &mut self,
        rows: &[usize],
        cols: usize,
        cost: &impl Fn(usize, usize) -> i64,
    ) {
        debug_assert_eq!(self.u.len(), self.v.len(), "square problems only");
        self.pending.clear();
        for col in 1..=cols {
            let r = self.row_of[col];
            if rows.contains(&r) || cost(r - 1, col - 1) != self.u[r] + self.v[col] {
                self.row_of[col] = 0;
                self.pending.push(r);
            }
        }

        // An unassigned row isn't on any alternating path, so each row's
        // stale potential only matters, and is fixed, when it is added.
        for i in 0..self.pending.len() {
            self.augment(self.pending[i], cols, cost);
        }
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
    use super::{
        GoalDistances, Hungarian, MatchingSnapshot, MinMatching, NO_PATH, StaticDistances,
    };
    use crate::heuristic::frozen::FrozenGoals;
    use crate::heuristic::{Heuristic, SimpleLowerBound};
    use crate::level::LevelData;
    use crate::state::State;
    use crate::state::expand::Expander;
    use crate::test_helper::{Lcg, level, pack};
    use bevyban_core::LevelIR;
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
        // Small deterministic pseudo-random matrices.
        let mut rng = Lcg(0x2545_f491_4f6c_dd1d);
        let mut next = || rng.next() as i64 % 20;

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
        let mut rng = Lcg(0x9e37_79b9_7f4a_7c15);
        let mut next = || rng.next() as i64;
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

    #[test]
    fn reassign_raised_matches_brute_force() {
        let mut rng = Lcg(0x5851_f42d_4c95_7f2d);
        let mut next = || rng.next() as i64;

        let mut hungarian = Hungarian::default();
        for _ in 0..2000 {
            let n = 1 + next() as usize % 6;
            let mut cost: Vec<i64> = (0..n * n).map(|_| next() % 20).collect();
            hungarian.solve(n, n, |r, c| cost[r * n + c]);

            // One row changes freely, as the pushed box; other costs only go
            // up, sometimes to unreachable, as boxes freeze.
            let row = next() as usize % n;
            for r in 0..n {
                for c in 0..n {
                    let i = r * n + c;
                    if r == row {
                        cost[i] = next() % 20;
                    } else if next() % 3 == 0 {
                        cost[i] = if next() % 4 == 0 {
                            NO_PATH
                        } else {
                            cost[i] + next() % 6
                        };
                    }
                }
            }
            let cost_fn = |r, c| cost[r * n + c];
            hungarian.reassign_raised(&[row + 1], n, &cost_fn);

            let got = hungarian.total(n, &cost_fn);
            assert_eq!(got, brute_force(n, n, &cost), "{n}x{n} {cost:?}");
        }
    }

    /// Up to `limit` solvable states of the level, in breadth-first order.
    fn reachable_states(level: &LevelIR, limit: usize) -> (Expander, Vec<State>) {
        let (level, start) = level.to_level();
        let mut expander = Expander::new(Arc::new(LevelData::new(&level)));
        let mut fresh = <MinMatching>::new(expander.shared_data());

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
        assert_repaired_parents_match_fresh::<StaticDistances>();
        assert_repaired_parents_match_fresh::<FrozenGoals>();
    }

    fn assert_repaired_parents_match_fresh<D: GoalDistances>() {
        let mut rng = Lcg(0x2545_f491_4f6c_dd1d);

        for file in ["Microban_155.xsb", "XSokoban_90.xsb"] {
            for level in pack(file) {
                let (expander, mut states) = reachable_states(&level, 300);
                let mut repaired = MinMatching::<D>::new(expander.shared_data());
                let mut fresh = MinMatching::<D>::new(expander.shared_data());

                // Breadth-first order moves few boxes between parents, a
                // shuffled order many, which takes the full-solve fallback.
                for shuffle in [false, true] {
                    if shuffle {
                        for i in (1..states.len()).rev() {
                            states.swap(i, rng.next() as usize % (i + 1));
                        }
                    }
                    for state in &states {
                        // Frozen boxes as walls can make a state a deadlock.
                        let Some(expected) = fresh.evaluate(state) else {
                            continue;
                        };
                        assert_eq!(repaired.successors(state).h, expected);
                    }
                }
            }
        }
    }

    #[test]
    fn warm_starts_from_any_snapshot_match_fresh() {
        assert_warm_starts_match_fresh::<StaticDistances>(100);
        // Deeper, so that boxes freeze on goals and snapshots switch tables.
        assert_warm_starts_match_fresh::<FrozenGoals>(1000);
    }

    fn assert_warm_starts_match_fresh<D: GoalDistances>(limit: usize) {
        for file in ["Microban_155.xsb", "XSokoban_90.xsb"] {
            for level in pack(file) {
                let (expander, states) = reachable_states(&level, limit);
                let mut saver = MinMatching::<D>::new(expander.shared_data());
                let mut warm = MinMatching::<D>::new(expander.shared_data());
                let mut fresh = MinMatching::<D>::new(expander.shared_data());
                let mut snapshot = MatchingSnapshot::default();

                let solvable: Vec<&State> = states
                    .iter()
                    .filter(|state| fresh.evaluate(state).is_some())
                    .collect();
                for (i, state) in solvable.iter().enumerate() {
                    // Start from a state near this one (the one before it in
                    // breadth-first order) or far from it (the first).
                    let from = solvable[if i % 2 == 0 { i.saturating_sub(1) } else { 0 }];
                    let _ = saver.successors(from);
                    saver.save(&mut snapshot);

                    warm.warm_start(&snapshot);
                    assert_eq!(Some(warm.successors(state).h), fresh.evaluate(state));
                }
            }
        }
    }

    fn evaluate<H: Heuristic>(xsb: &str) -> Option<u32> {
        let (level, start) = level(xsb);
        let data = Arc::new(LevelData::new(&level));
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
