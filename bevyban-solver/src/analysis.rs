//! What the solver knows about a level and a position, for showing it to the
//! player: dead squares and push distances, frozen and settled boxes,
//! PI-corrals, linear conflicts and the box-goal matching behind the lower
//! bound.

use crate::deadlock::dead_squares::UNREACHABLE;
use crate::deadlock::freeze::FreezeCheck;
use crate::heuristic::frozen::FrozenGoals;
use crate::heuristic::linear_conflicts::LinearConflicts;
use crate::heuristic::matching::GoalTable;
use crate::heuristic::{FrozenMatching, Heuristic};
use crate::level::LevelData;
use crate::reach::ScratchBuffer;
use crate::reach::corral::CorralFinder;
use crate::state::State;
use bevyban_core::{MoveState, Pos, StaticLevel};
use fixedbitset::FixedBitSet;
use std::sync::Arc;

/// The solver's view of one level, with buffers for analysing its positions.
pub struct Analysis {
    data: Arc<LevelData>,
    /// The goal cells, in the order of the matching's goal columns.
    goals: Vec<Pos>,
    matching: FrozenMatching,
    /// Finds settled boxes and their tables, apart from the matching, which
    /// has no table for a position it finds no matching for.
    settled: FrozenGoals,
    settled_cells: FixedBitSet,
    conflicts: LinearConflicts,
    freeze: FreezeCheck,
    corral: CorralFinder,
    scratch: ScratchBuffer,
}

/// A PI-corral: an area the player can't reach, and the boxes around it, one
/// of which has to be pushed into it sooner or later; pushing them first
/// loses nothing. See `CorralFinder`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Corral {
    pub cells: Vec<Pos>,
    pub boxes: Vec<Pos>,
}

/// The cheapest assignment of every box to its own goal, each costing the
/// box's push distance to the goal with the other boxes ignored, apart from
/// settled boxes, which count as walls. See `MinMatching` and `FrozenGoals`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matching {
    pub pairs: Vec<Pair>,
    /// The pairs' pushes summed.
    pub matched: u32,
    /// `matched` plus 2 for each linear conflict: no solution takes fewer
    /// pushes. The estimate A* uses by default.
    pub lower_bound: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    pub box_at: Pos,
    pub goal: Pos,
    pub pushes: u32,
}

impl Analysis {
    pub fn new(level: &StaticLevel) -> Self {
        let data = Arc::new(LevelData::new(level));
        let size = data.size();
        Self {
            goals: level.goals.ones().map(Pos).collect(),
            matching: FrozenMatching::new(&data),
            settled: FrozenGoals::new(Arc::clone(&data)),
            settled_cells: FixedBitSet::with_capacity(size),
            conflicts: LinearConflicts::new(level),
            freeze: FreezeCheck::default(),
            corral: CorralFinder::new(size),
            scratch: ScratchBuffer::new(size),
            data,
        }
    }

    /// The level this is the analysis of.
    pub fn level(&self) -> &StaticLevel {
        &self.data.level
    }

    /// The fewest pushes that get a box from `cell` onto the nearest goal,
    /// with no other boxes in the way, or `None` for walls and dead squares.
    pub fn goal_distance(&self, cell: Pos) -> Option<u32> {
        let distance = self.data.goal_distance[cell.0];
        (!self.data.level.walls.contains(cell.0) && distance != UNREACHABLE).then_some(distance)
    }

    /// For every cell, the fewest pushes that get a box from it onto the
    /// nearest goal not taken by a settled box, going around settled boxes
    /// and with no other boxes in the way. `None` for walls, settled boxes
    /// and squares from which no such goal can be reached.
    pub fn goal_distances(&mut self, state: &MoveState) -> Vec<Option<u32>> {
        let table = self.settled_table(state);
        let goals = self.goals.len();
        let walls = &self.data.level.walls;
        (0..self.data.size())
            .map(|cell| {
                let nearest = table.distance[cell * goals..][..goals]
                    .iter()
                    .copied()
                    .min()
                    .unwrap_or(UNREACHABLE);
                let open = !walls.contains(cell) && !table.frozen.contains(cell);
                (open && nearest != UNREACHABLE).then_some(nearest)
            })
            .collect()
    }

    /// Boxes on goals that can never be pushed again, in cell order. They are
    /// home, and count as walls for the other boxes.
    pub fn settled_boxes(&mut self, state: &MoveState) -> Vec<Pos> {
        self.settled.find(&state.boxes, &mut self.settled_cells);
        self.settled_cells.ones().map(Pos).collect()
    }

    /// The pairs of neighbouring boxes the lower bound adds 2 pushes for,
    /// each in cell order: they stand in each other's only way to the goals.
    /// See `LinearConflicts`.
    pub fn conflicts(&mut self, state: &MoveState) -> Vec<[Pos; 2]> {
        let table = self.settled_table(state);
        self.conflicts.penalty(&table, &state.boxes);
        self.conflicts
            .counted_pairs()
            .into_iter()
            .map(|(a, b)| [a.min(b), a.max(b)])
            .collect()
    }

    /// The table with the position's settled boxes as walls.
    fn settled_table(&mut self, state: &MoveState) -> Arc<GoalTable> {
        self.settled.find(&state.boxes, &mut self.settled_cells);
        self.settled.table(&self.settled_cells)
    }

    /// The floor cells from which a box can never reach a goal.
    pub fn dead_squares(&self) -> impl Iterator<Item = Pos> + '_ {
        let walls = &self.data.level.walls;
        (0..self.data.size())
            .filter(|&cell| !walls.contains(cell) && !self.data.goal_reachable.contains(cell))
            .map(Pos)
    }

    /// The boxes that can never be pushed again, together with others of
    /// which at least one is off a goal, in cell order.
    pub fn frozen_boxes(&mut self, state: &MoveState) -> Vec<Pos> {
        state
            .boxes
            .ones()
            .map(Pos)
            .filter(|&cell| {
                self.freeze
                    .check_for_deadlock(&self.data, &state.boxes, cell)
            })
            .collect()
    }

    /// The position's PI-corral that still has to be dealt with, if any.
    pub fn pi_corral(&mut self, state: &MoveState) -> Option<Corral> {
        let (region, _) = self
            .scratch
            .player_region(&self.data.ring, &state.boxes, state.player);
        let boxes = self
            .corral
            .find(&self.data, &state.boxes, &region)?
            .to_vec();
        let mut cells: Vec<Pos> = self.corral.cells().collect();
        cells.sort_unstable();
        Some(Corral { cells, boxes })
    }

    /// The position's box-goal matching, or `None` if no assignment gets
    /// every box onto its own goal: a deadlock.
    pub fn matching(&mut self, state: &MoveState) -> Option<Matching> {
        let state = State::from_movestate(state, &self.data.zobrist, state.player);
        let matched = self.matching.evaluate(&state)?;
        let table = Arc::clone(self.matching.evaluated_table());
        let penalty = self.conflicts.penalty(&table, state.boxes());
        let pairs = self
            .matching
            .assignment()
            .map(|(cell, goal, pushes)| Pair {
                box_at: cell,
                goal: self.goals[goal],
                pushes,
            })
            .collect();
        Some(Matching {
            pairs,
            matched,
            lower_bound: matched + penalty,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Analysis, Corral, Pair};
    use crate::test_helper::level;
    use bevyban_core::{MoveState, Pos, StaticLevel};

    fn analyse(xsb: &str) -> (StaticLevel, MoveState, Analysis) {
        let (level, start) = level(xsb);
        let analysis = Analysis::new(&level);
        (level, start, analysis)
    }

    #[test]
    fn corners_are_dead_and_goals_are_zero_pushes_away() {
        let (level, _, analysis) = analyse(
            "\
######
#@   #
# $. #
#    #
######
",
        );
        let dead: Vec<_> = analysis.dead_squares().collect();
        for (x, y) in [(1, 1), (4, 1), (1, 3), (4, 3)] {
            assert!(dead.contains(&level.cell(x, y)), "({x}, {y})");
        }
        assert_eq!(analysis.goal_distance(level.cell(3, 2)), Some(0));
        assert_eq!(analysis.goal_distance(level.cell(2, 2)), Some(1));
        assert_eq!(analysis.goal_distance(level.cell(1, 1)), None);
        assert_eq!(analysis.goal_distance(level.cell(0, 0)), None);
    }

    #[test]
    fn boxes_along_a_wall_are_frozen_together() {
        let (level, start, mut analysis) = analyse(
            "\
##########
#.  $$  .#
#   @  $ #
#      . #
##########
",
        );
        assert_eq!(
            analysis.frozen_boxes(&start),
            vec![level.cell(4, 1), level.cell(5, 1)]
        );
    }

    #[test]
    fn a_box_closing_a_closet_makes_a_corral() {
        let (level, start, mut analysis) = analyse(
            "\
#######
#   ###
#@  $.#
# * ###
#######
",
        );
        assert_eq!(
            analysis.pi_corral(&start),
            Some(Corral {
                cells: vec![level.cell(5, 2)],
                boxes: vec![level.cell(4, 2)],
            })
        );
    }

    #[test]
    fn matching_pairs_every_box_with_its_own_goal() {
        // Both boxes are nearest to the left goal, but one has to take the
        // right one.
        let (level, start, mut analysis) = analyse(
            "\
##########
#.$$    .#
#   @    #
##########
",
        );
        let matching = analysis.matching(&start).unwrap();
        // The two boxes also block each other along the wall: +2.
        assert_eq!((matching.matched, matching.lower_bound), (6, 8));
        let mut pairs = matching.pairs;
        pairs.sort_by_key(|pair| pair.box_at.0);
        assert_eq!(
            pairs,
            vec![
                Pair {
                    box_at: level.cell(2, 1),
                    goal: level.cell(1, 1),
                    pushes: 1,
                },
                Pair {
                    box_at: level.cell(3, 1),
                    goal: level.cell(8, 1),
                    pushes: 5,
                },
            ]
        );
    }

    #[test]
    fn every_layer_of_a_busy_position() {
        // A frozen pair along the top wall, a PI-corral at the bottom right.
        let (level, start, mut analysis) = analyse(
            "\
###########
#.  $$  . #
#  #   $  #
# $  .    #
#   #.##$##
##$ ##   .#
# @ ##$## #
#.  #   . #
###########
",
        );
        let at = |cells: &[(usize, usize)]| -> Vec<Pos> {
            cells.iter().map(|&(x, y)| level.cell(x, y)).collect()
        };
        assert_eq!(analysis.dead_squares().count(), 9);
        assert_eq!(analysis.frozen_boxes(&start), at(&[(4, 1), (5, 1)]));
        let corral = analysis.pi_corral(&start).unwrap();
        assert_eq!(corral.boxes, at(&[(8, 4), (6, 6)]));
        assert_eq!(corral.cells.len(), 10);
        // The frozen pair blocks each other too: +2.
        let matching = analysis.matching(&start).unwrap();
        assert_eq!((matching.matched, matching.lower_bound), (21, 23));
        assert_eq!(
            analysis.conflicts(&start),
            vec![[level.cell(4, 1), level.cell(5, 1)]]
        );
    }

    #[test]
    fn unmatchable_boxes_have_no_matching() {
        let (_, start, mut analysis) = analyse(
            "\
######
#.$$ #
#  @ #
#### #
#.   #
######
",
        );
        assert_eq!(analysis.matching(&start), None);
    }

    #[test]
    fn settled_boxes_conflicts_and_distances_around_them() {
        // Microban 83 mid-solution: the box on the right goal can never move
        // again, and the two boxes side by side at the top can only get closer
        // to the goals along their row.
        let (level, start, mut analysis) = analyse(
            "\
########
#@   ###
#     ##
## $$  #
## #   #
## ## ##
##  . *#
##$ . .#
##  ####
########
",
        );
        assert_eq!(analysis.settled_boxes(&start), vec![level.cell(6, 6)]);
        assert_eq!(
            analysis.conflicts(&start),
            vec![[level.cell(3, 3), level.cell(4, 3)]]
        );

        let matching = analysis.matching(&start).unwrap();
        assert_eq!((matching.matched, matching.lower_bound), (30, 32));
        assert!(matching.pairs.contains(&Pair {
            box_at: level.cell(6, 6),
            goal: level.cell(6, 6),
            pushes: 0,
        }));

        // The settled box takes a goal, so the long way round is one longer.
        let distances = analysis.goal_distances(&start);
        let at = |x, y| distances[level.cell(x, y).0];
        assert_eq!(analysis.goal_distance(level.cell(2, 2)), Some(8));
        assert_eq!(at(2, 2), Some(9));
        assert_eq!(at(6, 6), None);
        assert_eq!(at(0, 0), None);
    }
}
