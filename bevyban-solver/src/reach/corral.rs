use crate::level::LevelData;
use crate::level::ring::{self, ORTHO};
use crate::reach::Region;
use crate::reach::stamps::Stamps;
use bevyban_core::Direction;
use fixedbitset::FixedBitSet;

/// Finds PI-corrals: areas the player can't reach whose boxes can only be
/// pushed into the area, where the player can already make every such push.
/// If such a corral still has to be dealt with, one of its boxes must be
/// pushed into it sooner or later, and doing that first never takes a push
/// away from the other boxes. So a state with a PI-corral only needs the
/// pushes of the corral's boxes, and the search stays push-optimal.
///
/// A pocket is a connected area of box-free floor outside the player region.
/// A corral is one or more pockets; its boxes are those next to any of its
/// cells, so walls and corral boxes are all that border it. Pockets merge
/// into a corral when one of its pushes depends on them ("combined corrals").
///
/// see: http://sokobano.de/wiki/index.php?title=Solver#PI-Corrals
/// see: http://sokobano.de/wiki/index.php?title=Sokoban_solver_%22scribbles%22_by_Brian_Damgaard_about_the_YASS_solver
pub(crate) struct CorralFinder {
    /// Pocket cells of the current state; `pocket_of` is only valid for them.
    labeled: Stamps,
    pocket_of: Vec<u32>,
    /// Cells of every pocket, pocket after pocket: pocket `p` owns
    /// `pocket_cells[pocket_starts[p]..pocket_starts[p + 1]]`.
    pocket_cells: Vec<usize>,
    pocket_starts: Vec<usize>,
    /// Pockets of the corral being checked, as a list and per pocket.
    corral: Vec<u32>,
    in_corral: Vec<bool>,
    /// Boxes of the corral being checked, as marks and as cells.
    is_corral_box: Stamps,
    corral_boxes: Vec<usize>,
    stack: Vec<usize>,
}

/// Why a corral isn't a PI-corral yet.
enum Violation {
    /// Fixable by merging in this pocket.
    Merge(u32),
    /// Not fixable by merging: the corral isn't a PI-corral.
    Fatal,
}

impl CorralFinder {
    pub(crate) fn new(size: usize) -> Self {
        Self {
            labeled: Stamps::new(size),
            pocket_of: vec![0; size],
            pocket_cells: Vec::new(),
            pocket_starts: Vec::new(),
            corral: Vec::new(),
            in_corral: Vec::new(),
            is_corral_box: Stamps::new(size),
            corral_boxes: Vec::new(),
            stack: Vec::new(),
        }
    }

    /// The boxes of a PI-corral that still has to be dealt with, in cell
    /// order, if the state has one.
    ///
    /// Takes the first one found, growing from pockets in labelling order.
    /// Searching on for the one with the fewest boxes expanded about as many
    /// states but cost more time per state (measured on Microban and
    /// XSokoban 1, 2026-10-13).
    pub(crate) fn find(
        &mut self,
        data: &LevelData,
        boxes: &FixedBitSet,
        region: &Region<'_>,
    ) -> Option<&[usize]> {
        self.label_pockets(data, boxes, region);

        (0..self.pocket_count()).find(|&seed| self.grow_pi_corral(seed, data, boxes, region))?;
        self.corral_boxes.sort_unstable();
        Some(&self.corral_boxes)
    }

    /// The cells of the PI-corral the last successful `find` returned.
    pub(crate) fn cells(&self) -> impl Iterator<Item = usize> + '_ {
        self.corral
            .iter()
            .flat_map(|&pocket| self.pocket(pocket).iter().copied())
    }

    fn pocket_count(&self) -> u32 {
        u32::try_from(self.pocket_starts.len()).expect("fewer than u32::MAX pockets") - 1
    }

    fn pocket(&self, pocket: u32) -> &[usize] {
        let pocket = pocket as usize;
        &self.pocket_cells[self.pocket_starts[pocket]..self.pocket_starts[pocket + 1]]
    }

    /// Whether `cell` is floor of the corral being checked.
    fn in_corral(&self, cell: usize) -> bool {
        self.labeled.is_marked(cell) && self.in_corral[self.pocket_of[cell] as usize]
    }

    /// Labels every pocket next to a box. A pocket next to no box is sealed
    /// off by walls and can never be entered, so it can't be a corral.
    fn label_pockets(&mut self, data: &LevelData, boxes: &FixedBitSet, region: &Region<'_>) {
        let ring = &data.ring;
        self.labeled.next();
        self.pocket_cells.clear();
        self.pocket_starts.clear();
        self.pocket_starts.push(0);

        for b in boxes.ones() {
            for slot in ORTHO {
                if ring.static_free[b] & (1 << slot) == 0 {
                    continue;
                }
                let start = ring.idx[b][slot] as usize;
                if boxes.contains(start) || region.contains(start) || self.labeled.is_marked(start)
                {
                    continue;
                }

                // Flood the new pocket. Its cells are outside the region, as
                // the region is closed under the same steps.
                let pocket = self.pocket_count();
                self.labeled.mark(start);
                self.stack.push(start);
                while let Some(cell) = self.stack.pop() {
                    self.pocket_of[cell] = pocket;
                    self.pocket_cells.push(cell);
                    for slot in ORTHO {
                        if ring.static_free[cell] & (1 << slot) == 0 {
                            continue;
                        }
                        let next = ring.idx[cell][slot] as usize;
                        if !boxes.contains(next) && !self.labeled.is_marked(next) {
                            self.labeled.mark(next);
                            self.stack.push(next);
                        }
                    }
                }
                self.pocket_starts.push(self.pocket_cells.len());
            }
        }
    }

    /// Grows a corral from the `seed` pocket, merging pockets while that
    /// fixes it, and leaves its boxes in `corral_boxes` if it ends up a
    /// PI-corral that still has to be dealt with.
    fn grow_pi_corral(
        &mut self,
        seed: u32,
        data: &LevelData,
        boxes: &FixedBitSet,
        region: &Region<'_>,
    ) -> bool {
        for &pocket in &self.corral {
            self.in_corral[pocket as usize] = false;
        }
        self.in_corral.resize(self.pocket_count() as usize, false);
        self.corral.clear();
        self.corral.push(seed);
        self.in_corral[seed as usize] = true;

        loop {
            self.collect_corral_boxes(data, boxes);
            match self.find_violation(data, boxes, region) {
                None => break,
                Some(Violation::Merge(pocket)) => {
                    self.corral.push(pocket);
                    self.in_corral[pocket as usize] = true;
                }
                Some(Violation::Fatal) => return false,
            }
        }

        // Nothing to do if every corral box is on a goal and no goal inside
        // is empty (corral cells never hold a box).
        let goals = &data.level.goals;
        self.corral_boxes.iter().any(|&b| !goals.contains(b))
            || self
                .corral
                .iter()
                .any(|&pocket| self.pocket(pocket).iter().any(|&cell| goals.contains(cell)))
    }

    /// Marks the boxes next to the corral's cells and lists them.
    fn collect_corral_boxes(&mut self, data: &LevelData, boxes: &FixedBitSet) {
        let ring = &data.ring;
        self.is_corral_box.next();
        self.corral_boxes.clear();
        for i in 0..self.corral.len() {
            let pocket = self.corral[i] as usize;
            for &cell in
                &self.pocket_cells[self.pocket_starts[pocket]..self.pocket_starts[pocket + 1]]
            {
                for slot in ORTHO {
                    if ring.static_free[cell] & (1 << slot) == 0 {
                        continue;
                    }
                    let next = ring.idx[cell][slot] as usize;
                    if boxes.contains(next) && !self.is_corral_box.is_marked(next) {
                        self.is_corral_box.mark(next);
                        self.corral_boxes.push(next);
                    }
                }
            }
        }
    }

    /// The first corral box push that could be the first push into the
    /// corral but isn't an inward push the player can make now.
    ///
    /// Until a corral box moves, the corral stays enclosed and no other box
    /// can get in. Such a first push has the player outside the corral
    /// and not on a corral box, and its target is no wall, corral box or
    /// dead square. Every other cell may change: a box outside the corral
    /// may be pushed away first, so it counts as possibly free.
    fn find_violation(
        &self,
        data: &LevelData,
        boxes: &FixedBitSet,
        region: &Region<'_>,
    ) -> Option<Violation> {
        let ring = &data.ring;
        for &b in &self.corral_boxes {
            let free = ring.static_free[b];
            for direction in Direction::DIRS {
                let (behind, ahead) = (ring::slot(-direction), ring::slot(direction));
                if free & (1 << behind) == 0 || free & (1 << ahead) == 0 {
                    continue;
                }
                let (player, to) = (ring.idx[b][behind] as usize, ring.idx[b][ahead] as usize);
                if self.in_corral(player)
                    || self.is_corral_box.is_marked(player)
                    || self.is_corral_box.is_marked(to)
                    || !data.goal_reachable.contains(to)
                {
                    continue;
                }

                let player_ok = region.contains(player);
                let to_ok = self.in_corral(to);
                if player_ok && to_ok {
                    continue;
                }

                // Merging the pocket a bad cell is in (or that a box on it
                // borders) makes that cell corral floor or a corral box.
                let mut merge = None;
                for (cell, ok) in [(player, player_ok), (to, to_ok)] {
                    if ok {
                        continue;
                    }
                    match self.pocket_to_merge(data, boxes, cell) {
                        Some(pocket) => merge = merge.or(Some(pocket)),
                        None => return Some(Violation::Fatal),
                    }
                }
                return merge.map(Violation::Merge);
            }
        }
        None
    }

    /// A pocket outside the corral that `cell` is in or, for a box, that it
    /// borders. `None` for floor the player can reach, which no merge fixes.
    fn pocket_to_merge(&self, data: &LevelData, boxes: &FixedBitSet, cell: usize) -> Option<u32> {
        if self.labeled.is_marked(cell) {
            return Some(self.pocket_of[cell]);
        }
        if !boxes.contains(cell) {
            return None;
        }
        let ring = &data.ring;
        ORTHO.into_iter().find_map(|slot| {
            let next = ring.idx[cell][slot] as usize;
            (ring.static_free[cell] & (1 << slot) != 0
                && self.labeled.is_marked(next)
                && !self.in_corral[self.pocket_of[next] as usize])
                .then(|| self.pocket_of[next])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::CorralFinder;
    use crate::level::LevelData;
    use crate::reach::ScratchBuffer;
    use bevyban_core::parse_sok;

    /// The boxes of the level's PI-corral at its start, as (x, y).
    fn find(xsb: &str) -> Option<Vec<(usize, usize)>> {
        let levels = parse_sok(xsb).unwrap();
        let (level, start) = levels[0].to_solver_level();
        let data = LevelData::new(&level);
        let mut scratch = ScratchBuffer::new(data.size());
        let (region, _) = scratch.player_region(&data.ring, &start.boxes, start.player);

        let mut finder = CorralFinder::new(data.size());
        let found = finder.find(&data, &start.boxes, &region)?;
        Some(
            found
                .iter()
                .map(|&cell| (cell % level.width, cell / level.width))
                .collect(),
        )
    }

    #[test]
    fn box_closing_a_closet_is_a_pi_corral() {
        let level = "\
#######
#   ###
#@  $.#
# * ###
#######
";
        assert_eq!(find(level), Some(vec![(4, 2)]));
    }

    #[test]
    fn corral_with_nothing_to_do_is_ignored() {
        let level = "\
#######
#   ###
#@  * #
#   ###
#######
";
        assert_eq!(find(level), None);
    }

    #[test]
    fn outside_box_behind_a_corral_box_prevents_pruning() {
        // The doorway box can only be pushed in once the box behind it moves.
        let level = "\
#######
#.  ###
#@ $$.#
#   ###
#######
";
        assert_eq!(find(level), None);
    }

    #[test]
    fn corral_box_that_can_leave_prevents_pruning() {
        // The upper box can be pushed down, away from the corral.
        let escape = "\
#######
#.#   #
#  $@ #
#.$   #
#######
";
        let walled = "\
#######
#.#   #
#  $@ #
#.$#  #
#######
";
        assert_eq!(find(escape), None);
        assert_eq!(find(walled), Some(vec![(3, 2), (2, 3)]));
    }

    #[test]
    fn push_out_blocked_only_by_an_outside_box_prevents_pruning() {
        // The doorway box can't be pushed down now, but it can once the box
        // below it has been pushed away, and then it leaves the corral. With
        // a wall instead of that box, the corral is a PI-corral.
        let blocked_by_box = "\
########
#@   ###
#   $.##
#   $###
#.   ###
########
";
        let blocked_by_wall = "\
########
#@   ###
#   $.##
#   ####
#    ###
########
";
        assert_eq!(find(blocked_by_box), None);
        assert_eq!(find(blocked_by_wall), Some(vec![(4, 2)]));
    }

    #[test]
    fn neighbouring_pockets_merge_into_one_corral() {
        // The middle box separates two pockets: each pocket alone fails,
        // since the box could be pushed in from the other one.
        let level = "\
#########
##. $ .##
###$#$###
#@     .#
#   *   #
#########
";
        assert_eq!(find(level), Some(vec![(4, 1), (3, 2), (5, 2)]));
    }

    #[test]
    fn first_pi_corral_found_is_used() {
        // Pockets are labelled from the boxes in cell order, so the merged
        // corral at the top comes before the closet at the bottom.
        let level = "\
#########
##. $ .##
###$#$###
#@     .#
# $#*   #
##.######
#########
";
        assert_eq!(find(level), Some(vec![(4, 1), (3, 2), (5, 2)]));
    }
}
