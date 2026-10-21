//! Picking a box to push: by mouse, see `mouse`, or by typing labels, see
//! `labels`. A picked box shows where it can go, and direction keys nudge
//! it one cell at a time.

pub mod labels;
pub mod mouse;

use crate::board::{Grid, TILE_SIZE, Z_BOX, Z_GOAL};
use crate::hud::camera::{TilePixels, fit_camera};
use crate::keymap::{Keys, LabelsKey, PickedKey};
use crate::level::{History, LevelRoot, StaticLevel};
use crate::look::palette::PICK_COLOR;
use crate::look::shapes::{PICK_DOT_INSET, PICK_OUTLINE_INSET, Shape};
use crate::mode::{Mode, Pick};
use crate::replay::{Playback, ReplayKind, ReplaySpeed, play_back, replay_input};
use bevy::prelude::*;
use bevyban_core::pathing::BoxPaths;
use bevyban_core::{Direction, MoveState, Pos};
use labels::{
    Labels, hide_labels, label_boxes, label_targets, remove_labels, show_labels, start_hints,
    type_label,
};
use mouse::{Drag, click_board, show_drop_target};

pub struct PickPlugin;

impl Plugin for PickPlugin {
    fn build(&self, app: &mut App) {
        app.add_sub_state::<Pick>()
            .add_systems(OnExit(Pick::Box), (end_pick, remove_labels))
            .add_systems(OnEnter(Pick::Boxes), label_boxes)
            .add_systems(OnExit(Pick::Boxes), remove_labels)
            .add_systems(
                Update,
                (
                    start_hints
                        .run_if(in_state(Mode::Playing).and_then(not(resource_exists::<Labels>))),
                    // After the systems that end a replay, so a click that
                    // starts a new move wins over their switch back to playing.
                    click_board
                        .after(play_back)
                        .after(replay_input)
                        .run_if(in_state(Mode::Playing).or_else(in_state(Mode::Replaying))),
                    (drop_pick, nudge_pick).run_if(in_state(Pick::Box)),
                    show_pick.run_if(resource_exists_and_changed::<PickedBox>),
                    show_drop_target
                        .after(show_pick)
                        .run_if(resource_exists::<Drag>.and_then(resource_exists::<PickedBox>)),
                ),
            )
            // Pushing by keyboard, see `labels`.
            .add_systems(
                Update,
                (
                    label_targets
                        .before(type_label)
                        .run_if(resource_exists_and_changed::<PickedBox>),
                    type_label.run_if(in_state(Mode::Playing).and_then(resource_exists::<Labels>)),
                    // A new level brings a new root, which the old labels
                    // went with.
                    show_labels.after(fit_camera).run_if(
                        resource_exists::<Labels>.and_then(
                            resource_changed::<Labels>
                                .or_else(resource_changed::<TilePixels>)
                                .or_else(resource_changed::<UiScale>)
                                .or_else(any_match_filter::<Added<LevelRoot>>),
                        ),
                    ),
                    hide_labels.run_if(resource_removed::<Labels>),
                ),
            );
    }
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
    /// With a label: type a target's label, see `labels`.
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

/// Esc or a right click puts the picked box down, and so does any change to
/// the level, which makes its paths stale. Esc after picking by label goes
/// back to the box labels instead.
pub fn drop_pick(
    picked_keys: Keys<PickedKey>,
    label_keys: Keys<LabelsKey>,
    mouse: Res<ButtonInput<MouseButton>>,
    static_lvl: Res<StaticLevel>,
    history: Res<History>,
    picked: Res<PickedBox>,
    mut pick: ResMut<NextState<Pick>>,
) {
    let stale =
        || history.is_changed() && history.current().to_move_state(&static_lvl) != picked.state;
    let by_keyboard = picked.with == PickedWith::Keyboard;
    if by_keyboard && label_keys.just(LabelsKey::Back) {
        pick.set(Pick::Boxes);
    } else if (!by_keyboard && picked_keys.just(PickedKey::Drop))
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
    let grid = Grid::of(&static_lvl);
    let mark = |cell: Pos, z: f32, inset| {
        (
            PickMark,
            Sprite::from_color(PICK_COLOR, Vec2::splat(TILE_SIZE)),
            Shape::Square(inset),
            Transform::from_translation(grid.at(cell, z)),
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

/// The moves that push the picked box one cell in `direction`, and the cell,
/// if a single push gets it there.
fn nudge(
    level: &StaticLevel,
    picked: &PickedBox,
    direction: Direction,
) -> Option<(Vec<Direction>, Pos)> {
    let to = level
        .neighbour(picked.at, direction)
        .filter(|&to| matches!(picked.paths.cost(to), Some((1, _))))?;
    let path = picked.paths.path_to(level, to)?;
    Some((path, to))
}

/// The nudge keys push the picked box one cell, if a single push gets it
/// there; the player walks around it as needed. The box stays picked.
#[allow(clippy::too_many_arguments)]
pub fn nudge_pick(
    picked_keys: Keys<PickedKey>,
    label_keys: Keys<LabelsKey>,
    static_lvl: Res<StaticLevel>,
    picked: Res<PickedBox>,
    labels: Option<Res<Labels>>,
    speed: Res<ReplaySpeed>,
    mut mode: ResMut<NextState<Mode>>,
    mut commands: Commands,
) {
    // While labels are shown, letters type them.
    let direction = if labels.is_some() {
        label_keys.pressed().find_map(|action| match action {
            LabelsKey::Nudge(direction) => Some(direction),
            _ => None,
        })
    } else {
        picked_keys.pressed().find_map(|action| match action {
            PickedKey::Nudge(direction) => Some(direction),
            PickedKey::Drop => None,
        })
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

#[cfg(test)]
mod tests {
    use super::nudge;
    use super::{PickedBox, PickedWith};
    use crate::level::StaticLevel;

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
            .to_level();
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
