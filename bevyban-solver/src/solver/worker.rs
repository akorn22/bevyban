use crate::heuristic::Heuristic;
use crate::level::LevelData;
use crate::state::State;
use crate::state::expand::{ExpandCounts, Expander, Successor};
use crate::state::tree::{NodeId, SearchTree};
use bevyban_core::{MoveState, Pos};
use fixedbitset::FixedBitSet;
use std::sync::Arc;

/// Everything that changes while A* expands a state: the expander's scratch
/// buffers, freeze and corral checks, the heuristic (which starts from the
/// last parent's matching), and the state and successor buffers. Each thread
/// that expands states needs its own; the level data is shared.
pub(crate) struct Worker<H, const TUNNELS: bool, const CORRALS: bool> {
    expander: Expander<TUNNELS, CORRALS>,
    heuristic: H,
    /// The state being expanded, loaded from the tree.
    state: State,
    /// The successors of `state`, after `expand`.
    successors: Vec<Successor>,
}

impl<H: Heuristic, const TUNNELS: bool, const CORRALS: bool> Worker<H, TUNNELS, CORRALS> {
    pub(crate) fn new(data: Arc<LevelData>) -> Self {
        let heuristic = H::new(&data);
        // A placeholder until the first `load`.
        let state = State::new(
            Pos(0),
            FixedBitSet::with_capacity(data.size()),
            &data.zobrist,
        );

        Self {
            expander: Expander::new(data),
            heuristic,
            state,
            successors: Vec::new(),
        }
    }

    pub(crate) fn shared_data(&self) -> &Arc<LevelData> {
        self.expander.shared_data()
    }

    pub(crate) fn initial_state(&mut self, initial: &MoveState) -> State {
        self.expander.initial_state(initial)
    }

    /// The heuristic's estimate for `state`, `None` for a deadlock.
    pub(crate) fn evaluate(&mut self, state: &State) -> Option<u32> {
        self.heuristic.evaluate(state)
    }

    /// Loads the state of `node` to be expanded next.
    pub(crate) fn load<T>(&mut self, tree: &SearchTree<T>, node: Option<NodeId>) -> &State {
        tree.load(node, &mut self.state);
        &self.state
    }

    /// Generates the successors of the loaded state.
    pub(crate) fn expand(&mut self) -> ExpandCounts {
        self.successors.clear();
        self.expander.expand(&mut self.state, &mut self.successors)
    }

    /// The successors from the last `expand`, and the heuristic to estimate
    /// them with.
    pub(crate) fn successors(&mut self) -> (&[Successor], H::Successors<'_>) {
        (&self.successors, self.heuristic.successors(&self.state))
    }
}

#[cfg(test)]
mod tests {
    use super::Worker;
    use crate::heuristic::{MinMatching, SimpleLowerBound};

    #[test]
    fn workers_can_move_to_another_thread() {
        fn sendable<T: Send>() {}
        sendable::<Worker<SimpleLowerBound, false, false>>();
        sendable::<Worker<MinMatching, true, true>>();
    }
}
