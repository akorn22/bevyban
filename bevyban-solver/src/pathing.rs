//! Paths for single moves in the game, like walking to a clicked cell or
//! pushing one box to a target, as opposed to searching for a whole solution.

use crate::reach::path::PlayerPathfinder;
use bevyban_core::{Direction, Pos, StaticLevel};
use fixedbitset::FixedBitSet;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// The shortest walk from `from` to `to` with the boxes fixed, or `None` if
/// the player can't get there.
pub fn player_path(
    level: &StaticLevel,
    boxes: &FixedBitSet,
    from: Pos,
    to: Pos,
) -> Option<Vec<Direction>> {
    PlayerPathfinder::new(level)
        .find(level, boxes, from, to)
        .map(Iterator::collect)
}

/// The boxes the player can push right now, each with the moves to walk to
/// the nearest cell to push it from, nearest first. Every box path starts with
/// such a push, so these are the boxes that can go anywhere at all.
pub fn pushable_boxes(level: &StaticLevel, boxes: &FixedBitSet, player: Pos) -> Vec<(Pos, u32)> {
    let mut pathfinder = PlayerPathfinder::new(level);
    let distances = pathfinder.distances(level, boxes, player);
    let mut pushable: Vec<(Pos, u32)> = boxes
        .ones()
        .map(Pos)
        .filter_map(|cell| {
            Direction::DIRS
                .into_iter()
                .filter_map(|dir| {
                    let from = cell.add_dir(dir.opposite(), level.width, level.height)?;
                    let to = cell.add_dir(dir, level.width, level.height)?;
                    let free = !level.walls.contains(to.0) && !boxes.contains(to.0);
                    free.then(|| distances.to(from)).flatten()
                })
                .min()
                .map(|walk| (cell, walk))
        })
        .collect();
    pushable.sort_by_key(|&(cell, walk)| (walk, cell.0));
    pushable
}

/// Fewest pushes first, then fewest moves (pushes included).
pub type Cost = (u32, u32);

/// How the search first reached a node at its best cost.
#[derive(Debug, Clone, Copy)]
enum Origin {
    /// Walking there from the player's start.
    Start,
    /// Pushing the box from the previous cell in the node's direction.
    Push,
    /// Walking around the box from the side for this direction.
    Walk(Direction),
}

/// Every cell one box can be pushed to while the other boxes stay put, and
/// the cheapest way there: fewest pushes, then fewest moves.
///
/// Dijkstra's algorithm over nodes "box on a cell, player behind it ready to
/// push in a direction". A push moves the box one cell on; walking around
/// the box switches the direction at a cost of the walk's length.
/// see: https://en.wikipedia.org/wiki/Dijkstra%27s_algorithm
pub struct BoxPaths {
    width: usize,
    height: usize,
    /// The boxes except the moving one.
    others: FixedBitSet,
    player: Pos,
    start: Pos,
    /// Per node `cell * 4 + direction`: its best cost and how it was reached,
    /// if the search reached it.
    best: Vec<Option<(Cost, Origin)>>,
}

impl BoxPaths {
    /// Searches the pushes of the box on `start`, with the player on
    /// `player` and the other boxes from `boxes`.
    pub fn new(level: &StaticLevel, boxes: &FixedBitSet, player: Pos, start: Pos) -> Self {
        debug_assert!(boxes.contains(start.0), "no box to move on {start:?}");

        let mut others = boxes.clone();
        others.set(start.0, false);

        let mut paths = Self {
            width: level.width,
            height: level.height,
            others,
            player,
            start,
            best: vec![None; level.width * level.height * 4],
        };
        paths.search(level);
        paths
    }

    fn search(&mut self, level: &StaticLevel) {
        let mut pathfinder = PlayerPathfinder::new(level);
        let mut queue = BinaryHeap::new();
        // The other boxes plus the moving one where it currently is.
        let mut blocked = self.others.clone();

        blocked.insert(self.start.0);
        let distances = pathfinder.distances(level, &blocked, self.player);
        for dir in Direction::DIRS {
            if let Some(moves) = self.behind(self.start, dir).and_then(|s| distances.to(s)) {
                self.relax(&mut queue, self.start, dir, (0, moves), Origin::Start);
            }
        }
        blocked.set(self.start.0, false);

        while let Some(Reverse((cost, node))) = queue.pop() {
            let (cell, dir) = (Pos(node / 4), Direction::DIRS[node % 4]);
            if self.best[node].is_some_and(|(best, _)| cost > best) {
                continue;
            }

            let (pushes, moves) = cost;
            if let Some(to) = cell.add_dir(dir, self.width, self.height)
                && !level.walls.contains(to.0)
                && !self.others.contains(to.0)
            {
                self.relax(&mut queue, to, dir, (pushes + 1, moves + 1), Origin::Push);
            }

            // The player stands behind the box, so it's on the map.
            let player = self.behind(cell, dir).expect("the player is on the map");
            blocked.insert(cell.0);
            let distances = pathfinder.distances(level, &blocked, player);
            for side in Direction::DIRS {
                if side == dir {
                    continue;
                }
                if let Some(walk) = self.behind(cell, side).and_then(|s| distances.to(s)) {
                    self.relax(
                        &mut queue,
                        cell,
                        side,
                        (pushes, moves + walk),
                        Origin::Walk(dir),
                    );
                }
            }
            blocked.set(cell.0, false);
        }
    }

    fn relax(
        &mut self,
        queue: &mut BinaryHeap<Reverse<(Cost, usize)>>,
        cell: Pos,
        dir: Direction,
        cost: Cost,
        origin: Origin,
    ) {
        let node = cell.0 * 4 + dir.index();
        if self.best[node].is_none_or(|(best, _)| cost < best) {
            self.best[node] = Some((cost, origin));
            queue.push(Reverse((cost, node)));
        }
    }

    /// The cell the player pushes from to move a box on `cell` in `dir`.
    fn behind(&self, cell: Pos, dir: Direction) -> Option<Pos> {
        cell.add_dir(dir.opposite(), self.width, self.height)
    }

    /// The cheapest node with the box on `cell`.
    fn best_at(&self, cell: Pos) -> Option<(Cost, Direction)> {
        Direction::DIRS
            .into_iter()
            .filter_map(|dir| Some((self.best[cell.0 * 4 + dir.index()]?.0, dir)))
            .min_by_key(|&(cost, _)| cost)
    }

    /// The cheapest way to push the box to `cell` as `(pushes, moves)`, or
    /// `None` if it can't get there. Staying put costs nothing.
    pub fn cost(&self, cell: Pos) -> Option<Cost> {
        if cell == self.start {
            return Some((0, 0));
        }
        self.best_at(cell).map(|(cost, _)| cost)
    }

    /// Whether the box can be pushed to `cell`, which includes staying put.
    pub fn reachable(&self, cell: Pos) -> bool {
        cell == self.start || self.best_at(cell).is_some()
    }

    /// The cells the box can be pushed to, including where it is.
    pub fn targets(&self) -> impl Iterator<Item = Pos> + '_ {
        (0..self.width * self.height)
            .map(Pos)
            .filter(|&cell| self.reachable(cell))
    }

    /// The moves that push the box to `target`, or `None` if it can't get
    /// there. `level` must be the one the paths were searched on.
    pub fn path_to(&self, level: &StaticLevel, target: Pos) -> Option<Vec<Direction>> {
        if target == self.start {
            return Some(Vec::new());
        }
        let (_, mut dir) = self.best_at(target)?;

        // Walk back to the start node, collecting the legs.
        let mut legs = Vec::new();
        let mut cell = target;
        loop {
            let (_, origin) = self.best[cell.0 * 4 + dir.index()].expect("a reached node");
            legs.push((cell, dir, origin));
            match origin {
                Origin::Start => break,
                Origin::Push => {
                    cell = self.behind(cell, dir).expect("the box came from the map");
                }
                Origin::Walk(from) => dir = from,
            }
        }

        let mut pathfinder = PlayerPathfinder::new(level);
        let mut blocked = self.others.clone();
        let mut path = Vec::new();
        for &(cell, dir, origin) in legs.iter().rev() {
            let player = self.behind(cell, dir).expect("the player is on the map");
            let walk_from = match origin {
                Origin::Start => self.player,
                Origin::Push => {
                    path.push(dir);
                    continue;
                }
                Origin::Walk(from) => self.behind(cell, from).expect("the player is on the map"),
            };
            blocked.insert(cell.0);
            path.extend(
                pathfinder
                    .find(level, &blocked, walk_from, player)
                    .expect("the search walked there"),
            );
            blocked.set(cell.0, false);
        }
        Some(path)
    }
}

#[cfg(test)]
mod tests {
    use super::{BoxPaths, Cost, player_path, pushable_boxes};
    use bevyban_core::{Direction, MoveState, MoveType, Pos, StaticLevel, parse_sok};
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;

    fn level(text: &str) -> (StaticLevel, MoveState) {
        parse_sok(text).unwrap()[0].to_solver_level()
    }

    fn cell(level: &StaticLevel, x: usize, y: usize) -> Pos {
        Pos(y * level.width + x)
    }

    /// Plays `path`, returning the end state and its `(pushes, moves)`.
    fn play(level: &StaticLevel, start: &MoveState, path: &[Direction]) -> (MoveState, Cost) {
        let mut state = start.clone();
        let mut pushes = 0;
        for &dir in path {
            if state.move_player(dir, level).expect("a legal step") == MoveType::Push {
                pushes += 1;
            }
        }
        (state, (pushes, path.len() as u32))
    }

    /// The cheapest `(pushes, moves)` to get the box from `from` to every
    /// cell, by Dijkstra over raw (player, box) states, one step at a time.
    fn oracle(level: &StaticLevel, start: &MoveState, from: Pos) -> Vec<Option<Cost>> {
        let size = level.width * level.height;
        let mut others = start.boxes.clone();
        others.set(from.0, false);
        let free = |c: Pos| !level.walls.contains(c.0) && !others.contains(c.0);

        let mut best: Vec<Option<Cost>> = vec![None; size * size];
        let mut queue = BinaryHeap::new();
        let first = start.player.0 * size + from.0;
        best[first] = Some((0, 0));
        queue.push(Reverse(((0, 0), first)));

        while let Some(Reverse(((pushes, moves), state))) = queue.pop() {
            if best[state].is_some_and(|b| (pushes, moves) > b) {
                continue;
            }
            let (player, boxed) = (Pos(state / size), Pos(state % size));
            for dir in Direction::DIRS {
                let Some(to) = player.add_dir(dir, level.width, level.height) else {
                    continue;
                };
                if !free(to) {
                    continue;
                }
                let next = if to == boxed {
                    let Some(pushed) = to.add_dir(dir, level.width, level.height) else {
                        continue;
                    };
                    if !free(pushed) {
                        continue;
                    }
                    (to.0 * size + pushed.0, (pushes + 1, moves + 1))
                } else {
                    (to.0 * size + boxed.0, (pushes, moves + 1))
                };
                if best[next.0].is_none_or(|b| next.1 < b) {
                    best[next.0] = Some(next.1);
                    queue.push(Reverse((next.1, next.0)));
                }
            }
        }

        (0..size)
            .map(|target| {
                (0..size)
                    .filter_map(|player| best[player * size + target])
                    .min()
            })
            .collect()
    }

    /// Checks every box's paths against the oracle: the same cells, and
    /// legal paths of the same cost that leave the other boxes alone.
    fn check_against_oracle(text: &str) {
        let (level, start) = level(text);
        for from in start.boxes.ones().map(Pos) {
            let paths = BoxPaths::new(&level, &start.boxes, start.player, from);
            let expected = oracle(&level, &start, from);

            for target in (0..level.width * level.height).map(Pos) {
                let path = paths.path_to(&level, target);
                assert_eq!(paths.reachable(target), path.is_some());
                let Some(path) = path else {
                    assert_eq!(expected[target.0], None, "box {from:?} to {target:?}");
                    continue;
                };

                let (end, cost) = play(&level, &start, &path);
                assert_eq!(Some(cost), expected[target.0], "box {from:?} to {target:?}");
                let mut boxes = start.boxes.clone();
                boxes.set(from.0, false);
                boxes.insert(target.0);
                assert_eq!(end.boxes, boxes);
            }
        }
    }

    #[test]
    fn pushes_straight_without_walking() {
        let (level, start) = level(
            "\
#######
#@$  .#
#######
",
        );
        let paths = BoxPaths::new(&level, &start.boxes, start.player, cell(&level, 2, 1));
        let target = cell(&level, 5, 1);
        assert_eq!(
            paths.path_to(&level, target),
            Some(vec![Direction::Right; 3])
        );
        assert!(!paths.reachable(cell(&level, 1, 1)));
    }

    #[test]
    fn staying_put_is_an_empty_path() {
        let (level, start) = level(
            "\
#####
#@$.#
#####
",
        );
        let from = cell(&level, 2, 1);
        let paths = BoxPaths::new(&level, &start.boxes, start.player, from);
        assert_eq!(paths.path_to(&level, from), Some(Vec::new()));
    }

    #[test]
    fn a_box_the_player_cant_reach_stays_put() {
        let (level, start) = level(
            "\
#######
#@#$ .#
#######
",
        );
        let from = cell(&level, 3, 1);
        let paths = BoxPaths::new(&level, &start.boxes, start.player, from);
        assert_eq!(paths.targets().collect::<Vec<_>>(), vec![from]);
    }

    #[test]
    fn matches_the_oracle_in_an_open_room() {
        check_against_oracle(
            "\
#######
#     #
# $$  #
#@ #  #
#   . #
#  .  #
#######
",
        );
    }

    #[test]
    fn matches_the_oracle_around_obstacles() {
        // Microban 1.
        check_against_oracle(
            "\
####
# .#
#  ###
#*@  #
#  $ #
#  ###
####
",
        );
        // Microban 2.
        check_against_oracle(
            "\
######
#    #
# #@ #
# $* #
# .* #
#    #
######
",
        );
    }

    #[test]
    fn costs_match_the_paths() {
        let (level, start) = level(
            "\
#######
#     #
# $$  #
#@ #  #
#   . #
#  .  #
#######
",
        );
        for from in start.boxes.ones().map(Pos) {
            let paths = BoxPaths::new(&level, &start.boxes, start.player, from);
            assert_eq!(paths.cost(from), Some((0, 0)));
            for target in paths.targets() {
                let path = paths.path_to(&level, target).unwrap();
                assert_eq!(paths.cost(target), Some(play(&level, &start, &path).1));
            }
        }
    }

    #[test]
    fn pushable_boxes_are_nearest_first() {
        // The box at the right is walled in, the one below is nearer than
        // the one in the middle.
        let (level, start) = level(
            "\
########
#@  $ $#
#$     #
#.. .  #
########
",
        );
        assert_eq!(
            pushable_boxes(&level, &start.boxes, start.player),
            vec![(cell(&level, 1, 2), 0), (cell(&level, 4, 1), 2)]
        );
    }

    #[test]
    fn player_path_walks_around_boxes() {
        let (level, start) = level(
            "\
#####
#@$ #
#   #
# . #
#####
",
        );
        let to = cell(&level, 3, 1);
        let path = player_path(&level, &start.boxes, start.player, to).unwrap();
        let (end, (pushes, moves)) = play(&level, &start, &path);
        assert_eq!((end.player, pushes, moves), (to, 0, 4));
    }

    #[test]
    fn player_path_fails_when_walled_off() {
        let (level, start) = level(
            "\
#######
#@#$ .#
#######
",
        );
        let to = cell(&level, 4, 1);
        assert_eq!(player_path(&level, &start.boxes, start.player, to), None);
    }
}
