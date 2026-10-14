//! The board's geometry: where cells are in the world, and what is drawn in
//! front of what. The board is centered on the world's origin, with y up.

use bevy::math::{Vec2, Vec3};
use bevyban_core::{Pos, StaticLevel};

/// A tile's size in world units; the camera zooms so that it's a whole
/// number of pixels, see `fit_camera`.
pub const TILE_SIZE: f32 = 48.0;

/// The depth of each kind of board piece, back to front.
pub const Z_FLOOR: f32 = 0.0;
pub const Z_GOAL: f32 = 0.5;
pub const Z_BOX: f32 = 1.0;
pub const Z_PLAYER: f32 = 2.0;
pub const Z_WALL: f32 = 3.0;

/// The board's size in cells, to place cells in the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
}

impl Grid {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height }
    }

    pub fn of(level: &StaticLevel) -> Self {
        Self::new(level.width, level.height)
    }

    /// The center of `cell`.
    pub fn center(self, cell: Pos) -> Vec2 {
        let (x, y) = (cell.0 % self.width, cell.0 / self.width);
        Vec2::new(
            (x as f32 - (self.width as f32 - 1.0) / 2.0) * TILE_SIZE,
            ((self.height as f32 - 1.0) / 2.0 - y as f32) * TILE_SIZE,
        )
    }

    /// The center of `cell` at depth `z`.
    pub fn at(self, cell: Pos, z: f32) -> Vec3 {
        self.center(cell).extend(z)
    }

    /// The cell at `world`, if it's on the board. The inverse of `center`.
    pub fn cell_at(self, world: Vec2) -> Option<Pos> {
        let x = (world.x + self.width as f32 * TILE_SIZE / 2.0) / TILE_SIZE;
        let y = (self.height as f32 * TILE_SIZE / 2.0 - world.y) / TILE_SIZE;
        if x < 0.0 || y < 0.0 || x >= self.width as f32 || y >= self.height as f32 {
            return None;
        }
        Some(Pos(y as usize * self.width + x as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::{Grid, TILE_SIZE};
    use bevy::math::Vec2;
    use bevyban_core::Pos;

    #[test]
    fn the_board_is_centered_on_the_origin() {
        let grid = Grid::new(5, 3);
        assert_eq!(grid.center(Pos(7)), Vec2::ZERO);
        assert_eq!(grid.center(Pos(0)), Vec2::new(-2.0, 1.0) * TILE_SIZE);
        assert_eq!(grid.center(Pos(14)), Vec2::new(2.0, -1.0) * TILE_SIZE);
    }

    #[test]
    fn tile_centers_map_back_to_their_cells() {
        let grid = Grid::new(5, 3);
        for cell in (0..15).map(Pos) {
            assert_eq!(grid.cell_at(grid.center(cell)), Some(cell));
        }
    }

    #[test]
    fn points_off_the_board_are_no_cell() {
        let grid = Grid::new(5, 3);
        let top_left = grid.center(Pos(0));
        let half = TILE_SIZE / 2.0;
        assert_eq!(grid.cell_at(top_left + Vec2::new(-half - 0.1, 0.0)), None);
        assert_eq!(grid.cell_at(top_left + Vec2::new(0.0, half + 0.1)), None);
        assert_eq!(
            grid.cell_at(top_left + Vec2::new(-half + 0.1, half - 0.1)),
            Some(Pos(0))
        );
    }
}
