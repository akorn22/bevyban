use super::control::{Counters, SearchControl};
use super::{SearchOutcome, SokobanSolver, SolverResult};
use crate::level::LevelData;
use crate::limits::SearchLimits;
use crate::progress::ProgressReporter;
use crate::reach::path::reconstruct_path;
use crate::state::expand::Expander;
use crate::state::tree::{NodeId, SearchTree};
use bevyban_core::{MoveState, StaticLevel};
use std::collections::VecDeque;
use std::sync::Arc;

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
            expander: Expander::new(Arc::new(LevelData::new(config.level))),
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

        let mut counters = Counters::default();

        // Every state seen so far, with the pushes for reconstruction
        let Some(mut tree) = SearchTree::new(Arc::clone(self.expander.shared_data()), &init, ())
        else {
            // A box on a dead square: nothing to search.
            return control.finish(SearchOutcome::Unsolvable, counters.report(0, 0));
        };
        // Created but unexplored states, `None` for the initial one
        let mut queue = VecDeque::<Option<NodeId>>::new();
        queue.push_back(None);

        // The state being expanded, loaded from the tree, and its successors.
        let mut state = init;
        let mut successors = Vec::new();

        while let Some(node) = queue.pop_front() {
            tree.load(node, &mut state);

            if let Some(reason) = control.checkpoint(&counters, tree.len(), queue.len()) {
                let stats = counters.report(tree.len(), queue.len());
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
                let stats = counters.report(tree.len(), queue.len());
                return control.finish(SearchOutcome::Solved(solution), stats);
            }

            successors.clear();
            let counts = self.expander.expand(&mut state, &mut successors);
            for successor in &successors {
                counters.generated += 1;

                if let Some(id) = tree.insert(node, successor, (), |_| false) {
                    queue.push_back(Some(id));
                }
            }
            counters.pruned_dead_square += counts.dead_square;
            counters.pruned_freeze += counts.freeze;
        }

        let stats = counters.report(tree.len(), queue.len());
        control.finish(SearchOutcome::Unsolvable, stats)
    }
}
