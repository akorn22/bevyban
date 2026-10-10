use bevyban_core::Pos;
use fixedbitset::FixedBitSet;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// Random per-cell keys; a state's hash is the XOR of the keys of its boxes
/// and canonical player cell, so a push updates it in O(1).
/// see: https://en.wikipedia.org/wiki/Zobrist_hashing
#[derive(Debug)]
pub(crate) struct Zobrist {
    pub(crate) player: Vec<u64>,
    pub(crate) boxes: Vec<u64>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ZobristHash(pub(crate) u64);

/// A `ZobristHash` is already uniformly distributed, so hashing it a second
/// time would be wasted work: the hasher just passes the value through.
#[derive(Default)]
pub(crate) struct IdentityHasher(u64);

impl Hasher for IdentityHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, _: &[u8]) {
        unreachable!("IdentityHasher only supports u64 keys");
    }

    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

/// Transposition table keyed by Zobrist hash.
/// see: https://en.wikipedia.org/wiki/Transposition_table
pub(crate) type ZobristSet = HashSet<ZobristHash, BuildHasherDefault<IdentityHasher>>;

/// Like `ZobristSet`, with a value per state.
pub(crate) type ZobristMap<V> = HashMap<ZobristHash, V, BuildHasherDefault<IdentityHasher>>;

impl Zobrist {
    pub(crate) fn new(num_positions: usize) -> Self {
        Self::new_with_seed(num_positions, 0xDEADBEEF)
    }

    pub(crate) fn new_with_seed(num_positions: usize, seed: u64) -> Self {
        let mut rng = SplitMix64(seed);

        Self {
            player: (0..num_positions).map(|_| rng.next()).collect(),
            boxes: (0..num_positions).map(|_| rng.next()).collect(),
        }
    }

    pub(crate) fn hash(&self, canonical_player: Pos, boxes: &FixedBitSet) -> ZobristHash {
        let mut hash = self.player[canonical_player.0];

        for pos in boxes.ones() {
            hash ^= self.boxes[pos];
        }

        ZobristHash(hash)
    }
}

/// Small deterministic generator, only used to fill the Zobrist tables.
/// see: https://rosettacode.org/wiki/Pseudo-random_numbers/Splitmix64
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}
