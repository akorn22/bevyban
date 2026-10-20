//! The key hints in the bottom bar: which keys work in the current mode,
//! each on a keycap.

use super::{HINT_COLOR, SMALL_FONT_SIZE};
use crate::keymap::{Keymaps, LabelsKey};
use crate::mode::{Mode, Pick};
use crate::pick::labels::Labels;
use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::prelude::*;
use bevy::text::LetterSpacing;

/// The grid of key hints in the bottom bar, filled for the current mode.
#[derive(Component)]
pub struct KeyHints;

/// The bottom bar lays its hints out in `KEY_HINT_ROWS` rows of this many.
pub const KEY_HINT_COLUMNS: u16 = 5;

/// Fixed, so the bottom bar keeps its height when the hints change.
pub const KEY_HINT_ROWS: u16 = 2;

pub const KEY_HINT_ROW_HEIGHT: f32 = 18.0;

pub const KEY_COLOR: Color = Color::srgb(0.95, 0.95, 0.95);

pub const KEYCAP_COLOR: Color = Color::srgb(0.25, 0.25, 0.3);

/// Shows the keys that work right now in the bottom bar.
pub fn update_key_hints(
    mode: Res<State<Mode>>,
    keymaps: Keymaps,
    pick: Option<Res<State<Pick>>>,
    labels: Option<Res<Labels>>,
    mut shown: Local<Option<Vec<(String, &'static str)>>>,
    grid: Query<Entity, With<KeyHints>>,
    mut commands: Commands,
) {
    let box_picked = pick.is_some_and(|pick| *pick.get() == Pick::Box);
    let hints = match *mode.get() {
        // Letters type labels, and nudges wait for a picked box.
        Mode::Playing if labels.is_some() => keymaps
            .labels
            .hints_where(|action| box_picked || !matches!(action, LabelsKey::Nudge(_))),
        Mode::Playing if box_picked => keymaps.picked.hints(),
        // F10 is the same everywhere, so it's in no keymap.
        Mode::Playing => [
            keymaps.playing.hints(),
            keymaps.overlay.hints(),
            vec![("F10".to_string(), "settings")],
        ]
        .concat(),
        Mode::Solving => keymaps.solving.hints(),
        Mode::Replaying => keymaps.replaying.hints(),
        // The overlay shows its own, see `update_chooser_key_hints`.
        Mode::Choosing(_) | Mode::Settings => Vec::new(),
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

/// How far keycap text moves down, in ems, to centre capitals on the cap
pub const KEYCAP_TEXT_DROP: f32 = 0.11;

/// Space between arrows in a keycap: Fira Code's arrows fill their cells,
/// and it has no thin space, so `←↓↑→` would touch.
const ARROW_SPACING: f32 = 2.0;

/// `key` cut into runs of arrows (`true`) and of everything else, e.g.
/// `←↓↑→/HJKL` into `←↓↑→` and `/HJKL`.
fn arrow_runs(key: &str) -> Vec<(String, bool)> {
    let mut runs: Vec<(String, bool)> = Vec::new();
    for c in key.chars() {
        let arrow = matches!(c, '←' | '↑' | '→' | '↓');
        match runs.last_mut() {
            Some((run, kind)) if *kind == arrow => run.push(c),
            _ => runs.push((c.to_string(), arrow)),
        }
    }
    runs
}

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
        .with_children(|cap| {
            cap.spawn((
                Text::default(),
                small_font(),
                // Fira Code's line box has more room below the baseline
                // (0.31 em) than above capitals (0.22 em), so they sit high on
                // the keycap. Moving the text down centers them without
                // resizing the cap.
                Node {
                    top: px(SMALL_FONT_SIZE * KEYCAP_TEXT_DROP),
                    ..default()
                },
            ))
            .with_children(|text| {
                for (run, arrows) in arrow_runs(key) {
                    text.spawn((
                        TextSpan::new(run),
                        small_font(),
                        TextColor(KEY_COLOR),
                        LetterSpacing::Px(if arrows { ARROW_SPACING } else { 0.0 }),
                    ));
                }
            });
        });
        hint.spawn((
            Text::new(action.to_owned()),
            small_font(),
            TextColor(HINT_COLOR),
        ));
    });
}

#[cfg(test)]
mod tests {
    use super::arrow_runs;

    #[test]
    fn arrows_are_their_own_runs() {
        let run = |text: &str, arrows| (text.to_string(), arrows);
        assert_eq!(
            arrow_runs("←↓↑→/HJKL"),
            [run("←↓↑→", true), run("/HJKL", false)]
        );
        assert_eq!(arrow_runs("Enter"), [run("Enter", false)]);
    }
}
