//! The camera, which fits the board into the space the HUD leaves free, and
//! the UI scale, which follows the window size.

use super::{BOTTOM_BAR_HEIGHT, HudBar, RIGHT_PANEL_GAP, TOP_BAR_HEIGHT};
use crate::board::TILE_SIZE;
use crate::level::StaticLevel;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

/// The board's tile size in whole physical pixels, chosen by `fit_camera` so
/// tile edges and insets land exactly on pixels.
#[derive(Resource, Default, PartialEq)]
pub struct TilePixels(pub f32);

/// Free space around the board.
const BOARD_MARGIN: f32 = 16.0;

/// Small levels are enlarged up to this factor, not further.
const MAX_ZOOM: f32 = 2.0;

/// The window size the UI layout is designed for.
const DESIGN_SIZE: Vec2 = Vec2::new(800.0, 600.0);

const MAX_UI_SCALE: f32 = 3.0;

/// Scales the UI with the window, so text and bars stay readable on large
/// screens: by how many times the design size fits, in quarter steps, since
/// every new scale renders the fonts at new sizes.
pub fn scale_ui(window: Query<&Window, With<PrimaryWindow>>, mut ui_scale: ResMut<UiScale>) {
    let Ok(window) = window.single() else {
        return;
    };
    let scale = ui_scale_for(window.size());
    if ui_scale.0 != scale {
        ui_scale.0 = scale;
    }
}

fn ui_scale_for(window: Vec2) -> f32 {
    let fits = (window / DESIGN_SIZE).min_element();
    ((fits * 4.0).floor() / 4.0).clamp(1.0, MAX_UI_SCALE)
}

/// Scales and moves the camera so the level fills the space between the HUD
/// bars, for every level and window size.
pub fn fit_camera(
    static_lvl: If<Res<StaticLevel>>,
    window: Query<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    bars: Query<(&HudBar, &ComputedNode)>,
    mut camera: Query<(&mut Projection, &mut Transform), With<Camera2d>>,
    mut tile_pixels: ResMut<TilePixels>,
) {
    let (Ok(window), Ok((mut projection, mut transform))) = (window.single(), camera.single_mut())
    else {
        return;
    };
    let Projection::Orthographic(ortho) = projection.as_ref() else {
        return;
    };
    let current_scale = ortho.scale;

    // Heights of the bars in window pixels (not UI units, which `UiScale`
    // enlarges), falling back to their minimum before the first layout.
    let (mut top, mut bottom) = (TOP_BAR_HEIGHT * ui_scale.0, BOTTOM_BAR_HEIGHT * ui_scale.0);
    let margin = BOARD_MARGIN * ui_scale.0;
    // Width taken at the right by a side panel and its gap to the edge.
    let mut right = 0.0;
    for (bar, node) in &bars {
        let size = node.size() / window.scale_factor();
        match bar {
            HudBar::Top => top = top.max(size.y),
            HudBar::Bottom => bottom = bottom.max(size.y),
            HudBar::Right if size.x > 0.0 => right = size.x + RIGHT_PANEL_GAP * ui_scale.0,
            HudBar::Right => {}
        }
    }

    // Everything below is in physical pixels, so that tiles are a whole
    // number of them and their edges land exactly on pixels: otherwise the
    // gaps between tiles come out one or two pixels wide.
    let pixels = window.scale_factor();
    let (width, height) = (static_lvl.width as f32, static_lvl.height as f32);
    let free_width = ((window.width() - right - 2.0 * margin) * pixels).max(1.0);
    let free_height = ((window.height() - top - bottom - 2.0 * margin) * pixels).max(1.0);
    let tile = (free_width / width)
        .min(free_height / height)
        .min(TILE_SIZE * MAX_ZOOM * pixels)
        .floor()
        .max(1.0);
    // Physical pixels per world unit, and world units per window pixel.
    let zoom = tile / TILE_SIZE;
    let scale = pixels / zoom;

    // The level is centered on the origin. The camera centers it between the
    // bars instead of in the whole window, moved by less than a pixel so the
    // board's top left corner falls on one.
    let (window_width, window_height) = (
        window.physical_width() as f32,
        window.physical_height() as f32,
    );
    let left = window_width / 2.0 - width * tile / 2.0;
    // Centered left of a side panel, on a whole pixel.
    let x = (left - (left - right * pixels / 2.0).floor()) / zoom;
    let centered_y = (top - bottom) / 2.0 * pixels;
    let board_top = (window_height / 2.0 - height * tile / 2.0 + centered_y).round();
    let y = (board_top - window_height / 2.0 + height * tile / 2.0) / zoom;

    // Only write on change, so change detection stays quiet.
    if current_scale != scale
        && let Projection::Orthographic(ortho) = projection.as_mut()
    {
        ortho.scale = scale;
    }
    if transform.translation.x != x || transform.translation.y != y {
        transform.translation.x = x;
        transform.translation.y = y;
    }
    tile_pixels.set_if_neq(TilePixels(tile));
}

pub fn spawn_camera(mut commands: Commands) {
    commands.spawn(Camera2d);
}

#[cfg(test)]
mod tests {
    use super::ui_scale_for;
    use bevy::math::Vec2;

    #[test]
    fn ui_scales_in_quarter_steps() {
        assert_eq!(ui_scale_for(Vec2::new(800.0, 600.0)), 1.0);
        // Never smaller than designed, never larger than 3x.
        assert_eq!(ui_scale_for(Vec2::new(640.0, 480.0)), 1.0);
        assert_eq!(ui_scale_for(Vec2::new(7680.0, 4320.0)), 3.0);
        // 2560x1440 minus window decorations: the height decides.
        assert_eq!(ui_scale_for(Vec2::new(2560.0, 1400.0)), 2.25);
        // A wide but low window stays small.
        assert_eq!(ui_scale_for(Vec2::new(2560.0, 700.0)), 1.0);
    }
}
