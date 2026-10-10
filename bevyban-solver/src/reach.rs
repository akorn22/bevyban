use crate::level::LevelData;
use crate::ring::ORTHO;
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

pub(crate) fn update_reachable_positions(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    boxes: &FixedBitSet,
    player: Pos,
) {
    scratch.reachable.next();

    scratch.reachable_stack.clear();
    scratch.reachable_stack.push(player.0);
    scratch.reachable.mark(player.0);

    while let Some(pos) = scratch.reachable_stack.pop() {
        let free = data.ring.static_free[pos];
        let neighbours = &data.ring.idx[pos];

        for i in ORTHO {
            if free & (1 << i) == 0 {
                continue;
            }
            let next = neighbours[i] as usize;

            if boxes.contains(next) || scratch.reachable.is_marked(next) {
                continue;
            }

            scratch.reachable.mark(next);
            scratch.reachable_stack.push(next);
        }
    }
}

pub(crate) fn compute_canonical_player(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    boxes: &FixedBitSet,
    player: Pos,
) -> Pos {
    scratch.canonical.next();

    scratch.reachable_stack.clear();
    scratch.reachable_stack.push(player.0);
    scratch.canonical.mark(player.0);

    let mut canonical = player.0;

    while let Some(pos) = scratch.reachable_stack.pop() {
        canonical = canonical.min(pos);

        let free = data.ring.static_free[pos];
        let neighbours = &data.ring.idx[pos];

        for i in ORTHO {
            if free & (1 << i) == 0 {
                continue;
            }
            let next = neighbours[i] as usize;

            if boxes.contains(next) || scratch.canonical.is_marked(next) {
                continue;
            }

            scratch.canonical.mark(next);
            scratch.reachable_stack.push(next);
        }
    }

    Pos(canonical)
}

pub(crate) fn compute_canonical_player_incremental(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    boxes: &FixedBitSet,
    player: Pos,
    old_canonical: Pos,
) -> Pos {
    scratch.canonical.next();

    scratch.reachable_stack.clear();
    scratch.reachable_stack.push(player.0);
    scratch.canonical.mark(player.0);

    let mut canonical = old_canonical.0.min(player.0);

    while let Some(pos) = scratch.reachable_stack.pop() {
        canonical = canonical.min(pos);

        let free = data.ring.static_free[pos];
        let neighbours = &data.ring.idx[pos];

        for i in ORTHO {
            if free & (1 << i) == 0 {
                continue;
            }
            let next = neighbours[i] as usize;

            if boxes.contains(next)
                || scratch.reachable.is_marked(next)
                || scratch.canonical.is_marked(next)
            {
                continue;
            }

            scratch.canonical.mark(next);
            scratch.reachable_stack.push(next);
        }
    }

    Pos(canonical)
}
