//! Playing: the keys that move the player, undo, switch levels and packs,
//! and pick and start the solver.

use crate::chooser::Selection;
use crate::input::{match_input, typed};
use crate::level::{CurrentLevel, History, StaticLevel, load_level};
use crate::mode::{List, Mode, Pick};
use crate::pick::drop_pick;
use crate::pick::labels::{Labels, label_targets};
use crate::solving::{SolverSettings, start_solving};
use bevy::input::keyboard::Key;
use bevy::prelude::*;

pub struct PlayPlugin;

impl Plugin for PlayPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            // While labels are shown, letters type them. Before the level it
            // asks for loads and the check for a stale pick, after the
            // targets of a new pick are labeled.
            player_input
                .before(load_level)
                .before(drop_pick)
                .after(label_targets)
                .run_if(in_state(Mode::Playing).and_then(not(resource_exists::<Labels>))),
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn player_input(
    keyboard: Res<ButtonInput<KeyCode>>,
    keys: Res<ButtonInput<Key>>,
    static_lvl: If<Res<StaticLevel>>,
    current: If<Res<CurrentLevel>>,
    pick: Res<State<Pick>>,
    mut settings: ResMut<SolverSettings>,
    mut mode: ResMut<NextState<Mode>>,
    mut history: If<ResMut<History>>,
    mut selection: ResMut<Selection>,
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
