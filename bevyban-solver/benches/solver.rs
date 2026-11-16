//! Solver benchmarks, grouped by what they measure rather than by level pack.
//! Levels use the CLI's 1-based numbering. Pick a group with a filter, e.g.
//! `cargo bench -p bevyban-solver -- heuristic/`.

use bevyban_core::{MoveState, StaticLevel, parse_sok};
use bevyban_solver::limits::SearchLimits;
use bevyban_solver::progress::NoopReporter;
use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use bevyban_solver::solver::{HeuristicKind, SokobanSolver, SolverConfig, SolverResult};
use bevyban_solver::validate::Outcome;
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::time::Duration;

#[derive(Clone, Copy)]
enum Pack {
    Microban,
    XSokoban,
}

impl Pack {
    fn file(self) -> &'static str {
        match self {
            Self::Microban => "Microban_155.xsb",
            Self::XSokoban => "XSokoban_90.xsb",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Microban => "microban",
            Self::XSokoban => "xsokoban",
        }
    }
}

/// One level, run with A* and each of `heuristics`, and with BFS too unless
/// the case is A* only.
struct Case {
    pack: Pack,
    level: usize,
    /// Skips BFS, for levels it can't finish in reasonable time.
    astar_only: bool,
    heuristics: &'static [HeuristicKind],
}

const fn case(pack: Pack, level: usize) -> Case {
    Case {
        pack,
        level,
        astar_only: false,
        heuristics: &HeuristicKind::ALL,
    }
}

const fn astar_only(pack: Pack, level: usize) -> Case {
    Case {
        astar_only: true,
        ..case(pack, level)
    }
}

/// A* only, with the matching heuristics: for levels the simple bound can't
/// finish in reasonable time either.
const fn matching_only(pack: Pack, level: usize) -> Case {
    Case {
        heuristics: &[
            HeuristicKind::MinMatching,
            HeuristicKind::MatchingLinearConflicts,
            HeuristicKind::MatchingFrozen,
            HeuristicKind::MatchingFrozenLinearConflicts,
        ],
        ..astar_only(pack, level)
    }
}

struct Group {
    name: &'static str,
    sample_size: usize,
    /// Criterion's default unless set.
    measurement_time: Option<Duration>,
    cases: &'static [Case],
}

use Pack::{Microban, XSokoban};

/// See the README for how the levels were picked.
const GROUPS: &[Group] = &[
    // Levels that take microseconds: per-solve setup dominates.
    Group {
        name: "overhead",
        sample_size: 50,
        measurement_time: None,
        cases: &[case(Microban, 1), case(Microban, 2)],
    },
    // The lower bound decides most of the work: matching beats the simple
    // bound by 2-10x, and BFS falls far behind or can't finish.
    Group {
        name: "heuristic",
        sample_size: 20,
        measurement_time: Some(Duration::from_secs(10)),
        cases: &[
            case(Microban, 105),
            case(Microban, 126),
            case(Microban, 150),
            astar_only(Microban, 145),
            astar_only(Microban, 146),
        ],
    },
    // Boxes in a row that block each other's pushes towards the goals: linear
    // conflicts cut the expansions about 8x over plain matching.
    Group {
        name: "conflicts",
        sample_size: 10,
        measurement_time: Some(Duration::from_secs(20)),
        cases: &[matching_only(XSokoban, 3)],
    },
    // Expansions dominate and the heuristics barely prune: measures states per
    // second, including the cost of computing the matching.
    Group {
        name: "volume",
        sample_size: 20,
        measurement_time: Some(Duration::from_secs(10)),
        cases: &[case(Microban, 98), case(Microban, 117), case(Microban, 123)],
    },
    // Seconds per solve and millions of states: memory and cache effects.
    Group {
        name: "large",
        sample_size: 10,
        measurement_time: Some(Duration::from_secs(20)),
        cases: &[case(Microban, 139), case(XSokoban, 1)],
    },
];

fn load_level(pack: Pack, level: usize) -> (StaticLevel, MoveState) {
    let levels = parse_sok(
        &std::fs::read_to_string(format!("../bevyban-game/assets/levels/{}", pack.file()))
            .expect("The file should exist"),
    )
    .expect("The file should parse");

    levels[level - 1].to_level()
}

type CreateSolver = Box<dyn Fn(&StaticLevel) -> Box<dyn SokobanSolver>>;

/// The solvers to run on `case`, by name.
fn solvers(case: &Case) -> Vec<(String, CreateSolver)> {
    let mut solvers: Vec<(String, CreateSolver)> = Vec::new();
    if !case.astar_only {
        solvers.push((
            "bfs".to_string(),
            Box::new(|level| SolverConfig::Bfs(BfsConfig::new(level)).create()),
        ));
    }
    for &heuristic in case.heuristics {
        solvers.push((
            format!("astar-{}", heuristic.id()),
            Box::new(move |level| {
                SolverConfig::AStar(AStarConfig::new(level).with_heuristic(heuristic)).create()
            }),
        ));
    }
    solvers
}

fn criterion_benchmark(c: &mut Criterion) {
    for group_spec in GROUPS {
        let mut group = c.benchmark_group(group_spec.name);
        group.sample_size(group_spec.sample_size);
        if let Some(time) = group_spec.measurement_time {
            group.measurement_time(time);
        }

        for case in group_spec.cases {
            let (level, start) = load_level(case.pack, case.level);
            let level_id = format!("{}-{:03}", case.pack.id(), case.level);

            for (solver_name, create_solver) in solvers(case) {
                let id = format!("{level_id}/{solver_name}");
                let mut last_result: Option<SolverResult> = None;

                group.bench_function(&id, |b| {
                    b.iter_batched(
                        || create_solver(&level),
                        |mut solver| {
                            let result = solver.solve(
                                black_box(&start),
                                &SearchLimits::default(),
                                &mut NoopReporter,
                            );
                            black_box(&result);
                            last_result = Some(result);
                        },
                        BatchSize::LargeInput,
                    );
                });

                // Only set when the benchmark wasn't filtered out.
                if let Some(result) = last_result {
                    let outcome = Outcome::check(&level, &start, &result.outcome);
                    println!("{}/{id} {outcome} {}", group_spec.name, result.stats);
                }
            }
        }

        group.finish();
    }
}

criterion_group!(benches, criterion_benchmark);
criterion_main!(benches);
