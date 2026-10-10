use crate::level::LevelData;
use crate::reach::{ScratchBuffer, compute_canonical_player, compute_canonical_player_incremental};
use crate::state::State;
use bevyban_core::{Direction, Pos};

pub(crate) enum PushResult {
    Success(State),
    DeadSquare,
    Invalid,
}

pub(crate) fn apply_push(
    data: &LevelData,
    scratch: &mut ScratchBuffer,
    state: &State,
    player: Pos,
    direction: Direction,
    old_generation: u32,
) -> PushResult {
    let Some(moved_player) = player.add_dir(direction, data.level.width, data.level.height) else {
        return PushResult::Invalid;
    };

    // Check if we move towards a box (this also removes walls)
    if !state.boxes().contains(moved_player.0) {
        return PushResult::Invalid;
    }

    let Some(moved_box) = moved_player.add_dir(direction, data.level.width, data.level.height)
    else {
        return PushResult::Invalid;
    };

    // Check if we would move a box inside a wall/other box
    if state.boxes().contains(moved_box.0) || data.level.walls.contains(moved_box.0) {
        return PushResult::Invalid;
    }

    // Check if the box would be inside our precomputed dead squares
    if !data.goal_reachable.contains(moved_box.0) {
        return PushResult::DeadSquare;
    }

    let mut next = state.clone();
    next.move_box(moved_player, moved_box, &data.zobrist);

    let moved_box_in_region = scratch.reachable_visited[moved_box.0] == old_generation;

    let can_use_incremental = !moved_box_in_region
        || (moved_box != state.canonical_player()
            && data.ring.is_non_separating(next.boxes(), moved_box));

    let canonical_position = if can_use_incremental {
        compute_canonical_player_incremental(
            data,
            scratch,
            next.boxes(),
            moved_player,
            state.canonical_player(),
            old_generation,
        )
    } else {
        compute_canonical_player(data, scratch, next.boxes(), moved_player)
    };

    next.set_canonical_player(canonical_position, &data.zobrist);

    PushResult::Success(next)
}
