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

pub fn print_metrics(result: &ProgressReport, solution: Option<(u64, u64)>) {
    match solution {
        Some((moves, pushes)) => {
            println!(
                "\
Solution= {moves} moves, {pushes} pushes
generated={:>10}
expanded= {:>10}
visited=  {:>10}
pruned=   {:>10}",
                result.generated, result.expanded, result.visited, result.pruned_dead_square,
            );
        }
        None => {
            println!(
                "\
solution= None
generated={:>10}
expanded= {:>10}
visited=  {:>10}
pruned=   {:>10}",
                result.generated, result.expanded, result.visited, result.pruned_dead_square,
            );
        }
    }
}
