#[derive(Clone, Copy, Debug)]
pub enum Tile {
    Wall,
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
    BoxGoalMismatch { boxes: usize, goals: usize },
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
                let next_level = build_ir(&current)?;
                validate(&next_level)?;
                levels.push(next_level);
                current.clear();
            }
            continue;
        }

        current.push(line.chars().collect());
    }

    if !current.is_empty() {
        let next_level = build_ir(&current)?;
        validate(&next_level)?;
        levels.push(next_level);
    }

    Ok(levels)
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
