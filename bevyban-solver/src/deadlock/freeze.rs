use crate::level::LevelData;
use crate::level::ring;
use bevyban_core::Direction;
use fixedbitset::FixedBitSet;

/// Detects freeze deadlocks: boxes that can never be pushed again because
/// walls, dead squares and other such boxes block them along both axes, with
/// at least one of them off a goal.
///
/// A box is blocked along an axis if, on that axis, it has a wall on either
/// side, dead squares on both sides, or a neighbouring box that is blocked
/// along the other axis. The neighbour only needs checking along the other
/// axis because along this one it is held by the box being checked.
///
/// The recursion treats the boxes on its current path as blocked. That is
/// sound because a successful check describes a set of boxes that block each
/// other: each one is blocked along its checked axis by walls, dead squares or
/// boxes of the set, and along the other axis by the box that checked it, so
/// none of them can move first. A box leaves the path when its check returns,
/// so a box that turned out not to be blocked is never assumed to be.
/// see: http://sokobano.de/wiki/index.php?title=How_to_detect_deadlocks#Detecting_freeze_deadlocks
#[derive(Default)]
pub(crate) struct FreezeCheck {
    /// Boxes whose check is in progress.
    path: Vec<usize>,
}

impl FreezeCheck {
    /// Whether the box on `cell`, which was just pushed there, is now frozen
    /// together with boxes of which at least one is off a goal.
    pub(crate) fn check_for_deadlock(
        &mut self,
        data: &LevelData,
        boxes: &FixedBitSet,
        cell: usize,
    ) -> bool {
        debug_assert!(self.path.is_empty());
        let mut check = Check {
            data,
            boxes,
            path: &mut self.path,
        };

        let Some(off_goal_vertically) = check.blocked(cell, Axis::Vertical) else {
            return false;
        };
        let Some(off_goal_horizontally) = check.blocked(cell, Axis::Horizontal) else {
            return false;
        };
        off_goal_vertically || off_goal_horizontally
    }
}

#[derive(Clone, Copy)]
enum Axis {
    Vertical,
    Horizontal,
}

impl Axis {
    /// Ring slots of the two neighbours along this axis.
    fn sides(self) -> [usize; 2] {
        match self {
            Self::Vertical => [ring::slot(Direction::Up), ring::slot(Direction::Down)],
            Self::Horizontal => [ring::slot(Direction::Left), ring::slot(Direction::Right)],
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Vertical => Self::Horizontal,
            Self::Horizontal => Self::Vertical,
        }
    }
}

struct Check<'a> {
    data: &'a LevelData,
    boxes: &'a FixedBitSet,
    path: &'a mut Vec<usize>,
}

impl Check<'_> {
    /// `None` if the box on `cell` may still move along `axis`. Otherwise,
    /// whether it or any box blocking it is off a goal.
    fn blocked(&mut self, cell: usize, axis: Axis) -> Option<bool> {
        let off_goal = !self.data.level.goals.contains(cell);
        let free = self.data.ring.static_free[cell];
        let [a, b] = axis.sides();

        // A wall on either side.
        if free & (1 << a) == 0 || free & (1 << b) == 0 {
            return Some(off_goal);
        }

        // Dead squares on both sides: moving the box would be a deadlock too.
        let neighbours = [
            self.data.ring.idx[cell][a] as usize,
            self.data.ring.idx[cell][b] as usize,
        ];
        let live = &self.data.goal_reachable;
        if !live.contains(neighbours[0]) && !live.contains(neighbours[1]) {
            return Some(off_goal);
        }

        // A neighbouring box that is blocked along the other axis.
        self.path.push(cell);
        let mut result = None;
        for neighbour in neighbours {
            if !self.boxes.contains(neighbour) {
                continue;
            }
            if self.path.contains(&neighbour) {
                result = Some(off_goal);
                break;
            }
            if let Some(off_goal_beyond) = self.blocked(neighbour, axis.other()) {
                result = Some(off_goal || off_goal_beyond);
                break;
            }
        }
        self.path.pop();

        result
    }
}

#[cfg(test)]
mod tests {
    use super::FreezeCheck;
    use crate::level::LevelData;
    use bevyban_core::parse_sok;

    /// Whether the box marked `*` (otherwise a box on a goal in XSB) is in a
    /// freeze deadlock, as if it had just been pushed there. The test levels
    /// use `*` for nothing else.
    fn is_deadlock(xsb: &str) -> bool {
        let marked = xsb
            .lines()
            .enumerate()
            .find_map(|(y, line)| line.find('*').map(|x| (x, y)))
            .expect("one box is marked with *");
        let levels = parse_sok(&xsb.replace('*', "$")).unwrap();
        let (level, start) = levels[0].to_solver_level();
        let data = LevelData::new(&level);
        let cell = marked.1 * level.width + marked.0;
        assert!(start.boxes.contains(cell));
        // A search never puts boxes on dead squares.
        assert!(start.boxes.ones().all(|b| data.goal_reachable.contains(b)));

        FreezeCheck::default().check_for_deadlock(&data, &start.boxes, cell)
    }

    #[test]
    fn free_box_is_not_frozen() {
        assert!(!is_deadlock(
            "\
#######
#.    #
#  *  #
#   @ #
#######
"
        ));
    }

    #[test]
    fn box_against_wall_can_still_slide() {
        // Blocked vertically by the wall, but free horizontally.
        assert!(!is_deadlock(
            "\
#######
#. *  #
#   @ #
#######
"
        ));
    }

    #[test]
    fn two_boxes_along_a_wall_are_frozen() {
        // The goals on the top row keep it live, so only the boxes block.
        assert!(is_deadlock(
            "\
##########
#.  $*  .#
#   @    #
##########
"
        ));
    }

    #[test]
    fn frozen_boxes_on_goals_are_fine() {
        // `*` is a box on a goal in XSB, so this level is parsed directly.
        let levels = parse_sok(
            "\
#######
#  ** #
#  @  #
#######
",
        )
        .unwrap();
        let (level, start) = levels[0].to_solver_level();
        let data = LevelData::new(&level);
        let cell = level.width + 4;

        assert!(!FreezeCheck::default().check_for_deadlock(&data, &start.boxes, cell));
    }

    #[test]
    fn square_of_boxes_is_frozen() {
        assert!(is_deadlock(
            "\
########
#.     #
#  $$  #
#  $*  #
#     .#
#..  @ #
########
"
        ));
    }

    #[test]
    fn chain_ending_at_a_wall_is_frozen() {
        // The pushed box is held vertically by the wall above it, and
        // horizontally by the box to its left. That one is held vertically by
        // the box below it, which is held horizontally by the wall to its left.
        assert!(is_deadlock(
            "\
#########
#.  #  .#
#  $*   #
# #$  $ #
#.    @.#
#########
"
        ));
    }

    #[test]
    fn chain_with_a_free_end_is_not_frozen() {
        // The same, but the last box can still move sideways.
        assert!(!is_deadlock(
            "\
#########
#.  #  .#
#  $*   #
#  $  $ #
#.    @.#
#########
"
        ));
    }
}
