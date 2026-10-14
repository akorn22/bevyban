use crate::loader::LevelPackInfo;
use bevy::ecs::schedule::FixedBitSet;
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
pub struct Playback {
    pub steps: Vec<Direction>,
    /// The index of the next step to play, `steps.len()` once all are.
    pub next: usize,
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

impl Playback {
    pub fn new(steps: Vec<Direction>, kind: ReplayKind, speed: &ReplaySpeed) -> Self {
        Self {
            steps,
            next: 0,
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
pub struct History {
    /// Never empty: the first entry is the start, of `MoveType::Init`.
    entries: Vec<Entry>,
}

#[derive(Debug)]
struct Entry {
    kind: MoveType,
    state: Position,
    /// Whether undo stops after taking this entry back.
    starts_move: bool,
}

impl History {
    pub fn new(start: Position) -> Self {
        Self {
            entries: vec![Entry {
                kind: MoveType::Init,
                state: start,
                starts_move: true,
            }],
        }
    }

    pub fn current(&self) -> &Position {
        &self
            .entries
            .last()
            .expect("the history has its start")
            .state
    }

    /// The state before the last step, if there was a step.
    pub fn previous(&self) -> Option<&Position> {
        let n = self.entries.len();
        (n > 1).then(|| &self.entries[n - 2].state)
    }

    /// The kinds of all steps so far, starting with `MoveType::Init`.
    pub fn kinds(&self) -> impl Iterator<Item = MoveType> + '_ {
        self.entries.iter().map(|entry| entry.kind)
    }

    /// Adds a step, either as a move of its own or as part of the last one.
    pub fn push(&mut self, kind: MoveType, state: Position, starts_move: bool) {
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

/// Where the player and the boxes are. Boxes keep their place in `boxes`
/// as they move, so box `i` is always the one drawn by entity `i` of
/// `BoxEntities`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Position {
    pub player: Pos,
    pub boxes: Vec<Pos>,
}

impl Position {
    pub fn has_box(&self, cell: Pos) -> bool {
        self.boxes.contains(&cell)
    }

    /// The position as the solver and core's rules take it.
    pub fn to_move_state(&self, level: &bevyban_core::StaticLevel) -> MoveState {
        let mut boxes = FixedBitSet::with_capacity(level.width * level.height);
        for cell in &self.boxes {
            boxes.insert(cell.0);
        }
        MoveState {
            player: self.player,
            boxes,
        }
    }

    /// The player's step in `direction` by core's rules: a walk, or a push
    /// of the box in front, or `None` if a wall or a second box blocks it.
    pub fn step(
        &self,
        level: &bevyban_core::StaticLevel,
        direction: Direction,
    ) -> Option<(MoveType, Position)> {
        let mut state = self.to_move_state(level);
        let kind = state.move_player(direction, level)?;
        let mut next = self.clone();
        next.player = state.player;
        if kind == MoveType::Push {
            // The pushed box was where the player is now.
            let pushed = self
                .boxes
                .iter()
                .position(|&cell| cell == state.player)
                .expect("a push moves a box");
            next.boxes[pushed] = state
                .player
                .add_dir(direction, level.width, level.height)
                .expect("the box moved within the level");
        }
        Some((kind, next))
    }
}

/// The entities drawing the boxes, in the order of `Position::boxes`.
#[derive(Resource, Debug, Deref)]
pub struct BoxEntities(pub Vec<Entity>);

#[derive(Resource)]
pub struct ProgressStats {
    /// `(time, expanded)` of recent progress reports, for the rate.
    pub samples: VecDeque<(Instant, usize)>,
}

#[derive(Resource, Debug)]
pub struct LevelPacks {
    pub packs: Vec<LevelPackInfo>,
}

/// A level to put on the board: level `level` of pack `pack` in
/// `LevelPacks`. It stays until the level is there, since its pack may still
/// be loading, see `load_level`.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadLevel {
    pub pack: usize,
    pub level: usize,
}

/// The level on the board, as `LoadLevel` asked for it.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrentLevel {
    pub pack: usize,
    pub level: usize,
}

impl CurrentLevel {
    /// A request for another level of the same pack.
    pub fn with_level(self, level: usize) -> LoadLevel {
        LoadLevel {
            pack: self.pack,
            level,
        }
    }
}

/// The board's tile size in whole physical pixels, chosen by `fit_camera` so
/// tile edges and insets land exactly on pixels.
#[derive(Resource, Default, PartialEq)]
pub struct TilePixels(pub f32);

#[cfg(test)]
mod tests {
    use super::{History, Position};
    use bevyban_core::{Direction, MoveType, Pos, StaticLevel};

    fn at(cell: usize) -> Position {
        Position {
            player: Pos(cell),
            ..Default::default()
        }
    }

    /// `#.$ $@#`: two boxes in a corridor, the player at the right.
    fn corridor() -> (StaticLevel, Position) {
        let mut level = StaticLevel::new(7, 1);
        level.walls.insert(0);
        level.walls.insert(6);
        level.goals.insert(1);
        let position = Position {
            player: Pos(5),
            boxes: vec![Pos(2), Pos(4)],
        };
        (level, position)
    }

    #[test]
    fn steps_walk_and_push_by_the_rules() {
        let (level, position) = corridor();
        // Pushing the near box keeps it in its place in the list.
        let (kind, pushed) = position.step(&level, Direction::Left).unwrap();
        assert_eq!(kind, MoveType::Push);
        assert_eq!(pushed.player, Pos(4));
        assert_eq!(pushed.boxes, vec![Pos(2), Pos(3)]);
        // Two boxes in a row don't move.
        assert_eq!(pushed.step(&level, Direction::Left), None);
        // Walking back.
        let (kind, walked) = pushed.step(&level, Direction::Right).unwrap();
        assert_eq!(kind, MoveType::Move);
        assert_eq!(walked.boxes, pushed.boxes);
        // Into the wall.
        assert_eq!(walked.step(&level, Direction::Right), None);
    }

    #[test]
    fn undo_takes_back_a_whole_move() {
        let mut level = History::new(at(0));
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
        let mut level = History::new(at(0));
        level.push(MoveType::Move, at(1), false);
        level.undo();
        level.undo();
        assert_eq!(level.current().player, Pos(0));
        assert_eq!(level.previous().map(|s| s.player), None);
        assert_eq!(level.kinds().collect::<Vec<_>>(), vec![MoveType::Init]);
    }
}
