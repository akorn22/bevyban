//! Pushing boxes with the keyboard: `F` puts a label on every box the player
//! can push, typing one picks that box and labels the cells it can go to, and
//! typing one of those pushes it there and labels the boxes again.

use crate::board::{Grid, TILE_SIZE, Z_WALL};
use crate::hud::camera::TilePixels;
use crate::hud::hints::KEYCAP_TEXT_DROP;
use crate::hud::{ADVANCE_OF_FONT, FONT_SIZE, LINE_OF_FONT};
use crate::keymap::{Keys, LabelsKey, PlayingKey};
use crate::level::{History, LevelRoot, StaticLevel};
use crate::look::palette::{LABEL_COLOR, LABEL_TYPED_COLOR, PICK_COLOR};
use crate::look::pieces::rounded_rect;
use crate::mode::{Mode, Pick};
use crate::pick::{AfterMove, PickedBox, PickedWith};
use crate::replay::{Playback, ReplayKind, ReplaySpeed};
use bevy::input::keyboard::Key;
use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::window::PrimaryWindow;
use bevyban_core::Pos;
use bevyban_core::pathing::pushable_boxes;

/// The letters labels are made of: the home row first, then the top row,
/// both without the letters that mean something else. `f` closes the labels,
/// and `y` and `z` swap places between QWERTY and QWERTZ.
pub const ALPHABET: [char; 17] = [
    'a', 's', 'd', 'g', 'h', 'j', 'k', 'l', 'q', 'w', 'e', 'r', 't', 'u', 'i', 'o', 'p',
];

/// `count` labels from `ALPHABET`, none a prefix of another, the shortest
/// first. Letters are turned into two-letter prefixes, and those into
/// three-letter ones, only as far as needed, so most labels stay one letter.
/// see: https://github.com/philc/vimium/blob/master/content_scripts/link_hints.js
fn hint_labels(count: usize) -> Vec<String> {
    let mut labels = vec![String::new()];
    let mut expanded = 0;
    while labels.len() - expanded < count || labels.len() == 1 {
        let prefix = labels[expanded].clone();
        expanded += 1;
        labels.extend(ALPHABET.iter().map(|&c| format!("{prefix}{c}")));
    }
    labels.drain(..expanded);
    labels.truncate(count);
    labels
}

/// Labels on cells while choosing a box or a target by keyboard, and what's
/// typed of them so far.
#[derive(Resource, Debug)]
pub struct Labels {
    cells: Vec<(Pos, String)>,
    typed: String,
}

impl Labels {
    /// Labels `cells`, the first ones with the shortest labels.
    fn new(cells: impl ExactSizeIterator<Item = Pos>) -> Self {
        let labels = hint_labels(cells.len());
        Self {
            cells: cells.zip(labels).collect(),
            typed: String::new(),
        }
    }

    /// Types `c`, returning the cell once its whole label is typed. A letter
    /// that no label continues with is ignored.
    fn type_char(&mut self, c: char) -> Option<Pos> {
        let typed = format!("{}{c}", self.typed);
        if !self
            .cells
            .iter()
            .any(|(_, label)| label.starts_with(&typed))
        {
            return None;
        }
        self.typed = typed;
        self.cells
            .iter()
            .find(|(_, label)| *label == self.typed)
            .map(|&(cell, _)| cell)
    }

    fn backspace(&mut self) {
        self.typed.pop();
    }

    /// The labels that start with what's typed, split into the typed part
    /// and the rest.
    fn shown(&self) -> impl Iterator<Item = (Pos, &str, &str)> {
        self.cells.iter().filter_map(|(cell, label)| {
            let rest = label.strip_prefix(&self.typed)?;
            Some((*cell, self.typed.as_str(), rest))
        })
    }
}

/// Labels the boxes the player can push, nearest first; with none, or once
/// the level is solved, there's nothing to choose.
pub fn label_boxes(
    static_lvl: Res<StaticLevel>,
    history: Res<History>,
    mut pick: ResMut<NextState<Pick>>,
    mut commands: Commands,
) {
    let state = history.current().to_move_state(&static_lvl);
    let solved = state.is_solved(&static_lvl);
    let boxes = pushable_boxes(&static_lvl, &state.boxes, state.player);
    if solved || boxes.is_empty() {
        info!("No box to push");
        pick.set(Pick::Nothing);
        return;
    }
    commands.insert_resource(Labels::new(boxes.into_iter().map(|(cell, _)| cell)));
}

/// Labels the cells a box picked by keyboard can go to, cheapest first.
pub fn label_targets(picked: Res<PickedBox>, mut commands: Commands) {
    if picked.with != PickedWith::Keyboard {
        commands.remove_resource::<Labels>();
        return;
    }
    let mut targets: Vec<_> = picked
        .paths
        .targets()
        .filter(|&cell| cell != picked.at)
        .filter_map(|cell| Some((picked.paths.cost(cell)?, cell)))
        .collect();
    targets.sort_by_key(|&(cost, cell)| (cost, cell.0));
    commands.insert_resource(Labels::new(targets.into_iter().map(|(_, cell)| cell)));
}

pub fn remove_labels(mut commands: Commands) {
    commands.remove_resource::<Labels>();
}

/// `F` starts choosing a box by keyboard.
pub fn start_hints(keys: Keys<PlayingKey>, mut pick: ResMut<NextState<Pick>>) {
    if keys.just(PlayingKey::Push) {
        pick.set(Pick::Boxes);
    }
}

/// Typing labels: a box's label picks it, a target's label pushes the picked
/// box there. Backspace takes a letter back, Esc leaves the box labels, and
/// `F` closes the labels altogether.
#[allow(clippy::too_many_arguments)]
pub fn type_label(
    label_keys: Keys<LabelsKey>,
    keys: Res<ButtonInput<Key>>,
    static_lvl: Res<StaticLevel>,
    history: Res<History>,
    picking: Res<State<Pick>>,
    picked: Option<Res<PickedBox>>,
    speed: Res<ReplaySpeed>,
    mut labels: ResMut<Labels>,
    mut pick: ResMut<NextState<Pick>>,
    mut mode: ResMut<NextState<Mode>>,
    mut commands: Commands,
) {
    // Back from a box's targets is `drop_pick`'s.
    let leaving = *picking.get() == Pick::Boxes && label_keys.just(LabelsKey::Back);
    if leaving || label_keys.just(LabelsKey::Close) {
        pick.set(Pick::Nothing);
        return;
    }
    if label_keys.just(LabelsKey::Erase) {
        labels.backspace();
    }
    let mut chosen = None;
    for key in keys.get_just_pressed() {
        if let Key::Character(text) = key {
            let mut chars = text.chars();
            if let (Some(c), None) = (chars.next(), chars.next())
                && ALPHABET.contains(&c.to_ascii_lowercase())
            {
                chosen = chosen.or(labels.type_char(c.to_ascii_lowercase()));
            }
        }
    }
    let Some(cell) = chosen else {
        return;
    };

    match (picking.get(), picked) {
        (Pick::Boxes, _) => {
            let state = history.current().to_move_state(&static_lvl);
            commands.insert_resource(PickedBox::new(
                &static_lvl,
                state,
                cell,
                PickedWith::Keyboard,
            ));
            pick.set(Pick::Box);
        }
        (Pick::Box, Some(picked)) => {
            let Some(path) = picked.paths.path_to(&static_lvl, cell) else {
                return;
            };
            let kind = ReplayKind::Move {
                then: AfterMove::LabelBoxes,
            };
            commands.insert_resource(Playback::new(path, kind, &speed));
            mode.set(Mode::Replaying);
        }
        _ => {}
    }
}

/// A label on the board: its keycap, with the text on it.
#[derive(Component)]
pub struct LabelMark;

/// The keycap's padding left and right of the text and its corner radius,
/// in UI units, like the keycaps in the hints.
const KEYCAP_PADDING: f32 = 4.0;
const KEYCAP_CORNER: f32 = 3.0;

/// Where a label of `chars` characters goes on its cell: a keycap centered on
/// the cell, in physical pixels from the cell's top left corner, which is on
/// a pixel. Labels are as big as the HUD's text, whatever the tile size.
#[derive(Debug, PartialEq)]
struct Keycap {
    /// In window pixels, which text is laid out in.
    font_size: f32,
    /// The keycap's top left corner and size, in whole pixels.
    at: Vec2,
    size: Vec2,
    corner: f32,
    /// The text's top left corner, on a whole pixel so it stays sharp. Like
    /// on the hints' keycaps, it's moved down to center the letters.
    text_at: Vec2,
}

impl Keycap {
    fn new(chars: usize, tile: f32, pixels: f32, ui_scale: f32) -> Self {
        let font_size = FONT_SIZE * ui_scale;
        let font = font_size * pixels;
        let padding = (KEYCAP_PADDING * ui_scale * pixels).round();
        let size = Vec2::new(
            chars as f32 * ADVANCE_OF_FONT * font + 2.0 * padding,
            LINE_OF_FONT * font,
        )
        .round();
        let at = ((Vec2::splat(tile) - size) / 2.0).round();
        let drop = (font * KEYCAP_TEXT_DROP).round();
        Keycap {
            font_size,
            at,
            size,
            corner: KEYCAP_CORNER * ui_scale * pixels,
            text_at: at + Vec2::new(padding, drop),
        }
    }
}

/// Draws the labels as keycaps, the typed part faded, and only those that
/// can still be typed. They're on the board, so the camera moves them with
/// it, but they're as big as the HUD's text, so they're rebuilt when the
/// tile size or the UI scale changes.
#[allow(clippy::too_many_arguments)]
pub fn show_labels(
    labels: Res<Labels>,
    static_lvl: Res<StaticLevel>,
    tile_pixels: Res<TilePixels>,
    ui_scale: Res<UiScale>,
    window: Query<&Window, With<PrimaryWindow>>,
    marks: Query<Entity, With<LabelMark>>,
    root: Query<Entity, With<LevelRoot>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut commands: Commands,
) {
    for mark in &marks {
        commands.entity(mark).despawn();
    }
    let (Ok(window), Ok(root)) = (window.single(), root.single()) else {
        return;
    };
    let pixels = window.scale_factor();
    let tile = tile_pixels.0;
    // World units per physical pixel, and text's scale: it's drawn at
    // window pixels per unit, so it's scaled down by the camera's zoom to
    // keep one texel per physical pixel.
    let per_pixel = TILE_SIZE / tile;
    let text_scale = Vec3::splat(per_pixel * pixels);
    // From physical pixels down and right from a cell's top left corner to
    // world units.
    let world = |offset: Vec2| Vec2::new(offset.x, -offset.y) * per_pixel;
    let grid = Grid::of(&static_lvl);
    let color = materials.add(PICK_COLOR);
    commands.entity(root).with_children(|board| {
        for (cell, typed, rest) in labels.shown() {
            let chars = typed.chars().count() + rest.chars().count();
            let keycap = Keycap::new(chars, tile, pixels, ui_scale.0);
            let corner = grid.center(cell) + Vec2::new(-TILE_SIZE / 2.0, TILE_SIZE / 2.0);
            let center = corner + world(keycap.at + keycap.size / 2.0);
            let text_at = corner + world(keycap.text_at) - center;
            board
                .spawn((
                    LabelMark,
                    Mesh2d(meshes.add(rounded_rect(
                        keycap.size / 2.0 * per_pixel,
                        keycap.corner * per_pixel,
                    ))),
                    MeshMaterial2d(color.clone()),
                    // Over everything, the overlay too.
                    Transform::from_translation(center.extend(Z_WALL + 0.8)),
                ))
                .with_children(|label| {
                    let font = || TextFont {
                        font_size: FontSize::Px(keycap.font_size),
                        ..default()
                    };
                    // The typed part faded.
                    label
                        .spawn((
                            Text2d::new(typed),
                            font(),
                            TextColor(LABEL_TYPED_COLOR),
                            Anchor::TOP_LEFT,
                            Transform::from_translation(text_at.extend(0.01))
                                .with_scale(text_scale),
                        ))
                        .with_child((TextSpan::new(rest), font(), TextColor(LABEL_COLOR)));
                });
        }
    });
}

pub fn hide_labels(marks: Query<Entity, With<LabelMark>>, mut commands: Commands) {
    for mark in &marks {
        commands.entity(mark).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::{ALPHABET, Keycap, Labels, hint_labels};
    use bevy::math::Vec2;
    use bevyban_core::Pos;

    #[test]
    fn few_labels_are_single_letters() {
        assert_eq!(hint_labels(3), vec!["a", "s", "d"]);
        assert_eq!(hint_labels(ALPHABET.len()).len(), ALPHABET.len());
        assert!(hint_labels(ALPHABET.len()).iter().all(|l| l.len() == 1));
    }

    #[test]
    fn labels_are_prefix_free_and_shortest_first() {
        for count in [1, 16, 17, 18, 40, 289, 290, 600] {
            let labels = hint_labels(count);
            assert_eq!(labels.len(), count);
            assert!(labels.windows(2).all(|w| w[0].len() <= w[1].len()));
            for (i, a) in labels.iter().enumerate() {
                for (j, b) in labels.iter().enumerate() {
                    assert!(i == j || !b.starts_with(a.as_str()), "{a} and {b}");
                }
            }
        }
        // One more than there are letters: one letter becomes a prefix, the
        // others stay single.
        let labels = hint_labels(ALPHABET.len() + 1);
        assert_eq!(
            labels.iter().filter(|l| l.len() == 1).count(),
            ALPHABET.len() - 1
        );
        assert!(labels.iter().all(|label| !label.contains('f')));
    }

    #[test]
    fn typing_completes_a_label() {
        let cells = (0..18).map(Pos);
        let mut labels = Labels::new(cells);
        // "s" is a single letter, "a" starts "aa" and "as", the last two.
        assert_eq!(labels.type_char('a'), None);
        assert_eq!(labels.shown().count(), 2);
        // No label continues with "z".
        assert_eq!(labels.type_char('z'), None);
        assert_eq!(labels.type_char('s'), Some(Pos(17)));
    }

    #[test]
    fn backspace_takes_a_letter_back() {
        let mut labels = Labels::new((0..18).map(Pos));
        labels.type_char('a');
        labels.backspace();
        assert_eq!(labels.shown().count(), 18);
        assert_eq!(labels.type_char('s'), Some(Pos(0)));
    }

    #[test]
    fn keycaps_are_whole_pixels_centered_on_their_cell() {
        for (chars, tile, pixels, ui_scale) in [
            (1, 48.0, 1.0, 1.0),
            (2, 37.0, 1.25, 1.5),
            (3, 20.0, 2.0, 1.0),
        ] {
            let keycap = Keycap::new(chars, tile, pixels, ui_scale);
            for v in [keycap.at, keycap.size, keycap.text_at] {
                assert_eq!(v, v.round(), "{keycap:?}");
            }
            let off_center = keycap.at * 2.0 + keycap.size - Vec2::splat(tile);
            assert!(off_center.abs().max_element() <= 1.0, "{keycap:?}");
        }
        // More letters, a wider keycap of the same height.
        let (one, two) = (
            Keycap::new(1, 48.0, 1.0, 1.0),
            Keycap::new(2, 48.0, 1.0, 1.0),
        );
        assert!(two.size.x > one.size.x);
        assert_eq!(two.size.y, one.size.y);
    }
}
