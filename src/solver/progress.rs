use crossbeam::channel::Sender;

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

pub struct ChannelReporter {
    sender: Sender<ProgressReport>,
}

impl ChannelReporter {
    pub fn new(sender: Sender<ProgressReport>) -> ChannelReporter {
        Self { sender }
    }
}

impl ProgressReporter for ChannelReporter {
    fn report_progress(&mut self, stats: &ProgressReport) {
        let _ = self.sender.try_send(ProgressReport {
            expanded: stats.expanded,
            generated: stats.generated,
            visited: stats.visited,
            frontier: stats.frontier,
            pruned_dead_square: stats.pruned_dead_square,
        });
    }
}
