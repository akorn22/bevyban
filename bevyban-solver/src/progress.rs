use std::fmt;

pub trait ProgressReporter {
    fn report_progress(&mut self, stats: &ProgressReport);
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
    fn report_progress(&mut self, _: &ProgressReport) {}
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
