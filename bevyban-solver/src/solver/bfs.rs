use super::{SokobanSolver, SolverResult};
use crate::expand::{PushResult, apply_push};
use crate::level::LevelData;
use crate::path::reconstruct_path;
use crate::progress::{ProgressReport, ProgressReporter};
use crate::reach::{ScratchBuffer, compute_canonical_player, update_reachable_positions};
use crate::state::{Node, State};
use crate::zobrist::ZobristSet;
use bevyban_core::{Direction, MoveState, Pos, StaticLevel};
use std::collections::VecDeque;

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
        let data = LevelData::new(config.level);
        let scratch = ScratchBuffer::new(data.size());

        Self { data, scratch }
    }
}

/// Search counters that don't live in the visited set or the frontier.
#[derive(Default)]
struct Counters {
    expanded: usize,
    generated: usize,
    pruned_dead_square: usize,
}

impl Counters {
    fn report(&self, visited: usize, frontier: usize) -> ProgressReport {
        ProgressReport {
            expanded: self.expanded,
            generated: self.generated,
            visited,
            frontier,
            pruned_dead_square: self.pruned_dead_square,
        }
    }
}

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
        let mut visited = ZobristSet::default();
        // Queue of created but unexplored states and the index of their respective Node
        let mut queue = VecDeque::<(State, Option<usize>)>::new();

        let mut counters = Counters::default();

        visited.insert(init.zobrist);
        queue.push_back((init, None));

        while let Some((state, node)) = queue.pop_front() {
            if counters.expanded.is_multiple_of(5_000) {
                reporter.report_progress(&counters.report(visited.len(), queue.len()));
            }

            counters.expanded += 1;

            if state.is_solved(&self.data.level) {
                let stats = counters.report(visited.len(), queue.len());
                reporter.report_progress(&stats);

                return SolverResult {
                    solution: Some(reconstruct_path(
                        node,
                        &state,
                        initial_player_pos,
                        &nodes,
                        &self.data.level,
                    )),
                    stats,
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
                            counters.generated += 1;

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
                            counters.pruned_dead_square += 1;
                        }
                        PushResult::Invalid => {}
                    }
                }
            }
        }

        SolverResult {
            solution: None,
            stats: counters.report(visited.len(), queue.len()),
        }
    }
}
