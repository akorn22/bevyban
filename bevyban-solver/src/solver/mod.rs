pub mod astar;
pub mod bfs;

use crate::heuristic::SimpleLowerBound;
use crate::progress::{ProgressReport, ProgressReporter};
use astar::{AStarConfig, AStarSolver};
use bevyban_core::{Direction, MoveState};
use bfs::{BfsConfig, BfsSolver};

pub use crate::heuristic::HeuristicKind;

pub trait SokobanSolver: Send {
    fn solve(&mut self, initial: &MoveState, reporter: &mut dyn ProgressReporter) -> SolverResult;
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
                HeuristicKind::SimpleLowerBound => {
                    Box::new(AStarSolver::<SimpleLowerBound>::new(config.level))
                }
            },
        }
    }
}

pub struct SolverResult {
    pub solution: Option<Vec<Direction>>,
    pub stats: ProgressReport,
}

/// Search counters that don't live in the visited set or the frontier.
#[derive(Default)]
pub(crate) struct Counters {
    pub(crate) expanded: usize,
    pub(crate) generated: usize,
    pub(crate) pruned_dead_square: usize,
}

impl Counters {
    pub(crate) fn report(&self, visited: usize, frontier: usize) -> ProgressReport {
        ProgressReport {
            expanded: self.expanded,
            generated: self.generated,
            visited,
            frontier,
            pruned_dead_square: self.pruned_dead_square,
        }
    }
}
