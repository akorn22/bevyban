pub(crate) mod corral;
pub(crate) mod path;
pub(crate) mod stamps;

use crate::level::ring::{ORTHO, Ring};
use crate::reach::stamps::Stamps;
use bevyban_core::Pos;
use fixedbitset::FixedBitSet;

/// Reusable buffers for the player flood fills.
pub(crate) struct ScratchBuffer {
    /// Reusable DFS stack for flood-fill reachability calculations.
    /// Capacity is retained between calculations to avoid repeated allocations.
    stack: Vec<usize>,

    /// Player region of the state currently being expanded.
    reachable: Stamps,

    /// Visited cells of the post-push canonicalization flood fills.
    canonical: Stamps,
}

impl ScratchBuffer {
    pub(crate) fn new(map_size: usize) -> Self {
        Self {
            stack: Vec::with_capacity(map_size),
            reachable: Stamps::new(map_size),
            canonical: Stamps::new(map_size),
        }
    }

    /// Computes the player region of a state with `boxes` and canonical player
    /// `canonical`, and hands out a `Canonicalizer` for its successors.
    ///
    /// The region borrows the buffer, so it can't outlive the next call or be
    /// mixed up with the region of another state.
    pub(crate) fn player_region<'a>(
        &'a mut self,
        ring: &'a Ring,
        boxes: &FixedBitSet,
        canonical: Pos,
    ) -> (Region<'a>, ToCanonical<'a>) {
        flood_fill(
            ring,
            &mut self.stack,
            &mut self.reachable,
            boxes,
            canonical,
            |_| false,
        );

        let region = Region {
            cells: &self.reachable,
            canonical,
        };
        let to_canonical = ToCanonical {
            ring,
            stack: &mut self.stack,
            visited: &mut self.canonical,
        };

        (region, to_canonical)
    }

    /// A `Canonicalizer` without a parent region, e.g. for the initial state.
    pub(crate) fn canonicalizer<'a>(&'a mut self, ring: &'a Ring) -> ToCanonical<'a> {
        ToCanonical {
            ring,
            stack: &mut self.stack,
            visited: &mut self.canonical,
        }
    }
}

/// The cells the player can reach in the state being expanded.
pub(crate) struct Region<'a> {
    cells: &'a Stamps,
    canonical: Pos,
}

impl Region<'_> {
    #[inline]
    pub(crate) fn contains(&self, cell: usize) -> bool {
        self.cells.is_marked(cell)
    }

    /// Lowest-index cell of the region.
    #[inline]
    pub(crate) fn canonical(&self) -> Pos {
        self.canonical
    }
}

/// Computes canonical player positions: the lowest-index cell of the region
/// the player can reach, used as the region's identity.
pub(crate) struct ToCanonical<'a> {
    ring: &'a Ring,
    stack: &'a mut Vec<usize>,
    visited: &'a mut Stamps,
}

impl ToCanonical<'_> {
    pub(crate) fn full(&mut self, boxes: &FixedBitSet, player: Pos) -> Pos {
        flood_fill(self.ring, self.stack, self.visited, boxes, player, |_| {
            false
        })
    }

    /// Like `full`, but skips cells of the parent's `region`: their lowest
    /// index is already known. Only valid when the push did not split the
    /// parent's region.
    pub(crate) fn incremental(
        &mut self,
        region: &Region<'_>,
        boxes: &FixedBitSet,
        player: Pos,
    ) -> Pos {
        let lowest = flood_fill(self.ring, self.stack, self.visited, boxes, player, |cell| {
            region.contains(cell)
        });

        Pos(lowest.0.min(region.canonical.0))
    }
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
