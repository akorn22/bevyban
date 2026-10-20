//! The overlay for picking a pack or a level, shown while `Mode::Choosing`:
//! a list on the left and a drawing of the highlighted level on the right.

pub mod list;
pub mod preview;

use crate::hud::hints::spawn_key_hint;
use crate::hud::{
    BACKDROP_COLOR, FONT_SIZE, HINT_COLOR, PANEL_COLOR, PANEL_MARGIN, RULE_COLOR, SMALL_FONT_SIZE,
    fit_between_bars,
};
use crate::keymap::{ChoosingKey, Keymap, Keys};
use crate::level::{CurrentLevel, LevelPack, LevelPacks, LoadLevel, load_level};
use crate::mode::{Choosing, List, Mode};
use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;
use bevyban_core::LevelIR;
use bevyban_core::level::{Occupant, Tile};
use list::{ChooserList, ClickedRow, update_chooser, wheel_rows};
use preview::{PreviewArea, PreviewCaption, update_preview};

pub struct ChooserPlugin;

impl Plugin for ChooserPlugin {
    fn build(&self, app: &mut App) {
        app.add_computed_state::<Choosing>()
            .init_resource::<Selection>()
            .init_resource::<ClickedRow>()
            .add_systems(OnEnter(Choosing), spawn_chooser)
            .add_systems(
                Update,
                (
                    chooser_input.before(load_level),
                    update_chooser,
                    update_preview,
                    update_chooser_key_hints,
                    fit_between_bars::<ChooserBackdrop>,
                )
                    .chain()
                    .run_if(in_state(Choosing)),
            );
    }
}

/// What the overlay highlights and where its lists are scrolled.
#[derive(Resource, Debug, Default)]
pub struct Selection {
    /// Highlighted in the pack list, and the pack whose levels are listed.
    pub pack: usize,
    /// Highlighted in the level list.
    pub level: usize,
    /// The first row in view.
    scroll: usize,
    /// How many rows fit, from the last layout.
    visible: usize,
    /// The number being typed to jump to, 1-based.
    go_to: Option<usize>,
}

impl Selection {
    /// Opens `list` with the current pack and level highlighted.
    pub fn open(&mut self, list: List, pack: usize, level: usize) -> Mode {
        self.pack = pack;
        self.level = level;
        self.switch(list)
    }

    /// Shows `list` from the top of its view, with nothing typed.
    fn switch(&mut self, list: List) -> Mode {
        self.scroll = 0;
        self.go_to = None;
        Mode::Choosing(list)
    }
}

/// The number to jump to after typing `digit`, in a list of `len` entries.
/// A digit that would go past the end starts a new number, so a wrong number
/// needn't be deleted first; a digit that can't start one is ignored.
fn type_digit(go_to: Option<usize>, digit: usize, len: usize) -> Option<usize> {
    let in_list = |n: &usize| (1..=len).contains(n);
    let longer = go_to
        .unwrap_or(0)
        .checked_mul(10)
        .and_then(|n| n.checked_add(digit))
        .filter(in_list);
    longer.or(Some(digit).filter(in_list)).or(go_to)
}

#[derive(Component)]
pub struct ChooserTitle;

/// Marker for the backdrop, which darkens the whole window, HUD bars
/// included, and keeps the panel between the bars.
#[derive(Component)]
pub struct ChooserBackdrop;

/// Marker for the overlay's key hints, at the bottom of the panel.
#[derive(Component)]
pub struct ChooserKeyHints;

fn font(size: f32) -> TextFont {
    TextFont {
        font_size: FontSize::Px(size),
        ..default()
    }
}

pub fn spawn_chooser(mut commands: Commands) {
    commands
        .spawn((
            // The panel's keys are the only ones that apply, so the HUD bars
            // are darkened too; the padding keeps the panel between them (see
            // `fit_chooser`).
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                justify_content: JustifyContent::Center,
                padding: UiRect::all(px(PANEL_MARGIN)),
                ..default()
            },
            BackgroundColor(BACKDROP_COLOR),
            GlobalZIndex(10),
            DespawnOnExit(Choosing),
            ChooserBackdrop,
        ))
        .with_children(|backdrop| {
            backdrop
                .spawn((
                    Node {
                        width: percent(100),
                        max_width: px(1000),
                        height: percent(100),
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::all(px(12)),
                        row_gap: px(8),
                        border_radius: BorderRadius::all(px(6)),
                        ..default()
                    },
                    BackgroundColor(PANEL_COLOR),
                ))
                .with_children(|panel| {
                    panel.spawn((Text::new(""), font(FONT_SIZE), ChooserTitle));
                    panel
                        .spawn(Node {
                            flex_grow: 1.0,
                            min_height: px(0),
                            column_gap: px(16),
                            ..default()
                        })
                        .with_children(|body| {
                            body.spawn((
                                Node {
                                    flex_grow: 1.0,
                                    flex_basis: px(0),
                                    min_width: px(0),
                                    flex_direction: FlexDirection::Column,
                                    overflow: Overflow::clip(),
                                    ..default()
                                },
                                ChooserList,
                            ));
                            body.spawn(Node {
                                width: percent(45),
                                flex_direction: FlexDirection::Column,
                                row_gap: px(8),
                                ..default()
                            })
                            .with_children(|preview| {
                                preview.spawn((
                                    Node {
                                        flex_grow: 1.0,
                                        min_height: px(0),
                                        justify_content: JustifyContent::Center,
                                        align_items: AlignItems::Center,
                                        ..default()
                                    },
                                    PreviewArea,
                                ));
                                preview.spawn((
                                    Text::new(""),
                                    font(SMALL_FONT_SIZE),
                                    TextColor(HINT_COLOR),
                                    PreviewCaption,
                                ));
                            });
                        });
                    // The overlay's keys below a thin rule, see
                    // `update_chooser_key_hints`.
                    panel.spawn((
                        Node {
                            height: px(1),
                            flex_shrink: 0.0,
                            ..default()
                        },
                        BackgroundColor(RULE_COLOR),
                    ));
                    panel.spawn((
                        Node {
                            flex_wrap: FlexWrap::Wrap,
                            column_gap: px(14),
                            row_gap: px(4),
                            flex_shrink: 0.0,
                            ..default()
                        },
                        ChooserKeyHints,
                    ));
                });
        });
}

/// Shows the keys of the open list at the bottom of the panel.
pub fn update_chooser_key_hints(
    mode: Res<State<Mode>>,
    keymap: Res<Keymap<ChoosingKey>>,
    grid: Query<Entity, With<ChooserKeyHints>>,
    mut shown: Local<Option<(Entity, List)>>,
    mut commands: Commands,
) {
    let Mode::Choosing(list) = *mode.get() else {
        return;
    };
    let Ok(grid) = grid.single() else {
        return;
    };
    // The grid entity is part of the key: the overlay is new each time it
    // opens.
    if *shown == Some((grid, list)) {
        return;
    }
    *shown = Some((grid, list));

    commands
        .entity(grid)
        .despawn_children()
        .with_children(|grid| {
            // Each list has its own way in and its own way across.
            let hints = keymap.hints_where(|action| match list {
                List::Packs => !matches!(action, ChoosingKey::Play | ChoosingKey::Packs),
                List::Levels => !matches!(action, ChoosingKey::Open | ChoosingKey::Levels),
            });
            for (key, action) in &hints {
                spawn_key_hint(grid, key, action);
            }
        });
}

/// The highlighted entry: the pack with its first level, or the level, with
/// the level's index.
fn highlighted<'a>(
    shown: List,
    selection: &Selection,
    packs: &LevelPacks,
    assets: &'a Assets<LevelPack>,
) -> Option<(&'a LevelPack, usize)> {
    let pack = assets.get(&packs.packs.get(selection.pack)?.handle)?;
    let index = match shown {
        List::Packs => 0,
        List::Levels => selection.level,
    };
    (index < pack.levels.len()).then_some((pack, index))
}

/// A level's title, unless it's just the number, as in many packs.
fn level_title(index: usize, level: &LevelIR) -> Option<&str> {
    level
        .title
        .as_deref()
        .filter(|title| *title != (index + 1).to_string())
}

fn box_count(level: &LevelIR) -> usize {
    level
        .tiles
        .iter()
        .filter(|tile| matches!(tile, Tile::Floor(Occupant::Box) | Tile::Goal(Occupant::Box)))
        .count()
}

/// Moving through the lists, opening a pack, playing a level, closing.
/// Movement keys repeat while held, at the system's key repeat rate.
#[allow(clippy::too_many_arguments)]
pub fn chooser_input(
    mut keys: Keys<ChoosingKey>,
    mode: Res<State<Mode>>,
    mut next_mode: ResMut<NextState<Mode>>,
    mut selection: ResMut<Selection>,
    packs: Res<LevelPacks>,
    assets: Res<Assets<LevelPack>>,
    current: Option<Res<CurrentLevel>>,
    mouse: (
        Res<ButtonInput<MouseButton>>,
        ResMut<ClickedRow>,
        MessageReader<MouseWheel>,
        Local<f32>,
    ),
    mut commands: Commands,
) {
    let Mode::Choosing(shown) = *mode.get() else {
        return;
    };
    let (buttons, mut clicked, mut wheel, mut wheel_rest) = mouse;
    // Presses from before the overlay opened or the list changed are still
    // queued, e.g. the arrow that last moved the player, and so are clicks.
    let presses = keys.presses();
    let clicked_row = clicked.0.take();
    let turned: isize = wheel
        .read()
        .map(|turn| wheel_rows(&mut wheel_rest, turn))
        .sum();
    let (presses, clicked_row, turned, back) = if mode.is_changed() {
        (Vec::new(), None, 0, false)
    } else {
        // The right button goes back, from the levels to the packs and from
        // the packs out of the overlay.
        let back = buttons.just_pressed(MouseButton::Right);
        (presses, clicked_row, turned, back)
    };
    let pressed = |action| presses.contains(&action);
    if back && shown == List::Packs {
        next_mode.set(Mode::Playing);
        return;
    }

    // Esc and Backspace first undo a typed number.
    if pressed(ChoosingKey::Close) {
        if selection.go_to.take().is_none() {
            next_mode.set(Mode::Playing);
        }
        return;
    }
    let backspace = pressed(ChoosingKey::Erase);
    let had_go_to = selection.go_to.is_some();
    if backspace && let Some(n) = selection.go_to {
        selection.go_to = Some(n / 10).filter(|&n| n > 0);
    }

    let len = match shown {
        List::Packs => packs.packs.len(),
        List::Levels => packs
            .packs
            .get(selection.pack)
            .and_then(|info| assets.get(&info.handle))
            .map_or(0, |pack| pack.levels.len()),
    };
    let page = selection.visible.max(1);

    let scroll = selection.scroll;
    let Selection {
        pack, level, go_to, ..
    } = &mut *selection;
    let cursor = match shown {
        List::Packs => pack,
        List::Levels => level,
    };
    for &press in &presses {
        let moved = match press {
            ChoosingKey::Up => cursor.saturating_sub(1),
            ChoosingKey::Down => *cursor + 1,
            ChoosingKey::PageUp => cursor.saturating_sub(page),
            ChoosingKey::PageDown => *cursor + page,
            ChoosingKey::First => 0,
            ChoosingKey::Last => len.saturating_sub(1),
            ChoosingKey::Digit(digit) => {
                *go_to = type_digit(*go_to, digit.into(), len);
                continue;
            }
            _ => continue,
        };
        *go_to = None;
        *cursor = moved;
    }
    if let Some(n) = *go_to {
        *cursor = n - 1;
    }
    if turned != 0 {
        *go_to = None;
        *cursor = cursor.saturating_add_signed(turned);
    }
    // A click highlights its row; a click on the highlighted row opens or
    // plays it, like Enter.
    let mut chosen = false;
    if let Some(row) = clicked_row {
        let index = scroll + row;
        if index < len {
            *go_to = None;
            chosen = index == *cursor;
            *cursor = index;
        }
    }
    *cursor = (*cursor).min(len.saturating_sub(1));

    match shown {
        List::Packs if pressed(ChoosingKey::Open) || pressed(ChoosingKey::Levels) || chosen => {
            // Back in the current pack, start at the current level.
            selection.level = match current.as_deref() {
                Some(current) if current.pack == selection.pack => current.level,
                _ => 0,
            };
            next_mode.set(selection.switch(List::Levels));
        }
        // Backspace with a typed number only removed a digit.
        List::Levels if pressed(ChoosingKey::Packs) || (backspace && !had_go_to) || back => {
            next_mode.set(selection.switch(List::Packs));
        }
        List::Levels if (pressed(ChoosingKey::Play) || chosen) && len > 0 => {
            commands.insert_resource(LoadLevel {
                pack: selection.pack,
                level: selection.level,
            });
            next_mode.set(Mode::Playing);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::type_digit;

    #[test]
    fn digits_build_the_number_to_jump_to() {
        let typed = |digits: &[usize], len| {
            digits
                .iter()
                .fold(None, |go_to, &digit| type_digit(go_to, digit, len))
        };
        assert_eq!(typed(&[1, 2, 3, 4], 1623), Some(1234));
        // Leading zeros and numbers past the end start over.
        assert_eq!(typed(&[0, 4], 1623), Some(4));
        assert_eq!(typed(&[2, 9], 25), Some(9));
        assert_eq!(typed(&[1, 0], 25), Some(10));
        // A digit that can't be in a short list is ignored.
        assert_eq!(typed(&[7], 5), None);
        assert_eq!(typed(&[3, 7], 5), Some(3));
    }
}
