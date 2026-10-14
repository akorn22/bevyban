use crate::loader::{LevelPack, LevelPackInfo};
use bevy::asset::Handle;
use bevy::ecs::schedule::FixedBitSet;
use bevy::platform::collections::HashMap;
use bevy::prelude::{Deref, DerefMut, Entity, Resource, Timer, TimerMode};
use bevy::tasks::Task;
use bevyban_core::Pos;
use bevyban_core::{Direction, MoveState, MoveType};
use bevyban_solver::pathing::BoxPaths;
use bevyban_solver::progress::ProgressReport;
use bevyban_solver::solver::{HeuristicKind, SolverResult};
use crossbeam::channel::Receiver;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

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

/// Steps played back while `Mode::Replaying`.
#[derive(Resource, Debug)]
pub struct Solution {
    pub s: Vec<Direction>,
    pub i: usize,
    /// Finishes once per step at the replay speed.
    pub timer: Timer,
    pub kind: ReplayKind,
}

/// Where the steps of a replay come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayKind {
    /// A solver's solution: shown with its progress, and every step undoes
    /// on its own.
    Solution,
    /// A walk or push picked on the board, undone as one move.
    Move { then: AfterMove },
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

impl Solution {
    pub fn new(s: Vec<Direction>, kind: ReplayKind, speed: &ReplaySpeed) -> Self {
        Self {
            s,
            i: 0,
            timer: Timer::new(speed.step_time(), TimerMode::Repeating),
            kind,
        }
    }
}

/// How fast solutions replay, kept between replays.
#[derive(Resource, Debug)]
pub struct ReplaySpeed {
    index: usize,
}

impl ReplaySpeed {
    const STEPS_PER_SECOND: [u32; 8] = [1, 2, 5, 10, 20, 50, 100, 200];

    pub fn steps_per_second(&self) -> u32 {
        Self::STEPS_PER_SECOND[self.index]
    }

    /// Time between two steps.
    pub fn step_time(&self) -> Duration {
        Duration::from_secs(1) / self.steps_per_second()
    }

    pub fn faster(&mut self) {
        self.index = (self.index + 1).min(Self::STEPS_PER_SECOND.len() - 1);
    }

    pub fn slower(&mut self) {
        self.index = self.index.saturating_sub(1);
    }
}

impl Default for ReplaySpeed {
    /// 10 steps per second.
    fn default() -> Self {
        Self { index: 3 }
    }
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

/// Which steps a replay plays one at a time, kept between replays.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ReplaySteps {
    #[default]
    All,
    /// Walks happen at once, together with the push that ends them.
    PushesOnly,
}

impl ReplaySteps {
    pub fn toggle(&mut self) {
        *self = match self {
            Self::All => Self::PushesOnly,
            Self::PushesOnly => Self::All,
        };
    }

    /// What one step of the replay speed is, e.g. "10 steps/s".
    pub fn unit(self) -> &'static str {
        match self {
            Self::All => "steps",
            Self::PushesOnly => "pushes",
        }
    }
}

/// The level's history: every state since the start, so moves can be undone.
/// Steps are grouped into moves, which undo as a whole: a key press is one
/// step, a walk or push picked with the mouse is a move of many.
#[derive(Resource, Debug)]
pub struct DynamicLevel {
    /// Never empty: the first entry is the start, of `MoveType::Init`.
    entries: Vec<Entry>,
}

#[derive(Debug)]
struct Entry {
    kind: MoveType,
    state: MoveEntityState,
    /// Whether undo stops after taking this entry back.
    starts_move: bool,
}

impl DynamicLevel {
    pub fn new(start: MoveEntityState) -> Self {
        Self {
            entries: vec![Entry {
                kind: MoveType::Init,
                state: start,
                starts_move: true,
            }],
        }
    }

    pub fn current(&self) -> &MoveEntityState {
        &self
            .entries
            .last()
            .expect("the history has its start")
            .state
    }

    /// The state before the last step, if there was a step.
    pub fn previous(&self) -> Option<&MoveEntityState> {
        let n = self.entries.len();
        (n > 1).then(|| &self.entries[n - 2].state)
    }

    /// The kinds of all steps so far, starting with `MoveType::Init`.
    pub fn kinds(&self) -> impl Iterator<Item = MoveType> + '_ {
        self.entries.iter().map(|entry| entry.kind)
    }

    /// Adds a step, either as a move of its own or as part of the last one.
    pub fn push(&mut self, kind: MoveType, state: MoveEntityState, starts_move: bool) {
        self.entries.push(Entry {
            kind,
            state,
            starts_move,
        });
    }

    /// Takes back the last move, all of its steps.
    pub fn undo(&mut self) {
        while self.entries.len() > 1 {
            let entry = self.entries.pop().expect("more than the start");
            if entry.starts_move {
                break;
            }
        }
    }
}

#[derive(Resource, Debug, Deref, DerefMut)]
pub struct StaticLevel(pub bevyban_core::StaticLevel);

impl StaticLevel {
    pub fn new(width: usize, height: usize) -> Self {
        Self(bevyban_core::StaticLevel::new(width, height))
    }
}

#[derive(Debug, Default, Clone)]
pub struct MoveEntityState {
    pub player: Pos,
    pub boxes: HashMap<Pos, Entity>,
}

impl MoveEntityState {
    /// The state without entities, as the solver takes it.
    pub fn to_move_state(&self, level: &StaticLevel) -> MoveState {
        let mut boxes = FixedBitSet::with_capacity(level.width * level.height);
        for pos in self.boxes.keys() {
            boxes.insert(pos.0);
        }
        MoveState {
            player: self.player,
            boxes,
        }
    }
}

#[derive(Resource)]
pub struct ProgressStats {
    /// `(time, expanded)` of recent progress reports, for the rate.
    pub samples: VecDeque<(Instant, usize)>,
}

#[derive(Resource, Debug)]
pub struct LevelPacks {
    pub packs: Vec<LevelPackInfo>,
}

#[derive(Resource)]
pub struct CurrentLevelPack {
    pub index: usize,
    pub handle: Handle<LevelPack>,
}

#[derive(Resource, Debug)]
pub struct TargetLevel {
    pub level: usize,
    pub spawned: bool,
}

#[derive(Resource)]
pub struct TargetLevelPack {
    pub index: usize,
}

/// The board's tile size in whole physical pixels, chosen by `fit_camera` so
/// tile edges and insets land exactly on pixels.
#[derive(Resource, Default, PartialEq)]
pub struct TilePixels(pub f32);

#[cfg(test)]
mod tests {
    use super::{DynamicLevel, MoveEntityState};
    use bevyban_core::{MoveType, Pos};

    fn at(cell: usize) -> MoveEntityState {
        MoveEntityState {
            player: Pos(cell),
            ..Default::default()
        }
    }

    #[test]
    fn undo_takes_back_a_whole_move() {
        let mut level = DynamicLevel::new(at(0));
        level.push(MoveType::Move, at(1), true);
        level.push(MoveType::Move, at(2), true);
        level.push(MoveType::Push, at(3), false);
        level.push(MoveType::Move, at(4), false);

        level.undo();
        assert_eq!(level.current().player, Pos(1));
        level.undo();
        assert_eq!(level.current().player, Pos(0));
    }

    #[test]
    fn undo_keeps_the_start() {
        let mut level = DynamicLevel::new(at(0));
        level.push(MoveType::Move, at(1), false);
        level.undo();
        level.undo();
        assert_eq!(level.current().player, Pos(0));
        assert_eq!(level.previous().map(|s| s.player), None);
        assert_eq!(level.kinds().collect::<Vec<_>>(), vec![MoveType::Init]);
    }
}
