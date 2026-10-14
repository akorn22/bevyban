//! Push distances: the fewest pushes from each square onto the nearest goal,
//! as small numbers in the squares' corners.

use super::panel::Status;
use super::{Drawn, Layer, Layers, LevelAnalysis, Pinned};
use crate::grid_to_world;
use crate::look::DISTANCE_COLOR;
use crate::resources::{DynamicLevel, StaticLevel, TilePixels};
use crate::spawner::TILE_SIZE;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevyban_core::Pos;

/// The UI layer the distances are drawn on, under the rest of the UI.
#[derive(Component)]
pub(super) struct DistanceLayer;

/// The numbers' font size in 48ths of a tile, and the smallest size worth
/// showing: below it, the numbers would only be noise.
const FONT_OF_48: f32 = 10.0;
const MIN_FONT_SIZE: f32 = 7.0;

/// The font size and the squares' distances that are drawn.
type Numbers = (f32, Vec<(Pos, u32)>);

/// Writes the distance in the top left corner of every square a box can get
/// to a goal from, except goals and squares under boxes. The font follows
/// the tile size, so the numbers are rebuilt when it changes.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_distances(
    layers: Res<Layers>,
    analysis: Res<LevelAnalysis>,
    static_lvl: Res<StaticLevel>,
    dynamic_lvl: Res<DynamicLevel>,
    tile_pixels: Res<TilePixels>,
    window: Query<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    distance_layers: Query<Entity, With<DistanceLayer>>,
    mut drawn: Local<Drawn<Numbers>>,
    mut commands: Commands,
) {
    let Ok(window) = window.single() else {
        return;
    };
    // From physical pixels to UI units.
    let tile = tile_pixels.0 / window.scale_factor() / ui_scale.0;
    let font_size = (tile * FONT_OF_48 / 48.0).round();
    let (width, height) = (static_lvl.width, static_lvl.height);
    let boxes = &dynamic_lvl.current().boxes;
    let numbers: Vec<(Pos, u32)> = if layers.is_on(Layer::Distances) && font_size >= MIN_FONT_SIZE {
        (0..width * height)
            .map(Pos)
            .filter(|cell| !boxes.contains_key(cell))
            .filter_map(|cell| Some((cell, analysis.goal_distance(cell)?)))
            .filter(|&(_, distance)| distance > 0)
            .collect()
    } else {
        Vec::new()
    };
    // The numbers aren't on the board, so they don't go with the level's
    // root.
    if !drawn.update((font_size, numbers.clone())) {
        return;
    }
    for layer in &distance_layers {
        commands.entity(layer).despawn();
    }
    if numbers.is_empty() {
        return;
    }
    let corner = Vec2::new(-TILE_SIZE / 2.0, TILE_SIZE / 2.0);
    let inset = Vec2::new(4.0, 2.0) * tile / 48.0;
    commands
        .spawn((
            DistanceLayer,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
            // Under the bars, the panel and the chooser.
            GlobalZIndex(-1),
        ))
        .with_children(|distance_layer| {
            for &(cell, distance) in &numbers {
                let center = grid_to_world(cell.0, width, height, 0.0).truncate();
                distance_layer.spawn((
                    Pinned {
                        point: center + corner,
                        offset: inset,
                    },
                    Node {
                        position_type: PositionType::Absolute,
                        ..default()
                    },
                    Text::new(distance.to_string()),
                    TextFont {
                        font_size: FontSize::Px(font_size),
                        ..default()
                    },
                    TextColor(DISTANCE_COLOR),
                ));
            }
        });
}

pub(super) fn distances_status() -> Status {
    Status {
        head: "Push distances".to_owned(),
        body: "Each number is the fewest pushes from its square onto the nearest goal, with no other boxes in the way.",
        color: DISTANCE_COLOR,
        deadlock: false,
    }
}
