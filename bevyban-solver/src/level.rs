use crate::deadlock::compute_statically_possible_squares;
use crate::ring::Ring;
use crate::zobrist::Zobrist;
use bevyban_core::StaticLevel;
use fixedbitset::FixedBitSet;

/// Immutable per-level data, shared by every search on the same level.
pub(crate) struct LevelData {
    /// The level this solver solves
    pub(crate) level: StaticLevel,
    /// Precomputed Zobrist hashing state used to compute hashes for solver states.
    pub(crate) zobrist: Zobrist,
    /// Precomputed solvable box positions, a box not in this set makes the state unsolvable.
    pub(crate) goal_reachable: FixedBitSet,
    pub(crate) ring: Ring,
}

impl LevelData {
    pub(crate) fn new(level: &StaticLevel) -> Self {
        Self {
            level: level.clone(),
            zobrist: Zobrist::new(level.width * level.height),
            goal_reachable: compute_statically_possible_squares(level),
            ring: Ring::new(level),
        }
    }

    #[inline]
    pub(crate) fn size(&self) -> usize {
        self.level.width * self.level.height
    }
}
