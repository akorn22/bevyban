pub mod components;
pub mod levels;
pub mod resources;
pub mod solver;
pub mod spawner;

use crate::components::{BoxTile, HudText, Player, ProgressText};
use crate::levels::{LevelPack, SokobanLevelLoader};
use crate::resources::{DynamicLevel, MoveType, Solution, SolutionTask, StaticLevel};
use crate::solver::{brute_force, prime_zobrist_values};
use crate::spawner::{TILE_SIZE, TargetLevel, load_levels, spawn_camera, spawn_hud, spawn_level};
use bevy::camera_controller::pan_camera::PanCameraPlugin;
use bevy::prelude::*;
use bevy::tasks::AsyncComputeTaskPool;
use bevy::tasks::futures::check_ready;
use std::time::Duration;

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
        .insert_resource(Time::<Fixed>::from_duration(Duration::from_millis(250)))
        .insert_resource(StaticLevel::default())
        .insert_resource(TargetLevel {
            level: 0,
            spawned: false,
        })
        .add_systems(
            Startup,
            (spawn_hud, spawn_camera, load_levels, prime_zobrist_values),
        )
        .add_systems(
            Update,
            (
                player_input,
                sync_transforms,
                update_hud,
                spawn_level,
                check_solution,
            ),
        )
        .add_systems(FixedUpdate, (execute_solution, update_solver_progress))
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
            dynamic_lvl.pop();
        }
        return;
    }

    let current_state = dynamic_lvl.last().unwrap();
    let mut lvl_snapshot = current_state.1.clone();

    if keyboard.just_pressed(KeyCode::KeyZ) {
        info!("Solving level");
        let thread_pool = AsyncComputeTaskPool::get();
        let static_lvl = static_lvl.clone();
        let (sender, receiver) = crossbeam::channel::bounded(1);
        let task = thread_pool.spawn(async { brute_force(static_lvl, lvl_snapshot, sender) });
        commands.insert_resource(SolutionTask { task, receiver });
        return;
    }

    let Some(direction) = match_input(&keyboard) else {
        return;
    };

    let target = lvl_snapshot
        .player
        .add_dir(direction, static_lvl.width, static_lvl.height)
        .unwrap();

    if static_lvl.walls.contains(&target) {
        return;
    }

    let mut move_type = MoveType::Move;

    let next = target
        .add_dir(direction, static_lvl.width, static_lvl.height)
        .unwrap();
    if let Some(box_entity) = lvl_snapshot.boxes.remove(&target) {
        if static_lvl.walls.contains(&next) || lvl_snapshot.boxes.get(&next).is_some() {
            lvl_snapshot.boxes.insert(target, box_entity);
            return;
        }
        lvl_snapshot.boxes.insert(next, box_entity);

        move_type = MoveType::Push;
    }

    lvl_snapshot.player = target;
    dynamic_lvl.push((move_type, lvl_snapshot));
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
        grid_to_world(level.player.0, static_lvl.width, static_lvl.height, 2.0);

    for (entity, mut transform) in &mut box_query {
        if let Some((grid_pos, _)) = level.boxes.iter().find(|(_, e)| **e == entity) {
            transform.translation =
                grid_to_world(grid_pos.0, static_lvl.width, static_lvl.height, 1.0);
        }
    }
}

fn check_solution(mut solution: If<ResMut<SolutionTask>>, mut commands: Commands) {
    if let Some(t) = check_ready(&mut solution.task) {
        info!("Finished solving");

        match t {
            None => {
                warn!("No solution found")
            }
            Some(solution) => {
                commands.insert_resource(Solution { s: solution, i: 0 });
            }
        }

        commands.remove_resource::<SolutionTask>();
    }
}

fn update_solver_progress(
    solution: If<Res<SolutionTask>>,
    mut query: Query<&mut Text, With<ProgressText>>,
) {
    let mut text = query.single_mut().unwrap();
    for p in solution.receiver.try_iter() {
        text.0 = format!("Visited: {} | Frontier: {}", p.visited, p.frontier,);
    }
}

fn execute_solution(
    static_lvl: Res<StaticLevel>,
    mut dynamic_lvl: If<ResMut<DynamicLevel>>,
    mut solution: If<ResMut<Solution>>,
    mut commands: Commands,
) {
    if let Some(direction) = solution.s.get(solution.i) {
        let current_state = dynamic_lvl.last().unwrap();
        let mut lvl_snapshot = current_state.1.clone();

        let target = lvl_snapshot
            .player
            .add_dir(*direction, static_lvl.width, static_lvl.height)
            .unwrap();

        if static_lvl.walls.contains(&target) {
            return;
        }

        let mut move_type = MoveType::Move;

        let next = target
            .add_dir(*direction, static_lvl.width, static_lvl.height)
            .unwrap();
        if let Some(box_entity) = lvl_snapshot.boxes.remove(&target) {
            if static_lvl.walls.contains(&next) || lvl_snapshot.boxes.get(&next).is_some() {
                lvl_snapshot.boxes.insert(target, box_entity);
                return;
            }
            lvl_snapshot.boxes.insert(next, box_entity);

            move_type = MoveType::Push;
        }

        lvl_snapshot.player = target;
        dynamic_lvl.push((move_type, lvl_snapshot));

        solution.i += 1;
        return;
    }

    commands.remove_resource::<Solution>();
}

fn update_hud(
    static_lvl: Res<StaticLevel>,
    dynamic_lvl: If<Res<DynamicLevel>>,
    mut query: Query<&mut Text, With<HudText>>,
) {
    let mut text = query.single_mut().unwrap();

    let (moves, pushes) = dynamic_lvl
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
        .all(|pos| static_lvl.goals.contains(pos));

    text.0 = if won {
        format!("Victory! Moves: {} | Pushes: {}", moves, pushes)
    } else {
        format!("Moves: {} | Pushes: {}", moves, pushes)
    };
}

fn match_input(keyboard: &ButtonInput<KeyCode>) -> Option<IVec2> {
    if keyboard.just_pressed(KeyCode::ArrowUp) || keyboard.just_pressed(KeyCode::KeyK) {
        Some((0, -1).into())
    } else if keyboard.just_pressed(KeyCode::ArrowDown) || keyboard.just_pressed(KeyCode::KeyJ) {
        Some((0, 1).into())
    } else if keyboard.just_pressed(KeyCode::ArrowLeft) || keyboard.just_pressed(KeyCode::KeyH) {
        Some((-1, 0).into())
    } else if keyboard.just_pressed(KeyCode::ArrowRight) || keyboard.just_pressed(KeyCode::KeyL) {
        Some((1, 0).into())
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
