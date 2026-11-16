use crate::heuristic::matching::{
    GoalDistances, GoalTable, MatchingSnapshot, MatchingSuccessors, MinMatching, StaticDistances,
};
use crate::heuristic::{Heuristic, SuccessorHeuristic};
use crate::level::LevelData;
use crate::state::State;
use crate::state::expand::Successor;
use bevyban_core::{Direction, Pos, StaticLevel};
use fixedbitset::FixedBitSet;
use std::sync::Arc;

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
/// pairs drops the matching by at most 1 and keeps the chosen pairs, since a
/// pair depends only on its own two boxes. A push of a box in a chosen pair brings
/// it closer to no goal, which raises the matching by at least 1 while the
/// penalty drops by at most 2.
///
/// With a `GoalTable` of frozen boxes, everything above holds for the level in
/// which those boxes are walls, as they never move again: the masks come from
/// its distances, and frozen boxes are in no pair.
/// see: http://sokobano.de/wiki/index.php?title=Solver#Linear_Conflicts
pub(crate) struct LinearConflicts {
    level: StaticLevel,
    /// Pairs of the evaluated state, chosen or not, the cell with even
    /// `x + y` first.
    pairs: Vec<(Pos, Pos)>,
    matching: PairMatching,
}

/// Per cell, a bit per `Direction::index`: pushing a box from the cell in
/// that direction is possible with only `walls` in the way and brings it
/// closer to some goal, by `distance` as laid out in `GoalTable`.
pub(crate) fn improving_pushes(
    level: &StaticLevel,
    walls: &FixedBitSet,
    distance: &[u32],
) -> Box<[u8]> {
    let size = level.width * level.height;
    let goals = level.goals.count_ones(..);
    let mut improving = vec![0; size];

    for cell in (0..size).map(Pos) {
        for dir in Direction::DIRS {
            let (Some(to), Some(player)) =
                (level.neighbour(cell, dir), level.neighbour(cell, -dir))
            else {
                continue;
            };
            if walls.contains(cell.0) || walls.contains(to.0) || walls.contains(player.0) {
                continue;
            }
            let from_cell = &distance[cell.0 * goals..][..goals];
            let from_to = &distance[to.0 * goals..][..goals];
            if from_to.iter().zip(from_cell).any(|(to, cell)| to < cell) {
                improving[cell.0] |= 1 << dir.index();
            }
        }
    }
    improving.into()
}

impl LinearConflicts {
    pub(crate) fn new(level: &StaticLevel) -> Self {
        Self {
            level: level.clone(),
            pairs: Vec::new(),
            matching: PairMatching::default(),
        }
    }

    /// Extra pushes `boxes` need on top of their distances to their goals in
    /// `table`: 2 per pair of a maximum set of disjoint pairs.
    pub(crate) fn penalty(&mut self, table: &GoalTable, boxes: &FixedBitSet) -> u32 {
        let level = &self.level;
        self.pairs.clear();
        for cell in boxes.difference(&table.frozen).map(Pos) {
            for (dir, axis) in [(Direction::Right, HORIZONTAL), (Direction::Down, VERTICAL)] {
                let Some(partner) = level.neighbour(cell, dir) else {
                    continue;
                };
                if boxes.contains(partner.0) && Self::is_pair(level, table, cell, partner, axis) {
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

    /// The pairs the last `penalty` call counted: a maximum set of pairs
    /// that share no box, in cell order.
    pub(crate) fn counted_pairs(&self) -> Vec<(Pos, Pos)> {
        let mut pairs = match self.pairs.len() {
            0 | 1 => self.pairs.clone(),
            _ => self.matching.chosen().collect(),
        };
        pairs.sort_unstable();
        pairs
    }

    /// Whether a box on `cell` would be in a pair with one of `boxes`, not
    /// counting the box on `ignored`.
    pub(crate) fn forms_pair(
        &self,
        table: &GoalTable,
        boxes: &FixedBitSet,
        cell: Pos,
        ignored: Pos,
    ) -> bool {
        Direction::DIRS.into_iter().any(|dir| {
            let axis = match dir {
                Direction::Left | Direction::Right => HORIZONTAL,
                Direction::Up | Direction::Down => VERTICAL,
            };
            self.level.neighbour(cell, dir).is_some_and(|partner| {
                partner != ignored
                    && boxes.contains(partner.0)
                    && Self::is_pair(&self.level, table, cell, partner, axis)
            })
        })
    }

    /// Whether the boxes on the neighbouring cells `a` and `b`, which lie
    /// along `axis`, are a pair.
    fn is_pair(level: &StaticLevel, table: &GoalTable, a: Pos, b: Pos, axis: u8) -> bool {
        let across = !axis;
        let goals = &level.goals;
        let improving = &table.improving;
        improving[a.0] & across == 0
            && improving[b.0] & across == 0
            && !table.frozen.contains(a.0)
            && !table.frozen.contains(b.0)
            && !(goals.contains(a.0) && goals.contains(b.0))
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

    /// The pairs the last `max_disjoint` call chose.
    fn chosen(&self) -> impl Iterator<Item = (Pos, Pos)> + '_ {
        self.left_of
            .iter()
            .enumerate()
            .filter_map(|(r, l)| l.map(|l| (self.left[l], self.right[r])))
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

/// `MinMatching` plus the `LinearConflicts` penalty, both from the same
/// `GoalTable`.
///
/// With `StaticDistances`, the estimate is admissible and consistent, see
/// `LinearConflicts`.
///
/// With `FrozenGoals`, it is admissible but not consistent. Admissible: the
/// frozen boxes never move again, so a state's estimate is the one above for
/// the level in which they are walls. Consistent while the frozen boxes stay
/// the same, for the same reason. But a push that freezes a box adds walls,
/// which can change the masks anywhere in the level: a box that could only
/// get closer to its goals along one axis may now have a shorter way around
/// the new wall across it, and its pair vanishes. Nothing makes the matching
/// rise to make up for that, and the pushed box just reached its goal, so the
/// estimate can drop by 3 in one push. A* still finds the fewest pushes with
/// an admissible estimate, at the cost of expanding some states again, see
/// `AStarSolver`.
pub(crate) struct ConflictMatching<D: GoalDistances = StaticDistances> {
    matching: MinMatching<D>,
    conflicts: LinearConflicts,
    /// Boxes of the parent whose successors are being estimated, changed in
    /// place to a successor's when its penalty has to be counted again.
    boxes: FixedBitSet,
    /// The parent's pairs, chosen or not.
    parent_pairs: Vec<(Pos, Pos)>,
}

impl<D: GoalDistances> Heuristic for ConflictMatching<D> {
    type Successors<'a>
        = ConflictSuccessors<'a, D>
    where
        D: 'a;

    fn new(data: &Arc<LevelData>) -> Self {
        Self {
            matching: MinMatching::new(data),
            conflicts: LinearConflicts::new(&data.level),
            boxes: FixedBitSet::with_capacity(data.size()),
            parent_pairs: Vec::new(),
        }
    }

    fn evaluate(&mut self, state: &State) -> Option<u32> {
        let matching = self.matching.evaluate(state)?;
        let table = self.matching.evaluated_table();
        Some(matching + self.conflicts.penalty(table, state.boxes()))
    }

    fn successors(&mut self, parent: &State) -> ConflictSuccessors<'_, D> {
        let matching = self.matching.successors(parent);
        let parent_table = Arc::clone(matching.table());
        let penalty = self.conflicts.penalty(&parent_table, parent.boxes());
        self.parent_pairs.clone_from(&self.conflicts.pairs);
        self.boxes.clone_from(parent.boxes());

        ConflictSuccessors {
            matching,
            conflicts: &mut self.conflicts,
            boxes: &mut self.boxes,
            parent_pairs: &self.parent_pairs,
            parent_table,
            penalty,
        }
    }

    type Snapshot = MatchingSnapshot<D::Key>;

    fn save(&self, snapshot: &mut MatchingSnapshot<D::Key>) {
        self.matching.save(snapshot);
    }

    fn warm_start(&mut self, snapshot: &MatchingSnapshot<D::Key>) {
        self.matching.warm_start(snapshot);
    }
}

/// Repairs the parent's matching, and keeps the parent's penalty unless the
/// moved box was in a pair or forms one where it ends up, or the successor
/// has another table. Pairs of the other boxes stay as they are, so only then
/// can the penalty change.
pub(crate) struct ConflictSuccessors<'a, D: GoalDistances> {
    matching: MatchingSuccessors<'a, D>,
    conflicts: &'a mut LinearConflicts,
    boxes: &'a mut FixedBitSet,
    parent_pairs: &'a [(Pos, Pos)],
    parent_table: Arc<GoalTable>,
    /// The parent's penalty.
    penalty: u32,
}

impl<D: GoalDistances> SuccessorHeuristic for ConflictSuccessors<'_, D> {
    fn evaluate(&mut self, successor: &Successor) -> Option<u32> {
        let matching = self.matching.evaluate(successor)?;

        let (from, to) = (successor.box_from, successor.box_to);
        let table = match self.matching.successor_table() {
            Some(table) => Arc::clone(table),
            None => {
                let was_paired = self
                    .parent_pairs
                    .iter()
                    .any(|&(a, b)| a == from || b == from);
                let table = &self.parent_table;
                if !was_paired && !self.conflicts.forms_pair(table, self.boxes, to, from) {
                    return Some(matching + self.penalty);
                }
                Arc::clone(table)
            }
        };

        self.boxes.remove(from.0);
        self.boxes.insert(to.0);
        let penalty = self.conflicts.penalty(&table, self.boxes);
        self.boxes.remove(to.0);
        self.boxes.insert(from.0);
        Some(matching + penalty)
    }
}

#[cfg(test)]
mod tests {
    use super::{ConflictMatching, LinearConflicts, PairMatching};
    use crate::heuristic::frozen::FrozenGoals;
    use crate::heuristic::matching::{GoalDistances, GoalTable};
    use crate::heuristic::{FrozenConflictMatching, Heuristic, MinMatching};
    use crate::level::LevelData;
    use crate::limits::SearchLimits;
    use crate::progress::NoopReporter;
    use crate::solver::HeuristicKind;
    use crate::solver::SolverConfig;
    use crate::solver::astar::AStarConfig;
    use crate::solver::bfs::BfsConfig;
    use crate::state::State;
    use crate::state::expand::Expander;
    use crate::test_helper::{level, pack};
    use crate::validate::validate_solution;
    use bevyban_core::Pos;
    use bevyban_core::{MoveState, MoveType, StaticLevel};
    use fixedbitset::FixedBitSet;
    use std::collections::{HashSet, VecDeque};
    use std::sync::Arc;

    /// The table without frozen boxes.
    fn static_table(level: &StaticLevel) -> GoalTable {
        GoalTable::new(
            level,
            FixedBitSet::with_capacity(level.width * level.height),
        )
    }

    /// The matching estimate, the penalty, and the fewest pushes found by BFS.
    fn penalty_and_optimum(xsb: &str) -> (u32, u32, u64) {
        let (level, start) = level(xsb);
        let data = Arc::new(LevelData::new(&level));
        let state = State::from_movestate(&start, &data.zobrist, start.player);
        let matching = <MinMatching>::new(&data).evaluate(&state).unwrap();
        let penalty = LinearConflicts::new(&level).penalty(&static_table(&level), state.boxes());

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
        let table = static_table(&level);
        assert_eq!(
            LinearConflicts::new(&level).penalty(&table, &start.boxes),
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
                let mut estimate = <ConflictMatching>::new(&data);
                let mut conflicts = LinearConflicts::new(&level);
                let table = static_table(&level);

                let init = expander.initial_state(&start);
                let mut seen = HashSet::from([init.zobrist.0]);
                let mut queue = VecDeque::from([init]);

                for _ in 0..300 {
                    let Some(mut parent) = queue.pop_front() else {
                        break;
                    };
                    let Some(h) = estimate.evaluate(&parent) else {
                        continue;
                    };
                    if conflicts.penalty(&table, parent.boxes()) > 0 {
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
                        let Some(child_h) = estimate.evaluate(&child) else {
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

    /// The estimate of the start position of `xsb`.
    fn estimate<H: Heuristic>(xsb: &str) -> Option<u32> {
        let (level, start) = level(xsb);
        let data = Arc::new(LevelData::new(&level));
        H::new(&data).evaluate(&State::from_movestate(&start, &data.zobrist, start.player))
    }

    /// A push in Grigr2001 level 65 that freezes the box on the left on its
    /// goal. The new wall gives one of the boxes on the right a shorter way to
    /// some goal across its row, which breaks its pair.
    #[test]
    fn freezing_a_box_can_drop_the_frozen_estimate_by_3() {
        let before = "\
##########
####   ###
#@ #.# ###
#$  . $$ #
#....# # #
### # $$ #
##  $   ##
##   #####
##########
";
        let after = "\
##########
####   ###
#  #.# ###
#@  . $$ #
#*...# # #
### # $$ #
##  $   ##
##   #####
##########
";
        assert_eq!(estimate::<FrozenConflictMatching>(before), Some(23 + 2));
        assert_eq!(estimate::<FrozenConflictMatching>(after), Some(22));
        // Without frozen boxes, the same push drops the estimate by 1 at most.
        let (h, child_h) = (
            estimate::<ConflictMatching>(before).unwrap(),
            estimate::<ConflictMatching>(after).unwrap(),
        );
        assert!(child_h + 1 >= h, "{h} -> {child_h}");
    }

    /// The frozen estimate drops by at most 1 per push, except when the push
    /// freezes a box, and is 0 on solved states.
    #[test]
    fn frozen_estimate_is_consistent_while_no_box_freezes() {
        for file in ["Microban_155.xsb", "XSokoban_90.xsb", "Grigr2001_100.xsb"] {
            for level in pack(file) {
                let (level, start) = level.to_level();
                let mut expander = Expander::<true>::new(Arc::new(LevelData::new(&level)));
                let data = Arc::clone(expander.shared_data());
                let mut estimate = FrozenConflictMatching::new(&data);
                let mut goals = <FrozenGoals as GoalDistances>::new(&data);
                let (mut parent_frozen, mut child_frozen) =
                    (FixedBitSet::new(), FixedBitSet::new());

                let init = expander.initial_state(&start);
                let mut seen = HashSet::from([init.zobrist.0]);
                let mut queue = VecDeque::from([init]);

                for _ in 0..300 {
                    let Some(mut parent) = queue.pop_front() else {
                        break;
                    };
                    let Some(h) = estimate.evaluate(&parent) else {
                        continue;
                    };
                    if parent.is_solved(&level) {
                        assert_eq!(h, 0);
                    }
                    goals.find(parent.boxes(), &mut parent_frozen);

                    let mut successors = Vec::new();
                    expander.expand(&mut parent, &mut successors);
                    for successor in &successors {
                        let mut child = parent.clone();
                        successor.apply(&mut child, &data.zobrist);
                        let Some(child_h) = estimate.evaluate(&child) else {
                            continue;
                        };
                        goals.find(child.boxes(), &mut child_frozen);
                        let pushes = u32::from(successor.pushes.get());
                        assert!(
                            child_h + pushes >= h || child_frozen != parent_frozen,
                            "{h} -> {child_h} after {pushes} pushes"
                        );
                        if seen.insert(child.zobrist.0) {
                            queue.push_back(child);
                        }
                    }
                }
            }
        }
    }

    /// Checks that the estimate of every position along a push-optimal
    /// solution of each level is at most the pushes still to come.
    fn assert_admissible_along_solutions<H: Heuristic>(levels: &[(StaticLevel, MoveState)]) {
        for (level, start) in levels {
            let config = AStarConfig::new(level).with_heuristic(HeuristicKind::MinMatching);
            let result = SolverConfig::AStar(config).create().solve(
                start,
                &SearchLimits::default(),
                &mut NoopReporter,
            );
            let solution = result.solution().expect("solved");
            let (_, total) = validate_solution(level, start, solution).unwrap();

            let data = Arc::new(LevelData::new(level));
            let mut estimate = H::new(&data);
            let mut position = start.clone();
            let mut pushes_left = total as u32;
            let mut check = |position: &MoveState, pushes_left: u32| {
                let state = State::from_movestate(position, &data.zobrist, position.player);
                let h = estimate
                    .evaluate(&state)
                    .expect("on a solution, so solvable");
                assert!(
                    h <= pushes_left,
                    "estimate {h} with {pushes_left} pushes left"
                );
            };
            check(&position, pushes_left);
            for &dir in solution {
                if position.move_player(dir, level) == Some(MoveType::Push) {
                    pushes_left -= 1;
                    check(&position, pushes_left);
                }
            }
            assert_eq!(pushes_left, 0);
        }
    }

    fn solution_levels() -> Vec<(StaticLevel, MoveState)> {
        let microban = pack("Microban_155.xsb");
        let grigr = pack("Grigr2001_100.xsb");
        let xsokoban = pack("XSokoban_90.xsb");
        microban[..60]
            .iter()
            .chain([&grigr[64], &xsokoban[0]])
            .map(|level| level.to_level())
            .collect()
    }

    #[test]
    fn estimates_never_exceed_the_pushes_left() {
        let levels = solution_levels();
        assert_admissible_along_solutions::<ConflictMatching>(&levels);
        assert_admissible_along_solutions::<FrozenConflictMatching>(&levels);
    }
}
