use crate::reach::stamps::Stamps;
use crate::state::State;
use crate::state::tree::{NodeId, SearchTree};
use bevyban_core::{Direction, Pos, StaticLevel};
use fixedbitset::FixedBitSet;

/// Shortest player walk between two cells with the boxes fixed, used to fill
/// in the moves between pushes when reconstructing a solution.
/// see: https://en.wikipedia.org/wiki/Breadth-first_search
pub(crate) struct PlayerPathfinder {
    queue: Vec<Pos>,
    parent: Vec<Pos>,
    parent_dir: Vec<Direction>,
    visited: Stamps,
    /// Moves from the start, for cells marked in `visited` by `distances`.
    distance: Vec<u32>,

    path: Vec<Direction>,
}

impl PlayerPathfinder {
    pub(crate) fn new(map: &StaticLevel) -> Self {
        let size = map.width * map.height;

        Self {
            queue: Vec::with_capacity(size),
            parent: vec![Pos::default(); size],
            parent_dir: vec![Direction::Up; size],
            visited: Stamps::new(size),
            distance: vec![0; size],
            path: Vec::with_capacity(size),
        }
    }

    pub(crate) fn find(
        &mut self,
        map: &StaticLevel,
        boxes: &FixedBitSet,
        start: Pos,
        goal: Pos,
    ) -> Option<PlayerPath<'_>> {
        self.path.clear();

        if start == goal {
            return Some(PlayerPath {
                path: &self.path,
                index: 0,
            });
        }

        self.visited.next();

        self.queue.clear();
        self.queue.push(start);
        self.visited.mark(start.0);

        let mut head = 0;

        while head < self.queue.len() {
            let pos = self.queue[head];
            head += 1;

            for dir in Direction::DIRS {
                let Some(next) = pos.add_dir(dir, map.width, map.height) else {
                    continue;
                };

                if self.visited.is_marked(next.0) {
                    continue;
                }

                if map.walls.contains(next.0) || boxes.contains(next.0) {
                    continue;
                }

                self.visited.mark(next.0);
                self.parent[next.0] = pos;
                self.parent_dir[next.0] = dir;

                if next == goal {
                    self.build_path(start, goal);

                    return Some(PlayerPath {
                        path: &self.path,
                        index: 0,
                    });
                }

                self.queue.push(next);
            }
        }

        None
    }

    /// Walking distances from `start` to every cell the player can reach with
    /// the boxes fixed, by the same breadth-first search as `find`.
    pub(crate) fn distances(
        &mut self,
        map: &StaticLevel,
        boxes: &FixedBitSet,
        start: Pos,
    ) -> Distances<'_> {
        self.visited.next();

        self.queue.clear();
        self.queue.push(start);
        self.visited.mark(start.0);
        self.distance[start.0] = 0;

        let mut head = 0;

        while head < self.queue.len() {
            let pos = self.queue[head];
            head += 1;

            for dir in Direction::DIRS {
                let Some(next) = pos.add_dir(dir, map.width, map.height) else {
                    continue;
                };

                if self.visited.is_marked(next.0)
                    || map.walls.contains(next.0)
                    || boxes.contains(next.0)
                {
                    continue;
                }

                self.visited.mark(next.0);
                self.distance[next.0] = self.distance[pos.0] + 1;
                self.queue.push(next);
            }
        }

        Distances {
            distance: &self.distance,
            visited: &self.visited,
        }
    }

    fn build_path(&mut self, start: Pos, goal: Pos) {
        let mut pos = goal;

        while pos != start {
            self.path.push(self.parent_dir[pos.0]);
            pos = self.parent[pos.0];
        }

        self.path.reverse();
    }
}

/// The result of `PlayerPathfinder::distances`.
pub(crate) struct Distances<'a> {
    distance: &'a [u32],
    visited: &'a Stamps,
}

impl Distances<'_> {
    /// Moves to walk to `cell`, or `None` if the player can't get there.
    #[inline]
    pub(crate) fn to(&self, cell: Pos) -> Option<u32> {
        self.visited
            .is_marked(cell.0)
            .then(|| self.distance[cell.0])
    }
}

pub(crate) struct PlayerPath<'a> {
    path: &'a [Direction],
    index: usize,
}

impl Iterator for PlayerPath<'_> {
    type Item = Direction;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let dir = self.path.get(self.index).copied()?;
        self.index += 1;
        Some(dir)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.path.len() - self.index;
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for PlayerPath<'_> {}

/// Turns the chain of pushes ending at `last_node` into the full move list,
/// walking backwards from the final state.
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
            pos.add_dir(dir, map.width, map.height)
                .expect("pushing should not leave the map")
        })
    };

    loop {
        let node = &nodes[node_id];

        let box_before = walk(node.from(), node.push(), 1);
        let box_after = walk(box_before, node.push(), node.pushes().get());

        // Undo the pushes.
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

            // For the root push, the previous player position is
            // the actual initial player position.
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

    // Reconstruction was backwards.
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
    use crate::validate::validate_solution;
    use bevyban_core::{Direction, Pos, parse_sok};
    use std::num::NonZeroU8;
    use std::sync::Arc;

    #[test]
    fn nodes_with_several_pushes_reconstruct_a_valid_solution() {
        // Push the upper box 3 cells right, walk around to the lower box and
        // push it 2 cells right.
        let levels = parse_sok(
            "\
########
#@$  . #
#  $ . #
#      #
########
",
        )
        .unwrap();
        let (level, start) = levels[0].to_solver_level();
        let data = Arc::new(LevelData::new(&level));
        let mut state = State::from_movestate(&start, &data.zobrist, start.player);
        let mut tree = SearchTree::new(Arc::clone(&data), &state, ()).unwrap();

        let cell = |x: usize, y: usize| Pos(y * level.width + x);
        let mut parent = None;
        for (from, box_from, box_to, pushes) in [
            (cell(1, 1), cell(2, 1), cell(5, 1), 3),
            (cell(2, 2), cell(3, 2), cell(5, 2), 2),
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
