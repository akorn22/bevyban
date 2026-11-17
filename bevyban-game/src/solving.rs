//! Solving: a search for a solution of the current position, run in the
//! background while `Mode::Solving`, then replayed.

use crate::hud::ProgressText;
use crate::keymap::{Keys, SolvingKey};
use crate::level::StaticLevel;
use crate::mode::Mode;
use crate::replay::{Playback, ReplayKind, ReplaySpeed};
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use bevyban_core::MoveState;
use bevyban_solver::limits::{SearchLimits, StopReason};
use bevyban_solver::progress::{ProgressReport, ProgressReporter};
use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use bevyban_solver::solver::{HeuristicKind, SearchOutcome, SolverConfig, SolverResult};
use crossbeam::channel::{Receiver, Sender};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct SolvingPlugin;

impl Plugin for SolvingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnExit(Mode::Solving), end_solving)
            .add_systems(
                Update,
                (cancel_solver, check_for_solution).run_if(in_state(Mode::Solving)),
            );
    }
}

/// States a search may expand before it gives up, so one left running on a
/// hard level can't fill the memory. A* stores about one state of some 40
/// bytes per expanded state, so it stops at around 12 GB.
const MAX_EXPANDED: usize = 300_000_000;

#[derive(Resource, Debug)]
pub struct SolutionTask {
    pub task: Task<SolverResult>,
    pub receiver: Receiver<ProgressReport>,
    /// Set to ask the running search to stop.
    pub cancel: Arc<AtomicBool>,
}

/// Which solver the solve key starts and how, cycled with keys in the game
/// and kept between runs, see `settings`.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SolverSettings {
    pub solver: SolverKind,
    /// The rest are only used by A*.
    #[serde(with = "heuristic_id")]
    pub heuristic: HeuristicKind,
    /// Push boxes through tunnels in one step.
    pub tunnels: bool,
    /// Limit a state with a PI-corral to the pushes of the corral's boxes.
    pub corrals: bool,
    /// Threads that expand states; `None` for all cores but one, which stays
    /// free for the game and whatever else runs on the machine.
    pub threads: Option<NonZeroUsize>,
    /// Check after every move whether the level can still be solved, see
    /// `check`.
    pub check_moves: bool,
}

impl Default for SolverSettings {
    fn default() -> Self {
        Self {
            solver: SolverKind::default(),
            heuristic: HeuristicKind::default(),
            tunnels: true,
            corrals: true,
            threads: None,
            // A web build's background tasks share the game's only thread.
            check_moves: cfg!(not(target_arch = "wasm32")),
        }
    }
}

/// A heuristic by its `id`, which stays the same when the enum changes.
mod heuristic_id {
    use bevyban_solver::solver::HeuristicKind;
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(heuristic: &HeuristicKind, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(heuristic.id())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<HeuristicKind, D::Error> {
        let id = String::deserialize(d)?;
        HeuristicKind::from_id(&id)
            .ok_or_else(|| D::Error::custom(format!("unknown heuristic {id:?}")))
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SolverKind {
    Bfs,
    #[default]
    AStar,
}

impl SolverKind {
    pub const ALL: [SolverKind; 2] = [Self::Bfs, Self::AStar];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bfs => "BFS",
            Self::AStar => "A*",
        }
    }
}

impl SolverSettings {
    pub fn next_solver(&mut self) {
        self.solver = next_in(&SolverKind::ALL, self.solver);
    }

    pub fn next_heuristic(&mut self) {
        self.heuristic = next_in(&HeuristicKind::ALL, self.heuristic);
    }

    /// E.g. "A* (simple lower bound)".
    pub fn label(&self) -> String {
        match self.solver {
            SolverKind::Bfs => self.solver.label().to_string(),
            SolverKind::AStar => format!("{} ({})", self.solver.label(), self.heuristic.label()),
        }
    }
}

/// The element after `current` in `all`, wrapping around.
fn next_in<T: Copy + PartialEq>(all: &[T], current: T) -> T {
    let index = all.iter().position(|&x| x == current).unwrap_or(0);
    all[(index + 1) % all.len()]
}

#[derive(Resource)]
pub struct ProgressStats {
    /// `(time, expanded)` of recent progress reports, for the rate.
    pub samples: VecDeque<(Instant, usize)>,
}

/// Starts a search from `state` with the solver in `settings`, running in
/// the background until `check_for_solution` finds it done.
pub fn start_solving(
    settings: &SolverSettings,
    level: &StaticLevel,
    state: MoveState,
    commands: &mut Commands,
) {
    info!("Solving level with {}", settings.label());
    let thread_pool = AsyncComputeTaskPool::get();
    let level = level.0.clone();
    let (sender, receiver) = crossbeam::channel::unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut solver = match settings.solver {
        SolverKind::Bfs => SolverConfig::Bfs(BfsConfig::new(&level)),
        SolverKind::AStar => SolverConfig::AStar(
            AStarConfig::new(&level)
                .with_heuristic(settings.heuristic)
                .with_tunnels(settings.tunnels)
                .with_corrals(settings.corrals)
                .with_threads(settings.threads.unwrap_or_else(all_but_one_core)),
        ),
    }
    .create();
    let mut reporter = ChannelReporter::new(sender, cancel.clone());
    let limits = SearchLimits::default().with_max_expanded(MAX_EXPANDED);
    let task = thread_pool.spawn(async move { solver.solve(&state, &limits, &mut reporter) });
    commands.insert_resource(SolutionTask {
        task,
        receiver,
        cancel,
    });
    commands.insert_resource(ProgressStats {
        samples: VecDeque::new(),
    });
}

/// Escape (or the solve key again) stops a running search.
fn cancel_solver(keys: Keys<SolvingKey>, solution_task: If<Res<SolutionTask>>) {
    if keys.just(SolvingKey::Cancel) {
        info!("Cancelling solver");
        solution_task.cancel.store(true, Ordering::Relaxed);
    }
}

pub fn check_for_solution(
    mut solution_task: If<ResMut<SolutionTask>>,
    speed: Res<ReplaySpeed>,
    mut progress_text: Query<&mut Text, With<ProgressText>>,
    mut mode: ResMut<NextState<Mode>>,
    mut commands: Commands,
) {
    if let Some(t) = check_ready(&mut solution_task.task) {
        info!("Finished solving");

        let status = match t.outcome {
            SearchOutcome::Unsolvable => {
                mode.set(Mode::Playing);
                "No solution exists".to_string()
            }
            SearchOutcome::Stopped(StopReason::ExpansionLimit) => {
                mode.set(Mode::Playing);
                format!("Solver gave up after {MAX_EXPANDED} states")
            }
            SearchOutcome::Stopped(reason) => {
                mode.set(Mode::Playing);
                format!("Solver stopped: {reason}")
            }
            SearchOutcome::Solved(solution) => {
                let status = format!("Solution found: {} steps", solution.len());
                commands.insert_resource(Playback::new(solution, ReplayKind::Solution, &speed));
                mode.set(Mode::Replaying);
                status
            }
        };
        info!("{status}");
        if let Ok(mut text) = progress_text.single_mut() {
            text.0 = status;
        }
    }
}

fn end_solving(mut commands: Commands) {
    commands.remove_resource::<SolutionTask>();
    commands.remove_resource::<ProgressStats>();
}

/// All cores but one, at least one.
pub fn all_but_one_core() -> NonZeroUsize {
    let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    NonZeroUsize::new(cores - 1).unwrap_or(NonZeroUsize::MIN)
}

/// Forwards progress to the game and cancels the search once `cancel` is set.
pub struct ChannelReporter {
    sender: Sender<ProgressReport>,
    cancel: Arc<AtomicBool>,
}

impl ChannelReporter {
    pub fn new(sender: Sender<ProgressReport>, cancel: Arc<AtomicBool>) -> ChannelReporter {
        Self { sender, cancel }
    }
}

impl ProgressReporter for ChannelReporter {
    fn report_progress(&mut self, stats: &ProgressReport) -> ControlFlow<()> {
        let _ = self.sender.try_send(stats.clone());
        if self.cancel.load(Ordering::Relaxed) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}
