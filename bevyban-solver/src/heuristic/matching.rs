use crate::deadlock::dead_squares::{UNREACHABLE, compute_distances_to};
use crate::heuristic::Heuristic;
use crate::level::LevelData;
use crate::state::State;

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
    /// Cells of the evaluated state's boxes, reused between calls.
    boxes: Vec<usize>,
    hungarian: Hungarian,
}

impl Heuristic for MinMatching {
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
            hungarian: Hungarian::default(),
        }
    }

    fn evaluate(&mut self, state: &State) -> Option<u32> {
        self.boxes.clear();
        self.boxes.extend(state.boxes().ones());
        if self.boxes.len() > self.goals {
            return None;
        }

        let (goals, distance, boxes) = (self.goals, &self.distance, &self.boxes);
        let cost = self.hungarian.solve(boxes.len(), goals, |b, g| {
            match distance[boxes[b] * goals + g] {
                UNREACHABLE => NO_PATH,
                d => i64::from(d),
            }
        });

        (cost < NO_PATH).then_some(cost as u32)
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
    /// Column potentials, 1-based; `v[0]` ends up as minus the total cost.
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

        // Add rows one by one.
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
    use super::{Hungarian, MinMatching};
    use crate::heuristic::{Heuristic, SimpleLowerBound};
    use crate::level::LevelData;
    use crate::state::State;
    use bevyban_core::parse_sok;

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
