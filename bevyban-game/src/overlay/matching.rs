//! The box-goal matching: lines from boxes to their goals, with pushes, and
//! the lower bound they add up to.

use super::panel::Status;
use super::{Drawn, Layer, Layers, Pinned, PositionAnalysis};
use crate::board::{Grid, TILE_SIZE};
use crate::hud::camera::TilePixels;
use crate::hud::hints::KEYCAP_TEXT_DROP;
use crate::level::StaticLevel;
use crate::look::palette::{LABEL_COLOR, MATCH_COLOR, MATCH_FRAME_COLOR};
use bevy::gizmos::config::{GizmoConfigGroup, GizmoConfigStore, GizmoLineStyle};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevyban_core::Pos;
use bevyban_solver::analysis::Matching;

/// The dashed lines from boxes to their matched goals.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct MatchLines;

/// The small solid rings where those lines end.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct MatchRings;

/// Line widths follow the tile size, so the lines keep their weight.
pub(super) fn fit_match_gizmos(tile_pixels: Res<TilePixels>, mut store: ResMut<GizmoConfigStore>) {
    if !tile_pixels.is_changed() {
        return;
    }
    let width = (tile_pixels.0 / 24.0).max(1.5);
    let (lines, _) = store.config_mut::<MatchLines>();
    lines.line.width = width;
    lines.line.style = GizmoLineStyle::Dashed {
        gap_scale: 2.5,
        line_scale: 3.0,
    };
    let (rings, _) = store.config_mut::<MatchRings>();
    rings.line.width = width;
}

/// Draws a dashed line from each box off its goal to its matched goal,
/// from the box's center to a ring on the goal. Gizmos last one frame, so
/// this runs every frame.
pub(super) fn draw_matching(
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    mut lines: Gizmos<MatchLines>,
    mut rings: Gizmos<MatchRings>,
) {
    let Some(matching) = &position.matching else {
        return;
    };
    let grid = Grid::of(&static_lvl);
    let center = |cell: Pos| grid.center(cell);
    let ring = 0.12 * TILE_SIZE;
    for pair in matching.pairs.iter().filter(|pair| pair.pushes > 0) {
        let (from, to) = (center(pair.box_at), center(pair.goal));
        let direction = (to - from).normalize();
        lines.line_2d(from, to - direction * ring, MATCH_COLOR);
        rings.circle_2d(Isometry2d::from_translation(to), ring, MATCH_COLOR);
    }
}

/// The UI layer the push counts are drawn on, under the rest of the UI.
#[derive(Component)]
pub(super) struct MatchCountLayer;

/// The counts' font size in 48ths of a tile, and the smallest size they
/// get: unlike the distances, a count is worth reading on a small board.
const FONT_OF_48: f32 = 12.0;
const MIN_FONT_SIZE: f32 = 8.0;

/// A count's frame height in font sizes; the frame is at least as wide.
const FRAME_OF_FONT: f32 = 1.6;

/// Where the line from `from` to `to` leaves the tile centered on `from`.
/// Measured on the tile's square, not a circle, so the count always sits on
/// the box's tile edge, at a corner for diagonal lines.
fn tile_exit(from: Vec2, to: Vec2) -> Vec2 {
    let along = to - from;
    from + along * (TILE_SIZE / 2.0) / along.x.abs().max(along.y.abs())
}

/// Puts each line's push count, framed, where the line leaves the box's
/// tile. The counts follow the tile size, so they're rebuilt when it
/// changes.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_match_counts(
    layers: Res<Layers>,
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    tile_pixels: Res<TilePixels>,
    window: Query<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    count_layers: Query<Entity, With<MatchCountLayer>>,
    mut drawn: Local<Drawn<(f32, Option<Matching>)>>,
    mut commands: Commands,
) {
    let Ok(window) = window.single() else {
        return;
    };
    // From physical pixels to UI units.
    let tile = tile_pixels.0 / window.scale_factor() / ui_scale.0;
    let font_size = (tile * FONT_OF_48 / 48.0).round().max(MIN_FONT_SIZE);
    // The counts aren't on the board, so they don't go with the level's root.
    let shown = position
        .matching
        .clone()
        .filter(|_| layers.is_on(Layer::Matching));
    if !drawn.update((font_size, shown)) {
        return;
    }
    for layer in &count_layers {
        commands.entity(layer).despawn();
    }
    let Some(matching) = &position.matching else {
        return;
    };
    if !layers.is_on(Layer::Matching) {
        return;
    }
    let grid = Grid::of(&static_lvl);
    let center = |cell: Pos| grid.center(cell);
    let height = (font_size * FRAME_OF_FONT).round();
    // Wide enough for any count; the frame inside is centered in it.
    let slot = Vec2::new(4.0 * height, height);
    let border = (tile / 48.0).round().max(1.0);
    commands
        .spawn((
            MatchCountLayer,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
            // Under the bars, the panel and the chooser.
            GlobalZIndex(-1),
        ))
        .with_children(|count_layer| {
            for pair in matching.pairs.iter().filter(|pair| pair.pushes > 0) {
                count_layer
                    .spawn((
                        Pinned {
                            point: tile_exit(center(pair.box_at), center(pair.goal)),
                            offset: -slot / 2.0,
                        },
                        Node {
                            position_type: PositionType::Absolute,
                            width: px(slot.x),
                            height: px(slot.y),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ))
                    .with_children(|count| {
                        count
                            .spawn((
                                Node {
                                    min_width: px(height),
                                    height: px(height),
                                    padding: UiRect::axes(px(font_size * 0.35), px(0)),
                                    border: UiRect::all(px(border)),
                                    border_radius: BorderRadius::all(px(height / 2.0)),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    ..default()
                                },
                                BorderColor::all(MATCH_FRAME_COLOR),
                                BackgroundColor(LABEL_COLOR),
                            ))
                            .with_child((
                                Text::new(pair.pushes.to_string()),
                                TextFont {
                                    font_size: FontSize::Px(font_size),
                                    ..default()
                                },
                                TextColor(MATCH_COLOR),
                                // See `spawn_key_hint`.
                                Node {
                                    top: px(font_size * KEYCAP_TEXT_DROP),
                                    ..default()
                                },
                            ));
                    });
            }
        });
}

pub(super) fn matching_status(matching: Option<&Matching>) -> Status {
    match matching {
        Some(matching) => Status {
            head: format!("Pushes to go: at least {}", matching.lower_bound),
            body: "Each box counted to the goal it's matched with, as if the other boxes weren't there.",
            color: MATCH_COLOR,
            deadlock: false,
        },
        None => Status {
            head: "Deadlock: no matching".to_owned(),
            body: "The boxes can't all get onto goals of their own. Undo to get out.",
            color: MATCH_COLOR,
            deadlock: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::tile_exit;
    use crate::board::TILE_SIZE;
    use bevy::math::Vec2;

    #[test]
    fn counts_sit_on_the_box_tile_edge() {
        let half = TILE_SIZE / 2.0;
        let from = Vec2::new(10.0, 20.0);
        // Straight lines leave through an edge's middle.
        let left = from + Vec2::new(-3.0, 0.0) * TILE_SIZE;
        assert_eq!(tile_exit(from, left), from + Vec2::new(-half, 0.0));
        // Diagonal ones through a corner.
        let up_left = from + Vec2::new(-2.0, 2.0) * TILE_SIZE;
        assert_eq!(tile_exit(from, up_left), from + Vec2::new(-half, half));
        // Others through the edge they cross, two to one here.
        let steep = from + Vec2::new(1.0, -2.0) * TILE_SIZE;
        assert_eq!(tile_exit(from, steep), from + Vec2::new(half / 2.0, -half));
    }
}
