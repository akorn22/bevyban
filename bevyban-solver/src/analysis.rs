//! What the solver knows about a level and a position, for showing it to the
//! player: dead squares and push distances, frozen boxes, PI-corrals and the
//! box-goal matching behind the lower bound.

use crate::deadlock::dead_squares::UNREACHABLE;
use crate::deadlock::freeze::FreezeCheck;
use crate::heuristic::{Heuristic, MinMatching};
use crate::level::LevelData;
use crate::reach::ScratchBuffer;
use crate::reach::corral::CorralFinder;
use crate::state::State;
use bevyban_core::{MoveState, Pos, StaticLevel};

/// The solver's view of one level, with buffers for analysing its positions.
pub struct Analysis {
    data: LevelData,
    /// The goal cells, in the order of the matching's goal columns.
    goals: Vec<Pos>,
    matching: MinMatching,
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
/// box's push distance to the goal with the other boxes ignored. See
/// `MinMatching`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matching {
    pub pairs: Vec<Pair>,
    /// The pairs' pushes summed: no solution takes fewer pushes.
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
        let data = LevelData::new(level);
        let size = data.size();
        Self {
            goals: level.goals.ones().map(Pos).collect(),
            matching: MinMatching::new(&data),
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
            .filter(|&cell| {
                self.freeze
                    .check_for_deadlock(&self.data, &state.boxes, cell)
            })
            .map(Pos)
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
            .iter()
            .map(|&cell| Pos(cell))
            .collect();
        let mut cells: Vec<Pos> = self.corral.cells().map(Pos).collect();
        cells.sort_unstable_by_key(|cell| cell.0);
        Some(Corral { cells, boxes })
    }

    /// The position's box-goal matching, or `None` if no assignment gets
    /// every box onto its own goal: a deadlock.
    pub fn matching(&mut self, state: &MoveState) -> Option<Matching> {
        let state = State::from_movestate(state, &self.data.zobrist, state.player);
        let lower_bound = self.matching.evaluate(&state)?;
        let pairs = self
            .matching
            .assignment()
            .map(|(cell, goal, pushes)| Pair {
                box_at: Pos(cell),
                goal: self.goals[goal],
                pushes,
            })
            .collect();
        Some(Matching { pairs, lower_bound })
    }
}

#[cfg(test)]
mod tests {
    use super::{Analysis, Corral, Pair};
    use bevyban_core::{MoveState, Pos, StaticLevel, parse_sok};

    fn analyse(xsb: &str) -> (StaticLevel, MoveState, Analysis) {
        let (level, start) = parse_sok(xsb).unwrap()[0].to_solver_level();
        let analysis = Analysis::new(&level);
        (level, start, analysis)
    }

    fn cell(level: &StaticLevel, x: usize, y: usize) -> Pos {
        Pos(y * level.width + x)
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
            assert!(dead.contains(&cell(&level, x, y)), "({x}, {y})");
        }
        assert_eq!(analysis.goal_distance(cell(&level, 3, 2)), Some(0));
        assert_eq!(analysis.goal_distance(cell(&level, 2, 2)), Some(1));
        assert_eq!(analysis.goal_distance(cell(&level, 1, 1)), None);
        assert_eq!(analysis.goal_distance(cell(&level, 0, 0)), None);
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
            vec![cell(&level, 4, 1), cell(&level, 5, 1)]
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
                cells: vec![cell(&level, 5, 2)],
                boxes: vec![cell(&level, 4, 2)],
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
        assert_eq!(matching.lower_bound, 6);
        let mut pairs = matching.pairs;
        pairs.sort_by_key(|pair| pair.box_at.0);
        assert_eq!(
            pairs,
            vec![
                Pair {
                    box_at: cell(&level, 2, 1),
                    goal: cell(&level, 1, 1),
                    pushes: 1,
                },
                Pair {
                    box_at: cell(&level, 3, 1),
                    goal: cell(&level, 8, 1),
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
            cells.iter().map(|&(x, y)| cell(&level, x, y)).collect()
        };
        assert_eq!(analysis.dead_squares().count(), 9);
        assert_eq!(analysis.frozen_boxes(&start), at(&[(4, 1), (5, 1)]));
        let corral = analysis.pi_corral(&start).unwrap();
        assert_eq!(corral.boxes, at(&[(8, 4), (6, 6)]));
        assert_eq!(corral.cells.len(), 10);
        assert_eq!(analysis.matching(&start).unwrap().lower_bound, 21);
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
}
