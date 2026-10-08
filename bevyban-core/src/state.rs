use crate::LevelIR;
use crate::level::{Occupant, Tile};
use bevy::platform::collections::HashSet;
use std::ops::Neg;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, Default)]
pub struct Pos(pub usize);

impl Pos {
    pub fn add_dir(self, dir: Direction, width: usize, height: usize) -> Option<Pos> {
        let target = self.0 as isize + dir.x as isize + dir.y as isize * width as isize;

        if target < 0 || target >= (width * height) as isize {
            return None;
        }

        Some(Pos(target as usize))
    }
}

#[derive(Debug, Default, Clone)]
pub struct StaticLevel {
    pub walls: HashSet<Pos>,
    pub goals: HashSet<Pos>,
    pub width: usize,
    pub height: usize,
}

#[derive(Debug, Default, Clone)]
pub struct MoveState {
    pub player: Pos,
    pub boxes: Vec<Pos>,
}

impl MoveState {
    pub fn move_player(&mut self, dir: Direction, level: &StaticLevel) -> Option<MoveType> {
        let mut t = MoveType::Move;
        let moved_player = self.player.add_dir(dir, level.width, level.height)?;

        if level.walls.contains(&moved_player) {
            return None;
        }

        if let Some(box_idx) = self.boxes.iter().position(|&x| x == moved_player) {
            let moved_box = moved_player.add_dir(dir, level.width, level.height)?;

            if level.walls.contains(&moved_box) || self.boxes.contains(&moved_box) {
                return None;
            }

            self.boxes[box_idx] = moved_box;
            t = MoveType::Push;
        }

        self.player = moved_player;
        Some(t)
    }
}

#[derive(Debug)]
pub enum MoveType {
    Init,
    Move,
    Push,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Direction {
    pub x: i8,
    pub y: i8,
}

impl Direction {
    #[inline(always)]
    pub const fn new(x: i8, y: i8) -> Direction {
        Self { x, y }
    }

    pub const LEFT: Direction = Direction::new(-1, 0);
    pub const RIGHT: Direction = Direction::new(1, 0);
    pub const UP: Direction = Direction::new(0, -1);
    pub const DOWN: Direction = Direction::new(0, 1);

    pub fn opposite(&self) -> Self {
        Self::new(-self.x, -self.y)
    }
}

impl Neg for Direction {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self {
            x: self.x.neg(),
            y: self.y.neg(),
        }
    }
}

impl LevelIR {
    pub fn to_solver_level(&self) -> (StaticLevel, MoveState) {
        let mut static_lvl = StaticLevel::default();
        let mut boxes = Vec::new();
        let mut player = Pos(0);

        static_lvl.width = self.width;
        static_lvl.height = self.height;

        let idx = |x: usize, y: usize| y * self.width + x;

        for y in 0..self.height {
            for x in 0..self.width {
                let idx = idx(x, y);

                match self.tiles[idx] {
                    Tile::Wall => {
                        static_lvl.walls.insert(Pos(idx));
                    }

                    Tile::Goal(e) => {
                        static_lvl.goals.insert(Pos(idx));
                        match e {
                            Occupant::Box => {
                                boxes.push(Pos(idx));
                            }
                            Occupant::Player => {
                                player = Pos(idx);
                            }
                            Occupant::None => {}
                        }
                    }

                    Tile::Floor(e) => match e {
                        Occupant::Box => {
                            boxes.push(Pos(idx));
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
