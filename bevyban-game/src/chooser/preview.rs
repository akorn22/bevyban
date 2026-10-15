//! The drawing of the highlighted level, with a caption about it.

use super::{Selection, box_count, highlighted, level_title};
use crate::hud::{SEPARATOR, author_without_title};
use crate::level::{LevelPack, LevelPacks};
use crate::look::palette::{
    BOX_COLOR, BOX_FRONT_COLOR, BOX_RIM_COLOR, FILLED_GOAL_COLOR, FILLED_GOAL_TINT_COLOR,
    FLOOR_COLOR, GOAL_COLOR, GOAL_TINT_COLOR, PLAYER_OUTLINE_COLOR, PLAYER_SIDE_COLOR,
    PLAYER_TOP_COLOR, WALL_EDGE_COLOR, WALL_FRONT_COLOR, WALL_TOP_COLOR,
};
use crate::look::shapes::{
    BOX_FILL_INSET, BOX_INSET, Edge, FLOOR_INSET, GOAL_INSET, PixelRect, StripHeight, WALL_INSET,
    bracket_arms, player_outline, square, strip,
};
use crate::mode::Mode;
use bevy::prelude::*;
use bevyban_core::LevelIR;
use bevyban_core::level::{Occupant, Tile};

/// Largest tile of the level drawing, in logical pixels.
const MAX_PREVIEW_TILE: f32 = 28.0;

/// Where the level drawing goes.
#[derive(Component)]
pub struct PreviewArea;

/// Title, author and size below the drawing.
#[derive(Component)]
pub struct PreviewCaption;

pub(super) fn pack_caption(name: &str, pack: &LevelPack) -> String {
    let mut lines = vec![name.to_owned()];
    lines.extend(pack.author.clone());
    lines.push(format!("{} levels", pack.levels.len()));
    lines.join("\n")
}

pub(super) fn level_caption(index: usize, level: &LevelIR) -> String {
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
/// the game's colours, scaled to the preview area. Redrawn only when the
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
