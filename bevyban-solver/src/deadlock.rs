use bevyban_core::{Direction, Pos, StaticLevel};
use fixedbitset::FixedBitSet;
use std::collections::VecDeque;

/// Cells from which a box can still be pushed onto some goal, ignoring other
/// boxes. A box outside this set makes the state unsolvable ("simple deadlock").
/// see: http://sokobano.de/wiki/index.php?title=How_to_detect_deadlocks#Detecting_simple_deadlocks
pub(crate) fn compute_statically_possible_squares(map: &StaticLevel) -> FixedBitSet {
    let size = map.width * map.height;

    let mut reachable = FixedBitSet::with_capacity(size);
    let mut queue = VecDeque::new();

    for goal in map.goals.ones() {
        reachable.insert(goal);
        queue.push_back(goal);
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

            if !reachable.contains(box_from.0) {
                reachable.insert(box_from.0);
                queue.push_back(box_from.0);
            }
        }
    }

    reachable
}
