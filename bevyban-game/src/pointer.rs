//! Mouse input on the board: a click on a free cell walks the player there.

use crate::mode::{Mode, Replay};
use crate::play_steps;
use crate::resources::{DynamicLevel, ReplayKind, ReplaySpeed, ReplaySteps, Solution, StaticLevel};
use crate::spawner::TILE_SIZE;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevyban_core::Pos;
use bevyban_solver::pathing::player_path;

/// The cell at `world`, a point in the level's coordinates, which centers
/// the board on the origin. The inverse of `grid_to_world`.
pub fn world_to_grid(world: Vec2, width: usize, height: usize) -> Option<Pos> {
    let x = (world.x + width as f32 * TILE_SIZE / 2.0) / TILE_SIZE;
    let y = (height as f32 * TILE_SIZE / 2.0 - world.y) / TILE_SIZE;
    if x < 0.0 || y < 0.0 || x >= width as f32 || y >= height as f32 {
        return None;
    }
    Some(Pos(y as usize * width + x as usize))
}

/// A left click on a free cell walks the player there, played back as one
/// move. A click while such a move plays finishes it first; solver replays
/// ignore clicks.
#[allow(clippy::too_many_arguments)]
pub fn click_to_walk(
    mouse: Res<ButtonInput<MouseButton>>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera2d>>,
    static_lvl: If<Res<StaticLevel>>,
    mut dynamic_lvl: If<ResMut<DynamicLevel>>,
    playing: Option<ResMut<Solution>>,
    speed: Res<ReplaySpeed>,
    mut mode: ResMut<NextState<Mode>>,
    mut replay: ResMut<NextState<Replay>>,
    mut commands: Commands,
) {
    if !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    let (Ok(window), Ok((camera, camera_transform))) = (window.single(), camera.single()) else {
        return;
    };
    let Some(cell) = window
        .cursor_position()
        .and_then(|cursor| camera.viewport_to_world_2d(camera_transform, cursor).ok())
        .and_then(|world| world_to_grid(world, static_lvl.width, static_lvl.height))
    else {
        return;
    };

    let replaying = playing.is_some();
    if let Some(mut current) = playing {
        if current.kind != ReplayKind::Move {
            return;
        }
        let rest = current.s.len() - current.i;
        play_steps(
            rest,
            ReplaySteps::All,
            &mut current,
            &static_lvl,
            &mut dynamic_lvl,
        );
    }

    let state = dynamic_lvl.current().to_move_state(&static_lvl);
    match player_path(&static_lvl, &state.boxes, state.player, cell) {
        Some(path) if !path.is_empty() => {
            commands.insert_resource(Solution::new(path, ReplayKind::Move, &speed));
            // Not `set`: leaving `Replaying` would remove the new move.
            mode.set_if_different(Mode::Replaying);
            if replaying {
                replay.set_if_different(Replay::Running);
            }
        }
        _ if replaying => mode.set(Mode::Playing),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::world_to_grid;
    use crate::grid_to_world;
    use bevy::math::Vec2;
    use bevyban_core::Pos;

    #[test]
    fn tile_centers_map_back_to_their_cells() {
        let (width, height) = (5, 3);
        for cell in 0..width * height {
            let center = grid_to_world(cell, width, height, 0.0).truncate();
            assert_eq!(world_to_grid(center, width, height), Some(Pos(cell)));
        }
    }

    #[test]
    fn points_off_the_board_are_no_cell() {
        let (width, height) = (5, 3);
        let top_left = grid_to_world(0, width, height, 0.0).truncate();
        let half = super::TILE_SIZE / 2.0;
        assert_eq!(
            world_to_grid(top_left + Vec2::new(-half - 0.1, 0.0), width, height),
            None
        );
        assert_eq!(
            world_to_grid(top_left + Vec2::new(0.0, half + 0.1), width, height),
            None
        );
        assert_eq!(
            world_to_grid(top_left + Vec2::new(-half + 0.1, half - 0.1), width, height),
            Some(Pos(0))
        );
    }
}
