//! Push distances: the fewest pushes from each square onto the nearest free
//! goal, going around settled boxes, as small numbers in the squares'
//! corners, with what settled boxes added in the opposite corner.

use super::panel::Status;
use super::{Drawn, Layer, Layers, LevelAnalysis, PositionAnalysis};
use crate::board::{Grid, TILE_SIZE, Z_PLAYER};
use crate::hud::camera::TilePixels;
use crate::level::{History, LevelRoot, StaticLevel};
use crate::look::palette::{DISTANCE_COLOR, SETTLED_COLOR};
use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::window::PrimaryWindow;
use bevyban_core::Pos;

/// A square's distance, written on the board.
#[derive(Component)]
pub(super) struct DistanceMark;

/// The numbers' font size in 48ths of a tile, and the smallest size worth
/// showing: below it, the numbers would only be noise.
const FONT_OF_48: f32 = 10.0;
const MIN_FONT_SIZE: f32 = 7.0;

/// The level's root, the tile size in physical pixels and the squares'
/// distances that are drawn, with what settled boxes added to each.
type Numbers = (Option<Entity>, f32, Vec<(Pos, u32, u32)>);

/// Writes the distance in the top left corner of every square a box can get
/// to a free goal from, except goals and squares under boxes, and what
/// settled boxes added to it, if anything, in the bottom right corner. The
/// numbers are on the board, so the camera moves them with it, but their
/// font follows the tile size, so they're rebuilt when it changes.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_distances(
    layers: Res<Layers>,
    analysis: Res<LevelAnalysis>,
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    history: Res<History>,
    tile_pixels: Res<TilePixels>,
    window: Query<&Window, With<PrimaryWindow>>,
    root: Query<Entity, With<LevelRoot>>,
    mut drawn: Local<Drawn<Numbers>>,
    mut commands: Commands,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let pixels = window.scale_factor();
    let tile = tile_pixels.0;
    // In window pixels, which text is laid out in.
    let font_size = (tile / pixels * FONT_OF_48 / 48.0).round();
    let grid = Grid::of(&static_lvl);
    let boxes = history.current();
    let numbers: Vec<(Pos, u32, u32)> =
        if layers.is_on(Layer::Distances) && font_size >= MIN_FONT_SIZE {
            (0..grid.width * grid.height)
                .map(Pos)
                .filter(|&cell| !boxes.has_box(cell))
                .filter_map(|cell| {
                    let distance = (*position.distances.get(cell.0)?)?;
                    let before = analysis.goal_distance(cell).unwrap_or(distance);
                    Some((cell, distance, distance.saturating_sub(before)))
                })
                .filter(|&(_, distance, _)| distance > 0)
                .collect()
        } else {
            Vec::new()
        };
    // A new level has a new root, whose numbers are drawn anew.
    if !drawn.update((root.single().ok(), tile, numbers.clone())) {
        return;
    }
    commands.despawn_all::<With<DistanceMark>>();
    let Ok(root) = root.single() else {
        return;
    };
    // Text is drawn at window pixels per unit, so it's scaled down by the
    // camera's zoom to keep one texel per physical pixel and stay sharp.
    let per_pixel = TILE_SIZE / tile;
    let scale = Vec3::splat(per_pixel * pixels);
    // The inset is in whole physical pixels, so the text starts on one: the
    // camera puts the squares' corners on pixels.
    let corner = Vec2::new(-TILE_SIZE / 2.0, TILE_SIZE / 2.0);
    let inset = (Vec2::new(4.0, -2.0) * tile / 48.0).round() * per_pixel;
    let added_corner = -corner;
    let added_inset = (Vec2::new(-4.0, 2.0) * tile / 48.0).round() * per_pixel;
    commands.entity(root).with_children(|board| {
        for &(cell, distance, added) in &numbers {
            if added > 0 {
                board.spawn((
                    DistanceMark,
                    Text2d::new(format!("+{added}")),
                    TextFont {
                        font_size: FontSize::Px(font_size),
                        ..default()
                    },
                    TextColor(SETTLED_COLOR),
                    Anchor::BOTTOM_RIGHT,
                    Transform::from_translation(
                        (grid.center(cell) + added_corner + added_inset).extend(Z_PLAYER + 0.5),
                    )
                    .with_scale(scale),
                ));
            }
            board.spawn((
                DistanceMark,
                Text2d::new(distance.to_string()),
                TextFont {
                    font_size: FontSize::Px(font_size),
                    ..default()
                },
                TextColor(DISTANCE_COLOR),
                Anchor::TOP_LEFT,
                // Over everything on the squares, the player too.
                Transform::from_translation(
                    (grid.center(cell) + corner + inset).extend(Z_PLAYER + 0.5),
                )
                .with_scale(scale),
            ));
        }
    });
}

pub(super) fn distances_status() -> Status {
    Status {
        head: "Push distances".to_owned(),
        detail: None,
        body: "Each number is the fewest pushes from its square onto the nearest free goal, going around settled boxes, with no other boxes in the way. The small +n is what settled boxes added.",
        color: DISTANCE_COLOR,
        deadlock: false,
    }
}
