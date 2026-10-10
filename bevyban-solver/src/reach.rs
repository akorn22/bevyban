use crate::level::LevelData;
use crate::ring::ORTHO;
use bevyban_core::Pos;
use fixedbitset::FixedBitSet;

pub(crate) struct ScratchBuffer {
    /// Reusable DFS stack for flood-fill reachability calculations.
    /// Capacity is retained between calculations to avoid repeated allocations.
    reachable_stack: Vec<usize>,

    /// Per-position generation markers for flood-fill visitation.
    ///
    /// A position is considered visited in the current flood fill when its
    /// value equals `reachable_generation`. This avoids clearing the entire
    /// array between flood fills.
    /// INFO: Will wrap after 4 billion generations, maybe change later
    pub(crate) reachable_visited: Vec<u32>,

    /// Generation number of the current flood fill.
    ///
    /// Incremented for every reachability calculation so that
    /// `reachable_visited` can be reused without being cleared.
    pub(crate) reachable_generation: u32,

    /// Per-position generation markers used by post-push canonicalization.
    canonical_visited: Vec<u32>,

    /// Generation number for post-push canonicalization flood fills.
    canonical_generation: u32,
}

impl ScratchBuffer {
    pub(crate) fn new(map_size: usize) -> Self {
        Self {
            reachable_stack: Vec::with_capacity(map_size),
            reachable_visited: vec![0; map_size],
            reachable_generation: 0,
            canonical_visited: vec![0; map_size],
            canonical_generation: 0,
        }
    }
}

pub(crate) fn update_reachable_positions(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    boxes: &FixedBitSet,
    player: Pos,
) {
    scratch.reachable_generation += 1;
    let generation = scratch.reachable_generation;

    scratch.reachable_stack.clear();
    scratch.reachable_stack.push(player.0);
    scratch.reachable_visited[player.0] = generation;

    while let Some(pos) = scratch.reachable_stack.pop() {
        let free = data.ring.static_free[pos];
        let neighbours = &data.ring.idx[pos];

        for i in ORTHO {
            if free & (1 << i) == 0 {
                continue;
            }
            let next = neighbours[i] as usize;

            if boxes.contains(next) || scratch.reachable_visited[next] == generation {
                continue;
            }

            scratch.reachable_visited[next] = generation;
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
    scratch.canonical_generation += 1;
    let generation = scratch.canonical_generation;

    scratch.reachable_stack.clear();
    scratch.reachable_stack.push(player.0);
    scratch.canonical_visited[player.0] = generation;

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

            if boxes.contains(next) || scratch.canonical_visited[next] == generation {
                continue;
            }

            scratch.canonical_visited[next] = generation;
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
    old_generation: u32,
) -> Pos {
    scratch.canonical_generation += 1;
    let generation = scratch.canonical_generation;

    scratch.reachable_stack.clear();
    scratch.reachable_stack.push(player.0);
    scratch.canonical_visited[player.0] = generation;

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
                || scratch.reachable_visited[next] == old_generation
                || scratch.canonical_visited[next] == generation
            {
                continue;
            }

            scratch.canonical_visited[next] = generation;
            scratch.reachable_stack.push(next);
        }
    }

    Pos(canonical)
}
