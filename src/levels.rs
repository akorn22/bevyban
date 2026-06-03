use bevy::math::IVec2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    Wall,
    Floor,
    Goal,
}

#[derive(Clone, Copy, Debug)]
pub enum EntityKind {
    Player,
    Box,
}

#[derive(Debug)]
pub struct LevelIR {
    pub width: usize,
    pub height: usize,
    pub tiles: Vec<Tile>,
    pub entities: Vec<(IVec2, EntityKind)>,
}

fn build_ir(rows: &[Vec<char>]) -> LevelIR {
    let height = rows.len();
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);

    let mut tiles = vec![Tile::Floor; width * height];
    let mut entities = Vec::new();

    let idx = |x: usize, y: usize| y * width + x;

    for (y, row) in rows.iter().enumerate() {
        for x in 0..width {
            let ch = *row.get(x).unwrap_or(&' ');

            let pos = IVec2::new(x as i32, y as i32);

            match ch {
                '#' => tiles[idx(x, y)] = Tile::Wall,

                '.' => tiles[idx(x, y)] = Tile::Goal,

                '@' => {
                    entities.push((pos, EntityKind::Player));
                }

                '$' => {
                    entities.push((pos, EntityKind::Box));
                }

                '*' => {
                    tiles[idx(x, y)] = Tile::Goal;
                    entities.push((pos, EntityKind::Box));
                }

                '+' => {
                    tiles[idx(x, y)] = Tile::Goal;
                    entities.push((pos, EntityKind::Player));
                }

                _ => {}
            }
        }
    }

    LevelIR {
        width,
        height,
        tiles,
        entities,
    }
}

pub fn parse_sok(input: &str) -> Vec<LevelIR> {
    let mut levels = Vec::new();
    let mut current: Vec<Vec<char>> = Vec::new();

    for line in input.lines() {
        let line = line.trim_end();

        if line.starts_with(';') {
            continue;
        }

        if line.is_empty() {
            if !current.is_empty() {
                levels.push(build_ir(&current));
                current.clear();
            }
            continue;
        }

        current.push(line.chars().collect());
    }

    if !current.is_empty() {
        let level = build_ir(&current);
        validate(&level);
        levels.push(level);
    }

    levels
}

fn validate(ir: &LevelIR) {
    let players = ir
        .entities
        .iter()
        .filter(|e| matches!(e.1, EntityKind::Player))
        .count();
    let boxes = ir
        .entities
        .iter()
        .filter(|e| matches!(e.1, EntityKind::Box))
        .count();
    let goals = ir.tiles.iter().filter(|t| matches!(t, Tile::Goal)).count();

    assert_eq!(players, 1, "Expected exactly one player");
    assert_eq!(boxes, goals, "Boxes must equal goals");
}

use bevy::asset::Asset;
use bevy::reflect::TypePath;

#[derive(Asset, TypePath, Debug)]
pub struct LevelPack {
    pub levels: Vec<LevelIR>,
}

use bevy::asset::{io::Reader, AssetLoader, LoadContext};
use bevy::prelude::*;

#[derive(Default, Reflect, Debug)]
pub struct SokobanLevelLoader;

use bevy::tasks::ConditionalSendFuture;

use std::fmt;

#[derive(Debug)]
pub enum LevelLoadError {
    Io(std::io::Error),
    Utf8(std::string::FromUtf8Error),
    UnknownFormat,
}

impl fmt::Display for LevelLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "IO error: {e}"),
            Self::Utf8(e) => write!(f, "UTF8 error: {e}"),
            Self::UnknownFormat => write!(f, "Unknown format"),
        }
    }
}

impl std::error::Error for LevelLoadError {}

impl AssetLoader for SokobanLevelLoader {
    type Asset = LevelPack;
    type Settings = ();
    type Error = LevelLoadError;

    fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext,
    ) -> impl ConditionalSendFuture<Output = Result<Self::Asset, Self::Error>> {
        async move {
            let mut bytes = Vec::new();

            reader
                .read_to_end(&mut bytes)
                .await
                .map_err(LevelLoadError::Io)?;

            let text = String::from_utf8(bytes).map_err(LevelLoadError::Utf8)?;

            let ext = load_context.path().get_full_extension();

            let levels = match ext.as_deref() {
                Some("sok") => parse_sok(&text),
                Some("xsb") => parse_sok(&text),
                _ => return Err(LevelLoadError::UnknownFormat),
            };

            Ok(LevelPack { levels })
        }
    }

    fn extensions(&self) -> &[&str] {
        &["sok", "xsb"]
    }
}
