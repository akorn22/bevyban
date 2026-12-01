use super::control::Counters;
use crate::heuristic::{Heuristic, SuccessorHeuristic};
use crate::level::LevelData;
use crate::state::State;
use crate::state::expand::{Expander, Successor};
use crate::state::tree::{NodeId, Scratch, SearchTree};
use bevyban_core::{MoveState, Pos};
use fixedbitset::FixedBitSet;
use hashbrown::HashMap;
use std::sync::Arc;

/// What the search tree stores per A* node: the fewest pushes found to its
/// state, and whether the node was expanded. One `u16` like the pushes alone,
/// with the flag in the top bit, so it costs no memory per state.
#[derive(Clone, Copy)]
pub(crate) struct Best(u16);

impl Best {
    const EXPANDED: u16 = 1 << 15;

    pub(crate) fn new(g: u16) -> Self {
        assert!(g < Self::EXPANDED, "fewer than 2^15 pushes");
        Self(g)
    }

    pub(crate) fn g(self) -> u16 {
        self.0 & !Self::EXPANDED
    }

    pub(crate) fn expanded(self) -> bool {
        self.0 & Self::EXPANDED != 0
    }

    pub(crate) fn mark_expanded(&mut self) {
        self.0 |= Self::EXPANDED;
    }
}

/// A node of a round.
#[derive(Clone, Copy)]
pub(crate) struct Entry {
    /// Pushes to the node.
    pub(crate) g: u32,
    pub(crate) node: Option<NodeId>,
    /// Whether the node was expanded before, partially (see `Deferred`).
    pub(crate) again: bool,
}

/// A node that Partial Expansion A* expanded with some of its successors left
/// out, because their `f` was above the round's. It is queued again with the
/// lowest `f` among them, and its next expansion stores those.
pub(crate) struct Deferred {
    pub(crate) g: u32,
    pub(crate) node: Option<NodeId>,
    pub(crate) f: u32,
}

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
    scratch: Scratch,
}

/// What a chunk of a round produced: its children and deferred nodes, reused
/// between rounds, and what expanding it did.
#[derive(Default)]
pub(crate) struct ChunkOutput {
    pub(crate) children: Vec<Child>,
    /// The packed boxes of each child, `SearchTree::key_words` each, for
    /// `SearchTree::insert_packed`.
    pub(crate) keys: Vec<u64>,
    pub(crate) deferred: Vec<Deferred>,
    pub(crate) result: RoundResult,
}

/// What a worker's part of a round did.
#[derive(Default)]
pub(crate) struct RoundResult {
    pub(crate) counters: Counters,
    /// The index of the first solved node in the part, which ended it early.
    pub(crate) solved: Option<usize>,
}

impl<H: Heuristic, const TUNNELS: bool, const CORRALS: bool> Worker<H, TUNNELS, CORRALS> {
    /// `freeze`: whether pushes that freeze boxes off a goal are pruned.
    pub(crate) fn new(data: Arc<LevelData>, freeze: bool) -> Self {
        let heuristic = H::new(&data);
        // A placeholder until the first round loads a state.
        let state = State::new(
            Pos(0),
            FixedBitSet::with_capacity(data.size()),
            &data.zobrist,
        );

        let expander = Expander::new(data);
        Self {
            expander: if freeze {
                expander
            } else {
                expander.without_freeze()
            },
            heuristic,
            state,
            successors: Vec::new(),
            scratch: Scratch::default(),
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

    /// Expands `batch` in order, putting the successors that may be new to
    /// `tree` into `output.children`, with their estimates. The tree isn't changed: a
    /// successor already stored with as few pushes is skipped, the rest are
    /// left for the caller to insert, which also catches duplicates within
    /// the round.
    ///
    /// Each node's heuristic starts from its parent's snapshot when one of
    /// the `previous` tables has it, and leaves its own in `next`.
    ///
    /// With `partial` set to the round's `f`, this is Partial Expansion A*: a
    /// successor with a higher `f` is left out, and its node goes to
    /// `deferred` with the lowest such `f`. Only the successors that A* would
    /// expand next are stored then, while plain A* stores all of them and
    /// most are never expanded. The price is that a node is expanded again
    /// for each higher `f` among its successors.
    /// see: Takayuki Yoshizumi, Teruhisa Miura, Toru Ishida, "A* with Partial
    /// Expansion for Large Branching Factor Problems", AAAI 2000
    ///
    /// Stops at the first solved state.
    pub(crate) fn expand_round(
        &mut self,
        tree: &SearchTree<Best>,
        batch: &[Entry],
        partial: Option<u32>,
        previous: &[&WarmStarts<H::Snapshot>],
        next: &mut WarmStarts<H::Snapshot>,
        output: &mut ChunkOutput,
    ) {
        let ChunkOutput {
            children,
            keys,
            deferred,
            result,
        } = output;
        children.clear();
        keys.clear();
        deferred.clear();
        *result = RoundResult::default();
        let counters = &mut result.counters;
        let mut lookup = tree.lookup(&mut self.scratch);

        for (index, &Entry { g, node, again }) in batch.iter().enumerate() {
            lookup.load(node, &mut self.state);
            if again {
                counters.reexpanded += 1;
            } else {
                counters.expanded += 1;
            }
            if self.state.is_solved(self.expander.level()) {
                result.solved = Some(index);
                return;
            }

            self.successors.clear();
            let counts = self.expander.expand(&mut self.state, &mut self.successors);
            counters.add_expansion(&counts);

            if let Some(id) = node
                && let parent = tree[id].parent()
                && let Some(snapshot) = previous.iter().find_map(|table| table.get(parent))
            {
                self.heuristic.warm_start(snapshot);
            }
            let mut estimates = self.heuristic.successors(&self.state);
            // The lowest `f` of a successor left out, if any.
            let mut next_f: Option<u32> = None;
            for successor in &self.successors {
                counters.generated += 1;

                let child_g = g + u32::from(successor.pushes.get());
                let child_g = u16::try_from(child_g).expect("fewer than u16::MAX pushes");
                if lookup
                    .get(node, successor)
                    .is_some_and(|best| best.g() <= child_g)
                {
                    continue;
                }

                // `expand` never puts a box on a dead square, but a heuristic
                // can still detect a deadlock, e.g. boxes that can't all be
                // matched to distinct goals.
                let h = estimates.evaluate(successor);
                if let (Some(round_f), Some(h)) = (partial, h) {
                    let f = u32::from(child_g) + h;
                    if f > round_f {
                        next_f = Some(next_f.map_or(f, |next| next.min(f)));
                        continue;
                    }
                }
                keys.extend_from_slice(lookup.key());
                children.push(Child {
                    parent: node,
                    successor: *successor,
                    g: child_g,
                    h,
                });
            }
            if let Some(f) = next_f {
                deferred.push(Deferred { g, node, f });
            }

            // Estimating the successors leaves the node's own work intact.
            drop(estimates);
            self.heuristic.save(next.insert(node));
        }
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
