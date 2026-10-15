pub mod board;
pub mod chooser;
pub mod components;
pub mod input;
pub mod level;
pub mod look;
pub mod mode;
pub mod overlay;
pub mod pick;
pub mod replay;
pub mod resources;
pub mod solving;
pub mod spawner;
pub mod ui;

use crate::chooser::{
    Selection, chooser_input, fit_chooser, spawn_chooser, update_chooser, update_chooser_key_hints,
    update_preview,
};
use crate::input::{match_input, typed};
use crate::level::{CurrentLevel, History, LevelPlugin, StaticLevel, load_level};
use crate::look::{color_goals, face_player, fit_player_shape, fit_shapes, setup_player_shape};
use crate::mode::{Choosing, List, Mode, Pick};
use crate::overlay::OverlayPlugin;
use crate::pick::labels::{Labels, label_targets};
use crate::pick::{PickPlugin, drop_pick};
use crate::replay::ReplayPlugin;
use crate::resources::TilePixels;
use crate::solving::{SolverSettings, SolvingPlugin, check_for_solution, start_solving};
use crate::spawner::{spawn_camera, spawn_hud};
use crate::ui::{
    fit_camera, scale_ui, update_hud, update_key_hints, update_level_info, update_replay_text,
    update_solver_progress, update_solver_text,
};
use bevy::input::keyboard::Key;
use bevy::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "BevyBan".into(),
                resolution: (800, 600).into(),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(OverlayPlugin)
        .add_plugins(LevelPlugin)
        .add_plugins(ReplayPlugin)
        .add_plugins(SolvingPlugin)
        .add_plugins(PickPlugin)
        .init_resource::<TilePixels>()
        .init_state::<Mode>()
        .add_computed_state::<Choosing>()
        .init_resource::<Selection>()
        .add_systems(
            Startup,
            (use_full_font, spawn_hud, spawn_camera, setup_player_shape),
        )
        .add_systems(OnEnter(Choosing), spawn_chooser)
        .add_systems(
            Update,
            (
                // While labels are shown, letters type them. Before the
                // level it asks for loads and the check for a stale pick,
                // after the targets of a new pick are labeled.
                player_input
                    .before(load_level)
                    .before(drop_pick)
                    .after(label_targets)
                    .run_if(in_state(Mode::Playing).and_then(not(resource_exists::<Labels>))),
                // Before the result check, so the final status isn't
                // overwritten by the last progress report.
                update_solver_progress
                    .before(check_for_solution)
                    .run_if(in_state(Mode::Solving)),
                update_replay_text.run_if(in_state(Mode::Replaying)),
                (
                    chooser_input.before(load_level),
                    update_chooser,
                    update_preview,
                    update_chooser_key_hints,
                    fit_chooser,
                )
                    .chain()
                    .run_if(in_state(Choosing)),
                update_key_hints,
                update_hud,
                update_solver_text,
                scale_ui.before(fit_camera),
                fit_camera,
                (fit_shapes, fit_player_shape).after(fit_camera),
                (color_goals, face_player),
                update_level_info,
            ),
        )
        .run();
}

#[allow(clippy::too_many_arguments)]
fn player_input(
    keyboard: Res<ButtonInput<KeyCode>>,
    keys: Res<ButtonInput<Key>>,
    static_lvl: If<Res<StaticLevel>>,
    mut settings: ResMut<SolverSettings>,
    mut mode: ResMut<NextState<Mode>>,
    mut history: If<ResMut<History>>,
    current: If<Res<CurrentLevel>>,
    mut selection: ResMut<Selection>,
    pick: Res<State<Pick>>,
    mut commands: Commands,
) {
    for (key, list) in [('p', List::Packs), ('g', List::Levels)] {
        if typed(&keys, key) {
            mode.set(selection.open(list, current.pack, current.level));
            return;
        }
    }

    if typed(&keys, 's') {
        settings.next_solver();
        info!("Selected solver: {}", settings.label());
        return;
    }

    if typed(&keys, 'e') {
        settings.next_heuristic();
        info!("Selected solver: {}", settings.label());
        return;
    }

    if typed(&keys, 'n') {
        commands.insert_resource(current.with_level(current.level + 1));
        return;
    }

    if typed(&keys, 'm') {
        commands.insert_resource(current.with_level(current.level.saturating_sub(1)));
        return;
    }

    if typed(&keys, 'r') {
        commands.insert_resource(current.with_level(current.level));
        return;
    }

    if typed(&keys, 'u') {
        history.undo();
        return;
    }

    let state = history.current().to_move_state(&static_lvl);

    if typed(&keys, 'z') {
        start_solving(&settings, &static_lvl, state, &mut commands);
        mode.set(Mode::Solving);
        return;
    }

    // With a box picked, they push the box instead, see `nudge_pick`.
    if *pick.get() == Pick::Box {
        return;
    }
    let Some(direction) = match_input(&keyboard, &keys) else {
        return;
    };

    if let Some((kind, next)) = history.current().step(&static_lvl, direction) {
        history.push(kind, next, true);
    }
}

/// Fira Code 6.2 (OFL-1.1, see `assets/fonts`). Bevy's built-in font only
/// covers ASCII, so names like "François" in the level packs would show as
/// "Fran?ois".
const FONT: &[u8] = include_bytes!("../assets/fonts/FiraCode-Medium.ttf");

/// Puts `FONT` in place of Bevy's default font, which all text here uses.
fn use_full_font(mut fonts: ResMut<Assets<Font>>) {
    fonts
        .insert(AssetId::default(), Font::from_bytes(FONT.to_vec()))
        .expect("the default font handle can be replaced");
}
