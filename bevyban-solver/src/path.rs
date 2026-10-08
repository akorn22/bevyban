pub(crate) struct PlayerPathfinder {
    queue: Vec<Pos>,
    parent: Vec<Pos>,
    parent_dir: Vec<Direction>,
    visited: Vec<u32>,

    path: Vec<Direction>,

    generation: u32,
}
use crate::common::DIRS;
use bevyban_core::{Direction, Pos, StaticLevel};
use fixedbitset::FixedBitSet;

impl PlayerPathfinder {
    pub(crate) fn new(map: &StaticLevel) -> Self {
        let size = map.width * map.height;

        Self {
            queue: Vec::with_capacity(size),
            parent: vec![Pos::default(); size],
            parent_dir: vec![Direction::UP; size],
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

            for dir in DIRS {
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
