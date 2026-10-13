use bevyban_solver::progress::{ProgressReport, ProgressReporter};
use crossbeam::channel::Sender;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Forwards progress to the game and cancels the search once `cancel` is set.
pub struct ChannelReporter {
    sender: Sender<ProgressReport>,
    cancel: Arc<AtomicBool>,
}

impl ChannelReporter {
    pub fn new(sender: Sender<ProgressReport>, cancel: Arc<AtomicBool>) -> ChannelReporter {
        Self { sender, cancel }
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
            pruned_freeze: stats.pruned_freeze,
            tunnel_pushes: stats.tunnel_pushes,
            corral_states: stats.corral_states,
        });
        if self.cancel.load(Ordering::Relaxed) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}
