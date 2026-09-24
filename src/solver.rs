use crate::resources::{MoveState, Pos, StaticLevel};
use bevy::log::info;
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
struct State {
    canonical_player: Pos,
    boxes: FixedBitSet,
    zobrist: u64,
}

pub struct ProgressReport {
    pub expanded: usize,
    pub generated: usize,
    pub visited: usize,
    pub frontier: usize,
    pub pruned_dead_square: usize,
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
    fn from_movestate(state: &MoveState, map: &StaticLevel, capacity: usize) -> Self {
        let mut boxes = FixedBitSet::with_capacity(capacity);
        state.boxes.keys().for_each(|p| {
            boxes.insert(p.0);
        });

        let canonical_player = compute_canonical_player(map, &boxes, state.player);
        let zobrist = calculate_zobrist(canonical_player, &boxes);

        State {
            canonical_player,
            boxes,
            zobrist,
        }
    }

    pub fn new(canonical_player: Pos, boxes: FixedBitSet) -> Self {
        let zobrist = calculate_zobrist(canonical_player, &boxes);

        Self {
            canonical_player,
            boxes,
            zobrist,
        }
    }

    pub fn canonical_player(&self) -> Pos {
        self.canonical_player
    }

    pub(crate) fn set_canonical_player(&mut self, player: Pos) {
        let zobrist = ZOBRIST.get().unwrap();

        self.zobrist ^= zobrist.player[self.canonical_player.0];
        self.zobrist ^= zobrist.player[player.0];

        self.canonical_player = player;
    }

    pub fn boxes(&self) -> &FixedBitSet {
        &self.boxes
    }

    pub(crate) fn move_box(&mut self, from: Pos, to: Pos) {
        debug_assert!(self.boxes.contains(from.0));
        debug_assert!(!self.boxes.contains(to.0));

        let zobrist = ZOBRIST.get().unwrap();

        self.zobrist ^= zobrist.boxes[from.0];
        self.zobrist ^= zobrist.boxes[to.0];

        self.boxes.remove(from.0);
        self.boxes.insert(to.0);
    }
}

impl Hash for State {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.zobrist.hash(hasher);
    }
}

fn calculate_zobrist(canonical_player: Pos, boxes: &FixedBitSet) -> u64 {
    let zobrist = ZOBRIST.get().unwrap();

    let mut hash = zobrist.player[canonical_player.0];

    for pos in boxes.ones() {
        hash ^= zobrist.boxes[pos];
    }

    hash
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

enum PushResult {
    Success(State),
    DeadSquare,
    Invalid,
}

pub fn bfs_solver(
    map: StaticLevel,
    init: MoveState,
    c: Sender<ProgressReport>,
) -> Option<Vec<IVec2>> {
    let initial_player_pos = init.player;
    let init = State::from_movestate(&init, &map, map.height * map.width);

    let mut nodes = Vec::<Node>::new();
    let mut visited = HashMap::<State, usize>::new();
    let mut queue = VecDeque::<usize>::new();
    let mut generated = 0;
    let mut pruned_dead_square = 0;
    let goal_reachable = compute_statically_possible_squares(&map);

    nodes.push(Node {
        state: init.clone(),
        parent: None,
    });
    visited.insert(init, 0);
    queue.push_back(0);

    let mut expanded: usize = 0;
    while let Some(node_idx) = queue.pop_front() {
        if expanded.is_multiple_of(1000) {
            _ = c.try_send(ProgressReport {
                visited: visited.len(),
                frontier: queue.len(),
                expanded,
                generated,
                pruned_dead_square,
            });
        }
        expanded += 1;

        if is_solved(&map, &nodes[node_idx].state) {
            _ = c.try_send(ProgressReport {
                generated,
                visited: visited.len(),
                frontier: queue.len(),
                expanded,
                pruned_dead_square,
            });

            return Some(reconstruct_path(node_idx, initial_player_pos, &nodes, &map));
        }

        for position in get_reachable_positions(
            &map,
            nodes[node_idx].state.boxes(),
            nodes[node_idx].state.canonical_player(),
        )
        .ones()
        {
            for direction in DIRS.into_iter() {
                match apply_push(
                    &map,
                    &nodes[node_idx].state,
                    Pos(position),
                    direction,
                    &goal_reachable,
                ) {
                    PushResult::Success(next_state) => {
                        generated += 1;

                        if let Entry::Vacant(e) = visited.entry(next_state.clone()) {
                            let child_idx = nodes.len();

                            nodes.push(Node {
                                state: next_state,
                                parent: Some(node_idx),
                            });

                            e.insert(child_idx);
                            queue.push_back(child_idx);
                        }
                    }
                    PushResult::DeadSquare => {
                        pruned_dead_square += 1;
                    }
                    PushResult::Invalid => {}
                }
            }
        }
    }

    None
}

#[inline]
fn is_solved(map: &StaticLevel, state: &State) -> bool {
    state.boxes.ones().all(|k| map.goals.contains(&Pos(k)))
}

fn get_reachable_positions(map: &StaticLevel, boxes: &FixedBitSet, player: Pos) -> FixedBitSet {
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

fn apply_push(
    map: &StaticLevel,
    state: &State,
    player: Pos,
    direction: IVec2,
    goal_reachable: &FixedBitSet,
) -> PushResult {
    let Some(moved_player) = player.add_dir(direction, map.width, map.height) else {
        return PushResult::Invalid;
    };

    // Check if we move towards a box (this also removes walls)
    if !state.boxes().contains(moved_player.0) {
        return PushResult::Invalid;
    }

    let Some(moved_box) = moved_player.add_dir(direction, map.width, map.height) else {
        return PushResult::Invalid;
    };

    // Check if we would move a box inside a wall/other box
    if state.boxes().contains(moved_box.0) || map.walls.contains(&moved_box) {
        return PushResult::Invalid;
    }

    // Check if the box would be inside our precomputed dead squares
    if !goal_reachable.contains(moved_box.0) {
        return PushResult::DeadSquare;
    }

    let mut next = state.clone();
    next.move_box(moved_player, moved_box);
    next.set_canonical_player(compute_canonical_player(map, next.boxes(), moved_player));

    PushResult::Success(next)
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
fn compute_canonical_player(map: &StaticLevel, boxes: &FixedBitSet, player: Pos) -> Pos {
    Pos(get_reachable_positions(map, boxes, player)
        .ones()
        .next()
        .expect("player position should always be reachable"))
}

fn compute_statically_possible_squares(map: &StaticLevel) -> FixedBitSet {
    let size = map.width * map.height;

    let mut reachable = FixedBitSet::with_capacity(size);
    let mut queue = VecDeque::new();

    for &goal in &map.goals {
        reachable.insert(goal.0);
        queue.push_back(goal);
    }

    while let Some(box_pos) = queue.pop_front() {
        for dir in DIRS {
            // In the forward direction:
            //
            // player -> box -> destination
            //
            // So if `box_pos` is the destination, the previous
            // box position is behind it and the player needs to
            // stand beyond it.

            let Some(box_from) = box_pos.add_dir(-dir, map.width, map.height) else {
                continue;
            };

            let Some(player_from) = box_from.add_dir(-dir, map.width, map.height) else {
                continue;
            };

            if map.walls.contains(&box_from) || map.walls.contains(&player_from) {
                continue;
            }

            if !reachable.contains(box_from.0) {
                reachable.insert(box_from.0);
                queue.push_back(box_from);
            }
        }
    }

    info!(
        "Statically computed allowed box positions: \n{}",
        format_bitset_map(&reachable, map)
    );

    reachable
}

fn format_bitset_map(bitset: &FixedBitSet, map: &StaticLevel) -> String {
    let mut output = String::new();

    for y in 0..map.height {
        for x in 0..map.width {
            let pos = Pos(y * map.width + x);

            let c = if map.walls.contains(&pos) {
                '#'
            } else if map.goals.contains(&pos) && bitset.contains(pos.0) {
                '*'
            } else if map.goals.contains(&pos) {
                '.'
            } else if bitset.contains(pos.0) {
                '·'
            } else {
                'X'
            };

            output.push(c);
        }

        output.push('\n');
    }

    output
}
