use crate::level::StaticLevel;
use bevy::prelude::Resource;
use bevy::tasks::Task;
use bevyban_core::MoveState;
use bevyban_core::Pos;
use bevyban_solver::pathing::BoxPaths;
use bevyban_solver::progress::ProgressReport;
use bevyban_solver::solver::{HeuristicKind, SolverResult};
use crossbeam::channel::Receiver;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[derive(Resource, Debug)]
pub struct SolutionTask {
    pub task: Task<SolverResult>,
    pub receiver: Receiver<ProgressReport>,
    /// Set to ask the running search to stop.
    pub cancel: Arc<AtomicBool>,
}

/// Which solver the solve key starts, cycled with keys in the game.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct SolverSettings {
    pub solver: SolverKind,
    /// Only used by A*.
    pub heuristic: HeuristicKind,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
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

/// What comes after a move that is played to the end; a move stopped early
/// leaves the box where it isn't meant to be, so nothing follows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterMove {
    Nothing,
    /// Pick the pushed box again where it ends up, as a nudge does, so it
    /// can be nudged on.
    Pick(Pos, PickedWith),
    /// Label the boxes again, to choose the next one by keyboard.
    LabelBoxes,
}

/// The box picked to be pushed while `Pick::Box`, with where it can go.
#[derive(Resource)]
pub struct PickedBox {
    pub at: Pos,
    pub paths: BoxPaths,
    /// The state `paths` were searched in: they're stale once it changes.
    pub state: MoveState,
    pub with: PickedWith,
}

/// How a box was picked, which decides how its targets are chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickedWith {
    /// With a click or a drag: click a target.
    Mouse,
    /// With a label: type a target's label, see `hints`.
    Keyboard,
}

impl PickedBox {
    /// Picks the box on `at` in `state`, searching where it can go.
    pub fn new(level: &StaticLevel, state: MoveState, at: Pos, with: PickedWith) -> Self {
        Self {
            at,
            paths: BoxPaths::new(level, &state.boxes, state.player, at),
            state,
            with,
        }
    }
}

#[derive(Resource)]
pub struct ProgressStats {
    /// `(time, expanded)` of recent progress reports, for the rate.
    pub samples: VecDeque<(Instant, usize)>,
}

/// The board's tile size in whole physical pixels, chosen by `fit_camera` so
/// tile edges and insets land exactly on pixels.
#[derive(Resource, Default, PartialEq)]
pub struct TilePixels(pub f32);
