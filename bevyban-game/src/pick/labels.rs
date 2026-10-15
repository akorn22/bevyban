//! Pushing boxes with the keyboard: `F` puts a label on every box the player
//! can push, typing one picks that box and labels the cells it can go to, and
//! typing one of those pushes it there and labels the boxes again.

use crate::board::{Grid, TILE_SIZE};
use crate::hud::FONT_SIZE;
use crate::hud::camera::TilePixels;
use crate::hud::hints::KEYCAP_TEXT_DROP;
use crate::keymap::{Keys, LabelsKey, PlayingKey};
use crate::level::{History, StaticLevel};
use crate::look::palette::{LABEL_COLOR, LABEL_TYPED_COLOR, PICK_COLOR};
use crate::mode::{Mode, Pick};
use crate::pick::mouse::Cursor;
use crate::pick::{AfterMove, PickedBox, PickedWith};
use crate::replay::{Playback, ReplayKind, ReplaySpeed};
use bevy::input::keyboard::Key;
use bevy::prelude::*;
use bevyban_core::Pos;
use bevyban_solver::pathing::pushable_boxes;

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
    let solved = state
        .boxes
        .ones()
        .all(|cell| static_lvl.goals.contains(cell));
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

/// The UI layer the labels are drawn on.
#[derive(Component)]
pub struct LabelLayer;

/// A label's box over its cell, placed by `place_labels`.
#[derive(Component)]
pub struct LabelAt(Pos);

/// Draws the labels as keycaps, the typed part faded, and only those that
/// can still be typed.
pub fn show_labels(
    labels: Res<Labels>,
    layers: Query<Entity, With<LabelLayer>>,
    mut commands: Commands,
) {
    for layer in &layers {
        commands.entity(layer).despawn();
    }
    let font = || TextFont {
        font_size: FontSize::Px(FONT_SIZE),
        ..default()
    };
    commands
        .spawn((
            LabelLayer,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
        ))
        .with_children(|layer| {
            for (cell, typed, rest) in labels.shown() {
                layer
                    .spawn((
                        LabelAt(cell),
                        Node {
                            position_type: PositionType::Absolute,
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ))
                    .with_children(|label| {
                        label
                            .spawn((
                                Node {
                                    padding: UiRect::axes(px(4), px(0)),
                                    border_radius: BorderRadius::all(px(3)),
                                    ..default()
                                },
                                BackgroundColor(PICK_COLOR),
                            ))
                            .with_children(|cap| {
                                // The typed part faded.
                                cap.spawn((
                                    Text::new(typed),
                                    font(),
                                    TextColor(LABEL_TYPED_COLOR),
                                    // See `spawn_key_hint`.
                                    Node {
                                        top: px(FONT_SIZE * KEYCAP_TEXT_DROP),
                                        ..default()
                                    },
                                ))
                                .with_child((
                                    TextSpan::new(rest),
                                    font(),
                                    TextColor(LABEL_COLOR),
                                ));
                            });
                    });
            }
        });
}

/// Puts each label's box over its cell, every frame, since the camera moves
/// the board when the window changes.
pub fn place_labels(
    cursor: Cursor,
    static_lvl: Res<StaticLevel>,
    tile_pixels: Res<TilePixels>,
    ui_scale: Res<UiScale>,
    mut labels: Query<(&LabelAt, &mut Node)>,
) {
    let Some((window, camera, camera_transform)) = cursor.parts() else {
        return;
    };
    // From physical pixels, and from logical ones, to UI units.
    let tile = tile_pixels.0 / window.scale_factor() / ui_scale.0;
    let grid = Grid::of(&static_lvl);
    for (LabelAt(cell), mut node) in &mut labels {
        let corner = grid.at(*cell, 0.0) + Vec3::new(-TILE_SIZE / 2.0, TILE_SIZE / 2.0, 0.0);
        let Ok(corner) = camera.world_to_viewport(camera_transform, corner) else {
            continue;
        };
        let corner = corner / ui_scale.0;
        let (left, top, size) = (px(corner.x), px(corner.y), px(tile));
        if node.left != left || node.top != top || node.width != size {
            node.left = left;
            node.top = top;
            node.width = size;
            node.height = size;
        }
    }
}

pub fn hide_labels(layers: Query<Entity, With<LabelLayer>>, mut commands: Commands) {
    for layer in &layers {
        commands.entity(layer).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::{ALPHABET, Labels, hint_labels};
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
}
