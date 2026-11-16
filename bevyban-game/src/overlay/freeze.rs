//! Frozen boxes: boxes that can never move again. Deadlocked ones are
//! ringed in red, linked and badged; settled ones, on goals, ringed in green.

use super::panel::Status;
use super::{Drawn, Layer, Layers, PositionAnalysis};
use crate::board::{Grid, TILE_SIZE, Z_BOX, Z_WALL};
use crate::level::{LevelRoot, StaticLevel};
use crate::look::palette::{FREEZE_COLOR, LABEL_COLOR, SETTLED_COLOR};
use crate::look::shapes::{FREEZE_RING_INSET, Shape, Toward};
use bevy::prelude::*;
use bevyban_core::Pos;

/// Marks a frozen box, or the link between two, on the board.
#[derive(Component)]
pub(super) struct FreezeMark;

/// The round "!" badge on a group of frozen boxes.
#[derive(Resource)]
pub struct Badge {
    circle: Handle<Mesh>,
    color: Handle<ColorMaterial>,
    /// The "!": a bar and a dot.
    bar: Handle<Mesh>,
    dot: Handle<Mesh>,
    glyph: Handle<ColorMaterial>,
}

pub(super) fn setup_badge(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut commands: Commands,
) {
    commands.insert_resource(Badge {
        circle: meshes.add(Circle::new(0.17 * TILE_SIZE)),
        color: materials.add(FREEZE_COLOR),
        bar: meshes.add(Rectangle::new(0.05 * TILE_SIZE, 0.15 * TILE_SIZE)),
        dot: meshes.add(Rectangle::new(0.05 * TILE_SIZE, 0.05 * TILE_SIZE)),
        glyph: materials.add(LABEL_COLOR),
    });
}

/// The level's root, and the frozen and settled boxes that are drawn.
type Drawing = (Option<Entity>, Vec<Pos>, Vec<Pos>);

/// Rings the frozen boxes, links neighbouring ones and puts a badge on the
/// last box of each group. Rings settled boxes in green.
pub(super) fn show_frozen_boxes(
    layers: Res<Layers>,
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    badge: Res<Badge>,
    root: Query<Entity, With<LevelRoot>>,
    mut drawn: Local<Drawn<Drawing>>,
    mut commands: Commands,
) {
    let (frozen, settled) = if layers.is_on(Layer::FrozenBoxes) {
        (position.frozen.clone(), position.settled.clone())
    } else {
        (Vec::new(), Vec::new())
    };
    if !drawn.update((root.single().ok(), frozen.clone(), settled.clone())) {
        return;
    }
    commands.despawn_all::<With<FreezeMark>>();
    let Ok(root) = root.single() else {
        return;
    };
    let grid = Grid::of(&static_lvl);
    let at = |cell: Pos, z: f32| Transform::from_translation(grid.at(cell, z));
    commands.entity(root).with_children(|board| {
        for &cell in &settled {
            // Behind the crate, like a frozen box's.
            board.spawn((
                FreezeMark,
                Sprite::from_color(SETTLED_COLOR, Vec2::splat(TILE_SIZE)),
                Shape::Square(FREEZE_RING_INSET),
                at(cell, Z_BOX - 0.15),
            ));
        }
        for &cell in &frozen {
            // Behind the crate, which covers all but a ring.
            board.spawn((
                FreezeMark,
                Sprite::from_color(FREEZE_COLOR, Vec2::splat(TILE_SIZE)),
                Shape::Square(FREEZE_RING_INSET),
                at(cell, Z_BOX - 0.15),
            ));
            for (toward, next) in [
                (Toward::Right, cell.0 + 1),
                (Toward::Down, cell.0 + grid.width),
            ] {
                let wraps = toward == Toward::Right && next % grid.width == 0;
                if !wraps && frozen.contains(&Pos(next)) {
                    board
                        .spawn((FreezeMark, at(cell, Z_BOX - 0.15), Visibility::default()))
                        .with_child((
                            Sprite::from_color(FREEZE_COLOR, Vec2::splat(TILE_SIZE)),
                            Shape::Link(toward),
                            Transform::default(),
                        ));
                }
            }
        }
        for last in group_ends(&frozen, grid.width) {
            let corner = Vec3::new(0.38 * TILE_SIZE, 0.38 * TILE_SIZE, 0.0);
            board
                .spawn((
                    FreezeMark,
                    Mesh2d(badge.circle.clone()),
                    MeshMaterial2d(badge.color.clone()),
                    // Above walls, so it shows next to them too.
                    Transform::from_translation(grid.at(last, Z_WALL + 0.5) + corner),
                ))
                .with_children(|badge_node| {
                    badge_node.spawn((
                        Mesh2d(badge.bar.clone()),
                        MeshMaterial2d(badge.glyph.clone()),
                        Transform::from_xyz(0.0, 0.035 * TILE_SIZE, 0.01),
                    ));
                    badge_node.spawn((
                        Mesh2d(badge.dot.clone()),
                        MeshMaterial2d(badge.glyph.clone()),
                        Transform::from_xyz(0.0, -0.085 * TILE_SIZE, 0.01),
                    ));
                });
        }
    });
}

/// The last box, in cell order, of each group of neighbouring `boxes`.
fn group_ends(boxes: &[Pos], width: usize) -> Vec<Pos> {
    let neighbours = |a: Pos, b: Pos| {
        let (ax, ay, bx, by) = (a.0 % width, a.0 / width, b.0 % width, b.0 / width);
        ax.abs_diff(bx) + ay.abs_diff(by) == 1
    };
    let mut group = vec![usize::MAX; boxes.len()];
    let mut ends = Vec::new();
    for start in 0..boxes.len() {
        if group[start] != usize::MAX {
            continue;
        }
        group[start] = start;
        let mut stack = vec![start];
        let mut last = boxes[start];
        while let Some(i) = stack.pop() {
            if boxes[i].0 > last.0 {
                last = boxes[i];
            }
            for j in 0..boxes.len() {
                if group[j] == usize::MAX && neighbours(boxes[i], boxes[j]) {
                    group[j] = start;
                    stack.push(j);
                }
            }
        }
        ends.push(last);
    }
    ends
}

pub(super) fn frozen_boxes_status(frozen: &[Pos], settled: &[Pos]) -> Status {
    if !frozen.is_empty() {
        Status {
            head: "Deadlock: frozen boxes".to_owned(),
            detail: None,
            body: "Boxes ringed in red can never get out. Undo to free them.",
            color: FREEZE_COLOR,
            deadlock: true,
        }
    } else if !settled.is_empty() {
        Status {
            head: format!("Settled on goals: {}", settled.len()),
            detail: None,
            body: "Boxes ringed in green sit on goals for good. The other boxes count them as walls.",
            color: SETTLED_COLOR,
            deadlock: false,
        }
    } else {
        Status {
            head: "No frozen boxes".to_owned(),
            detail: None,
            body: "Boxes that walls and other boxes hold for good show up here.",
            color: FREEZE_COLOR,
            deadlock: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::group_ends;
    use bevyban_core::Pos;

    #[test]
    fn each_group_of_neighbours_ends_at_its_last_box() {
        // On a 10-wide board: a pair in a row, a column of two, a lone box.
        let boxes = [Pos(11), Pos(12), Pos(35), Pos(45), Pos(70)];
        assert_eq!(group_ends(&boxes, 10), vec![Pos(12), Pos(45), Pos(70)]);
        // Cells 19 and 20 are only next to each other across a row's end.
        assert_eq!(group_ends(&[Pos(19), Pos(20)], 10), vec![Pos(19), Pos(20)]);
    }
}
