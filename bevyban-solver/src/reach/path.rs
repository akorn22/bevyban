use crate::state::State;
use crate::state::tree::{NodeId, SearchTree};
use bevyban_core::pathing::PlayerPathfinder;
use bevyban_core::{Direction, Pos, StaticLevel};

/// Turns the chain of pushes ending at `last_node` into the full move list.
/// Walks backwards from the final state, undoing the pushes, so it collects
/// the steps reversed and opposite, and turns them around at the end.
pub(crate) fn reconstruct_path<T>(
    last_node: Option<NodeId>,
    final_state: &State,
    initial_player_pos: Pos,
    nodes: &SearchTree<T>,
    map: &StaticLevel,
) -> Vec<Direction> {
    let Some(mut node_id) = last_node else {
        return Vec::new();
    };

    let mut boxes = final_state.boxes().clone();
    let mut path = Vec::new();
    let mut pathfinder = PlayerPathfinder::new(map);

    let mut player;

    // `pos` moved `steps` cells in `dir`.
    let walk = |pos: Pos, dir: Direction, steps: u8| {
        (0..steps).fold(pos, |pos, _| {
            map.neighbour(pos, dir)
                .expect("pushing should not leave the map")
        })
    };

    loop {
        let node = &nodes[node_id];

        let box_before = walk(node.from(), node.push(), 1);
        let box_after = walk(box_before, node.push(), node.pushes().get());

        path.extend(std::iter::repeat_n(
            node.push().opposite(),
            node.pushes().get().into(),
        ));

        boxes.set(box_after.0, false);
        boxes.set(box_before.0, true);

        player = node.from();

        // Find the movement between these pushes and the parent's: the
        // parent's player ended where its box was before the last push.
        let goal = match node.parent() {
            Some(parent_id) => {
                let parent = &nodes[parent_id];
                walk(parent.from(), parent.push(), parent.pushes().get())
            }

            None => initial_player_pos,
        };

        path.extend(
            pathfinder
                .find(map, &boxes, player, goal)
                .expect("the player reached the parent's position before"),
        );

        match node.parent() {
            Some(parent_id) => {
                node_id = parent_id;
            }

            None => break,
        }
    }

    path.reverse();
    for dir in &mut path {
        *dir = dir.opposite();
    }
    path
}

#[cfg(test)]
mod tests {
    use super::reconstruct_path;
    use crate::level::LevelData;
    use crate::state::State;
    use crate::state::expand::Successor;
    use crate::state::tree::SearchTree;
    use crate::test_helper::level;
    use crate::validate::validate_solution;
    use bevyban_core::{Direction, Pos};
    use std::num::NonZeroU8;
    use std::sync::Arc;

    #[test]
    fn nodes_with_several_pushes_reconstruct_a_valid_solution() {
        // Push the upper box 3 cells right, walk around to the lower box and
        // push it 2 cells right.
        let (level, start) = level(
            "\
########
#@$  . #
#  $ . #
#      #
########
",
        );
        let data = Arc::new(LevelData::new(&level));
        let mut state = State::from_movestate(&start, &data.zobrist, start.player);
        let mut tree = SearchTree::new(Arc::clone(&data), &state, ()).unwrap();

        let mut parent = None;
        for (from, box_from, box_to, pushes) in [
            (level.cell(1, 1), level.cell(2, 1), level.cell(5, 1), 3),
            (level.cell(2, 2), level.cell(3, 2), level.cell(5, 2), 2),
        ] {
            state.move_box(box_from, box_to, &data.zobrist);
            state.set_canonical_player(Pos(box_to.0 - 1), &data.zobrist);
            let successor = Successor {
                push: Direction::Right,
                pushes: NonZeroU8::new(pushes).unwrap(),
                from,
                box_from,
                box_to,
                player: state.canonical_player(),
                hash: state.zobrist,
            };
            parent = tree.insert(parent, &successor, (), |_| false);
            assert!(parent.is_some());
        }

        let path = reconstruct_path(parent, &state, start.player, &tree, &level);

        // Walking from (4, 1) to (2, 2) takes 3 moves.
        assert_eq!(validate_solution(&level, &start, &path), Some((3, 5)));
    }
}
