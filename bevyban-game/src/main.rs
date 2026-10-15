pub mod board;
pub mod chooser;
pub mod components;
pub mod hints;
pub mod input;
pub mod level;
pub mod look;
pub mod mode;
pub mod overlay;
pub mod pointer;
pub mod replay;
pub mod resources;
pub mod solver;
pub mod spawner;
pub mod ui;

use crate::chooser::{
    Selection, chooser_input, fit_chooser, spawn_chooser, update_chooser, update_chooser_key_hints,
    update_preview,
};
use crate::components::ProgressText;
use crate::hints::{
    Labels, hide_labels, label_boxes, label_targets, place_labels, remove_labels, show_labels,
    start_hints, type_label,
};
use crate::input::typed;
use crate::level::{CurrentLevel, History, LevelPlugin, StaticLevel, load_level};
use crate::look::{color_goals, face_player, fit_player_shape, fit_shapes, setup_player_shape};
use crate::mode::{Choosing, List, Mode, Pick};
use crate::overlay::OverlayPlugin;
use crate::pointer::{Drag, click_board, drop_pick, end_pick, show_drop_target, show_pick};
use crate::replay::{Playback, ReplayKind, ReplayPlugin, ReplaySpeed, play_back, replay_input};
use crate::resources::{
    AfterMove, PickedBox, ProgressStats, SolutionTask, SolverKind, SolverSettings, TilePixels,
};
use crate::solver::ChannelReporter;
use crate::spawner::{spawn_camera, spawn_hud};
use crate::ui::{
    fit_camera, scale_ui, update_hud, update_key_hints, update_level_info, update_replay_text,
    update_solver_progress, update_solver_text,
};
use bevy::input::keyboard::Key;
use bevy::prelude::*;
use bevy::tasks::AsyncComputeTaskPool;
use bevy::tasks::futures::check_ready;
use bevyban_core::{Direction, Pos};
use bevyban_solver::limits::SearchLimits;
use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use bevyban_solver::solver::{SearchOutcome, SolverConfig};
use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "BevyBan".into(),
                resolution: (800, 600).into(),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(OverlayPlugin)
        .add_plugins(LevelPlugin)
        .add_plugins(ReplayPlugin)
        .init_resource::<SolverSettings>()
        .init_resource::<TilePixels>()
        .init_state::<Mode>()
        .add_sub_state::<Pick>()
        .add_computed_state::<Choosing>()
        .init_resource::<Selection>()
        .add_systems(
            Startup,
            (use_full_font, spawn_hud, spawn_camera, setup_player_shape),
        )
        .add_systems(OnExit(Mode::Solving), end_solving)
        .add_systems(OnEnter(Choosing), spawn_chooser)
        .add_systems(OnExit(Pick::Box), (end_pick, remove_labels))
        .add_systems(OnEnter(Pick::Boxes), label_boxes)
        .add_systems(OnExit(Pick::Boxes), remove_labels)
        .add_systems(
            Update,
            (
                // While labels are shown, letters type them.
                // Before the level they ask for loads.
                (player_input.before(load_level), start_hints)
                    .run_if(in_state(Mode::Playing).and_then(not(resource_exists::<Labels>))),
                (
                    cancel_solver,
                    // Before the result check, so the final status isn't
                    // overwritten by the last progress report.
                    update_solver_progress.before(check_for_solution),
                    check_for_solution,
                )
                    .run_if(in_state(Mode::Solving)),
                update_replay_text.run_if(in_state(Mode::Replaying)),
                // After the systems that end a replay, so a click that starts
                // a new move wins over their switch back to playing.
                click_board
                    .after(play_back)
                    .after(replay_input)
                    .run_if(in_state(Mode::Playing).or_else(in_state(Mode::Replaying))),
                (
                    // After the moves that make a pick stale.
                    drop_pick.after(player_input),
                    nudge_pick,
                )
                    .run_if(in_state(Pick::Box)),
                show_pick.run_if(resource_exists_and_changed::<PickedBox>),
                show_drop_target
                    .after(show_pick)
                    .run_if(resource_exists::<Drag>.and_then(resource_exists::<PickedBox>)),
                (
                    chooser_input.before(load_level),
                    update_chooser,
                    update_preview,
                    update_chooser_key_hints,
                    fit_chooser,
                )
                    .chain()
                    .run_if(in_state(Choosing)),
                update_key_hints,
                update_hud,
                update_solver_text,
                scale_ui.before(fit_camera),
                fit_camera,
                (fit_shapes, fit_player_shape).after(fit_camera),
                (color_goals, face_player),
                update_level_info,
            ),
        )
        // Pushing by keyboard, see `hints`.
        .add_systems(
            Update,
            (
                label_targets
                    .before(player_input)
                    .before(type_label)
                    .run_if(resource_exists_and_changed::<PickedBox>),
                type_label.run_if(in_state(Mode::Playing).and_then(resource_exists::<Labels>)),
                show_labels.run_if(resource_exists_and_changed::<Labels>),
                place_labels
                    .after(show_labels)
                    .after(fit_camera)
                    .run_if(resource_exists::<Labels>),
                hide_labels.run_if(resource_removed::<Labels>),
            ),
        )
        .run();
}

#[allow(clippy::too_many_arguments)]
fn player_input(
    keyboard: Res<ButtonInput<KeyCode>>,
    keys: Res<ButtonInput<Key>>,
    static_lvl: If<Res<StaticLevel>>,
    mut settings: ResMut<SolverSettings>,
    mut mode: ResMut<NextState<Mode>>,
    mut history: If<ResMut<History>>,
    current: If<Res<CurrentLevel>>,
    mut selection: ResMut<Selection>,
    pick: Res<State<Pick>>,
    mut commands: Commands,
) {
    for (key, list) in [('p', List::Packs), ('g', List::Levels)] {
        if typed(&keys, key) {
            mode.set(selection.open(list, current.pack, current.level));
            return;
        }
    }

    if typed(&keys, 's') {
        settings.next_solver();
        info!("Selected solver: {}", settings.label());
        return;
    }

    if typed(&keys, 'e') {
        settings.next_heuristic();
        info!("Selected solver: {}", settings.label());
        return;
    }

    if typed(&keys, 'n') {
        commands.insert_resource(current.with_level(current.level + 1));
        return;
    }

    if typed(&keys, 'm') {
        commands.insert_resource(current.with_level(current.level.saturating_sub(1)));
        return;
    }

    if typed(&keys, 'r') {
        commands.insert_resource(current.with_level(current.level));
        return;
    }

    if typed(&keys, 'u') {
        history.undo();
        return;
    }

    let state = history.current().to_move_state(&static_lvl);

    if typed(&keys, 'z') {
        info!("Solving level with {}", settings.label());
        let thread_pool = AsyncComputeTaskPool::get();
        let static_lvl = static_lvl.0.clone();
        let (sender, receiver) = crossbeam::channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut solver = match settings.solver {
            SolverKind::Bfs => SolverConfig::Bfs(BfsConfig::new(&static_lvl)),
            SolverKind::AStar => SolverConfig::AStar(
                AStarConfig::new(&static_lvl)
                    .with_heuristic(settings.heuristic)
                    .with_threads(solver_threads()),
            ),
        }
        .create();
        let mut reporter = ChannelReporter::new(sender, cancel.clone());
        let task = thread_pool
            .spawn(async move { solver.solve(&state, &SearchLimits::default(), &mut reporter) });
        commands.insert_resource(SolutionTask {
            task,
            receiver,
            cancel,
        });
        commands.insert_resource(ProgressStats {
            samples: VecDeque::new(),
        });
        mode.set(Mode::Solving);
        return;
    }

    // With a box picked, they push the box instead, see `nudge_pick`.
    if *pick.get() == Pick::Box {
        return;
    }
    let Some(direction) = match_input(&keyboard, &keys) else {
        return;
    };

    if let Some((kind, next)) = history.current().step(&static_lvl, direction) {
        history.push(kind, next, true);
    }
}

/// Escape (or the solve key again) stops a running search.
fn cancel_solver(
    keyboard: Res<ButtonInput<KeyCode>>,
    keys: Res<ButtonInput<Key>>,
    solution_task: If<Res<SolutionTask>>,
) {
    if keyboard.just_pressed(KeyCode::Escape) || typed(&keys, 'z') {
        info!("Cancelling solver");
        solution_task.cancel.store(true, Ordering::Relaxed);
    }
}

fn check_for_solution(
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

/// The moves that push the picked box one cell in `direction`, and the cell,
/// if a single push gets it there.
fn nudge(
    level: &StaticLevel,
    picked: &PickedBox,
    direction: Direction,
) -> Option<(Vec<Direction>, Pos)> {
    let to = picked
        .at
        .add_dir(direction, level.width, level.height)
        .filter(|&to| matches!(picked.paths.cost(to), Some((1, _))))?;
    let path = picked.paths.path_to(level, to)?;
    Some((path, to))
}

/// Arrows, or `hjkl` unless labels are shown, push the picked box one cell,
/// if a single push gets it there; the player walks around it as needed. The
/// box stays picked.
#[allow(clippy::too_many_arguments)]
fn nudge_pick(
    keyboard: Res<ButtonInput<KeyCode>>,
    keys: Res<ButtonInput<Key>>,
    static_lvl: Res<StaticLevel>,
    picked: Res<PickedBox>,
    labels: Option<Res<Labels>>,
    speed: Res<ReplaySpeed>,
    mut mode: ResMut<NextState<Mode>>,
    mut commands: Commands,
) {
    let direction = if labels.is_some() {
        arrow_input(&keyboard)
    } else {
        match_input(&keyboard, &keys)
    };
    let Some(direction) = direction else {
        return;
    };
    let Some((path, to)) = nudge(&static_lvl, &picked, direction) else {
        return;
    };
    let kind = ReplayKind::Move {
        then: AfterMove::Pick(to, picked.with),
    };
    commands.insert_resource(Playback::new(path, kind, &speed));
    mode.set(Mode::Replaying);
}

/// Arrows, or `hjkl` as in vim.
fn match_input(keyboard: &ButtonInput<KeyCode>, keys: &ButtonInput<Key>) -> Option<Direction> {
    arrow_input(keyboard).or_else(|| {
        [
            ('k', Direction::Up),
            ('j', Direction::Down),
            ('h', Direction::Left),
            ('l', Direction::Right),
        ]
        .into_iter()
        .find_map(|(key, direction)| typed(keys, key).then_some(direction))
    })
}

/// Arrows only, for when letters type labels.
fn arrow_input(keyboard: &ButtonInput<KeyCode>) -> Option<Direction> {
    [
        (KeyCode::ArrowUp, Direction::Up),
        (KeyCode::ArrowDown, Direction::Down),
        (KeyCode::ArrowLeft, Direction::Left),
        (KeyCode::ArrowRight, Direction::Right),
    ]
    .into_iter()
    .find_map(|(key, direction)| keyboard.just_pressed(key).then_some(direction))
}

/// Fira Code 6.2 (OFL-1.1, see `assets/fonts`). Bevy's built-in font only
/// covers ASCII, so names like "François" in the level packs would show as
/// "Fran?ois".
const FONT: &[u8] = include_bytes!("../assets/fonts/FiraCode-Medium.ttf");

/// Puts `FONT` in place of Bevy's default font, which all text here uses.
fn use_full_font(mut fonts: ResMut<Assets<Font>>) {
    fonts
        .insert(AssetId::default(), Font::from_bytes(FONT.to_vec()))
        .expect("the default font handle can be replaced");
}

/// Threads for the solver: all cores but one, which stays free for the game
/// and whatever else runs on the machine.
fn solver_threads() -> NonZeroUsize {
    let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    NonZeroUsize::new(cores - 1).unwrap_or(NonZeroUsize::MIN)
}

#[cfg(test)]
mod tests {
    use super::nudge;
    use crate::level::StaticLevel;
    use crate::resources::{PickedBox, PickedWith};

    use bevyban_core::{Direction, Pos, parse_sok};

    #[test]
    fn nudges_are_single_pushes() {
        // The box can go right with one push, but not left, since the
        // player can't get around it, nor up or down.
        let (level, state) = parse_sok(
            "\
#######
#@ $ .#
#######
",
        )
        .unwrap()[0]
            .to_solver_level();
        let level = StaticLevel(level);
        let picked = PickedBox::new(&level, state, Pos(10), PickedWith::Mouse);
        assert_eq!(
            nudge(&level, &picked, Direction::Right),
            Some((vec![Direction::Right; 2], Pos(11)))
        );
        assert_eq!(nudge(&level, &picked, Direction::Left), None);
        assert_eq!(nudge(&level, &picked, Direction::Up), None);
    }
}
