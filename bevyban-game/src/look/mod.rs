//! How the board looks: its colours, see `palette`, the shapes it is drawn
//! with, see `shapes`, and the pieces that change with the position, see
//! `pieces`.

pub mod palette;
pub mod pieces;
pub mod shapes;

use crate::hud::camera::fit_camera;
use bevy::prelude::*;
use pieces::{color_goals, face_player, fit_player_shape, setup_player_shape};
use shapes::fit_shapes;

pub struct LookPlugin;

impl Plugin for LookPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup_player_shape).add_systems(
            Update,
            (
                (fit_shapes, fit_player_shape).after(fit_camera),
                (color_goals, face_player),
            ),
        );
    }
}
