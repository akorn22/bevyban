use bevy::asset::Asset;
use bevy::asset::{AssetLoader, LoadContext, io::Reader};
use bevy::prelude::*;
use bevy::reflect::TypePath;

#[derive(Asset, TypePath, Debug)]
pub struct LevelPack {
    pub levels: Vec<LevelIR>,
}

#[derive(Default, Reflect, Debug)]
pub struct SokobanLevelLoader;

use bevy::tasks::ConditionalSendFuture;

use bevyban_core::{LevelIR, LevelParseError, parse_sok};
use std::path::PathBuf;
use std::{fmt, fs};

#[derive(Debug)]
pub enum LevelLoadError {
    Io(std::io::Error),
    Utf8(std::string::FromUtf8Error),
    Parse(LevelParseError),
    UnknownFormat,
}

impl fmt::Display for LevelLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "IO error: {e}"),
            Self::Utf8(e) => write!(f, "UTF8 error: {e}"),
            Self::UnknownFormat => write!(f, "Unknown format"),
            Self::Parse(e) => match e {
                LevelParseError::InvalidCharacter(char) => write!(f, "Unknown character: {char}"),
                LevelParseError::InvalidPlayerCount(count) => {
                    write!(f, "Invalid player count {count}")
                }
                LevelParseError::BoxGoalMismatch { boxes, goals } => {
                    write!(f, "Box goal mismatch: {boxes}, goals: {goals}")
                }
                LevelParseError::NotEnclosed => {
                    write!(f, "Level not enclosed: the player can reach the map edge")
                }
            },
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

            let levels = match load_context.path().get_full_extension() {
                Some("sok" | "xsb") => parse_sok(&text).map_err(LevelLoadError::Parse)?,

                _ => return Err(LevelLoadError::UnknownFormat),
            };

            Ok(LevelPack { levels })
        }
    }

    fn extensions(&self) -> &[&str] {
        &["sok", "xsb"]
    }
}

#[derive(Debug, Clone)]
pub struct LevelPackInfo {
    pub name: String,
    pub path: String,
}

pub fn discover_level_packs_in_dir(dir: PathBuf) -> Vec<LevelPackInfo> {
    let mut packs = fs::read_dir(dir)
        .expect("Failed to read assets/levels")
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();

            let extension = path.extension().and_then(|ext| ext.to_str())?;

            if !matches!(extension, "sok" | "xsb") {
                return None;
            }

            let name = path.file_stem().and_then(|name| name.to_str())?.to_owned();

            let path = path
                .strip_prefix("bevyban-game/assets")
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");

            Some(LevelPackInfo { name, path })
        })
        .collect::<Vec<_>>();

    packs.sort_by(|a, b| a.name.cmp(&b.name));

    packs
}
