//! A level's history: every position since the start, how moves change
//! them, and the pieces that show the current one.

use crate::board::{Grid, Z_BOX, Z_PLAYER};
use crate::components::{BoxTile, Player};
use bevy::ecs::schedule::FixedBitSet;
use bevy::prelude::*;
use bevyban_core::{Direction, MoveState, MoveType, Pos};

/// The level's history: every state since the start, so moves can be undone.
/// Steps are grouped into moves, which undo as a whole: a key press is one
/// step, a walk or push picked with the mouse is a move of many.
#[derive(Resource, Debug)]
pub struct History {
    /// Never empty: the first entry is the start, of `MoveType::Init`.
    entries: Vec<Entry>,
}

#[derive(Debug)]
struct Entry {
    kind: MoveType,
    state: Position,
    /// Whether undo stops after taking this entry back.
    starts_move: bool,
}

impl History {
    pub fn new(start: Position) -> Self {
        Self {
            entries: vec![Entry {
                kind: MoveType::Init,
                state: start,
                starts_move: true,
            }],
        }
    }

    pub fn current(&self) -> &Position {
        &self
            .entries
            .last()
            .expect("the history has its start")
            .state
    }

    /// The state before the last step, if there was a step.
    pub fn previous(&self) -> Option<&Position> {
        let n = self.entries.len();
        (n > 1).then(|| &self.entries[n - 2].state)
    }

    /// The kinds of all steps so far, starting with `MoveType::Init`.
    pub fn kinds(&self) -> impl Iterator<Item = MoveType> + '_ {
        self.entries.iter().map(|entry| entry.kind)
    }

    /// Adds a step, either as a move of its own or as part of the last one.
    pub fn push(&mut self, kind: MoveType, state: Position, starts_move: bool) {
        self.entries.push(Entry {
            kind,
            state,
            starts_move,
        });
    }

    /// Takes back the last move, all of its steps.
    pub fn undo(&mut self) {
        while self.entries.len() > 1 {
            let entry = self.entries.pop().expect("more than the start");
            if entry.starts_move {
                break;
            }
        }
    }
}

#[derive(Resource, Debug, Deref, DerefMut)]
pub struct StaticLevel(pub bevyban_core::StaticLevel);

impl StaticLevel {
    pub fn new(width: usize, height: usize) -> Self {
        Self(bevyban_core::StaticLevel::new(width, height))
    }
}

/// Where the player and the boxes are. Boxes keep their place in `boxes`
/// as they move, so box `i` is always the one drawn by entity `i` of
/// `BoxEntities`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Position {
    pub player: Pos,
    pub boxes: Vec<Pos>,
}

impl Position {
    pub fn has_box(&self, cell: Pos) -> bool {
        self.boxes.contains(&cell)
    }

    /// The position as the solver and core's rules take it.
    pub fn to_move_state(&self, level: &bevyban_core::StaticLevel) -> MoveState {
        let mut boxes = FixedBitSet::with_capacity(level.width * level.height);
        for cell in &self.boxes {
            boxes.insert(cell.0);
        }
        MoveState {
            player: self.player,
            boxes,
        }
    }

    /// The player's step in `direction` by core's rules: a walk, or a push
    /// of the box in front, or `None` if a wall or a second box blocks it.
    pub fn step(
        &self,
        level: &bevyban_core::StaticLevel,
        direction: Direction,
    ) -> Option<(MoveType, Position)> {
        let mut state = self.to_move_state(level);
        let kind = state.move_player(direction, level)?;
        let mut next = self.clone();
        next.player = state.player;
        if kind == MoveType::Push {
            // The pushed box was where the player is now.
            let pushed = self
                .boxes
                .iter()
                .position(|&cell| cell == state.player)
                .expect("a push moves a box");
            next.boxes[pushed] = state
                .player
                .add_dir(direction, level.width, level.height)
                .expect("the box moved within the level");
        }
        Some((kind, next))
    }
}

/// The entities drawing the boxes, in the order of `Position::boxes`.
#[derive(Resource, Debug, Deref)]
pub struct BoxEntities(pub Vec<Entity>);

/// Puts the player and the boxes on their cells, whenever the position
/// changes.
#[allow(clippy::complexity)]
pub(super) fn sync_transforms(
    static_lvl: If<Res<StaticLevel>>,
    history: If<Res<History>>,
    box_entities: If<Res<BoxEntities>>,
    mut player_query: Query<&mut Transform, (With<Player>, Without<BoxTile>)>,
    mut box_query: Query<&mut Transform, (With<BoxTile>, Without<Player>)>,
) {
    let Ok(mut player_transform) = player_query.single_mut() else {
        return;
    };
    let level = history.current();
    let grid = Grid::of(&static_lvl);

    player_transform.translation = grid.at(level.player, Z_PLAYER);

    for (&cell, &entity) in level.boxes.iter().zip(box_entities.iter()) {
        if let Ok(mut transform) = box_query.get_mut(entity) {
            transform.translation = grid.at(cell, Z_BOX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{History, Position};
    use bevyban_core::{Direction, MoveType, Pos, StaticLevel};

    fn at(cell: usize) -> Position {
        Position {
            player: Pos(cell),
            ..Default::default()
        }
    }

    /// `#.$ $@#`: two boxes in a corridor, the player at the right.
    fn corridor() -> (StaticLevel, Position) {
        let mut level = StaticLevel::new(7, 1);
        level.walls.insert(0);
        level.walls.insert(6);
        level.goals.insert(1);
        let position = Position {
            player: Pos(5),
            boxes: vec![Pos(2), Pos(4)],
        };
        (level, position)
    }

    #[test]
    fn steps_walk_and_push_by_the_rules() {
        let (level, position) = corridor();
        // Pushing the near box keeps it in its place in the list.
        let (kind, pushed) = position.step(&level, Direction::Left).unwrap();
        assert_eq!(kind, MoveType::Push);
        assert_eq!(pushed.player, Pos(4));
        assert_eq!(pushed.boxes, vec![Pos(2), Pos(3)]);
        // Two boxes in a row don't move.
        assert_eq!(pushed.step(&level, Direction::Left), None);
        // Walking back.
        let (kind, walked) = pushed.step(&level, Direction::Right).unwrap();
        assert_eq!(kind, MoveType::Move);
        assert_eq!(walked.boxes, pushed.boxes);
        // Into the wall.
        assert_eq!(walked.step(&level, Direction::Right), None);
    }

    #[test]
    fn undo_takes_back_a_whole_move() {
        let mut level = History::new(at(0));
        level.push(MoveType::Move, at(1), true);
        level.push(MoveType::Move, at(2), true);
        level.push(MoveType::Push, at(3), false);
        level.push(MoveType::Move, at(4), false);

        level.undo();
        assert_eq!(level.current().player, Pos(1));
        level.undo();
        assert_eq!(level.current().player, Pos(0));
    }

    #[test]
    fn undo_keeps_the_start() {
        let mut level = History::new(at(0));
        level.push(MoveType::Move, at(1), false);
        level.undo();
        level.undo();
        assert_eq!(level.current().player, Pos(0));
        assert_eq!(level.previous().map(|s| s.player), None);
        assert_eq!(level.kinds().collect::<Vec<_>>(), vec![MoveType::Init]);
    }
}
