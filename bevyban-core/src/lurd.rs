//! Solutions in LURD notation: one letter per step, `u d l r` for moves and
//! `U D L R` for pushes. A count before a letter repeats it, e.g. `3r`.
//! see: http://sokobano.de/wiki/index.php?title=Puzzle_format#Solution
//! see: http://sokobano.de/wiki/index.php?title=Puzzle_format#Run_length_encoding

use crate::state::{Direction, MoveState, MoveType, StaticLevel};

#[derive(Debug, PartialEq, Eq)]
pub enum LurdError {
    /// A character that isn't a step at this position (counted in chars).
    /// Reverse-mode jumps (`[...]`) and pusher changes (`{...}`) aren't
    /// supported.
    InvalidCharacter { index: usize, char: char },
    /// The count starting at `index` is 0, too large, or not followed by a
    /// step.
    InvalidRunLength { index: usize },
    /// Step `index` walks into a wall, or pushes a box into a wall or another
    /// box.
    IllegalStep { index: usize },
}

/// Reads the steps of a solution, ignoring whitespace such as line breaks.
///
/// Upper and lower case read the same: the case only marks pushes, which
/// replaying the steps tells anyway, and a solution in lower case only is
/// still valid.
pub fn parse_lurd(text: &str) -> Result<Vec<Direction>, LurdError> {
    let mut steps = Vec::new();
    // The count read so far and where it started.
    let mut run: Option<(usize, usize)> = None;

    for (index, char) in text.chars().enumerate() {
        if let Some(digit) = char.to_digit(10) {
            let (start, count) = run.unwrap_or((index, 0));
            let count = count
                .checked_mul(10)
                .and_then(|count| count.checked_add(digit as usize))
                .ok_or(LurdError::InvalidRunLength { index: start })?;
            run = Some((start, count));
            continue;
        }
        if char.is_whitespace() {
            if let Some((start, _)) = run {
                return Err(LurdError::InvalidRunLength { index: start });
            }
            continue;
        }

        let direction = match char.to_ascii_lowercase() {
            'u' => Direction::Up,
            'd' => Direction::Down,
            'l' => Direction::Left,
            'r' => Direction::Right,
            _ => return Err(LurdError::InvalidCharacter { index, char }),
        };
        let count = match run.take() {
            None => 1,
            Some((start, 0)) => return Err(LurdError::InvalidRunLength { index: start }),
            Some((_, count)) => count,
        };
        steps.extend(std::iter::repeat_n(direction, count));
    }

    match run {
        Some((start, _)) => Err(LurdError::InvalidRunLength { index: start }),
        None => Ok(steps),
    }
}

/// Writes `steps` as a solution on one line, replaying them from `start` to
/// write pushes in upper case.
pub fn to_lurd(
    level: &StaticLevel,
    start: &MoveState,
    steps: &[Direction],
) -> Result<String, LurdError> {
    let mut state = start.clone();

    steps
        .iter()
        .enumerate()
        .map(|(index, &direction)| {
            let letter = match direction {
                Direction::Up => 'u',
                Direction::Down => 'd',
                Direction::Left => 'l',
                Direction::Right => 'r',
            };
            match state.move_player(direction, level) {
                Some(MoveType::Push) => Ok(letter.to_ascii_uppercase()),
                Some(_) => Ok(letter),
                None => Err(LurdError::IllegalStep { index }),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{LurdError, parse_lurd, to_lurd};
    use crate::parse_sok;
    use crate::state::{Direction, MoveState, StaticLevel};

    fn level(xsb: &str) -> (StaticLevel, MoveState) {
        parse_sok(xsb).unwrap()[0].to_solver_level()
    }

    /// The demo levels and solutions of the SOK format description.
    /// see: http://sokobano.de/wiki/index.php?title=Sok_format
    const DEMOS: [(&str, &str); 2] = [
        (
            "########\n#      #\n#@ $   #\n#   $  #\n# . .  #\n########\n",
            "rurrdDuLulDD",
        ),
        (
            "########\n#     .#\n#@ $   #\n#   $  #\n# . *  #\n########\n",
            "rRRRdrUdlLLulD",
        ),
    ];

    #[test]
    fn demo_solutions_read_back_as_written() {
        for (xsb, solution) in DEMOS {
            let (level, start) = level(xsb);
            let steps = parse_lurd(solution).unwrap();
            assert_eq!(to_lurd(&level, &start, &steps).unwrap(), solution);

            let mut state = start.clone();
            for &step in &steps {
                state.move_player(step, &level).unwrap();
            }
            assert!(state.boxes.ones().all(|b| level.goals.contains(b)));
        }
    }

    #[test]
    fn case_and_whitespace_dont_matter_when_reading() {
        let expected = parse_lurd("rurrdDuLulDD").unwrap();
        assert_eq!(parse_lurd("rurrd\nduLul dd\r\n").unwrap(), expected);
    }

    #[test]
    fn run_lengths_repeat_the_next_step() {
        let expected = parse_lurd("rurrdDuLulDD").unwrap();
        assert_eq!(parse_lurd("ru2rdDuLul2D").unwrap(), expected);
        assert_eq!(parse_lurd("12l").unwrap(), [Direction::Left; 12]);
    }

    #[test]
    fn broken_run_lengths_are_rejected() {
        for (text, index) in [
            ("ur0d", 2),
            ("ur3", 2),
            ("u 12 r", 2),
            ("99999999999999999999999r", 0),
        ] {
            assert_eq!(
                parse_lurd(text),
                Err(LurdError::InvalidRunLength { index }),
                "{text}"
            );
        }
    }

    #[test]
    fn unsupported_notation_is_rejected() {
        assert_eq!(
            parse_lurd("[]urLd"),
            Err(LurdError::InvalidCharacter {
                index: 0,
                char: '['
            })
        );
        assert_eq!(
            parse_lurd("ur{u}r"),
            Err(LurdError::InvalidCharacter {
                index: 2,
                char: '{'
            })
        );
    }

    #[test]
    fn illegal_steps_are_rejected() {
        let (level, start) = level(DEMOS[0].0);
        // The player starts next to the left wall.
        let steps = [Direction::Right, Direction::Left, Direction::Left];
        assert_eq!(
            to_lurd(&level, &start, &steps),
            Err(LurdError::IllegalStep { index: 2 })
        );
    }
}
