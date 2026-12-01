use super::control::{Counters, SearchControl};
use super::worker::{Best, ChunkOutput, Entry, WarmStarts, Worker};
use super::{SearchOutcome, SokobanSolver, SolverResult};
use crate::heuristic::{Heuristic, HeuristicKind};
use crate::level::LevelData;
use crate::limits::SearchLimits;
use crate::progress::ProgressReporter;
use crate::reach::path::reconstruct_path;
use crate::state::tree::{NodeId, SearchTree};
use bevyban_core::{MoveState, StaticLevel};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

#[derive(Debug)]
pub struct AStarConfig<'a> {
    pub(super) level: &'a StaticLevel,
    pub(super) heuristic: HeuristicKind,
    pub(super) tunnels: bool,
    pub(super) corrals: bool,
    pub(super) freeze: bool,
    pub(super) threads: NonZeroUsize,
    pub(super) partial_expansion: bool,
}

impl<'a> AStarConfig<'a> {
    pub fn new(level: &'a StaticLevel) -> Self {
        Self {
            level,
            heuristic: HeuristicKind::default(),
            tunnels: true,
            corrals: true,
            freeze: true,
            threads: std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN),
            partial_expansion: true,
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

    /// Whether pushes that leave boxes frozen off a goal are pruned. On by
    /// default; it keeps the solution push-optimal.
    pub fn with_freeze(mut self, freeze: bool) -> Self {
        self.freeze = freeze;
        self
    }

    /// How many threads expand states, the calling one included. All cores
    /// by default. The result and the stats are the same for any number.
    pub fn with_threads(mut self, threads: NonZeroUsize) -> Self {
        self.threads = threads;
        self
    }

    /// Whether to use Partial Expansion A*, which stores far fewer states
    /// but expands some of them several times (see `Worker::expand_round`).
    /// On by default. It keeps the solution push-optimal.
    pub fn with_partial_expansion(mut self, partial_expansion: bool) -> Self {
        self.partial_expansion = partial_expansion;
        self
    }
}

/// Nodes expanded per round, see `AStarSolver`. A constant, not tied to the
/// number of threads, so the search does the same work with any number.
const ROUND_SIZE: usize = 1024;

/// Nodes a thread claims at a time within a round. Expansion costs vary a
/// lot between nodes, so threads take small chunks until none are left
/// instead of equal shares, which would leave them waiting for the slowest.
const CHUNK_SIZE: usize = 16;

/// A* over push states with `g` = pushes so far and `f = g + h`. With an
/// admissible heuristic the first solution found uses the fewest pushes, like
/// BFS, but far fewer states are expanded. A successor can be several pushes
/// at once (tunnel macros, see `Expander`), so `g` grows by its push count, not
/// by one.
///
/// With a consistent heuristic, a state is first expanded with the fewest
/// pushes to it. With one that is only admissible, such as
/// `FrozenConflictMatching`, a cheaper path to an expanded state can turn up
/// later, through a successor whose estimate dropped by more than its pushes.
/// The tree then stores the state again with the fewer pushes, and it is
/// queued and expanded again. That is A* with re-opening, which still finds
/// the fewest pushes first: until then, some state on a cheapest solution is
/// queued with its fewest pushes and an `f` of at most that solution's pushes.
/// see: Judea Pearl, "Heuristics: Intelligent Search Strategies for Computer
/// Problem Solving", Addison-Wesley, 1984
///
/// It expands in rounds of up to `ROUND_SIZE` nodes with the lowest `f`. In
/// phase A, the threads' workers claim chunks of the round and expand them,
/// reading the tree but not changing it. In phase B, the calling thread stores
/// the new successors in round order. So the search doesn't depend on how
/// many threads share the work, or which one expanded what.
/// see: https://en.wikipedia.org/wiki/A*_search_algorithm
pub(crate) struct AStarSolver<H, const TUNNELS: bool, const CORRALS: bool> {
    /// One per thread; the first one runs on the calling thread.
    workers: Vec<Worker<H, TUNNELS, CORRALS>>,
    partial_expansion: bool,
}

impl<H: Heuristic, const TUNNELS: bool, const CORRALS: bool> AStarSolver<H, TUNNELS, CORRALS> {
    pub(crate) fn new(config: &AStarConfig) -> Self {
        let data = Arc::new(LevelData::new(config.level));
        Self {
            workers: (0..config.threads.get())
                .map(|_| Worker::new(Arc::clone(&data), config.freeze))
                .collect(),
            partial_expansion: config.partial_expansion,
        }
    }
}

/// A queued node, with whether it was expanded before (see `Entry`), in one
/// `u32` like the node alone: node numbers stay below 2^31.
#[derive(Clone, Copy)]
struct Queued(u32);

impl Queued {
    const AGAIN: u32 = 1 << 31;

    fn new(node: Option<NodeId>, again: bool) -> Self {
        let raw = NodeId::to_raw(node);
        assert!(raw < Self::AGAIN, "fewer than 2^31 nodes");
        Self(raw | if again { Self::AGAIN } else { 0 })
    }

    fn node(self) -> Option<NodeId> {
        NodeId::from_raw(self.0 & !Self::AGAIN)
    }

    fn again(self) -> bool {
        self.0 & Self::AGAIN != 0
    }
}

/// What a helper thread needs to know to start a round.
#[derive(Clone, Copy)]
struct Round {
    /// Which half of `Shared::warm` the round writes.
    parity: usize,
    /// The round's `f` when it is a partial expansion, see `expand_round`.
    partial: Option<u32>,
}

/// The calling thread's connection to a helper thread: it sends a `Round` to
/// start a round, and the helper answers when it's done.
struct Helper {
    rounds: Sender<Round>,
    done: Receiver<()>,
}

/// What the threads share during a round. Phase A only reads `tree` and
/// `batch`; phase B, on the calling thread, writes them while the helpers
/// wait for the next round.
struct Shared<S> {
    tree: RwLock<SearchTree<Best>>,
    batch: RwLock<Vec<Entry>>,
    /// The next chunk of the batch to claim.
    next_chunk: AtomicUsize,
    /// The first chunk that found a solved node, `usize::MAX` for none yet.
    /// Chunks after it don't matter, so they are skipped.
    solved_chunk: AtomicUsize,
    /// One slot per chunk of a full round, filled by whichever thread claims
    /// the chunk.
    chunks: Vec<Mutex<ChunkOutput>>,
    /// The heuristic's work, one table per worker and round parity: index
    /// `parity * workers + worker`. A round reads all tables of the other
    /// parity and writes its own.
    warm: Vec<RwLock<WarmStarts<S>>>,
    workers: usize,
}

impl<S: Default> Shared<S> {
    /// Expands chunks of `round` until none are left, as worker `index`.
    /// Threads that are faster just claim more.
    fn work<H, const TUNNELS: bool, const CORRALS: bool>(
        &self,
        worker: &mut Worker<H, TUNNELS, CORRALS>,
        index: usize,
        round: Round,
    ) where
        H: Heuristic<Snapshot = S>,
    {
        let Round { parity, partial } = round;
        let tree = read(&self.tree);
        let batch = read(&self.batch);
        let last = (1 - parity) * self.workers;
        let previous: Vec<_> = self.warm[last..last + self.workers]
            .iter()
            .map(read)
            .collect();
        let previous: Vec<&WarmStarts<S>> = previous.iter().map(|table| &**table).collect();
        let mut next = write(&self.warm[parity * self.workers + index]);
        next.clear();

        loop {
            let chunk = self.next_chunk.fetch_add(1, Ordering::Relaxed);
            let start = chunk * CHUNK_SIZE;
            if start >= batch.len() {
                break;
            }
            if chunk > self.solved_chunk.load(Ordering::Relaxed) {
                continue;
            }

            let range = start..(start + CHUNK_SIZE).min(batch.len());
            let mut output = lock(&self.chunks[chunk]);
            worker.expand_round(
                &tree,
                &batch[range],
                partial,
                &previous,
                &mut next,
                &mut output,
            );
            if output.result.solved.is_some() {
                self.solved_chunk.fetch_min(chunk, Ordering::Relaxed);
            }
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
        let workers = self.workers.len();
        let (first, helpers) = self.workers.split_first_mut().expect("at least one worker");
        let data = Arc::clone(first.shared_data());
        let init = first.initial_state(initial);

        let mut counters = Counters::default();

        // Any box on a dead square: nothing to search.
        let Some(h) = first.evaluate(&init) else {
            return control.finish(SearchOutcome::Unsolvable, counters.report(0, 0));
        };
        // Every state seen so far with the fewest pushes found to it, and the
        // pushes for reconstruction. A state can be generated through a worse
        // path first and improved before it is expanded.
        let Some(tree) = SearchTree::new(Arc::clone(&data), &init, Best::new(0)) else {
            return control.finish(SearchOutcome::Unsolvable, counters.report(0, 0));
        };
        // Generated but unexpanded states, `None` for the initial one
        let mut open = BucketQueue::<Queued>::default();
        open.push(h, 0, Queued::new(None, false));

        let shared = Shared {
            tree: RwLock::new(tree),
            batch: RwLock::new(Vec::with_capacity(ROUND_SIZE)),
            next_chunk: AtomicUsize::new(0),
            solved_chunk: AtomicUsize::new(usize::MAX),
            chunks: (0..ROUND_SIZE.div_ceil(CHUNK_SIZE))
                .map(|_| Mutex::default())
                .collect(),
            warm: (0..2 * workers)
                .map(|_| RwLock::new(WarmStarts::new()))
                .collect(),
            workers,
        };

        std::thread::scope(|scope| {
            let mut links = Vec::new();
            for (offset, worker) in helpers.iter_mut().enumerate() {
                let (rounds, round_receiver) = channel();
                let (done_sender, done) = channel();
                let shared = &shared;
                scope.spawn(move || {
                    // Ends when the search drops the round sender.
                    for round in round_receiver {
                        shared.work(worker, offset + 1, round);
                        if done_sender.send(()).is_err() {
                            break;
                        }
                    }
                });
                links.push(Helper { rounds, done });
            }

            let mut parity = 0;

            loop {
                // Written only to mark the round's nodes as expanded; the
                // helpers wait for the round meanwhile.
                let mut tree = write(&shared.tree);
                if let Some(reason) = control.checkpoint(&counters, tree.len(), open.len()) {
                    let stats = counters.report(tree.len(), open.len());
                    return control.finish(SearchOutcome::Stopped(reason), stats);
                }

                // Up to `ROUND_SIZE` nodes with the lowest `f`. With a
                // consistent estimate, expanding them in any order is the same
                // as one after another: none of their successors can reach
                // another of them with fewer pushes. With one that is only
                // admissible, one can, and that node is then expanded again
                // from its cheaper path in a later round, see `AStarSolver`.
                let round_size = ROUND_SIZE.min(control.budget(&counters));
                let Some(f) = open.peek_f() else {
                    break;
                };
                let mut batch = write(&shared.batch);
                batch.clear();
                while batch.len() < round_size && open.peek_f() == Some(f) {
                    let (g, queued) = open.pop().expect("peek_f found an item");
                    let node = queued.node();
                    // A cheaper path to this state was found after it was queued.
                    if tree.is_current(node) {
                        tree.extra_mut(node).mark_expanded();
                        batch.push(Entry {
                            g,
                            node,
                            again: queued.again(),
                        });
                    }
                }
                let chunks = batch.len().div_ceil(CHUNK_SIZE);
                drop(batch);
                drop(tree);

                // Phase A: all threads expand chunks until none are left.
                shared.next_chunk.store(0, Ordering::Relaxed);
                shared.solved_chunk.store(usize::MAX, Ordering::Relaxed);
                let round = Round {
                    parity,
                    partial: self.partial_expansion.then_some(f),
                };
                for helper in &links {
                    helper
                        .rounds
                        .send(round)
                        .expect("helper threads run until the search ends");
                }
                shared.work(first, 0, round);
                for helper in &links {
                    helper.done.recv().expect("a helper thread panicked");
                }
                parity = 1 - parity;

                // The first solved node in round order ends the search. A chunk
                // stops at its first one, so the chunks up to it count exactly
                // the nodes up to it, however the threads shared them.
                let outputs: Vec<_> = shared.chunks[..chunks].iter().map(lock).collect();
                let solved = outputs
                    .iter()
                    .position(|output| output.result.solved.is_some());
                for output in &outputs[..solved.map_or(chunks, |chunk| chunk + 1)] {
                    counters.add(&output.result.counters);
                }
                if let Some(chunk) = solved {
                    let index = chunk * CHUNK_SIZE
                        + outputs[chunk].result.solved.expect("this chunk solved it");
                    let tree = read(&shared.tree);
                    let node = read(&shared.batch)[index].node;
                    let mut state = init.clone();
                    tree.load(node, &mut state);
                    let solution =
                        reconstruct_path(node, &state, initial_player_pos, &tree, &data.level);
                    let stats = counters.report(tree.len(), open.len());
                    return control.finish(SearchOutcome::Solved(solution), stats);
                }

                // Phase B: store the new successors, in round order.
                let mut tree = write(&shared.tree);
                let words = tree.key_words();
                let children = outputs
                    .iter()
                    .flat_map(|output| output.children.iter().zip(output.keys.chunks_exact(words)));
                for (child, key) in children {
                    // A cheaper path to an expanded state re-opens it, which
                    // only happens with an inconsistent estimate.
                    let cheaper = |best: &Best| {
                        let cheaper = child.g < best.g();
                        counters.reopened += usize::from(cheaper && best.expanded());
                        cheaper
                    };
                    let best = Best::new(child.g);
                    let Some(id) =
                        tree.insert_packed(child.parent, &child.successor, key, best, cheaper)
                    else {
                        continue;
                    };
                    if let Some(h) = child.h {
                        let g = u32::from(child.g);
                        open.push(g + h, g, Queued::new(Some(id), false));
                    }
                }
                // A deferred node whose state is stored again with fewer
                // pushes before it is popped is dropped then, like any other.
                for deferred in outputs.iter().flat_map(|output| &output.deferred) {
                    let queued = Queued::new(deferred.node, true);
                    open.push(deferred.f, deferred.g, queued);
                }
            }

            let tree = read(&shared.tree);
            let stats = counters.report(tree.len(), open.len());
            control.finish(SearchOutcome::Unsolvable, stats)
        })
    }
}

/// Locks `lock` for reading. It can't be poisoned: a panic on one thread
/// ends the whole search, which `std::thread::scope` passes on.
fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().expect("no thread panicked holding it")
}

/// Like `read`, for writing.
fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().expect("no thread panicked holding it")
}

/// Like `read`, for a `Mutex`.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("no thread panicked holding it")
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
