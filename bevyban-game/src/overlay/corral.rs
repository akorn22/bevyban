//! PI-corrals: the closed area to deal with first, tinted and outlined,
//! and its boxes ringed.

use super::panel::Status;
use super::{Drawn, Layer, Layers, PositionAnalysis};
use crate::components::LevelRoot;
use crate::grid_to_world;
use crate::look::{
    CORRAL_COLOR, CORRAL_RING_INSET, CORRAL_TINT_COLOR, DASHES, FLOOR_INSET, Shape, Side,
};
use crate::resources::StaticLevel;
use crate::spawner::{TILE_SIZE, Z_BOX, Z_FLOOR, Z_GOAL};
use bevy::prelude::*;
use bevyban_core::{Direction, Pos};
use bevyban_solver::analysis::Corral;

/// Marks the PI-corral on the board: its area, outline and boxes.
#[derive(Component)]
pub(super) struct CorralMark;

/// Tints the corral's area, outlines it with dashes where it meets the
/// rest of the board, and rings its boxes with dashes.
pub(super) fn show_corral(
    layers: Res<Layers>,
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    marks: Query<Entity, With<CorralMark>>,
    root: Query<Entity, With<LevelRoot>>,
    mut drawn: Local<Drawn<(Option<Entity>, Option<Corral>)>>,
    mut commands: Commands,
) {
    let corral = position
        .corral
        .clone()
        .filter(|_| layers.is_on(Layer::Corral));
    if !drawn.update((root.single().ok(), corral)) {
        return;
    }
    for mark in &marks {
        commands.entity(mark).despawn();
    }
    let (Ok(root), Some(corral)) = (root.single(), &position.corral) else {
        return;
    };
    if !layers.is_on(Layer::Corral) {
        return;
    }
    let (width, height) = (static_lvl.width, static_lvl.height);
    let at =
        |cell: Pos, z: f32| Transform::from_translation(grid_to_world(cell.0, width, height, z));
    let dashed = |cell: &mut ChildSpawnerCommands, inset, side| {
        for index in 0..DASHES {
            cell.spawn((
                Sprite::from_color(CORRAL_COLOR, Vec2::splat(TILE_SIZE)),
                Shape::Dash { inset, side, index },
                Transform::default(),
            ));
        }
    };
    commands.entity(root).with_children(|board| {
        for &cell in &corral.cells {
            board.spawn((
                CorralMark,
                Sprite::from_color(CORRAL_TINT_COLOR, Vec2::splat(TILE_SIZE)),
                Shape::Square(FLOOR_INSET),
                at(cell, Z_FLOOR + 0.25),
            ));
            let open: Vec<Side> = Side::ALL
                .into_iter()
                .filter(|&side| {
                    let direction = match side {
                        Side::Top => Direction::Up,
                        Side::Bottom => Direction::Down,
                        Side::Left => Direction::Left,
                        Side::Right => Direction::Right,
                    };
                    cell.add_dir(direction, width, height)
                        .is_none_or(|next| !corral.cells.contains(&next))
                })
                .collect();
            // Above the goals inside the corral.
            board
                .spawn((CorralMark, at(cell, Z_GOAL + 0.3), Visibility::default()))
                .with_children(|cell| {
                    for side in open {
                        dashed(cell, FLOOR_INSET, side);
                    }
                });
        }
        for &cell in &corral.boxes {
            // Outside the crate, above the other rings.
            board
                .spawn((CorralMark, at(cell, Z_BOX - 0.05), Visibility::default()))
                .with_children(|cell| {
                    for side in Side::ALL {
                        dashed(cell, CORRAL_RING_INSET, side);
                    }
                });
        }
    });
}

pub(super) fn corral_status(corral: Option<&Corral>) -> Status {
    match corral {
        Some(_) => Status {
            head: "PI-corral: boxes to push first".to_owned(),
            body: "One of the boxes ringed in violet has to go into the closed area some time. Doing it first loses nothing.",
            color: CORRAL_COLOR,
            deadlock: false,
        },
        None => Status {
            head: "No PI-corral".to_owned(),
            body: "Areas the player can't reach, closed off by boxes that can only be pushed in, show up here.",
            color: CORRAL_COLOR,
            deadlock: false,
        },
    }
}
