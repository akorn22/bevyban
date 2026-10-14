//! The overlay for picking a pack or a level, shown while `Mode::Choosing`:
//! a list on the left and a drawing of the highlighted level on the right.
//!
//! Lists can be long (Sven has 1623 levels), so the overlay only has row
//! entities for the rows that fit and fills them with the part of the list
//! scrolled into view.

use crate::components::HudBar;
use crate::loader::LevelPack;
use crate::look::{
    BOX_COLOR, BOX_FILL_INSET, BOX_FRONT_COLOR, BOX_INSET, BOX_RIM_COLOR, Edge, FILLED_GOAL_COLOR,
    FILLED_GOAL_TINT_COLOR, FLOOR_COLOR, FLOOR_INSET, GOAL_COLOR, GOAL_INSET, GOAL_TINT_COLOR,
    PLAYER_OUTLINE_COLOR, PLAYER_SIDE_COLOR, PLAYER_TOP_COLOR, PixelRect, StripHeight,
    WALL_EDGE_COLOR, WALL_FRONT_COLOR, WALL_INSET, WALL_TOP_COLOR, bracket_arms, player_outline,
    square, strip,
};
use crate::mode::{Choosing, List, Mode};
use crate::resources::{CurrentLevelPack, LevelPacks, TargetLevel, TargetLevelPack};
use crate::spawner::spawn_key_hint;
use crate::ui::{
    FONT_SIZE, HINT_COLOR, SEPARATOR, SMALL_FONT_SIZE, author_without_title, chooser_key_hints,
};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevyban_core::LevelIR;
use bevyban_core::level::{Occupant, Tile};

const ROW_HEIGHT: f32 = 22.0;
const BACKDROP_COLOR: Color = Color::srgba(0.0, 0.0, 0.0, 0.8);
const PANEL_COLOR: Color = Color::srgb(0.12, 0.12, 0.14);
const CURSOR_COLOR: Color = Color::srgb(0.25, 0.25, 0.32);
/// The line between the panel's content and its key hints.
const RULE_COLOR: Color = Color::srgb(0.2, 0.2, 0.24);
/// Space between the panel and the HUD bars or window edges.
const PANEL_MARGIN: f32 = 12.0;
/// Largest tile of the level drawing, in logical pixels.
const MAX_PREVIEW_TILE: f32 = 28.0;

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

/// The part of the overlay the rows go into.
#[derive(Component)]
pub struct ChooserList;

/// The `n`th row in view.
#[derive(Component)]
pub struct ChooserRow(usize);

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

/// Where the level drawing goes.
#[derive(Component)]
pub struct PreviewArea;

/// Title, author and size below the drawing.
#[derive(Component)]
pub struct PreviewCaption;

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
const SCROLL_MARGIN: usize = 3;

/// The first row in view once the cursor moved: scrolls as little as
/// possible while keeping `SCROLL_MARGIN` rows around the cursor, except at
/// the ends of the list.
fn scroll_for(cursor: usize, scroll: usize, visible: usize, len: usize) -> usize {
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

fn level_cell(column: Column, index: usize, level: &LevelIR) -> String {
    match column {
        Column::Number => (index + 1).to_string(),
        Column::Name => level_title(index, level).unwrap_or_default().to_owned(),
        Column::Count => format!("{} boxes", box_count(level)),
    }
}

fn pack_caption(name: &str, pack: &LevelPack) -> String {
    let mut lines = vec![name.to_owned()];
    lines.extend(pack.author.clone());
    lines.push(format!("{} levels", pack.levels.len()));
    lines.join("\n")
}

fn level_caption(index: usize, level: &LevelIR) -> String {
    let title = level_title(index, level);
    let mut lines = vec![format!(
        "Level {}{}",
        index + 1,
        title.map(|title| format!(": {title}")).unwrap_or_default()
    )];
    lines.extend(level.author.as_deref().map(|author| {
        let author = title.map_or(author, |title| author_without_title(author, title));
        format!("by {author}")
    }));
    lines.push(format!(
        "{}x{}{SEPARATOR}{} boxes",
        level.width,
        level.height,
        box_count(level)
    ));
    lines.join("\n")
}

/// Draws the highlighted level (the first level of a highlighted pack) in
/// the game's colors, scaled to the preview area. Redrawn only when the
/// level or the area changes.
pub fn update_preview(
    mode: Res<State<Mode>>,
    selection: Res<Selection>,
    packs: Res<LevelPacks>,
    assets: Res<Assets<LevelPack>>,
    area: Query<(Entity, &ComputedNode), With<PreviewArea>>,
    mut drawn: Local<Option<(Entity, usize, usize, UVec2)>>,
    mut commands: Commands,
) {
    let Mode::Choosing(shown) = *mode.get() else {
        return;
    };
    let Ok((area, area_node)) = area.single() else {
        return;
    };

    // Physical pixels: the preview is laid out in whole ones, so every border
    // comes out equally wide (UI units can fall between pixels).
    let to_ui = area_node.inverse_scale_factor();
    let size = area_node.size();
    let level = highlighted(shown, &selection, &packs, &assets);
    // The area entity is part of the key: the overlay is new each time it
    // opens.
    let key = level.map(|(_, index)| (area, selection.pack, index, size.as_uvec2()));
    if *drawn == key {
        return;
    }
    *drawn = key;

    commands.entity(area).despawn_children();
    let Some((pack, index)) = level else {
        return;
    };
    let level = &pack.levels[index];

    let tile = (size.x / level.width as f32)
        .min(size.y / level.height as f32)
        .min(MAX_PREVIEW_TILE / to_ui)
        .floor();
    if tile < 2.0 {
        return;
    }

    commands.entity(area).with_children(|area| {
        area.spawn(Node {
            width: px(tile * level.width as f32 * to_ui),
            height: px(tile * level.height as f32 * to_ui),
            ..default()
        })
        .with_children(|board| {
            for index in 0..level.tiles.len() {
                let (x, y) = (index % level.width, index / level.width);
                let at = Vec2::new(x as f32, y as f32) * tile;
                spawn_preview_tile(board, level, index, at, tile, to_ui);
            }
        });
    });
}

/// One tile, layered like in the game: floor, goal, then a box or the player.
/// Spawns the squares of one cell. `at` and `tile` are in whole physical
/// pixels, and so is every inset, so equal borders stay equal; `to_ui`
/// converts them to UI units.
fn spawn_preview_tile(
    board: &mut ChildSpawnerCommands,
    level: &LevelIR,
    index: usize,
    at: Vec2,
    tile: f32,
    to_ui: f32,
) {
    let cell = level.tiles[index];
    // The board's shapes in whole pixels (see `look`), as UI nodes.
    let node = |rect: PixelRect| Node {
        position_type: PositionType::Absolute,
        left: px((at.x + rect.x) * to_ui),
        top: px((at.y + rect.y) * to_ui),
        width: px(rect.width * to_ui),
        height: px(rect.height * to_ui),
        ..default()
    };
    let paint = |board: &mut ChildSpawnerCommands, rect: PixelRect, color: Color| {
        board.spawn((node(rect), BackgroundColor(color)));
    };

    let (goal, occupant) = match cell {
        Tile::Outside => return,
        Tile::Wall => {
            let is_wall = |i: Option<usize>| {
                i.and_then(|i| level.tiles.get(i))
                    .is_some_and(|t| matches!(t, Tile::Wall))
            };
            paint(board, square(tile, WALL_INSET), WALL_TOP_COLOR);
            if !is_wall(index.checked_sub(level.width)) {
                let edge = strip(tile, WALL_INSET, Edge::Top, StripHeight::WallEdge);
                paint(board, edge, WALL_EDGE_COLOR);
            }
            if !is_wall(Some(index + level.width)) {
                let front = strip(tile, WALL_INSET, Edge::Bottom, StripHeight::WallFront);
                paint(board, front, WALL_FRONT_COLOR);
            }
            return;
        }
        Tile::Floor(occupant) => (false, occupant),
        Tile::Goal(occupant) => (true, occupant),
    };

    paint(board, square(tile, FLOOR_INSET), FLOOR_COLOR);
    if goal {
        let filled = matches!(occupant, Occupant::Box);
        let (color, tint) = if filled {
            (FILLED_GOAL_COLOR, FILLED_GOAL_TINT_COLOR)
        } else {
            (GOAL_COLOR, GOAL_TINT_COLOR)
        };
        paint(board, square(tile, GOAL_INSET), tint);
        for arm in bracket_arms(tile) {
            paint(board, arm, color);
        }
    }
    match occupant {
        Occupant::Box => {
            paint(board, square(tile, BOX_INSET), BOX_RIM_COLOR);
            paint(board, square(tile, BOX_FILL_INSET), BOX_COLOR);
            let front = strip(tile, BOX_FILL_INSET, Edge::Bottom, StripHeight::CrateFront);
            paint(board, front, BOX_FRONT_COLOR);
        }
        Occupant::Player => {
            // The block: side face below, top face raised above it, in
            // rounded nodes with the outline as a border.
            let half = (0.28 * tile).round();
            let height = (0.14 * tile).round();
            let outline = player_outline(tile);
            let left = (tile / 2.0 - half).floor();
            let top = (tile / 2.0 - half - height / 2.0).floor();
            for (dy, color) in [(height, PLAYER_SIDE_COLOR), (0.0, PLAYER_TOP_COLOR)] {
                let rect = PixelRect {
                    x: left,
                    y: top + dy,
                    width: 2.0 * half,
                    height: 2.0 * half,
                };
                board.spawn((
                    Node {
                        border: UiRect::all(px(outline * to_ui)),
                        border_radius: BorderRadius::all(px(0.12 * tile * to_ui)),
                        ..node(rect)
                    },
                    BackgroundColor(color),
                    BorderColor::all(PLAYER_OUTLINE_COLOR),
                ));
            }
        }
        Occupant::None => {}
    }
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
    current_pack: Option<Res<CurrentLevelPack>>,
    mut target_pack: Option<ResMut<TargetLevelPack>>,
    mut target_level: ResMut<TargetLevel>,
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
            let current = current_pack.as_ref().map(|current| current.index);
            selection.level = if current == Some(selection.pack) {
                target_level.level
            } else {
                0
            };
            next_mode.set(selection.switch(List::Levels));
        }
        // Backspace with a typed number only removed a digit.
        List::Levels if typed('p') || (backspace && !had_go_to) => {
            next_mode.set(selection.switch(List::Packs));
        }
        List::Levels if enter && len > 0 => {
            // A changed pack is loaded by `load_target_pack`.
            if let Some(target_pack) = target_pack.as_mut()
                && target_pack.index != selection.pack
            {
                target_pack.index = selection.pack;
            }
            target_level.level = selection.level;
            target_level.spawned = false;
            next_mode.set(Mode::Playing);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{scroll_for, type_digit};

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
