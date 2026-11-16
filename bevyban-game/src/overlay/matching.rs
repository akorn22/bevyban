//! The box-goal matching: lines from boxes to their goals, with pushes, and
//! the lower bound they add up to.

use super::panel::Status;
use super::{Drawn, Layer, Layers, PositionAnalysis};
use crate::board::{Grid, TILE_SIZE, Z_WALL};
use crate::hud::camera::TilePixels;
use crate::hud::hints::KEYCAP_TEXT_DROP;
use crate::hud::{ADVANCE_OF_FONT, LINE_OF_FONT};
use crate::level::{LevelRoot, StaticLevel};
use crate::look::palette::{LABEL_COLOR, MATCH_COLOR, MATCH_FRAME_COLOR};
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::window::PrimaryWindow;
use bevyban_core::Pos;
use bevyban_solver::analysis::Matching;
use std::f32::consts::FRAC_PI_2;

/// Marks the matching on the board: a line, a ring or a count.
#[derive(Component)]
pub(super) struct MatchMark;

/// The lines' and rings' width in 48ths of a tile, and the narrowest they
/// get, in physical pixels.
const LINE_OF_48: f32 = 2.0;
const MIN_LINE_WIDTH: f32 = 1.5;

/// The lines' dashes and the gaps between them, in line widths.
const DASH_OF_LINE: f32 = 3.0;
const GAP_OF_LINE: f32 = 2.5;

/// The rings' radius, to the middle of their line.
const RING_RADIUS: f32 = 0.12 * TILE_SIZE;

/// A dashed line from `from` to `to`, `width` wide, starting with a dash; the
/// last one is cut short at `to`. All in world units.
fn dashed_line(from: Vec2, to: Vec2, width: f32) -> Mesh {
    let along = (to - from).normalize_or_zero();
    let across = along.perp() * width / 2.0;
    let length = from.distance(to);
    let (dash, period) = (DASH_OF_LINE * width, (DASH_OF_LINE + GAP_OF_LINE) * width);
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let mut start = 0.0;
    while start < length {
        let (a, b) = (
            from + along * start,
            from + along * (start + dash).min(length),
        );
        let first = positions.len() as u32;
        positions.extend(
            [a - across, b - across, b + across, a + across].map(|p| p.extend(0.0).to_array()),
        );
        indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        start += period;
    }
    let normals = vec![[0.0, 0.0, 1.0]; positions.len()];
    let uvs = vec![[0.0, 0.0]; positions.len()];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices))
}

/// The counts' font size in 48ths of a tile, and the smallest size they
/// get: unlike the distances, a count is worth reading on a small board.
const FONT_OF_48: f32 = 12.0;
const MIN_FONT_SIZE: f32 = 8.0;

/// A count's frame height in font sizes; the frame is at least as wide.
const FRAME_OF_FONT: f32 = 1.6;

/// The frame's padding left and right of the count, in font sizes.
const PADDING_OF_FONT: f32 = 0.35;

/// The size of a count's frame, a pill, for a tile size in physical pixels.
/// The frame is in whole physical pixels, even ones so that its edges are on
/// pixels around a center on a tile edge.
pub(super) struct CountFrame {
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
    pub(super) fn new(count: &str, tile: f32, pixels: f32) -> Self {
        let font_size = (tile / pixels * FONT_OF_48 / 48.0)
            .round()
            .max(MIN_FONT_SIZE);
        let font = font_size * pixels;
        let even = |length: f32| (length / 2.0).round() * 2.0;
        let border = (tile / 48.0).round().max(1.0);
        let height = even(font * FRAME_OF_FONT);
        let text = Vec2::new(count.chars().count() as f32 * ADVANCE_OF_FONT, LINE_OF_FONT) * font;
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
pub(super) fn tile_exit(from: Vec2, to: Vec2) -> Vec2 {
    let along = to - from;
    from + along * (TILE_SIZE / 2.0) / along.x.abs().max(along.y.abs())
}

/// The level's root, the tile size in physical pixels and the matching that
/// is drawn.
type Drawing = (Option<Entity>, f32, Option<Matching>);

/// Draws a dashed line from each box off its goal to its matched goal, from
/// the box's center to a ring on the goal, and puts the line's push count,
/// framed, where it leaves the box's tile. The marks are on the board, so
/// the camera moves them with it, but they follow the tile size, so they're
/// rebuilt when it changes.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_matching(
    layers: Res<Layers>,
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    tile_pixels: Res<TilePixels>,
    window: Query<&Window, With<PrimaryWindow>>,
    root: Query<Entity, With<LevelRoot>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut drawn: Local<Drawn<Drawing>>,
    mut commands: Commands,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let shown = position
        .matching
        .clone()
        .filter(|_| layers.is_on(Layer::Matching));
    // A new level has a new root, whose marks are drawn anew.
    let tile = tile_pixels.0;
    if !drawn.update((root.single().ok(), tile, shown.clone())) {
        return;
    }
    commands.despawn_all::<With<MatchMark>>();
    let (Some(matching), Ok(root)) = (shown, root.single()) else {
        return;
    };
    let pixels = window.scale_factor();
    let grid = Grid::of(&static_lvl);
    let center = |cell: Pos| grid.center(cell);
    let line_color = materials.add(MATCH_COLOR);
    let frame_color = materials.add(MATCH_FRAME_COLOR);
    let fill_color = materials.add(LABEL_COLOR);
    let width = (tile * LINE_OF_48 / 48.0).max(MIN_LINE_WIDTH) * TILE_SIZE / tile;
    let ring = meshes.add(Annulus::new(
        RING_RADIUS - width / 2.0,
        RING_RADIUS + width / 2.0,
    ));
    commands.entity(root).with_children(|board| {
        for pair in matching.pairs.iter().filter(|pair| pair.pushes > 0) {
            let (from, to) = (center(pair.box_at), center(pair.goal));
            let end = to - (to - from).normalize() * RING_RADIUS;
            // Above walls, as they cross them, but under the counts.
            board.spawn((
                MatchMark,
                // Dashed from the ring, so the line always touches it.
                Mesh2d(meshes.add(dashed_line(end, from, width))),
                MeshMaterial2d(line_color.clone()),
                Transform::from_xyz(0.0, 0.0, Z_WALL + 0.55),
            ));
            board.spawn((
                MatchMark,
                Mesh2d(ring.clone()),
                MeshMaterial2d(line_color.clone()),
                Transform::from_translation(to.extend(Z_WALL + 0.55)),
            ));
            let count = Count {
                text: pair.pushes.to_string(),
                at: tile_exit(from, to),
                frame: frame_color.clone(),
                fill: fill_color.clone(),
                color: MATCH_COLOR,
            };
            spawn_count(board, MatchMark, count, tile, pixels, &mut meshes);
        }
    });
}

/// A count to put on the board in a pill: its text, center and colours.
pub(super) struct Count {
    pub(super) text: String,
    pub(super) at: Vec2,
    pub(super) frame: Handle<ColorMaterial>,
    pub(super) fill: Handle<ColorMaterial>,
    pub(super) color: Color,
}

/// Spawns `count` in a pill sized for the tile size, marked with `mark`.
pub(super) fn spawn_count(
    board: &mut ChildSpawnerCommands,
    mark: impl Component,
    count: Count,
    tile: f32,
    pixels: f32,
    meshes: &mut Assets<Mesh>,
) {
    let frame = CountFrame::new(&count.text, tile, pixels);
    let fill = frame.size - 2.0 * frame.border;
    // Text is drawn at window pixels per unit, so it's scaled down by the
    // camera's zoom to keep one texel per physical pixel.
    let text_scale = Vec3::splat(frame.per_pixel * pixels);
    board
        .spawn((
            mark,
            Mesh2d(meshes.add(CountFrame::pill(frame.size))),
            MeshMaterial2d(count.frame),
            // Above walls, as it can stick out of a box's tile.
            Transform::from_translation(count.at.extend(Z_WALL + 0.6)),
        ))
        .with_children(|pill| {
            pill.spawn((
                Mesh2d(meshes.add(CountFrame::pill(fill))),
                MeshMaterial2d(count.fill),
                Transform::from_xyz(0.0, 0.0, 0.01),
            ));
            pill.spawn((
                Text2d::new(count.text),
                TextFont {
                    font_size: FontSize::Px(frame.font_size),
                    ..default()
                },
                TextColor(count.color),
                Anchor::TOP_LEFT,
                Transform::from_translation(frame.text_at.extend(0.02)).with_scale(text_scale),
            ));
        });
}

pub(super) fn matching_status(matching: Option<&Matching>) -> Status {
    match matching {
        Some(matching) => Status {
            head: format!("Pushes to go: at least {}", matching.lower_bound),
            detail: (matching.lower_bound > matching.matched).then(|| {
                format!(
                    "{} matched + {} for conflicts",
                    matching.matched,
                    matching.lower_bound - matching.matched
                )
            }),
            body: "Each box counted to the goal it's matched with, going around settled boxes, plus 2 for each linear conflict.",
            color: MATCH_COLOR,
            deadlock: false,
        },
        None => Status {
            head: "Deadlock: no matching".to_owned(),
            detail: None,
            body: "The boxes can't all get onto goals of their own. Undo to get out.",
            color: MATCH_COLOR,
            deadlock: true,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{CountFrame, dashed_line, tile_exit};
    use crate::board::TILE_SIZE;
    use bevy::math::Vec2;
    use bevy::mesh::{Mesh, VertexAttributeValues};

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
    fn dashes_start_at_one_end_and_stop_at_the_other() {
        let width = 2.0;
        let (from, to) = (Vec2::new(0.0, 0.0), Vec2::new(36.0, 0.0));
        let mesh = dashed_line(from, to, width);
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("no positions");
        };
        // A dash and a gap are 11 long: 4 dashes, the last one cut to 3.
        assert_eq!(positions.len(), 4 * 4);
        let xs: Vec<f32> = positions.iter().map(|p| p[0]).collect();
        assert_eq!(xs.iter().cloned().fold(f32::INFINITY, f32::min), 0.0);
        assert_eq!(xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max), 36.0);
        assert!(positions.iter().all(|p| p[1].abs() == width / 2.0));
    }

    #[test]
    fn single_digits_get_a_round_frame() {
        let frame = CountFrame::new("5", 96.0, 1.0);
        assert_eq!(frame.size.x, frame.size.y);
    }
}
