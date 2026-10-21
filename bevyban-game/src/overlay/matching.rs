//! The box-goal matching: lines from boxes to their goals, with pushes, and
//! the lower bound they add up to.

use super::panel::Status;
use super::{Drawn, Layer, Layers, PositionAnalysis};
use crate::board::{Grid, TILE_SIZE, Z_WALL};
use crate::hud::camera::TilePixels;
use crate::hud::hints::KEYCAP_TEXT_DROP;
use crate::level::{LevelRoot, StaticLevel};
use crate::look::palette::{LABEL_COLOR, MATCH_COLOR, MATCH_FRAME_COLOR};
use bevy::gizmos::config::{GizmoConfigGroup, GizmoConfigStore, GizmoLineStyle};
use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::window::PrimaryWindow;
use bevyban_core::Pos;
use bevyban_solver::analysis::Matching;
use std::f32::consts::FRAC_PI_2;

/// The dashed lines from boxes to their matched goals.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct MatchLines;

/// The small solid rings where those lines end.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct MatchRings;

/// Line widths follow the tile size, so the lines keep their weight.
pub(super) fn fit_match_gizmos(tile_pixels: Res<TilePixels>, mut store: ResMut<GizmoConfigStore>) {
    if !tile_pixels.is_changed() {
        return;
    }
    let width = (tile_pixels.0 / 24.0).max(1.5);
    let (lines, _) = store.config_mut::<MatchLines>();
    lines.line.width = width;
    lines.line.style = GizmoLineStyle::Dashed {
        gap_scale: 2.5,
        line_scale: 3.0,
    };
    let (rings, _) = store.config_mut::<MatchRings>();
    rings.line.width = width;
}

/// Draws a dashed line from each box off its goal to its matched goal,
/// from the box's center to a ring on the goal. Gizmos last one frame, so
/// this runs every frame. They're drawn over everything, so the line
/// leaves out the stretch under the count's frame.
pub(super) fn draw_matching(
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    tile_pixels: Res<TilePixels>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut lines: Gizmos<MatchLines>,
    mut rings: Gizmos<MatchRings>,
) {
    let (Some(matching), Ok(window)) = (&position.matching, window.single()) else {
        return;
    };
    let grid = Grid::of(&static_lvl);
    let center = |cell: Pos| grid.center(cell);
    let ring = 0.12 * TILE_SIZE;
    for pair in matching.pairs.iter().filter(|pair| pair.pushes > 0) {
        let (from, to) = (center(pair.box_at), center(pair.goal));
        let direction = (to - from).normalize();
        let end = to - direction * ring;
        let exit = tile_exit(from, to);
        let frame = CountFrame::new(pair.pushes, tile_pixels.0, window.scale_factor());
        let gap = direction * frame.reach(direction);
        // Each part only if it's still there around the frame.
        if (exit - gap - from).dot(direction) > 0.0 {
            lines.line_2d(from, exit - gap, MATCH_COLOR);
        }
        if (end - exit - gap).dot(direction) > 0.0 {
            lines.line_2d(exit + gap, end, MATCH_COLOR);
        }
        rings.circle_2d(Isometry2d::from_translation(to), ring, MATCH_COLOR);
    }
}

/// A push count and its frame on the board.
#[derive(Component)]
pub(super) struct MatchCountMark;

/// The counts' font size in 48ths of a tile, and the smallest size they
/// get: unlike the distances, a count is worth reading on a small board.
const FONT_OF_48: f32 = 12.0;
const MIN_FONT_SIZE: f32 = 8.0;

/// A count's frame height in font sizes; the frame is at least as wide.
const FRAME_OF_FONT: f32 = 1.6;

/// The frame's padding left and right of the count, in font sizes.
const PADDING_OF_FONT: f32 = 0.35;

/// How wide a digit is in font sizes: Fira Code's advance, 1200 of its
/// 1950 units per em. The font is monospaced, so a count's width is known
/// without laying it out.
const DIGIT_OF_FONT: f32 = 1200.0 / 1950.0;

/// A line of text's height in font sizes, Bevy's default `LineHeight`.
const LINE_OF_FONT: f32 = 1.2;

/// The size of a count's frame, a pill, for a tile size in physical pixels.
/// The frame is in whole physical pixels, even ones so that its edges are on
/// pixels around a center on a tile edge.
struct CountFrame {
    /// In window pixels, which text is laid out in.
    font_size: f32,
    /// World units per physical pixel.
    per_pixel: f32,
    /// In world units.
    size: Vec2,
    border: f32,
    /// Where the count's top left corner goes from the frame's center, on a
    /// whole pixel so the digits stay sharp. Like on keycaps, the count is
    /// moved down to center the digits.
    text_at: Vec2,
}

impl CountFrame {
    fn new(pushes: u32, tile: f32, pixels: f32) -> Self {
        let font_size = (tile / pixels * FONT_OF_48 / 48.0)
            .round()
            .max(MIN_FONT_SIZE);
        let font = font_size * pixels;
        let even = |length: f32| (length / 2.0).round() * 2.0;
        let border = (tile / 48.0).round().max(1.0);
        let height = even(font * FRAME_OF_FONT);
        let text = Vec2::new(
            pushes.to_string().len() as f32 * DIGIT_OF_FONT,
            LINE_OF_FONT,
        ) * font;
        let width = even(text.x + 2.0 * (PADDING_OF_FONT * font + border));
        let text_at = Vec2::new(-text.x / 2.0, text.y / 2.0 - font * KEYCAP_TEXT_DROP).round();
        let per_pixel = TILE_SIZE / tile;
        CountFrame {
            font_size,
            per_pixel,
            size: Vec2::new(width.max(height), height) * per_pixel,
            border: border * per_pixel,
            text_at: text_at * per_pixel,
        }
    }

    /// How far from its center the frame reaches in `direction`, a unit
    /// vector: where a ray from the center leaves the pill, the points
    /// within its radius of the straight middle part.
    fn reach(&self, direction: Vec2) -> f32 {
        let radius = self.size.y / 2.0;
        let half_length = self.size.x / 2.0 - radius;
        let (x, y) = (direction.x.abs(), direction.y.abs());
        // Out through the straight top or bottom edge...
        if y > 0.0 && radius / y * x <= half_length {
            return radius / y;
        }
        // ...or through a round end: |t * direction - (half_length, 0)| =
        // radius, solved for t.
        half_length * x + (radius * radius - half_length * half_length * y * y).sqrt()
    }

    /// A pill of `size`, lying down.
    fn pill(size: Vec2) -> Mesh {
        let radius = size.y / 2.0;
        Mesh::from(Capsule2d::new(radius, size.x - size.y))
            .rotated_by(Quat::from_rotation_z(FRAC_PI_2))
    }
}

/// Where the line from `from` to `to` leaves the tile centered on `from`.
/// Measured on the tile's square, not a circle, so the count always sits on
/// the box's tile edge, at a corner for diagonal lines.
fn tile_exit(from: Vec2, to: Vec2) -> Vec2 {
    let along = to - from;
    from + along * (TILE_SIZE / 2.0) / along.x.abs().max(along.y.abs())
}

/// The level's root, the tile size in physical pixels and the matching
/// whose counts are drawn.
type Counts = (Option<Entity>, f32, Option<Matching>);

/// Puts each line's push count, framed, where the line leaves the box's
/// tile. The counts are on the board, so the camera moves them with it, but
/// they follow the tile size, so they're rebuilt when it changes.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_match_counts(
    layers: Res<Layers>,
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    tile_pixels: Res<TilePixels>,
    window: Query<&Window, With<PrimaryWindow>>,
    marks: Query<Entity, With<MatchCountMark>>,
    root: Query<Entity, With<LevelRoot>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut drawn: Local<Drawn<Counts>>,
    mut commands: Commands,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let shown = position
        .matching
        .clone()
        .filter(|_| layers.is_on(Layer::Matching));
    // A new level has a new root, whose counts are drawn anew.
    let tile = tile_pixels.0;
    if !drawn.update((root.single().ok(), tile, shown.clone())) {
        return;
    }
    for mark in &marks {
        commands.entity(mark).despawn();
    }
    let (Some(matching), Ok(root)) = (shown, root.single()) else {
        return;
    };
    let pixels = window.scale_factor();
    let grid = Grid::of(&static_lvl);
    let center = |cell: Pos| grid.center(cell);
    let frame_color = materials.add(MATCH_FRAME_COLOR);
    let fill_color = materials.add(LABEL_COLOR);
    commands.entity(root).with_children(|board| {
        for pair in matching.pairs.iter().filter(|pair| pair.pushes > 0) {
            let frame = CountFrame::new(pair.pushes, tile, pixels);
            let at = tile_exit(center(pair.box_at), center(pair.goal));
            let fill = frame.size - 2.0 * frame.border;
            // Text is drawn at window pixels per unit, so it's scaled down by
            // the camera's zoom to keep one texel per physical pixel.
            let text_scale = Vec3::splat(frame.per_pixel * pixels);
            board
                .spawn((
                    MatchCountMark,
                    Mesh2d(meshes.add(CountFrame::pill(frame.size))),
                    MeshMaterial2d(frame_color.clone()),
                    // Above walls, as it can stick out of the box's tile.
                    Transform::from_translation(at.extend(Z_WALL + 0.6)),
                ))
                .with_children(|count| {
                    count.spawn((
                        Mesh2d(meshes.add(CountFrame::pill(fill))),
                        MeshMaterial2d(fill_color.clone()),
                        Transform::from_xyz(0.0, 0.0, 0.01),
                    ));
                    count.spawn((
                        Text2d::new(pair.pushes.to_string()),
                        TextFont {
                            font_size: FontSize::Px(frame.font_size),
                            ..default()
                        },
                        TextColor(MATCH_COLOR),
                        Anchor::TOP_LEFT,
                        Transform::from_translation(frame.text_at.extend(0.02))
                            .with_scale(text_scale),
                    ));
                });
        }
    });
}

pub(super) fn matching_status(matching: Option<&Matching>) -> Status {
    match matching {
        Some(matching) => Status {
            head: format!("Pushes to go: at least {}", matching.lower_bound),
            body: "Each box counted to the goal it's matched with, as if the other boxes weren't there.",
            color: MATCH_COLOR,
            deadlock: false,
        },
        None => Status {
            head: "Deadlock: no matching".to_owned(),
            body: "The boxes can't all get onto goals of their own. Undo to get out.",
            color: MATCH_COLOR,
            deadlock: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{CountFrame, tile_exit};
    use crate::board::TILE_SIZE;
    use bevy::math::Vec2;

    #[test]
    fn counts_sit_on_the_box_tile_edge() {
        let half = TILE_SIZE / 2.0;
        let from = Vec2::new(10.0, 20.0);
        // Straight lines leave through an edge's middle.
        let left = from + Vec2::new(-3.0, 0.0) * TILE_SIZE;
        assert_eq!(tile_exit(from, left), from + Vec2::new(-half, 0.0));
        // Diagonal ones through a corner.
        let up_left = from + Vec2::new(-2.0, 2.0) * TILE_SIZE;
        assert_eq!(tile_exit(from, up_left), from + Vec2::new(-half, half));
        // Others through the edge they cross, two to one here.
        let steep = from + Vec2::new(1.0, -2.0) * TILE_SIZE;
        assert_eq!(tile_exit(from, steep), from + Vec2::new(half / 2.0, -half));
    }

    #[test]
    fn lines_stop_at_the_count_frame() {
        // Two digits make the frame wider than high, with round ends.
        let frame = CountFrame::new(12, 96.0, 1.0);
        let (width, height) = (frame.size.x, frame.size.y);
        assert!(width > height);
        assert_eq!(frame.reach(Vec2::X), width / 2.0);
        assert_eq!(frame.reach(Vec2::NEG_Y), height / 2.0);
        // Steep lines leave through the flat side, shallow ones through a
        // round end, at the radius from its center.
        let steep = Vec2::new(0.1, 1.0).normalize();
        assert!((frame.reach(steep) * steep.y - height / 2.0).abs() < 1e-4);
        let shallow = Vec2::new(1.0, 0.2).normalize();
        let end = Vec2::new(width / 2.0 - height / 2.0, 0.0);
        let distance = (frame.reach(shallow) * shallow - end).length();
        assert!((distance - height / 2.0).abs() < 1e-4);
    }

    #[test]
    fn single_digits_get_a_round_frame() {
        let frame = CountFrame::new(5, 96.0, 1.0);
        assert_eq!(frame.size.x, frame.size.y);
    }
}
