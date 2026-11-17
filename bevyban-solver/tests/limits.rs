use bevyban_core::{MoveState, StaticLevel, parse_sok};
use bevyban_solver::limits::{SearchLimits, StopReason};
use bevyban_solver::progress::{NoopReporter, ProgressReport, ProgressReporter};
use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use bevyban_solver::solver::{HeuristicKind, SearchOutcome, SolverConfig};
use std::ops::ControlFlow;
use std::time::Duration;

fn big_level() -> (StaticLevel, MoveState) {
    let levels = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/XSokoban_90.xsb").unwrap(),
    )
    .unwrap();
    levels[0].to_level()
}

fn configs(level: &StaticLevel) -> [SolverConfig<'_>; 3] {
    // we explicitly use the simple lower bound heuristic here as it needs way more expansions
    let astar = || AStarConfig::new(level).with_heuristic(HeuristicKind::SimpleLowerBound);
    [
        SolverConfig::Bfs(BfsConfig::new(level)),
        SolverConfig::AStar(astar()),
        SolverConfig::AStar(astar().with_partial_expansion(false)),
    ]
}

#[test]
fn stops_at_expansion_limit() {
    let (level, start) = big_level();
    let limits = SearchLimits::default().with_max_expanded(1_000);

    for config in configs(&level) {
        let result = config.create().solve(&start, &limits, &mut NoopReporter);
        assert_eq!(
            result.outcome,
            SearchOutcome::Stopped(StopReason::ExpansionLimit),
            "{config:?}"
        );
        assert_eq!(result.stats.expanded, 1_000, "{config:?}");
    }
}

#[test]
fn stops_at_time_limit() {
    let (level, start) = big_level();
    let limits = SearchLimits::default().with_time_limit(Duration::ZERO);

    for config in configs(&level) {
        let result = config.create().solve(&start, &limits, &mut NoopReporter);
        assert_eq!(
            result.outcome,
            SearchOutcome::Stopped(StopReason::TimeLimit),
            "{config:?}"
        );
    }
}

/// Cancels at the second progress report.
struct CancelAfterOne(usize);

impl ProgressReporter for CancelAfterOne {
    fn report_progress(&mut self, _: &ProgressReport) -> ControlFlow<()> {
        self.0 += 1;
        if self.0 > 1 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

#[test]
fn reporter_can_cancel() {
    let (level, start) = big_level();

    for config in configs(&level) {
        let mut reporter = CancelAfterOne(0);
        let result = config
            .create()
            .solve(&start, &SearchLimits::default(), &mut reporter);
        assert_eq!(
            result.outcome,
            SearchOutcome::Stopped(StopReason::Cancelled),
            "{config:?}"
        );
        assert!(result.stats.expanded < 100_000, "{config:?}");
    }
}
