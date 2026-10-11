pub(crate) mod expand;
pub(crate) mod tree;
pub(crate) mod zobrist;

use crate::state::zobrist::{Zobrist, ZobristHash};
use bevyban_core::{MoveState, Pos, StaticLevel};
use fixedbitset::FixedBitSet;

/// A search state: box positions plus the player's reachable region,
/// identified by its lowest-index cell. States that differ only in where the
/// player stands inside the same region are the same search node.
/// see: http://sokobano.de/wiki/index.php?title=Solver#Normalizing_the_player_position
#[derive(Debug, Clone)]
pub(crate) struct State {
    canonical_player: Pos,
    boxes: FixedBitSet,
    pub(crate) zobrist: ZobristHash,
}

impl State {
    pub(crate) fn from_movestate(
        state: &MoveState,
        zobrist: &Zobrist,
        canonical_player: Pos,
    ) -> Self {
        Self::new(canonical_player, state.boxes.clone(), zobrist)
    }

    pub(crate) fn new(canonical_player: Pos, boxes: FixedBitSet, zobrist: &Zobrist) -> Self {
        let hash = zobrist.hash(canonical_player, &boxes);

        Self {
            canonical_player,
            boxes,
            zobrist: hash,
        }
    }

    pub(crate) fn canonical_player(&self) -> Pos {
        self.canonical_player
    }

    pub(crate) fn set_canonical_player(&mut self, player: Pos, zobrist: &Zobrist) {
        self.zobrist.0 ^= zobrist.player[self.canonical_player.0];
        self.zobrist.0 ^= zobrist.player[player.0];

        self.canonical_player = player;
    }

    pub(crate) fn boxes(&self) -> &FixedBitSet {
        &self.boxes
    }

    pub(crate) fn move_box(&mut self, from: Pos, to: Pos, zobrist: &Zobrist) {
        debug_assert!(self.boxes.contains(from.0));
        debug_assert!(!self.boxes.contains(to.0));

        self.zobrist.0 ^= zobrist.boxes[from.0];
        self.zobrist.0 ^= zobrist.boxes[to.0];

        self.boxes.remove(from.0);
        self.boxes.insert(to.0);
    }

    /// Replaces the player and boxes, reusing the box buffer.
    pub(crate) fn assign(
        &mut self,
        canonical_player: Pos,
        boxes: impl IntoIterator<Item = usize>,
        zobrist: &Zobrist,
    ) {
        let mut hash = zobrist.player[canonical_player.0];
        self.boxes.clear();
        for cell in boxes {
            self.boxes.insert(cell);
            hash ^= zobrist.boxes[cell];
        }

        self.canonical_player = canonical_player;
        self.zobrist = ZobristHash(hash);
    }

    #[inline]
    pub(crate) fn is_solved(&self, map: &StaticLevel) -> bool {
        self.boxes.ones().all(|b| map.goals.contains(b))
    }
}
