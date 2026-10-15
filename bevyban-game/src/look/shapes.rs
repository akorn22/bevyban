//! Board shapes in a 3/4 view, where height shows as a darker face toward
//! the bottom of the screen: raised walls, goals painted on the floor with
//! corner brackets, crates, and the marks on them.
//!
//! Every shape is computed in whole pixels for the current tile size (see
//! `TilePixels`) by the functions here, which the board and the level preview
//! both use, so gaps and lines are equally wide everywhere.

use crate::board::TILE_SIZE;
use crate::hud::camera::TilePixels;
use bevy::prelude::*;

/// How far a board shape stays inside its cell on each side: `of_48` 48ths
/// of a tile (`TILE_SIZE`, the board's design size), rounded to whole pixels
/// at the current zoom, plus the width of the line it sits inside of, if any
/// (a crate's rim). See `square`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inset {
    pub of_48: f32,
    pub inside: InsideOf,
}

/// The line a shape is drawn inside of, which it leaves visible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InsideOf {
    Nothing,
    /// The rim of a crate.
    Rim,
}

impl InsideOf {
    /// The line's width in whole pixels for tiles of `tile` pixels.
    pub fn pixels(self, tile: f32) -> f32 {
        match self {
            InsideOf::Nothing => 0.0,
            InsideOf::Rim => (tile / 14.0).round().max(1.0),
        }
    }
}

impl Inset {
    /// `of_48` 48ths of a tile; 0 fills the whole cell.
    pub const fn new(of_48: f32) -> Self {
        Self {
            of_48,
            inside: InsideOf::Nothing,
        }
    }

    /// Inside `line`, which itself is `of_48` 48ths of a tile in.
    pub const fn inside(of_48: f32, line: InsideOf) -> Self {
        Self {
            of_48,
            inside: line,
        }
    }

    /// The inset in whole pixels for tiles of `tile` pixels: a nonzero
    /// `of_48` is at least one pixel, so neighbouring tiles stay apart, and
    /// at least one pixel of shape is left on tiny tiles.
    pub fn pixels(self, tile: f32) -> f32 {
        let base = if self.of_48 == 0.0 {
            0.0
        } else {
            (tile * self.of_48 / TILE_SIZE).round().max(1.0)
        };
        (base + self.inside.pixels(tile)).min(((tile - 1.0) / 2.0).floor().max(0.0))
    }
}

pub const FLOOR_INSET: Inset = Inset::new(1.0);
pub const WALL_INSET: Inset = Inset::new(0.0);
pub const GOAL_INSET: Inset = Inset::new(4.0);
pub const BOX_INSET: Inset = Inset::new(8.0);
pub const BOX_FILL_INSET: Inset = Inset::inside(8.0, InsideOf::Rim);
/// Behind the crate, so a ring as wide as the gap to `BOX_INSET` shows.
pub const PICK_OUTLINE_INSET: Inset = Inset::new(4.0);
/// A dot a quarter tile wide.
pub const PICK_DOT_INSET: Inset = Inset::new(18.0);
/// A corral box's dashed ring, between the crate and the cell's edge.
pub const CORRAL_RING_INSET: Inset = Inset::new(3.0);
/// Behind the crate like the pick outline, but a little wider.
pub const FREEZE_RING_INSET: Inset = Inset::new(3.0);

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

#[cfg(test)]
mod tests {
    use super::{
        BOX_FILL_INSET, CORRAL_RING_INSET, DASHES, Edge, FLOOR_INSET, Inset, InsideOf, PixelRect,
        Side, StripHeight, Toward, WALL_INSET, bracket_arms, dash, link, square, strip,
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

    #[test]
    fn insets_are_whole_pixels_at_the_design_size() {
        // At 48 px a 48th is one pixel; the frame and rim add their widths.
        assert_eq!(Inset::new(1.0).pixels(48.0), 1.0);
        assert_eq!(Inset::new(0.0).pixels(48.0), 0.0);
        assert_eq!(Inset::inside(9.0, InsideOf::Rim).pixels(48.0), 12.0);
    }

    #[test]
    fn small_tiles_keep_gaps_and_lines() {
        // 1/48 of 16 px rounds to 0, but tiles must stay apart; a rim is at
        // least one pixel wide.
        assert_eq!(Inset::new(1.0).pixels(16.0), 1.0);
        assert_eq!(Inset::inside(8.0, InsideOf::Rim).pixels(16.0), 4.0);
    }

    #[test]
    fn tiny_tiles_keep_a_pixel_of_shape() {
        // 9 px of rim and frame wouldn't fit into a 5 px tile.
        assert_eq!(Inset::inside(9.0, InsideOf::Rim).pixels(5.0), 2.0);
        assert_eq!(Inset::new(1.0).pixels(2.0), 0.0);
    }
}
