//! The box-goal matching: lines from boxes to their goals, with pushes, and
//! the lower bound they add up to.

use super::panel::Status;
use super::{Layer, Layers, PositionAnalysis};
use crate::grid_to_world;
use crate::look::{LABEL_COLOR, MATCH_COLOR, MATCH_FRAME_COLOR};
use crate::pointer::Cursor;
use crate::resources::{StaticLevel, TilePixels};
use crate::spawner::{KEYCAP_TEXT_DROP, TILE_SIZE};
use crate::ui::SMALL_FONT_SIZE;
use bevy::gizmos::config::{GizmoConfigGroup, GizmoConfigStore, GizmoLineStyle};
use bevy::prelude::*;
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
/// from the crate's edge to a ring on the goal. Gizmos last one frame, so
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
    let (width, height) = (static_lvl.width, static_lvl.height);
    let center = |cell: Pos| grid_to_world(cell.0, width, height, 0.0).truncate();
    let ring = 0.12 * TILE_SIZE;
    for pair in matching.pairs.iter().filter(|pair| pair.pushes > 0) {
        let (from, to) = (center(pair.box_at), center(pair.goal));
        let direction = (to - from).normalize();
        lines.line_2d(
            from + direction * 0.34 * TILE_SIZE,
            to - direction * ring,
            MATCH_COLOR,
        );
        rings.circle_2d(Isometry2d::from_translation(to), ring, MATCH_COLOR);
    }
}

/// The UI layer the push counts are drawn on, under the rest of the UI.
#[derive(Component)]
pub(super) struct MatchCountLayer;

/// A push count's box, centered on a point of the board by
/// `place_match_counts`.
#[derive(Component)]
pub(super) struct MatchCountAt(Vec2);

/// The box a push count is centered in, in UI units.
const MATCH_COUNT_BOX: Vec2 = Vec2::new(40.0, 24.0);

/// Puts each line's push count, framed, at its middle.
pub(super) fn show_match_counts(
    layers: Res<Layers>,
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    count_layers: Query<Entity, With<MatchCountLayer>>,
    mut commands: Commands,
) {
    for layer in &count_layers {
        commands.entity(layer).despawn();
    }
    let Some(matching) = &position.matching else {
        return;
    };
    if !layers.is_on(Layer::Matching) {
        return;
    }
    let (width, height) = (static_lvl.width, static_lvl.height);
    let center = |cell: Pos| grid_to_world(cell.0, width, height, 0.0).truncate();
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
                let middle = (center(pair.box_at) + center(pair.goal)) / 2.0;
                count_layer
                    .spawn((
                        MatchCountAt(middle),
                        Node {
                            position_type: PositionType::Absolute,
                            width: px(MATCH_COUNT_BOX.x),
                            height: px(MATCH_COUNT_BOX.y),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ))
                    .with_children(|count| {
                        count
                            .spawn((
                                Node {
                                    padding: UiRect::axes(px(4), px(0)),
                                    border: UiRect::all(px(1)),
                                    border_radius: BorderRadius::all(px(4)),
                                    ..default()
                                },
                                BorderColor::all(MATCH_FRAME_COLOR),
                                BackgroundColor(LABEL_COLOR),
                            ))
                            .with_child((
                                Text::new(pair.pushes.to_string()),
                                TextFont {
                                    font_size: FontSize::Px(SMALL_FONT_SIZE),
                                    ..default()
                                },
                                TextColor(MATCH_COLOR),
                                // See `spawn_key_hint`.
                                Node {
                                    top: px(SMALL_FONT_SIZE * KEYCAP_TEXT_DROP),
                                    ..default()
                                },
                            ));
                    });
            }
        });
}

/// Centers each push count on its point, every frame, since the camera
/// moves the board when the window or the panel changes.
pub(super) fn place_match_counts(
    cursor: Cursor,
    ui_scale: Res<UiScale>,
    mut counts: Query<(&MatchCountAt, &mut Node)>,
) {
    let Some((_, camera, camera_transform)) = cursor.parts() else {
        return;
    };
    for (MatchCountAt(point), mut node) in &mut counts {
        let Ok(at) = camera.world_to_viewport(camera_transform, point.extend(0.0)) else {
            continue;
        };
        let corner = at / ui_scale.0 - MATCH_COUNT_BOX / 2.0;
        let (left, top) = (px(corner.x), px(corner.y));
        if node.left != left || node.top != top {
            node.left = left;
            node.top = top;
        }
    }
}

pub(super) fn matching_status(matching: Option<&Matching>) -> Status {
    match matching {
        Some(matching) => Status {
            head: format!("Pushes to go: at least {}", matching.lower_bound),
            body: "Each box counted to the goal it's matched with, as if the other boxes weren't there.",
            color: MATCH_COLOR,
        },
        None => Status {
            head: "Deadlock: no matching".to_owned(),
            body: "The boxes can't all get onto goals of their own. Undo to get out.",
            color: MATCH_COLOR,
        },
    }
}
