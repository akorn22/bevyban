pub mod astar;
pub mod bfs;

use crate::heuristic::{MinMatching, SimpleLowerBound};
use crate::limits::{SearchLimits, StopReason};
use crate::progress::{ProgressReport, ProgressReporter};
use astar::{AStarConfig, AStarSolver};
use bevyban_core::{Direction, MoveState};
use bfs::{BfsConfig, BfsSolver};
use std::time::{Duration, Instant};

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
                HeuristicKind::SimpleLowerBound => {
                    Box::new(AStarSolver::<SimpleLowerBound>::new(config.level))
                }
                HeuristicKind::MinMatching => {
                    Box::new(AStarSolver::<MinMatching>::new(config.level))
                }
            },
        }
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

/// Search counters that don't live in the visited set or the frontier.
#[derive(Default)]
pub(crate) struct Counters {
    pub(crate) expanded: usize,
    pub(crate) generated: usize,
    pub(crate) pruned_dead_square: usize,
    pub(crate) pruned_freeze: usize,
}

impl Counters {
    pub(crate) fn report(&self, visited: usize, frontier: usize) -> ProgressReport {
        ProgressReport {
            expanded: self.expanded,
            generated: self.generated,
            visited,
            frontier,
            pruned_dead_square: self.pruned_dead_square,
            pruned_freeze: self.pruned_freeze,
        }
    }
}

/// Expansions between two progress reports (and time limit checks).
const REPORT_INTERVAL: usize = 5_000;

/// Enforces `SearchLimits` and forwards progress to the reporter.
pub(crate) struct SearchControl<'a> {
    reporter: &'a mut dyn ProgressReporter,
    max_expanded: usize,
    time_limit: Option<Duration>,
    start: Instant,
    /// Expansion count of the next progress report.
    next_report: usize,
    /// `min(next_report, max_expanded)`: below it, `checkpoint` has nothing
    /// to do, which keeps the per-expansion cost to one comparison.
    next_check: usize,
}

impl<'a> SearchControl<'a> {
    pub(crate) fn new(limits: &SearchLimits, reporter: &'a mut dyn ProgressReporter) -> Self {
        let max_expanded = limits.max_expanded.unwrap_or(usize::MAX);

        Self {
            reporter,
            max_expanded,
            time_limit: limits.time_limit,
            start: Instant::now(),
            next_report: 0,
            next_check: 0,
        }
    }

    /// Call before each expansion; `Some` means the search must stop.
    #[inline(always)]
    pub(crate) fn checkpoint(
        &mut self,
        counters: &Counters,
        visited: usize,
        frontier: usize,
    ) -> Option<StopReason> {
        if counters.expanded < self.next_check {
            return None;
        }
        self.checkpoint_slow(counters, visited, frontier)
    }

    #[cold]
    #[inline(never)]
    fn checkpoint_slow(
        &mut self,
        counters: &Counters,
        visited: usize,
        frontier: usize,
    ) -> Option<StopReason> {
        if counters.expanded >= self.max_expanded {
            return Some(StopReason::ExpansionLimit);
        }

        // Not at the expansion limit, so this is a report checkpoint.
        self.next_report += REPORT_INTERVAL;
        self.next_check = self.next_report.min(self.max_expanded);

        let report = counters.report(visited, frontier);
        if self.reporter.report_progress(&report).is_break() {
            return Some(StopReason::Cancelled);
        }

        if self
            .time_limit
            .is_some_and(|limit| self.start.elapsed() >= limit)
        {
            return Some(StopReason::TimeLimit);
        }

        None
    }

    /// Reports the final stats and builds the result.
    pub(crate) fn finish(&mut self, outcome: SearchOutcome, stats: ProgressReport) -> SolverResult {
        // The search is over either way, so a cancel request changes nothing.
        let _ = self.reporter.report_progress(&stats);
        SolverResult { outcome, stats }
    }
}
