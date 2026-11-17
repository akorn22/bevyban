use crate::level::LevelData;
use crate::state::State;
use crate::state::expand::Successor;
use bevyban_core::{Direction, Pos};
use fixedbitset::FixedBitSet;
use hashbrown::HashTable;
use std::num::{NonZeroU8, NonZeroU32};
use std::ops::Index;
use std::sync::Arc;

/// The pushes that reached a state in the search tree, of one box in `pushes` pushes in the same direction.
/// Used to reconstruct the solution.
pub(crate) struct Node {
    /// Where the player stood before the first push, as a cell index.
    from: u16,
    push: Direction,
    /// How often the box was pushed.
    pushes: NonZeroU8,
    parent: Option<NodeId>,
}

impl Node {
    pub(crate) fn from(&self) -> Pos {
        Pos(usize::from(self.from))
    }

    pub(crate) fn push(&self) -> Direction {
        self.push
    }

    pub(crate) fn pushes(&self) -> NonZeroU8 {
        self.pushes
    }

    pub(crate) fn parent(&self) -> Option<NodeId> {
        self.parent
    }
}

/// Index of a `Node` in a `SearchTree`. Non-zero, so `Option<NodeId>` is as
/// small as `NodeId` itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct NodeId(NonZeroU32);

impl NodeId {
    /// The node whose state is in `slot`, which must not be the root's.
    fn from_slot(slot: usize) -> Self {
        let id = u32::try_from(slot).expect("at most u32::MAX - 1 pushes");
        Self(NonZeroU32::new(id).expect("slot 0 is the root's"))
    }

    fn index(self) -> usize {
        self.0.get() as usize - 1
    }

    /// `node` as a number, 0 for the root. `from_raw` turns it back.
    pub(crate) fn to_raw(node: Option<NodeId>) -> u32 {
        node.map_or(0, |id| id.0.get())
    }

    pub(crate) fn from_raw(raw: u32) -> Option<NodeId> {
        NonZeroU32::new(raw).map(Self)
    }
}

/// Every state the search has reached, each linked to the push that reached
/// it, plus a per-state `T` (A* keeps the push count there).
///
/// States are stored packed, one slot each: slot 0 is the root and slot `id`
/// belongs to node `id`, so `Option<NodeId>` (`None` for the root) identifies
/// a state and is all a queue has to hold. A hash table over the slots finds
/// duplicates: it is keyed by the Zobrist hash but compares the packed states
/// themselves, so two different states with the same hash are never merged.
pub(crate) struct SearchTree<T> {
    packing: BoxPacking,
    /// For the Zobrist keys, which restore the hash of a loaded state.
    data: Arc<LevelData>,
    /// The push that led to each node; the root has none.
    nodes: Vec<Node>,
    /// Canonical player of each slot's state, as a cell index.
    players: Vec<u16>,
    /// Packed boxes of each slot's state, `packing.words` per slot.
    boxes: Vec<u64>,
    /// Low half of each slot's Zobrist hash (see `table_hash`), so growing the
    /// table doesn't have to recompute hashes from the packed boxes.
    hashes: Vec<u32>,
    extra: Vec<T>,
    /// Packed boxes of the state being inserted.
    candidate: Vec<u64>,
    /// Each stored state's current node. A* can store a state again when it
    /// finds a cheaper path to it; the entry then points to the new node.
    table: HashTable<Option<NodeId>>,
}

impl<T> SearchTree<T> {
    /// `None` if `root` has a box on a dead square: then the level can't be
    /// solved, and the box has no bit in the packed form.
    pub(crate) fn new(data: Arc<LevelData>, root: &State, extra: T) -> Option<Self> {
        let mut tree = Self {
            packing: BoxPacking::new(&data.goal_reachable),
            data,
            nodes: Vec::new(),
            players: vec![cell_u16(root.canonical_player())],
            boxes: Vec::new(),
            hashes: vec![root.zobrist.0 as u32],
            extra: vec![extra],
            candidate: Vec::new(),
            table: HashTable::new(),
        };
        if !tree.packing.pack(root.boxes(), &mut tree.boxes) {
            return None;
        }
        tree.table
            .insert_unique(table_hash(root.zobrist.0 as u32), None, |_| {
                unreachable!("the table is empty, so there is nothing to rehash")
            });

        Some(tree)
    }

    /// Number of distinct states stored.
    pub(crate) fn len(&self) -> usize {
        self.table.len()
    }

    /// Stores `successor`, a push from the state of `parent`, unless the same
    /// state is already stored. In that case `replace` gets the stored state's
    /// `T` and decides whether to store it again under a new node anyway, e.g.
    /// because this path is cheaper.
    ///
    /// Returns the new node, or `None` for a duplicate that wasn't replaced.
    /// No box of the successor may be on a dead square.
    pub(crate) fn insert(
        &mut self,
        parent: Option<NodeId>,
        successor: &Successor,
        extra: T,
        replace: impl FnOnce(&T) -> bool,
    ) -> Option<NodeId> {
        let Successor {
            push,
            pushes,
            from,
            player,
            hash,
            ..
        } = *successor;
        let words = self.packing.words;
        let player = cell_u16(player);
        let mut candidate = std::mem::take(&mut self.candidate);
        self.pack_successor(parent, successor, &mut candidate);

        let hash = hash.0 as u32;
        let (players, boxes) = (&self.players, &self.boxes);
        let is_same = |entry: &Option<NodeId>| {
            is_same_state(players, boxes, words, *entry, player, &candidate)
        };

        let id = NodeId::from_slot(self.players.len());
        match self.table.find_mut(table_hash(hash), is_same) {
            Some(entry) => {
                if !replace(&self.extra[slot_of(*entry)]) {
                    self.candidate = candidate;
                    return None;
                }
                *entry = Some(id);
            }
            None => {
                let hashes = &self.hashes;
                self.table
                    .insert_unique(table_hash(hash), Some(id), |&entry| {
                        table_hash(hashes[slot_of(entry)])
                    });
            }
        }

        self.nodes.push(Node {
            from: cell_u16(from),
            push,
            pushes,
            parent,
        });
        self.players.push(player);
        self.boxes.extend_from_slice(&candidate);
        self.hashes.push(hash);
        self.extra.push(extra);
        self.candidate = candidate;
        Some(id)
    }

    /// The `T` stored for `successor`'s state, a push from the state of
    /// `parent`, if the state is stored. Doesn't change the tree, so several
    /// threads can check their successors at once; `candidate` is scratch
    /// space for the packed state.
    pub(crate) fn get(
        &self,
        parent: Option<NodeId>,
        successor: &Successor,
        candidate: &mut Vec<u64>,
    ) -> Option<&T> {
        self.pack_successor(parent, successor, candidate);
        let player = cell_u16(successor.player);
        let entry = self
            .table
            .find(table_hash(successor.hash.0 as u32), |entry| {
                is_same_state(
                    &self.players,
                    &self.boxes,
                    self.packing.words,
                    *entry,
                    player,
                    candidate,
                )
            })?;
        Some(&self.extra[slot_of(*entry)])
    }

    /// Packs the boxes of `successor`'s state into `out`. They are the
    /// parent's with one box moved, so this is O(1) instead of going through
    /// all of its boxes.
    fn pack_successor(&self, parent: Option<NodeId>, successor: &Successor, out: &mut Vec<u64>) {
        let words = self.packing.words;
        out.clear();
        out.extend_from_slice(&self.boxes[slot_of(parent) * words..][..words]);
        self.packing
            .move_box(out, successor.box_from, successor.box_to);
    }

    /// Whether `node` is still the current node of its state, i.e. no cheaper
    /// path to the state was stored after it.
    pub(crate) fn is_current(&self, node: Option<NodeId>) -> bool {
        let hash = self.hashes[slot_of(node)];
        self.table
            .find(table_hash(hash), |&entry| entry == node)
            .is_some()
    }

    /// Writes the state of `node` (the root for `None`) into `state`, reusing
    /// its buffers.
    pub(crate) fn load(&self, node: Option<NodeId>, state: &mut State) {
        let slot = slot_of(node);
        let words = self.packing.words;
        let boxes = &self.boxes[slot * words..][..words];
        let player = Pos(usize::from(self.players[slot]));
        state.assign(player, self.packing.unpack(boxes), &self.data.zobrist);
    }
}

impl<T> Index<NodeId> for SearchTree<T> {
    type Output = Node;

    fn index(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }
}

/// The table's hash for a state, from the low half of its Zobrist hash, which
/// is all `SearchTree` stores per state. Duplicates are still found exactly,
/// as the table compares the states themselves; a shorter hash only means a
/// few more comparisons.
///
/// Multiplying by an odd constant spreads the 32 bits over 64: the low bits
/// that pick the bucket stay uniform, and the top bits that hashbrown uses as
/// a tag depend on all 32 bits.
/// see: https://en.wikipedia.org/wiki/Hash_function#Fibonacci_hashing
fn table_hash(hash: u32) -> u64 {
    u64::from(hash).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// Whether the stored state `entry` is the state with canonical `player` and
/// packed boxes `candidate`.
fn is_same_state(
    players: &[u16],
    boxes: &[u64],
    words: usize,
    entry: Option<NodeId>,
    player: u16,
    candidate: &[u64],
) -> bool {
    let slot = slot_of(entry);
    players[slot] == player && boxes[slot * words..][..words] == *candidate
}

/// The slot holding the state of `node`.
fn slot_of(node: Option<NodeId>) -> usize {
    node.map_or(0, |id| id.0.get() as usize)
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

    /// Moves a box from `from` to `to` in a packed box set. Both cells must be
    /// live.
    fn move_box(&self, packed: &mut [u64], from: Pos, to: Pos) {
        let (from, to) = (usize::from(self.bit[from.0]), usize::from(self.bit[to.0]));
        packed[from / 64] &= !(1 << (from % 64));
        packed[to / 64] |= 1 << (to % 64);
    }

    /// Appends `boxes` packed to `out`. Appends nothing and returns `false`
    /// if a box is on a dead square.
    fn pack(&self, boxes: &FixedBitSet, out: &mut Vec<u64>) -> bool {
        let start = out.len();
        out.resize(start + self.words, 0);

        for cell in boxes.ones() {
            let bit = self.bit[cell];
            if bit == NOT_LIVE {
                out.truncate(start);
                return false;
            }
            let bit = usize::from(bit);
            out[start + bit / 64] |= 1 << (bit % 64);
        }
        true
    }

    /// The cells of a box set packed by `pack`, in increasing order.
    fn unpack<'a>(&'a self, packed: &'a [u64]) -> impl Iterator<Item = Pos> + 'a {
        self.bits(packed)
            .map(|bit| Pos(usize::from(self.cell[bit])))
    }

    /// The set bit numbers of a packed box set, in increasing order.
    fn bits(&self, packed: &[u64]) -> impl Iterator<Item = usize> {
        packed.iter().enumerate().flat_map(|(word, &bits)| {
            let mut bits = bits;
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let bit = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                Some(word * 64 + bit)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Node, NodeId, SearchTree};
    use crate::level::LevelData;
    use crate::state::State;
    use crate::state::expand::Successor;
    use crate::test_helper::level;
    use bevyban_core::{Direction, Pos};
    use std::num::NonZeroU8;
    use std::sync::Arc;

    fn setup(xsb: &str) -> (Arc<LevelData>, State) {
        let (level, start) = level(xsb);
        let data = Arc::new(LevelData::new(&level));
        let root = State::from_movestate(&start, &data.zobrist, start.player);
        (data, root)
    }

    /// 72 live cells, so the packed boxes span two words, and the box on the
    /// bottom row lands in the second one.
    const ROOM: &str = "\
##############
#.          .#
# $          #
#   $  $     #
#      @     #
#            #
#.    $     .#
##############
";

    fn first_box(state: &State) -> Pos {
        Pos(state.boxes().ones().next().unwrap())
    }

    /// `root` with its first box pushed one cell to the right.
    fn pushed(data: &LevelData, root: &State) -> State {
        let mut state = root.clone();
        let first = first_box(root);
        state.move_box(first, Pos(first.0 + 1), &data.zobrist);
        state.set_canonical_player(Pos(15), &data.zobrist);
        state
    }

    /// `state` as a successor that moved a box from `box_from` to `box_to`.
    fn successor(state: &State, box_from: Pos, box_to: Pos) -> Successor {
        Successor {
            push: Direction::Right,
            pushes: NonZeroU8::MIN,
            from: Pos(box_from.0 - 1),
            box_from,
            box_to,
            player: state.canonical_player(),
            hash: state.zobrist,
        }
    }

    /// `pushed` as a successor of `root`.
    fn push_of(root: &State, pushed: &State) -> Successor {
        let first = first_box(root);
        successor(pushed, first, Pos(first.0 + 1))
    }

    /// `state` as a successor of a state with the same boxes.
    fn same_boxes(state: &State) -> Successor {
        let first = first_box(state);
        successor(state, first, first)
    }

    #[test]
    fn nodes_are_small() {
        assert_eq!(size_of::<Node>(), 8);
        assert_eq!(size_of::<Option<NodeId>>(), 4);
    }

    #[test]
    fn states_round_trip() {
        let (data, root) = setup(ROOM);
        let mut tree = SearchTree::new(Arc::clone(&data), &root, ()).unwrap();
        assert_eq!(tree.packing.words, 2);

        let pushed = pushed(&data, &root);
        let id = tree.insert(None, &push_of(&root, &pushed), (), |_| false);
        let id = id.unwrap();

        let mut loaded = root.clone();
        tree.load(Some(id), &mut loaded);
        assert_eq!(loaded.boxes(), pushed.boxes());
        assert_eq!(loaded.canonical_player(), pushed.canonical_player());
        assert_eq!(loaded.zobrist, pushed.zobrist);

        tree.load(None, &mut loaded);
        assert_eq!(loaded.boxes(), root.boxes());
        assert_eq!(loaded.zobrist, root.zobrist);
    }

    #[test]
    fn duplicates_are_rejected_unless_replaced() {
        let (data, root) = setup(ROOM);
        let mut tree = SearchTree::new(Arc::clone(&data), &root, 5u16).unwrap();
        let pushed = pushed(&data, &root);
        let push = push_of(&root, &pushed);

        // The root itself is already stored.
        assert_eq!(tree.insert(None, &same_boxes(&root), 1, |_| false), None);

        let first = tree.insert(None, &push, 3, |_| false).unwrap();
        assert_eq!(tree.insert(None, &push, 4, |&best| 4 < best), None);
        assert_eq!(tree.len(), 2);

        // A cheaper path stores the state again and makes the old node stale.
        let cheaper = tree.insert(None, &push, 2, |&best| 2 < best).unwrap();
        assert_eq!(tree.len(), 2);
        assert!(!tree.is_current(Some(first)));
        assert!(tree.is_current(Some(cheaper)));
        assert!(tree.is_current(None));
    }

    #[test]
    fn equal_hashes_are_not_merged() {
        let (data, root) = setup(ROOM);
        let mut tree = SearchTree::new(Arc::clone(&data), &root, ()).unwrap();

        // A different state that claims the root's hash.
        let mut collision = pushed(&data, &root);
        collision.zobrist = root.zobrist;
        let id = tree.insert(None, &push_of(&root, &collision), (), |_| false);

        assert!(id.is_some());
        assert_eq!(tree.len(), 2);
    }

    #[test]
    fn root_on_dead_square_is_rejected() {
        // The box is in a corner without a goal.
        let (data, root) = setup("#####\n#$ .#\n#@  #\n#####\n");
        assert!(SearchTree::new(Arc::clone(&data), &root, ()).is_none());
    }

    #[test]
    fn table_grows_and_keeps_every_state() {
        // Enough states to make the table resize, which rebuilds the table
        // from the stored hashes.
        let (data, root) = setup(ROOM);
        let mut tree = SearchTree::new(Arc::clone(&data), &root, ()).unwrap();
        let mut ids = Vec::new();
        for player in 0..100 {
            let mut state = root.clone();
            state.set_canonical_player(Pos(player), &data.zobrist);
            if state.zobrist != root.zobrist {
                ids.push((tree.insert(None, &same_boxes(&state), (), |_| false), state));
            }
        }

        assert!(ids.iter().all(|(id, _)| id.is_some()));
        for (id, state) in &ids {
            assert!(tree.is_current(*id));
            assert_eq!(tree.insert(None, &same_boxes(state), (), |_| false), None);
        }
    }

    #[test]
    fn ids_index_their_node() {
        let (data, root) = setup(ROOM);
        let mut tree = SearchTree::new(Arc::clone(&data), &root, ()).unwrap();
        let pushed = pushed(&data, &root);
        let mut pushed_twice = pushed.clone();
        pushed_twice.set_canonical_player(Pos(16), &data.zobrist);

        let first = tree.insert(None, &push_of(&root, &pushed), (), |_| false);
        let first = first.unwrap();
        let mut second_push = same_boxes(&pushed_twice);
        second_push.push = Direction::Left;
        let second = tree
            .insert(Some(first), &second_push, (), |_| false)
            .unwrap();

        assert_eq!(tree[first].from(), Pos(first_box(&root).0 - 1));
        assert_eq!(tree[first].parent(), None);
        assert_eq!(tree[second].push(), Direction::Left);
        assert_eq!(tree[second].parent(), Some(first));
    }
}
