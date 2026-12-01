use super::{SearchOutcome, SolverResult};
use crate::limits::{SearchLimits, StopReason};
use crate::progress::{ProgressReport, ProgressReporter};
use crate::state::expand::ExpandCounts;
use std::time::Duration;
// `std::time::Instant::now` panics on wasm32-unknown-unknown.
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

/// Search counters that don't live in the visited set or the frontier.
#[derive(Default)]
pub(crate) struct Counters {
    /// States expanded for the first time; the expansion limit counts these.
    pub(crate) expanded: usize,
    pub(crate) reexpanded: usize,
    /// Expanded states stored again because a cheaper path to them turned up.
    pub(crate) reopened: usize,
    pub(crate) generated: usize,
    pub(crate) pruned_dead_square: usize,
    pub(crate) pruned_freeze: usize,
    pub(crate) tunnel_pushes: usize,
    pub(crate) corral_states: usize,
}

impl Counters {
    /// Adds the counts of `other`, e.g. a round of expansions, to these.
    pub(crate) fn add(&mut self, other: &Counters) {
        self.expanded += other.expanded;
        self.reexpanded += other.reexpanded;
        self.reopened += other.reopened;
        self.generated += other.generated;
        self.pruned_dead_square += other.pruned_dead_square;
        self.pruned_freeze += other.pruned_freeze;
        self.tunnel_pushes += other.tunnel_pushes;
        self.corral_states += other.corral_states;
    }

    /// Adds the counts of one expansion.
    pub(crate) fn add_expansion(&mut self, counts: &ExpandCounts) {
        self.pruned_dead_square += counts.dead_square;
        self.pruned_freeze += counts.freeze;
        self.tunnel_pushes += counts.tunnel_pushes;
        self.corral_states += usize::from(counts.corral);
    }

    pub(crate) fn report(&self, visited: usize, frontier: usize) -> ProgressReport {
        ProgressReport {
            expanded: self.expanded,
            reexpanded: self.reexpanded,
            reopened: self.reopened,
            generated: self.generated,
            visited,
            frontier,
            pruned_dead_square: self.pruned_dead_square,
            pruned_freeze: self.pruned_freeze,
            tunnel_pushes: self.tunnel_pushes,
            corral_states: self.corral_states,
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

    /// How many more states may be expanded before the expansion limit.
    pub(crate) fn budget(&self, counters: &Counters) -> usize {
        self.max_expanded.saturating_sub(counters.expanded)
    }

    /// Reports the final stats and builds the result.
    pub(crate) fn finish(&mut self, outcome: SearchOutcome, stats: ProgressReport) -> SolverResult {
        // The search is over either way, so a cancel request changes nothing.
        let _ = self.reporter.report_progress(&stats);
        SolverResult { outcome, stats }
    }
}
