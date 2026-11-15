use crate::deadlock::dead_squares::compute_distances_to;
use bevyban_core::{Direction, Pos, StaticLevel};
use fixedbitset::FixedBitSet;

/// Push directions along one axis, as bits of `Direction::index`.
const HORIZONTAL: u8 = 1 << Direction::Left.index() | 1 << Direction::Right.index();
const VERTICAL: u8 = 1 << Direction::Up.index() | 1 << Direction::Down.index();

/// Finds pairs of neighbouring boxes that block each other's every push
/// towards a goal, each of which costs at least 2 pushes more than the boxes'
/// goal distances say.
///
/// A pair is two boxes side by side along one axis, at least one of them off
/// a goal, where neither box can get closer to any goal by a push across that
/// axis. The pushes along the axis need the partner's cell, either to move
/// into or to stand on, so neither box can get closer to a goal while the
/// other one stays. Only walls and the partner count: a push blocked by a
/// third box or out of the player's reach is assumed possible.
///
/// Admissible on top of a goal distance sum such as `MinMatching`: whichever
/// box of a pair moves first does so while the partner still blocks it, so
/// that push brings it closer to no goal, and by grid parity it then needs at
/// least 2 more pushes than its distance to its final goal. Pairs that share
/// no box add up, so the penalty is 2 per pair of a maximum set of disjoint
/// pairs (three boxes in a row are one pair, not two).
///
/// Consistent together with the matching: a push of a box outside the chosen
/// pairs drops the matching by at most 1 and destroys no pair, since a pair
/// depends only on its own two boxes. A push of a box in a chosen pair brings
/// it closer to no goal, which raises the matching by at least 1 while the
/// penalty drops by at most 2.
/// see: http://sokobano.de/wiki/index.php?title=Solver#Linear_Conflicts
pub(crate) struct LinearConflicts {
    /// Per cell, a bit per `Direction::index`: pushing a box from the cell in
    /// that direction is possible without walls in the way and brings it
    /// closer to some goal.
    improving: Vec<u8>,
    /// Pairs of the evaluated state, the cell with even `x + y` first.
    pairs: Vec<(Pos, Pos)>,
    matching: PairMatching,
}

#[cfg_attr(not(test), expect(dead_code, reason = "wired into A* next"))]
impl LinearConflicts {
    pub(crate) fn new(level: &StaticLevel) -> Self {
        let size = level.width * level.height;
        let mut improving = vec![0; size];

        for goal in level.goals.ones() {
            let distance = compute_distances_to(level, Pos(goal));
            for cell in (0..size).map(Pos) {
                for dir in Direction::DIRS {
                    let (Some(to), Some(player)) =
                        (level.neighbour(cell, dir), level.neighbour(cell, -dir))
                    else {
                        continue;
                    };
                    let free = |cell: Pos| !level.walls.contains(cell.0);
                    if free(cell) && free(to) && free(player) && distance[to.0] < distance[cell.0] {
                        improving[cell.0] |= 1 << dir.index();
                    }
                }
            }
        }

        Self {
            improving,
            pairs: Vec::new(),
            matching: PairMatching::default(),
        }
    }

    /// Extra pushes `boxes` need on top of their distances to their goals:
    /// 2 per pair of a maximum set of disjoint pairs.
    pub(crate) fn penalty(&mut self, level: &StaticLevel, boxes: &FixedBitSet) -> u32 {
        self.pairs.clear();
        for cell in boxes.ones().map(Pos) {
            for (dir, axis) in [(Direction::Right, HORIZONTAL), (Direction::Down, VERTICAL)] {
                let Some(partner) = level.neighbour(cell, dir) else {
                    continue;
                };
                if boxes.contains(partner.0) && self.is_pair(level, cell, partner, axis) {
                    let (x, y) = level.xy(cell);
                    let pair = if (x + y) % 2 == 0 {
                        (cell, partner)
                    } else {
                        (partner, cell)
                    };
                    self.pairs.push(pair);
                }
            }
        }

        let disjoint = match self.pairs.len() {
            0 | 1 => self.pairs.len(),
            _ => self.matching.max_disjoint(&self.pairs),
        };
        2 * disjoint as u32
    }

    /// Whether the boxes on the neighbouring cells `a` and `b`, which lie
    /// along `axis`, are a pair.
    fn is_pair(&self, level: &StaticLevel, a: Pos, b: Pos, axis: u8) -> bool {
        let across = !axis;
        self.improving[a.0] & across == 0
            && self.improving[b.0] & across == 0
            && !(level.goals.contains(a.0) && level.goals.contains(b.0))
    }
}

/// Maximum matching in the bipartite graph of pairs, with Kuhn's augmenting
/// paths. Neighbouring cells differ in the parity of `x + y`, which splits the
/// boxes into the two sides. Keeps its buffers between calls.
/// see: https://cp-algorithms.com/graph/kuhn_maximum_bipartite_matching.html
#[derive(Default)]
struct PairMatching {
    /// Distinct cells on each side.
    left: Vec<Pos>,
    right: Vec<Pos>,
    /// The pairs as indices into `left` and `right`.
    edges: Vec<(usize, usize)>,
    /// `left_of[r]`: the left cell matched to right cell `r`.
    left_of: Vec<Option<usize>>,
    visited: Vec<bool>,
}

impl PairMatching {
    /// The most pairs of `pairs` that share no cell. Each pair holds its left
    /// side first.
    fn max_disjoint(&mut self, pairs: &[(Pos, Pos)]) -> usize {
        fn index_of(cells: &mut Vec<Pos>, cell: Pos) -> usize {
            cells.iter().position(|&c| c == cell).unwrap_or_else(|| {
                cells.push(cell);
                cells.len() - 1
            })
        }

        self.left.clear();
        self.right.clear();
        self.edges.clear();
        for &(l, r) in pairs {
            let edge = (index_of(&mut self.left, l), index_of(&mut self.right, r));
            self.edges.push(edge);
        }

        self.left_of.clear();
        self.left_of.resize(self.right.len(), None);
        let mut matched = 0;
        for l in 0..self.left.len() {
            self.visited.clear();
            self.visited.resize(self.right.len(), false);
            if self.augment(l) {
                matched += 1;
            }
        }
        matched
    }

    /// Looks for an augmenting path from the unmatched left cell `l`, and
    /// flips it if found.
    fn augment(&mut self, l: usize) -> bool {
        for i in 0..self.edges.len() {
            let (from, r) = self.edges[i];
            if from != l || self.visited[r] {
                continue;
            }
            self.visited[r] = true;
            if self.left_of[r].is_none_or(|other| self.augment(other)) {
                self.left_of[r] = Some(l);
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{LinearConflicts, PairMatching};
    use crate::heuristic::{Heuristic, MinMatching};
    use crate::level::LevelData;
    use crate::limits::SearchLimits;
    use crate::progress::NoopReporter;
    use crate::solver::SolverConfig;
    use crate::solver::bfs::BfsConfig;
    use crate::state::State;
    use crate::state::expand::Expander;
    use crate::test_helper::{level, pack};
    use crate::validate::validate_solution;
    use bevyban_core::Pos;
    use std::collections::{HashSet, VecDeque};
    use std::sync::Arc;

    /// The matching estimate, the penalty, and the fewest pushes found by BFS.
    fn penalty_and_optimum(xsb: &str) -> (u32, u32, u64) {
        let (level, start) = level(xsb);
        let data = LevelData::new(&level);
        let state = State::from_movestate(&start, &data.zobrist, start.player);
        let matching = MinMatching::new(&data).evaluate(&state).unwrap();
        let penalty = LinearConflicts::new(&level).penalty(&level, state.boxes());

        let mut solver = SolverConfig::Bfs(BfsConfig::new(&level)).create();
        let result = solver.solve(&start, &SearchLimits::default(), &mut NoopReporter);
        let (_, pushes) = validate_solution(&level, &start, result.solution().unwrap()).unwrap();
        (matching, penalty, pushes)
    }

    #[test]
    fn boxes_that_block_each_other_are_a_pair() {
        // The wiki's example: both boxes can only get closer to a goal by
        // pushes along the row, and each one is in the other's way.
        let level = "\
#########
#       #
#       #
# $$  ..#
# @ #####
#   #
#####
";
        assert_eq!(penalty_and_optimum(level), (8, 2, 10));
    }

    #[test]
    fn three_boxes_in_a_row_are_one_pair() {
        // The wiki's first pitfall: pushing the middle box away frees both
        // others, so the pairs on either side of it share it.
        let level = "\
#########
#       #
#       #
# $$$...#
# @  ####
#    #
######
";
        let (matching, penalty, optimum) = penalty_and_optimum(level);
        assert_eq!(penalty, 2);
        assert!(matching + penalty <= optimum as u32);
    }

    #[test]
    fn four_boxes_in_a_row_are_two_pairs() {
        let level = "\
###########
#         #
#         #
# $$$$....#
# @   #####
#     #
#######
";
        let (matching, penalty, optimum) = penalty_and_optimum(level);
        assert_eq!(penalty, 4);
        assert!(matching + penalty <= optimum as u32);
    }

    #[test]
    fn a_push_across_the_row_towards_a_goal_breaks_the_pairs() {
        // The wiki's second pitfall: each box can now get closer to the
        // bottom goal by a push down.
        let level = "\
#########
#       #
#       #
# $$$ ..#
# @  ####
#   .#
######
";
        assert_eq!(penalty_and_optimum(level).1, 0);
    }

    #[test]
    fn boxes_both_on_goals_are_no_pair() {
        let (level, start) = level("########\n#@** $.#\n########\n");
        assert_eq!(
            LinearConflicts::new(&level).penalty(&level, &start.boxes),
            0
        );
    }

    #[test]
    fn max_disjoint_finds_the_outer_pairs_of_a_path() {
        // a-b-c-d, listing the middle pair first so a greedy choice would
        // take it and stop at one.
        let [a, b, c, d] = [Pos(0), Pos(1), Pos(2), Pos(3)];
        let pairs = [(c, b), (a, b), (c, d)];
        assert_eq!(PairMatching::default().max_disjoint(&pairs), 2);
    }

    /// Matching plus penalty, the estimate A* is going to use.
    fn estimate(
        matching: &mut MinMatching,
        conflicts: &mut LinearConflicts,
        data: &LevelData,
        state: &State,
    ) -> Option<u32> {
        Some(matching.evaluate(state)? + conflicts.penalty(&data.level, state.boxes()))
    }

    /// Consistency (dropping by at most 1 per push) and an estimate of 0 on
    /// solved states together make the estimate admissible.
    #[test]
    fn estimate_with_penalty_is_consistent() {
        let mut penalized = 0;

        for file in ["Microban_155.xsb", "XSokoban_90.xsb"] {
            for level in pack(file) {
                let (level, start) = level.to_level();
                let mut expander = Expander::<true>::new(Arc::new(LevelData::new(&level)));
                let data = Arc::clone(expander.shared_data());
                let mut matching = MinMatching::new(&data);
                let mut conflicts = LinearConflicts::new(&level);

                let init = expander.initial_state(&start);
                let mut seen = HashSet::from([init.zobrist.0]);
                let mut queue = VecDeque::from([init]);

                for _ in 0..300 {
                    let Some(mut parent) = queue.pop_front() else {
                        break;
                    };
                    let Some(h) = estimate(&mut matching, &mut conflicts, &data, &parent) else {
                        continue;
                    };
                    if conflicts.penalty(&level, parent.boxes()) > 0 {
                        penalized += 1;
                    }
                    if parent.is_solved(&level) {
                        assert_eq!(h, 0);
                    }

                    let mut successors = Vec::new();
                    expander.expand(&mut parent, &mut successors);
                    for successor in &successors {
                        let mut child = parent.clone();
                        successor.apply(&mut child, &data.zobrist);
                        let Some(child_h) = estimate(&mut matching, &mut conflicts, &data, &child)
                        else {
                            continue;
                        };
                        let pushes = u32::from(successor.pushes.get());
                        assert!(
                            child_h + pushes >= h,
                            "{h} -> {child_h} after {pushes} pushes"
                        );
                        if seen.insert(child.zobrist.0) {
                            queue.push_back(child);
                        }
                    }
                }
            }
        }

        assert!(penalized > 0, "no state had a linear conflict");
    }
}
