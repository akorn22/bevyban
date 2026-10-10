pub mod bfs;

use crate::progress::{ProgressReport, ProgressReporter};
use bevyban_core::{Direction, MoveState};
use bfs::{BfsConfig, BfsSolver};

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
