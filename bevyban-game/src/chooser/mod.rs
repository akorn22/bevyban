//! The overlay for picking a pack or a level, shown while `Mode::Choosing`:
//! a list on the left and a drawing of the highlighted level on the right.

pub mod list;
pub mod preview;

use crate::hud::hints::{chooser_key_hints, spawn_key_hint};
use crate::hud::{FONT_SIZE, HINT_COLOR, HudBar, SMALL_FONT_SIZE};
use crate::level::{CurrentLevel, LevelPack, LevelPacks, LoadLevel, load_level};
use crate::mode::{Choosing, List, Mode};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevyban_core::LevelIR;
use bevyban_core::level::{Occupant, Tile};
use list::{ChooserList, update_chooser};
use preview::{PreviewArea, PreviewCaption, update_preview};

pub struct ChooserPlugin;

impl Plugin for ChooserPlugin {
    fn build(&self, app: &mut App) {
        app.add_computed_state::<Choosing>()
            .init_resource::<Selection>()
            .add_systems(OnEnter(Choosing), spawn_chooser)
            .add_systems(
                Update,
                (
                    chooser_input.before(load_level),
                    update_chooser,
                    update_preview,
                    update_chooser_key_hints,
                    fit_chooser,
                )
                    .chain()
                    .run_if(in_state(Choosing)),
            );
    }
}

const BACKDROP_COLOR: Color = Color::srgba(0.0, 0.0, 0.0, 0.8);
const PANEL_COLOR: Color = Color::srgb(0.12, 0.12, 0.14);
/// The line between the panel's content and its key hints.
const RULE_COLOR: Color = Color::srgb(0.2, 0.2, 0.24);
/// Space between the panel and the HUD bars or window edges.
const PANEL_MARGIN: f32 = 12.0;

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

/// Keeps the panel between the HUD bars, whose heights change with the
/// window (the bottom one wraps), so it never covers them.
pub fn fit_chooser(
    bars: Query<(&HudBar, &ComputedNode)>,
    mut backdrop: Query<&mut Node, With<ChooserBackdrop>>,
) {
    let Ok(mut node) = backdrop.single_mut() else {
        return;
    };
    let (mut top, mut bottom) = (px(PANEL_MARGIN), px(PANEL_MARGIN));
    for (bar, computed) in &bars {
        let height = px(computed.size().y * computed.inverse_scale_factor() + PANEL_MARGIN);
        match bar {
            HudBar::Top => top = height,
            HudBar::Bottom => bottom = height,
            // The analysis panel is hidden while choosing.
            HudBar::Right => {}
        }
    }
    // Only write on change, so change detection stays quiet.
    if node.padding.top != top || node.padding.bottom != bottom {
        node.padding.top = top;
        node.padding.bottom = bottom;
    }
}

/// Shows the keys of the open list at the bottom of the panel.
pub fn update_chooser_key_hints(
    mode: Res<State<Mode>>,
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
            for &(key, action) in chooser_key_hints(list) {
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

/// A level's title, unless it's just its number, as in many packs.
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

/// A move through the list: steps, or to an end.
enum Step {
    Up(usize),
    Down(usize),
    First,
    Last,
}

/// What a key press in the overlay does to the cursor.
enum Press {
    Step(Step),
    Digit(usize),
}

/// Moving through the lists, opening a pack, playing a level, closing.
/// Movement keys repeat while held, at the system's key repeat rate.
#[allow(clippy::too_many_arguments)]
pub fn chooser_input(
    keyboard: Res<ButtonInput<KeyCode>>,
    keys: Res<ButtonInput<Key>>,
    mut key_events: MessageReader<KeyboardInput>,
    mode: Res<State<Mode>>,
    mut next_mode: ResMut<NextState<Mode>>,
    mut selection: ResMut<Selection>,
    packs: Res<LevelPacks>,
    assets: Res<Assets<LevelPack>>,
    current: Option<Res<CurrentLevel>>,
    mut commands: Commands,
) {
    let Mode::Choosing(shown) = *mode.get() else {
        return;
    };
    // Presses from before the overlay opened or the list changed are still
    // queued, e.g. the arrow that last moved the player.
    let fresh = mode.is_changed();

    // Esc and Backspace first undo a typed number.
    if keyboard.just_pressed(KeyCode::Escape) {
        if selection.go_to.take().is_none() {
            next_mode.set(Mode::Playing);
        }
        return;
    }
    let backspace = keyboard.just_pressed(KeyCode::Backspace);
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

    let presses: Vec<Press> = key_events
        .read()
        .filter(|event| event.state == ButtonState::Pressed && !fresh)
        .filter_map(|event| match (&event.key_code, &event.logical_key) {
            (KeyCode::ArrowUp, _) => Some(Press::Step(Step::Up(1))),
            (KeyCode::ArrowDown, _) => Some(Press::Step(Step::Down(1))),
            (KeyCode::PageUp, _) => Some(Press::Step(Step::Up(page))),
            (KeyCode::PageDown, _) => Some(Press::Step(Step::Down(page))),
            (KeyCode::Home, _) => Some(Press::Step(Step::First)),
            (KeyCode::End, _) => Some(Press::Step(Step::Last)),
            (_, Key::Character(c)) if c.eq_ignore_ascii_case("k") => Some(Press::Step(Step::Up(1))),
            (_, Key::Character(c)) if c.eq_ignore_ascii_case("j") => {
                Some(Press::Step(Step::Down(1)))
            }
            // Held digits don't repeat: "1111" by accident is no help.
            (_, Key::Character(c)) if !event.repeat => {
                let digit = c.parse::<usize>().ok().filter(|_| c.len() == 1)?;
                Some(Press::Digit(digit))
            }
            _ => None,
        })
        .collect();

    let Selection {
        pack, level, go_to, ..
    } = &mut *selection;
    let cursor = match shown {
        List::Packs => pack,
        List::Levels => level,
    };
    for press in presses {
        match press {
            Press::Step(step) => {
                *go_to = None;
                *cursor = match step {
                    Step::Up(n) => cursor.saturating_sub(n),
                    Step::Down(n) => *cursor + n,
                    Step::First => 0,
                    Step::Last => len.saturating_sub(1),
                };
            }
            Press::Digit(digit) => *go_to = type_digit(*go_to, digit, len),
        }
    }
    if let Some(n) = *go_to {
        *cursor = n - 1;
    }
    *cursor = (*cursor).min(len.saturating_sub(1));

    let enter = keyboard.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]);
    let typed = |c: char| crate::input::typed(&keys, c);
    match shown {
        List::Packs if enter || typed('g') => {
            // Back in the current pack, start at the current level.
            selection.level = match current.as_deref() {
                Some(current) if current.pack == selection.pack => current.level,
                _ => 0,
            };
            next_mode.set(selection.switch(List::Levels));
        }
        // Backspace with a typed number only removed a digit.
        List::Levels if typed('p') || (backspace && !had_go_to) => {
            next_mode.set(selection.switch(List::Packs));
        }
        List::Levels if enter && len > 0 => {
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
