use crate::resources::{MoveState, Pos, StaticLevel};
use bevy::math::IVec2;
use bevy::platform::collections::HashMap;
use bevy::platform::collections::hash_map::Entry;
use bevy::prelude::warn;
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
    fn from_movestate(state: &MoveState, capacity: Option<usize>) -> Self {
        let mut boxes = FixedBitSet::with_capacity(capacity.unwrap_or(64));
        for b in state.boxes.keys().map(|s| s.0) {
            boxes.insert(b)
        }

        Move {
            player: state.player,
            boxes,
        }
    }
}

pub fn prime_zobrist_values() {
    ZOBRIST.set(Zobrist::new(1_000)).unwrap();
}

pub fn brute_force(
    map: StaticLevel,
    init: MoveState,
    c: Sender<ProgressReport>,
) -> Option<Vec<IVec2>> {
    let init = Move::from_movestate(&init, Some(map.height * map.width));

    let mut queue = VecDeque::from([init.clone()]);
    let mut parent: HashMap<Move, Option<Move>> = HashMap::new();
    parent.insert(init, None);

    let mut iterations: usize = 0;
    while let Some(state) = queue.pop_front() {
        if iterations % 1000 == 0 {
            _ = c
                .try_send(ProgressReport {
                    visited: parent.len(),
                    frontier: queue.len(),
                })
                .ok();
        }
        iterations += 1;

        if is_solved(&map, &state) {
            let mut end = &state;
            let mut path = Vec::new();

            while let Some(Some(prev)) = parent.get(end) {
                // path.push(*dir);
                // TODO: implement pathfinding
                warn!("Move: {:?}", prev.player);
                end = prev;
            }

            path.reverse();
            return Some(path);
        }

        for next in possible_pushes(
            &map,
            &state,
            &reachable_tiles(&map, &state.boxes, state.player),
        ) {
            match parent.entry(next.clone()) {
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
        if map.walls.contains(&Pos(pos)) || boxes.contains(pos) {
            false
        } else {
            true
        }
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
            .filter_map(move |dir| apply_push(&map, &state.boxes, Pos(player), dir))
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

    let mut boxes = (*boxes).clone();
    boxes.remove(player.0);
    boxes.insert(destination.0);

    let canonical_player = reachable_tiles(&map, &boxes, player)
        .ones()
        .next()
        .expect("The current player position must be reachable");

    Some(Move {
        player: Pos(canonical_player),
        boxes,
    })
}
