use bevyban_core::{MoveState, StaticLevel, parse_sok};
use bevyban_solver::common::{
    SokobanSolver, SolverConfig, SolverResult, print_metrics, validate_solution,
};
use bevyban_solver::progress::NoopReporter;
use bevyban_solver::solver::bfs::BfsConfig;
use criterion::{
    BatchSize, BenchmarkGroup, Criterion, criterion_group, criterion_main, measurement::WallTime,
};
use std::hint::black_box;

fn benchmark_solver<S>(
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
                    let result =
                        solver.solve(black_box(level), black_box(start), &mut NoopReporter);

                    black_box(&result);
                    last_result = Some(result);
                },
                BatchSize::PerIteration,
            );
        });

        let result = last_result
            .take()
            .expect("Criterion should execute the benchmark at least once");

        let solution = result.solution.map_or_else(
            || Some((0u64, 0u64)),
            |s| validate_solution(level, start, &*s),
        );

        print_metrics(&result.stats, solution);
    }
}

// Returns the first 50 levels of the microban set
fn get_microban_50_levels() -> Vec<(StaticLevel, MoveState)> {
    let levels = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/Microban_155.xsb")
            .expect("The file should exist"),
    )
    .expect("The file should parse");

    levels[0..50].iter().map(|l| l.to_solver_level()).collect()
}

fn criterion_benchmark(c: &mut Criterion) {
    let levels = get_microban_50_levels();

    let mut group = c.benchmark_group("Microban");
    group.sample_size(50);

    benchmark_solver(&mut group, "BFS", &levels, |level| {
        SolverConfig::Bfs(BfsConfig::new(level.width * level.height)).create()
    });

    group.finish();
}

criterion_group!(benches, criterion_benchmark);
criterion_main!(benches);
