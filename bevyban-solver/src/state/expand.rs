use crate::deadlock::freeze::FreezeCheck;
use crate::level::LevelData;
use crate::level::ring;
use crate::reach::ScratchBuffer;
use crate::state::State;
use bevyban_core::{Direction, MoveState, Pos, StaticLevel};
use std::num::NonZeroU8;

/// A state reached by pushing one box in one direction, one or more times,
/// with the pushes that led to it. Only valid during the callback: `expand`
/// undoes the pushes afterwards.
#[derive(Clone, Copy)]
pub(crate) struct Successor<'a> {
    pub(crate) state: &'a State,
    pub(crate) push: Direction,
    /// How often the box was pushed in direction `push`.
    pub(crate) pushes: NonZeroU8,
    /// Where the player stood before the first push.
    pub(crate) from: Pos,
    /// The pushed box's cell before the first push and after the last.
    pub(crate) box_from: Pos,
    pub(crate) box_to: Pos,
}

/// Counters for pushes that `expand` rejected instead of yielding.
#[derive(Default)]
pub(crate) struct Pruned {
    pub(crate) dead_square: usize,
    pub(crate) freeze: usize,
}

/// Generates the successors of a state, independent of the search order, so
/// BFS and A* only differ in their frontier.
pub(crate) struct Expander {
    data: LevelData,
    scratch: ScratchBuffer,
    /// Box cells of the state being expanded, so pushes can be applied to the
    /// state while iterating over them.
    box_cells: Vec<usize>,
    freeze: FreezeCheck,
}

impl Expander {
    pub(crate) fn new(level: &StaticLevel) -> Self {
        let data = LevelData::new(level);
        let scratch = ScratchBuffer::new(data.size());

        Self {
            data,
            scratch,
            box_cells: Vec::new(),
            freeze: FreezeCheck::default(),
        }
    }

    pub(crate) fn data(&self) -> &LevelData {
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

    /// Calls `on_successor` for every legal push from `state` that doesn't put
    /// a box on a dead square, in box-index then `Direction::DIRS` order.
    ///
    /// Each push is applied to `state` in place and undone after the callback,
    /// so no successor is cloned. `state` is unchanged when this returns.
    #[inline]
    pub(crate) fn expand(
        &mut self,
        state: &mut State,
        mut on_successor: impl FnMut(Successor<'_>),
    ) -> Pruned {
        let data = &self.data;
        let (region, mut canonicalizer) =
            self.scratch
                .player_region(&data.ring, state.boxes(), state.canonical_player());

        let mut pruned = Pruned::default();
        let parent_player = state.canonical_player();
        let parent_hash = state.zobrist;

        self.box_cells.clear();
        self.box_cells.extend(state.boxes().ones());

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
                    pruned.dead_square += 1;
                    continue;
                }

                state.move_box(Pos(box_pos), Pos(to), &data.zobrist);

                // Checked before the player region, the most expensive part.
                if self.freeze.check_for_deadlock(data, state.boxes(), to) {
                    state.move_box(Pos(to), Pos(box_pos), &data.zobrist);
                    pruned.freeze += 1;
                    continue;
                }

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

                on_successor(Successor {
                    state,
                    push: direction,
                    pushes: NonZeroU8::MIN,
                    from: Pos(from),
                    box_from: Pos(box_pos),
                    box_to: Pos(to),
                });

                // Back to the parent for the next push.
                state.set_canonical_player(parent_player, &data.zobrist);
                state.move_box(Pos(to), Pos(box_pos), &data.zobrist);
                debug_assert_eq!(state.zobrist, parent_hash);
            }
        }

        pruned
    }
}
