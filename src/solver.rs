use crate::resources::{MoveState, Pos, StaticLevel};
use bevy::math::IVec2;
use bevy::platform::collections::HashMap;
use bevy::platform::collections::hash_map::Entry;
use crossbeam::channel::Sender;
use fixedbitset::FixedBitSet;
use rand::prelude::StdRng;
use rand::{RngExt, SeedableRng};
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::OnceLock;

static ZOBRIST: OnceLock<Zobrist> = OnceLock::new();

const DIRS: [IVec2; 4] = [
    IVec2::new(-1, 0),
    IVec2::new(1, 0),
    IVec2::new(0, -1),
    IVec2::new(0, 1),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub player: Pos,
    pub boxes: FixedBitSet,
}

pub struct ProgressReport {
    pub visited: usize,
    pub frontier: usize,
}

impl Hash for Move {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let z = ZOBRIST.get().unwrap();

        let mut h = z.player[self.player.0];

        for pos in self.boxes.ones() {
            h ^= z.boxes[pos];
        }
        state.write_u64(h);
    }
}

#[derive(Debug)]
pub struct Zobrist {
    pub player: Vec<u64>,
    pub boxes: Vec<u64>,
}

impl Zobrist {
    pub fn new(num_positions: usize) -> Self {
        let mut rng = StdRng::seed_from_u64(0xDEADBEEF);

        Self {
            player: (0..num_positions).map(|_| rng.random::<u64>()).collect(),
            boxes: (0..num_positions).map(|_| rng.random::<u64>()).collect(),
        }
    }
}

impl Move {
    fn from_movestate(state: &MoveState, map: &StaticLevel, capacity: Option<usize>) -> Self {
        let mut boxes = FixedBitSet::with_capacity(capacity.unwrap_or(64));
        for b in state.boxes.keys().map(|s| s.0) {
            boxes.insert(b)
        }

        let canonical_player = reachable_tiles(map, &boxes, state.player)
            .ones()
            .next()
            .expect("At least the current player position should be reachable");

        Move {
            player: Pos(canonical_player),
            boxes,
        }
    }
}

pub fn prime_zobrist_values() {
    ZOBRIST.set(Zobrist::new(1_000)).expect("Zobrist should be uninitialized, did you call this more than once?");
}

pub fn brute_force(
    map: StaticLevel,
    init: MoveState,
    c: Sender<ProgressReport>,
) -> Option<Vec<IVec2>> {
    let initial_player_pos = init.player;
    let init = Move::from_movestate(&init, &map, Some(map.height * map.width));

    let mut queue = VecDeque::from([init.clone()]);
    let mut parents: HashMap<Move, Option<Move>> = HashMap::new();
    parents.insert(init, None);

    let mut iterations: usize = 0;
    while let Some(state) = queue.pop_front() {
        if iterations.is_multiple_of(1000) {
            _ = c
                .try_send(ProgressReport {
                    visited: parents.len(),
                    frontier: queue.len(),
                })
                .ok();
        }
        iterations += 1;

        if is_solved(&map, &state) {
            return Some(reconstruct_path(state, initial_player_pos, &parents, &map));
        }

        for next in possible_pushes(
            &map,
            &state,
            &reachable_tiles(&map, &state.boxes, state.player),
        ) {
            match parents.entry(next.clone()) {
                Entry::Vacant(e) => {
                    e.insert(Some(state.clone()));
                    queue.push_back(next);
                }
                Entry::Occupied(_) => {}
            }
        }
    }

    None
}

fn is_solved(map: &StaticLevel, state: &Move) -> bool {
    for k in state.boxes.ones() {
        if !map.goals.contains(&Pos(k)) {
            return false;
        }
    }
    true
}

fn reachable_tiles(map: &StaticLevel, boxes: &FixedBitSet, player: Pos) -> FixedBitSet {
    let is_walkable = |pos: usize| {
        !(map.walls.contains(&Pos(pos)) || boxes.contains(pos))
    };
    let neighbors = |pos: usize| {
        DIRS.into_iter()
            .filter_map(move |dir| Pos(pos).add_dir(dir, map.width, map.height))
    };

    let mut stack = vec![player.0];
    let mut reachable = FixedBitSet::with_capacity(map.height * map.width);
    reachable.insert(player.0);

    while let Some(pos) = stack.pop() {
        for next in neighbors(pos) {
            if is_walkable(next.0) && !reachable.contains(next.0) {
                reachable.insert(next.0);
                stack.push(next.0);
            }
        }
    }

    reachable
}

fn possible_pushes(
    map: &StaticLevel,
    state: &Move,
    reachable: &FixedBitSet,
) -> impl Iterator<Item = Move> {
    reachable.ones().flat_map(move |player| {
        DIRS.into_iter()
            .filter_map(move |dir| apply_push(map, &state.boxes, Pos(player), dir))
    })
}

fn apply_push(map: &StaticLevel, boxes: &FixedBitSet, player: Pos, dir: IVec2) -> Option<Move> {
    let player = player.add_dir(dir, map.width, map.height)?;
    let destination = player.add_dir(dir, map.width, map.height)?;

    if !boxes.contains(player.0)
        || map.walls.contains(&destination)
        || boxes.contains(destination.0)
    {
        return None;
    }

    let mut boxes = boxes.clone();
    boxes.remove(player.0);
    boxes.insert(destination.0);

    let canonical_player = reachable_tiles(map, &boxes, player)
        .ones()
        .next()
        .expect("At least the current player position should be reachable");

    Some(Move {
        player: Pos(canonical_player),
        boxes,
    })
}

fn pushed_box(parent: &Move, child: &Move) -> Option<(Pos, Pos)> {
    let from = parent
        .boxes
        .difference(&child.boxes)
        .next()
        .map(Pos)?;

    let to = child
        .boxes
        .difference(&parent.boxes)
        .next()
        .map(Pos)?;

    Some((from, to))
}

fn push_to_dir(from: Pos, to: Pos, map: &StaticLevel) -> IVec2 {
    let from_x = from.0 % map.width;
    let from_y = from.0 / map.width;

    let to_x = to.0 % map.width;
    let to_y = to.0 / map.width;

    IVec2::new(
        to_x as i32 - from_x as i32,
        to_y as i32 - from_y as i32,
    )
}

fn find_player_path(
    map: &StaticLevel,
    boxes: &FixedBitSet,
    start: Pos,
    goal: Pos,
) -> Option<Vec<IVec2>> {
    let mut queue = VecDeque::from([start]);
    let mut parent: HashMap<Pos, (Pos, IVec2)> = HashMap::new();

    while let Some(pos) = queue.pop_front() {
        if pos == goal {
            let mut cur = goal;
            let mut path = Vec::new();

            while cur != start {
                let (prev, dir) = parent[&cur];
                path.push(dir);
                cur = prev;
            }

            path.reverse();
            return Some(path);
        }

        for dir in DIRS {
            let Some(next) = pos.add_dir(dir, map.width, map.height) else {
                continue;
            };

            if map.walls.contains(&next)
                || boxes.contains(next.0)
                || parent.contains_key(&next)
                || next == start
            {
                continue;
            }

            parent.insert(next, (pos, dir));
            queue.push_back(next);
        }
    }

    None
}

fn reconstruct_path(winning_move: Move, initial_player_pos: Pos, parents: &HashMap<Move, Option<Move>>, map: &StaticLevel) -> Vec<IVec2> {
    let mut states = vec![winning_move.clone()];
    let mut current = &winning_move;

    while let Some(Some(parent)) = parents.get(current) {
        states.push(parent.clone());
        current = parent;
    }

    states.reverse();

    let mut path = Vec::new();
    let mut player = initial_player_pos;

    for window in states.windows(2) {
        let parent = &window[0];
        let child = &window[1];

        let (from, to) = pushed_box(parent, child)
            .expect("adjacent states should differ by exactly one push");

        let push_dir = push_to_dir(from, to, map);

        let push_pos = from
            .add_dir(-push_dir, map.width, map.height)
            .expect("push position should be on board");

        let walk = find_player_path(
            map,
            &parent.boxes,
            player,
            push_pos,
        )
            .expect("push position should be reachable");

        path.extend(walk);
        path.push(push_dir);

        // After the push the player stands where the box was.
        player = from;
    }

    path
}