pub mod board;
pub mod chooser;
pub mod components;
pub mod hud;
pub mod input;
pub mod level;
pub mod look;
pub mod mode;
pub mod overlay;
pub mod pick;
pub mod replay;
pub mod solving;

use crate::chooser::{
    Selection, chooser_input, fit_chooser, spawn_chooser, update_chooser, update_chooser_key_hints,
    update_preview,
};
use crate::hud::HudPlugin;
use crate::input::{match_input, typed};
use crate::level::{CurrentLevel, History, LevelPlugin, StaticLevel, load_level};
use crate::look::LookPlugin;
use crate::mode::{Choosing, List, Mode, Pick};
use crate::overlay::OverlayPlugin;
use crate::pick::labels::{Labels, label_targets};
use crate::pick::{PickPlugin, drop_pick};
use crate::replay::ReplayPlugin;
use crate::solving::{SolverSettings, SolvingPlugin, start_solving};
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
        .add_plugins(LookPlugin)
        .add_plugins(HudPlugin)
        .init_state::<Mode>()
        .add_computed_state::<Choosing>()
        .init_resource::<Selection>()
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
                (
                    chooser_input.before(load_level),
                    update_chooser,
                    update_preview,
                    update_chooser_key_hints,
                    fit_chooser,
                )
                    .chain()
                    .run_if(in_state(Choosing)),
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
