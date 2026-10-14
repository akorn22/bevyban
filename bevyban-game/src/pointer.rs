//! Mouse input on the board: a click on a free cell walks the player there,
//! a click on a box picks it and marks the cells it can be pushed to, and a
//! click on one of those pushes it there. A box can also be dragged onto
//! one of them.

use crate::components::LevelRoot;
use crate::look::Shape;
use crate::look::{FLOOR_INSET, PICK_COLOR, PICK_DOT_INSET, PICK_OUTLINE_INSET, PICK_TARGET_COLOR};
use crate::mode::{Mode, Pick, Replay};
use crate::resources::{
    AfterMove, DynamicLevel, PickedBox, PickedWith, ReplayKind, ReplaySpeed, ReplaySteps, Solution,
    StaticLevel,
};
use crate::spawner::{TILE_SIZE, Z_BOX, Z_GOAL};
use crate::{grid_to_world, play_steps};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevyban_core::{Direction, MoveState, Pos};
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

/// A box held under the left button, which the release drops somewhere.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Drag {
    from: Pos,
    /// Whether the box was picked before the press, so that releasing it on
    /// its cell puts it down, as clicking a picked box does.
    was_picked: bool,
}

/// The picked box, if its paths are still valid in `state`.
fn valid<'a>(picked: Option<&'a PickedBox>, state: &MoveState) -> Option<&'a PickedBox> {
    picked.filter(|picked| picked.state == *state)
}

/// Pressing the left button on `cell`: on a box it picks it and starts
/// dragging it, anywhere else it's a click.
fn press(
    level: &StaticLevel,
    state: &MoveState,
    picked: Option<&PickedBox>,
    cell: Pos,
) -> (Click, Option<Drag>) {
    if !state.boxes.contains(cell.0) {
        return (click(level, state, picked, cell), None);
    }
    let was_picked = valid(picked, state).is_some_and(|picked| picked.at == cell);
    let action = if was_picked {
        Click::Nothing
    } else {
        Click::Pick(cell)
    };
    (
        action,
        Some(Drag {
            from: cell,
            was_picked,
        }),
    )
}

/// Releasing a dragged box on `cell`, `None` off the board: a cell it can go
/// to pushes it there, its own cell leaves it as a click would, and anything
/// else puts it down.
fn release(
    level: &StaticLevel,
    state: &MoveState,
    picked: Option<&PickedBox>,
    drag: Drag,
    cell: Option<Pos>,
) -> Click {
    // The pick ended or changed while dragging, or isn't in place yet
    // because the press was this frame.
    let Some(picked) = valid(picked, state).filter(|picked| picked.at == drag.from) else {
        return Click::Nothing;
    };
    match cell {
        Some(cell) if cell == drag.from && drag.was_picked => Click::Unpick,
        Some(cell) if cell == drag.from => Click::Nothing,
        Some(cell) => picked
            .paths
            .path_to(level, cell)
            .map_or(Click::Unpick, Click::Play),
        None => Click::Unpick,
    }
}

/// Where the mouse cursor points on the board.
#[derive(SystemParam)]
pub struct Cursor<'w, 's> {
    window: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    camera: Query<'w, 's, (&'static Camera, &'static GlobalTransform), With<Camera2d>>,
}

impl Cursor<'_, '_> {
    /// The window and the board's camera, once both exist.
    pub fn parts(&self) -> Option<(&Window, &Camera, &GlobalTransform)> {
        let (Ok(window), Ok((camera, camera_transform))) =
            (self.window.single(), self.camera.single())
        else {
            return None;
        };
        Some((window, camera, camera_transform))
    }

    /// The cell of `level` under the cursor, if any.
    fn cell(&self, level: &StaticLevel) -> Option<Pos> {
        let (window, camera, camera_transform) = self.parts()?;
        window
            .cursor_position()
            .and_then(|cursor| camera.viewport_to_world_2d(camera_transform, cursor).ok())
            .and_then(|world| world_to_grid(world, level.width, level.height))
    }
}

/// What carrying out a `Click` changes.
#[derive(SystemParam)]
pub struct ClickEffects<'w, 's> {
    speed: Res<'w, ReplaySpeed>,
    mode: ResMut<'w, NextState<Mode>>,
    replay: ResMut<'w, NextState<Replay>>,
    pick: ResMut<'w, NextState<Pick>>,
    commands: Commands<'w, 's>,
}

impl ClickEffects<'_, '_> {
    /// Carries out `click` in `state`, `replaying` if a move was playing.
    fn apply(&mut self, click: Click, level: &StaticLevel, state: MoveState, replaying: bool) {
        // `set_if_different` rather than `set` where the state may stay the
        // same: leaving and entering it again would remove the resource just
        // inserted.
        match click {
            Click::Play(path) => {
                let kind = ReplayKind::Move {
                    then: AfterMove::Nothing,
                };
                self.commands
                    .insert_resource(Solution::new(path, kind, &self.speed));
                self.mode.set_if_different(Mode::Replaying);
                if replaying {
                    self.replay.set_if_different(Replay::Running);
                }
            }
            Click::Pick(at) => {
                self.commands
                    .insert_resource(PickedBox::new(level, state, at, PickedWith::Mouse));
                self.mode.set_if_different(Mode::Playing);
                self.pick.set_if_different(Pick::Box);
            }
            Click::Unpick => self.pick.set(Pick::Nothing),
            Click::Nothing if replaying => self.mode.set(Mode::Playing),
            Click::Nothing => {}
        }
    }
}

/// The left button on the board: presses, see `press`, and releases after
/// dragging a box, see `release`. A press while a move plays finishes it
/// first; solver replays ignore the mouse.
#[allow(clippy::too_many_arguments)]
pub fn click_board(
    mouse: Res<ButtonInput<MouseButton>>,
    cursor: Cursor,
    static_lvl: If<Res<StaticLevel>>,
    mut dynamic_lvl: If<ResMut<DynamicLevel>>,
    playing: Option<ResMut<Solution>>,
    picked: Option<Res<PickedBox>>,
    dragging: Option<Res<Drag>>,
    drop_marks: Query<Entity, With<DropMark>>,
    mut effects: ClickEffects,
) {
    let pressed = mouse.just_pressed(MouseButton::Left);
    let released = mouse.just_released(MouseButton::Left);
    if !pressed && !released {
        return;
    }
    let cell = cursor.cell(&static_lvl);
    let mut drag = dragging.as_deref().copied();

    let replaying = playing.is_some();
    if let Some(mut current) = playing {
        let ReplayKind::Move { then } = &mut current.kind else {
            return;
        };
        if pressed && cell.is_some() {
            // The press decides what comes next, not the move it cuts short.
            *then = AfterMove::Nothing;
            let rest = current.s.len() - current.i;
            play_steps(
                rest,
                ReplaySteps::All,
                &mut current,
                &static_lvl,
                &mut dynamic_lvl,
            );
        }
    }
    let state = dynamic_lvl.current().to_move_state(&static_lvl);

    if pressed {
        drag = None;
        if let Some(cell) = cell {
            let (click, pressed_drag) = press(&static_lvl, &state, picked.as_deref(), cell);
            effects.apply(click, &static_lvl, state.clone(), replaying);
            drag = pressed_drag;
        }
        match drag {
            Some(drag) if !released => effects.commands.insert_resource(drag),
            // Also drops a drag whose release was missed in another mode.
            _ => effects.commands.remove_resource::<Drag>(),
        }
    }

    if released && let Some(drag) = drag {
        let click = release(&static_lvl, &state, picked.as_deref(), drag, cell);
        effects.apply(click, &static_lvl, state, replaying);
        effects.commands.remove_resource::<Drag>();
        for mark in &drop_marks {
            effects.commands.entity(mark).despawn();
        }
    }
}

/// Esc or a right click puts the picked box down, and so does any change to
/// the level, which makes its paths stale. Esc after picking by label goes
/// back to the box labels instead.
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
    if keyboard.just_pressed(KeyCode::Escape) && picked.with == PickedWith::Keyboard {
        pick.set(Pick::Boxes);
    } else if keyboard.just_pressed(KeyCode::Escape)
        || mouse.just_pressed(MouseButton::Right)
        || stale()
    {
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

/// The cell a dragged box would be dropped on, also a `PickMark`.
#[derive(Component)]
pub struct DropMark;

/// Fills the cell under the cursor while dragging, if the box can go there.
pub fn show_drop_target(
    cursor: Cursor,
    static_lvl: Res<StaticLevel>,
    drag: Res<Drag>,
    picked: Res<PickedBox>,
    mut marks: Query<(&mut Transform, &mut Visibility), With<DropMark>>,
    root: Query<Entity, With<LevelRoot>>,
    mut commands: Commands,
) {
    let (width, height) = (static_lvl.width, static_lvl.height);
    let target = cursor.cell(&static_lvl).filter(|&cell| {
        cell != drag.from && picked.at == drag.from && picked.paths.reachable(cell)
    });
    let Some(target) = target else {
        for (_, mut visibility) in &mut marks {
            visibility.set_if_neq(Visibility::Hidden);
        }
        return;
    };
    let at = grid_to_world(target.0, width, height, Z_GOAL + 0.2);

    if let Ok((mut transform, mut visibility)) = marks.single_mut() {
        if transform.translation != at {
            transform.translation = at;
        }
        visibility.set_if_neq(Visibility::Inherited);
    } else if let Ok(root) = root.single() {
        commands.entity(root).with_child((
            PickMark,
            DropMark,
            Sprite::from_color(PICK_TARGET_COLOR, Vec2::splat(TILE_SIZE)),
            Shape::Square(FLOOR_INSET),
            Transform::from_translation(at),
        ));
    }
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
    use super::{Click, Drag, click, press, release, world_to_grid};
    use crate::grid_to_world;
    use crate::resources::{PickedBox, PickedWith, StaticLevel};
    use bevy::math::Vec2;
    use bevyban_core::{Direction, MoveState, Pos, parse_sok};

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
        PickedBox::new(level, state.clone(), at, PickedWith::Mouse)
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
    fn pressing_a_box_picks_it_and_starts_a_drag() {
        let (level, state) = room();
        let drag = |was_picked| {
            Some(Drag {
                from: Pos(10),
                was_picked,
            })
        };
        assert_eq!(
            press(&level, &state, None, Pos(10)),
            (Click::Pick(Pos(10)), drag(false))
        );
        let picked = picked(&level, &state, Pos(10));
        assert_eq!(
            press(&level, &state, Some(&picked), Pos(10)),
            (Click::Nothing, drag(true))
        );
        // Not a box: a click.
        assert_eq!(
            press(&level, &state, Some(&picked), Pos(11)),
            (click(&level, &state, Some(&picked), Pos(11)), None)
        );
    }

    #[test]
    fn releasing_a_dragged_box_pushes_or_puts_it_down() {
        let (level, state) = room();
        let picked = picked(&level, &state, Pos(10));
        let drag = |was_picked| Drag {
            from: Pos(10),
            was_picked,
        };
        let release_on =
            |was_picked, cell| release(&level, &state, Some(&picked), drag(was_picked), cell);
        assert_eq!(
            release_on(false, Some(Pos(11))),
            Click::Play(vec![Direction::Right, Direction::Right])
        );
        // On its own cell: a click, which picks a box or puts it down.
        assert_eq!(release_on(false, Some(Pos(10))), Click::Nothing);
        assert_eq!(release_on(true, Some(Pos(10))), Click::Unpick);
        // Somewhere it can't go, or off the board.
        assert_eq!(release_on(false, Some(Pos(22))), Click::Unpick);
        assert_eq!(release_on(false, None), Click::Unpick);
        // The press was this frame, so the pick isn't in place yet.
        assert_eq!(
            release(&level, &state, None, drag(false), Some(Pos(11))),
            Click::Nothing
        );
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
