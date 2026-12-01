use std::fmt;
use std::ops::ControlFlow;

pub trait ProgressReporter {
    /// Called periodically during a search. Returning `ControlFlow::Break`
    /// cancels the search, which then ends with `StopReason::Cancelled`.
    fn report_progress(&mut self, stats: &ProgressReport) -> ControlFlow<()>;
}

#[derive(Clone)]
pub struct ProgressReport {
    /// States expanded, each counted once.
    pub expanded: usize,
    /// Further expansions of states already expanded, by Partial Expansion
    /// A*, which stores a state's successors a few at a time.
    pub reexpanded: usize,
    /// Expanded states that A* stored and queued again because it found a
    /// cheaper path to them, which only an inconsistent heuristic causes.
    pub reopened: usize,
    pub generated: usize,
    pub visited: usize,
    pub frontier: usize,
    /// Pushes rejected because the box would end up on a dead square.
    pub pruned_dead_square: usize,
    /// Pushes rejected because they left boxes frozen off a goal.
    pub pruned_freeze: usize,
    /// Pushes made by tunnel macros after their first push: states the search
    /// skipped because the box had to be pushed on anyway.
    pub tunnel_pushes: usize,
    /// Expanded states whose pushes a PI-corral limited to the corral's boxes.
    pub corral_states: usize,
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
            "generated={} expanded={} reexpanded={} reopened={} visited={} frontier={} pruned_dead={} pruned_freeze={} tunnel_pushes={} corral_states={}",
            self.generated,
            self.expanded,
            self.reexpanded,
            self.reopened,
            self.visited,
            self.frontier,
            self.pruned_dead_square,
            self.pruned_freeze,
            self.tunnel_pushes,
            self.corral_states,
        )
    }
}
