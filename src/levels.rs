#[derive(Clone, Copy, Debug)]
pub enum T {
    Wall,
    Floor(E),
    Goal(E),
}

#[derive(Clone, Copy, Debug)]
pub enum E {
    None,
    Player,
    Box,
}

#[derive(Debug)]
pub struct LevelIR {
    pub width: usize,
    pub height: usize,
    pub tiles: Vec<T>,
}

fn build_ir(rows: &[Vec<char>]) -> Result<LevelIR> {
    let height = rows.len();
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);

    let mut tiles = vec![T::Floor(E::None); width * height];

    let idx = |x: usize, y: usize| y * width + x;

    for (y, row) in rows.iter().enumerate() {
        for x in 0..width {
            let ch = *row.get(x).unwrap_or(&' ');

            tiles[idx(x, y)] = match ch {
                '#' => T::Wall,
                '.' => T::Goal(E::None),
                '@' => T::Floor(E::Player),
                '$' => T::Floor(E::Box),
                '*' => T::Goal(E::Box),
                '+' => T::Goal(E::Player),
                ' ' => T::Floor(E::None),
                _ => return Err(format!("Invalid character '{}'", ch).into()),
            }
        }
    }

    Ok(LevelIR {
        width,
        height,
        tiles,
    })
}

pub fn parse_sok(input: &str) -> Vec<LevelIR> {
    let mut levels = Vec::new();
    let mut current: Vec<Vec<char>> = Vec::new();

    for line in input.lines() {
        let line = line.trim_end();

        if line.starts_with(';') {
            continue;
        }

        if line.starts_with("'") {
            continue;
        }

        if line.is_empty() {
            if !current.is_empty() {
                levels.push(build_ir(&current).unwrap());
                current.clear();
            }
            continue;
        }

        current.push(line.chars().collect());
    }

    if !current.is_empty() {
        let level = build_ir(&current).unwrap();
        validate(&level);
        levels.push(level);
    }

    levels
}

fn validate(ir: &LevelIR) {
    let players = ir
        .tiles
        .iter()
        .filter(|e| matches!(e, T::Floor(E::Player) | T::Goal(E::Player)))
        .count();
    let boxes = ir
        .tiles
        .iter()
        .filter(|e| matches!(e, T::Floor(E::Box) | T::Goal(E::Box)))
        .count();
    let goals = ir.tiles.iter().filter(|t| matches!(t, T::Goal(_))).count();

    assert_eq!(players, 1, "Expected exactly one player");
    assert_eq!(boxes, goals, "Boxes must equal goals");
}

use bevy::asset::Asset;
use bevy::reflect::TypePath;

#[derive(Asset, TypePath, Debug)]
pub struct LevelPack {
    pub levels: Vec<LevelIR>,
}

use bevy::asset::{AssetLoader, LoadContext, io::Reader};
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
