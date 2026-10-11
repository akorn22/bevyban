use bevyban_core::{Direction, Pos, StaticLevel};
use fixedbitset::FixedBitSet;
use std::collections::VecDeque;

/// Marks cells that can't reach any goal in `goal_distances`.
pub(crate) const UNREACHABLE: u32 = u32::MAX;

/// For every cell, the fewest pushes needed to move a box from it onto the
/// nearest goal, ignoring other boxes and assuming the player can reach any
/// side of the box. `UNREACHABLE` cells are dead squares: a box there makes
/// the state unsolvable ("simple deadlock").
///
/// Computed by pulling boxes backwards from all goals at once, so each cell
/// gets the distance to its nearest goal.
/// see: http://sokobano.de/wiki/index.php?title=How_to_detect_deadlocks#Detecting_simple_deadlocks
/// see: http://sokobano.de/wiki/index.php?title=Solver#Simple_Lower_Bound
pub(crate) fn compute_goal_distances(map: &StaticLevel) -> Vec<u32> {
    pull_distances(map, map.goals.ones())
}

/// Like `compute_goal_distances`, but only towards `goal`.
pub(crate) fn compute_distances_to(map: &StaticLevel, goal: usize) -> Vec<u32> {
    pull_distances(map, [goal])
}

/// Pushes from each cell to the nearest of `targets`, found by pulling boxes
/// backwards from all of them at once (a multi-source BFS).
fn pull_distances(map: &StaticLevel, targets: impl IntoIterator<Item = usize>) -> Vec<u32> {
    let size = map.width * map.height;

    let mut distances = vec![UNREACHABLE; size];
    let mut queue = VecDeque::new();

    for target in targets {
        distances[target] = 0;
        queue.push_back(target);
    }

    while let Some(box_pos) = queue.pop_front() {
        for dir in Direction::DIRS {
            // In the forward direction:
            //
            // player -> box -> destination
            //
            // So if `box_pos` is the destination, the previous
            // box position is behind it and the player needs to
            // stand beyond it.

            let Some(box_from) = Pos(box_pos).add_dir(-dir, map.width, map.height) else {
                continue;
            };

            let Some(player_from) = box_from.add_dir(-dir, map.width, map.height) else {
                continue;
            };

            if map.walls.contains(box_from.0) || map.walls.contains(player_from.0) {
                continue;
            }

            if distances[box_from.0] == UNREACHABLE {
                distances[box_from.0] = distances[box_pos] + 1;
                queue.push_back(box_from.0);
            }
        }
    }

    distances
}

/// The cells of `distances` from which a goal can be reached.
pub(crate) fn live_squares(distances: &[u32]) -> FixedBitSet {
    let mut live = FixedBitSet::with_capacity(distances.len());
    for (cell, &distance) in distances.iter().enumerate() {
        live.set(cell, distance != UNREACHABLE);
    }
    live
}
