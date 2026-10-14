//! Mouse input on the board: a click on a free cell walks the player there,
//! a click on a box picks it and marks the cells it can be pushed to, and a
//! click on one of those pushes it there.

use crate::components::LevelRoot;
use crate::look::Shape;
use crate::look::{PICK_COLOR, PICK_DOT_INSET, PICK_OUTLINE_INSET};
use crate::mode::{Mode, Pick, Replay};
use crate::resources::{
    DynamicLevel, PickedBox, ReplayKind, ReplaySpeed, ReplaySteps, Solution, StaticLevel,
};
use crate::spawner::{TILE_SIZE, Z_BOX, Z_GOAL};
use crate::{grid_to_world, play_steps};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevyban_core::{Direction, MoveState, Pos};
use bevyban_solver::pathing::{BoxPaths, player_path};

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

/// What a click on a cell does.
#[derive(Debug, PartialEq)]
enum Click {
    /// Walk, or push the picked box, as one move.
    Play(Vec<Direction>),
    /// Pick the box on the cell.
    Pick(Pos),
    /// Put the picked box back down.
    Unpick,
    Nothing,
}

/// A click on `cell` in `state`, with `picked` the picked box if any: a cell
/// the picked box can go to pushes it there, another box is picked instead,
/// and anything else puts it down. Without a picked box, a box is picked and
/// a free cell walked to.
fn click(level: &StaticLevel, state: &MoveState, picked: Option<&PickedBox>, cell: Pos) -> Click {
    let on_box = state.boxes.contains(cell.0);
    if let Some(picked) = picked.filter(|picked| picked.state == *state) {
        if cell == picked.at {
            Click::Unpick
        } else if let Some(path) = picked.paths.path_to(level, cell) {
            Click::Play(path)
        } else if on_box {
            Click::Pick(cell)
        } else {
            Click::Unpick
        }
    } else if on_box {
        Click::Pick(cell)
    } else {
        match player_path(level, &state.boxes, state.player, cell) {
            Some(path) if !path.is_empty() => Click::Play(path),
            _ => Click::Nothing,
        }
    }
}

/// Left clicks on the board, see `click`. A click while a move plays
/// finishes it first; solver replays ignore clicks.
#[allow(clippy::too_many_arguments)]
pub fn click_board(
    mouse: Res<ButtonInput<MouseButton>>,
    window: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<Camera2d>>,
    static_lvl: If<Res<StaticLevel>>,
    mut dynamic_lvl: If<ResMut<DynamicLevel>>,
    playing: Option<ResMut<Solution>>,
    picked: Option<Res<PickedBox>>,
    speed: Res<ReplaySpeed>,
    mut mode: ResMut<NextState<Mode>>,
    mut replay: ResMut<NextState<Replay>>,
    mut pick: ResMut<NextState<Pick>>,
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
    // `set_if_different` rather than `set` where the state may stay the same:
    // leaving and entering it again would remove the resource just inserted.
    match click(&static_lvl, &state, picked.as_deref(), cell) {
        Click::Play(path) => {
            commands.insert_resource(Solution::new(path, ReplayKind::Move, &speed));
            mode.set_if_different(Mode::Replaying);
            if replaying {
                replay.set_if_different(Replay::Running);
            }
        }
        Click::Pick(at) => {
            commands.insert_resource(PickedBox {
                at,
                paths: BoxPaths::new(&static_lvl, &state.boxes, state.player, at),
                state,
            });
            mode.set_if_different(Mode::Playing);
            pick.set_if_different(Pick::Box);
        }
        Click::Unpick => pick.set(Pick::Nothing),
        Click::Nothing if replaying => mode.set(Mode::Playing),
        Click::Nothing => {}
    }
}

/// Esc or a right click puts the picked box down, and so does any change to
/// the level, which makes its paths stale.
pub fn drop_pick(
    keyboard: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    static_lvl: Res<StaticLevel>,
    dynamic_lvl: Res<DynamicLevel>,
    picked: Res<PickedBox>,
    mut pick: ResMut<NextState<Pick>>,
) {
    let stale = || {
        dynamic_lvl.is_changed() && dynamic_lvl.current().to_move_state(&static_lvl) != picked.state
    };
    if keyboard.just_pressed(KeyCode::Escape) || mouse.just_pressed(MouseButton::Right) || stale() {
        pick.set(Pick::Nothing);
    }
}

/// Marks on the board for the picked box: an outline around it and a dot on
/// every cell it can be pushed to.
#[derive(Component)]
pub struct PickMark;

/// Redraws the marks when another box is picked.
pub fn show_pick(
    static_lvl: Res<StaticLevel>,
    picked: Res<PickedBox>,
    marks: Query<Entity, With<PickMark>>,
    root: Query<Entity, With<LevelRoot>>,
    mut commands: Commands,
) {
    for mark in &marks {
        commands.entity(mark).despawn();
    }
    let Ok(root) = root.single() else {
        return;
    };
    let (width, height) = (static_lvl.width, static_lvl.height);
    let mark = |cell: Pos, z: f32, inset| {
        (
            PickMark,
            Sprite::from_color(PICK_COLOR, Vec2::splat(TILE_SIZE)),
            Shape::Square(inset),
            Transform::from_translation(grid_to_world(cell.0, width, height, z)),
        )
    };
    commands.entity(root).with_children(|board| {
        // Behind the crate, which covers all but a ring.
        board.spawn(mark(picked.at, Z_BOX - 0.1, PICK_OUTLINE_INSET));
        for cell in picked.paths.targets().filter(|&cell| cell != picked.at) {
            board.spawn(mark(cell, Z_GOAL + 0.1, PICK_DOT_INSET));
        }
    });
}

/// Removes the picked box and its marks.
pub fn end_pick(marks: Query<Entity, With<PickMark>>, mut commands: Commands) {
    for mark in &marks {
        commands.entity(mark).despawn();
    }
    commands.remove_resource::<PickedBox>();
}

#[cfg(test)]
mod tests {
    use super::{Click, click, world_to_grid};
    use crate::grid_to_world;
    use crate::resources::{PickedBox, StaticLevel};
    use bevy::math::Vec2;
    use bevyban_core::{Direction, MoveState, Pos, parse_sok};
    use bevyban_solver::pathing::BoxPaths;

    /// Two boxes in a room, the player at the left.
    fn room() -> (StaticLevel, MoveState) {
        let (level, state) = parse_sok(
            "\
#######
#@ $  #
#  $ .#
#    .#
#######
",
        )
        .unwrap()[0]
            .to_solver_level();
        (StaticLevel(level), state)
    }

    fn picked(level: &StaticLevel, state: &MoveState, at: Pos) -> PickedBox {
        PickedBox {
            at,
            paths: BoxPaths::new(level, &state.boxes, state.player, at),
            state: state.clone(),
        }
    }

    #[test]
    fn clicks_without_a_pick_walk_or_pick() {
        let (level, state) = room();
        assert_eq!(
            click(&level, &state, None, Pos(9)),
            Click::Play(vec![Direction::Right])
        );
        assert_eq!(click(&level, &state, None, Pos(10)), Click::Pick(Pos(10)));
        // A wall.
        assert_eq!(click(&level, &state, None, Pos(0)), Click::Nothing);
    }

    #[test]
    fn clicks_with_a_pick_push_switch_or_drop() {
        let (level, state) = room();
        let picked = picked(&level, &state, Pos(10));
        // Push the upper box one cell right.
        assert_eq!(
            click(&level, &state, Some(&picked), Pos(11)),
            Click::Play(vec![Direction::Right, Direction::Right])
        );
        assert_eq!(
            click(&level, &state, Some(&picked), Pos(17)),
            Click::Pick(Pos(17))
        );
        assert_eq!(click(&level, &state, Some(&picked), Pos(10)), Click::Unpick);
        // The upper box can't leave its row.
        assert_eq!(click(&level, &state, Some(&picked), Pos(22)), Click::Unpick);
    }

    #[test]
    fn a_stale_pick_is_ignored() {
        let (level, state) = room();
        let picked = picked(&level, &state, Pos(10));
        let mut moved = state.clone();
        moved.player = Pos(9);
        assert_eq!(
            click(&level, &moved, Some(&picked), Pos(11)),
            // Walks around the box instead of pushing it.
            Click::Play(vec![
                Direction::Down,
                Direction::Down,
                Direction::Right,
                Direction::Right,
                Direction::Up,
                Direction::Up
            ])
        );
        assert_eq!(
            click(&level, &moved, Some(&picked), Pos(15)),
            Click::Play(vec![Direction::Down, Direction::Left])
        );
    }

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
