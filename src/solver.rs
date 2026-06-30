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
pub struct State {
    pub player: Pos,
    pub boxes: FixedBitSet,
}

pub struct ProgressReport {
    pub visited: usize,
    pub frontier: usize,
}

impl Hash for State {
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

impl State {
    fn from_movestate(state: &MoveState, map: &StaticLevel, capacity: Option<usize>) -> Self {
        let mut boxes = FixedBitSet::with_capacity(capacity.unwrap_or(64));
        state.boxes.keys().for_each(|p| {
            boxes.insert(p.0);
        });

        State {
            player: canonical_player(map, &boxes, state.player),
            boxes,
        }
    }
}

struct Node {
    state: State,
    parent: Option<usize>,
}

pub fn prime_zobrist_values() {
    ZOBRIST
        .set(Zobrist::new(1_000))
        .expect("Zobrist should be uninitialized, did you call this more than once?");
}

pub fn bfs_solver(
    map: StaticLevel,
    init: MoveState,
    c: Sender<ProgressReport>,
) -> Option<Vec<IVec2>> {
    let initial_player_pos = init.player;
    let init = State::from_movestate(&init, &map, Some(map.height * map.width));

    let mut nodes = Vec::<Node>::new();
    let mut visited = HashMap::<State, usize>::new();
    let mut queue = VecDeque::<usize>::new();

    nodes.push(Node {
        state: init.clone(),
        parent: None,
    });
    visited.insert(init, 0);
    queue.push_back(0);

    let mut iterations: usize = 0;
    while let Some(node_idx) = queue.pop_front() {
        if iterations.is_multiple_of(1000) {
            _ = c.try_send(ProgressReport {
                visited: visited.len(),
                frontier: queue.len(),
            });
        }
        iterations += 1;

        if is_solved(&map, &nodes[node_idx].state) {
            return Some(reconstruct_path(node_idx, initial_player_pos, &nodes, &map));
        }

        let successors: Vec<State> = possible_pushes(
            &map,
            &nodes[node_idx].state,
            &reachable_tiles(
                &map,
                &nodes[node_idx].state.boxes,
                nodes[node_idx].state.player,
            ),
        )
        .collect();

        for next in successors {
            if let Entry::Vacant(e) = visited.entry(next.clone()) {
                let child_idx = nodes.len();

                nodes.push(Node {
                    state: next.clone(),
                    parent: Some(node_idx),
                });

                e.insert(child_idx);
                queue.push_back(child_idx);
            }
        }
    }

    None
}

#[inline]
fn is_solved(map: &StaticLevel, state: &State) -> bool {
    state.boxes.ones().all(|k| map.goals.contains(&Pos(k)))
}

fn reachable_tiles(map: &StaticLevel, boxes: &FixedBitSet, player: Pos) -> FixedBitSet {
    let mut stack = vec![player.0];
    let mut reachable = FixedBitSet::with_capacity(map.height * map.width);
    reachable.insert(player.0);

    while let Some(pos) = stack.pop() {
        for dir in DIRS {
            let Some(next) = Pos(pos).add_dir(dir, map.width, map.height) else {
                continue;
            };

            if map.walls.contains(&next) || boxes.contains(next.0) || reachable.contains(next.0) {
                continue;
            }

            reachable.insert(next.0);
            stack.push(next.0);
        }
    }

    reachable
}

fn possible_pushes(
    map: &StaticLevel,
    state: &State,
    reachable: &FixedBitSet,
) -> impl Iterator<Item = State> {
    reachable.ones().flat_map(move |player| {
        DIRS.into_iter()
            .filter_map(move |dir| apply_push(map, &state.boxes, Pos(player), dir))
    })
}

fn apply_push(map: &StaticLevel, boxes: &FixedBitSet, player: Pos, dir: IVec2) -> Option<State> {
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

    Some(State {
        player: canonical_player(map, &boxes, player),
        boxes,
    })
}

fn pushed_box(parent: &State, child: &State) -> Option<(Pos, Pos)> {
    let from = parent.boxes.difference(&child.boxes).next().map(Pos)?;

    let to = child.boxes.difference(&parent.boxes).next().map(Pos)?;

    Some((from, to))
}

fn push_to_dir(from: Pos, to: Pos, map: &StaticLevel) -> IVec2 {
    let from_x = from.0 % map.width;
    let from_y = from.0 / map.width;

    let to_x = to.0 % map.width;
    let to_y = to.0 / map.width;

    IVec2::new(to_x as i32 - from_x as i32, to_y as i32 - from_y as i32)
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

fn reconstruct_path(
    winning_idx: usize,
    initial_player_pos: Pos,
    nodes: &[Node],
    map: &StaticLevel,
) -> Vec<IVec2> {
    let mut indices = Vec::<usize>::new();
    let mut current = Some(winning_idx);

    while let Some(idx) = current {
        indices.push(idx);
        current = nodes[idx].parent;
    }

    indices.reverse();

    let mut path = Vec::new();
    let mut player = initial_player_pos;

    for window in indices.windows(2) {
        let parent = &nodes[window[0]].state;
        let child = &nodes[window[1]].state;

        let (from, to) =
            pushed_box(parent, child).expect("adjacent states should differ by exactly one push");

        let push_dir = push_to_dir(from, to, map);

        let push_pos = from
            .add_dir(-push_dir, map.width, map.height)
            .expect("push position should be on board");

        let walk = find_player_path(map, &parent.boxes, player, push_pos)
            .expect("push position should be reachable");

        path.extend(walk);
        path.push(push_dir);

        // After the push the player stands where the box was.
        player = from;
    }

    path
}

#[inline]
fn canonical_player(map: &StaticLevel, boxes: &FixedBitSet, player: Pos) -> Pos {
    Pos(reachable_tiles(map, boxes, player)
        .ones()
        .next()
        .expect("player position should always be reachable"))
}
