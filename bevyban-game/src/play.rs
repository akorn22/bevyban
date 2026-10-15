//! Playing: the keys that move the player, undo, switch levels and packs,
//! and pick and start the solver.

use crate::chooser::Selection;
use crate::keymap::{Keys, PlayingKey};
use crate::level::{CurrentLevel, History, StaticLevel, load_level};
use crate::mode::{List, Mode, Pick};
use crate::pick::drop_pick;
use crate::pick::labels::{Labels, label_targets};
use crate::solving::{SolverSettings, start_solving};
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
    keys: Keys<PlayingKey>,
    static_lvl: If<Res<StaticLevel>>,
    mut settings: ResMut<SolverSettings>,
    mut mode: ResMut<NextState<Mode>>,
    mut history: If<ResMut<History>>,
    current: If<Res<CurrentLevel>>,
    mut selection: ResMut<Selection>,
    pick: Res<State<Pick>>,
    mut commands: Commands,
) {
    // `Push` and `PushesOnly` belong to `start_hints` and
    // `toggle_replay_steps`.
    let Some(action) = keys
        .pressed()
        .find(|action| !matches!(action, PlayingKey::Push | PlayingKey::PushesOnly))
    else {
        return;
    };
    match action {
        PlayingKey::Packs => mode.set(selection.open(List::Packs, current.pack, current.level)),
        PlayingKey::Levels => mode.set(selection.open(List::Levels, current.pack, current.level)),
        PlayingKey::NextSolver => {
            settings.next_solver();
            info!("Selected solver: {}", settings.label());
        }
        PlayingKey::NextHeuristic => {
            settings.next_heuristic();
            info!("Selected solver: {}", settings.label());
        }
        PlayingKey::NextLevel => commands.insert_resource(current.with_level(current.level + 1)),
        PlayingKey::PrevLevel => {
            commands.insert_resource(current.with_level(current.level.saturating_sub(1)));
        }
        PlayingKey::Reset => commands.insert_resource(current.with_level(current.level)),
        PlayingKey::Undo => history.undo(),
        PlayingKey::Solve => {
            let state = history.current().to_move_state(&static_lvl);
            start_solving(&settings, &static_lvl, state, &mut commands);
            mode.set(Mode::Solving);
        }
        // With a box picked, they push the box instead, see `nudge_pick`.
        PlayingKey::Move(_) if *pick.get() == Pick::Box => {}
        PlayingKey::Move(direction) => {
            if let Some((kind, next)) = history.current().step(&static_lvl, direction) {
                history.push(kind, next, true);
            }
        }
        PlayingKey::Push | PlayingKey::PushesOnly => {}
    }
}
