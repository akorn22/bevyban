use crate::zobrist::{Zobrist, ZobristHash};
use bevyban_core::{Direction, MoveState, Pos, StaticLevel};
use fixedbitset::FixedBitSet;
use std::num::NonZeroU32;
use std::ops::Index;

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

    #[inline]
    pub(crate) fn is_solved(&self, map: &StaticLevel) -> bool {
        self.boxes.ones().all(|b| map.goals.contains(b))
    }
}

/// One push in the search tree, used to reconstruct the solution. Kept to 8
/// bytes because the search stores one per visited state.
pub(crate) struct Node {
    /// Where the player stood before the push, as a cell index.
    from: u16,
    push: Direction,
    parent: Option<NodeId>,
}

impl Node {
    pub(crate) fn from(&self) -> Pos {
        Pos(usize::from(self.from))
    }

    pub(crate) fn push(&self) -> Direction {
        self.push
    }

    pub(crate) fn parent(&self) -> Option<NodeId> {
        self.parent
    }
}

/// Index of a `Node` in a `PushTree`. Non-zero, so `Option<NodeId>` is as
/// small as `NodeId` itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NodeId(NonZeroU32);

/// All pushes made during a search, each linked to the push before it.
#[derive(Default)]
pub(crate) struct PushTree {
    nodes: Vec<Node>,
}

impl PushTree {
    pub(crate) fn push(&mut self, parent: Option<NodeId>, from: Pos, push: Direction) -> NodeId {
        let from = u16::try_from(from.0).expect("levels have at most u16::MAX cells");
        self.nodes.push(Node { from, push, parent });

        // The id is the new length, i.e. the index plus one.
        let id = u32::try_from(self.nodes.len()).expect("at most u32::MAX - 1 pushes");
        NodeId(NonZeroU32::new(id).expect("the length after a push is non-zero"))
    }
}

impl Index<NodeId> for PushTree {
    type Output = Node;

    fn index(&self, id: NodeId) -> &Node {
        &self.nodes[id.0.get() as usize - 1]
    }
}

#[cfg(test)]
mod tests {
    use super::{Node, NodeId, PushTree};
    use bevyban_core::{Direction, Pos};

    #[test]
    fn nodes_are_small() {
        assert_eq!(size_of::<Node>(), 8);
        assert_eq!(size_of::<Option<NodeId>>(), 4);
    }

    #[test]
    fn ids_index_their_node() {
        let mut tree = PushTree::default();
        let root = tree.push(None, Pos(3), Direction::Up);
        let child = tree.push(Some(root), Pos(7), Direction::Left);

        assert_eq!(tree[root].from(), Pos(3));
        assert_eq!(tree[root].parent(), None);
        assert_eq!(tree[child].push(), Direction::Left);
        assert_eq!(tree[child].parent(), Some(root));
    }
}
