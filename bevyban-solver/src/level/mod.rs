pub(crate) mod ring;

use crate::deadlock::dead_squares::{compute_goal_distances, live_squares};
use crate::level::ring::Ring;
use crate::state::zobrist::Zobrist;
use bevyban_core::StaticLevel;
use fixedbitset::FixedBitSet;

/// Immutable per-level data, shared by every search on the same level.
pub(crate) struct LevelData {
    /// The level this solver solves
    pub(crate) level: StaticLevel,
    /// Precomputed Zobrist hashing state used to compute hashes for solver states.
    pub(crate) zobrist: Zobrist,
    /// Pushes from each cell to the nearest goal, see `compute_goal_distances`.
    pub(crate) goal_distance: Vec<u32>,
    /// Cells with a finite `goal_distance`, as a bitset for fast lookups. A box
    /// outside this set makes the state unsolvable.
    pub(crate) goal_reachable: FixedBitSet,
    pub(crate) ring: Ring,
}

impl LevelData {
    pub(crate) fn new(level: &StaticLevel) -> Self {
        let goal_distance = compute_goal_distances(level);

        Self {
            level: level.clone(),
            zobrist: Zobrist::new(level.width * level.height),
            goal_reachable: live_squares(&goal_distance),
            goal_distance,
            ring: Ring::new(level),
        }
    }

    #[inline]
    pub(crate) fn size(&self) -> usize {
        self.level.width * self.level.height
    }
}

#[cfg(test)]
mod tests {
    use super::LevelData;

    #[test]
    fn level_data_can_be_shared_between_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<LevelData>();
    }
}
