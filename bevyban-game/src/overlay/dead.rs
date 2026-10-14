//! Dead squares: floor a box can never get from onto a goal, hatched.

use super::panel::Status;
use super::{Drawn, Layer, Layers, LevelAnalysis};
use crate::components::LevelRoot;
use crate::grid_to_world;
use crate::look::{DEAD_COLOR, DEAD_HATCH_COLOR, FLOOR_INSET, Shape, square};
use crate::resources::{StaticLevel, TilePixels};
use crate::spawner::Z_FLOOR;
use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevyban_core::Pos;
use bevyban_solver::analysis::Analysis;

/// The hatching that marks dead squares, made for the tile size in whole
/// pixels so its lines stay sharp.
#[derive(Resource)]
pub struct Hatch(Handle<Image>);

pub(super) fn setup_hatch(mut images: ResMut<Assets<Image>>, mut commands: Commands) {
    commands.insert_resource(Hatch(images.add(hatch_image(1))));
}

/// Makes the hatching for a new tile size. It gets a new handle, which the
/// marks switch to: an image replaced under its old handle kept showing at
/// its old size, stretched (seen in Bevy 0.20.0-rc.2).
pub(super) fn fit_hatch(
    tile_pixels: Res<TilePixels>,
    mut hatch: ResMut<Hatch>,
    mut images: ResMut<Assets<Image>>,
    mut marks: Query<&mut Sprite, With<DeadMark>>,
) {
    let tile = tile_pixels.0;
    if !tile_pixels.is_changed() || tile <= 0.0 {
        return;
    }
    let size = square(tile, FLOOR_INSET).width as u32;
    hatch.0 = images.add(hatch_image(size));
    for mut sprite in &mut marks {
        sprite.image = hatch.0.clone();
    }
}

/// A square of `size` pixels with diagonal stripes 2 pixels wide every 7
/// at a 48-pixel tile, scaled to the tile and rounded to whole pixels.
fn hatch_image(size: u32) -> Image {
    let tile = size as f32 * 48.0 / 46.0;
    let period = ((tile * 7.0 / 48.0).round() as u32).max(4);
    let width = ((tile * 2.0 / 48.0).round() as u32).max(1);
    let stripe = DEAD_HATCH_COLOR.to_srgba().to_u8_array();
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let on = (x + y) % period < width;
            data.extend_from_slice(if on { &stripe } else { &[0; 4] });
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::nearest();
    image
}

/// Marks a dead square on the board.
#[derive(Component)]
pub(super) struct DeadMark;

#[allow(clippy::too_many_arguments)]
pub(super) fn show_dead_squares(
    layers: Res<Layers>,
    analysis: Res<LevelAnalysis>,
    static_lvl: Res<StaticLevel>,
    hatch: Res<Hatch>,
    marks: Query<Entity, With<DeadMark>>,
    root: Query<Entity, With<LevelRoot>>,
    mut drawn: Local<Drawn<(Option<Entity>, bool)>>,
    mut commands: Commands,
) {
    // A new level has a new root, whose marks are drawn anew.
    let on = layers.is_on(Layer::DeadSquares);
    if !drawn.update((root.single().ok(), on)) {
        return;
    }
    for mark in &marks {
        commands.entity(mark).despawn();
    }
    let Ok(root) = root.single() else {
        return;
    };
    if !layers.is_on(Layer::DeadSquares) {
        return;
    }
    let (width, height) = (static_lvl.width, static_lvl.height);
    commands.entity(root).with_children(|board| {
        for cell in analysis.dead_squares() {
            board.spawn((
                DeadMark,
                Sprite::from_image(hatch.0.clone()),
                Shape::Square(FLOOR_INSET),
                // On the floor, under everything else.
                Transform::from_translation(grid_to_world(cell.0, width, height, Z_FLOOR + 0.2)),
            ));
        }
    });
}

pub(super) fn dead_squares_status(analysis: &Analysis, boxes: impl Iterator<Item = Pos>) -> Status {
    let dead: Vec<Pos> = analysis.dead_squares().collect();
    if boxes.into_iter().any(|cell| dead.contains(&cell)) {
        Status {
            head: "Deadlock: boxes on dead squares".to_owned(),
            body: "Boxes on hatched squares can never reach a goal. Undo to get out.",
            color: DEAD_COLOR,
            deadlock: true,
        }
    } else {
        Status {
            head: format!("Dead squares: {}", dead.len()),
            body: "Boxes on hatched squares can never reach a goal.",
            color: DEAD_COLOR,
            deadlock: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::hatch_image;

    #[test]
    fn hatching_fills_the_floor_square() {
        let image = hatch_image(46);
        assert_eq!(image.width(), 46);
        let data = image.data.as_ref().unwrap();
        let alpha: Vec<u8> = data.chunks(4).map(|pixel| pixel[3]).collect();
        // Stripes and gaps alternate along every row.
        assert!(alpha.iter().any(|&a| a > 0));
        assert!(alpha.contains(&0));
    }
}
