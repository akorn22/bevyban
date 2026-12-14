use crate::deadlock::freeze::FreezeCheck;
use crate::heuristic::matching::{GoalDistances, GoalTable};
use crate::level::LevelData;
use bevyban_core::Pos;
use fixedbitset::FixedBitSet;
use hashbrown::HashMap;
use std::sync::Arc;

/// Table entries kept in a `FrozenGoals` cache before it starts over: 64 MiB.
const MAX_CACHED_ENTRIES: usize = 16 << 20;

/// Boxes on goals that can never be pushed again, and the push distances of
/// the other boxes with those boxes as walls.
///
/// A frozen box stays on its goal in every solution, so the other boxes have
/// to go around it and to the other goals. Distances with frozen boxes as
/// walls are thus still lower bounds, and never smaller than without them.
///
/// The frozen boxes only change when a box is pushed onto a goal: a box can
/// only be frozen by walls, dead squares and boxes that are frozen too, so a
/// push of any other box can't free one or freeze one. The pushed box need
/// not count as frozen on its goal itself: if it is frozen together with a
/// box off a goal, which only happens without freeze pruning, it can still
/// freeze its neighbours on goals.
/// see: http://sokobano.de/wiki/index.php?title=Solver#Frozen_Boxes
pub(crate) struct FrozenGoals {
    data: Arc<LevelData>,
    freeze: FreezeCheck,
    /// Tables by frozen boxes. Cleared when it holds more than
    /// `MAX_CACHED_ENTRIES` entries in total.
    tables: HashMap<FixedBitSet, Arc<GoalTable>>,
    cached_entries: usize,
    /// Boxes of the parent whose successors are being estimated, changed in
    /// place to a successor's to check whether its pushed box froze.
    parent_boxes: FixedBitSet,
    /// The parent's frozen boxes, which stay frozen in every successor.
    parent_frozen: FixedBitSet,
}

/// Tables are keyed by the frozen boxes.
impl GoalDistances for FrozenGoals {
    type Key = FixedBitSet;

    fn new(data: &Arc<LevelData>) -> Self {
        Self::new(Arc::clone(data))
    }

    fn key(&mut self, boxes: &FixedBitSet, key: &mut FixedBitSet) {
        self.find(boxes, key);
    }

    fn table(&mut self, key: &FixedBitSet) -> Arc<GoalTable> {
        FrozenGoals::table(self, key)
    }

    fn set_parent(&mut self, boxes: &FixedBitSet, key: &FixedBitSet) {
        self.parent_boxes.clone_from(boxes);
        self.parent_frozen.clone_from(key);
    }

    fn successor_key(&mut self, from: Pos, to: Pos, key: &mut FixedBitSet) -> bool {
        self.parent_boxes.remove(from.0);
        self.parent_boxes.insert(to.0);

        let Self {
            data,
            freeze,
            parent_boxes,
            parent_frozen,
            ..
        } = self;
        let mut froze = false;
        if data.level.goals.contains(to.0) {
            // Only boxes that weren't frozen yet need checking.
            key.clone_from(parent_frozen);
            key.grow(data.size());
            for cell in parent_boxes.intersection(&data.level.goals) {
                if !key.contains(cell) && freeze.is_frozen_on_goal(data, parent_boxes, Pos(cell)) {
                    key.insert(cell);
                    froze = true;
                }
            }
        }

        self.parent_boxes.remove(to.0);
        self.parent_boxes.insert(from.0);
        froze
    }

    /// More frozen boxes are more walls, which only makes distances longer.
    fn dominates(key: &FixedBitSet, of: &FixedBitSet) -> bool {
        key.is_superset(of)
    }
}

impl FrozenGoals {
    pub(crate) fn new(data: Arc<LevelData>) -> Self {
        Self {
            data,
            freeze: FreezeCheck::default(),
            tables: HashMap::new(),
            cached_entries: 0,
            parent_boxes: FixedBitSet::new(),
            parent_frozen: FixedBitSet::new(),
        }
    }

    /// Sets `frozen` to the boxes of `boxes` that are frozen on goals.
    pub(crate) fn find(&mut self, boxes: &FixedBitSet, frozen: &mut FixedBitSet) {
        let Self { data, freeze, .. } = self;
        frozen.clear();
        frozen.grow(data.size());
        for cell in boxes.intersection(&data.level.goals) {
            if freeze.is_frozen_on_goal(data, boxes, Pos(cell)) {
                frozen.insert(cell);
            }
        }
    }

    /// The table with the boxes on `frozen` as walls, computed on first use.
    pub(crate) fn table(&mut self, frozen: &FixedBitSet) -> Arc<GoalTable> {
        // Keys have one bit per cell, but an empty default set may have none.
        if frozen.len() != self.data.size() {
            let mut sized = frozen.clone();
            sized.grow(self.data.size());
            return self.table(&sized);
        }
        if let Some(table) = self.tables.get(frozen) {
            return Arc::clone(table);
        }

        let table = Arc::new(GoalTable::new(&self.data.level, frozen.clone()));
        if self.cached_entries + table.len() > MAX_CACHED_ENTRIES {
            self.tables.clear();
            self.cached_entries = 0;
        }
        self.cached_entries += table.len();
        self.tables.insert(frozen.clone(), Arc::clone(&table));
        table
    }
}

#[cfg(test)]
mod tests {
    use super::FrozenGoals;
    use crate::deadlock::dead_squares::UNREACHABLE;
    use crate::heuristic::matching::{GoalDistances, GoalTable};
    use crate::heuristic::{FrozenMatching, Heuristic, MinMatching};
    use crate::level::LevelData;
    use crate::state::State;
    use crate::state::expand::Expander;
    use crate::test_helper::{level, pack};
    use bevyban_core::{Direction, Pos};
    use fixedbitset::FixedBitSet;
    use std::collections::{HashSet, VecDeque};
    use std::sync::Arc;

    /// The frozen boxes of the level's start position, as (x, y).
    fn frozen_cells(xsb: &str) -> Vec<(usize, usize)> {
        let (level, start) = level(xsb);
        let mut goals = FrozenGoals::new(Arc::new(LevelData::new(&level)));
        let mut frozen = FixedBitSet::new();
        goals.find(&start.boxes, &mut frozen);
        frozen.ones().map(|cell| level.xy(Pos(cell))).collect()
    }

    /// The wiki's example after the left box was pushed into the corner goal.
    const WIKI_FROZEN: &str = "\
##########
####.    #
#   $    #
#  @*##  #
##########
";

    #[test]
    fn box_in_a_corner_goal_is_frozen() {
        assert_eq!(frozen_cells(WIKI_FROZEN), [(4, 3)]);
    }

    #[test]
    fn boxes_on_goals_holding_each_other_are_frozen() {
        // Each holds the other horizontally; the walls hold both vertically.
        assert_eq!(
            frozen_cells("#######\n#@ ** #\n#######\n"),
            [(3, 1), (4, 1)]
        );
    }

    #[test]
    fn box_on_a_goal_that_can_move_is_not_frozen() {
        assert_eq!(frozen_cells("######\n#    #\n# *  #\n#  @ #\n######\n"), []);
    }

    #[test]
    fn frozen_box_is_a_wall_for_the_others() {
        // The upper box can't be pushed up anymore, since the player can't
        // stand on the frozen box below it. It has to go right along the
        // middle row to the first cell with floor below, up, and back left:
        // 3 + 1 + 3 pushes instead of 1.
        let (level, start) = level(WIKI_FROZEN);
        let mut goals = FrozenGoals::new(Arc::new(LevelData::new(&level)));
        let mut frozen = FixedBitSet::new();
        goals.find(&start.boxes, &mut frozen);
        let table = goals.table(&frozen);
        let none = goals.table(&FixedBitSet::with_capacity(frozen.len()));

        let columns = level.goals.count_ones(..);
        let goal = |x, y| {
            let cell = level.cell(x, y).0;
            level.goals.ones().position(|g| g == cell).unwrap()
        };
        let at =
            |table: &GoalTable, x, y, goal| table.distance[level.cell(x, y).0 * columns + goal];

        assert_eq!(at(&none, 4, 2, goal(4, 1)), 1);
        assert_eq!(at(&table, 4, 2, goal(4, 1)), 7);
        // The frozen box only matches its own goal, and nothing else can.
        assert_eq!(at(&table, 4, 3, goal(4, 3)), 0);
        assert_eq!(at(&table, 4, 3, goal(4, 1)), UNREACHABLE);
        assert_eq!(at(&table, 2, 3, goal(4, 3)), UNREACHABLE);
        // Walls only make distances longer.
        let pairs = table.distance.iter().zip(none.distance.iter());
        assert!(pairs.into_iter().all(|(f, n)| f >= n));
        // Pushing it up would bring it closer to its goal, but needs the
        // player on the frozen box.
        let up = 1 << Direction::Up.index();
        assert_eq!(none.improving[level.cell(4, 2).0] & up, up);
        assert_eq!(table.improving[level.cell(4, 2).0] & up, 0);
    }

    #[test]
    fn cached_tables_match_fresh_ones() {
        let (level, start) = level(WIKI_FROZEN);
        let data = Arc::new(LevelData::new(&level));
        let mut cached = FrozenGoals::new(Arc::clone(&data));
        let mut frozen = FixedBitSet::new();
        cached.find(&start.boxes, &mut frozen);

        let first = cached.table(&frozen);
        let again = cached.table(&frozen);
        assert!(Arc::ptr_eq(&first, &again));
        let fresh = FrozenGoals::new(data).table(&frozen);
        assert_eq!(first.distance, fresh.distance);
        assert_eq!(first.improving, fresh.improving);
    }

    #[test]
    fn matching_goes_around_the_frozen_box() {
        let (level, start) = level(WIKI_FROZEN);
        let data = Arc::new(LevelData::new(&level));
        let state = State::from_movestate(&start, &data.zobrist, start.player);

        assert_eq!(<MinMatching>::new(&data).evaluate(&state), Some(1));
        assert_eq!(FrozenMatching::new(&data).evaluate(&state), Some(7));
    }

    /// Consistency (dropping by at most 1 per push) and an estimate of 0 on
    /// solved states together make the estimate admissible.
    #[test]
    fn frozen_matching_is_consistent() {
        for file in ["Microban_155.xsb", "XSokoban_90.xsb"] {
            for level in pack(file) {
                let (level, start) = level.to_level();
                let mut expander = Expander::<true>::new(Arc::new(LevelData::new(&level)));
                let data = Arc::clone(expander.shared_data());
                let mut estimate = FrozenMatching::new(&data);

                let init = expander.initial_state(&start);
                let mut seen = HashSet::from([init.zobrist.0]);
                let mut queue = VecDeque::from([init]);

                for _ in 0..500 {
                    let Some(mut parent) = queue.pop_front() else {
                        break;
                    };
                    let Some(h) = estimate.evaluate(&parent) else {
                        continue;
                    };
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
    }

    /// A successor's frozen boxes, as `successor_key` derives them from the
    /// parent's, include every box `find` finds frozen, with and without
    /// freeze pruning, so an expanded state's table never has more walls
    /// than the one its estimate came from.
    #[test]
    fn successor_keys_cover_the_frozen_boxes() {
        assert_successor_keys_cover(Expander::<true>::new);
        assert_successor_keys_cover(|data| Expander::<true>::new(data).without_freeze());
    }

    fn assert_successor_keys_cover(new_expander: impl Fn(Arc<LevelData>) -> Expander<true>) {
        let mut changes = 0;

        for file in ["Microban_155.xsb", "XSokoban_90.xsb"] {
            for level in pack(file) {
                let (level, start) = level.to_level();
                let mut expander = new_expander(Arc::new(LevelData::new(&level)));
                let data = Arc::clone(expander.shared_data());
                let mut goals = FrozenGoals::new(Arc::clone(&data));
                let (mut parent_frozen, mut child_frozen) =
                    (FixedBitSet::new(), FixedBitSet::new());

                let init = expander.initial_state(&start);
                let mut seen = HashSet::from([init.zobrist.0]);
                let mut queue = VecDeque::from([init]);

                for _ in 0..1000 {
                    let Some(mut parent) = queue.pop_front() else {
                        break;
                    };
                    goals.find(parent.boxes(), &mut parent_frozen);
                    goals.set_parent(parent.boxes(), &parent_frozen);

                    let mut successors = Vec::new();
                    expander.expand(&mut parent, &mut successors);
                    for successor in &successors {
                        let mut child = parent.clone();
                        successor.apply(&mut child, &data.zobrist);
                        goals.find(child.boxes(), &mut child_frozen);

                        // A box frozen off a goal can keep `find` from counting
                        // its neighbours as frozen, but they still never move.
                        let mut key = FixedBitSet::new();
                        if goals.successor_key(successor.box_from, successor.box_to, &mut key) {
                            assert!(child_frozen.is_subset(&key));
                            changes += 1;
                        } else {
                            assert!(child_frozen.is_subset(&parent_frozen));
                        }
                        if seen.insert(child.zobrist.0) {
                            queue.push_back(child);
                        }
                    }
                }
            }
        }

        assert!(changes > 0, "no push froze a box");
    }
}
