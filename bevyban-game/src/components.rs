use crate::spawner::TILE_SIZE;
use bevy::math::IVec2;
use bevy::prelude::{Component, Deref, DerefMut};

#[derive(Component)]
pub struct Player;

#[derive(Component)]
pub struct Goal;

#[derive(Component)]
pub struct BoxTile;

#[derive(Component)]
pub struct HudText;

#[derive(Component)]
pub struct ProgressText;

#[derive(Component)]
pub struct SolverText;

/// The grid of key hints in the bottom bar, filled for the current mode.
#[derive(Component)]
pub struct KeyHints;

/// A HUD bar or side panel; the board is fitted into the space they leave
/// free.
#[derive(Component)]
pub enum HudBar {
    Top,
    Bottom,
    /// A panel at the right, see `overlay`.
    Right,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash, Deref, DerefMut, Default)]
pub struct GridPos(pub IVec2);

#[derive(Component)]
pub struct LevelRoot;

#[derive(Component)]
pub struct LevelInfoText;

/// How far a board shape stays inside its cell on each side: `of_48` 48ths
/// of a tile (`TILE_SIZE`, the board's design size), rounded to whole pixels
/// at the current zoom, plus the width of the line it sits inside of, if any
/// (a crate's rim). See `look::square`.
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

#[cfg(test)]
mod tests {
    use super::{Inset, InsideOf};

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
