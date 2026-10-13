use super::control::{Counters, SearchControl};
use super::{SearchOutcome, SokobanSolver, SolverResult};
use crate::heuristic::{Heuristic, HeuristicKind, SuccessorHeuristic};
use crate::level::LevelData;
use crate::limits::SearchLimits;
use crate::progress::ProgressReporter;
use crate::reach::path::reconstruct_path;
use crate::state::expand::Expander;
use crate::state::tree::{NodeId, SearchTree};
use bevyban_core::{MoveState, StaticLevel};
use std::sync::Arc;

#[derive(Debug)]
pub struct AStarConfig<'a> {
    pub(super) level: &'a StaticLevel,
    pub(super) heuristic: HeuristicKind,
    pub(super) tunnels: bool,
    pub(super) corrals: bool,
}

impl<'a> AStarConfig<'a> {
    pub fn new(level: &'a StaticLevel) -> Self {
        Self {
            level,
            heuristic: HeuristicKind::default(),
            tunnels: true,
            corrals: true,
        }
    }

    pub fn with_heuristic(mut self, heuristic: HeuristicKind) -> Self {
        self.heuristic = heuristic;
        self
    }

    /// Whether boxes pushed into a tunnel are pushed through it in one step.
    /// On by default; it keeps the solution push-optimal.
    pub fn with_tunnels(mut self, tunnels: bool) -> Self {
        self.tunnels = tunnels;
        self
    }

    /// Whether a state with a PI-corral only gets the pushes of the corral's
    /// boxes. On by default; it keeps the solution push-optimal.
    pub fn with_corrals(mut self, corrals: bool) -> Self {
        self.corrals = corrals;
        self
    }
}

/// A* over push states with `g` = pushes so far and `f = g + h`. With an
/// admissible heuristic the first solution found uses the fewest pushes, like
/// BFS, but far fewer states are expanded. A successor can be several pushes
/// at once (tunnel macros, see `Expander`), so `g` grows by its push count, not
/// by one.
/// see: https://en.wikipedia.org/wiki/A*_search_algorithm
pub(crate) struct AStarSolver<H, const TUNNELS: bool, const CORRALS: bool> {
    expander: Expander<TUNNELS, CORRALS>,
    heuristic: H,
}

impl<H: Heuristic, const TUNNELS: bool, const CORRALS: bool> AStarSolver<H, TUNNELS, CORRALS> {
    pub(crate) fn new(level: &StaticLevel) -> Self {
        let expander = Expander::new(Arc::new(LevelData::new(level)));
        let heuristic = H::new(expander.data());

        Self {
            expander,
            heuristic,
        }
    }
}

impl<H: Heuristic + Send, const TUNNELS: bool, const CORRALS: bool> SokobanSolver
    for AStarSolver<H, TUNNELS, CORRALS>
{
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

        // Any box on a dead square: nothing to search.
        let Some(h) = self.heuristic.evaluate(&init) else {
            return control.finish(SearchOutcome::Unsolvable, counters.report(0, 0));
        };
        // Every state seen so far with the fewest pushes found to it, and the
        // pushes for reconstruction. A state can be generated through a worse
        // path first and improved before it is expanded.
        let Some(mut tree) = SearchTree::new(Arc::clone(self.expander.shared_data()), &init, 0u16)
        else {
            return control.finish(SearchOutcome::Unsolvable, counters.report(0, 0));
        };
        // Generated but unexpanded states, `None` for the initial one
        let mut open = BucketQueue::<Option<NodeId>>::default();
        open.push(h, 0, None);

        // The state being expanded, loaded from the tree, and its successors.
        let mut state = init;
        let mut successors = Vec::new();

        while let Some((g, node)) = open.pop() {
            tree.load(node, &mut state);

            // A cheaper path to this state was found after this entry was queued.
            if !tree.is_current(node, &state) {
                continue;
            }

            if let Some(reason) = control.checkpoint(&counters, tree.len(), open.len()) {
                let stats = counters.report(tree.len(), open.len());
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
                let stats = counters.report(tree.len(), open.len());
                return control.finish(SearchOutcome::Solved(solution), stats);
            }

            successors.clear();
            let counts = self.expander.expand(&mut state, &mut successors);

            let mut heuristic = self.heuristic.successors(&state);
            for successor in &successors {
                counters.generated += 1;

                let g = g + u32::from(successor.pushes.get());
                let pushes = u16::try_from(g).expect("fewer than u16::MAX pushes");
                let cheaper = |&best: &u16| pushes < best;
                let Some(id) = tree.insert(node, successor, pushes, cheaper) else {
                    continue;
                };

                // `expand` never puts a box on a dead square, but a heuristic
                // can still detect a deadlock, e.g. boxes that can't all be
                // matched to distinct goals.
                let Some(h) = heuristic.evaluate(successor) else {
                    continue;
                };

                open.push(g + h, g, Some(id));
            }
            counters.pruned_dead_square += counts.dead_square;
            counters.pruned_freeze += counts.freeze;
            counters.tunnel_pushes += counts.tunnel_pushes;
            counters.corral_states += usize::from(counts.corral);
        }

        let stats = counters.report(tree.len(), open.len());
        control.finish(SearchOutcome::Unsolvable, stats)
    }
}

/// Priority queue for small integer priorities: pops lowest `f` first, and
/// among equal `f` the highest `g`, i.e. the state closest to a solution.
/// see: https://en.wikipedia.org/wiki/Bucket_queue
struct BucketQueue<T> {
    /// `buckets[f][g]`; inner vectors are trimmed so the last one is non-empty.
    buckets: Vec<Vec<Vec<T>>>,
    /// No bucket below this `f` holds an item.
    min_f: usize,
    len: usize,
}

impl<T> Default for BucketQueue<T> {
    fn default() -> Self {
        Self {
            buckets: Vec::new(),
            min_f: 0,
            len: 0,
        }
    }
}

impl<T> BucketQueue<T> {
    fn len(&self) -> usize {
        self.len
    }

    fn push(&mut self, f: u32, g: u32, item: T) {
        let (f, g) = (f as usize, g as usize);

        if self.buckets.len() <= f {
            self.buckets.resize_with(f + 1, Vec::new);
        }
        let by_g = &mut self.buckets[f];
        if by_g.len() <= g {
            by_g.resize_with(g + 1, Vec::new);
        }
        by_g[g].push(item);

        self.min_f = self.min_f.min(f);
        self.len += 1;
    }

    /// The next item and its `g`.
    fn pop(&mut self) -> Option<(u32, T)> {
        while self.min_f < self.buckets.len() {
            let by_g = &mut self.buckets[self.min_f];

            while let Some(items) = by_g.last_mut() {
                if let Some(item) = items.pop() {
                    let g = by_g.len() - 1;
                    if by_g[g].is_empty() {
                        by_g.pop();
                    }
                    self.len -= 1;
                    return Some((g as u32, item));
                }
                by_g.pop();
            }

            self.min_f += 1;
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::BucketQueue;

    #[test]
    fn pops_lowest_f_then_highest_g() {
        let mut queue = BucketQueue::default();
        queue.push(5, 1, 'a');
        queue.push(3, 0, 'b');
        queue.push(5, 4, 'c');
        queue.push(3, 2, 'd');

        let order: Vec<_> = std::iter::from_fn(|| queue.pop()).collect();
        assert_eq!(order, [(2, 'd'), (0, 'b'), (4, 'c'), (1, 'a')]);
        assert_eq!(queue.len(), 0);
    }

    #[test]
    fn push_below_current_minimum() {
        let mut queue = BucketQueue::default();
        queue.push(4, 0, 'a');
        assert_eq!(queue.pop(), Some((0, 'a')));
        queue.push(2, 1, 'b');
        assert_eq!(queue.pop(), Some((1, 'b')));
        assert_eq!(queue.pop(), None);
    }
}
