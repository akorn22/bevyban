mod common;

use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use bevyban_solver::solver::{HeuristicKind, SolverConfig};
use common::{benchmark_solver, load_levels};
use criterion::{Criterion, criterion_group, criterion_main};

fn criterion_benchmark(c: &mut Criterion) {
    // Currently we only use the first
    let levels = load_levels("XSokoban_90.xsb", 0..1);

    let mut group = c.benchmark_group("XSokoban");
    group.sample_size(10);
    group.measurement_time(core::time::Duration::from_secs(10));

    benchmark_solver(&mut group, "BFS", &levels, |level| {
        SolverConfig::Bfs(BfsConfig::new(level)).create()
    });
    for heuristic in HeuristicKind::ALL {
        let name = format!("AStar-{}", heuristic.id());
        benchmark_solver(&mut group, &name, &levels, |level| {
            SolverConfig::AStar(AStarConfig::new(level).with_heuristic(heuristic)).create()
        });
    }

    group.finish();
}

criterion_group!(benches, criterion_benchmark);
criterion_main!(benches);
