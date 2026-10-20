//! The list of packs or levels. Lists can be long (Sven has 1623 levels), so
//! the overlay only has row entities for the rows that fit and fills them
//! with the part of the list scrolled into view.

use super::preview::{PreviewCaption, level_caption, pack_caption};
use super::{ChooserTitle, Selection, box_count, font, highlighted, level_title};
use crate::hud::{CURSOR_COLOR, HINT_COLOR, SEPARATOR, SMALL_FONT_SIZE};
use crate::level::{LevelPack, LevelPacks};
use crate::mode::{List, Mode};
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::picking::events::PointerPress;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevyban_core::LevelIR;

const ROW_HEIGHT: f32 = 22.0;

/// The part of the overlay the rows go into.
#[derive(Component)]
pub struct ChooserList;

/// The `n`th row in view.
#[derive(Component)]
pub struct ChooserRow(usize);

/// The row in view the left button was last pressed on, for
/// `chooser_input`, which takes it.
#[derive(Resource, Debug, Default)]
pub struct ClickedRow(pub Option<usize>);

/// Whole rows to move for a turn of the mouse wheel, keeping what's left of
/// a row in `rest` for the next turn. Turning down moves down.
pub fn wheel_rows(rest: &mut f32, wheel: &MouseWheel) -> isize {
    *rest -= match wheel.unit {
        MouseScrollUnit::Line => wheel.y,
        MouseScrollUnit::Pixel => wheel.y / ROW_HEIGHT,
    };
    let rows = rest.trunc();
    *rest -= rows;
    rows as isize
}

/// The text of a row's cell.
#[derive(Component)]
pub struct ChooserCell {
    row: usize,
    column: Column,
}

#[derive(Clone, Copy)]
enum Column {
    Number,
    Name,
    /// Box count of a level, level count of a pack.
    Count,
}

fn spawn_row(list: &mut ChildSpawnerCommands, row: usize) {
    let columns = [
        (Column::Number, px(48), HINT_COLOR),
        (Column::Name, Val::Auto, Color::WHITE),
        (Column::Count, px(90), HINT_COLOR),
    ];

    list.spawn((
        Node {
            height: px(ROW_HEIGHT),
            flex_shrink: 0.0,
            column_gap: px(12),
            padding: UiRect::horizontal(px(8)),
            align_items: AlignItems::Center,
            border_radius: BorderRadius::all(px(3)),
            ..default()
        },
        BackgroundColor(Color::NONE),
        ChooserRow(row),
    ))
    // Clicks on the cells bubble up to the row.
    .observe(
        move |press: On<PointerPress>, mut clicked: ResMut<ClickedRow>| {
            if press.button == PointerButton::Primary {
                clicked.0 = Some(row);
            }
        },
    )
    .with_children(|cells| {
        for (column, width, color) in columns {
            let name = matches!(column, Column::Name);
            // Text isn't clipped by its own node, only by a parent's.
            cells
                .spawn(Node {
                    width,
                    flex_grow: if name { 1.0 } else { 0.0 },
                    flex_shrink: if name { 1.0 } else { 0.0 },
                    min_width: px(0),
                    // Numbers line up on the right.
                    justify_content: if name {
                        JustifyContent::FlexStart
                    } else {
                        JustifyContent::FlexEnd
                    },
                    overflow: Overflow::clip(),
                    ..default()
                })
                .with_child((
                    Text::new(""),
                    font(SMALL_FONT_SIZE),
                    TextColor(color),
                    TextLayout::no_wrap(),
                    ChooserCell { row, column },
                ));
        }
    });
}

/// Fits the rows to the overlay's height, scrolls the highlighted entry into
/// view and fills the rows and the caption.
#[allow(clippy::too_many_arguments, clippy::complexity)]
pub fn update_chooser(
    mode: Res<State<Mode>>,
    mut selection: ResMut<Selection>,
    packs: Res<LevelPacks>,
    assets: Res<Assets<LevelPack>>,
    list: Query<(Entity, &ComputedNode), With<ChooserList>>,
    mut rows: Query<(Entity, &ChooserRow, &mut BackgroundColor)>,
    // Title, caption and row cells, all text.
    mut texts: ParamSet<(
        Query<&mut Text, With<ChooserTitle>>,
        Query<&mut Text, With<PreviewCaption>>,
        Query<(&ChooserCell, &mut Text)>,
    )>,
    mut commands: Commands,
) {
    let Mode::Choosing(shown) = *mode.get() else {
        return;
    };
    let Ok((list_entity, list_node)) = list.single() else {
        return;
    };

    let info = packs.packs.get(selection.pack);
    let pack = info.and_then(|info| assets.get(&info.handle));
    let (len, cursor) = match shown {
        List::Packs => (packs.packs.len(), selection.pack),
        List::Levels => (pack.map_or(0, |p| p.levels.len()), selection.level),
    };

    if let Ok(mut title) = texts.p0().single_mut() {
        let text = match (shown, info, pack) {
            (List::Packs, _, _) => format!("Level packs{SEPARATOR}{len}"),
            (List::Levels, Some(info), Some(_)) => format!("{}{SEPARATOR}{len} levels", info.name),
            (List::Levels, Some(info), None) => format!("{}{SEPARATOR}loading...", info.name),
            (List::Levels, None, _) => String::new(),
        };
        let go_to = selection
            .go_to
            .map(|n| format!("{SEPARATOR}go to {n}"))
            .unwrap_or_default();
        set_text(&mut title, text + &go_to);
    }

    if let Ok(mut caption) = texts.p1().single_mut() {
        let text = match (shown, info, highlighted(shown, &selection, &packs, &assets)) {
            (List::Packs, Some(info), Some((pack, _))) => pack_caption(&info.name, pack),
            (List::Levels, _, Some((pack, index))) => level_caption(index, &pack.levels[index]),
            _ => String::new(),
        };
        set_text(&mut caption, text);
    }

    // Rows that fit, once the list has a size.
    let height = list_node.size().y * list_node.inverse_scale_factor();
    selection.visible = ((height / ROW_HEIGHT).floor() as usize).max(1);
    let wanted = selection.visible.min(len);

    selection.scroll = scroll_for(cursor, selection.scroll, selection.visible, len);

    let existing = rows.iter().count();
    for (entity, row, _) in &rows {
        if row.0 >= wanted {
            commands.entity(entity).despawn();
        }
    }
    if existing < wanted {
        commands.entity(list_entity).with_children(|list| {
            for row in existing..wanted {
                spawn_row(list, row);
            }
        });
    }

    for (_, row, mut background) in &mut rows {
        let color = if selection.scroll + row.0 == cursor {
            CURSOR_COLOR
        } else {
            Color::NONE
        };
        if background.0 != color {
            background.0 = color;
        }
    }

    for (cell, mut text) in &mut texts.p2() {
        let index = selection.scroll + cell.row;
        let value = match shown {
            List::Packs => packs.packs.get(index).map(|info| {
                let pack = assets.get(&info.handle);
                pack_cell(cell.column, index, &info.name, pack)
            }),
            List::Levels => pack
                .and_then(|pack| pack.levels.get(index))
                .map(|level| level_cell(cell.column, index, level)),
        };
        set_text(&mut text, value.unwrap_or_default());
    }
}

/// Rows kept in view above and below the cursor, like vim's `scrolloff`.
pub const SCROLL_MARGIN: usize = 3;

/// The first row in view once the cursor moved: scrolls as little as
/// possible while keeping `SCROLL_MARGIN` rows around the cursor, except at
/// the ends of the list.
pub fn scroll_for(cursor: usize, scroll: usize, visible: usize, len: usize) -> usize {
    // Short lists get a smaller margin, so the cursor always fits.
    let margin = SCROLL_MARGIN.min(visible.saturating_sub(1) / 2);
    let lowest = (cursor + margin + 1).saturating_sub(visible);
    let highest = cursor.saturating_sub(margin);
    scroll
        .clamp(lowest, highest)
        .min(len.saturating_sub(visible))
}

/// Writes only on change, so text layout isn't redone every frame.
fn set_text(text: &mut Text, value: String) {
    if text.0 != value {
        text.0 = value;
    }
}

fn pack_cell(column: Column, index: usize, name: &str, pack: Option<&LevelPack>) -> String {
    match column {
        Column::Number => (index + 1).to_string(),
        Column::Name => name.to_owned(),
        Column::Count => pack.map_or_else(
            || "...".to_string(),
            |pack| format!("{} levels", pack.levels.len()),
        ),
    }
}

fn level_cell(column: Column, index: usize, level: &LevelIR) -> String {
    match column {
        Column::Number => (index + 1).to_string(),
        Column::Name => level_title(index, level).unwrap_or_default().to_owned(),
        Column::Count => format!("{} boxes", box_count(level)),
    }
}

#[cfg(test)]
mod tests {
    use super::{ROW_HEIGHT, scroll_for, wheel_rows};
    use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
    use bevy::input::touch::TouchPhase;
    use bevy::prelude::Entity;

    fn turn(unit: MouseScrollUnit, y: f32) -> MouseWheel {
        MouseWheel {
            unit,
            x: 0.0,
            y,
            window: Entity::PLACEHOLDER,
            phase: TouchPhase::Moved,
        }
    }

    #[test]
    fn the_wheel_moves_whole_rows() {
        let mut rest = 0.0;
        // A notch down is a row down.
        assert_eq!(wheel_rows(&mut rest, &turn(MouseScrollUnit::Line, -1.0)), 1);
        assert_eq!(wheel_rows(&mut rest, &turn(MouseScrollUnit::Line, 2.0)), -2);
        // Touchpads send pixels: half a row waits for the other half.
        let half = turn(MouseScrollUnit::Pixel, -ROW_HEIGHT / 2.0);
        assert_eq!(wheel_rows(&mut rest, &half), 0);
        assert_eq!(wheel_rows(&mut rest, &half), 1);
    }

    #[test]
    fn scrolling_keeps_rows_around_the_cursor() {
        // 20 rows in view: moving down to row 18 (index 17) already shows
        // row 21.
        assert_eq!(scroll_for(16, 0, 20, 100), 0);
        assert_eq!(scroll_for(17, 0, 20, 100), 1);
        // Moving back up scrolls once 3 rows are left above.
        assert_eq!(scroll_for(13, 10, 20, 100), 10);
        assert_eq!(scroll_for(12, 10, 20, 100), 9);
    }

    #[test]
    fn the_cursor_reaches_the_ends_of_the_list() {
        assert_eq!(scroll_for(0, 5, 20, 100), 0);
        assert_eq!(scroll_for(99, 0, 20, 100), 80);
        // A list that fits never scrolls.
        assert_eq!(scroll_for(9, 0, 20, 10), 0);
    }

    #[test]
    fn short_views_shrink_the_margin() {
        assert_eq!(scroll_for(5, 0, 1, 100), 5);
        assert_eq!(scroll_for(5, 0, 3, 100), 4);
    }
}
