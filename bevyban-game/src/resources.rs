use bevy::prelude::Resource;

/// The board's tile size in whole physical pixels, chosen by `fit_camera` so
/// tile edges and insets land exactly on pixels.
#[derive(Resource, Default, PartialEq)]
pub struct TilePixels(pub f32);
