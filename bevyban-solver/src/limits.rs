use std::fmt;
use std::time::Duration;

/// Bounds on a single `solve` call. A search that hits one stops with
/// `SearchOutcome::Stopped` instead of running until it finds an answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchLimits {
    /// Stop after expanding this many states.
    pub max_expanded: Option<usize>,
    /// Stop after this much wall-clock time. Checked periodically, so the
    /// search may run slightly longer.
    pub time_limit: Option<Duration>,
}

impl SearchLimits {
    pub fn with_max_expanded(mut self, max_expanded: usize) -> Self {
        self.max_expanded = Some(max_expanded);
        self
    }

    pub fn with_time_limit(mut self, time_limit: Duration) -> Self {
        self.time_limit = Some(time_limit);
        self
    }
}

/// Why a search stopped before deciding whether the level is solvable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// The `ProgressReporter` asked to stop.
    Cancelled,
    ExpansionLimit,
    TimeLimit,
}

impl fmt::Display for StopReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Cancelled => "cancelled",
            Self::ExpansionLimit => "expansion_limit",
            Self::TimeLimit => "time_limit",
        })
    }
}
