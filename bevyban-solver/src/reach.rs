use crate::level::LevelData;
use crate::ring::{ORTHO, Ring};
use crate::stamps::Stamps;
use bevyban_core::Pos;
use fixedbitset::FixedBitSet;

pub(crate) struct ScratchBuffer {
    /// Reusable DFS stack for flood-fill reachability calculations.
    /// Capacity is retained between calculations to avoid repeated allocations.
    reachable_stack: Vec<usize>,

    /// Player region of the state currently being expanded, filled by
    /// `update_reachable_positions` and read until the next expansion.
    pub(crate) reachable: Stamps,

    /// Visited cells of the post-push canonicalization flood fills.
    canonical: Stamps,
}

impl ScratchBuffer {
    pub(crate) fn new(map_size: usize) -> Self {
        Self {
            reachable_stack: Vec::with_capacity(map_size),
            reachable: Stamps::new(map_size),
            canonical: Stamps::new(map_size),
        }
    }
}

/// Fills `scratch.reachable` with the player region around `boxes` starting at `player`.
pub(crate) fn update_reachable_positions(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    boxes: &FixedBitSet,
    player: Pos,
) {
    flood_fill(
        &data.ring,
        &mut scratch.reachable_stack,
        &mut scratch.reachable,
        boxes,
        player,
        |_| false,
    );
}

/// The lowest-index cell of the player region, used as its identity.
pub(crate) fn compute_canonical_player(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    boxes: &FixedBitSet,
    player: Pos,
) -> Pos {
    flood_fill(
        &data.ring,
        &mut scratch.reachable_stack,
        &mut scratch.canonical,
        boxes,
        player,
        |_| false,
    )
}

/// Like `compute_canonical_player`, but skips cells of the parent's region:
/// their lowest index is already known as `old_canonical`. Only valid when the
/// push did not split the parent's region.
pub(crate) fn compute_canonical_player_incremental(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    boxes: &FixedBitSet,
    player: Pos,
    old_canonical: Pos,
) -> Pos {
    let parent_region = &scratch.reachable;
    let lowest = flood_fill(
        &data.ring,
        &mut scratch.reachable_stack,
        &mut scratch.canonical,
        boxes,
        player,
        |cell| parent_region.is_marked(cell),
    );

    Pos(lowest.0.min(old_canonical.0))
}

/// Depth-first flood fill over orthogonal non-wall, non-box cells, starting a
/// new pass of `visited`. Cells for which `skip` holds are neither visited nor
/// expanded. Returns the lowest-index cell visited.
/// see: https://en.wikipedia.org/wiki/Flood_fill
#[inline(always)]
fn flood_fill(
    ring: &Ring,
    stack: &mut Vec<usize>,
    visited: &mut Stamps,
    boxes: &FixedBitSet,
    start: Pos,
    skip: impl Fn(usize) -> bool,
) -> Pos {
    visited.next();

    stack.clear();
    stack.push(start.0);
    visited.mark(start.0);

    let mut lowest = start.0;

    while let Some(pos) = stack.pop() {
        lowest = lowest.min(pos);

        let free = ring.static_free[pos];
        let neighbours = &ring.idx[pos];

        for i in ORTHO {
            if free & (1 << i) == 0 {
                continue;
            }
            let next = neighbours[i] as usize;

            if boxes.contains(next) || skip(next) || visited.is_marked(next) {
                continue;
            }

            visited.mark(next);
            stack.push(next);
        }
    }

    Pos(lowest)
}
