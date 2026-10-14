pub mod chooser;
pub mod components;
pub mod hints;
pub mod input;
pub mod loader;
pub mod look;
pub mod mode;
pub mod overlay;
pub mod pointer;
pub mod resources;
pub mod solver;
pub mod spawner;
pub mod ui;

use crate::chooser::{
    Selection, chooser_input, fit_chooser, spawn_chooser, update_chooser, update_chooser_key_hints,
    update_preview,
};
use crate::components::{BoxTile, Player, ProgressText};
use crate::hints::{
    Labels, hide_labels, label_boxes, label_targets, place_labels, remove_labels, show_labels,
    start_hints, type_label,
};
use crate::input::typed;
use crate::loader::{LevelPack, SokobanLevelLoader, discover_level_packs_in_dir};
use crate::look::{color_goals, face_player, fit_player_shape, fit_shapes, setup_player_shape};
use crate::mode::{Choosing, List, Mode, Pick, Replay};
use crate::overlay::OverlayPlugin;
use crate::pointer::{Drag, click_board, drop_pick, end_pick, show_drop_target, show_pick};
use crate::resources::{
    AfterMove, CurrentLevelPack, DynamicLevel, LevelPacks, MoveEntityState, PickedBox,
    ProgressStats, ReplayKind, ReplaySpeed, ReplaySteps, Solution, SolutionTask, SolverKind,
    SolverSettings, StaticLevel, TargetLevel, TargetLevelPack, TilePixels,
};
use crate::solver::ChannelReporter;
use crate::spawner::{TILE_SIZE, spawn_camera, spawn_hud, spawn_level};
use crate::ui::{
    fit_camera, scale_ui, update_hud, update_key_hints, update_level_info, update_replay_text,
    update_solver_progress, update_solver_text,
};
use bevy::input::keyboard::Key;
use bevy::prelude::*;
use bevy::tasks::AsyncComputeTaskPool;
use bevy::tasks::futures::check_ready;
use bevyban_core::{Direction, MoveType, Pos};
use bevyban_solver::limits::SearchLimits;
use bevyban_solver::solver::astar::AStarConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use bevyban_solver::solver::{SearchOutcome, SolverConfig};
use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::path::Path;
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
        .init_asset::<LevelPack>()
        .init_asset_loader::<SokobanLevelLoader>()
        // .insert_resource(StaticLevel::default())
        .insert_resource(TargetLevel {
            level: 0,
            spawned: false,
        })
        .init_resource::<SolverSettings>()
        .init_resource::<ReplaySpeed>()
        .init_resource::<ReplaySteps>()
        .init_resource::<TilePixels>()
        .init_state::<Mode>()
        .add_sub_state::<Replay>()
        .add_sub_state::<Pick>()
        .add_computed_state::<Choosing>()
        .init_resource::<Selection>()
        .add_systems(
            Startup,
            (
                use_full_font,
                spawn_hud,
                spawn_camera,
                setup_player_shape,
                discover_level_packs,
            ),
        )
        .add_systems(OnExit(Mode::Solving), end_solving)
        .add_systems(OnExit(Mode::Replaying), end_replaying)
        .add_systems(OnEnter(Choosing), spawn_chooser)
        .add_systems(OnExit(Pick::Box), (end_pick, remove_labels))
        .add_systems(OnEnter(Pick::Boxes), label_boxes)
        .add_systems(OnExit(Pick::Boxes), remove_labels)
        .add_systems(
            Update,
            (
                // While labels are shown, letters type them.
                (player_input, start_hints)
                    .run_if(in_state(Mode::Playing).and_then(not(resource_exists::<Labels>))),
                (
                    cancel_solver,
                    // Before the result check, so the final status isn't
                    // overwritten by the last progress report.
                    update_solver_progress.before(check_for_solution),
                    check_for_solution,
                )
                    .run_if(in_state(Mode::Solving)),
                (replay_input, replay_pace_input, update_replay_text)
                    .run_if(in_state(Mode::Replaying)),
                execute_solution.run_if(in_state(Replay::Running)),
                toggle_replay_steps
                    .run_if(in_state(Mode::Playing).or_else(in_state(Mode::Replaying))),
                // After the systems that end a replay, so a click that starts
                // a new move wins over their switch back to playing.
                click_board
                    .after(execute_solution)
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
                    chooser_input,
                    update_chooser,
                    update_preview,
                    update_chooser_key_hints,
                    fit_chooser,
                )
                    .chain()
                    .run_if(in_state(Choosing)),
                update_key_hints,
                sync_transforms,
                update_hud,
                update_solver_text,
                scale_ui.before(fit_camera),
                fit_camera,
                (fit_shapes, fit_player_shape).after(fit_camera),
                (color_goals, face_player),
                // Chained so a new pack is current before its level spawns,
                // and after the inputs that pick packs and levels.
                (load_target_pack, spawn_level)
                    .chain()
                    .after(player_input)
                    .after(chooser_input),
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
    // Maybe this should be an option?
    static_lvl: If<Res<StaticLevel>>,
    mut settings: ResMut<SolverSettings>,
    mut mode: ResMut<NextState<Mode>>,
    mut dynamic_lvl: If<ResMut<DynamicLevel>>,
    mut target_level: ResMut<TargetLevel>,
    target_pack: Res<TargetLevelPack>,
    mut selection: ResMut<Selection>,
    pick: Res<State<Pick>>,
    mut commands: Commands,
) {
    for (key, list) in [('p', List::Packs), ('g', List::Levels)] {
        if typed(&keys, key) {
            mode.set(selection.open(list, target_pack.index, target_level.level));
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
        info!("Loading next level");
        target_level.level += 1;
        target_level.spawned = false;
        return;
    }

    if typed(&keys, 'm') {
        info!("Loading previous level");
        target_level.level = target_level.level.saturating_sub(1);
        target_level.spawned = false;
        return;
    }

    if typed(&keys, 'r') {
        info!("Reloading level");
        target_level.spawned = false;
        return;
    }

    if typed(&keys, 'u') {
        dynamic_lvl.undo();
        return;
    }

    let state = dynamic_lvl.current().to_move_state(&static_lvl);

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

    if let Some((kind, next)) = try_move(&static_lvl, dynamic_lvl.current(), direction) {
        dynamic_lvl.push(kind, next, true);
    }
}

#[allow(clippy::complexity)]
fn sync_transforms(
    static_lvl: If<Res<StaticLevel>>,
    dynamic_lvl: If<Res<DynamicLevel>>,
    mut player_query: Query<&mut Transform, (With<Player>, Without<BoxTile>)>,
    mut box_query: Query<(Entity, &mut Transform), (With<BoxTile>, Without<Player>)>,
) {
    let Ok(mut player_transform) = player_query.single_mut() else {
        return;
    };
    let level = dynamic_lvl.current();

    player_transform.translation =
        grid_to_world(level.player.0, static_lvl.0.width, static_lvl.0.height, 2.0);

    for (entity, mut transform) in &mut box_query {
        if let Some((grid_pos, _)) = level.boxes.iter().find(|(_, e)| **e == entity) {
            transform.translation =
                grid_to_world(grid_pos.0, static_lvl.0.width, static_lvl.0.height, 1.0);
        }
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
                commands.insert_resource(Solution::new(solution, ReplayKind::Solution, &speed));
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

/// Plays the steps due at the replay speed, possibly several per frame.
fn execute_solution(
    time: Res<Time>,
    steps: Res<ReplaySteps>,
    static_lvl: Res<StaticLevel>,
    mut dynamic_lvl: If<ResMut<DynamicLevel>>,
    mut solution: If<ResMut<Solution>>,
    mut mode: ResMut<NextState<Mode>>,
) {
    solution.timer.tick(time.delta());
    let due = solution.timer.times_finished_this_tick() as usize;

    if !play_steps(due, *steps, &mut solution, &static_lvl, &mut dynamic_lvl) {
        mode.set(Mode::Playing);
    }
}

/// Keys that end a replay: stop where it is, or finish it at once.
fn replay_input(
    keyboard: Res<ButtonInput<KeyCode>>,
    keys: Res<ButtonInput<Key>>,
    static_lvl: Res<StaticLevel>,
    mut dynamic_lvl: If<ResMut<DynamicLevel>>,
    mut solution: If<ResMut<Solution>>,
    mut mode: ResMut<NextState<Mode>>,
) {
    if keyboard.just_pressed(KeyCode::Escape) {
        mode.set(Mode::Playing);
    } else if typed(&keys, 'f') {
        let rest = solution.s.len() - solution.i;
        play_steps(
            rest,
            ReplaySteps::All,
            &mut solution,
            &static_lvl,
            &mut dynamic_lvl,
        );
        mode.set(Mode::Playing);
    }
}

/// Keys that pace a replay: pause, faster, slower.
fn replay_pace_input(
    keyboard: Res<ButtonInput<KeyCode>>,
    keys: Res<ButtonInput<Key>>,
    mut solution: If<ResMut<Solution>>,
    mut speed: ResMut<ReplaySpeed>,
    replay: Res<State<Replay>>,
    mut next_replay: ResMut<NextState<Replay>>,
) {
    if keyboard.just_pressed(KeyCode::Space) {
        next_replay.set(match replay.get() {
            Replay::Running => Replay::Paused,
            Replay::Paused => Replay::Running,
        });
    }

    let faster = typed(&keys, '+');
    let slower = typed(&keys, '-');
    if faster || slower {
        if faster {
            speed.faster();
        } else {
            speed.slower();
        }
        solution.timer.set_duration(speed.step_time());
    }
}

/// Plays up to `count` steps of the solution, where with
/// `ReplaySteps::PushesOnly` a step is the walk-up to a push and the push.
/// Returns false once the replay is over: all steps played, or a step that
/// can't be played.
fn play_steps(
    count: usize,
    steps: ReplaySteps,
    solution: &mut Solution,
    static_lvl: &StaticLevel,
    dynamic_lvl: &mut DynamicLevel,
) -> bool {
    for _ in 0..count {
        while let Some(&direction) = solution.s.get(solution.i) {
            let Some((kind, next)) = try_move(static_lvl, dynamic_lvl.current(), direction) else {
                warn!("Solver solution incorrect, can't move player");
                warn!("Discarding solution...");
                return false;
            };
            let starts_move = solution.kind == ReplayKind::Solution || solution.i == 0;
            dynamic_lvl.push(kind, next, starts_move);
            solution.i += 1;

            if steps == ReplaySteps::All || kind == MoveType::Push {
                break;
            }
        }
    }

    solution.i < solution.s.len()
}

/// Switches between replaying every step and only the pushes.
fn toggle_replay_steps(keys: Res<ButtonInput<Key>>, mut steps: ResMut<ReplaySteps>) {
    if typed(&keys, 'w') {
        steps.toggle();
        info!("Replaying {}", steps.unit());
    }
}

fn end_replaying(
    solution: Res<Solution>,
    static_lvl: Res<StaticLevel>,
    dynamic_lvl: Res<DynamicLevel>,
    mut progress_text: Query<&mut Text, With<ProgressText>>,
    mut pick: ResMut<NextState<Pick>>,
    mut commands: Commands,
) {
    let (played, steps) = (solution.i, solution.s.len());
    match solution.kind {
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
                let state = dynamic_lvl.current().to_move_state(&static_lvl);
                commands.insert_resource(PickedBox::new(&static_lvl, state, at, with));
                pick.set(Pick::Box);
            }
            AfterMove::LabelBoxes => pick.set(Pick::Boxes),
        },
    }
    commands.remove_resource::<Solution>();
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
    commands.insert_resource(Solution::new(path, kind, &speed));
    mode.set(Mode::Replaying);
}

fn try_move(
    map: &StaticLevel,
    state: &MoveEntityState,
    direction: Direction,
) -> Option<(MoveType, MoveEntityState)> {
    let moving_to = state
        .player
        .add_dir(direction, map.0.width, map.0.height)
        .unwrap();

    if map.0.walls.contains(moving_to.0) {
        return None;
    }

    let mut next_state = state.clone();

    let Some(box_moved) = next_state.boxes.remove(&moving_to) else {
        next_state.player = moving_to;
        return Some((MoveType::Move, next_state));
    };

    let next_over = moving_to.add_dir(direction, map.0.width, map.0.height)?;

    if map.0.walls.contains(next_over.0) || next_state.boxes.contains_key(&next_over) {
        return None;
    }

    next_state.player = moving_to;
    next_state.boxes.insert(next_over, box_moved);

    Some((MoveType::Push, next_state))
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

fn grid_to_world(pos: usize, width: usize, height: usize, z: f32) -> Vec3 {
    let pos = IVec2::new((pos % width) as i32, (pos / width) as i32);

    let offset_x = -(width as f32 * TILE_SIZE) / 2.0 + TILE_SIZE / 2.0;
    let offset_y = (height as f32 * TILE_SIZE) / 2.0 - TILE_SIZE / 2.0;

    Vec3::new(
        offset_x + pos.x as f32 * TILE_SIZE,
        offset_y - pos.y as f32 * TILE_SIZE,
        z,
    )
}

pub fn discover_level_packs(mut commands: Commands, asset_server: Res<AssetServer>) {
    let packs = discover_level_packs_in_dir(
        Path::new("bevyban-game/assets/levels").to_path_buf(),
        &asset_server,
    );

    info!("Found {} level packs", packs.len());

    for pack in &packs {
        info!("  {}", pack.name);
    }

    if !packs.is_empty() {
        info!("Found initial level pack");
        let index = 0;
        commands.insert_resource(TargetLevelPack { index });
    }
    commands.insert_resource(LevelPacks { packs });
}

/// Makes the pack in `TargetLevelPack` the current one. Whoever changes it
/// also sets the level in `TargetLevel`.
fn load_target_pack(
    mut commands: Commands,
    packs: Res<LevelPacks>,
    target_pack: If<Res<TargetLevelPack>>,
    mut target_level: ResMut<TargetLevel>,
) {
    if !target_pack.is_changed() {
        return;
    }

    let pack = &packs.packs[target_pack.index];

    info!("Loading level pack: {}", pack.name);

    target_level.spawned = false;
    commands.insert_resource(CurrentLevelPack {
        index: target_pack.index,
        handle: pack.handle.clone(),
    });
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
    use super::{nudge, play_steps};
    use crate::resources::{
        AfterMove, DynamicLevel, MoveEntityState, ReplayKind, ReplaySpeed, ReplaySteps, Solution,
        StaticLevel,
    };
    use crate::resources::{PickedBox, PickedWith};
    use bevy::platform::collections::HashMap;
    use bevy::prelude::Entity;
    use bevyban_core::{Direction, Pos, parse_sok};

    /// `#@ $ .#`: walk right once, then push the box twice.
    fn corridor() -> (StaticLevel, DynamicLevel, Solution) {
        let mut level = StaticLevel::new(7, 1);
        level.walls.insert(0);
        level.walls.insert(6);
        level.goals.insert(5);
        let boxes = HashMap::from([(Pos(3), Entity::PLACEHOLDER)]);
        let history = DynamicLevel::new(MoveEntityState {
            player: Pos(1),
            boxes,
        });
        let solution = Solution::new(
            vec![Direction::Right; 3],
            ReplayKind::Solution,
            &ReplaySpeed::default(),
        );
        (level, history, solution)
    }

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

    #[test]
    fn all_steps_play_one_at_a_time() {
        let (level, mut history, mut solution) = corridor();
        assert!(play_steps(
            1,
            ReplaySteps::All,
            &mut solution,
            &level,
            &mut history
        ));
        assert_eq!(history.current().player, Pos(2));
    }

    #[test]
    fn a_move_undoes_as_a_whole() {
        let (level, mut history, mut solution) = corridor();
        solution.kind = ReplayKind::Move {
            then: AfterMove::Nothing,
        };
        assert!(!play_steps(
            3,
            ReplaySteps::All,
            &mut solution,
            &level,
            &mut history
        ));
        assert_eq!(history.current().player, Pos(4));
        history.undo();
        assert_eq!(history.current().player, Pos(1));
    }

    #[test]
    fn pushes_only_plays_the_walk_with_the_push() {
        let (level, mut history, mut solution) = corridor();
        let steps = ReplaySteps::PushesOnly;
        assert!(play_steps(1, steps, &mut solution, &level, &mut history));
        assert_eq!(history.current().player, Pos(3));
        assert!(!play_steps(1, steps, &mut solution, &level, &mut history));
        assert_eq!(history.current().player, Pos(4));
    }
}
