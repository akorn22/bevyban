use bevyban_core::{MoveState, StaticLevel, parse_sok};
use bevyban_solver::progress::{NoopReporter, print_metrics};
use bevyban_solver::solver::{SokobanSolver, SolverResult};
use bevyban_solver::validate::validate_solution;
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
                    let result = solver.solve(black_box(start), &mut NoopReporter);

                    black_box(&result);
                    last_result = Some(result);
                },
                BatchSize::LargeInput,
            );
        });

        let result = last_result
            .take()
            .expect("Criterion should execute the benchmark at least once");

        let solution = result.solution.map_or_else(
            || Some((0u64, 0u64)),
            |s| validate_solution(level, start, &s),
        );

        print_metrics(&result.stats, solution);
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
