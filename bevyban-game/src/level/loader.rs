use bevy::asset::Asset;
use bevy::asset::{AssetLoader, LoadContext, io::Reader};
use bevy::prelude::*;
use bevy::reflect::TypePath;

/// A parsed level pack file.
#[derive(Asset, TypePath, Debug, Deref)]
pub struct LevelPack(pub Pack);

#[derive(Default, Reflect, Debug)]
pub struct SokobanLevelLoader;

use bevy::tasks::ConditionalSendFuture;

use bevyban_core::{LevelParseError, Pack, decode_pack, parse_pack};
use std::fmt;
#[cfg(not(target_arch = "wasm32"))]
use std::{fs, path::Path};

#[derive(Debug)]
pub enum LevelLoadError {
    Io(std::io::Error),
    Parse(LevelParseError),
    UnknownFormat,
}

impl fmt::Display for LevelLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "IO error: {e}"),
            Self::UnknownFormat => write!(f, "Unknown format"),
            Self::Parse(e) => match e {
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

            let text = decode_pack(&bytes);

            let pack = match load_context.path().get_full_extension() {
                Some("sok" | "xsb") => parse_pack(&text).map_err(LevelLoadError::Parse)?,

                _ => return Err(LevelLoadError::UnknownFormat),
            };

            Ok(LevelPack(pack))
        }
    }

    fn extensions(&self) -> &[&str] {
        &["sok", "xsb"]
    }
}

#[derive(Debug, Clone)]
pub struct LevelPackInfo {
    /// Shown in the game, see `pack_name`.
    pub name: String,
    pub handle: Handle<LevelPack>,
}

/// A pack's name from its file name: the collection names its files like
/// `Sasquatch_III_50.xsb`, with the level count at the end.
pub fn pack_name(file_stem: &str) -> String {
    let name = match file_stem.rsplit_once('_') {
        Some((name, count)) if !count.is_empty() && count.bytes().all(|b| b.is_ascii_digit()) => {
            name
        }
        _ => file_stem,
    };
    name.replace('_', " ")
}

/// Finds the packs in the `levels` folder of `assets`, the asset server's
/// folder, and starts loading all of them, so their level counts and notes
/// are known before one is played.
#[cfg(not(target_arch = "wasm32"))]
pub fn discover_level_packs_in_dir(
    assets: &Path,
    asset_server: &AssetServer,
) -> Vec<LevelPackInfo> {
    let dir = assets.join("levels");
    let mut packs = fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("Can't read {}: {error}", dir.display()))
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();

            let extension = path.extension().and_then(|ext| ext.to_str())?;

            if !matches!(extension, "sok" | "xsb") {
                return None;
            }

            let name = pack_name(path.file_stem().and_then(|name| name.to_str())?);

            let path = path
                .strip_prefix(assets)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/");

            Some(LevelPackInfo {
                name,
                handle: asset_server.load(path),
            })
        })
        .collect::<Vec<_>>();

    packs.sort_by(|a, b| a.name.cmp(&b.name));

    packs
}

/// Starts loading the packs of a web build, which can't list a folder over
/// HTTP: the ones its build copies next to the page.
#[cfg(target_arch = "wasm32")]
pub fn web_level_packs(asset_server: &AssetServer) -> Vec<LevelPackInfo> {
    let mut packs: Vec<_> = ["easy.xsb", "Microban_155.xsb"]
        .into_iter()
        .map(|file| LevelPackInfo {
            name: pack_name(file.rsplit_once('.').map_or(file, |(stem, _)| stem)),
            handle: asset_server.load(format!("levels/{file}")),
        })
        .collect();

    packs.sort_by(|a, b| a.name.cmp(&b.name));

    packs
}

#[cfg(test)]
mod tests {
    use super::pack_name;

    #[test]
    fn pack_names_drop_the_level_count() {
        assert_eq!(pack_name("Sasquatch_III_50"), "Sasquatch III");
        assert_eq!(pack_name("Microban II_135"), "Microban II");
        assert_eq!(pack_name("Grigr2001_100"), "Grigr2001");
        assert_eq!(pack_name("easy"), "easy");
        assert_eq!(pack_name("Sven_1623"), "Sven");
    }
}
