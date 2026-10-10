use crate::progress::{ProgressReport, ProgressReporter};
use crate::solver::bfs::{BfsConfig, BfsSolver};
use bevyban_core::{Direction, MoveState, MoveType, Pos, StaticLevel};
use fixedbitset::FixedBitSet;
use std::collections::HashSet;
use std::hash::{BuildHasherDefault, Hash, Hasher};

pub trait SokobanSolver: Send {
    fn solve(&mut self, initial: &MoveState, reporter: &mut dyn ProgressReporter) -> SolverResult;
}

#[derive(Debug)]
pub enum SolverConfig<'a> {
    Bfs(BfsConfig<'a>),
}

impl SolverConfig<'_> {
    pub fn create(&self) -> Box<dyn SokobanSolver> {
        match self {
            Self::Bfs(config) => Box::new(BfsSolver::new(config)),
        }
    }
}

pub struct SolverResult {
    pub solution: Option<Vec<Direction>>,
    pub stats: ProgressReport,
}

#[derive(Debug)]
pub struct Zobrist {
    pub player: Vec<u64>,
    pub boxes: Vec<u64>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct ZobristHash(pub u64);

/// A `ZobristHash` is already uniformly distributed, so hashing it a second
/// time would be wasted work: the hasher just passes the value through.
#[derive(Default)]
pub struct IdentityHasher(u64);

impl Hasher for IdentityHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, _: &[u8]) {
        unreachable!("IdentityHasher only supports u64 keys");
    }

    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

/// Transposition table keyed by Zobrist hash.
pub type ZobristSet = HashSet<ZobristHash, BuildHasherDefault<IdentityHasher>>;

impl Zobrist {
    pub fn new(num_positions: usize) -> Self {
        Self::new_with_seed(num_positions, 0xDEADBEEF)
    }

    pub fn new_with_seed(num_positions: usize, seed: u64) -> Self {
        let mut rng = SplitMix64(seed);

        Self {
            player: (0..num_positions).map(|_| rng.next()).collect(),
            boxes: (0..num_positions).map(|_| rng.next()).collect(),
        }
    }
}

/// Small deterministic generator, only used to fill the Zobrist tables.
/// see: https://rosettacode.org/wiki/Pseudo-random_numbers/Splitmix64
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

pub fn calculate_zobrist_hash(
    canonical_player: Pos,
    boxes: &FixedBitSet,
    zobrist: &Zobrist,
) -> ZobristHash {
    let mut hash = zobrist.player[canonical_player.0];

    for pos in boxes.ones() {
        hash ^= zobrist.boxes[pos];
    }

    ZobristHash(hash)
}

pub fn validate_solution(
    level: &StaticLevel,
    start: &MoveState,
    solution: &[Direction],
) -> Option<(u64, u64)> {
    let mut moves: u64 = 0;
    let mut pushes: u64 = 0;
    let mut state = start.clone();

    for dir in solution {
        {
            let t = state.move_player(*dir, level)?;
            match t {
                MoveType::Move => moves += 1,
                MoveType::Push => pushes += 1,
                _ => {}
            }
        }
    }

    Some((moves, pushes))
}

pub fn print_metrics(result: &ProgressReport, solution: Option<(u64, u64)>) {
    match solution {
        Some((moves, pushes)) => {
            println!(
                "\
Solution= {moves} moves, {pushes} pushes
generated={:>10}
expanded= {:>10}
visited=  {:>10}
pruned=   {:>10}",
                result.generated, result.expanded, result.visited, result.pruned_dead_square,
            );
        }
        None => {
            println!(
                "\
solution= None
generated={:>10}
expanded= {:>10}
visited=  {:>10}
pruned=   {:>10}",
                result.generated, result.expanded, result.visited, result.pruned_dead_square,
            );
        }
    }
}
