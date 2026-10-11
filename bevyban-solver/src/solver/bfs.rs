use super::{Counters, SearchControl, SearchOutcome, SokobanSolver, SolverResult};
use crate::expand::{Expander, Successor};
use crate::limits::SearchLimits;
use crate::path::reconstruct_path;
use crate::progress::ProgressReporter;
use crate::tree::{NodeId, SearchTree};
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

impl SokobanSolver for BfsSolver {
    fn solve(
        &mut self,
        initial: &MoveState,
        limits: &SearchLimits,
        reporter: &mut dyn ProgressReporter,
    ) -> SolverResult {
        let mut control = SearchControl::new(limits, reporter);
        let initial_player_pos = initial.player;
        let init = self.expander.initial_state(initial);

        // Transposition Table for lookup
        // INFO: There is a (very small) chance for collisions in the Zobrist Hash of two different states
        //       Maybe add some extra info for disambiguation
        let mut visited = ZobristSet::default();
        // Created but unexplored states, `None` for the initial one
        let mut queue = VecDeque::<Option<NodeId>>::new();

        let mut counters = Counters::default();

        visited.insert(init.zobrist);
        queue.push_back(None);

        // The state being expanded, loaded from the tree.
        let mut state = init.clone();
        // Pushes and states for reconstruction
        let mut tree = SearchTree::new(self.expander.data(), init);

        while let Some(node) = queue.pop_front() {
            tree.load(node, &mut state, &self.expander.data().zobrist);

            if let Some(reason) = control.checkpoint(&counters, visited.len(), queue.len()) {
                let stats = counters.report(visited.len(), queue.len());
                return control.finish(SearchOutcome::Stopped(reason), stats);
            }

            counters.expanded += 1;

            if state.is_solved(self.expander.level()) {
                let solution = reconstruct_path(
                    node,
                    &state,
                    initial_player_pos,
                    &tree,
                    self.expander.level(),
                );
                let stats = counters.report(visited.len(), queue.len());
                return control.finish(SearchOutcome::Solved(solution), stats);
            }

            let pruned = self.expander.expand(&mut state, |successor| {
                let Successor { state, push, from } = successor;
                counters.generated += 1;

                if visited.insert(state.zobrist) {
                    let id = tree.push(node, from, push, state);
                    queue.push_back(Some(id));
                }
            });
            counters.pruned_dead_square += pruned.dead_square;
        }

        let stats = counters.report(visited.len(), queue.len());
        control.finish(SearchOutcome::Unsolvable, stats)
    }
}
