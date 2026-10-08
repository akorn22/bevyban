use crate::common::{SokobanSolver, SolverResult, Zobrist, ZobristHash, calculate_zobrist_hash};
use crate::path::PlayerPathfinder;
use crate::progress::{ProgressReport, ProgressReporter};
use async_trait::async_trait;
use bevy::platform::collections::HashSet;
use bevyban_core::{Direction, MoveState, Pos, StaticLevel};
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
    state.boxes.ones().all(|b| map.goals.contains(b))
}

pub struct BfsSolver {
    /// Precomputed Zobrist hashing state used to compute hashes for solver states.
    zobrist: Zobrist,

    /// Reusable DFS stack for flood-fill reachability calculations.
    /// Capacity is retained between calculations to avoid repeated allocations.
    reachable_stack: Vec<usize>,

    /// Reusable list of all positions reached by the current flood fill.
    /// Used to iterate over possible player positions when generating pushes.
    reachable_positions: Vec<usize>,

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
}

impl BfsSolver {
    pub fn new(config: &BfsConfig) -> Self {
        Self {
            zobrist: Zobrist::new(config.map_size),
            reachable_stack: Vec::with_capacity(config.map_size),
            reachable_positions: Vec::with_capacity(config.map_size),
            reachable_visited: vec![0; config.map_size],
            reachable_generation: 0,
        }
    }
}

#[derive(Debug)]
pub struct BfsConfig {
    map_size: usize,
}

impl BfsConfig {
    pub fn new(map_size: usize) -> Self {
        Self { map_size }
    }
}

impl BfsSolver {
    fn get_reachable_positions(
        &mut self,
        map: &StaticLevel,
        boxes: &FixedBitSet,
        player: Pos,
    ) -> &[usize] {
        self.reachable_generation += 1;
        let generation = self.reachable_generation;

        self.reachable_stack.clear();
        self.reachable_positions.clear();

        self.reachable_stack.push(player.0);
        self.reachable_positions.push(player.0);
        self.reachable_visited[player.0] = generation;

        while let Some(pos) = self.reachable_stack.pop() {
            for dir in Direction::DIRS {
                let Some(next) = Pos(pos).add_dir(dir, map.width, map.height) else {
                    continue;
                };

                if map.walls.contains(next.0)
                    || boxes.contains(next.0)
                    || self.reachable_visited[next.0] == generation
                {
                    continue;
                }

                self.reachable_visited[next.0] = generation;
                self.reachable_stack.push(next.0);
                self.reachable_positions.push(next.0);
            }
        }

        &self.reachable_positions
    }

    fn compute_canonical_player(
        &mut self,
        map: &StaticLevel,
        boxes: &FixedBitSet,
        player: Pos,
    ) -> Pos {
        self.reachable_generation += 1;
        let generation = self.reachable_generation;

        self.reachable_stack.clear();
        self.reachable_stack.push(player.0);
        self.reachable_visited[player.0] = generation;

        let mut canonical = player.0;

        while let Some(pos) = self.reachable_stack.pop() {
            canonical = canonical.min(pos);

            for dir in Direction::DIRS {
                let Some(next) = Pos(pos).add_dir(dir, map.width, map.height) else {
                    continue;
                };

                if map.walls.contains(next.0)
                    || boxes.contains(next.0)
                    || self.reachable_visited[next.0] == generation
                {
                    continue;
                }

                self.reachable_visited[next.0] = generation;
                self.reachable_stack.push(next.0);
            }
        }

        Pos(canonical)
    }

    fn apply_push(
        &mut self,
        map: &StaticLevel,
        state: &State,
        player: Pos,
        direction: Direction,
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
        if state.boxes().contains(moved_box.0) || map.walls.contains(moved_box.0) {
            return PushResult::Invalid;
        }

        // Check if the box would be inside our precomputed dead squares
        if !goal_reachable.contains(moved_box.0) {
            return PushResult::DeadSquare;
        }

        let mut next = state.clone();
        next.move_box(moved_player, moved_box, &self.zobrist);
        next.set_canonical_player(
            self.compute_canonical_player(map, next.boxes(), moved_player),
            &self.zobrist,
        );

        PushResult::Success(next)
    }
}

#[async_trait]
impl SokobanSolver for BfsSolver {
    fn solve(
        &mut self,
        level: &StaticLevel,
        initial: &MoveState,
        reporter: &mut dyn ProgressReporter,
    ) -> SolverResult {
        let initial_player_pos = initial.player;
        let canonical_player = self.compute_canonical_player(level, &initial.boxes, initial.player);
        let init = State::from_movestate(initial, &self.zobrist, canonical_player);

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
        let goal_reachable = compute_statically_possible_squares(level);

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

            if is_solved(level, &state) {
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
                        level,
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

            let reachable_len = self
                .get_reachable_positions(level, state.boxes(), state.canonical_player())
                .len();

            for i in 0..reachable_len {
                let position = Pos(self.reachable_positions[i]);

                for direction in Direction::DIRS {
                    match self.apply_push(level, &state, position, direction, &goal_reachable) {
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
