use crate::resources::{MoveState, Pos, StaticLevel};
use crate::solver::bfs::{BfsConfig, BfsSolver};
use crate::solver::progress::{ProgressReport, ProgressReporter};
use async_trait::async_trait;
use bevy::math::IVec2;
use bevy::prelude::{Deref, DerefMut};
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
    pub solution: Option<Vec<IVec2>>,
    pub stats: ProgressReport,
}

pub const DIRS: [IVec2; 4] = [
    IVec2::new(-1, 0),
    IVec2::new(1, 0),
    IVec2::new(0, -1),
    IVec2::new(0, 1),
];

#[derive(Debug)]
pub struct Zobrist {
    pub player: Vec<u64>,
    pub boxes: Vec<u64>,
}

#[derive(Debug, Deref, DerefMut, Copy, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ZobristHash(u64);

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
    let mut hash = zobrist.player[*canonical_player];

    for pos in boxes.ones() {
        hash ^= zobrist.boxes[pos];
    }

    ZobristHash(hash)
}
