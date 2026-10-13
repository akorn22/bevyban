use super::control::{Counters, SearchControl};
use super::worker::{WarmStarts, Worker};
use super::{SearchOutcome, SokobanSolver, SolverResult};
use crate::heuristic::{Heuristic, HeuristicKind};
use crate::level::LevelData;
use crate::limits::SearchLimits;
use crate::progress::ProgressReporter;
use crate::reach::path::reconstruct_path;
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

/// Nodes expanded per round, see `AStarSolver`. A constant, not tied to the
/// number of threads, so the search does the same work with any number.
const ROUND_SIZE: usize = 64;

/// A* over push states with `g` = pushes so far and `f = g + h`. With an
/// admissible heuristic the first solution found uses the fewest pushes, like
/// BFS, but far fewer states are expanded. A successor can be several pushes
/// at once (tunnel macros, see `Expander`), so `g` grows by its push count, not
/// by one.
///
/// It expands in rounds: a worker expands up to `ROUND_SIZE` nodes with the
/// lowest `f` without changing the tree, then the new successors are stored
/// in order. Rounds are what later lets several workers expand at once.
/// see: https://en.wikipedia.org/wiki/A*_search_algorithm
pub(crate) struct AStarSolver<H, const TUNNELS: bool, const CORRALS: bool> {
    worker: Worker<H, TUNNELS, CORRALS>,
}

impl<H: Heuristic, const TUNNELS: bool, const CORRALS: bool> AStarSolver<H, TUNNELS, CORRALS> {
    pub(crate) fn new(level: &StaticLevel) -> Self {
        Self {
            worker: Worker::new(Arc::new(LevelData::new(level))),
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
        let worker = &mut self.worker;
        let data = Arc::clone(worker.shared_data());
        let init = worker.initial_state(initial);

        let mut counters = Counters::default();

        // Any box on a dead square: nothing to search.
        let Some(h) = worker.evaluate(&init) else {
            return control.finish(SearchOutcome::Unsolvable, counters.report(0, 0));
        };
        // Every state seen so far with the fewest pushes found to it, and the
        // pushes for reconstruction. A state can be generated through a worse
        // path first and improved before it is expanded.
        let Some(mut tree) = SearchTree::new(Arc::clone(&data), &init, 0u16) else {
            return control.finish(SearchOutcome::Unsolvable, counters.report(0, 0));
        };
        // Generated but unexpanded states, `None` for the initial one
        let mut open = BucketQueue::<Option<NodeId>>::default();
        open.push(h, 0, None);

        // The nodes of the current round, and the heuristic's work for the
        // nodes of the last round and this one.
        let mut batch = Vec::with_capacity(ROUND_SIZE);
        let mut previous = WarmStarts::new();
        let mut next = WarmStarts::new();

        loop {
            if let Some(reason) = control.checkpoint(&counters, tree.len(), open.len()) {
                let stats = counters.report(tree.len(), open.len());
                return control.finish(SearchOutcome::Stopped(reason), stats);
            }

            // Up to `ROUND_SIZE` nodes with the lowest `f`. Expanding them in
            // any order is the same as one after another: none of their
            // successors can reach another of them with fewer pushes, as the
            // estimate is consistent.
            let round_size = ROUND_SIZE.min(control.budget(&counters));
            let Some(f) = open.peek_f() else {
                break;
            };
            batch.clear();
            while batch.len() < round_size && open.peek_f() == Some(f) {
                let (g, node) = open.pop().expect("peek_f found an item");
                // A cheaper path to this state was found after it was queued.
                if tree.is_current(node) {
                    batch.push((g, node));
                }
            }

            // Phase A: expand the round, leaving the tree as it is.
            next.clear();
            let solved = worker.expand_round(&tree, &batch, &previous, &mut next);
            std::mem::swap(&mut previous, &mut next);
            counters.add(worker.counters());

            if let Some(index) = solved {
                let node = batch[index].1;
                let solution =
                    reconstruct_path(node, worker.state(), initial_player_pos, &tree, &data.level);
                let stats = counters.report(tree.len(), open.len());
                return control.finish(SearchOutcome::Solved(solution), stats);
            }

            // Phase B: store the new successors, in order.
            for child in worker.children() {
                let cheaper = |&best: &u16| child.g < best;
                let Some(id) = tree.insert(child.parent, &child.successor, child.g, cheaper) else {
                    continue;
                };
                if let Some(h) = child.h {
                    let g = u32::from(child.g);
                    open.push(g + h, g, Some(id));
                }
            }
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

    /// The lowest `f` of any item.
    fn peek_f(&mut self) -> Option<u32> {
        while self.min_f < self.buckets.len() {
            if !self.buckets[self.min_f].is_empty() {
                return Some(self.min_f as u32);
            }
            self.min_f += 1;
        }
        None
    }

    /// The next item and its `g`.
    fn pop(&mut self) -> Option<(u32, T)> {
        while self.min_f < self.buckets.len() {
            let by_g = &mut self.buckets[self.min_f];

            while let Some(items) = by_g.last_mut() {
                if let Some(item) = items.pop() {
                    let g = by_g.len() - 1;
                    while by_g.last().is_some_and(Vec::is_empty) {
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

    #[test]
    fn peek_f_skips_buckets_emptied_with_gaps_in_g() {
        // Popping the item at g = 4 leaves empty lists at g = 2 and 3 behind
        // the one at g = 1, which must not count as items.
        let mut queue = BucketQueue::default();
        queue.push(5, 1, 'a');
        queue.push(5, 4, 'b');
        queue.push(7, 0, 'c');

        assert_eq!(queue.peek_f(), Some(5));
        assert_eq!(queue.pop(), Some((4, 'b')));
        assert_eq!(queue.peek_f(), Some(5));
        assert_eq!(queue.pop(), Some((1, 'a')));
        assert_eq!(queue.peek_f(), Some(7));
        assert_eq!(queue.pop(), Some((0, 'c')));
        assert_eq!(queue.peek_f(), None);
    }
}
