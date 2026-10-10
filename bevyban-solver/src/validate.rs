use bevyban_core::{Direction, MoveState, MoveType, StaticLevel};
use std::fmt;

/// Replays `solution` from `start`, returning `(moves, pushes)`, or `None` if a
/// step is illegal or the final state isn't solved.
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

    let solved = state.boxes.ones().all(|b| level.goals.contains(b));
    solved.then_some((moves, pushes))
}

/// What a solver run produced, after replaying its solution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The solver found no solution.
    Unsolved,
    /// The solver returned a solution that contains an illegal step or
    /// doesn't end solved.
    Invalid,
    Solved {
        moves: u64,
        pushes: u64,
    },
}

impl Outcome {
    pub fn check(level: &StaticLevel, start: &MoveState, solution: Option<&[Direction]>) -> Self {
        match solution {
            None => Self::Unsolved,
            Some(solution) => match validate_solution(level, start, solution) {
                None => Self::Invalid,
                Some((moves, pushes)) => Self::Solved { moves, pushes },
            },
        }
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsolved => write!(f, "solved=false"),
            Self::Invalid => write!(f, "solved=true valid=false"),
            Self::Solved { moves, pushes } => {
                write!(f, "solved=true moves={moves} pushes={pushes}")
            }
        }
    }
}
