pub mod astar;
pub mod bfs;
mod control;
mod worker;

use crate::heuristic::Heuristic;
use crate::heuristic::{
    ConflictMatching, FrozenConflictMatching, FrozenMatching, MinMatching, SimpleLowerBound,
};
use crate::limits::{SearchLimits, StopReason};
use crate::progress::{ProgressReport, ProgressReporter};
use astar::{AStarConfig, AStarSolver};
use bevyban_core::{Direction, MoveState};
use bfs::{BfsConfig, BfsSolver};

pub use crate::heuristic::HeuristicKind;

pub trait SokobanSolver: Send {
    fn solve(
        &mut self,
        initial: &MoveState,
        limits: &SearchLimits,
        reporter: &mut dyn ProgressReporter,
    ) -> SolverResult;
}

#[derive(Debug)]
pub enum SolverConfig<'a> {
    Bfs(BfsConfig<'a>),
    AStar(AStarConfig<'a>),
}

impl SolverConfig<'_> {
    pub fn create(&self) -> Box<dyn SokobanSolver> {
        match self {
            Self::Bfs(config) => Box::new(BfsSolver::new(config)),
            Self::AStar(config) => match config.heuristic {
                HeuristicKind::SimpleLowerBound => astar::<SimpleLowerBound>(config),
                HeuristicKind::MinMatching => astar::<MinMatching>(config),
                HeuristicKind::MatchingLinearConflicts => astar::<ConflictMatching>(config),
                HeuristicKind::MatchingFrozen => astar::<FrozenMatching>(config),
                HeuristicKind::MatchingFrozenLinearConflicts => {
                    astar::<FrozenConflictMatching>(config)
                }
            },
        }
    }
}

fn astar<H: Heuristic + Send + 'static>(config: &AStarConfig) -> Box<dyn SokobanSolver> {
    let (level, threads) = (config.level, config.threads);
    match (config.tunnels, config.corrals) {
        (false, false) => Box::new(AStarSolver::<H, false, false>::new(level, threads)),
        (false, true) => Box::new(AStarSolver::<H, false, true>::new(level, threads)),
        (true, false) => Box::new(AStarSolver::<H, true, false>::new(level, threads)),
        (true, true) => Box::new(AStarSolver::<H, true, true>::new(level, threads)),
    }
}

pub struct SolverResult {
    pub outcome: SearchOutcome,
    pub stats: ProgressReport,
}

impl SolverResult {
    pub fn solution(&self) -> Option<&[Direction]> {
        match &self.outcome {
            SearchOutcome::Solved(solution) => Some(solution),
            _ => None,
        }
    }
}

/// How a search ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchOutcome {
    /// The moves solving the level.
    Solved(Vec<Direction>),
    /// The whole search space was explored without finding a solution.
    Unsolvable,
    /// The search ended early; the level may or may not be solvable.
    Stopped(StopReason),
}
