use crate::limits::StopReason;
use crate::solver::SearchOutcome;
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
    /// The solver proved the level has no solution.
    Unsolvable,
    /// The solver stopped early, see `SearchLimits`.
    Stopped(StopReason),
    /// The solver returned a solution that contains an illegal step or
    /// doesn't end solved.
    Invalid,
    Solved {
        moves: u64,
        pushes: u64,
    },
}

impl Outcome {
    pub fn check(level: &StaticLevel, start: &MoveState, outcome: &SearchOutcome) -> Self {
        match outcome {
            SearchOutcome::Unsolvable => Self::Unsolvable,
            SearchOutcome::Stopped(reason) => Self::Stopped(*reason),
            SearchOutcome::Solved(solution) => match validate_solution(level, start, solution) {
                None => Self::Invalid,
                Some((moves, pushes)) => Self::Solved { moves, pushes },
            },
        }
    }
}

/// Formats as logfmt, see `ProgressReport`'s `Display`.
impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsolvable => write!(f, "solved=false"),
            Self::Stopped(reason) => write!(f, "solved=false stopped={reason}"),
            Self::Invalid => write!(f, "solved=true valid=false"),
            Self::Solved { moves, pushes } => {
                write!(f, "solved=true moves={moves} pushes={pushes}")
            }
        }
    }
}
