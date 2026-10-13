use bevy::math::IVec2;
use bevy::prelude::{Component, Deref, DerefMut};

#[derive(Component)]
pub struct Player;

#[derive(Component)]
pub struct Goal;

#[derive(Component)]
pub struct BoxTile;

#[derive(Component)]
pub struct HudText;

#[derive(Component)]
pub struct ProgressText;

#[derive(Component)]
pub struct SolverText;

/// The grid of key hints in the bottom bar, filled for the current mode.
#[derive(Component)]
pub struct KeyHints;

/// A HUD bar; the board is fitted into the space they leave free.
#[derive(Component)]
pub enum HudBar {
    Top,
    Bottom,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash, Deref, DerefMut, Default)]
pub struct GridPos(pub IVec2);

#[derive(Component)]
pub struct LevelRoot;

#[derive(Component)]
pub struct LevelInfoText;

/// How far a board sprite stays inside its cell on each side, in 48ths of a
/// tile (`TILE_SIZE`, the board's design size). The actual inset is rounded
/// to whole pixels at the current zoom, see `fit_tile_sprites`.
#[derive(Component, Clone, Copy)]
pub struct Inset(pub f32);
