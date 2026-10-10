use bevyban_core::{Direction, MoveState, MoveType, StaticLevel};

/// Replays `solution` from `start`, returning `(moves, pushes)` or `None` if a
/// step is illegal.
pub fn validate_solution(
    level: &StaticLevel,
    start: &MoveState,
    solution: &[Direction],
) -> Option<(u64, u64)> {
    let mut moves: u64 = 0;
    let mut pushes: u64 = 0;
    let mut state = start.clone();

    for dir in solution {
        {
            let t = state.move_player(*dir, level)?;
            match t {
                MoveType::Move => moves += 1,
                MoveType::Push => pushes += 1,
                _ => {}
            }
        }
    }

    Some((moves, pushes))
}
