#[derive(Clone, Copy, Debug)]
pub enum Tile {
    Wall,
    /// Empty floor the player can never reach, e.g. the padding around a
    /// level. Behaves like a wall but isn't drawn.
    Outside,
    Floor(Occupant),
    Goal(Occupant),
}

#[derive(Clone, Copy, Debug)]
pub enum Occupant {
    None,
    Player,
    Box,
}

#[derive(Debug)]
pub struct LevelIR {
    pub width: usize,
    pub height: usize,
    pub tiles: Vec<Tile>,
}

#[derive(Debug)]
pub enum LevelParseError {
    InvalidCharacter(char),
    InvalidPlayerCount(usize),
    BoxGoalMismatch {
        boxes: usize,
        goals: usize,
    },
    /// The player can walk off the edge of the map.
    NotEnclosed,
}

pub fn parse_sok(input: &str) -> Result<Vec<LevelIR>, LevelParseError> {
    let mut levels = Vec::new();
    let mut current = Vec::new();

    for line in input.lines() {
        let line = line.trim_end();

        if line.starts_with(';') || line.starts_with('\'') {
            continue;
        }

        if line.is_empty() {
            if !current.is_empty() {
                levels.push(finish_level(&current)?);
                current.clear();
            }
            continue;
        }

        current.push(line.chars().collect());
    }

    if !current.is_empty() {
        levels.push(finish_level(&current)?);
    }

    Ok(levels)
}

fn finish_level(rows: &[Vec<char>]) -> Result<LevelIR, LevelParseError> {
    let mut level = build_ir(rows)?;
    validate(&level)?;
    mark_outside(&mut level)?;
    Ok(level)
}

/// Turns empty floor the player can never reach into `Tile::Outside`, and
/// rejects levels whose player area touches the map edge.
///
/// The fill treats boxes as passable since they can be pushed away. Unreached
/// goals and boxes are kept, so sealed decoration (a box on a goal behind
/// walls) survives.
fn mark_outside(level: &mut LevelIR) -> Result<(), LevelParseError> {
    let (width, height) = (level.width, level.height);
    let player = level
        .tiles
        .iter()
        .position(|t| {
            matches!(
                t,
                Tile::Floor(Occupant::Player) | Tile::Goal(Occupant::Player)
            )
        })
        .expect("validate ensures exactly one player");

    let mut reached = vec![false; level.tiles.len()];
    let mut stack = vec![player];
    reached[player] = true;

    while let Some(cell) = stack.pop() {
        let (x, y) = (cell % width, cell / width);
        if x == 0 || y == 0 || x == width - 1 || y == height - 1 {
            return Err(LevelParseError::NotEnclosed);
        }

        for next in [cell - width, cell + 1, cell + width, cell - 1] {
            if !reached[next] && !matches!(level.tiles[next], Tile::Wall) {
                reached[next] = true;
                stack.push(next);
            }
        }
    }

    for (tile, reached) in level.tiles.iter_mut().zip(reached) {
        if !reached && matches!(tile, Tile::Floor(Occupant::None)) {
            *tile = Tile::Outside;
        }
    }

    Ok(())
}

fn build_ir(rows: &[Vec<char>]) -> Result<LevelIR, LevelParseError> {
    let height = rows.len();
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);

    let mut tiles = vec![Tile::Floor(Occupant::None); width * height];

    let idx = |x: usize, y: usize| y * width + x;

    for (y, row) in rows.iter().enumerate() {
        for x in 0..width {
            let ch = *row.get(x).unwrap_or(&' ');

            tiles[idx(x, y)] = match ch {
                '#' => Tile::Wall,
                '.' => Tile::Goal(Occupant::None),
                '@' => Tile::Floor(Occupant::Player),
                '$' => Tile::Floor(Occupant::Box),
                '*' => Tile::Goal(Occupant::Box),
                '+' => Tile::Goal(Occupant::Player),
                ' ' => Tile::Floor(Occupant::None),
                _ => return Err(LevelParseError::InvalidCharacter(ch)),
            }
        }
    }

    Ok(LevelIR {
        width,
        height,
        tiles,
    })
}

pub fn validate(ir: &LevelIR) -> Result<(), LevelParseError> {
    let players = ir
        .tiles
        .iter()
        .filter(|e| {
            matches!(
                e,
                Tile::Floor(Occupant::Player) | Tile::Goal(Occupant::Player)
            )
        })
        .count();
    let boxes = ir
        .tiles
        .iter()
        .filter(|e| matches!(e, Tile::Floor(Occupant::Box) | Tile::Goal(Occupant::Box)))
        .count();
    let goals = ir
        .tiles
        .iter()
        .filter(|t| matches!(t, Tile::Goal(_)))
        .count();

    if players != 1 {
        return Err(LevelParseError::InvalidPlayerCount(players));
    }
    if boxes != goals {
        return Err(LevelParseError::BoxGoalMismatch { boxes, goals });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{LevelParseError, Occupant, Tile, parse_sok};

    #[test]
    fn padding_becomes_outside() {
        // Width 6: the two leading spaces of row 0 are padding.
        let level = &parse_sok("  ####\n###@.#\n#  $ #\n######\n").unwrap()[0];
        assert!(matches!(level.tiles[0], Tile::Outside));
        assert!(matches!(level.tiles[1], Tile::Outside));
        // Floor inside the walls (row 2, column 1) stays floor.
        assert!(matches!(level.tiles[13], Tile::Floor(Occupant::None)));
    }

    #[test]
    fn open_level_is_rejected() {
        let result = parse_sok("#####\n#@$. \n#####\n");
        assert!(matches!(result, Err(LevelParseError::NotEnclosed)));
    }
}
