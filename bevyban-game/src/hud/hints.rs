//! The key hints in the bottom bar: which keys work in the current mode,
//! each on a keycap.

use super::{HINT_COLOR, SMALL_FONT_SIZE};
use crate::keymap::{Keymap, ReplayingKey, SolvingKey};
use crate::mode::{List, Mode};
use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::prelude::*;

/// The grid of key hints in the bottom bar, filled for the current mode.
#[derive(Component)]
pub struct KeyHints;

/// `(key, action)` pairs shown in the bottom bar in `mode`, laid out in
/// `KEY_HINT_ROWS` rows of `KEY_HINT_COLUMNS`. The chooser overlay shows its
/// own, see `chooser_key_hints`.
pub fn key_hints(mode: Mode) -> &'static [(&'static str, &'static str)] {
    match mode {
        Mode::Playing => &[
            ("Z", "solve"),
            ("S", "solver"),
            ("E", "heuristic"),
            ("U", "undo"),
            ("R", "reset"),
            ("F", "push"),
            ("N/M", "level"),
            ("P", "packs"),
            ("G", "levels"),
            ("Tab", "analysis"),
        ],
        // From their keymaps, see `update_key_hints`.
        Mode::Solving | Mode::Replaying => &[],
        Mode::Choosing(_) => &[],
    }
}

/// `(key, action)` pairs shown in the chooser overlay for `list`.
pub fn chooser_key_hints(list: List) -> &'static [(&'static str, &'static str)] {
    match list {
        List::Packs => &[
            ("Enter", "open"),
            ("Esc", "close"),
            ("j/k", "move"),
            ("PgUp/Dn", "page"),
            ("0-9", "go to"),
            ("G", "levels"),
        ],
        List::Levels => &[
            ("Enter", "play"),
            ("Esc", "close"),
            ("j/k", "move"),
            ("PgUp/Dn", "page"),
            ("0-9", "go to"),
            ("P", "packs"),
        ],
    }
}

pub const KEY_HINT_COLUMNS: u16 = 5;

/// Fixed, so the bottom bar keeps its height when the hints change.
pub const KEY_HINT_ROWS: u16 = 2;

pub const KEY_HINT_ROW_HEIGHT: f32 = 18.0;

pub const KEY_COLOR: Color = Color::srgb(0.95, 0.95, 0.95);

pub const KEYCAP_COLOR: Color = Color::srgb(0.25, 0.25, 0.3);

/// Shows the keys of the current mode in the bottom bar.
pub fn update_key_hints(
    mode: Res<State<Mode>>,
    solving: Res<Keymap<SolvingKey>>,
    replaying: Res<Keymap<ReplayingKey>>,
    mut shown: Local<Option<Vec<(String, &'static str)>>>,
    grid: Query<Entity, With<KeyHints>>,
    mut commands: Commands,
) {
    let hints = match *mode.get() {
        Mode::Solving => solving.hints(),
        Mode::Replaying => replaying.hints(),
        mode => key_hints(mode)
            .iter()
            .map(|&(key, action)| (key.to_string(), action))
            .collect(),
    };
    if shown.as_ref() == Some(&hints) {
        return;
    }
    let Ok(grid) = grid.single() else {
        return;
    };

    commands
        .entity(grid)
        .despawn_children()
        .with_children(|grid| {
            for (key, action) in &hints {
                spawn_key_hint(grid, key, action);
            }
        });
    *shown = Some(hints);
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
