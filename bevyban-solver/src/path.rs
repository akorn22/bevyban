use crate::state::{Node, State};
use bevyban_core::{Direction, Pos, StaticLevel};
use fixedbitset::FixedBitSet;

pub(crate) struct PlayerPathfinder {
    queue: Vec<Pos>,
    parent: Vec<Pos>,
    parent_dir: Vec<Direction>,
    visited: Vec<u32>,

    path: Vec<Direction>,

    generation: u32,
}

impl PlayerPathfinder {
    pub(crate) fn new(map: &StaticLevel) -> Self {
        let size = map.width * map.height;

        Self {
            queue: Vec::with_capacity(size),
            parent: vec![Pos::default(); size],
            parent_dir: vec![Direction::Up; size],
            visited: vec![0; size],
            path: Vec::with_capacity(size),
            generation: 0,
        }
    }

    pub(crate) fn find(
        &mut self,
        map: &StaticLevel,
        boxes: &FixedBitSet,
        start: Pos,
        goal: Pos,
    ) -> PlayerPath<'_> {
        self.path.clear();

        if start == goal {
            return PlayerPath {
                path: &self.path,
                index: 0,
            };
        }

        self.generation = self.generation.wrapping_add(1);

        if self.generation == 0 {
            self.visited.fill(0);
            self.generation = 1;
        }

        let generation = self.generation;

        self.queue.clear();
        self.queue.push(start);
        self.visited[start.0] = generation;

        let mut head = 0;

        while head < self.queue.len() {
            let pos = self.queue[head];
            head += 1;

            for dir in Direction::DIRS {
                let Some(next) = pos.add_dir(dir, map.width, map.height) else {
                    continue;
                };

                if self.visited[next.0] == generation {
                    continue;
                }

                if map.walls.contains(next.0) || boxes.contains(next.0) {
                    continue;
                }

                self.visited[next.0] = generation;
                self.parent[next.0] = pos;
                self.parent_dir[next.0] = dir;

                if next == goal {
                    self.build_path(start, goal);

                    return PlayerPath {
                        path: &self.path,
                        index: 0,
                    };
                }

                self.queue.push(next);
            }
        }

        panic!("player cannot reach required position");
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
pub(crate) fn reconstruct_path(
    last_node: Option<usize>,
    final_state: &State,
    initial_player_pos: Pos,
    nodes: &[Node],
    map: &StaticLevel,
) -> Vec<Direction> {
    let Some(mut node_idx) = last_node else {
        return Vec::new();
    };

    let mut boxes = final_state.boxes().clone();
    let mut path = Vec::new();
    let mut pathfinder = PlayerPathfinder::new(map);

    let mut player;

    loop {
        let node = &nodes[node_idx];

        let box_before = node
            .from
            .add_dir(node.push, map.width, map.height)
            .expect("box position before push outside map");

        let box_after = box_before
            .add_dir(node.push, map.width, map.height)
            .expect("box position after push outside map");

        // Undo the push.
        path.push(node.push.opposite());

        boxes.set(box_after.0, false);
        boxes.set(box_before.0, true);

        player = node.from;

        // Find the movement between this push and its parent.
        let goal = match node.parent {
            Some(parent_idx) => {
                let parent = &nodes[parent_idx];

                parent
                    .from
                    .add_dir(parent.push, map.width, map.height)
                    .expect("parent player position outside map")
            }

            // For the root push, the previous player position is
            // the actual initial player position.
            None => initial_player_pos,
        };

        path.extend(pathfinder.find(map, &boxes, player, goal));

        match node.parent {
            Some(parent_idx) => {
                node_idx = parent_idx;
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
