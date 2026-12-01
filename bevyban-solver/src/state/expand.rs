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

/// Counters of one `expand` call, see the `ProgressReport` fields they add
/// up to.
#[derive(Default)]
pub(crate) struct ExpandCounts {
    pub(crate) dead_square: usize,
    pub(crate) freeze: usize,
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
/// Freeze pruning is a field instead (see `without_freeze`): it's on in every
/// search except the ablation runs, so it isn't worth doubling the solver
/// variants.
pub(crate) struct Expander<const TUNNELS: bool = false, const CORRALS: bool = false> {
    /// Shared with the search tree, and later with other threads.
    data: Arc<LevelData>,
    scratch: ScratchBuffer,
    /// Box cells of the state being expanded, so pushes can be applied to the
    /// state while iterating over them.
    box_cells: Vec<Pos>,
    /// `None` when pushes that freeze boxes off a goal aren't pruned.
    freeze: Option<FreezeCheck>,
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
            freeze: Some(FreezeCheck::default()),
            corrals,
        }
    }

    /// Stops pruning pushes that freeze boxes off a goal. The search stays
    /// complete and push-optimal, it just visits states that can't be solved.
    pub(crate) fn without_freeze(mut self) -> Self {
        self.freeze = None;
        self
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
            _ => self.box_cells.extend(state.boxes().ones().map(Pos)),
        }

        for &box_pos in &self.box_cells {
            let around = data.ring.around(box_pos);
            for direction in Direction::DIRS {
                let Some(from) = around.get(ring::slot(-direction)) else {
                    continue;
                };
                if !region.contains(from) {
                    continue;
                }

                let Some(to) = around.get(ring::slot(direction)) else {
                    continue;
                };
                match try_push(data, self.freeze.as_mut(), state, box_pos, to) {
                    Ok(()) => {}
                    Err(Rejected::Blocked) => continue,
                    Err(Rejected::DeadSquare) => {
                        counts.dead_square += 1;
                        continue;
                    }
                    Err(Rejected::Freeze) => {
                        counts.freeze += 1;
                        continue;
                    }
                }

                let (to, pushes) = if TUNNELS {
                    push_through_tunnel(data, self.freeze.as_mut(), state, direction, box_pos, to)
                } else {
                    (to, NonZeroU8::MIN)
                };
                counts.tunnel_pushes += usize::from(pushes.get() - 1);

                // The new player region can only be built incrementally from
                // the parent region when the box didn't split it.
                let can_use_incremental = !region.contains(to)
                    || (to != region.canonical() && data.ring.is_non_separating(state.boxes(), to));

                let canonical = if can_use_incremental {
                    canonicalizer.incremental(&region, state.boxes(), box_pos)
                } else {
                    canonicalizer.full(state.boxes(), box_pos)
                };

                state.set_canonical_player(canonical, &data.zobrist);

                successors.push(Successor {
                    push: direction,
                    pushes,
                    from,
                    box_from: box_pos,
                    box_to: to,
                    player: canonical,
                    hash: state.zobrist,
                });

                state.set_canonical_player(parent_player, &data.zobrist);
                state.move_box(to, box_pos, &data.zobrist);
                debug_assert_eq!(state.zobrist, parent_hash);
            }
        }

        counts
    }
}

/// Why `try_push` didn't push a box.
enum Rejected {
    /// Another box is in the way.
    Blocked,
    /// The box would end up on a dead square.
    DeadSquare,
    /// The push would leave boxes frozen off a goal.
    Freeze,
}

/// Pushes the box on `from` to `to`, a non-wall neighbour, in `state`,
/// unless another box is in the way, `to` is a dead square, or the push
/// freezes boxes off a goal (only checked with a `freeze`); then `state` is
/// left as it was.
///
/// The freeze check comes before the player region, the most expensive
/// part of a push.
#[inline(always)]
fn try_push(
    data: &LevelData,
    freeze: Option<&mut FreezeCheck>,
    state: &mut State,
    from: Pos,
    to: Pos,
) -> Result<(), Rejected> {
    if state.boxes().contains(to.0) {
        return Err(Rejected::Blocked);
    }
    if !data.goal_reachable.contains(to.0) {
        return Err(Rejected::DeadSquare);
    }

    state.move_box(from, to, &data.zobrist);
    if freeze.is_some_and(|freeze| freeze.check_for_deadlock(data, state.boxes(), to)) {
        state.move_box(to, from, &data.zobrist);
        return Err(Rejected::Freeze);
    }
    Ok(())
}

/// Pushes the box on `to`, just pushed there from `box_from` in
/// `direction`, on while the push matches the tunnel pattern. Returns the
/// box's final cell and the pushes in total, the first one included.
///
/// Stopping is always safe, since the state is then yielded like any
/// other. Going on needs the pattern, the box off a goal, and a push that
/// `try_push` allows.
#[inline]
fn push_through_tunnel(
    data: &LevelData,
    mut freeze: Option<&mut FreezeCheck>,
    state: &mut State,
    direction: Direction,
    box_from: Pos,
    to: Pos,
) -> (Pos, NonZeroU8) {
    let ahead = ring::slot(direction);
    let (mut player, mut to) = (box_from, to);
    let mut pushes = NonZeroU8::MIN;

    while pushes.get() < u8::MAX
        && ring::is_tunnel_push(data.ring.static_free[player.0], direction)
        && !data.level.goals.contains(to.0)
    {
        let Some(next) = data.ring.around(to).get(ahead) else {
            break;
        };
        if try_push(data, freeze.as_deref_mut(), state, to, next).is_err() {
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
    use crate::test_helper::level;
    use bevyban_core::Direction;
    use std::sync::Arc;

    /// A successor as (box before, push, box after, pushes), cells as (x, y).
    type Push = ((usize, usize), Direction, (usize, usize), u8);

    /// The successors of the level's start, also checking that each one's
    /// canonical player matches a full flood fill.
    fn successors<const TUNNELS: bool, const CORRALS: bool>(xsb: &str) -> Vec<Push> {
        let (level, start) = level(xsb);
        let data = Arc::new(LevelData::new(&level));
        let mut scratch = ScratchBuffer::new(data.size());
        let mut expander = Expander::<TUNNELS, CORRALS>::new(Arc::clone(&data));
        let mut state = expander.initial_state(&start);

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
            let behind = level
                .neighbour(successor.box_to, successor.push.opposite())
                .unwrap();
            let full = scratch
                .canonicalizer(&data.ring)
                .full(child.boxes(), behind);
            assert_eq!(successor.player, full);

            pushes.push((
                level.xy(successor.box_from),
                successor.push,
                level.xy(successor.box_to),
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
