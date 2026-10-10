use crate::level::LevelData;
use crate::reach::ScratchBuffer;
use crate::ring;
use crate::state::State;
use bevyban_core::{Direction, MoveState, Pos, StaticLevel};

/// A state reached by one push, with the push that led to it.
pub(crate) struct Successor {
    pub(crate) state: State,
    pub(crate) push: Direction,
    /// Where the player stood before the push.
    pub(crate) from: Pos,
}

/// Counters for pushes that `expand` rejected instead of yielding.
#[derive(Default)]
pub(crate) struct Pruned {
    pub(crate) dead_square: usize,
}

/// Generates the successors of a state, independent of the search order, so
/// BFS and A* only differ in their frontier.
pub(crate) struct Expander {
    data: LevelData,
    scratch: ScratchBuffer,
}

impl Expander {
    pub(crate) fn new(level: &StaticLevel) -> Self {
        let data = LevelData::new(level);
        let scratch = ScratchBuffer::new(data.size());

        Self { data, scratch }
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
    #[inline]
    pub(crate) fn expand(
        &mut self,
        state: &State,
        mut on_successor: impl FnMut(Successor),
    ) -> Pruned {
        let data = &self.data;
        let (region, mut canonicalizer) =
            self.scratch
                .player_region(&data.ring, state.boxes(), state.canonical_player());

        let mut pruned = Pruned::default();

        for box_pos in state.boxes().ones() {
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

                let mut next = state.clone();
                next.move_box(Pos(box_pos), Pos(to), &data.zobrist);

                // The new player region can only be built incrementally from
                // the parent region when the box didn't split it.
                let can_use_incremental = !region.contains(to)
                    || (Pos(to) != region.canonical()
                        && data.ring.is_non_separating(next.boxes(), Pos(to)));

                let canonical = if can_use_incremental {
                    canonicalizer.incremental(&region, next.boxes(), Pos(box_pos))
                } else {
                    canonicalizer.full(next.boxes(), Pos(box_pos))
                };

                next.set_canonical_player(canonical, &data.zobrist);

                on_successor(Successor {
                    state: next,
                    push: direction,
                    from: Pos(from),
                });
            }
        }

        pruned
    }
}
