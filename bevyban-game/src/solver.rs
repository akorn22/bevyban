use bevyban_solver::progress::{ProgressReport, ProgressReporter};
use crossbeam::channel::Sender;
use std::ops::ControlFlow;

pub struct ChannelReporter {
    sender: Sender<ProgressReport>,
}

impl ChannelReporter {
    pub fn new(sender: Sender<ProgressReport>) -> ChannelReporter {
        Self { sender }
    }
}

impl ProgressReporter for ChannelReporter {
    fn report_progress(&mut self, stats: &ProgressReport) -> ControlFlow<()> {
        let _ = self.sender.try_send(ProgressReport {
            expanded: stats.expanded,
            generated: stats.generated,
            visited: stats.visited,
            frontier: stats.frontier,
            pruned_dead_square: stats.pruned_dead_square,
        });
        ControlFlow::Continue(())
    }
}
