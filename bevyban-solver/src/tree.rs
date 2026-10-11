use crate::level::LevelData;
use crate::state::State;
use crate::zobrist::Zobrist;
use bevyban_core::{Direction, Pos};
use fixedbitset::FixedBitSet;
use std::num::NonZeroU32;
use std::ops::Index;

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

/// Index of a `Node` in a `SearchTree`. Non-zero, so `Option<NodeId>` is as
/// small as `NodeId` itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NodeId(NonZeroU32);

impl NodeId {
    fn index(self) -> usize {
        self.0.get() as usize - 1
    }
}

/// Every state the search has queued, each linked to the push that reached
/// it. The states are stored packed, so a queue only has to hold an
/// `Option<NodeId>` (`None` for the root) instead of a whole `State`.
pub(crate) struct SearchTree {
    /// Kept unpacked: it is the only state that may have a box on a dead
    /// square, which `BoxPacking` has no bit for.
    root: State,
    packing: BoxPacking,
    nodes: Vec<Node>,
    /// Canonical player of each node's state, as a cell index.
    players: Vec<u16>,
    /// Packed boxes of each node's state, `packing.words` per node.
    boxes: Vec<u64>,
}

impl SearchTree {
    pub(crate) fn new(data: &LevelData, root: State) -> Self {
        Self {
            root,
            packing: BoxPacking::new(&data.goal_reachable),
            nodes: Vec::new(),
            players: Vec::new(),
            boxes: Vec::new(),
        }
    }

    /// Adds `state`, reached from `parent` by pushing `push` with the player
    /// standing on `from`. No box of `state` may be on a dead square.
    pub(crate) fn push(
        &mut self,
        parent: Option<NodeId>,
        from: Pos,
        push: Direction,
        state: &State,
    ) -> NodeId {
        self.nodes.push(Node {
            from: cell_u16(from),
            push,
            parent,
        });
        self.players.push(cell_u16(state.canonical_player()));
        self.packing.pack(state.boxes(), &mut self.boxes);

        // The id is the new length, i.e. the index plus one.
        let id = u32::try_from(self.nodes.len()).expect("at most u32::MAX - 1 pushes");
        NodeId(NonZeroU32::new(id).expect("the length after a push is non-zero"))
    }

    /// Writes the state of `node` (the root for `None`) into `state`, reusing
    /// its buffers.
    pub(crate) fn load(&self, node: Option<NodeId>, state: &mut State, zobrist: &Zobrist) {
        let Some(id) = node else {
            state.clone_from(&self.root);
            return;
        };

        let index = id.index();
        let words = self.packing.words;
        let boxes = &self.boxes[index * words..][..words];
        let player = Pos(usize::from(self.players[index]));
        state.assign(player, self.packing.unpack(boxes), zobrist);
    }
}

impl Index<NodeId> for SearchTree {
    type Output = Node;

    fn index(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }
}

fn cell_u16(cell: Pos) -> u16 {
    u16::try_from(cell.0).expect("levels have at most u16::MAX cells")
}

/// Box sets as one bit per live cell (a cell a box can still be pushed to a
/// goal from) instead of one per map cell. Live cells are usually a small
/// part of the map, so most levels need only one or two words per state.
struct BoxPacking {
    /// `bit[cell]`: the cell's bit number, `NOT_LIVE` for dead cells.
    bit: Vec<u16>,
    /// `cell[bit]`: the inverse of `bit`.
    cell: Vec<u16>,
    /// Words per packed box set.
    words: usize,
}

const NOT_LIVE: u16 = u16::MAX;

impl BoxPacking {
    fn new(live: &FixedBitSet) -> Self {
        let mut bit = vec![NOT_LIVE; live.len()];
        let mut cell = Vec::new();
        for live_cell in live.ones() {
            bit[live_cell] = u16::try_from(cell.len()).expect("fewer live cells than u16::MAX");
            cell.push(u16::try_from(live_cell).expect("levels have at most u16::MAX cells"));
        }
        let words = cell.len().div_ceil(64);

        Self { bit, cell, words }
    }

    /// Appends `boxes` packed to `out`.
    fn pack(&self, boxes: &FixedBitSet, out: &mut Vec<u64>) {
        let start = out.len();
        out.resize(start + self.words, 0);
        let packed = &mut out[start..];

        for cell in boxes.ones() {
            let bit = self.bit[cell];
            debug_assert_ne!(bit, NOT_LIVE, "box on dead square {cell}");
            let bit = usize::from(bit);
            packed[bit / 64] |= 1 << (bit % 64);
        }
    }

    /// The cells of a box set packed by `pack`, in increasing order.
    fn unpack<'a>(&'a self, packed: &'a [u64]) -> impl Iterator<Item = usize> + 'a {
        packed.iter().enumerate().flat_map(move |(word, &bits)| {
            let mut bits = bits;
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let bit = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                Some(usize::from(self.cell[word * 64 + bit]))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Node, NodeId, SearchTree};
    use crate::level::LevelData;
    use crate::state::State;
    use bevyban_core::{Direction, Pos, parse_sok};

    #[test]
    fn nodes_are_small() {
        assert_eq!(size_of::<Node>(), 8);
        assert_eq!(size_of::<Option<NodeId>>(), 4);
    }

    #[test]
    fn states_round_trip() {
        // 72 live cells, so the packed boxes span two words, and the box on
        // the bottom row lands in the second one.
        let level = "\
##############
#.          .#
# $          #
#   $  $     #
#      @     #
#            #
#.    $     .#
##############
";
        let levels = parse_sok(level).unwrap();
        let (level, start) = levels[0].to_solver_level();
        let data = LevelData::new(&level);
        let root = State::from_movestate(&start, &data.zobrist, start.player);

        let mut tree = SearchTree::new(&data, root.clone());
        assert_eq!(tree.packing.words, 2);

        let mut pushed = root.clone();
        let first_box = root.boxes().ones().next().unwrap();
        pushed.move_box(Pos(first_box), Pos(first_box + 1), &data.zobrist);
        pushed.set_canonical_player(Pos(15), &data.zobrist);
        let id = tree.push(None, Pos(first_box - 1), Direction::Right, &pushed);

        let mut loaded = root.clone();
        tree.load(Some(id), &mut loaded, &data.zobrist);
        assert_eq!(loaded.boxes(), pushed.boxes());
        assert_eq!(loaded.canonical_player(), pushed.canonical_player());
        assert_eq!(loaded.zobrist, pushed.zobrist);

        tree.load(None, &mut loaded, &data.zobrist);
        assert_eq!(loaded.boxes(), root.boxes());
        assert_eq!(loaded.zobrist, root.zobrist);
    }

    #[test]
    fn ids_index_their_node() {
        let level = "#####\n#@$.#\n#####\n";
        let levels = parse_sok(level).unwrap();
        let (level, start) = levels[0].to_solver_level();
        let data = LevelData::new(&level);
        let root = State::from_movestate(&start, &data.zobrist, start.player);

        let mut tree = SearchTree::new(&data, root.clone());
        let first = tree.push(None, Pos(6), Direction::Right, &root);
        let second = tree.push(Some(first), Pos(7), Direction::Right, &root);

        assert_eq!(tree[first].from(), Pos(6));
        assert_eq!(tree[first].parent(), None);
        assert_eq!(tree[second].push(), Direction::Right);
        assert_eq!(tree[second].parent(), Some(first));
    }
}
