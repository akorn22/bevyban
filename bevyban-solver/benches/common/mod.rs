use bevyban_core::{MoveState, StaticLevel, parse_sok};
use bevyban_solver::limits::SearchLimits;
use bevyban_solver::progress::NoopReporter;
use bevyban_solver::solver::{SokobanSolver, SolverResult};
use bevyban_solver::validate::Outcome;
use criterion::{BatchSize, BenchmarkGroup, measurement::WallTime};
use std::hint::black_box;
use std::ops::Range;

pub fn benchmark_solver<S>(
    group: &mut BenchmarkGroup<'_, WallTime>,
    solver_name: &str,
    levels: &[(StaticLevel, MoveState)],
    create_solver: S,
) where
    S: Fn(&StaticLevel) -> Box<dyn SokobanSolver>,
{
    for (index, (level, start)) in levels.iter().enumerate() {
        let mut last_result: Option<SolverResult> = None;

        group.bench_function(format!("level-{index:03}/{solver_name}"), |b| {
            b.iter_batched(
                || create_solver(level),
                |mut solver| {
                    let result = solver.solve(
                        black_box(start),
                        &SearchLimits::default(),
                        &mut NoopReporter,
                    );

                    black_box(&result);
                    last_result = Some(result);
                },
                BatchSize::LargeInput,
            );
        });

        let result = last_result
            .take()
            .expect("Criterion should execute the benchmark at least once");

        let outcome = Outcome::check(level, start, &result.outcome);

        println!(
            "level={index:03} solver={solver_name} {outcome} {}",
            result.stats
        );
    }
}

/// Loads `range` of the levels in `file` (relative to the game's level folder).
pub fn load_levels(file: &str, range: Range<usize>) -> Vec<(StaticLevel, MoveState)> {
    let levels = parse_sok(
        &std::fs::read_to_string(format!("../bevyban-game/assets/levels/{file}"))
            .expect("The file should exist"),
    )
    .expect("The file should parse");

    levels[range].iter().map(|l| l.to_solver_level()).collect()
}
