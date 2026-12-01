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
/// See `BoxPacking` for how the boxes are packed.
pub(crate) struct SearchTree<T> {
    packing: BoxPacking,
    /// For the Zobrist keys, which restore the hash of a loaded state.
    data: Arc<LevelData>,
    /// The push that led to each node; the root has none.
    nodes: Vec<Node>,
    /// Canonical player of each slot's state, as a cell index.
    players: Vec<u16>,
    /// Packed boxes of each slot's state, `packing.key_words()` per slot.
    boxes: Vec<u64>,
    /// Low half of each slot's Zobrist hash (see `table_hash`), so growing the
    /// table doesn't have to recompute hashes from the packed boxes.
    hashes: Vec<u32>,
    extra: Vec<T>,
    /// Scratch space for `insert`.
    scratch: Scratch,
    /// Each stored state's current node. A* can store a state again when it
    /// finds a cheaper path to it; the entry then points to the new node.
    table: HashTable<Option<NodeId>>,
}

impl<T> SearchTree<T> {
    /// `None` if `root` has a box on a dead square: then the level can't be
    /// solved, and the box has no bit in the packed form.
    pub(crate) fn new(data: Arc<LevelData>, root: &State, extra: T) -> Option<Self> {
        let packing = BoxPacking::new(&data.goal_reachable, root.boxes().count_ones(..));
        let mut bits = Vec::new();
        if !packing.pack(root.boxes(), &mut bits) {
            return None;
        }
        let mut boxes = Vec::new();
        packing.encode(&bits, &mut boxes);

        let mut tree = Self {
            packing,
            data,
            nodes: Vec::new(),
            players: vec![cell_u16(root.canonical_player())],
            boxes,
            hashes: vec![root.zobrist.0 as u32],
            extra: vec![extra],
            scratch: Scratch::default(),
            table: HashTable::new(),
        };
        tree.table
            .insert_unique(table_hash(root.zobrist.0 as u32), None, |_| {
                unreachable!("the table is empty, so there is nothing to rehash")
            });

        Some(tree)
    }

    /// Words per state's packed boxes, see `Lookup::key`.
    pub(crate) fn key_words(&self) -> usize {
        self.packing.key_words()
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
        let mut scratch = std::mem::take(&mut self.scratch);
        self.pack_successor(parent, successor, &mut scratch);
        let id = self.insert_packed(parent, successor, &scratch.key, extra, replace);
        self.scratch = scratch;
        id
    }

    /// Like `insert`, with the successor's boxes already packed into `key`
    /// by `Lookup::get`.
    pub(crate) fn insert_packed(
        &mut self,
        parent: Option<NodeId>,
        successor: &Successor,
        key: &[u64],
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
        let words = self.packing.key_words();
        let player = cell_u16(player);
        let hash = hash.0 as u32;
        let (players, boxes) = (&self.players, &self.boxes);
        let is_same =
            |entry: &Option<NodeId>| is_same_state(players, boxes, words, *entry, player, key);

        let id = NodeId::from_slot(self.players.len());
        match self.table.find_mut(table_hash(hash), is_same) {
            Some(entry) => {
                if !replace(&self.extra[slot_of(*entry)]) {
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
        self.boxes.extend_from_slice(key);
        self.hashes.push(hash);
        self.extra.push(extra);
        Some(id)
    }

    /// Looks successors up without changing the tree, so several threads can
    /// do it at once, each with its own `scratch`.
    pub(crate) fn lookup<'a>(&'a self, scratch: &'a mut Scratch) -> Lookup<'a, T> {
        // The scratch may hold a parent of another tree.
        scratch.parent = None;
        Lookup {
            tree: self,
            scratch,
        }
    }

    /// The packed boxes of the state in `slot`.
    fn slot_boxes(&self, slot: usize) -> &[u64] {
        let words = self.packing.key_words();
        &self.boxes[slot * words..][..words]
    }

    /// Packs the boxes of `successor`'s state into `scratch.key`. They are
    /// the parent's with one box moved, so this starts from the parent's.
    /// A rank needs the parent's boxes as bits too, which `scratch` keeps for
    /// the next successor of the same parent.
    fn pack_successor(&self, parent: Option<NodeId>, successor: &Successor, scratch: &mut Scratch) {
        let (from, to) = (successor.box_from, successor.box_to);
        let slot = slot_of(parent);
        let stored = self.slot_boxes(slot);
        scratch.key.clear();

        match &self.packing.rank {
            None => {
                scratch.key.extend_from_slice(stored);
                self.packing.move_box(&mut scratch.key, from, to);
            }
            Some(rank) => {
                self.unrank_parent(slot, rank, scratch);
                let (from, to) = (self.packing.bit_of(from), self.packing.bit_of(to));
                let moved = rank.moved(stored[0], &scratch.parent_bits, from, to);
                scratch.key.push(moved);
            }
        }
    }

    /// The `T` stored with `node`.
    pub(crate) fn extra_mut(&mut self, node: Option<NodeId>) -> &mut T {
        &mut self.extra[slot_of(node)]
    }

    /// Whether `node` is still the current node of its state, i.e. no cheaper
    /// path to the state was stored after it.
    pub(crate) fn is_current(&self, node: Option<NodeId>) -> bool {
        let hash = self.hashes[slot_of(node)];
        self.table
            .find(table_hash(hash), |&entry| entry == node)
            .is_some()
    }

    /// Unranks the boxes of the state in `slot` into `scratch.parent_bits`,
    /// unless they are there already.
    fn unrank_parent(&self, slot: usize, rank: &BoxRank, scratch: &mut Scratch) {
        if scratch.parent == Some(slot) {
            return;
        }
        scratch.parent_bits.clear();
        scratch.parent_bits.resize(self.packing.words, 0);
        for bit in rank.unrank(self.slot_boxes(slot)[0]) {
            scratch.parent_bits[bit / 64] |= 1 << (bit % 64);
        }
        scratch.parent = Some(slot);
    }

    /// Writes the state of `node` (the root for `None`) into `state`, reusing
    /// its buffers.
    pub(crate) fn load(&self, node: Option<NodeId>, state: &mut State) {
        let slot = slot_of(node);
        let player = Pos(usize::from(self.players[slot]));
        let boxes = self.slot_boxes(slot);
        let zobrist = &self.data.zobrist;
        match &self.packing.rank {
            None => state.assign(player, self.packing.unpack(boxes), zobrist),
            Some(rank) => {
                let cells = rank.unrank(boxes[0]).map(|bit| self.packing.cell_of(bit));
                state.assign(player, cells, zobrist);
            }
        }
    }
}

/// Scratch space to pack successors, see `SearchTree::lookup`.
#[derive(Default)]
pub(crate) struct Scratch {
    /// The slot whose boxes `parent_bits` holds as bits, when they are ranked.
    parent: Option<usize>,
    parent_bits: Vec<u64>,
    /// The successor's packed boxes.
    key: Vec<u64>,
}

/// Looks successors up in a `SearchTree`, see `SearchTree::lookup`.
pub(crate) struct Lookup<'a, T> {
    tree: &'a SearchTree<T>,
    scratch: &'a mut Scratch,
}

impl<'a, T> Lookup<'a, T> {
    /// Like `SearchTree::load`. Looking up successors of `node` next is then
    /// cheaper, as its boxes are unpacked already.
    pub(crate) fn load(&mut self, node: Option<NodeId>, state: &mut State) {
        let tree = self.tree;
        let Some(rank) = &tree.packing.rank else {
            tree.load(node, state);
            return;
        };
        let slot = slot_of(node);
        tree.unrank_parent(slot, rank, self.scratch);
        let player = Pos(usize::from(tree.players[slot]));
        let boxes = tree.packing.unpack(&self.scratch.parent_bits);
        state.assign(player, boxes, &tree.data.zobrist);
    }

    /// The packed boxes of the successor last passed to `get`, for
    /// `SearchTree::insert_packed`.
    pub(crate) fn key(&self) -> &[u64] {
        &self.scratch.key
    }

    /// The `T` stored for `successor`'s state, a push from the state of
    /// `parent`, if the state is stored. Successors of the same parent in a
    /// row are cheaper to look up.
    pub(crate) fn get(&mut self, parent: Option<NodeId>, successor: &Successor) -> Option<&'a T> {
        let tree = self.tree;
        tree.pack_successor(parent, successor, self.scratch);
        let player = cell_u16(successor.player);
        let candidate = &self.scratch.key;
        let entry = tree
            .table
            .find(table_hash(successor.hash.0 as u32), |entry| {
                is_same_state(
                    &tree.players,
                    &tree.boxes,
                    tree.packing.key_words(),
                    *entry,
                    player,
                    candidate,
                )
            })?;
        Some(&tree.extra[slot_of(*entry)])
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
///
/// When the bits take more than one word but the rank of the box set (see
/// `BoxRank`) fits in one, the tree stores the rank instead. The bits are
/// still what successors are built from.
struct BoxPacking {
    /// `bit[cell]`: the cell's bit number, `NOT_LIVE` for dead cells.
    bit: Vec<u16>,
    /// `cell[bit]`: the inverse of `bit`.
    cell: Vec<u16>,
    /// Words per box set as bits.
    words: usize,
    /// Set when the tree stores ranks.
    rank: Option<BoxRank>,
}

const NOT_LIVE: u16 = u16::MAX;

impl BoxPacking {
    /// Packing for sets of `boxes` boxes on the `live` cells.
    fn new(live: &FixedBitSet, boxes: usize) -> Self {
        let mut bit = vec![NOT_LIVE; live.len()];
        let mut cell = Vec::new();
        for live_cell in live.ones() {
            bit[live_cell] = u16::try_from(cell.len()).expect("fewer live cells than u16::MAX");
            cell.push(u16::try_from(live_cell).expect("levels have at most u16::MAX cells"));
        }
        let words = cell.len().div_ceil(64);
        let rank = if words > 1 {
            BoxRank::new(cell.len(), boxes)
        } else {
            None
        };

        Self {
            bit,
            cell,
            words,
            rank,
        }
    }

    /// Words per box set as the tree stores it.
    fn key_words(&self) -> usize {
        if self.rank.is_some() { 1 } else { self.words }
    }

    /// Appends a box set given as bits to `out` in the form the tree stores.
    fn encode(&self, bits: &[u64], out: &mut Vec<u64>) {
        match &self.rank {
            None => out.extend_from_slice(bits),
            Some(rank) => out.push(rank.rank(bits)),
        }
    }

    fn bit_of(&self, cell: Pos) -> usize {
        usize::from(self.bit[cell.0])
    }

    fn cell_of(&self, bit: usize) -> Pos {
        Pos(usize::from(self.cell[bit]))
    }

    /// Moves a box from `from` to `to` in a packed box set. Both cells must be
    /// live.
    fn move_box(&self, packed: &mut [u64], from: Pos, to: Pos) {
        let (from, to) = (self.bit_of(from), self.bit_of(to));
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
        self.bits(packed).map(|bit| self.cell_of(bit))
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

/// The rank of a set of `boxes` bits out of `live`, in the combinatorial
/// number system: the set with bits b_0 < b_1 < … < b_(k-1) gets
/// C(b_0, 1) + C(b_1, 2) + … + C(b_(k-1), k). Every set gets a different rank
/// below C(live, boxes), so it fits in fewer bits than one bit per live cell.
/// see: https://en.wikipedia.org/wiki/Combinatorial_number_system
struct BoxRank {
    boxes: usize,
    live: usize,
    /// `choose[j * (live + 1) + n]` = C(n, j) for `n` up to `live` and `j`
    /// up to `boxes`, saturating at `u64::MAX`. A rank only adds terms below
    /// C(live, boxes), so saturated ones are never used.
    choose: Vec<u64>,
}

impl BoxRank {
    /// `None` if the ranks don't fit in a `u64`.
    fn new(live: usize, boxes: usize) -> Option<Self> {
        if boxes > live {
            return None;
        }
        // Pascal's triangle, row by row: C(n, j) = C(n - 1, j - 1) + C(n - 1, j).
        let mut choose = vec![0u64; (boxes + 1) * (live + 1)];
        for n in 0..=live {
            choose[n] = 1;
            for j in 1..=boxes.min(n) {
                let above = choose[(j - 1) * (live + 1) + n - 1];
                let left = choose[j * (live + 1) + n - 1];
                choose[j * (live + 1) + n] = above.saturating_add(left);
            }
        }
        let rank = Self {
            boxes,
            live,
            choose,
        };
        // Ranks go up to C(live, boxes) - 1. A saturated count means more.
        (rank.choose(live, boxes) < u64::MAX).then_some(rank)
    }

    fn choose(&self, n: usize, j: usize) -> u64 {
        self.choose[j * (self.live + 1) + n]
    }

    /// The rank of the box set with `bits`, which must have `boxes` bits set.
    fn rank(&self, bits: &[u64]) -> u64 {
        let mut rank = 0;
        let mut j = 0;
        for (word, &bits) in bits.iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let bit = word * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                j += 1;
                rank += self.choose(bit, j);
            }
        }
        rank
    }

    /// The rank of the set with `rank` and `bits` after moving its box on bit
    /// `from` to the free bit `to`. Only the moved box's term and those of
    /// the boxes between `from` and `to` change, as those move one place in
    /// the order; usually there are few of them.
    fn moved(&self, rank: u64, bits: &[u64], from: usize, to: usize) -> u64 {
        // Terms are added and subtracted in any order; the result fits.
        let below = |bit: usize| count_below(bits, bit);
        let mut rank = rank.wrapping_sub(self.choose(from, below(from) + 1));
        if from < to {
            // The boxes in between move one place down in the order.
            for (j, bit) in (below(from) + 1..).zip(ones_between(bits, from, to)) {
                rank = rank
                    .wrapping_sub(self.choose(bit, j + 1))
                    .wrapping_add(self.choose(bit, j));
            }
            rank.wrapping_add(self.choose(to, below(to)))
        } else {
            // The boxes in between move one place up.
            for (j, bit) in (below(to)..).zip(ones_between(bits, to, from)) {
                rank = rank
                    .wrapping_sub(self.choose(bit, j + 1))
                    .wrapping_add(self.choose(bit, j + 2));
            }
            rank.wrapping_add(self.choose(to, below(to) + 1))
        }
    }

    /// The bits of the box set with `rank`, highest first: each is the
    /// highest b with C(b, j) ≤ the rest of the rank, for j from `boxes`
    /// down to 1.
    fn unrank(&self, rank: u64) -> impl Iterator<Item = usize> + '_ {
        let (mut rank, mut bit, mut j) = (rank, self.live, self.boxes);
        std::iter::from_fn(move || {
            if j == 0 {
                return None;
            }
            // C(j - 1, j) = 0, so this stops at j - 1 at the latest.
            bit -= 1;
            while self.choose(bit, j) > rank {
                bit -= 1;
            }
            rank -= self.choose(bit, j);
            j -= 1;
            Some(bit)
        })
    }
}

/// The number of set bits below bit `bit` of `bits`.
fn count_below(bits: &[u64], bit: usize) -> usize {
    let (word, offset) = (bit / 64, bit % 64);
    let full: u32 = bits[..word].iter().map(|bits| bits.count_ones()).sum();
    let part = bits[word] & ((1 << offset) - 1);
    (full + part.count_ones()) as usize
}

/// The set bits of `bits` strictly between `low` and `high`, in increasing
/// order.
fn ones_between(bits: &[u64], low: usize, high: usize) -> impl Iterator<Item = usize> + '_ {
    let mut bit = low;
    std::iter::from_fn(move || {
        loop {
            bit += 1;
            if bit >= high {
                return None;
            }
            // Skip to the next set bit of this word, if any.
            let (word, offset) = (bit / 64, bit % 64);
            let rest = bits[word] >> offset;
            if rest == 0 {
                bit = (word + 1) * 64 - 1;
                continue;
            }
            bit += rest.trailing_zeros() as usize;
            return (bit < high).then_some(bit);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{BoxRank, Node, NodeId, SearchTree};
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
    fn ranks_number_all_box_sets() {
        // C(9, 3) = 84 sets of 3 bits out of 9.
        let rank = BoxRank::new(9, 3).unwrap();
        let mut seen = vec![false; 84];
        for bits in 0u64..1 << 9 {
            if bits.count_ones() != 3 {
                continue;
            }
            let r = rank.rank(&[bits]);
            assert!(!std::mem::replace(&mut seen[r as usize], true));
            let back = rank.unrank(r).fold(0, |set, bit| set | 1 << bit);
            assert_eq!(back, bits);
        }
        assert!(seen.into_iter().all(|seen| seen));
    }

    #[test]
    fn moved_ranks_match_full_ranks() {
        // Every move of one box of every 3-box set out of 9 bits.
        let rank = BoxRank::new(9, 3).unwrap();
        for bits in (0u64..1 << 9).filter(|bits| bits.count_ones() == 3) {
            for from in (0..9).filter(|&bit| bits & 1 << bit != 0) {
                for to in (0..9).filter(|&bit| bits & 1 << bit == 0) {
                    let after = bits & !(1 << from) | 1 << to;
                    let moved = rank.moved(rank.rank(&[bits]), &[bits], from, to);
                    assert_eq!(moved, rank.rank(&[after]), "{bits:09b} {from} -> {to}");
                }
            }
        }
    }

    #[test]
    fn moved_ranks_cross_words() {
        let rank = BoxRank::new(78, 20).unwrap();
        // Ten boxes on each side of the word boundary, one moved across it
        // each way.
        let bits = [!0 << 54, (1 << 10) - 1];
        let is_set = |bit: usize| bits[bit / 64] & 1 << (bit % 64) != 0;
        for (from, to) in [(55, 75), (64, 10), (63, 74), (73, 0), (54, 77)] {
            assert!(is_set(from) && !is_set(to));
            let mut after = bits;
            after[from / 64] &= !(1 << (from % 64));
            after[to / 64] |= 1 << (to % 64);
            let moved = rank.moved(rank.rank(&bits), &bits, from, to);
            assert_eq!(moved, rank.rank(&after), "{from} -> {to}");
        }
    }

    #[test]
    fn ranks_span_words() {
        // XSokoban 4: 78 live cells and 20 boxes; the highest set uses both
        // words and gets the highest rank.
        let rank = BoxRank::new(78, 20).unwrap();
        let top = [!0 << 58, (1 << 14) - 1];
        assert_eq!(rank.rank(&top), rank.choose(78, 20) - 1);
        let bits: Vec<_> = rank.unrank(rank.rank(&top)).collect();
        assert_eq!(bits, (58..78).rev().collect::<Vec<_>>());
    }

    #[test]
    fn ranks_that_do_not_fit_are_refused() {
        assert!(BoxRank::new(128, 64).is_none());
        assert!(BoxRank::new(116, 32).is_none());
        assert!(BoxRank::new(5, 6).is_none());
    }

    #[test]
    fn bits_are_kept_when_they_fit_in_one_word() {
        let (data, root) = setup("#####\n#@$.#\n#####\n");
        let tree = SearchTree::new(Arc::clone(&data), &root, ()).unwrap();
        assert!(tree.packing.rank.is_none());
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
        assert_eq!(tree.packing.key_words(), 1);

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
