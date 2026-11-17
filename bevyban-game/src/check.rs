//! Checking moves: after each move while playing, a short search in the
//! background tells whether the level can still be solved, shown on the
//! solver line of the bottom bar.

use crate::hud::{HINT_COLOR, SEPARATOR};
use crate::level::{History, StaticLevel};
use crate::look::palette::{DEAD_COLOR, FILLED_GOAL_COLOR};
use crate::mode::Mode;
use crate::solving::SolverSettings;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use bevyban_core::MoveState;
use bevyban_core::pathing::player_path;
use bevyban_solver::limits::{SearchLimits, StopReason};
use bevyban_solver::progress::{ProgressReport, ProgressReporter};
use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::{SearchOutcome, SolverConfig};
use bevyban_solver::validate::validate_solution;
use std::num::NonZeroUsize;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// States a check may expand before it gives up. A number of states rather
/// than a time, so a position gets the same verdict on every machine.
const MAX_EXPANDED: usize = 200_000;

/// How long a check runs before the line says so, instead of keeping the
/// last verdict greyed out.
const CHECKING_AFTER: Duration = Duration::from_millis(300);

pub struct CheckPlugin;

impl Plugin for CheckPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MoveCheck>()
            .add_systems(OnExit(Mode::Playing), stop_check)
            .add_systems(
                Update,
                (
                    check_moves.run_if(
                        in_state(Mode::Playing)
                            .and_then(resource_exists::<StaticLevel>)
                            .and_then(resource_exists::<History>),
                    ),
                    show_verdict,
                )
                    .chain(),
            );
    }
}

/// What a check found out about a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Solvable with this many pushes at the fewest.
    Solvable(usize),
    Unsolvable,
    /// The search hit its limit first.
    TooHard,
}

/// A running check.
struct Running {
    task: Task<Option<Verdict>>,
    /// Set to stop the search, e.g. when the position changed.
    cancel: Arc<AtomicBool>,
    started: Instant,
}

/// The check of the current position: running, done or not started.
#[derive(Resource, Default)]
pub struct MoveCheck {
    /// The position checked last, or being checked.
    position: Option<MoveState>,
    running: Option<Running>,
    /// The last verdict, possibly of an earlier position while a check runs.
    verdict: Option<Verdict>,
}

impl MoveCheck {
    fn cancel(&mut self) {
        if let Some(running) = self.running.take() {
            running.cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// Stops a search once `cancel` is set.
struct CancelReporter(Arc<AtomicBool>);

impl ProgressReporter for CancelReporter {
    fn report_progress(&mut self, _: &ProgressReport) -> ControlFlow<()> {
        if self.0.load(Ordering::Relaxed) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

/// The verdict on `state`, `None` if the check was cancelled. Always the same
/// search, whatever the solver settings: A* with the default heuristic and
/// one thread, leaving the other cores to the game.
fn check(
    level: &bevyban_core::StaticLevel,
    state: &MoveState,
    cancel: Arc<AtomicBool>,
) -> Option<Verdict> {
    let config = AStarConfig::new(level).with_threads(NonZeroUsize::MIN);
    let limits = SearchLimits::default().with_max_expanded(MAX_EXPANDED);
    let result =
        SolverConfig::AStar(config)
            .create()
            .solve(state, &limits, &mut CancelReporter(cancel));
    match result.outcome {
        SearchOutcome::Solved(solution) => {
            let (_, pushes) = validate_solution(level, state, &solution)?;
            Some(Verdict::Solvable(pushes as usize))
        }
        SearchOutcome::Unsolvable => Some(Verdict::Unsolvable),
        SearchOutcome::Stopped(StopReason::Cancelled) => None,
        SearchOutcome::Stopped(_) => Some(Verdict::TooHard),
    }
}

/// Starts a check whenever the position differs from the one checked last,
/// cancelling one still running, and collects its verdict.
fn check_moves(
    settings: Res<SolverSettings>,
    static_lvl: Res<StaticLevel>,
    history: Res<History>,
    mut check_state: ResMut<MoveCheck>,
) {
    if !settings.check_moves {
        check_state.cancel();
        check_state.position = None;
        check_state.verdict = None;
        return;
    }
    let state = history.current().to_move_state(&static_lvl);
    if static_lvl.is_changed() || needs_check(check_state.position.as_ref(), &state, &static_lvl) {
        check_state.cancel();
        let solved = static_lvl.all_on_goals(history.current().boxes.iter().copied());
        if solved {
            check_state.verdict = None;
        } else {
            let cancel = Arc::new(AtomicBool::new(false));
            let (level, task_state, task_cancel) =
                (static_lvl.0.clone(), state.clone(), cancel.clone());
            let task = AsyncComputeTaskPool::get()
                .spawn(async move { check(&level, &task_state, task_cancel) });
            check_state.running = Some(Running {
                task,
                cancel,
                started: Instant::now(),
            });
        }
    }
    check_state.position = Some(state);
    let Some(running) = check_state.running.as_mut() else {
        return;
    };
    if let Some(verdict) = check_ready(&mut running.task) {
        check_state.running = None;
        if verdict.is_some() {
            check_state.verdict = verdict;
        }
    }
}

/// Whether `position` needs a check of its own after `checked`, the position
/// checked last. Walking without pushes changes neither the verdict nor the
/// pushes left, so a position the player walked to from `checked` doesn't.
fn needs_check(
    checked: Option<&MoveState>,
    position: &MoveState,
    level: &bevyban_core::StaticLevel,
) -> bool {
    checked.is_none_or(|checked| {
        checked.boxes != position.boxes
            || player_path(level, &position.boxes, checked.player, position.player).is_none()
    })
}

/// Leaving play, e.g. for a search or a replay, stops the check; it starts
/// again on return, unless it already had its verdict.
fn stop_check(mut check_state: ResMut<MoveCheck>) {
    if check_state.running.is_some() {
        check_state.cancel();
        check_state.position = None;
    }
}

/// Marks the check's text after the solver line.
#[derive(Component)]
pub struct CheckText;

/// Shows the verdict, greyed out while a newer check runs, and then
/// "Checking…" once that takes a while.
fn show_verdict(
    check_state: Res<MoveCheck>,
    mode: Res<State<Mode>>,
    mut text: Query<(&mut TextSpan, &mut TextColor), With<CheckText>>,
) {
    let Ok((mut span, mut color)) = text.single_mut() else {
        return;
    };
    // Elsewhere, e.g. in a replay, the position moves on without checks.
    let shown = *mode.get() == Mode::Playing;
    let (words, tint) = match (&check_state.running, check_state.verdict) {
        _ if !shown => (String::new(), HINT_COLOR),
        (Some(running), _) if running.started.elapsed() >= CHECKING_AFTER => {
            ("Checking…".to_owned(), HINT_COLOR)
        }
        (running, Some(verdict)) => {
            let (words, tint) = verdict_text(verdict);
            (words, if running.is_some() { HINT_COLOR } else { tint })
        }
        (_, None) => (String::new(), HINT_COLOR),
    };
    let words = if words.is_empty() {
        words
    } else {
        format!("{SEPARATOR}{words}")
    };
    if span.0 != words {
        span.0 = words;
    }
    if color.0 != tint {
        color.0 = tint;
    }
}

fn verdict_text(verdict: Verdict) -> (String, Color) {
    match verdict {
        Verdict::Solvable(pushes) => (format!("Solvable: {pushes} pushes left"), FILLED_GOAL_COLOR),
        Verdict::Unsolvable => ("Can't be solved anymore".to_owned(), DEAD_COLOR),
        Verdict::TooHard => ("Too hard to check".to_owned(), HINT_COLOR),
    }
}

#[cfg(test)]
mod tests {
    use super::{Verdict, check, needs_check};
    use bevyban_core::{Direction, parse_sok};
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    fn verdict(xsb: &str) -> Option<Verdict> {
        let (level, start) = parse_sok(xsb).unwrap()[0].to_level();
        check(&level, &start, Arc::new(AtomicBool::new(false)))
    }

    #[test]
    fn walking_needs_no_new_check() {
        let (level, start) = parse_sok("######\n#@ $.#\n######\n").unwrap()[0].to_level();
        assert!(needs_check(None, &start, &level));
        assert!(!needs_check(Some(&start), &start, &level));

        let mut walked = start.clone();
        walked.move_player(Direction::Right, &level);
        assert!(!needs_check(Some(&start), &walked, &level));

        let mut pushed = walked.clone();
        pushed.move_player(Direction::Right, &level);
        assert!(needs_check(Some(&walked), &pushed, &level));
    }

    #[test]
    fn a_box_one_push_from_its_goal_is_solvable() {
        assert_eq!(verdict("#####\n#@$.#\n#####\n"), Some(Verdict::Solvable(1)));
    }

    #[test]
    fn a_box_in_a_corner_is_not() {
        assert_eq!(
            verdict("######\n#$   #\n#  @.#\n######\n"),
            Some(Verdict::Unsolvable)
        );
    }
}
