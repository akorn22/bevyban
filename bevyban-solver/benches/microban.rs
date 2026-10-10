mod common;

use bevyban_solver::solver::SolverConfig;
use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use common::{benchmark_solver, load_levels};
use criterion::{Criterion, criterion_group, criterion_main};

fn criterion_benchmark(c: &mut Criterion) {
    // The first 10 levels of the microban set
    let levels = load_levels("Microban_155.xsb", 0..10);

    let mut group = c.benchmark_group("Microban");
    group.sample_size(50);

    benchmark_solver(&mut group, "BFS", &levels, |level| {
        SolverConfig::Bfs(BfsConfig::new(level)).create()
    });
    benchmark_solver(&mut group, "AStar", &levels, |level| {
        SolverConfig::AStar(AStarConfig::new(level)).create()
    });

    group.finish();
}

criterion_group!(benches, criterion_benchmark);
criterion_main!(benches);
