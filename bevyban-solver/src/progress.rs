use std::fmt;
use std::ops::ControlFlow;

pub trait ProgressReporter {
    /// Called periodically during a search. Returning `ControlFlow::Break`
    /// cancels the search, which then ends with `StopReason::Cancelled`.
    fn report_progress(&mut self, stats: &ProgressReport) -> ControlFlow<()>;
}

pub struct ProgressReport {
    pub expanded: usize,
    pub generated: usize,
    pub visited: usize,
    pub frontier: usize,
    pub pruned_dead_square: usize,
}

pub struct NoopReporter;

impl ProgressReporter for NoopReporter {
    fn report_progress(&mut self, _: &ProgressReport) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}

/// Formats the counters as logfmt (`key=value` pairs separated by spaces),
/// so callers can prepend their own pairs to the same line.
/// see: https://brandur.org/logfmt
impl fmt::Display for ProgressReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "generated={} expanded={} visited={} frontier={} pruned={}",
            self.generated, self.expanded, self.visited, self.frontier, self.pruned_dead_square,
        )
    }
}
