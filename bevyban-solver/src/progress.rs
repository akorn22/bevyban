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
