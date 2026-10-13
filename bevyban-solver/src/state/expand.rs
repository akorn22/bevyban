use crate::deadlock::freeze::FreezeCheck;
use crate::level::LevelData;
use crate::level::ring;
use crate::reach::ScratchBuffer;
use crate::reach::corral::CorralFinder;
use crate::state::State;
use crate::state::zobrist::ZobristHash;
use bevyban_core::{Direction, MoveState, Pos, StaticLevel};
use std::num::NonZeroU8;
use std::sync::Arc;

/// A state reached from a parent by pushing one box in one direction, one or
/// more times: the pushes, plus what identifies the new state given the
/// parent. Plain data, so successors can be collected and handed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Successor {
    pub(crate) push: Direction,
    /// How often the box was pushed in direction `push`.
    pub(crate) pushes: NonZeroU8,
    /// Where the player stood before the first push.
    pub(crate) from: Pos,
    /// The pushed box's cell before the first push and after the last.
    pub(crate) box_from: Pos,
    pub(crate) box_to: Pos,
    /// The new state's canonical player cell and Zobrist hash.
    pub(crate) player: Pos,
    pub(crate) hash: ZobristHash,
}

impl Successor {
    /// Turns `parent`, the state this successor was generated from, into the
    /// successor.
    #[cfg(test)]
    pub(crate) fn apply(&self, parent: &mut State, zobrist: &crate::state::zobrist::Zobrist) {
        parent.move_box(self.box_from, self.box_to, zobrist);
        parent.set_canonical_player(self.player, zobrist);
        debug_assert_eq!(parent.zobrist, self.hash);
    }
}

/// Counters of one `expand` call.
#[derive(Default)]
pub(crate) struct ExpandCounts {
    /// Pushes rejected because the box would end up on a dead square.
    pub(crate) dead_square: usize,
    /// Pushes rejected because they left boxes frozen off a goal.
    pub(crate) freeze: usize,
    /// Pushes made by tunnel macros after their first push, i.e. states the
    /// search didn't have to store.
    pub(crate) tunnel_pushes: usize,
    /// Whether a PI-corral restricted the pushes to its boxes.
    pub(crate) corral: bool,
}

/// Generates the successors of a state, independent of the search order, so
/// BFS and A* only differ in their frontier.
///
/// With `TUNNELS`, a box pushed into a tunnel is pushed on until it leaves the
/// tunnel or can't go on, as one successor with that many pushes (see
/// `ring::is_tunnel_push`). Without it, every successor is a single push, so
/// all successors cost the same, which BFS relies on to find the fewest
/// pushes.
///
/// With `CORRALS`, a state with a PI-corral only gets the pushes of the
/// corral's boxes (see `CorralFinder`). Both keep solutions push-optimal.
///
/// Const parameters rather than fields, so unused branches are compiled out.
pub(crate) struct Expander<const TUNNELS: bool = false, const CORRALS: bool = false> {
    /// Shared with the search tree, and later with other threads.
    data: Arc<LevelData>,
    scratch: ScratchBuffer,
    /// Box cells of the state being expanded, so pushes can be applied to the
    /// state while iterating over them.
    box_cells: Vec<usize>,
    freeze: FreezeCheck,
    corrals: CorralFinder,
}

impl<const TUNNELS: bool, const CORRALS: bool> Expander<TUNNELS, CORRALS> {
    pub(crate) fn new(data: Arc<LevelData>) -> Self {
        let scratch = ScratchBuffer::new(data.size());
        let corrals = CorralFinder::new(data.size());

        Self {
            data,
            scratch,
            box_cells: Vec::new(),
            freeze: FreezeCheck::default(),
            corrals,
        }
    }

    pub(crate) fn data(&self) -> &LevelData {
        &self.data
    }

    pub(crate) fn shared_data(&self) -> &Arc<LevelData> {
        &self.data
    }

    pub(crate) fn level(&self) -> &StaticLevel {
        &self.data.level
    }

    pub(crate) fn initial_state(&mut self, initial: &MoveState) -> State {
        let canonical_player = self
            .scratch
            .canonicalizer(&self.data.ring)
            .full(&initial.boxes, initial.player);

        State::from_movestate(initial, &self.data.zobrist, canonical_player)
    }

    /// Appends to `successors` every legal push from `state` that doesn't put
    /// a box on a dead square, in box-index then `Direction::DIRS` order. With
    /// `TUNNELS` and `CORRALS`, pushes continue through tunnels and are
    /// limited to a PI-corral's boxes, as described on `Expander`.
    ///
    /// Each push is applied to `state` in place to evaluate it, and undone
    /// again, so no state is cloned. `state` is unchanged when this returns.
    #[inline]
    pub(crate) fn expand(
        &mut self,
        state: &mut State,
        successors: &mut Vec<Successor>,
    ) -> ExpandCounts {
        let data: &LevelData = &self.data;
        let (region, mut canonicalizer) =
            self.scratch
                .player_region(&data.ring, state.boxes(), state.canonical_player());

        let mut counts = ExpandCounts::default();
        let parent_player = state.canonical_player();
        let parent_hash = state.zobrist;

        self.box_cells.clear();
        match CORRALS.then(|| self.corrals.find(data, state.boxes(), &region)) {
            Some(Some(corral_boxes)) => {
                self.box_cells.extend_from_slice(corral_boxes);
                counts.corral = true;
            }
            _ => self.box_cells.extend(state.boxes().ones()),
        }

        for &box_pos in &self.box_cells {
            let free = data.ring.static_free[box_pos];
            let neighbours = &data.ring.idx[box_pos];

            for direction in Direction::DIRS {
                // Player must stand behind the box, on a reachable cell.
                let behind = ring::slot(-direction);
                if free & (1 << behind) == 0 {
                    continue;
                }
                let from = neighbours[behind] as usize;
                if !region.contains(from) {
                    continue;
                }

                // The box can't move into a wall or another box.
                let ahead = ring::slot(direction);
                if free & (1 << ahead) == 0 {
                    continue;
                }
                let to = neighbours[ahead] as usize;
                if state.boxes().contains(to) {
                    continue;
                }

                if !data.goal_reachable.contains(to) {
                    counts.dead_square += 1;
                    continue;
                }

                state.move_box(Pos(box_pos), Pos(to), &data.zobrist);

                // Checked before the player region, the most expensive part.
                if self.freeze.check_for_deadlock(data, state.boxes(), to) {
                    state.move_box(Pos(to), Pos(box_pos), &data.zobrist);
                    counts.freeze += 1;
                    continue;
                }

                let (to, pushes) = if TUNNELS {
                    push_through_tunnel(data, &mut self.freeze, state, direction, box_pos, to)
                } else {
                    (to, NonZeroU8::MIN)
                };
                counts.tunnel_pushes += usize::from(pushes.get() - 1);

                // The new player region can only be built incrementally from
                // the parent region when the box didn't split it.
                let can_use_incremental = !region.contains(to)
                    || (Pos(to) != region.canonical()
                        && data.ring.is_non_separating(state.boxes(), Pos(to)));

                let canonical = if can_use_incremental {
                    canonicalizer.incremental(&region, state.boxes(), Pos(box_pos))
                } else {
                    canonicalizer.full(state.boxes(), Pos(box_pos))
                };

                state.set_canonical_player(canonical, &data.zobrist);

                successors.push(Successor {
                    push: direction,
                    pushes,
                    from: Pos(from),
                    box_from: Pos(box_pos),
                    box_to: Pos(to),
                    player: canonical,
                    hash: state.zobrist,
                });

                // Back to the parent for the next push.
                state.set_canonical_player(parent_player, &data.zobrist);
                state.move_box(Pos(to), Pos(box_pos), &data.zobrist);
                debug_assert_eq!(state.zobrist, parent_hash);
            }
        }

        counts
    }
}

/// Pushes the box on `to`, just pushed there from `box_from` in
/// `direction`, on while the push matches the tunnel pattern. Returns the
/// box's final cell and the pushes in total, the first one included.
///
/// Stopping is always safe, since the state is then yielded like any
/// other. Going on needs the pattern, the box off a goal, and a push that
/// `expand` would allow: into a free, live cell without a freeze.
#[inline]
fn push_through_tunnel(
    data: &LevelData,
    freeze: &mut FreezeCheck,
    state: &mut State,
    direction: Direction,
    box_from: usize,
    to: usize,
) -> (usize, NonZeroU8) {
    let ahead = ring::slot(direction);
    let (mut player, mut to) = (box_from, to);
    let mut pushes = NonZeroU8::MIN;

    while pushes.get() < u8::MAX
        && ring::is_tunnel_push(data.ring.static_free[player], direction)
        && !data.level.goals.contains(to)
        && data.ring.static_free[to] & (1 << ahead) != 0
    {
        let next = data.ring.idx[to][ahead] as usize;
        if state.boxes().contains(next) || !data.goal_reachable.contains(next) {
            break;
        }

        state.move_box(Pos(to), Pos(next), &data.zobrist);
        if freeze.check_for_deadlock(data, state.boxes(), next) {
            state.move_box(Pos(next), Pos(to), &data.zobrist);
            break;
        }

        (player, to) = (to, next);
        pushes = pushes.saturating_add(1);
    }

    (to, pushes)
}

#[cfg(test)]
mod tests {
    use super::Expander;
    use crate::level::LevelData;
    use crate::reach::ScratchBuffer;
    use bevyban_core::{Direction, parse_sok};
    use std::sync::Arc;

    /// A successor as (box before, push, box after, pushes), cells as (x, y).
    type Push = ((usize, usize), Direction, (usize, usize), u8);

    /// The successors of the level's start, also checking that each one's
    /// canonical player matches a full flood fill.
    fn successors<const TUNNELS: bool, const CORRALS: bool>(xsb: &str) -> Vec<Push> {
        let levels = parse_sok(xsb).unwrap();
        let (level, start) = levels[0].to_solver_level();
        let data = Arc::new(LevelData::new(&level));
        let mut scratch = ScratchBuffer::new(data.size());
        let mut expander = Expander::<TUNNELS, CORRALS>::new(Arc::clone(&data));
        let mut state = expander.initial_state(&start);

        let xy = |cell: usize| (cell % level.width, cell / level.width);
        let mut successors = Vec::new();
        expander.expand(&mut state, &mut successors);

        let mut pushes = Vec::new();
        for successor in &successors {
            let mut child = state.clone();
            successor.apply(&mut child, &data.zobrist);
            assert_eq!(
                child.zobrist,
                data.zobrist.hash(child.canonical_player(), child.boxes())
            );

            // The player stands where the box was before the last push.
            let behind = successor
                .box_to
                .add_dir(successor.push.opposite(), level.width, level.height)
                .unwrap();
            let full = scratch
                .canonicalizer(&data.ring)
                .full(child.boxes(), behind);
            assert_eq!(successor.player, full);

            pushes.push((
                xy(successor.box_from.0),
                successor.push,
                xy(successor.box_to.0),
                successor.pushes.get(),
            ));
        }
        pushes
    }

    #[test]
    fn pushes_through_a_tunnel_until_it_opens() {
        // Stops once both cells beside the box are free.
        let level = "\
##########
#####    #
#@$      #
#####  . #
##########
";
        assert_eq!(
            successors::<true, false>(level),
            [((2, 2), Direction::Right, (5, 2), 3)]
        );
        assert_eq!(
            successors::<false, false>(level),
            [((2, 2), Direction::Right, (3, 2), 1)]
        );
    }

    #[test]
    fn pushes_on_while_one_side_of_the_box_is_open() {
        // The box passes (3, 3), which is open to the right, and stops once
        // the player stands there.
        let level = "\
#######
#.    #
### ###
###   #
###$###
###@###
#######
";
        assert_eq!(
            successors::<true, false>(level),
            [((3, 4), Direction::Up, (3, 2), 2)]
        );
    }

    #[test]
    fn stops_on_a_goal() {
        let level = "\
#######
#@$.  #
#######
";
        assert_eq!(
            successors::<true, false>(level),
            [((2, 1), Direction::Right, (3, 1), 1)]
        );
    }

    #[test]
    fn stops_before_a_box() {
        // The box ahead can still be pushed up or down, so this is no freeze.
        let level = "\
#########
#####   #
#@$  $  #
#####.. #
#########
";
        assert_eq!(
            successors::<true, false>(level),
            [((2, 2), Direction::Right, (4, 2), 2)]
        );
    }

    #[test]
    fn stops_before_a_freeze() {
        // At (5, 1), the box would be frozen next to the one on the goal.
        let level = "\
########
#+$   *#
########
";
        assert_eq!(
            successors::<true, false>(level),
            [((2, 1), Direction::Right, (4, 1), 2)]
        );
    }

    #[test]
    fn stops_before_a_dead_corner_of_a_bend() {
        // The tunnel bends up at (5, 2), a corner the box can't leave.
        let level = "\
########
#  ## ##
#.@$  ##
#  #####
########
";
        assert_eq!(
            successors::<true, false>(level),
            [((3, 2), Direction::Right, (4, 2), 1)]
        );
    }

    #[test]
    fn pushes_into_a_bend_whose_corner_is_a_goal() {
        let level = "\
########
#  ## ##
# @$ .##
#  #####
########
";
        assert_eq!(
            successors::<true, false>(level),
            [((3, 2), Direction::Right, (5, 2), 2)]
        );
    }

    #[test]
    fn pushes_through_a_tunnel_in_every_direction() {
        let right = "\
#########
#@$    .#
#########
";
        let left = "\
#########
#.    $@#
#########
";
        let down = "###\n#@#\n#$#\n# #\n# #\n#.#\n###\n";
        let up = "###\n#.#\n# #\n# #\n#$#\n#@#\n###\n";

        assert_eq!(
            successors::<true, false>(right),
            [((2, 1), Direction::Right, (7, 1), 5)]
        );
        assert_eq!(
            successors::<true, false>(left),
            [((6, 1), Direction::Left, (1, 1), 5)]
        );
        assert_eq!(
            successors::<true, false>(down),
            [((1, 2), Direction::Down, (1, 5), 3)]
        );
        assert_eq!(
            successors::<true, false>(up),
            [((1, 4), Direction::Up, (1, 1), 3)]
        );
    }

    #[test]
    fn pi_corral_limits_pushes_to_its_boxes() {
        // Only the box closing the closet may be pushed, although the box in
        // the room could be pushed too.
        let level = "\
#######
#   ###
# $ $.#
#   ###
#.    #
#@    #
#######
";
        assert_eq!(
            successors::<false, true>(level),
            [((4, 2), Direction::Right, (5, 2), 1)]
        );
        // Without corrals: the closet push, and the room box down, left and
        // right (up is a dead square).
        assert_eq!(successors::<false, false>(level).len(), 4);
    }
}
