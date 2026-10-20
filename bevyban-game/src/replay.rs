//! Replays: steps played back one at a time, from a solver's solution or a
//! move picked on the board.

use crate::hud::ProgressText;
use crate::keymap::{Keys, PlayingKey, ReplayingKey};
use crate::level::{History, StaticLevel};
use crate::mode::{Mode, Pick, Replay};
use crate::pick::{AfterMove, PickedBox};
use bevy::prelude::*;
use bevyban_core::{Direction, MoveType};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub struct ReplayPlugin;

impl Plugin for ReplayPlugin {
    fn build(&self, app: &mut App) {
        app.add_sub_state::<Replay>()
            .add_systems(OnExit(Mode::Replaying), end_replaying)
            .add_systems(
                Update,
                (
                    (replay_input, replay_pace_input).run_if(in_state(Mode::Replaying)),
                    play_back.run_if(in_state(Replay::Running)),
                    toggle_replay_steps
                        .run_if(in_state(Mode::Playing).or_else(in_state(Mode::Replaying))),
                ),
            );
    }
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

/// How fast solutions replay, kept between replays and runs. Saved as steps
/// per second, see `settings`.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u32", into = "u32")]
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

/// The speed nearest to `steps_per_second`.
impl From<u32> for ReplaySpeed {
    fn from(steps_per_second: u32) -> Self {
        let index = (0..Self::STEPS_PER_SECOND.len())
            .min_by_key(|&i| Self::STEPS_PER_SECOND[i].abs_diff(steps_per_second))
            .expect("there are speeds");
        Self { index }
    }
}

impl From<ReplaySpeed> for u32 {
    fn from(speed: ReplaySpeed) -> Self {
        speed.steps_per_second()
    }
}

impl Default for ReplaySpeed {
    /// 10 steps per second.
    fn default() -> Self {
        Self { index: 3 }
    }
}

/// Which steps a replay plays one at a time, kept between replays and runs.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

/// Plays the steps due at the replay speed, possibly several per frame.
pub fn play_back(
    time: Res<Time>,
    steps: Res<ReplaySteps>,
    static_lvl: Res<StaticLevel>,
    mut history: If<ResMut<History>>,
    mut playback: If<ResMut<Playback>>,
    mut mode: ResMut<NextState<Mode>>,
) {
    playback.timer.tick(time.delta());
    let due = playback.timer.times_finished_this_tick() as usize;

    if !play_steps(due, *steps, &mut playback, &static_lvl, &mut history) {
        mode.set(Mode::Playing);
    }
}

/// Keys that end a replay: stop where it is, or finish it at once.
pub fn replay_input(
    keys: Keys<ReplayingKey>,
    static_lvl: Res<StaticLevel>,
    mut history: If<ResMut<History>>,
    mut playback: If<ResMut<Playback>>,
    mut mode: ResMut<NextState<Mode>>,
) {
    if keys.just(ReplayingKey::Stop) {
        mode.set(Mode::Playing);
    } else if keys.just(ReplayingKey::Finish) {
        let rest = playback.steps.len() - playback.next;
        play_steps(
            rest,
            ReplaySteps::All,
            &mut playback,
            &static_lvl,
            &mut history,
        );
        mode.set(Mode::Playing);
    }
}

/// Keys that pace a replay: pause, faster, slower.
fn replay_pace_input(
    keys: Keys<ReplayingKey>,
    mut playback: If<ResMut<Playback>>,
    mut speed: ResMut<ReplaySpeed>,
    replay: Res<State<Replay>>,
    mut next_replay: ResMut<NextState<Replay>>,
) {
    if keys.just(ReplayingKey::Pause) {
        next_replay.set(match replay.get() {
            Replay::Running => Replay::Paused,
            Replay::Paused => Replay::Running,
        });
    }

    let faster = keys.just(ReplayingKey::Faster);
    let slower = keys.just(ReplayingKey::Slower);
    if faster || slower {
        if faster {
            speed.faster();
        } else {
            speed.slower();
        }
        playback.timer.set_duration(speed.step_time());
    }
}

/// Plays up to `count` steps of the playback, where with
/// `ReplaySteps::PushesOnly` a step is the walk-up to a push and the push.
/// Returns false once the replay is over: all steps played, or a step that
/// can't be played.
pub fn play_steps(
    count: usize,
    steps: ReplaySteps,
    playback: &mut Playback,
    static_lvl: &StaticLevel,
    history: &mut History,
) -> bool {
    for _ in 0..count {
        while let Some(&direction) = playback.steps.get(playback.next) {
            let Some((kind, next)) = history.current().step(static_lvl, direction) else {
                warn!("A step can't be played, so the playback stops");
                return false;
            };
            let starts_move = playback.kind == ReplayKind::Solution || playback.next == 0;
            history.push(kind, next, starts_move);
            playback.next += 1;

            if steps == ReplaySteps::All || kind == MoveType::Push {
                break;
            }
        }
    }

    playback.next < playback.steps.len()
}

/// Switches between replaying every step and only the pushes.
fn toggle_replay_steps(
    mode: Res<State<Mode>>,
    playing: Keys<PlayingKey>,
    replaying: Keys<ReplayingKey>,
    mut steps: ResMut<ReplaySteps>,
) {
    let toggle = match mode.get() {
        Mode::Replaying => replaying.just(ReplayingKey::PushesOnly),
        _ => playing.just(PlayingKey::PushesOnly),
    };
    if toggle {
        steps.toggle();
        info!("Replaying {}", steps.unit());
    }
}

fn end_replaying(
    playback: Res<Playback>,
    static_lvl: Res<StaticLevel>,
    history: Res<History>,
    mut progress_text: Query<&mut Text, With<ProgressText>>,
    mut pick: ResMut<NextState<Pick>>,
    mut commands: Commands,
) {
    let (played, steps) = (playback.next, playback.steps.len());
    match playback.kind {
        ReplayKind::Solution => {
            if let Ok(mut text) = progress_text.single_mut() {
                text.0 = if played == steps {
                    format!("Solution: {steps} steps")
                } else {
                    format!("Replay stopped at {played} / {steps}")
                };
            }
        }
        ReplayKind::Move { .. } if played < steps => {}
        ReplayKind::Move { then } => match then {
            AfterMove::Nothing => {}
            AfterMove::Pick(at, with) => {
                let state = history.current().to_move_state(&static_lvl);
                commands.insert_resource(PickedBox::new(&static_lvl, state, at, with));
                pick.set(Pick::Box);
            }
            AfterMove::LabelBoxes => pick.set(Pick::Boxes),
        },
    }
    commands.remove_resource::<Playback>();
}

#[cfg(test)]
mod tests {
    use super::{Playback, ReplayKind, ReplaySpeed, ReplaySteps, play_steps};
    use crate::level::{History, Position, StaticLevel};
    use crate::pick::AfterMove;
    use bevyban_core::{Direction, Pos};

    /// `#@ $ .#`: walk right once, then push the box twice.
    fn corridor() -> (StaticLevel, History, Playback) {
        let mut level = StaticLevel::new(7, 1);
        level.walls.insert(0);
        level.walls.insert(6);
        level.goals.insert(5);
        let history = History::new(Position {
            player: Pos(1),
            boxes: vec![Pos(3)],
        });
        let playback = Playback::new(
            vec![Direction::Right; 3],
            ReplayKind::Solution,
            &ReplaySpeed::default(),
        );
        (level, history, playback)
    }

    #[test]
    fn all_steps_play_one_at_a_time() {
        let (level, mut history, mut playback) = corridor();
        assert!(play_steps(
            1,
            ReplaySteps::All,
            &mut playback,
            &level,
            &mut history
        ));
        assert_eq!(history.current().player, Pos(2));
    }

    #[test]
    fn a_move_undoes_as_a_whole() {
        let (level, mut history, mut playback) = corridor();
        playback.kind = ReplayKind::Move {
            then: AfterMove::Nothing,
        };
        assert!(!play_steps(
            3,
            ReplaySteps::All,
            &mut playback,
            &level,
            &mut history
        ));
        assert_eq!(history.current().player, Pos(4));
        history.undo();
        assert_eq!(history.current().player, Pos(1));
    }

    #[test]
    fn pushes_only_plays_the_walk_with_the_push() {
        let (level, mut history, mut playback) = corridor();
        let steps = ReplaySteps::PushesOnly;
        assert!(play_steps(1, steps, &mut playback, &level, &mut history));
        assert_eq!(history.current().player, Pos(3));
        assert!(!play_steps(1, steps, &mut playback, &level, &mut history));
        assert_eq!(history.current().player, Pos(4));
    }
}
