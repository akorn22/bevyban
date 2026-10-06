pub mod components;
pub mod loader;
pub mod resources;
pub mod solver;
pub mod spawner;

use crate::components::{BoxTile, HudText, Player, ProgressText};
use crate::loader::{LevelPack, SokobanLevelLoader};
use crate::resources::{DynamicLevel, MoveEntityState, Solution, SolutionTask, StaticLevel};
use crate::solver::ChannelReporter;
use crate::spawner::{TILE_SIZE, TargetLevel, load_levels, spawn_camera, spawn_hud, spawn_level};
use bevy::camera_controller::pan_camera::PanCameraPlugin;
use bevy::prelude::*;
use bevy::tasks::AsyncComputeTaskPool;
use bevy::tasks::futures::check_ready;
use bevyban_core::{Direction, MoveState, MoveType};
use bevyban_solver::common::SolverConfig;
use bevyban_solver::solver::bfs::BfsConfig;
use num_format::{Locale, ToFormattedString};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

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
        .add_plugins(PanCameraPlugin)
        .init_asset::<LevelPack>()
        .init_asset_loader::<SokobanLevelLoader>()
        .insert_resource(Time::<Fixed>::from_duration(Duration::from_millis(100)))
        .insert_resource(StaticLevel::default())
        .insert_resource(TargetLevel {
            level: 0,
            spawned: false,
        })
        .add_systems(Startup, (spawn_hud, spawn_camera, load_levels))
        .add_systems(
            Update,
            (
                player_input,
                sync_transforms,
                update_hud,
                spawn_level,
                check_for_solution,
                update_solver_progress,
            ),
        )
        .add_systems(FixedUpdate, execute_solution)
        .run();
}

fn player_input(
    keyboard: Res<ButtonInput<KeyCode>>,
    static_lvl: Res<StaticLevel>,
    solution: Option<Res<Solution>>,
    solution_task: Option<Res<SolutionTask>>,
    mut dynamic_lvl: If<ResMut<DynamicLevel>>,
    mut target_level: ResMut<TargetLevel>,
    mut commands: Commands,
) {
    if solution.is_some() || solution_task.is_some() {
        return;
    }

    if keyboard.just_pressed(KeyCode::KeyN) {
        info!("Loading next level");
        target_level.level += 1;
        target_level.spawned = false;
        return;
    }

    if keyboard.just_pressed(KeyCode::KeyM) {
        info!("Loading previous level");
        target_level.level = target_level.level.saturating_sub(1);
        target_level.spawned = false;
        return;
    }

    if keyboard.just_pressed(KeyCode::KeyR) {
        info!("Reloading level");
        target_level.spawned = false;
        return;
    }

    if keyboard.just_pressed(KeyCode::KeyU) {
        if dynamic_lvl.len() > 1 {
            dynamic_lvl.0.0.pop();
        }
        return;
    }

    let current_state = dynamic_lvl.last().unwrap();
    let state = MoveState {
        player: current_state.1.player,
        boxes: current_state.1.boxes.iter().map(|x| *x.0).collect(),
    };

    if keyboard.just_pressed(KeyCode::KeyZ) {
        info!("Solving level");
        let thread_pool = AsyncComputeTaskPool::get();
        let static_lvl = static_lvl.0.clone();
        let (sender, receiver) = crossbeam::channel::unbounded();
        let mut solver =
            SolverConfig::Bfs(BfsConfig::new(static_lvl.width * static_lvl.height)).create();
        let task = thread_pool.spawn(async move {
            solver.solve(&static_lvl, &state, &mut ChannelReporter::new(sender))
        });
        commands.insert_resource(SolutionTask { task, receiver });
        commands.insert_resource(ProgressStats {
            samples: VecDeque::new(),
        });
        return;
    }

    let Some(direction) = match_input(&keyboard) else {
        return;
    };

    let (_prev_move, prev_state) = dynamic_lvl.0.last().unwrap();

    if let Some(next) = try_move(&static_lvl, prev_state, direction) {
        dynamic_lvl.0.0.push(next);
    }
}

fn sync_transforms(
    static_lvl: Res<StaticLevel>,
    dynamic_lvl: If<Res<DynamicLevel>>,
    mut player_query: Query<&mut Transform, (With<Player>, Without<BoxTile>)>,
    mut box_query: Query<(Entity, &mut Transform), (With<BoxTile>, Without<Player>)>,
) {
    let Ok(mut player_transform) = player_query.single_mut() else {
        return;
    };
    let level = &dynamic_lvl.last().unwrap().1;

    player_transform.translation =
        grid_to_world(level.player.0, static_lvl.0.width, static_lvl.0.height, 2.0);

    for (entity, mut transform) in &mut box_query {
        if let Some((grid_pos, _)) = level.boxes.iter().find(|(_, e)| **e == entity) {
            transform.translation =
                grid_to_world(grid_pos.0, static_lvl.0.width, static_lvl.0.height, 1.0);
        }
    }
}

fn check_for_solution(mut solution_task: If<ResMut<SolutionTask>>, mut commands: Commands) {
    if let Some(t) = check_ready(&mut solution_task.task) {
        info!("Finished solving");

        match t.solution {
            None => {
                warn!("No solution found")
            }
            Some(solution) => {
                commands.insert_resource(Solution { s: solution, i: 0 });
            }
        }

        commands.remove_resource::<SolutionTask>();
        commands.remove_resource::<ProgressStats>();
    }
}

#[derive(Resource)]
struct ProgressStats {
    samples: VecDeque<(Instant, usize, usize, usize, usize, usize)>,
}

fn update_solver_progress(
    solution: If<Res<SolutionTask>>,
    mut stats: ResMut<ProgressStats>,
    mut query: Query<&mut Text, With<ProgressText>>,
) {
    let Some(p) = solution.receiver.try_iter().last() else {
        return;
    };

    let now = Instant::now();

    stats.samples.push_back((
        now,
        p.visited,
        p.generated,
        p.expanded,
        p.pruned_dead_square,
        p.frontier,
    ));

    // Keep the last 2 seconds.
    let window = Duration::from_secs(2);

    while stats
        .samples
        .front()
        .is_some_and(|(time, ..)| now.duration_since(*time) > window)
    {
        stats.samples.pop_front();
    }

    let mut text = query.single_mut().unwrap();

    let Some(&(old_time, old_visited, old_generated, old_expanded, old_pruned, old_frontier)) =
        stats.samples.front()
    else {
        return;
    };

    let dt = now.duration_since(old_time).as_secs_f64();

    let rate = |current: usize, old: usize| {
        if dt > 0.0 {
            (current as f64 - old as f64) / dt
        } else {
            0.0
        }
    };

    let visited_rate = rate(p.visited, old_visited);
    let generated_rate = rate(p.generated, old_generated);
    let expanded_rate = rate(p.expanded, old_expanded);
    let pruned_rate = rate(p.pruned_dead_square, old_pruned);
    let frontier_rate = rate(p.frontier, old_frontier);

    text.0 = format!(
        "\
Generated: {} ({:.0}/s)
Visited:   {} ({:.0}/s)
Expanded:  {} ({:.0}/s)
Pruned:    {} ({:.0}/s)
Frontier:  {} ({:.0}/s)",
        p.generated.to_formatted_string(&Locale::de),
        generated_rate,
        p.visited.to_formatted_string(&Locale::de),
        visited_rate,
        p.expanded.to_formatted_string(&Locale::de),
        expanded_rate,
        p.pruned_dead_square.to_formatted_string(&Locale::de),
        pruned_rate,
        p.frontier.to_formatted_string(&Locale::de),
        frontier_rate,
    );
}

fn execute_solution(
    static_lvl: Res<StaticLevel>,
    mut dynamic_lvl: If<ResMut<DynamicLevel>>,
    mut solution: If<ResMut<Solution>>,
    mut commands: Commands,
) {
    if let Some(direction) = solution.s.get(solution.i) {
        let (_prev_move, prev_state) = dynamic_lvl.last().unwrap();

        if let Some(next) = try_move(&static_lvl, prev_state, *direction) {
            dynamic_lvl.0.0.push(next);
            solution.i += 1;
        } else {
            warn!("Solver solution incorrect, can't move player");
            warn!("Discarding solution...");
            commands.remove_resource::<Solution>();
        }

        return;
    }

    commands.remove_resource::<Solution>();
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

    if map.0.walls.contains(&moving_to) {
        return None;
    }

    let mut next_state = state.clone();

    let Some(box_moved) = next_state.boxes.remove(&moving_to) else {
        next_state.player = moving_to;
        return Some((MoveType::Move, next_state));
    };

    let next_over = moving_to.add_dir(direction, map.0.width, map.0.height)?;

    if map.0.walls.contains(&next_over) || next_state.boxes.contains_key(&next_over) {
        return None;
    }

    next_state.player = moving_to;
    next_state.boxes.insert(next_over, box_moved);

    Some((MoveType::Push, next_state))
}

fn update_hud(
    static_lvl: Res<StaticLevel>,
    dynamic_lvl: If<Res<DynamicLevel>>,
    mut query: Query<&mut Text, With<HudText>>,
) {
    let mut text = query.single_mut().unwrap();

    let (moves, pushes) = (*dynamic_lvl)
        .iter()
        .fold((0, 0), |(moves, pushes), i| match i.0 {
            MoveType::Init => (moves, pushes),
            MoveType::Move => (moves + 1, pushes),
            MoveType::Push => (moves, pushes + 1),
        });
    let won = dynamic_lvl
        .last()
        .unwrap()
        .1
        .boxes
        .keys()
        .all(|pos| static_lvl.0.goals.contains(pos));

    text.0 = if won {
        format!("Victory! Moves: {} | Pushes: {}", moves, pushes)
    } else {
        format!("Moves: {} | Pushes: {}", moves, pushes)
    };
}

fn match_input(keyboard: &ButtonInput<KeyCode>) -> Option<Direction> {
    if keyboard.just_pressed(KeyCode::ArrowUp) || keyboard.just_pressed(KeyCode::KeyK) {
        Some(Direction::UP)
    } else if keyboard.just_pressed(KeyCode::ArrowDown) || keyboard.just_pressed(KeyCode::KeyJ) {
        Some(Direction::DOWN)
    } else if keyboard.just_pressed(KeyCode::ArrowLeft) || keyboard.just_pressed(KeyCode::KeyH) {
        Some(Direction::LEFT)
    } else if keyboard.just_pressed(KeyCode::ArrowRight) || keyboard.just_pressed(KeyCode::KeyL) {
        Some(Direction::RIGHT)
    } else {
        None
    }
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
