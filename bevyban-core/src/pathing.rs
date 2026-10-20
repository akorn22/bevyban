//! Paths for single moves, like walking to a cell, as opposed to searching
//! for a whole solution.

use crate::stamps::Stamps;
use crate::{Direction, Pos, StaticLevel};
use fixedbitset::FixedBitSet;

/// Shortest player walks with the boxes fixed, between two cells or from one
/// cell to all others. Keeps its buffers between searches.
/// see: https://en.wikipedia.org/wiki/Breadth-first_search
pub struct PlayerPathfinder {
    queue: Vec<Pos>,
    parent: Vec<Pos>,
    parent_dir: Vec<Direction>,
    visited: Stamps,
    /// Moves from the start, for cells marked in `visited`.
    distance: Vec<u32>,

    path: Vec<Direction>,
}

impl PlayerPathfinder {
    pub fn new(map: &StaticLevel) -> Self {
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

    pub fn find(
        &mut self,
        map: &StaticLevel,
        boxes: &FixedBitSet,
        start: Pos,
        goal: Pos,
    ) -> Option<PlayerPath<'_>> {
        self.path.clear();

        if start != goal {
            if !self.search(map, boxes, start, Some(goal)) {
                return None;
            }
            self.build_path(start, goal);
        }

        Some(PlayerPath {
            path: &self.path,
            index: 0,
        })
    }

    /// Walking distances from `start` to every cell the player can reach with
    /// the boxes fixed.
    pub fn distances(
        &mut self,
        map: &StaticLevel,
        boxes: &FixedBitSet,
        start: Pos,
    ) -> Distances<'_> {
        self.search(map, boxes, start, None);

        Distances {
            distance: &self.distance,
            visited: &self.visited,
        }
    }

    /// Breadth-first search from `start` over the cells the player can walk
    /// to with the boxes fixed, recording for each cell its distance and the
    /// step that reached it. Stops once it reaches `goal`, and returns
    /// whether it did.
    fn search(
        &mut self,
        map: &StaticLevel,
        boxes: &FixedBitSet,
        start: Pos,
        goal: Option<Pos>,
    ) -> bool {
        self.visited.next();

        self.queue.clear();
        self.queue.push(start);
        self.visited.mark(start);
        self.distance[start.0] = 0;

        let mut head = 0;

        while head < self.queue.len() {
            let pos = self.queue[head];
            head += 1;

            for dir in Direction::DIRS {
                let Some(next) = map.neighbour(pos, dir) else {
                    continue;
                };

                if self.visited.is_marked(next)
                    || map.walls.contains(next.0)
                    || boxes.contains(next.0)
                {
                    continue;
                }

                self.visited.mark(next);
                self.parent[next.0] = pos;
                self.parent_dir[next.0] = dir;
                self.distance[next.0] = self.distance[pos.0] + 1;

                if Some(next) == goal {
                    return true;
                }

                self.queue.push(next);
            }
        }

        false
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
pub struct Distances<'a> {
    distance: &'a [u32],
    visited: &'a Stamps,
}

impl Distances<'_> {
    /// Moves to walk to `cell`, or `None` if the player can't get there.
    #[inline]
    pub fn to(&self, cell: Pos) -> Option<u32> {
        self.visited.is_marked(cell).then(|| self.distance[cell.0])
    }
}

/// The steps of a walk found by `PlayerPathfinder::find`.
pub struct PlayerPath<'a> {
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
