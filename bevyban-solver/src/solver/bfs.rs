use crate::common::{SokobanSolver, SolverResult, Zobrist, ZobristHash, calculate_zobrist_hash};
use crate::path::PlayerPathfinder;
use crate::progress::{ProgressReport, ProgressReporter};
use async_trait::async_trait;
use bevy::platform::collections::HashSet;
use bevyban_core::{Direction, MoveState, Pos, StaticLevel};
use fixedbitset::FixedBitSet;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};

#[derive(Debug)]
pub struct BfsConfig<'a> {
    level: &'a StaticLevel,
}

impl<'a> BfsConfig<'a> {
    pub fn new(level: &'a StaticLevel) -> Self {
        Self { level }
    }
}

pub struct BfsSolver {
    data: LevelData,
    scratch: ScratchBuffer,
}

impl BfsSolver {
    pub fn new(config: &BfsConfig) -> Self {
        let map_size = config.level.width * config.level.height;

        Self {
            data: LevelData {
                level: config.level.clone(),
                zobrist: Zobrist::new(map_size),
                goal_reachable: compute_statically_possible_squares(config.level),
                ring: build_ring(config.level),
            },

            scratch: ScratchBuffer {
                reachable_stack: Vec::with_capacity(map_size),
                reachable_visited: vec![0; map_size],
                reachable_generation: 0,
                canonical_visited: vec![0; map_size],
                canonical_generation: 0,
            },
        }
    }
}

pub struct LevelData {
    /// The level this solver solves
    level: StaticLevel,
    /// Precomputed Zobrist hashing state used to compute hashes for solver states.
    zobrist: Zobrist,
    /// Precomputed solvable box positions, a box not in this set makes the state unsolvable.
    goal_reachable: FixedBitSet,
    ring: Ring,
}

pub struct ScratchBuffer {
    /// Reusable DFS stack for flood-fill reachability calculations.
    /// Capacity is retained between calculations to avoid repeated allocations.
    reachable_stack: Vec<usize>,

    /// Per-position generation markers for flood-fill visitation.
    ///
    /// A position is considered visited in the current flood fill when its
    /// value equals `reachable_generation`. This avoids clearing the entire
    /// array between flood fills.
    /// INFO: Will wrap after 4 billion generations, maybe change later
    reachable_visited: Vec<u32>,

    /// Generation number of the current flood fill.
    ///
    /// Incremented for every reachability calculation so that
    /// `reachable_visited` can be reused without being cleared.
    reachable_generation: u32,

    /// Per-position generation markers used by post-push canonicalization.
    canonical_visited: Vec<u32>,

    /// Generation number for post-push canonicalization flood fills.
    canonical_generation: u32,
}

#[async_trait]
impl SokobanSolver for BfsSolver {
    fn solve(&mut self, initial: &MoveState, reporter: &mut dyn ProgressReporter) -> SolverResult {
        let initial_player_pos = initial.player;
        let canonical_player = compute_canonical_player(
            &self.data,
            &mut self.scratch,
            &initial.boxes,
            initial.player,
        );
        let init = State::from_movestate(initial, &self.data.zobrist, canonical_player);

        // Tree of pushes for reconstruction
        let mut nodes = Vec::<Node>::new();
        // Transposition Table for lookup
        // INFO: There is a (very small) chance for collisions in the Zobrist Hash of two different states
        //       Maybe add some extra info for disambiguation
        let mut visited = HashSet::<ZobristHash>::new();
        // Queue of created but unexplored states and the index of their respective Node
        let mut queue = VecDeque::<(State, Option<usize>)>::new();

        // Metrics
        let mut generated = 0;
        let mut pruned_dead_square = 0;

        visited.insert(init.zobrist);
        queue.push_back((init, None));

        let mut expanded: usize = 0;
        while let Some((state, node)) = queue.pop_front() {
            if expanded.is_multiple_of(5_000) {
                reporter.report_progress(&ProgressReport {
                    visited: visited.len(),
                    frontier: queue.len(),
                    expanded,
                    generated,
                    pruned_dead_square,
                });
            }

            expanded += 1;

            if is_solved(&self.data.level, &state) {
                reporter.report_progress(&ProgressReport {
                    generated,
                    visited: visited.len(),
                    frontier: queue.len(),
                    expanded,
                    pruned_dead_square,
                });

                return SolverResult {
                    solution: Some(reconstruct_path(
                        node,
                        &state,
                        initial_player_pos,
                        &nodes,
                        &self.data.level,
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

            update_reachable_positions(
                &self.data,
                &mut self.scratch,
                state.boxes(),
                state.canonical_player(),
            );

            let old_generation = self.scratch.reachable_generation;
            let (w, h) = (self.data.level.width, self.data.level.height);

            for box_pos in state.boxes().ones() {
                for direction in Direction::DIRS {
                    // Player must stand behind the box, on a reachable cell.
                    let Some(position) = Pos(box_pos).add_dir(-direction, w, h) else {
                        continue;
                    };
                    if self.scratch.reachable_visited[position.0] != old_generation {
                        continue;
                    }

                    match apply_push(
                        &self.data,
                        &mut self.scratch,
                        &state,
                        position,
                        direction,
                        old_generation,
                    ) {
                        PushResult::Success(next_state) => {
                            generated += 1;

                            if visited.insert(next_state.zobrist) {
                                nodes.push(Node {
                                    push: direction,
                                    from: position,
                                    parent: node,
                                });
                                queue.push_back((next_state, Some(nodes.len() - 1)));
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    canonical_player: Pos,
    boxes: FixedBitSet,
    zobrist: ZobristHash,
}

impl State {
    fn from_movestate(state: &MoveState, zobrist: &Zobrist, canonical_player: Pos) -> Self {
        Self::new(canonical_player, state.boxes.clone(), zobrist)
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

    pub fn set_canonical_player(&mut self, player: Pos, zobrist: &Zobrist) {
        self.zobrist.0 ^= zobrist.player[self.canonical_player.0];
        self.zobrist.0 ^= zobrist.player[player.0];

        self.canonical_player = player;
    }

    pub fn boxes(&self) -> &FixedBitSet {
        &self.boxes
    }

    pub fn move_box(&mut self, from: Pos, to: Pos, zobrist: &Zobrist) {
        debug_assert!(self.boxes.contains(from.0));
        debug_assert!(!self.boxes.contains(to.0));

        self.zobrist.0 ^= zobrist.boxes[from.0];
        self.zobrist.0 ^= zobrist.boxes[to.0];

        self.boxes.remove(from.0);
        self.boxes.insert(to.0);
    }
}

impl Hash for State {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.zobrist.hash(hasher);
    }
}

struct Node {
    push: Direction,
    from: Pos,
    parent: Option<usize>,
}

fn reconstruct_path(
    last_node: Option<usize>,
    final_state: &State,
    initial_player_pos: Pos,
    nodes: &[Node],
    map: &StaticLevel,
) -> Vec<Direction> {
    let Some(mut node_idx) = last_node else {
        return Vec::new();
    };

    let mut boxes = final_state.boxes.clone();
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

#[inline]
fn is_solved(map: &StaticLevel, state: &State) -> bool {
    map.goals.is_subset(&state.boxes)
}

#[inline]
fn update_reachable_positions(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    boxes: &FixedBitSet,
    player: Pos,
) {
    scratch.reachable_generation += 1;
    let generation = scratch.reachable_generation;

    scratch.reachable_stack.clear();
    scratch.reachable_stack.push(player.0);
    scratch.reachable_visited[player.0] = generation;

    while let Some(pos) = scratch.reachable_stack.pop() {
        let free = data.ring.static_free[pos];
        let neighbours = &data.ring.idx[pos];

        for i in ORTHO {
            if free & (1 << i) == 0 {
                continue;
            }
            let next = neighbours[i] as usize;

            if boxes.contains(next) || scratch.reachable_visited[next] == generation {
                continue;
            }

            scratch.reachable_visited[next] = generation;
            scratch.reachable_stack.push(next);
        }
    }
}

#[inline]
fn compute_canonical_player(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    boxes: &FixedBitSet,
    player: Pos,
) -> Pos {
    scratch.canonical_generation += 1;
    let generation = scratch.canonical_generation;

    scratch.reachable_stack.clear();
    scratch.reachable_stack.push(player.0);
    scratch.canonical_visited[player.0] = generation;

    let mut canonical = player.0;

    while let Some(pos) = scratch.reachable_stack.pop() {
        canonical = canonical.min(pos);

        let free = data.ring.static_free[pos];
        let neighbours = &data.ring.idx[pos];

        for i in ORTHO {
            if free & (1 << i) == 0 {
                continue;
            }
            let next = neighbours[i] as usize;

            if boxes.contains(next) || scratch.canonical_visited[next] == generation {
                continue;
            }

            scratch.canonical_visited[next] = generation;
            scratch.reachable_stack.push(next);
        }
    }

    Pos(canonical)
}

#[inline]
fn compute_canonical_player_incremental(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    boxes: &FixedBitSet,
    player: Pos,
    old_canonical: Pos,
    old_generation: u32,
) -> Pos {
    scratch.canonical_generation += 1;
    let generation = scratch.canonical_generation;

    scratch.reachable_stack.clear();
    scratch.reachable_stack.push(player.0);
    scratch.canonical_visited[player.0] = generation;

    let mut canonical = old_canonical.0.min(player.0);

    while let Some(pos) = scratch.reachable_stack.pop() {
        canonical = canonical.min(pos);

        let free = data.ring.static_free[pos];
        let neighbours = &data.ring.idx[pos];

        for i in ORTHO {
            if free & (1 << i) == 0 {
                continue;
            }
            let next = neighbours[i] as usize;

            if boxes.contains(next)
                || scratch.reachable_visited[next] == old_generation
                || scratch.canonical_visited[next] == generation
            {
                continue;
            }

            scratch.canonical_visited[next] = generation;
            scratch.reachable_stack.push(next);
        }
    }

    Pos(canonical)
}

#[inline]
fn apply_push(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    state: &State,
    player: Pos,
    direction: Direction,
    old_generation: u32,
) -> PushResult {
    let Some(moved_player) = player.add_dir(direction, data.level.width, data.level.height) else {
        return PushResult::Invalid;
    };

    // Check if we move towards a box (this also removes walls)
    if !state.boxes().contains(moved_player.0) {
        return PushResult::Invalid;
    }

    let Some(moved_box) = moved_player.add_dir(direction, data.level.width, data.level.height)
    else {
        return PushResult::Invalid;
    };

    // Check if we would move a box inside a wall/other box
    if state.boxes().contains(moved_box.0) || data.level.walls.contains(moved_box.0) {
        return PushResult::Invalid;
    }

    // Check if the box would be inside our precomputed dead squares
    if !data.goal_reachable.contains(moved_box.0) {
        return PushResult::DeadSquare;
    }

    let mut next = state.clone();
    next.move_box(moved_player, moved_box, &data.zobrist);

    let moved_box_in_region = scratch.reachable_visited[moved_box.0] == old_generation;

    let canonical_position = if !moved_box_in_region {
        compute_canonical_player_incremental(
            data,
            scratch,
            next.boxes(),
            moved_player,
            state.canonical_player(),
            old_generation,
        )
    } else if moved_box == state.canonical_player() {
        compute_canonical_player(data, scratch, next.boxes(), moved_player)
    } else if is_non_separating(data, next.boxes(), moved_box) {
        compute_canonical_player_incremental(
            data,
            scratch,
            next.boxes(),
            moved_player,
            state.canonical_player(),
            old_generation,
        )
    } else {
        match connected_or_canonical(data, scratch, next.boxes(), moved_player, moved_box) {
            None => compute_canonical_player_incremental(
                data,
                scratch,
                next.boxes(),
                moved_player,
                state.canonical_player(),
                old_generation,
            ),
            Some(c) => c,
        }
    };

    next.set_canonical_player(canonical_position, &data.zobrist);

    PushResult::Success(next)
}

enum PushResult {
    Success(State),
    DeadSquare,
    Invalid,
}

fn compute_statically_possible_squares(map: &StaticLevel) -> FixedBitSet {
    let size = map.width * map.height;

    let mut reachable = FixedBitSet::with_capacity(size);
    let mut queue = VecDeque::new();

    for goal in map.goals.ones() {
        reachable.insert(goal);
        queue.push_back(goal);
    }

    while let Some(box_pos) = queue.pop_front() {
        for dir in Direction::DIRS {
            // In the forward direction:
            //
            // player -> box -> destination
            //
            // So if `box_pos` is the destination, the previous
            // box position is behind it and the player needs to
            // stand beyond it.

            let Some(box_from) = Pos(box_pos).add_dir(-dir, map.width, map.height) else {
                continue;
            };

            let Some(player_from) = box_from.add_dir(-dir, map.width, map.height) else {
                continue;
            };

            if map.walls.contains(box_from.0) || map.walls.contains(player_from.0) {
                continue;
            }

            if !reachable.contains(box_from.0) {
                reachable.insert(box_from.0);
                queue.push_back(box_from.0);
            }
        }
    }

    reachable
}

/// Clockwise from north: N, NE, E, SE, S, SW, W, NW.
const RING: [(isize, isize); 8] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

const ORTHO: [usize; 4] = [0, 2, 4, 6]; // N, E, S, W in the ring

struct Ring {
    /// Neighbour indices; only meaningful where the matching `static_free` bit is set.
    idx: Vec<[u32; 8]>,
    /// Bit n set if neighbour n is inside the map and not a wall.
    static_free: Vec<u8>,
}

fn build_ring(map: &StaticLevel) -> Ring {
    let (w, h) = (map.width as isize, map.height as isize);
    let size = map.width * map.height;
    let mut idx = vec![[0u32; 8]; size];
    let mut static_free = vec![0u8; size];

    for cell in 0..size {
        let (x, y) = ((cell % map.width) as isize, (cell / map.width) as isize);
        for (i, (dx, dy)) in RING.iter().enumerate() {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w || ny >= h {
                continue;
            }
            let n = (ny * w + nx) as usize;
            if !map.walls.contains(n) {
                idx[cell][i] = n as u32;
                static_free[cell] |= 1 << i;
            }
        }
    }
    Ring { idx, static_free }
}

/// For every free/blocked pattern of the 8 neighbours: do the free orthogonal
/// neighbours stay connected (via corners) once the centre cell is blocked?
static NON_SEPARATING: [bool; 256] = build_non_separating();

const fn build_non_separating() -> [bool; 256] {
    let mut table = [false; 256];
    let mut mask = 0usize;
    while mask < 256 {
        let mut n = 0usize;
        let mut links = 0usize;
        let mut k = 0usize;
        while k < 4 {
            let a = (mask >> (2 * k)) & 1; // orthogonal k
            let b = (mask >> (2 * ((k + 1) % 4))) & 1; // next orthogonal (clockwise)
            let c = (mask >> (2 * k + 1)) & 1; // corner between them
            n += a;
            if a == 1 && b == 1 && c == 1 {
                links += 1;
            }
            k += 1;
        }
        // The orthogonals form a 4-cycle: a full cycle is one component,
        // otherwise the linked subgraph is a set of paths.
        let components = if links == 4 { 1 } else { n - links };
        table[mask] = components <= 1;
        mask += 1;
    }
    table
}

#[inline]
fn is_non_separating(data: &LevelData, boxes: &FixedBitSet, cell: Pos) -> bool {
    let mut mask = data.ring.static_free[cell.0];
    let neighbours = &data.ring.idx[cell.0];
    for (i, n) in neighbours.iter().enumerate().take(8) {
        if mask & (1 << i) != 0 && boxes.contains(*n as usize) {
            mask &= !(1 << i);
        }
    }
    NON_SEPARATING[mask as usize]
}

/// None  -> every free neighbour of `moved_box` is still connected: use the incremental fill.
/// Some  -> region split; the whole component of `moved_player` was visited, and this is its canonical cell.
#[inline]
fn connected_or_canonical(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    boxes: &FixedBitSet, // child boxes
    moved_player: Pos,
    moved_box: Pos,
) -> Option<Pos> {
    // Free orthogonal neighbours of moved_box, other than moved_player.
    let mut targets = [0usize; 3];
    let mut remaining = 0;
    let free = data.ring.static_free[moved_box.0];
    for i in ORTHO {
        if free & (1 << i) == 0 {
            continue;
        }
        let n = data.ring.idx[moved_box.0][i] as usize;
        if n != moved_player.0 && !boxes.contains(n) {
            targets[remaining] = n;
            remaining += 1;
        }
    }
    if remaining == 0 {
        return None;
    }

    scratch.canonical_generation += 1;
    let generation = scratch.canonical_generation;

    // BFS: reachable_stack used as a queue with a head index.
    scratch.reachable_stack.clear();
    scratch.reachable_stack.push(moved_player.0);
    scratch.canonical_visited[moved_player.0] = generation;

    let mut head = 0;
    let mut min = moved_player.0;

    while head < scratch.reachable_stack.len() {
        let pos = scratch.reachable_stack[head];
        head += 1;
        min = min.min(pos);

        let free = data.ring.static_free[pos];
        let nb = &data.ring.idx[pos];
        for i in ORTHO {
            if free & (1 << i) == 0 {
                continue;
            }
            let next = nb[i] as usize;
            if boxes.contains(next) || scratch.canonical_visited[next] == generation {
                continue;
            }
            scratch.canonical_visited[next] = generation;
            scratch.reachable_stack.push(next);

            if targets[..remaining].contains(&next) {
                // Each cell is discovered once, so each target decrements once.
                // (Track a separate counter if you prefer; `remaining` is also the slice length above.)
            }
        }
    }
    Some(Pos(min))
}
