use super::control::Counters;
use crate::heuristic::{Heuristic, SuccessorHeuristic};
use crate::level::LevelData;
use crate::state::State;
use crate::state::expand::{Expander, Successor};
use crate::state::tree::{NodeId, SearchTree};
use bevyban_core::{MoveState, Pos};
use fixedbitset::FixedBitSet;
use hashbrown::HashMap;
use std::sync::Arc;

/// A node of a round: its push count `g`, and the node itself.
pub(crate) type Entry = (u32, Option<NodeId>);

/// A successor that may be new to the tree, with its push count and estimate
/// (`None` for a deadlock the heuristic found).
pub(crate) struct Child {
    pub(crate) parent: Option<NodeId>,
    pub(crate) successor: Successor,
    pub(crate) g: u16,
    pub(crate) h: Option<u32>,
}

/// The heuristic's work for each node expanded in a round, so the next round
/// can start a node from its parent's (see `Heuristic::warm_start`).
///
/// One-at-a-time A* tends to expand a node right after its parent, so only the
/// pushed box differs from the matching it has at hand. In rounds, the node
/// before it is a sibling or cousin with more boxes moved, but its parent was
/// usually expanded in the round before.
pub(crate) struct WarmStarts<S> {
    /// `index[node]`: the snapshot of `node` in `snapshots`.
    index: HashMap<Option<NodeId>, usize>,
    /// Snapshots, reused between rounds; the first `index.len()` are valid.
    snapshots: Vec<S>,
}

impl<S: Default> WarmStarts<S> {
    pub(crate) fn new() -> Self {
        Self {
            index: HashMap::new(),
            snapshots: Vec::new(),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.index.clear();
    }

    /// The snapshot to fill for `node`.
    fn insert(&mut self, node: Option<NodeId>) -> &mut S {
        let slot = self.index.len();
        self.index.insert(node, slot);
        if self.snapshots.len() <= slot {
            self.snapshots.push(S::default());
        }
        &mut self.snapshots[slot]
    }

    fn get(&self, node: Option<NodeId>) -> Option<&S> {
        self.index.get(&node).map(|&slot| &self.snapshots[slot])
    }
}

/// Everything that changes while A* expands states: the expander's scratch
/// buffers, freeze and corral checks, the heuristic (which starts from the
/// last parent's matching), and the buffers for states and their successors.
/// Each thread that expands states needs its own; the level data is shared.
pub(crate) struct Worker<H, const TUNNELS: bool, const CORRALS: bool> {
    expander: Expander<TUNNELS, CORRALS>,
    heuristic: H,
    /// The state being expanded, loaded from the tree.
    state: State,
    /// The successors of `state`.
    successors: Vec<Successor>,
    /// Scratch space to look successors up in the tree.
    candidate: Vec<u64>,
    /// The successors of the round that may be new, in expansion order.
    children: Vec<Child>,
    /// What the round did.
    counters: Counters,
}

impl<H: Heuristic, const TUNNELS: bool, const CORRALS: bool> Worker<H, TUNNELS, CORRALS> {
    pub(crate) fn new(data: Arc<LevelData>) -> Self {
        let heuristic = H::new(&data);
        // A placeholder until the first round loads a state.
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
            candidate: Vec::new(),
            children: Vec::new(),
            counters: Counters::default(),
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

    /// Expands `batch` in order, collecting the successors that may be new
    /// to `tree` with their estimates. The tree isn't changed: a successor
    /// already stored with as few pushes is skipped, the rest are left for
    /// the caller to insert, which also catches duplicates within the round.
    ///
    /// Each node's heuristic starts from its parent's snapshot in `previous`
    /// when it's there, and leaves its own in `next`.
    ///
    /// Stops at the first solved state and returns its index in `batch`; the
    /// state is then left in `state()`.
    pub(crate) fn expand_round(
        &mut self,
        tree: &SearchTree<u16>,
        batch: &[Entry],
        previous: &WarmStarts<H::Snapshot>,
        next: &mut WarmStarts<H::Snapshot>,
    ) -> Option<usize> {
        self.children.clear();
        self.counters = Counters::default();

        for (index, &(g, node)) in batch.iter().enumerate() {
            tree.load(node, &mut self.state);
            self.counters.expanded += 1;
            if self.state.is_solved(self.expander.level()) {
                return Some(index);
            }

            self.successors.clear();
            let counts = self.expander.expand(&mut self.state, &mut self.successors);
            self.counters.pruned_dead_square += counts.dead_square;
            self.counters.pruned_freeze += counts.freeze;
            self.counters.tunnel_pushes += counts.tunnel_pushes;
            self.counters.corral_states += usize::from(counts.corral);

            if let Some(id) = node
                && let Some(snapshot) = previous.get(tree[id].parent())
            {
                self.heuristic.warm_start(snapshot);
            }
            let mut estimates = self.heuristic.successors(&self.state);
            for successor in &self.successors {
                self.counters.generated += 1;

                let g = g + u32::from(successor.pushes.get());
                let g = u16::try_from(g).expect("fewer than u16::MAX pushes");
                if tree
                    .get(node, successor, &mut self.candidate)
                    .is_some_and(|&best| best <= g)
                {
                    continue;
                }

                // `expand` never puts a box on a dead square, but a heuristic
                // can still detect a deadlock, e.g. boxes that can't all be
                // matched to distinct goals.
                let h = estimates.evaluate(successor);
                self.children.push(Child {
                    parent: node,
                    successor: *successor,
                    g,
                    h,
                });
            }

            // Estimating the successors leaves the node's own work intact.
            drop(estimates);
            self.heuristic.save(next.insert(node));
        }

        None
    }

    /// The state loaded last, i.e. the solved one after a round found it.
    pub(crate) fn state(&self) -> &State {
        &self.state
    }

    /// The successors from the last round that may be new.
    pub(crate) fn children(&self) -> &[Child] {
        &self.children
    }

    /// What the last round did.
    pub(crate) fn counters(&self) -> &Counters {
        &self.counters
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
