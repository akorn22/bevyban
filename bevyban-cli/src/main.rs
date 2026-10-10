use bevyban_core::parse_sok;
use bevyban_solver::limits::SearchLimits;
use bevyban_solver::progress::NoopReporter;
use bevyban_solver::solver::SolverConfig;
use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use bevyban_solver::validate::Outcome;
use clap::{Parser, ValueEnum};
use std::path::PathBuf;
use std::range::RangeInclusive;
use std::str::FromStr;

#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    #[arg(short, long, value_enum, default_value_t = Solver::Bfs)]
    solver: Solver,

    #[arg(short, long)]
    pack: PathBuf,

    #[arg(
        short,
        long,
        default_value = "1",
        help = "Level to solve: N, N-M, or all"
    )]
    level: LevelSelection,
}

#[derive(Debug, Clone, ValueEnum)]
enum Solver {
    Bfs,
    #[value(name = "astar")]
    AStar,
}

impl Solver {
    fn name(&self) -> &'static str {
        match self {
            Self::Bfs => "bfs",
            Self::AStar => "astar",
        }
    }
}

#[derive(Debug, Clone)]
enum LevelSelection {
    One(usize),
    Range(RangeInclusive<usize>),
    All,
}

impl FromStr for LevelSelection {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.eq_ignore_ascii_case("all") {
            return Ok(Self::All);
        }

        if let Some((start, end)) = value.split_once('-') {
            let start = start
                .parse::<usize>()
                .map_err(|_| format!("invalid level start: {start}"))?;

            let end = end
                .parse::<usize>()
                .map_err(|_| format!("invalid level end: {end}"))?;

            if start > end {
                return Err(format!("level range must be ascending: {start}-{end}"));
            }

            return Ok(Self::Range(RangeInclusive::from(start..=end)));
        }

        let level = value
            .parse::<usize>()
            .map_err(|_| format!("invalid level: {value}"))?;

        Ok(Self::One(level))
    }
}

fn main() {
    let args = Args::parse();

    eprintln!("Loading level pack: {}", args.pack.display());

    let pack = parse_sok(
        &std::fs::read_to_string(&args.pack).expect("Pack should be a path to a sokoban pack"),
    )
    .expect("Failed to parse the sokoban pack");

    eprintln!("Level pack loaded: {} levels", pack.len());

    let levels: Vec<usize> = match args.level {
        LevelSelection::One(level) => vec![level],
        LevelSelection::Range(range) => range.into_iter().collect(),
        LevelSelection::All => (1..pack.len() + 1).collect(),
    };

    for level_number in levels {
        let index = level_number - 1;
        let (level, init) = pack[index].to_solver_level();

        eprintln!("Solving level {level_number}/{}...", pack.len());

        let mut solver = match args.solver {
            Solver::Bfs => SolverConfig::Bfs(BfsConfig::new(&level)).create(),
            Solver::AStar => SolverConfig::AStar(AStarConfig::new(&level)).create(),
        };

        let result = solver.solve(&init, &SearchLimits::default(), &mut NoopReporter);

        let outcome = Outcome::check(&level, &init, &result.outcome);

        println!(
            "level={level_number} solver={} {outcome} {}",
            args.solver.name(),
            result.stats
        );
    }
}
