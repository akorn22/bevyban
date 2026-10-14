use crate::components::{HudBar, HudText, KeyHints, LevelInfoText, ProgressText, SolverText};
use crate::ui::{
    BAR_COLOR, BOTTOM_BAR_HEIGHT, FONT_SIZE, HINT_COLOR, KEY_COLOR, KEY_HINT_COLUMNS,
    KEY_HINT_ROW_HEIGHT, KEY_HINT_ROWS, KEYCAP_COLOR, SMALL_FONT_SIZE, TOP_BAR_HEIGHT,
};
use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::prelude::*;

pub fn spawn_camera(mut commands: Commands) {
    commands.spawn(Camera2d);
}

pub fn spawn_hud(mut commands: Commands) {
    let font = || TextFont {
        font_size: FontSize::Px(FONT_SIZE),
        ..default()
    };
    let small_font = || TextFont {
        font_size: FontSize::Px(SMALL_FONT_SIZE),
        ..default()
    };
    // Bars grow with their content when text wraps on narrow windows.
    let bar = |min_height: f32| Node {
        position_type: PositionType::Absolute,
        left: px(0),
        width: percent(100),
        min_height: px(min_height),
        padding: UiRect::axes(px(12), px(6)),
        column_gap: px(24),
        justify_content: JustifyContent::SpaceBetween,
        align_items: AlignItems::Center,
        ..default()
    };

    // Top: level on the left, moves and pushes on the right.
    commands
        .spawn((
            Node {
                top: px(0),
                ..bar(TOP_BAR_HEIGHT)
            },
            BackgroundColor(BAR_COLOR),
            HudBar::Top,
        ))
        .with_children(|parent| {
            parent.spawn((Text::new(""), font(), LevelInfoText));
            parent.spawn((Text::new(""), font(), HudText));
        });

    // Bottom: solver and search status on the left, key hints on the right.
    commands
        .spawn((
            Node {
                bottom: px(0),
                ..bar(BOTTOM_BAR_HEIGHT)
            },
            BackgroundColor(BAR_COLOR),
            HudBar::Bottom,
        ))
        .with_children(|parent| {
            // Solver and progress take the leftover width and wrap first.
            parent
                .spawn(Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: px(2),
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    min_width: px(0),
                    ..default()
                })
                .with_children(|column| {
                    column.spawn((Text::new(""), font(), SolverText));
                    column.spawn((
                        Text::new(""),
                        small_font(),
                        TextColor(HINT_COLOR),
                        ProgressText,
                    ));
                });
            // Key hints of the current mode, see `update_key_hints`. The
            // grid keeps its size so rows never break.
            parent.spawn((
                Node {
                    display: Display::Grid,
                    grid_template_columns: RepeatedGridTrack::auto(KEY_HINT_COLUMNS),
                    grid_template_rows: RepeatedGridTrack::px(KEY_HINT_ROWS, KEY_HINT_ROW_HEIGHT),
                    column_gap: px(14),
                    row_gap: px(4),
                    flex_shrink: 0.0,
                    ..default()
                },
                KeyHints,
            ));
        });
}

/// How far keycap text moves down, in ems, to center capitals on the cap:
/// measured as 1.5 px at 13 px in a screenshot (2026-10-13).
pub const KEYCAP_TEXT_DROP: f32 = 0.11;

/// One cell of the key hints: a keycap and its action.
pub fn spawn_key_hint(grid: &mut RelatedSpawnerCommands<ChildOf>, key: &str, action: &str) {
    let small_font = || TextFont {
        font_size: FontSize::Px(SMALL_FONT_SIZE),
        ..default()
    };

    grid.spawn(Node {
        column_gap: px(5),
        align_items: AlignItems::Center,
        ..default()
    })
    .with_children(|hint| {
        hint.spawn((
            Node {
                padding: UiRect::axes(px(4), px(0)),
                border_radius: BorderRadius::all(px(3)),
                ..default()
            },
            BackgroundColor(KEYCAP_COLOR),
        ))
        .with_child((
            Text::new(key.to_owned()),
            small_font(),
            TextColor(KEY_COLOR),
            // Fira Code's line box has more room below the baseline (0.31 em)
            // than above capitals (0.22 em), so they sit high on the keycap.
            // Moving the text down centers them without resizing the cap.
            Node {
                top: px(SMALL_FONT_SIZE * KEYCAP_TEXT_DROP),
                ..default()
            },
        ));
        hint.spawn((
            Text::new(action.to_owned()),
            small_font(),
            TextColor(HINT_COLOR),
        ));
    });
}
