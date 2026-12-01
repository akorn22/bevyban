use bevyban_core::{decode_pack, parse_sok, to_lurd};
use bevyban_solver::limits::SearchLimits;
use bevyban_solver::progress::NoopReporter;
use bevyban_solver::solver::HeuristicKind;
use bevyban_solver::solver::SolverConfig;
use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use bevyban_solver::validate::Outcome;
use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Parser, ValueEnum};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::range::RangeInclusive;
use std::str::FromStr;
use std::time::Duration;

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

    /// Lower bound used by the astar solver
    #[arg(long, value_parser = heuristic_parser(), default_value = HeuristicKind::default().id())]
    heuristic: HeuristicKind,

    /// Make the astar solver push boxes through tunnels one push at a time
    #[arg(long)]
    no_tunnels: bool,

    /// Make the astar solver push every box, even when a PI-corral would
    /// limit the pushes to the corral's boxes
    #[arg(long)]
    no_corrals: bool,

    /// Make the astar solver keep pushes that leave boxes frozen off a goal,
    /// though such states can never be solved
    #[arg(long)]
    no_freeze: bool,

    /// Make the astar solver store all successors of a state at once instead
    /// of using Partial Expansion A*: no state is expanded twice, but far
    /// more states are stored
    #[arg(long)]
    no_partial_expansion: bool,

    /// Threads for the astar solver; all cores by default
    #[arg(long, value_name = "N")]
    threads: Option<NonZeroUsize>,

    /// Give up on a level after expanding this many states
    #[arg(long, value_name = "STATES")]
    max_expanded: Option<usize>,

    /// Give up on a level after this many seconds
    #[arg(long, value_name = "SECONDS", value_parser = parse_seconds)]
    time_limit: Option<Duration>,

    /// Add each solution to its line as `solution=...`, in LURD notation
    /// (pushes in upper case)
    #[arg(long)]
    print_solution: bool,
}

fn heuristic_parser() -> impl TypedValueParser<Value = HeuristicKind> {
    PossibleValuesParser::new(HeuristicKind::ALL.map(HeuristicKind::id))
        .map(|id| HeuristicKind::from_id(&id).expect("clap only accepts listed ids"))
}

fn parse_seconds(value: &str) -> Result<Duration, String> {
    let seconds: f64 = value
        .parse()
        .map_err(|_| format!("not a number of seconds: {value}"))?;
    Duration::try_from_secs_f64(seconds).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, ValueEnum)]
enum Solver {
    Bfs,
    #[value(name = "astar")]
    AStar,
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

    let bytes = std::fs::read(&args.pack).expect("Pack should be a path to a sokoban pack");
    let pack = parse_sok(&decode_pack(&bytes)).expect("Failed to parse the sokoban pack");

    eprintln!("Level pack loaded: {} levels", pack.len());

    let levels: Vec<usize> = match args.level {
        LevelSelection::One(level) => vec![level],
        LevelSelection::Range(range) => range.into_iter().collect(),
        LevelSelection::All => (1..pack.len() + 1).collect(),
    };
    if let Some(missing) = levels
        .iter()
        .find(|&&level| level == 0 || level > pack.len())
    {
        eprintln!("The pack has levels 1 to {}, not {missing}", pack.len());
        std::process::exit(2);
    }

    let limits = SearchLimits {
        max_expanded: args.max_expanded,
        time_limit: args.time_limit,
    };

    let threads = args
        .threads
        .unwrap_or_else(|| std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN));

    // logfmt pairs naming the solver, e.g.
    // `solver=astar heuristic=simple tunnels=true corrals=true freeze=true ...`.
    let solver_pairs = match args.solver {
        Solver::Bfs => "solver=bfs".to_string(),
        Solver::AStar => format!(
            "solver=astar heuristic={} tunnels={} corrals={} freeze={} partial_expansion={} threads={threads}",
            args.heuristic.id(),
            !args.no_tunnels,
            !args.no_corrals,
            !args.no_freeze,
            !args.no_partial_expansion,
        ),
    };

    for level_number in levels {
        let index = level_number - 1;
        let (level, init) = pack[index].to_level();

        eprintln!("Solving level {level_number}/{}...", pack.len());

        let mut solver = match args.solver {
            Solver::Bfs => SolverConfig::Bfs(BfsConfig::new(&level)).create(),
            Solver::AStar => SolverConfig::AStar(
                AStarConfig::new(&level)
                    .with_heuristic(args.heuristic)
                    .with_tunnels(!args.no_tunnels)
                    .with_corrals(!args.no_corrals)
                    .with_freeze(!args.no_freeze)
                    .with_partial_expansion(!args.no_partial_expansion)
                    .with_threads(threads),
            )
            .create(),
        };

        let result = solver.solve(&init, &limits, &mut NoopReporter);

        let outcome = Outcome::check(&level, &init, &result.outcome);

        let solution = result
            .solution()
            .filter(|_| args.print_solution)
            .and_then(|steps| to_lurd(&level, &init, steps).ok())
            .map(|lurd| format!(" solution={lurd}"))
            .unwrap_or_default();

        println!(
            "level={level_number} {solver_pairs} {outcome} {}{solution}",
            result.stats
        );
    }
}
