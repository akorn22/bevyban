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
use std::rc::Rc;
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
    pub boxes: Rc<FixedBitSet>,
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
            boxes: Rc::new(boxes),
        }
    }
}

pub fn prime_zobrist_values() {
    ZOBRIST.set(Zobrist::new(10_000)).unwrap();
}

pub fn brute_force(
    map: StaticLevel,
    init: MoveState,
    c: Sender<ProgressReport>,
) -> Option<Vec<IVec2>> {
    let init = Move::from_movestate(&init, Some(map.height * map.width));

    let mut queue = VecDeque::from([init.clone()]);
    let mut parent: HashMap<Move, Option<(Move, IVec2)>> = HashMap::new();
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
            let mut end = state;
            let mut path = Vec::new();

            while let Some(Some((prev, dir))) = parent.get(&end) {
                path.push(*dir);
                end = prev.clone();
            }

            path.reverse();
            return Some(path);
        }

        for (dir, next) in successors(&map, &state) {
            match parent.entry(next.clone()) {
                Entry::Vacant(e) => {
                    e.insert(Some((state.clone(), dir)));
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

fn successors(map: &StaticLevel, state: &Move) -> impl Iterator<Item = (IVec2, Move)> {
    DIRS.into_iter()
        .filter_map(move |dir| apply_move(map, state, dir))
}

fn apply_move(map: &StaticLevel, state: &Move, dir: IVec2) -> Option<(IVec2, Move)> {
    let next_player = state.player.add_dir(dir, map.width, map.height).unwrap();

    if map.walls.contains(&next_player) {
        return None;
    }

    if !state.boxes.contains(next_player.0) {
        return Some((
            dir,
            Move {
                player: next_player,
                boxes: state.boxes.clone(),
            },
        ));
    }

    let next_box = next_player.add_dir(dir, map.width, map.height).unwrap();

    if map.walls.contains(&next_box) {
        return None;
    }

    if state.boxes.contains(next_box.0) {
        return None;
    }

    let mut boxes = (*state.boxes).clone();

    boxes.remove(next_player.0);
    boxes.insert(next_box.0);

    Some((
        dir,
        Move {
            player: next_player,
            boxes: Rc::new(boxes),
        },
    ))
}
