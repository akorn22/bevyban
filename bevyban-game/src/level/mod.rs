//! Levels: the packs found on disk, loading a level onto the board, and its
//! history of positions.

pub mod history;
pub mod loader;
pub mod spawn;

pub use history::{BoxEntities, History, Position, StaticLevel};
pub use loader::{LevelPack, LevelPackInfo};
pub use spawn::LevelRoot;

use crate::hud::ProgressText;
use crate::look::pieces::PlayerShape;
use crate::mode::Pick;
use bevy::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use loader::discover_level_packs_in_dir;
use spawn::spawn_from_ir;

pub struct LevelPlugin;

impl Plugin for LevelPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<LevelPack>()
            .init_asset_loader::<loader::SokobanLevelLoader>()
            .add_systems(Startup, discover_level_packs)
            .add_systems(
                Update,
                (
                    load_level.run_if(resource_exists::<LoadLevel>),
                    // Moves, undoes and new levels all change the position.
                    history::sync_transforms.run_if(resource_exists_and_changed::<History>),
                ),
            );
    }
}

#[derive(Resource, Debug)]
pub struct LevelPacks {
    pub packs: Vec<LevelPackInfo>,
}

/// A level to put on the board: level `level` of pack `pack` in
/// `LevelPacks`. It stays until the level is there, since its pack may still
/// be loading, see `load_level`.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadLevel {
    pub pack: usize,
    pub level: usize,
}

/// The level on the board, as `LoadLevel` asked for it.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrentLevel {
    pub pack: usize,
    pub level: usize,
}

impl CurrentLevel {
    /// A request for another level of the same pack.
    pub fn with_level(self, level: usize) -> LoadLevel {
        LoadLevel {
            pack: self.pack,
            level,
        }
    }
}

pub fn discover_level_packs(mut commands: Commands, asset_server: Res<AssetServer>) {
    #[cfg(not(target_arch = "wasm32"))]
    let packs = {
        // The folder the asset server loads from, wherever the game is started.
        let assets = bevy::asset::io::file::FileAssetReader::get_base_path().join("assets");
        discover_level_packs_in_dir(&assets, &asset_server)
    };
    #[cfg(target_arch = "wasm32")]
    let packs = loader::web_level_packs(&asset_server);

    info!("Found {} level packs", packs.len());

    for pack in &packs {
        info!("  {}", pack.name);
    }

    if !packs.is_empty() {
        commands.insert_resource(LoadLevel { pack: 0, level: 0 });
    }
    commands.insert_resource(LevelPacks { packs });
}

/// Puts the level `LoadLevel` asks for on the board, once its pack has
/// loaded, and makes it the `CurrentLevel`. A level the pack doesn't have
/// leaves the board as it is.
#[allow(clippy::too_many_arguments)]
pub fn load_level(
    request: Res<LoadLevel>,
    packs: Res<LevelPacks>,
    pack_assets: Res<Assets<LevelPack>>,
    asset_server: Res<AssetServer>,
    player_shape: Res<PlayerShape>,
    mut progress_text: Query<&mut Text, With<ProgressText>>,
    mut pick: ResMut<NextState<Pick>>,
    mut commands: Commands,
) {
    let request = *request;
    let Some(pack_info) = packs.packs.get(request.pack) else {
        warn!("No level pack {}", request.pack);
        commands.remove_resource::<LoadLevel>();
        return;
    };
    let Some(pack) = pack_assets.get(&pack_info.handle) else {
        if let bevy::asset::LoadState::Failed(error) = asset_server.load_state(&pack_info.handle) {
            warn!("Can't load {}: {error}", pack_info.name);
            if let Ok(mut text) = progress_text.single_mut() {
                text.0 = format!("Can't load {}: {error}", pack_info.name);
            }
            commands.remove_resource::<LoadLevel>();
        }
        // Otherwise still loading: try again next frame.
        return;
    };
    commands.remove_resource::<LoadLevel>();

    let Some(level) = pack.levels.get(request.level) else {
        info!("{} has no level {}", pack_info.name, request.level + 1);
        return;
    };
    commands.despawn_all::<With<LevelRoot>>();
    spawn_from_ir(&mut commands, level, &player_shape);
    commands.insert_resource(CurrentLevel {
        pack: request.pack,
        level: request.level,
    });
    // A picked box belonged to the previous level.
    pick.set_if_different(Pick::Nothing);
    // The last search result belonged to the previous level.
    if let Ok(mut text) = progress_text.single_mut() {
        text.0.clear();
    }
    info!("Loaded level {} of {}", request.level + 1, pack_info.name);
}
