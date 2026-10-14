//! How the board looks: raised walls, goals painted on the floor with corner
//! brackets, crates, and a rounded player block, all in a 3/4 view where
//! height shows as a darker face toward the bottom of the screen.
//!
//! Every shape is computed in whole pixels for the current tile size (see
//! `TilePixels`) by the functions here, which the board and the level preview
//! both use, so gaps and lines are equally wide everywhere.

use crate::components::{Inset, InsideOf};
use crate::resources::{DynamicLevel, StaticLevel, TilePixels};
use crate::spawner::TILE_SIZE;
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::sprite_render::AlphaMode2d;
use bevyban_core::Pos;
use std::f32::consts::FRAC_PI_2;

pub const FLOOR_COLOR: Color = Color::srgb_u8(0x3c, 0x3f, 0x46);
pub const WALL_TOP_COLOR: Color = Color::srgb_u8(0x9a, 0xa1, 0xac);
/// The lit upper edge of a wall with no wall above it.
pub const WALL_EDGE_COLOR: Color = Color::srgb_u8(0xc3, 0xc9, 0xd2);
/// The face of a wall toward the bottom of the screen.
pub const WALL_FRONT_COLOR: Color = Color::srgb_u8(0x5d, 0x63, 0x6e);
pub const GOAL_COLOR: Color = Color::srgb_u8(0xf2, 0xc1, 0x4e);
/// The goal's square: the floor tinted with 13% of `GOAL_COLOR`, mixed ahead
/// of time so it looks the same on any background.
pub const GOAL_TINT_COLOR: Color = Color::srgb_u8(0x54, 0x50, 0x47);
/// A goal with a box on it turns green, brackets and tint alike.
pub const FILLED_GOAL_COLOR: Color = Color::srgb_u8(0x57, 0xc7, 0x85);
pub const FILLED_GOAL_TINT_COLOR: Color = Color::srgb_u8(0x40, 0x51, 0x4e);
pub const BOX_COLOR: Color = Color::srgb_u8(0xe0, 0xa0, 0x4a);
pub const BOX_RIM_COLOR: Color = Color::srgb_u8(0x9a, 0x64, 0x20);
pub const BOX_FRONT_COLOR: Color = Color::srgb_u8(0xb8, 0x7a, 0x2c);
pub const PLAYER_TOP_COLOR: Color = Color::srgb_u8(0x7a, 0xa2, 0xff);
pub const PLAYER_SIDE_COLOR: Color = Color::srgb_u8(0x4a, 0x68, 0xc2);
pub const PLAYER_OUTLINE_COLOR: Color = Color::srgb_u8(0x24, 0x38, 0x7a);
pub const PLAYER_EYE_COLOR: Color = Color::srgb_u8(0x15, 0x1a, 0x2e);
pub const SHADOW_COLOR: Color = Color::srgba(0.0, 0.0, 0.0, 0.4);
/// Push distances, small and quiet in the squares' corners.
pub const DISTANCE_COLOR: Color = Color::srgb_u8(0x8d, 0x93, 0xa0);
/// The box-goal matching: its lines, their rings and push counts, and the
/// counts' frame at 55%.
pub const MATCH_COLOR: Color = Color::srgb_u8(0xec, 0xe8, 0xdc);
pub const MATCH_FRAME_COLOR: Color = Color::srgba_u8(0xec, 0xe8, 0xdc, 0x8c);
/// PI-corrals: their outline and box rings, and the area's tint at 16%.
pub const CORRAL_COLOR: Color = Color::srgb_u8(0xb4, 0x8c, 0xff);
pub const CORRAL_TINT_COLOR: Color = Color::srgba_u8(0xb4, 0x8c, 0xff, 0x29);
/// A corral box's dashed ring, between the crate and the cell's edge.
pub const CORRAL_RING_INSET: Inset = Inset::new(3.0);
/// Frozen boxes: their rings, the links between them and their badge.
pub const FREEZE_COLOR: Color = Color::srgb_u8(0xff, 0x5a, 0x5a);
/// Behind the crate like the pick outline, but a little wider.
pub const FREEZE_RING_INSET: Inset = Inset::new(3.0);
/// Dead squares: the color of their layer, and its hatching at 55%.
pub const DEAD_COLOR: Color = Color::srgb_u8(0xeb, 0x57, 0x57);
pub const DEAD_HATCH_COLOR: Color = Color::srgba_u8(0xeb, 0x57, 0x57, 0x8c);
/// The ring around a picked box and the dots where it can be pushed.
pub const PICK_COLOR: Color = Color::srgb_u8(0x6a, 0xd1, 0xe3);
/// Labels to type, see `hints`: dark letters on a `PICK_COLOR` keycap, so
/// they read as the dots they cover. The typed part is faded.
pub const LABEL_COLOR: Color = Color::srgb_u8(0x15, 0x1a, 0x2e);
pub const LABEL_TYPED_COLOR: Color = Color::srgba_u8(0x15, 0x1a, 0x2e, 0x73);
/// The cell a dragged box would be dropped on: `PICK_COLOR` at 35%.
pub const PICK_TARGET_COLOR: Color = Color::srgba_u8(0x6a, 0xd1, 0xe3, 0x59);

pub const FLOOR_INSET: Inset = Inset::new(1.0);
pub const WALL_INSET: Inset = Inset::new(0.0);
pub const GOAL_INSET: Inset = Inset::new(4.0);
pub const BOX_INSET: Inset = Inset::new(8.0);
pub const BOX_FILL_INSET: Inset = Inset::inside(8.0, InsideOf::Rim);
/// Behind the crate, so a ring as wide as the gap to `BOX_INSET` shows.
pub const PICK_OUTLINE_INSET: Inset = Inset::new(4.0);
/// A dot a quarter tile wide.
pub const PICK_DOT_INSET: Inset = Inset::new(18.0);

/// The player block, in shares of a tile: half its width, its corner radius,
/// and the height of its side face.
const PLAYER_HALF: f32 = 0.28;
const PLAYER_CORNER: f32 = 0.12;
const PLAYER_HEIGHT: f32 = 0.14;

/// A rectangle within a cell, in pixels from the cell's top left corner,
/// with y pointing down as on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Which edge of a square a strip runs along.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    Top,
    Bottom,
}

/// How high a strip is, in whole pixels for a tile size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StripHeight {
    /// The front face of a wall.
    WallFront,
    /// The lit upper edge of a wall.
    WallEdge,
    /// The front edge of a crate.
    CrateFront,
}

impl StripHeight {
    fn pixels(self, tile: f32) -> f32 {
        match self {
            StripHeight::WallFront => (tile * 0.3).round(),
            StripHeight::WallEdge => (tile / 24.0).round().max(1.0),
            StripHeight::CrateFront => (tile / 8.0).round().max(2.0),
        }
    }
}

/// The square inside a cell of `tile` pixels, `inset` in from its edges.
pub fn square(tile: f32, inset: Inset) -> PixelRect {
    let inset = inset.pixels(tile);
    PixelRect {
        x: inset,
        y: inset,
        width: tile - 2.0 * inset,
        height: tile - 2.0 * inset,
    }
}

/// A strip `height` high along `edge` of the square `inset` in.
pub fn strip(tile: f32, inset: Inset, edge: Edge, height: StripHeight) -> PixelRect {
    let square = square(tile, inset);
    let height = height.pixels(tile).min(square.height);
    let y = match edge {
        Edge::Top => square.y,
        Edge::Bottom => square.y + square.height - height,
    };
    PixelRect {
        height,
        y,
        ..square
    }
}

/// The eight arms of a goal's corner brackets: for each corner, one along
/// the edge and one across.
pub fn bracket_arms(tile: f32) -> [PixelRect; 8] {
    let inset = GOAL_INSET.pixels(tile);
    let width = (tile / 12.0).round().max(2.0);
    let arm = (tile * 0.24).round().max(width + 1.0);
    let (near, far) = (inset, tile - inset);
    let mut arms = [PixelRect {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    }; 8];
    let corners = [
        (near, near, 1.0, 1.0),
        (far, near, -1.0, 1.0),
        (near, far, 1.0, -1.0),
        (far, far, -1.0, -1.0),
    ];
    for (k, (cx, cy, sx, sy)) in corners.into_iter().enumerate() {
        // Rectangles grow from the corner toward the cell's middle.
        let left = |length: f32| if sx > 0.0 { cx } else { cx - length };
        let top = |length: f32| if sy > 0.0 { cy } else { cy - length };
        arms[2 * k] = PixelRect {
            x: left(arm),
            y: top(width),
            width: arm,
            height: width,
        };
        arms[2 * k + 1] = PixelRect {
            x: left(width),
            y: top(arm),
            width,
            height: arm,
        };
    }
    arms
}

/// The width of the player's outline in whole pixels.
pub fn player_outline(tile: f32) -> f32 {
    (tile / 20.0).round().max(1.0)
}

/// Where a part of a board shape goes, in whole pixels; see `fit_shapes`.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// A square centered on its parent, so only its size changes.
    Square(Inset),
    /// A strip along an edge of a square, as a child of the cell.
    Strip {
        inset: Inset,
        edge: Edge,
        height: StripHeight,
    },
    /// One of a goal's bracket arms, see `bracket_arms`, as a child of it.
    BracketArm(usize),
    /// A bar from the cell's center to the next cell's, as a child of the
    /// cell, see `link`.
    Link(Toward),
    /// One of the dashes along a side of a square, as a child of the cell,
    /// see `dash`.
    Dash {
        inset: Inset,
        side: Side,
        index: usize,
    },
}

/// A side of a square.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Top, Side::Bottom, Side::Left, Side::Right];
}

/// How many dashes a side of a dashed square has, see `dash`.
pub const DASHES: usize = 4;

/// Dash `index` of `DASHES` along `side` of the square `inset` in: each an
/// eighth of the side long, evenly spaced, `tile / 24` thick, in whole
/// pixels.
pub fn dash(tile: f32, inset: Inset, side: Side, index: usize) -> PixelRect {
    let square = square(tile, inset);
    let thickness = (tile / 24.0).round().max(1.0);
    let length = (square.width / 8.0).round().max(1.0);
    let along = ((2 * index) as f32 + 0.5) * square.width / 8.0;
    let start = along.round();
    match side {
        Side::Top | Side::Bottom => PixelRect {
            x: square.x + start,
            y: match side {
                Side::Top => square.y,
                _ => square.y + square.height - thickness,
            },
            width: length,
            height: thickness,
        },
        Side::Left | Side::Right => PixelRect {
            x: match side {
                Side::Left => square.x,
                _ => square.x + square.width - thickness,
            },
            y: square.y + start,
            width: thickness,
            height: length,
        },
    }
}

/// The neighbouring cell a `Shape::Link` reaches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Toward {
    Right,
    Down,
}

/// A bar `tile / 12` thick from the center of a cell to the center of the
/// next one `toward`, in whole pixels.
pub fn link(tile: f32, toward: Toward) -> PixelRect {
    let thickness = (tile / 12.0).round().max(2.0);
    let center = (tile / 2.0).floor();
    let across = ((tile - thickness) / 2.0).floor();
    match toward {
        Toward::Right => PixelRect {
            x: center,
            y: across,
            width: tile,
            height: thickness,
        },
        Toward::Down => PixelRect {
            x: across,
            y: center,
            width: thickness,
            height: tile,
        },
    }
}

impl Shape {
    fn rect(self, tile: f32) -> PixelRect {
        match self {
            Shape::Square(inset) => square(tile, inset),
            Shape::Strip {
                inset,
                edge,
                height,
            } => strip(tile, inset, edge, height),
            Shape::BracketArm(index) => bracket_arms(tile)[index],
            Shape::Link(toward) => link(tile, toward),
            Shape::Dash { inset, side, index } => dash(tile, inset, side, index),
        }
    }
}

/// Sizes and places every `Shape` for the tile size in `TilePixels`. World
/// units are `TILE_SIZE` per tile, with y up and the cell's center at 0.
pub fn fit_shapes(
    tile_pixels: Res<TilePixels>,
    mut shapes: Query<(Ref<Shape>, &mut Sprite, &mut Transform)>,
) {
    let tile = tile_pixels.0;
    if tile <= 0.0 {
        return;
    }
    let world = TILE_SIZE / tile;
    for (shape, mut sprite, mut transform) in &mut shapes {
        if !tile_pixels.is_changed() && !shape.is_added() {
            continue;
        }
        let rect = shape.rect(tile);
        let size = Some(Vec2::new(rect.width, rect.height) * world);
        if sprite.custom_size != size {
            sprite.custom_size = size;
        }
        // Squares are centered on their cell, whose position they hold.
        if !matches!(*shape, Shape::Square(_)) {
            let x = (rect.x + rect.width / 2.0 - tile / 2.0) * world;
            let y = (tile / 2.0 - rect.y - rect.height / 2.0) * world;
            if transform.translation.x != x || transform.translation.y != y {
                transform.translation.x = x;
                transform.translation.y = y;
            }
        }
    }
}

/// Marker for a goal, with its cell, so it turns green under a box.
#[derive(Component)]
pub struct GoalAt(pub Pos);

/// Gives goals their colors: green with a box on them, yellow without.
pub fn color_goals(
    dynamic_lvl: If<Res<DynamicLevel>>,
    mut goals: Query<(&GoalAt, &mut Sprite, &Children)>,
    mut arms: Query<&mut Sprite, Without<GoalAt>>,
) {
    let state = dynamic_lvl.current();
    for (goal, mut tint, children) in &mut goals {
        let filled = state.boxes.contains_key(&goal.0);
        let (color, tint_color) = if filled {
            (FILLED_GOAL_COLOR, FILLED_GOAL_TINT_COLOR)
        } else {
            (GOAL_COLOR, GOAL_TINT_COLOR)
        };
        if tint.color != tint_color {
            tint.color = tint_color;
        }
        for &child in children {
            if let Ok(mut arm) = arms.get_mut(child)
                && arm.color != color
            {
                arm.color = color;
            }
        }
    }
}

/// The player block's meshes and materials. The outline meshes depend on
/// the zoom, see `fit_player_shape`.
#[derive(Resource)]
pub struct PlayerShape {
    pub shadow: Handle<Mesh>,
    pub outline: Handle<Mesh>,
    pub fill: Handle<Mesh>,
    pub eye: Handle<Mesh>,
    pub shadow_color: Handle<ColorMaterial>,
    pub outline_color: Handle<ColorMaterial>,
    pub side_color: Handle<ColorMaterial>,
    pub top_color: Handle<ColorMaterial>,
    pub eye_color: Handle<ColorMaterial>,
}

/// Marker for one of the player's eyes: -1 for the left one, 1 for the
/// right one, seen in the direction the player faces.
#[derive(Component)]
pub struct Eye(pub f32);

pub fn setup_player_shape(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let shadow_color = materials.add(ColorMaterial {
        color: SHADOW_COLOR,
        alpha_mode: AlphaMode2d::Blend,
        ..default()
    });
    let mut color = |color: Color| materials.add(color);
    commands.insert_resource(PlayerShape {
        shadow: meshes.add(Ellipse::new(0.3 * TILE_SIZE, 0.09 * TILE_SIZE)),
        outline: meshes.add(rounded_square(1.0, 0.0)),
        fill: meshes.add(rounded_square(1.0, 0.0)),
        eye: meshes.add(Circle::new(0.045 * TILE_SIZE)),
        outline_color: color(PLAYER_OUTLINE_COLOR),
        side_color: color(PLAYER_SIDE_COLOR),
        top_color: color(PLAYER_TOP_COLOR),
        eye_color: color(PLAYER_EYE_COLOR),
        shadow_color,
    });
}

/// Rebuilds the player's block for the tile size in `TilePixels`, so its
/// outline is a whole number of pixels wide.
pub fn fit_player_shape(
    tile_pixels: Res<TilePixels>,
    shape: Res<PlayerShape>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let tile = tile_pixels.0;
    if !tile_pixels.is_changed() || tile <= 0.0 {
        return;
    }
    let (half, corner) = (PLAYER_HALF * TILE_SIZE, PLAYER_CORNER * TILE_SIZE);
    let outline = player_outline(tile) * TILE_SIZE / tile;
    meshes
        .insert(shape.fill.id(), rounded_square(half, corner))
        .expect("the player's mesh handle is valid");
    meshes
        .insert(
            shape.outline.id(),
            rounded_square(half + outline, corner + outline),
        )
        .expect("the player's mesh handle is valid");
}

/// The player's parts, as children of the player at its cell's center: the
/// shadow, the side face (outline, fill), the top face (outline, fill) and
/// the eyes, back to front.
pub fn spawn_player_parts(player: &mut ChildSpawnerCommands, shape: &PlayerShape) {
    let height = PLAYER_HEIGHT * TILE_SIZE;
    // The top face is raised by the block's height above the side face.
    let top = height / 2.0 - 0.02 * TILE_SIZE;
    let side = top - height;
    let parts = [
        (&shape.shadow, &shape.shadow_color, -0.29 * TILE_SIZE),
        (&shape.outline, &shape.outline_color, side),
        (&shape.fill, &shape.side_color, side),
        (&shape.outline, &shape.outline_color, top),
        (&shape.fill, &shape.top_color, top),
    ];
    for (z, (mesh, material, y)) in parts.into_iter().enumerate() {
        player.spawn((
            Mesh2d(mesh.clone()),
            MeshMaterial2d(material.clone()),
            Transform::from_xyz(0.0, y, 0.01 * (z + 1) as f32),
        ));
    }
    for side in [-1.0, 1.0] {
        player.spawn((
            Eye(side),
            Mesh2d(shape.eye.clone()),
            MeshMaterial2d(shape.eye_color.clone()),
            Transform::from_xyz(0.0, top, 0.06),
        ));
    }
}

/// Turns the player's eyes the way it last moved, down at the start.
pub fn face_player(
    static_lvl: If<Res<StaticLevel>>,
    dynamic_lvl: If<Res<DynamicLevel>>,
    mut eyes: Query<(&Eye, &mut Transform)>,
) {
    if !dynamic_lvl.is_changed() {
        return;
    }
    let width = static_lvl.0.width as isize;
    let moved = dynamic_lvl.previous().map_or(0, |previous| {
        dynamic_lvl.current().player.0 as isize - previous.player.0 as isize
    });
    // World y points up, so moving down a row is -y.
    let facing = match moved {
        1 => Vec2::X,
        -1 => Vec2::NEG_X,
        m if m == -width => Vec2::Y,
        _ => Vec2::NEG_Y,
    };
    let across = Vec2::new(-facing.y, facing.x);
    let top = PLAYER_HEIGHT * TILE_SIZE / 2.0 - 0.02 * TILE_SIZE;
    for (eye, mut transform) in &mut eyes {
        let at = Vec2::new(0.0, top) + (facing * 0.08 + across * eye.0 * 0.09) * TILE_SIZE;
        if transform.translation.xy() != at {
            transform.translation.x = at.x;
            transform.translation.y = at.y;
        }
    }
}

/// A square with rounded corners, `half` from its center to each side, as a
/// fan around its center.
fn rounded_square(half: f32, corner: f32) -> Mesh {
    const STEPS: usize = 8;
    let corner = corner.min(half);
    let inner = half - corner;
    let mut positions = vec![[0.0, 0.0, 0.0]];
    // Counter-clockwise from the top right corner.
    for (k, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
        .into_iter()
        .enumerate()
    {
        for step in 0..=STEPS {
            let angle = (k as f32 + step as f32 / STEPS as f32) * FRAC_PI_2;
            positions.push([
                sx * inner + corner * angle.cos(),
                sy * inner + corner * angle.sin(),
                0.0,
            ]);
        }
    }
    let rim = positions.len() as u32 - 1;
    let mut indices = Vec::new();
    for i in 1..=rim {
        indices.extend([0, i, i % rim + 1]);
    }
    let normals = vec![[0.0, 0.0, 1.0]; positions.len()];
    let uvs: Vec<[f32; 2]> = positions
        .iter()
        .map(|[x, y, _]| {
            [
                0.5 + x / (2.0 * half.max(f32::EPSILON)),
                0.5 - y / (2.0 * half.max(f32::EPSILON)),
            ]
        })
        .collect();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices))
}

#[cfg(test)]
mod tests {
    use super::{
        BOX_FILL_INSET, CORRAL_RING_INSET, DASHES, Edge, FLOOR_INSET, PixelRect, Side, StripHeight,
        Toward, WALL_INSET, bracket_arms, dash, link, square, strip,
    };

    fn inside(rect: PixelRect, tile: f32) -> bool {
        rect.x >= 0.0
            && rect.y >= 0.0
            && rect.x + rect.width <= tile
            && rect.y + rect.height <= tile
    }

    #[test]
    fn dashes_are_whole_pixels_on_their_side() {
        // Below about 16 pixels, a side is too short for four dashes with
        // gaps, and they merge into a line.
        for tile in [16.0, 23.0, 48.0, 61.0, 96.0] {
            for inset in [FLOOR_INSET, CORRAL_RING_INSET] {
                let square = square(tile, inset);
                for side in Side::ALL {
                    let dashes: Vec<PixelRect> =
                        (0..DASHES).map(|i| dash(tile, inset, side, i)).collect();
                    for d in &dashes {
                        for value in [d.x, d.y, d.width, d.height] {
                            assert_eq!(value.fract(), 0.0, "{d:?} at {tile} px");
                        }
                        assert!(d.x >= square.x && d.y >= square.y, "{d:?} at {tile} px");
                        assert!(
                            d.x + d.width <= square.x + square.width,
                            "{d:?} at {tile} px"
                        );
                        assert!(
                            d.y + d.height <= square.y + square.height,
                            "{d:?} at {tile} px"
                        );
                    }
                    // Apart from each other, in order.
                    for pair in dashes.windows(2) {
                        let (a, b) = (pair[0], pair[1]);
                        assert!(a.x + a.width < b.x || a.y + a.height < b.y, "{a:?} {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn links_are_whole_pixels_from_center_to_center() {
        for tile in [8.0, 23.0, 48.0, 61.0] {
            for toward in [Toward::Right, Toward::Down] {
                let bar = link(tile, toward);
                for value in [bar.x, bar.y, bar.width, bar.height] {
                    assert_eq!(value.fract(), 0.0, "{bar:?} at {tile} px");
                }
                let (start, length) = match toward {
                    Toward::Right => (bar.x, bar.width),
                    Toward::Down => (bar.y, bar.height),
                };
                assert_eq!((start, length), ((tile / 2.0).floor(), tile));
            }
        }
    }

    #[test]
    fn bracket_arms_are_whole_pixels_inside_the_cell() {
        for tile in [8.0, 16.0, 23.0, 48.0, 96.0] {
            for arm in bracket_arms(tile) {
                assert!(inside(arm, tile), "{arm:?} at {tile} px");
                for value in [arm.x, arm.y, arm.width, arm.height] {
                    assert_eq!(value.fract(), 0.0, "{arm:?} at {tile} px");
                }
            }
        }
    }

    #[test]
    fn bracket_arms_mirror_each_other() {
        // The top left corner's arms, mirrored, give the bottom right ones.
        let tile = 48.0;
        let arms = bracket_arms(tile);
        let mirrored = |r: PixelRect| PixelRect {
            x: tile - r.x - r.width,
            y: tile - r.y - r.height,
            ..r
        };
        assert_eq!(mirrored(arms[0]), arms[6]);
        assert_eq!(mirrored(arms[1]), arms[7]);
    }

    #[test]
    fn strips_sit_on_their_edge() {
        let tile = 48.0;
        let front = strip(tile, WALL_INSET, Edge::Bottom, StripHeight::WallFront);
        assert_eq!(front.y + front.height, tile);
        assert_eq!(front.height, 14.0);
        let edge = strip(tile, WALL_INSET, Edge::Top, StripHeight::WallEdge);
        assert_eq!((edge.y, edge.height), (0.0, 2.0));
        // The crate's front edge sits at the bottom of its fill, inside the rim.
        let crate_front = strip(tile, BOX_FILL_INSET, Edge::Bottom, StripHeight::CrateFront);
        assert!(inside(crate_front, tile));
        assert_eq!(crate_front.height, 6.0);
    }
}
