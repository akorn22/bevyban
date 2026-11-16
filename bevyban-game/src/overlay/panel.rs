//! The side panel: the layers with their keys, and what each enabled one
//! reports about the position.

use super::conflicts::conflicts_status;
use super::corral::corral_status;
use super::dead::dead_squares_status;
use super::distances::distances_status;
use super::freeze::frozen_boxes_status;
use super::matching::matching_status;
use super::{Layer, Layers, LevelAnalysis, PanelShown, PositionAnalysis};
use crate::hud::hints::{KEY_COLOR, KEYCAP_COLOR, KEYCAP_TEXT_DROP};
use crate::hud::{
    BAR_COLOR, BOTTOM_BAR_HEIGHT, FONT_SIZE, HINT_COLOR, HudBar, RIGHT_PANEL_GAP, SMALL_FONT_SIZE,
    TOP_BAR_HEIGHT,
};
use crate::keymap::{Keymap, OverlayKey};
use crate::level::History;
use bevy::prelude::*;

/// The part of the panel that changes: the layer rows and their status.
#[derive(Component)]
pub(super) struct PanelBody;

const PANEL_WIDTH: f32 = 250.0;

pub(super) fn spawn_panel(keymap: Res<Keymap<OverlayKey>>, mut commands: Commands) {
    let font = |size: f32| TextFont {
        font_size: FontSize::Px(size),
        ..default()
    };
    // A column between the bars at the right, centering the panel in it.
    commands
        .spawn((
            DespawnOnExit(PanelShown),
            Node {
                position_type: PositionType::Absolute,
                right: px(RIGHT_PANEL_GAP),
                top: px(TOP_BAR_HEIGHT),
                bottom: px(BOTTOM_BAR_HEIGHT),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .with_children(|column| {
            column
                .spawn((
                    HudBar::Right,
                    Node {
                        width: px(PANEL_WIDTH),
                        // Never over the bars, whatever the window's height.
                        max_height: percent(100),
                        overflow: Overflow::clip_y(),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(12),
                        padding: UiRect::axes(px(12), px(14)),
                        border_radius: BorderRadius::all(px(8)),
                        ..default()
                    },
                    BackgroundColor(BAR_COLOR),
                ))
                .with_children(|panel| {
                    panel
                        .spawn(Node {
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            ..default()
                        })
                        .with_children(|header| {
                            header.spawn((
                                Text::new("Analysis"),
                                font(FONT_SIZE),
                                TextColor(KEY_COLOR),
                            ));
                            header
                                .spawn(Node {
                                    column_gap: px(5),
                                    align_items: AlignItems::Center,
                                    ..default()
                                })
                                .with_children(|hint| {
                                    spawn_keycap(hint, &keymap.label(OverlayKey::Panel));
                                    hint.spawn((
                                        Text::new("close"),
                                        font(SMALL_FONT_SIZE),
                                        TextColor(HINT_COLOR),
                                    ));
                                });
                        });
                    panel.spawn((
                        PanelBody,
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: px(12),
                            ..default()
                        },
                    ));
                });
        });
}

fn spawn_keycap(parent: &mut ChildSpawnerCommands, key: &str) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(4), px(0)),
                border_radius: BorderRadius::all(px(3)),
                ..default()
            },
            BackgroundColor(KEYCAP_COLOR),
        ))
        .with_child((
            Text::new(key),
            TextFont {
                font_size: FontSize::Px(SMALL_FONT_SIZE),
                ..default()
            },
            TextColor(KEY_COLOR),
            // See `spawn_key_hint`.
            Node {
                top: px(SMALL_FONT_SIZE * KEYCAP_TEXT_DROP),
                ..default()
            },
        ));
}

/// A headline and an explanation for the panel, about an enabled layer.
pub(super) struct Status {
    pub(super) head: String,
    /// A line under the headline, always shown.
    pub(super) detail: Option<String>,
    pub(super) body: &'static str,
    pub(super) color: Color,
    /// A deadlock is always explained, since the explanation says how to
    /// get out; other statuses only for the layer turned on last.
    pub(super) deadlock: bool,
}

/// Rebuilds the layer rows and the status of the enabled layers.
#[allow(clippy::too_many_arguments)]
pub(super) fn update_panel(
    keymap: Res<Keymap<OverlayKey>>,
    layers: Res<Layers>,
    analysis: Res<LevelAnalysis>,
    position: Res<PositionAnalysis>,
    history: Res<History>,
    body: Query<Entity, With<PanelBody>>,
    added: Query<(), Added<PanelBody>>,
    mut commands: Commands,
) {
    let Ok(body) = body.single() else {
        return;
    };
    if !layers.is_changed()
        && !analysis.is_changed()
        && !position.is_changed()
        && !history.is_changed()
        && added.is_empty()
    {
        return;
    }
    let small = || TextFont {
        font_size: FontSize::Px(SMALL_FONT_SIZE),
        ..default()
    };
    let statuses: Vec<(Layer, Status)> = Layer::ALL
        .into_iter()
        .filter(|&layer| layers.is_on(layer))
        .map(|layer| {
            let status = match layer {
                Layer::DeadSquares => {
                    dead_squares_status(&analysis, history.current().boxes.iter().copied())
                }
                Layer::FrozenBoxes => frozen_boxes_status(&position.frozen, &position.settled),
                Layer::Corral => corral_status(position.corral.as_ref()),
                Layer::Matching => matching_status(position.matching.as_ref()),
                Layer::Conflicts => conflicts_status(&position.conflicts),
                Layer::Distances => distances_status(),
            };
            (layer, status)
        })
        .collect();

    commands
        .entity(body)
        .despawn_children()
        .with_children(|body| {
            body.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(6),
                ..default()
            })
            .with_children(|rows| {
                for layer in Layer::ALL {
                    let on = layers.is_on(layer);
                    rows.spawn(Node {
                        column_gap: px(8),
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|row| {
                        spawn_keycap(row, &keymap.label(OverlayKey::Layer(layer)));
                        spawn_swatch(row, layer.colors(), on);
                        row.spawn((
                            Text::new(layer.label()),
                            small(),
                            TextColor(if on { KEY_COLOR } else { HINT_COLOR }),
                        ));
                    });
                }
            });
            if statuses.is_empty() {
                return;
            }
            body.spawn((
                Node {
                    height: px(1),
                    ..default()
                },
                BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.08)),
            ));
            for (layer, status) in statuses {
                let explain = status.deadlock || layers.explains(layer);
                body.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: px(2),
                    ..default()
                })
                .with_children(|status_node| {
                    status_node.spawn((Text::new(status.head), small(), TextColor(status.color)));
                    if let Some(detail) = status.detail {
                        status_node.spawn((Text::new(detail), small(), TextColor(HINT_COLOR)));
                    }
                    if explain {
                        status_node.spawn((Text::new(status.body), small(), TextColor(HINT_COLOR)));
                    }
                });
            }
        });
}

/// A layer's colour square in the panel, filled while the layer is on. With
/// a second colour, its right half is in that one.
fn spawn_swatch(
    parent: &mut ChildSpawnerCommands,
    (left, right): (Color, Option<Color>),
    on: bool,
) {
    let half = |color: Color, corners: BorderRadius, sides: UiRect| {
        (
            Node {
                width: px(6),
                height: px(12),
                border: sides,
                border_radius: corners,
                ..default()
            },
            BorderColor::all(color),
            BackgroundColor(if on { color } else { Color::NONE }),
        )
    };
    match right {
        None => {
            parent.spawn((
                Node {
                    width: px(12),
                    height: px(12),
                    border: UiRect::all(px(2)),
                    border_radius: BorderRadius::all(px(3)),
                    ..default()
                },
                BorderColor::all(left),
                BackgroundColor(if on { left } else { Color::NONE }),
            ));
        }
        Some(right) => {
            parent.spawn(Node::default()).with_children(|swatch| {
                let (r, w) = (px(3), px(2));
                swatch.spawn(half(
                    left,
                    BorderRadius::left(r),
                    UiRect {
                        left: w,
                        top: w,
                        bottom: w,
                        ..default()
                    },
                ));
                swatch.spawn(half(
                    right,
                    BorderRadius::right(r),
                    UiRect {
                        right: w,
                        top: w,
                        bottom: w,
                        ..default()
                    },
                ));
            });
        }
    }
}
