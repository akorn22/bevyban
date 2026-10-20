use bevy::prelude::*;

/// What the game is doing, which decides the systems that run and so the keys
/// that work. Data a mode needs lives in resources that exist only while the
/// mode is active.
#[derive(States, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Mode {
    /// The player moves, and keys switch levels, packs and solvers.
    #[default]
    Playing,
    /// A search runs in the background, see `SolutionTask`.
    Solving,
    /// A found solution is played back step by step, see `Playback`.
    Replaying,
    /// The overlay lists packs or levels to pick from, see `Selection`.
    Choosing(List),
    /// The settings page, see `settings::page`.
    Settings,
}

/// The list the overlay shows while `Mode::Choosing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum List {
    Packs,
    /// The levels of the pack in `Selection::pack`.
    Levels,
}

/// `Mode::Choosing` with either list: the overlay exists while this state
/// does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Choosing;

impl ComputedStates for Choosing {
    type SourceStates = Mode;
    /// Switching lists isn't leaving the overlay.
    const ALLOW_SAME_STATE_TRANSITIONS: bool = false;

    fn compute(mode: Mode) -> Option<Self> {
        matches!(mode, Mode::Choosing(_)).then_some(Choosing)
    }
}

/// Whether a replay advances, only while `Mode::Replaying`.
#[derive(SubStates, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[source(Mode = Mode::Replaying)]
pub enum Replay {
    #[default]
    Running,
    Paused,
}

/// Whether a box is picked to be pushed, only while `Mode::Playing`; see
/// `PickedBox`.
#[derive(SubStates, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[source(Mode = Mode::Playing)]
pub enum Pick {
    #[default]
    Nothing,
    /// Every box that can be pushed has a label to type, see `labels`.
    Boxes,
    /// The cells the box can be pushed to are marked on the board.
    Box,
}
