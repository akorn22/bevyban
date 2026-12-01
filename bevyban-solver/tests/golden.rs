// tests/golden.rs
use bevyban_core::parse_sok;
use bevyban_solver::limits::SearchLimits;
use bevyban_solver::progress::NoopReporter;
use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use bevyban_solver::solver::{HeuristicKind, SolverConfig};
use bevyban_solver::validate::validate_solution;

// (moves, pushes, generated, expanded, visited, pruned_dead, pruned_freeze)
type Golden = (u64, u64, usize, usize, usize, usize, usize);

const MICROBAN: [Golden; 10] = [
    (25, 8, 31, 18, 20, 21, 5),
    (13, 3, 14, 7, 8, 14, 2),
    (28, 13, 129, 79, 80, 51, 5),
    (24, 7, 161, 45, 45, 117, 30),
    (23, 6, 2322, 353, 427, 1102, 77),
    (114, 29, 1028, 404, 405, 455, 49),
    (38, 6, 4761, 720, 755, 2951, 462),
    (65, 32, 181, 124, 124, 58, 9),
    (20, 10, 17, 16, 16, 27, 3),
    (88, 21, 270, 118, 118, 67, 44),
];

#[test]
fn microban_matches_golden_stats() {
    let levels = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/Microban_155.xsb").unwrap(),
    )
    .unwrap();

    for (i, expected) in MICROBAN.iter().enumerate() {
        let (level, start) = levels[i].to_level();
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
                s.pruned_dead_square,
                s.pruned_freeze,
            ),
            *expected,
            "level {i}"
        );
    }
}

const XSOKOBAN: [Golden; 1] = [(409, 97, 3810839, 983557, 983557, 844851, 334474)];

#[test]
#[ignore]
fn xsokoban_matches_golden_stats() {
    let levels = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/XSokoban_90.xsb").unwrap(),
    )
    .unwrap();

    for (i, expected) in XSOKOBAN.iter().enumerate() {
        let (level, start) = levels[i].to_level();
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
                s.pruned_dead_square,
                s.pruned_freeze,
            ),
            *expected,
            "level {i}"
        );
    }
}

/// BFS is push-optimal, so A* with any (admissible) heuristic, with or without
/// tunnel macros and PI-corral pruning, must find the same number of pushes.
/// Moves and search stats may differ.
fn assert_astar_push_optimal(file: &str, golden: &[Golden]) {
    let levels = parse_sok(
        &std::fs::read_to_string(format!("../bevyban-game/assets/levels/{file}")).unwrap(),
    )
    .unwrap();

    for heuristic in HeuristicKind::ALL {
        for (tunnels, corrals) in [(false, false), (true, false), (false, true), (true, true)] {
            for (i, &(_, bfs_pushes, ..)) in golden.iter().enumerate() {
                let (level, start) = levels[i].to_level();
                let config = AStarConfig::new(&level)
                    .with_heuristic(heuristic)
                    .with_tunnels(tunnels)
                    .with_corrals(corrals);
                let mut solver = SolverConfig::AStar(config).create();
                let result = solver.solve(&start, &SearchLimits::default(), &mut NoopReporter);
                let (_, pushes) =
                    validate_solution(&level, &start, result.solution().expect("solved"))
                        .expect("solution replays");
                assert_eq!(
                    pushes,
                    bfs_pushes,
                    "level {i}, {}, tunnels {tunnels}, corrals {corrals}",
                    heuristic.id()
                );
            }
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

/// PI-corral pruning must not change the push count on any level. Without
/// corrals, A* is push-optimal (see above), so it is the reference here; levels
/// that either run doesn't solve within the limit are skipped.
#[test]
#[ignore]
fn microban_corrals_keep_push_counts() {
    let levels = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/Microban_155.xsb").unwrap(),
    )
    .unwrap();
    let limits = SearchLimits::default().with_max_expanded(1_000_000);

    let mut compared = 0;
    for (i, level) in levels.iter().enumerate() {
        let (level, start) = level.to_level();
        let pushes = |corrals| {
            let config = AStarConfig::new(&level).with_corrals(corrals);
            let result =
                SolverConfig::AStar(config)
                    .create()
                    .solve(&start, &limits, &mut NoopReporter);
            let solution = result.solution()?;
            let (_, pushes) = validate_solution(&level, &start, solution).expect("replays");
            Some(pushes)
        };

        if let (Some(without), Some(with)) = (pushes(false), pushes(true)) {
            assert_eq!(with, without, "level {}", i + 1);
            compared += 1;
        }
    }
    assert!(compared > 100, "only {compared} levels compared");
}

/// Partial Expansion A* stores successors a few at a time, which must not
/// change the push count on any level; plain A* is the reference.
#[test]
#[ignore]
fn microban_partial_expansion_keeps_push_counts() {
    let levels = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/Microban_155.xsb").unwrap(),
    )
    .unwrap();
    let limits = SearchLimits::default().with_max_expanded(1_000_000);

    let mut compared = 0;
    for (i, level) in levels.iter().enumerate() {
        let (level, start) = level.to_level();
        let pushes = |partial| {
            let config = AStarConfig::new(&level).with_partial_expansion(partial);
            let result =
                SolverConfig::AStar(config)
                    .create()
                    .solve(&start, &limits, &mut NoopReporter);
            let solution = result.solution()?;
            let (_, pushes) = validate_solution(&level, &start, solution).expect("replays");
            Some(pushes)
        };

        if let (Some(plain), Some(partial)) = (pushes(false), pushes(true)) {
            assert_eq!(partial, plain, "level {}", i + 1);
            compared += 1;
        }
    }
    assert!(compared > 100, "only {compared} levels compared");
}

/// Freeze pruning only drops states that can't be solved, so it must not
/// change the push count on any level; without it, nothing is pruned as frozen.
#[test]
#[ignore]
fn microban_freeze_keeps_push_counts() {
    let levels = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/Microban_155.xsb").unwrap(),
    )
    .unwrap();
    let limits = SearchLimits::default().with_max_expanded(1_000_000);

    let mut compared = 0;
    for (i, level) in levels.iter().enumerate() {
        let (level, start) = level.to_level();
        let pushes = |freeze| {
            let config = AStarConfig::new(&level).with_freeze(freeze);
            let result =
                SolverConfig::AStar(config)
                    .create()
                    .solve(&start, &limits, &mut NoopReporter);
            if !freeze {
                assert_eq!(result.stats.pruned_freeze, 0, "level {}", i + 1);
            }
            let solution = result.solution()?;
            let (_, pushes) = validate_solution(&level, &start, solution).expect("replays");
            Some(pushes)
        };

        if let (Some(without), Some(with)) = (pushes(false), pushes(true)) {
            assert_eq!(with, without, "level {}", i + 1);
            compared += 1;
        }
    }
    assert!(compared > 100, "only {compared} levels compared");
}

/// Only an inconsistent heuristic finds a cheaper path to an expanded state:
/// the consistent ones never re-open one on Microban, while the default one
/// does on Grigr2001 level 65, where a freeze drops its estimate by 3.
#[test]
#[ignore]
fn only_the_inconsistent_heuristic_reopens_states() {
    let microban = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/Microban_155.xsb").unwrap(),
    )
    .unwrap();
    let limits = SearchLimits::default().with_max_expanded(1_000_000);
    let reopened = |level: &bevyban_core::LevelIR, heuristic| {
        let (level, start) = level.to_level();
        let config = AStarConfig::new(&level).with_heuristic(heuristic);
        let result = SolverConfig::AStar(config)
            .create()
            .solve(&start, &limits, &mut NoopReporter);
        result.stats.reopened
    };

    for heuristic in HeuristicKind::ALL {
        if heuristic == HeuristicKind::MatchingFrozenLinearConflicts {
            continue;
        }
        for (i, level) in microban.iter().enumerate() {
            assert_eq!(
                reopened(level, heuristic),
                0,
                "{heuristic:?}, level {}",
                i + 1
            );
        }
    }

    let grigr = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/Grigr2001_100.xsb").unwrap(),
    )
    .unwrap();
    assert!(reopened(&grigr[64], HeuristicKind::MatchingFrozenLinearConflicts) > 0);
}

/// Threads split each round of A* into parts, but the search must not depend
/// on how: any number of threads gives the same solution and stats.
#[test]
fn astar_is_the_same_with_any_number_of_threads() {
    let levels = parse_sok(
        &std::fs::read_to_string("../bevyban-game/assets/levels/Microban_155.xsb").unwrap(),
    )
    .unwrap();

    for i in (0..MICROBAN.len()).chain([138]) {
        let (level, start) = levels[i].to_level();
        let run = |threads: usize| {
            let config = AStarConfig::new(&level)
                .with_threads(std::num::NonZeroUsize::new(threads).unwrap());
            let result = SolverConfig::AStar(config).create().solve(
                &start,
                &SearchLimits::default(),
                &mut NoopReporter,
            );
            (result.outcome, result.stats.to_string())
        };

        let one = run(1);
        for threads in [2, 3, 8] {
            assert_eq!(run(threads), one, "level {}, {threads} threads", i + 1);
        }
    }
}
