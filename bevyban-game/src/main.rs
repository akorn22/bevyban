pub mod board;
pub mod check;
pub mod chooser;
pub mod hud;
pub mod keymap;
pub mod level;
pub mod look;
pub mod mode;
pub mod overlay;
pub mod pick;
pub mod play;
pub mod replay;
pub mod settings;
pub mod solving;

use crate::check::CheckPlugin;
use crate::chooser::ChooserPlugin;
use crate::hud::HudPlugin;
use crate::keymap::KeymapPlugin;
use crate::level::LevelPlugin;
use crate::look::LookPlugin;
use crate::mode::Mode;
use crate::overlay::OverlayPlugin;
use crate::pick::PickPlugin;
use crate::play::PlayPlugin;
use crate::replay::ReplayPlugin;
use crate::settings::SettingsPlugin;
use crate::solving::SolvingPlugin;
use bevy::asset::AssetMetaCheck;
use bevy::prelude::*;

fn main() {
    App::new()
        .add_plugins(
            DefaultPlugins
                // No asset has a .meta file, and on the web asking for one
                // can get a server's fallback page instead of a 404.
                .set(AssetPlugin {
                    meta_check: AssetMetaCheck::Never,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "BevyBan".into(),
                        resolution: (800, 600).into(),
                        // Fill the page in a web build, e.g. an iframe in the talk.
                        fit_canvas_to_parent: true,
                        ..default()
                    }),
                    ..default()
                }),
        )
        .add_plugins((
            // First, as the others use the settings it inserts.
            SettingsPlugin,
            KeymapPlugin,
            OverlayPlugin,
            LevelPlugin,
            ReplayPlugin,
            SolvingPlugin,
            CheckPlugin,
            PickPlugin,
            LookPlugin,
            HudPlugin,
            ChooserPlugin,
            PlayPlugin,
        ))
        .init_state::<Mode>()
        .run();
}
