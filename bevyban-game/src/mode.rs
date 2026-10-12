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
    /// A found solution is played back step by step, see `Solution`.
    Replaying,
}

/// Whether a replay advances, only while `Mode::Replaying`.
#[derive(SubStates, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[source(Mode = Mode::Replaying)]
pub enum Replay {
    #[default]
    Running,
    Paused,
}
