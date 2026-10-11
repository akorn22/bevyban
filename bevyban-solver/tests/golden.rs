// tests/golden.rs
use bevyban_core::parse_sok;
use bevyban_solver::limits::SearchLimits;
use bevyban_solver::progress::NoopReporter;
use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use bevyban_solver::solver::{HeuristicKind, SolverConfig};
use bevyban_solver::validate::validate_solution;

// (moves, pushes, generated, expanded, visited, pruned)
const MICROBAN: [(u64, u64, usize, usize, usize, usize); 10] = [
    (25, 8, 36, 20, 22, 21),
    (13, 3, 16, 7, 9, 14),
    (28, 13, 134, 81, 83, 51),
    (24, 7, 210, 56, 56, 128),
    (23, 6, 2541, 388, 470, 1162),
    (114, 29, 1135, 464, 465, 487),
    (38, 6, 5645, 853, 907, 3169),
    (65, 32, 190, 133, 133, 58),
    (20, 10, 20, 19, 19, 27),
    (88, 21, 359, 161, 161, 77),
];

#[test]
fn microban_matches_golden_stats() {
    let levels = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/Microban_155.xsb").unwrap(),
    )
    .unwrap();

    for (i, expected) in MICROBAN.iter().enumerate() {
        let (level, start) = levels[i].to_solver_level();
        let mut solver = SolverConfig::Bfs(BfsConfig::new(&level)).create();
        let result = solver.solve(&start, &SearchLimits::default(), &mut NoopReporter);
        let (moves, pushes) = validate_solution(&level, &start, result.solution().expect("solved"))
            .expect("solution replays");
        let s = &result.stats;
        assert_eq!(
            (
                moves,
                pushes,
                s.generated,
                s.expanded,
                s.visited,
                s.pruned_dead_square
            ),
            *expected,
            "level {i}"
        );
    }
}

const XSOKOBAN: [(u64, u64, usize, usize, usize, usize); 1] =
    [(409, 97, 5780863, 1531708, 1531710, 1182989)];

#[test]
#[ignore]
fn xsokoban_matches_golden_stats() {
    let levels = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/XSokoban_90.xsb").unwrap(),
    )
    .unwrap();

    for (i, expected) in XSOKOBAN.iter().enumerate() {
        let (level, start) = levels[i].to_solver_level();
        let mut solver = SolverConfig::Bfs(BfsConfig::new(&level)).create();
        let result = solver.solve(&start, &SearchLimits::default(), &mut NoopReporter);
        let (moves, pushes) = validate_solution(&level, &start, result.solution().expect("solved"))
            .expect("solution replays");
        let s = &result.stats;
        assert_eq!(
            (
                moves,
                pushes,
                s.generated,
                s.expanded,
                s.visited,
                s.pruned_dead_square
            ),
            *expected,
            "level {i}"
        );
    }
}

/// BFS is push-optimal, so A* with any (admissible) heuristic must find the
/// same number of pushes. Moves and search stats may differ.
fn assert_astar_push_optimal(file: &str, golden: &[(u64, u64, usize, usize, usize, usize)]) {
    let levels = parse_sok(
        &std::fs::read_to_string(format!("../bevyban-game/assets/levels/{file}")).unwrap(),
    )
    .unwrap();

    for heuristic in HeuristicKind::ALL {
        for (i, &(_, bfs_pushes, ..)) in golden.iter().enumerate() {
            let (level, start) = levels[i].to_solver_level();
            let config = AStarConfig::new(&level).with_heuristic(heuristic);
            let mut solver = SolverConfig::AStar(config).create();
            let result = solver.solve(&start, &SearchLimits::default(), &mut NoopReporter);
            let (_, pushes) = validate_solution(&level, &start, result.solution().expect("solved"))
                .expect("solution replays");
            assert_eq!(pushes, bfs_pushes, "level {i}, {}", heuristic.id());
        }
    }
}

#[test]
fn microban_astar_is_push_optimal() {
    assert_astar_push_optimal("Microban_155.xsb", &MICROBAN);
}

#[test]
#[ignore]
fn xsokoban_astar_is_push_optimal() {
    assert_astar_push_optimal("XSokoban_90.xsb", &XSOKOBAN);
}
