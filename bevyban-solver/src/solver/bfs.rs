use super::{SokobanSolver, SolverResult};
use crate::expand::{Expander, Successor};
use crate::path::reconstruct_path;
use crate::progress::{ProgressReport, ProgressReporter};
use crate::state::{Node, State};
use crate::zobrist::ZobristSet;
use bevyban_core::{MoveState, StaticLevel};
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

/// Breadth-first search over push states. Every push costs the same, so the
/// first solution found uses the fewest pushes.
/// see: https://en.wikipedia.org/wiki/Breadth-first_search
pub struct BfsSolver {
    expander: Expander,
}

impl BfsSolver {
    pub fn new(config: &BfsConfig) -> Self {
        Self {
            expander: Expander::new(config.level),
        }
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
        let init = self.expander.initial_state(initial);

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

            if state.is_solved(self.expander.level()) {
                let stats = counters.report(visited.len(), queue.len());
                reporter.report_progress(&stats);

                return SolverResult {
                    solution: Some(reconstruct_path(
                        node,
                        &state,
                        initial_player_pos,
                        &nodes,
                        self.expander.level(),
                    )),
                    stats,
                };
            }

            let pruned = self.expander.expand(&state, |successor| {
                let Successor { state, push, from } = successor;
                counters.generated += 1;

                if visited.insert(state.zobrist) {
                    nodes.push(Node {
                        push,
                        from,
                        parent: node,
                    });
                    queue.push_back((state, Some(nodes.len() - 1)));
                }
            });
            counters.pruned_dead_square += pruned.dead_square;
        }

        SolverResult {
            solution: None,
            stats: counters.report(visited.len(), queue.len()),
        }
    }
}
