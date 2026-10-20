use bevyban_core::{Direction, Pos, StaticLevel};
use fixedbitset::FixedBitSet;

/// Clockwise from north: N, NE, E, SE, S, SW, W, NW.
const RING: [(isize, isize); 8] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

pub(crate) const ORTHO: [usize; 4] = [0, 2, 4, 6]; // N, E, S, W in the ring

/// Ring slot of the orthogonal neighbour in `dir`.
#[inline(always)]
pub(crate) const fn slot(dir: Direction) -> usize {
    // Both run clockwise from north; the ring has a corner between each pair.
    dir.index() * 2
}

/// Whether a box just pushed in `dir` can be pushed on right away, given the
/// `static_free` ring of the cell the player now stands on: both cells beside
/// the player are walls, and so is at least one cell beside the box (the
/// player's diagonals ahead). The push then changed nothing for the other
/// boxes, so this box has to be pushed on anyway, unless it's on a goal.
/// see: http://sokobano.de/wiki/index.php?title=Solver#Tunnels
#[inline(always)]
pub(crate) fn is_tunnel_push(free: u8, dir: Direction) -> bool {
    let ahead = slot(dir);
    let is_free = |offset: usize| free & (1 << ((ahead + offset) % 8)) != 0;
    let player_side_free = is_free(2) || is_free(6);
    let box_sides_free = is_free(1) && is_free(7);
    !player_side_free && !box_sides_free
}

/// Per-cell neighbour tables, so flood fills don't recompute coordinates.
pub(crate) struct Ring {
    /// Neighbour indices; only meaningful where the matching `static_free` bit is set.
    pub(crate) idx: Vec<[u32; 8]>,
    /// Bit n set if neighbour n is inside the map and not a wall.
    pub(crate) static_free: Vec<u8>,
}

impl Ring {
    pub(crate) fn new(map: &StaticLevel) -> Self {
        let (w, h) = (map.width as isize, map.height as isize);
        let size = map.width * map.height;
        let mut idx = vec![[0u32; 8]; size];
        let mut static_free = vec![0u8; size];

        for cell in 0..size {
            let (x, y) = map.xy(Pos(cell));
            let (x, y) = (x as isize, y as isize);
            for (i, (dx, dy)) in RING.iter().enumerate() {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w || ny >= h {
                    continue;
                }
                let n = (ny * w + nx) as usize;
                if !map.walls.contains(n) {
                    idx[cell][i] = n as u32;
                    static_free[cell] |= 1 << i;
                }
            }
        }
        Self { idx, static_free }
    }

    /// The neighbours of `cell`, looked up once for several slots.
    #[inline(always)]
    pub(crate) fn around(&self, cell: Pos) -> Around<'_> {
        Around {
            free: self.static_free[cell.0],
            idx: &self.idx[cell.0],
        }
    }

    /// Whether blocking `cell` keeps its free orthogonal neighbours connected
    /// to each other through the surrounding ring.
    #[inline]
    pub(crate) fn is_non_separating(&self, boxes: &FixedBitSet, cell: Pos) -> bool {
        let mut mask = self.static_free[cell.0];
        let neighbours = &self.idx[cell.0];
        for (i, n) in neighbours.iter().enumerate().take(8) {
            if mask & (1 << i) != 0 && boxes.contains(*n as usize) {
                mask &= !(1 << i);
            }
        }
        NON_SEPARATING[mask as usize]
    }
}

/// The neighbours of one cell, see `Ring::around`.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    free: u8,
    idx: &'a [u32; 8],
}

impl Around<'_> {
    /// The neighbour in ring slot `slot`, or `None` if it is a wall or off
    /// the map.
    #[inline(always)]
    pub(crate) fn get(self, slot: usize) -> Option<Pos> {
        (self.free & (1 << slot) != 0).then(|| Pos(self.idx[slot] as usize))
    }
}

/// For every free/blocked pattern of the 8 neighbours: do the free orthogonal
/// neighbours stay connected (via corners) once the centre cell is blocked?
static NON_SEPARATING: [bool; 256] = build_non_separating();

const fn build_non_separating() -> [bool; 256] {
    let mut table = [false; 256];
    let mut mask = 0usize;
    while mask < 256 {
        let mut n = 0usize;
        let mut links = 0usize;
        let mut k = 0usize;
        while k < 4 {
            let a = (mask >> (2 * k)) & 1; // orthogonal k
            let b = (mask >> (2 * ((k + 1) % 4))) & 1; // next orthogonal (clockwise)
            let c = (mask >> (2 * k + 1)) & 1; // corner between them
            n += a;
            if a == 1 && b == 1 && c == 1 {
                links += 1;
            }
            k += 1;
        }
        // The orthogonals form a 4-cycle: a full cycle is one component,
        // otherwise the linked subgraph is a set of paths.
        let components = if links == 4 { 1 } else { n - links };
        table[mask] = components <= 1;
        mask += 1;
    }
    table
}
