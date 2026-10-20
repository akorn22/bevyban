use crate::LevelIR;
use crate::level::{Occupant, Tile};
use fixedbitset::FixedBitSet;
use std::ops::Neg;

/// A cell of a level, as its index in row-major order.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash, Default)]
pub struct Pos(pub usize);

impl Pos {
    /// The neighbouring cell in `dir`, or `None` if it is outside the map.
    pub fn add_dir(self, dir: Direction, width: usize, height: usize) -> Option<Pos> {
        let (dx, dy) = dir.delta();
        let x = (self.0 % width).checked_add_signed(dx as isize)?;
        let y = (self.0 / width).checked_add_signed(dy as isize)?;

        if x >= width || y >= height {
            return None;
        }

        Some(Pos(y * width + x))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticLevel {
    pub walls: FixedBitSet,
    pub goals: FixedBitSet,
    pub width: usize,
    pub height: usize,
}

impl StaticLevel {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            walls: FixedBitSet::with_capacity(width * height),
            goals: FixedBitSet::with_capacity(width * height),
            width,
            height,
        }
    }

    /// The cell at column `x` and row `y`.
    pub fn cell(&self, x: usize, y: usize) -> Pos {
        Pos(y * self.width + x)
    }

    /// The column and row of `cell`.
    pub fn xy(&self, cell: Pos) -> (usize, usize) {
        (cell.0 % self.width, cell.0 / self.width)
    }

    /// The neighbour of `cell` in `dir`, or `None` if it is outside the map.
    pub fn neighbour(&self, cell: Pos, dir: Direction) -> Option<Pos> {
        cell.add_dir(dir, self.width, self.height)
    }

    /// Whether every box of `boxes` is on a goal, which solves the level.
    pub fn all_on_goals(&self, boxes: impl IntoIterator<Item = Pos>) -> bool {
        boxes.into_iter().all(|cell| self.goals.contains(cell.0))
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MoveState {
    pub player: Pos,
    pub boxes: FixedBitSet,
}

impl MoveState {
    pub fn move_player(&mut self, dir: Direction, level: &StaticLevel) -> Option<MoveType> {
        let mut t = MoveType::Move;
        let moved_player = level.neighbour(self.player, dir)?;

        if level.walls.contains(moved_player.0) {
            return None;
        }

        if self.boxes.contains(moved_player.0) {
            let moved_box = level.neighbour(moved_player, dir)?;

            if level.walls.contains(moved_box.0) || self.boxes.contains(moved_box.0) {
                return None;
            }

            self.boxes.set(moved_player.0, false);
            self.boxes.set(moved_box.0, true);
            t = MoveType::Push;
        }

        self.player = moved_player;
        Some(t)
    }

    /// Plays `steps` and counts them as `(moves, pushes)`, where moves are
    /// the steps that push nothing. `None` at the first illegal step, with
    /// the steps before it played.
    pub fn play(
        &mut self,
        steps: impl IntoIterator<Item = Direction>,
        level: &StaticLevel,
    ) -> Option<(u64, u64)> {
        steps.into_iter().try_fold((0, 0), |(moves, pushes), dir| {
            match self.move_player(dir, level)? {
                MoveType::Push => Some((moves, pushes + 1)),
                MoveType::Move => Some((moves + 1, pushes)),
                MoveType::Init => Some((moves, pushes)),
            }
        })
    }

    pub fn is_solved(&self, level: &StaticLevel) -> bool {
        level.all_on_goals(self.boxes.ones().map(Pos))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveType {
    Init,
    Move,
    Push,
}

/// Discriminants run clockwise starting from north
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Direction {
    Up = 0,
    Right = 1,
    Down = 2,
    Left = 3,
}

impl Direction {
    pub const DIRS: [Direction; 4] = [
        Direction::Up,
        Direction::Right,
        Direction::Down,
        Direction::Left,
    ];

    #[inline(always)]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[inline(always)]
    pub const fn opposite(self) -> Self {
        match self {
            Direction::Left => Direction::Right,
            Direction::Up => Direction::Down,
            Direction::Right => Direction::Left,
            Direction::Down => Direction::Up,
        }
    }

    #[inline(always)]
    pub const fn delta(self) -> (i8, i8) {
        match self {
            Direction::Left => (-1, 0),
            Direction::Up => (0, -1),
            Direction::Right => (1, 0),
            Direction::Down => (0, 1),
        }
    }
}

impl Neg for Direction {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        self.opposite()
    }
}

impl LevelIR {
    /// The level's walls and goals, and its start position.
    pub fn to_level(&self) -> (StaticLevel, MoveState) {
        let mut static_lvl = StaticLevel::new(self.width, self.height);
        let mut boxes = FixedBitSet::with_capacity(self.width * self.height);
        let mut player = Pos(0);

        let idx = |x: usize, y: usize| y * self.width + x;

        for y in 0..self.height {
            for x in 0..self.width {
                let idx = idx(x, y);

                match self.tiles[idx] {
                    Tile::Wall | Tile::Outside => {
                        static_lvl.walls.insert(idx);
                    }

                    Tile::Goal(e) => {
                        static_lvl.goals.insert(idx);
                        match e {
                            Occupant::Box => {
                                boxes.set(idx, true);
                            }
                            Occupant::Player => {
                                player = Pos(idx);
                            }
                            Occupant::None => {}
                        }
                    }

                    Tile::Floor(e) => match e {
                        Occupant::Box => {
                            boxes.set(idx, true);
                        }
                        Occupant::Player => {
                            player = Pos(idx);
                        }
                        Occupant::None => {}
                    },
                }
            }
        }

        (static_lvl, MoveState { player, boxes })
    }
}

#[cfg(test)]
mod tests {
    use super::{Direction, Pos};

    #[test]
    fn add_dir_stays_in_row() {
        // 3x2 map: cell 3 is the start of the second row.
        assert_eq!(Pos(3).add_dir(Direction::Left, 3, 2), None);
        assert_eq!(Pos(2).add_dir(Direction::Right, 3, 2), None);
        assert_eq!(Pos(4).add_dir(Direction::Left, 3, 2), Some(Pos(3)));
    }

    #[test]
    fn add_dir_stays_in_map() {
        assert_eq!(Pos(1).add_dir(Direction::Up, 3, 2), None);
        assert_eq!(Pos(4).add_dir(Direction::Down, 3, 2), None);
        assert_eq!(Pos(1).add_dir(Direction::Down, 3, 2), Some(Pos(4)));
    }
}
