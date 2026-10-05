use crate::resources::{MoveState, Pos, StaticLevel};
use crate::solver::common::{
    DIRS, SokobanSolver, SolverResult, Zobrist, ZobristHash, calculate_zobrist_hash,
};
use crate::solver::debug::{format_bitset_map, rss_mb};
use crate::solver::progress::{ProgressReport, ProgressReporter};
use async_trait::async_trait;
use bevy::log::info;
use bevy::math::IVec2;
use bevy::platform::collections::{HashMap, HashSet};
use fixedbitset::FixedBitSet;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    canonical_player: Pos,
    boxes: FixedBitSet,
    zobrist: ZobristHash,
}

impl State {
    fn from_movestate(
        state: &MoveState,
        map: &StaticLevel,
        capacity: usize,
        zobrist: &Zobrist,
    ) -> Self {
        let mut boxes = FixedBitSet::with_capacity(capacity);
        state.boxes.keys().for_each(|p| {
            boxes.insert(p.0);
        });

        let canonical_player = compute_canonical_player(map, &boxes, state.player);
        let zobrist = calculate_zobrist_hash(canonical_player, &boxes, zobrist);

        State {
            canonical_player,
            boxes,
            zobrist,
        }
    }

    pub fn new(canonical_player: Pos, boxes: FixedBitSet, zobrist: &Zobrist) -> Self {
        let zobrist = calculate_zobrist_hash(canonical_player, &boxes, zobrist);

        Self {
            canonical_player,
            boxes,
            zobrist,
        }
    }

    pub fn canonical_player(&self) -> Pos {
        self.canonical_player
    }

    pub(crate) fn set_canonical_player(&mut self, player: Pos, zobrist: &Zobrist) {
        *self.zobrist ^= zobrist.player[*self.canonical_player];
        *self.zobrist ^= zobrist.player[*player];

        self.canonical_player = player;
    }

    pub fn boxes(&self) -> &FixedBitSet {
        &self.boxes
    }

    pub(crate) fn move_box(&mut self, from: Pos, to: Pos, zobrist: &Zobrist) {
        debug_assert!(self.boxes.contains(*from));
        debug_assert!(!self.boxes.contains(*to));

        *self.zobrist ^= zobrist.boxes[*from];
        *self.zobrist ^= zobrist.boxes[*to];

        self.boxes.remove(*from);
        self.boxes.insert(*to);
    }
}

impl Hash for State {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.zobrist.hash(hasher);
    }
}

struct Node {
    state: State,
    parent: Option<usize>,
}

#[inline]
pub fn compute_canonical_player(map: &StaticLevel, boxes: &FixedBitSet, player: Pos) -> Pos {
    Pos(get_reachable_positions(map, boxes, player)
        .ones()
        .next()
        .expect("player position should always be reachable"))
}

pub fn get_reachable_positions(map: &StaticLevel, boxes: &FixedBitSet, player: Pos) -> FixedBitSet {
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
fn is_solved(map: &StaticLevel, state: &State) -> bool {
    state.boxes.ones().all(|k| map.goals.contains(&Pos(k)))
}

pub struct BfsSolver {
    zobrist: Zobrist,
}

impl BfsSolver {
    pub fn new(config: &BfsConfig) -> Self {
        Self {
            zobrist: Zobrist::new(config.map_size),
        }
    }
}

pub struct BfsConfig {
    map_size: usize,
}

impl BfsConfig {
    pub fn new(map_size: usize) -> Self {
        Self { map_size }
    }
}

#[async_trait]
impl SokobanSolver for BfsSolver {
    fn solve(
        &mut self,
        level: StaticLevel,
        initial: MoveState,
        reporter: &mut dyn ProgressReporter,
    ) -> SolverResult {
        let initial_player_pos = initial.player;
        let init =
            State::from_movestate(&initial, &level, level.height * level.width, &self.zobrist);

        // Tree of created states
        let mut nodes = Vec::<Node>::new();
        // Set of created states for faster lookup
        // INFO: There is a (very small) chance for collisions in the Zobrist Hash of two different states
        //       Maybe add some extra info for disambiguation
        let mut visited = HashSet::<ZobristHash>::new();
        // Queue of created but unexplored states for bfs
        let mut queue = VecDeque::<usize>::new();

        // Metrics
        let mut generated = 0;
        let mut pruned_dead_square = 0;
        let goal_reachable = compute_statically_possible_squares(&level);

        visited.insert(init.zobrist);
        nodes.push(Node {
            state: init,
            parent: None,
        });
        queue.push_back(0);

        let mut expanded: usize = 0;
        while let Some(node_idx) = queue.pop_front() {
            if expanded.is_multiple_of(5_000) {
                reporter.report_progress(&ProgressReport {
                    visited: visited.len(),
                    frontier: queue.len(),
                    expanded,
                    generated,
                    pruned_dead_square,
                });
            }

            // Debug memory report
            if expanded.is_multiple_of(100_000) {
                info!("Memory usage total (mb): {}", rss_mb());
                info!(
                    "Nodes (mb):              {}",
                    size_of::<Node>() * nodes.len() / (1024 * 1024)
                );
                info!(
                    "HashEntries (mb):        {}",
                    size_of::<ZobristHash>() * visited.len() / (1024 * 1024)
                );
                info!(
                    "Queue (mb):              {}",
                    size_of::<ZobristHash>() * visited.len() / (1024 * 1024)
                );
            }

            expanded += 1;

            if is_solved(&level, &nodes[node_idx].state) {
                reporter.report_progress(&ProgressReport {
                    generated,
                    visited: visited.len(),
                    frontier: queue.len(),
                    expanded,
                    pruned_dead_square,
                });

                return SolverResult {
                    solution: Some(reconstruct_path(
                        node_idx,
                        initial_player_pos,
                        &nodes,
                        &level,
                    )),
                    stats: ProgressReport {
                        generated,
                        visited: visited.len(),
                        frontier: queue.len(),
                        expanded,
                        pruned_dead_square,
                    },
                };
            }

            for position in get_reachable_positions(
                &level,
                nodes[node_idx].state.boxes(),
                nodes[node_idx].state.canonical_player(),
            )
            .ones()
            {
                for direction in DIRS.into_iter() {
                    match apply_push(
                        &level,
                        &nodes[node_idx].state,
                        Pos(position),
                        direction,
                        &goal_reachable,
                        &self.zobrist,
                    ) {
                        PushResult::Success(next_state) => {
                            generated += 1;

                            if visited.insert(next_state.zobrist) {
                                nodes.push(Node {
                                    state: next_state,
                                    parent: Some(node_idx),
                                });
                                queue.push_back(nodes.len() - 1);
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

        SolverResult {
            solution: None,
            stats: ProgressReport {
                visited: visited.len(),
                frontier: queue.len(),
                expanded,
                generated,
                pruned_dead_square,
            },
        }
    }
}

pub enum PushResult {
    Success(State),
    DeadSquare,
    Invalid,
}

fn apply_push(
    map: &StaticLevel,
    state: &State,
    player: Pos,
    direction: IVec2,
    goal_reachable: &FixedBitSet,
    zobrist: &Zobrist,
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
    if state.boxes().contains(*moved_box) || map.walls.contains(&moved_box) {
        return PushResult::Invalid;
    }

    // Check if the box would be inside our precomputed dead squares
    if !goal_reachable.contains(*moved_box) {
        return PushResult::DeadSquare;
    }

    let mut next = state.clone();
    next.move_box(moved_player, moved_box, zobrist);
    next.set_canonical_player(
        compute_canonical_player(map, next.boxes(), moved_player),
        zobrist,
    );

    PushResult::Success(next)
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
