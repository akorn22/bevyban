use crate::progress::{ProgressReport, ProgressReporter};
use crate::solver::bfs::{BfsConfig, BfsSolver};
use async_trait::async_trait;
use bevyban_core::{Direction, MoveState, MoveType, Pos, StaticLevel};
use fixedbitset::FixedBitSet;
use rand::prelude::StdRng;
use rand::{RngExt, SeedableRng};
use std::hash::Hash;

#[async_trait]
pub trait SokobanSolver: Send {
    fn solve(
        &mut self,
        level: &StaticLevel,
        initial: &MoveState,
        reporter: &mut dyn ProgressReporter,
    ) -> SolverResult;
}

#[derive(Debug)]
pub enum SolverConfig {
    Bfs(BfsConfig),
}

impl SolverConfig {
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

pub const DIRS: [Direction; 4] = [
    Direction::new(-1, 0),
    Direction::new(1, 0),
    Direction::new(0, -1),
    Direction::new(0, 1),
];

#[derive(Debug)]
pub struct Zobrist {
    pub player: Vec<u64>,
    pub boxes: Vec<u64>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct ZobristHash(pub u64);

impl Zobrist {
    pub fn new(num_positions: usize) -> Self {
        Self::new_with_seed(num_positions, 0xDEADBEEF)
    }

    pub fn new_with_seed(num_positions: usize, seed: u64) -> Self {
        let mut rng = StdRng::seed_from_u64(seed);

        Self {
            player: (0..num_positions).map(|_| rng.random::<u64>()).collect(),
            boxes: (0..num_positions).map(|_| rng.random::<u64>()).collect(),
        }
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
