//! Linear conflicts: pairs of boxes in each other's only way to the goals,
//! framed together in a bracket with the 2 pushes they add.

use super::matching::{Count, spawn_count, tile_exit};
use super::panel::Status;
use super::{Drawn, Layer, Layers, PositionAnalysis};
use crate::board::{Grid, TILE_SIZE, Z_BOX};
use crate::hud::camera::TilePixels;
use crate::level::{LevelRoot, StaticLevel};
use crate::look::palette::{CONFLICT_COLOR, LABEL_COLOR};
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevyban_core::Pos;
use std::f32::consts::FRAC_PI_2;

/// Marks a conflict on the board: a bracket or its count.
#[derive(Component)]
pub(super) struct ConflictMark;

/// The bracket's inset from the pair's tiles, line width and corner radius,
/// in 48ths of a tile; and the narrowest line, in physical pixels.
const INSET_OF_48: f32 = 2.0;
const LINE_OF_48: f32 = 2.5;
const RADIUS_OF_48: f32 = 10.0;
const MIN_LINE_WIDTH: f32 = 1.5;

/// Segments per rounded corner.
const CORNER_SEGMENTS: usize = 6;

/// The outline of a rectangle of `size` with rounded corners, centered on
/// the origin: `width` wide, inside `size`, with corners of `radius` on the
/// outside.
fn rounded_outline(size: Vec2, radius: f32, width: f32) -> Mesh {
    // Both edges follow the same corner arcs, the inner one `width` closer
    // to each corner's center, so point i of one faces point i of the other.
    let half = size / 2.0;
    let centers = [
        Vec2::new(half.x - radius, half.y - radius),
        Vec2::new(-(half.x - radius), half.y - radius),
        Vec2::new(-(half.x - radius), -(half.y - radius)),
        Vec2::new(half.x - radius, -(half.y - radius)),
    ];
    let mut positions = Vec::new();
    for (corner, center) in centers.into_iter().enumerate() {
        for step in 0..=CORNER_SEGMENTS {
            let angle = (corner as f32 + step as f32 / CORNER_SEGMENTS as f32) * FRAC_PI_2;
            let direction = Vec2::from_angle(angle);
            let outer = center + direction * radius;
            let inner = center + direction * (radius - width);
            positions.push(outer.extend(0.0).to_array());
            positions.push(inner.extend(0.0).to_array());
        }
    }
    let points = positions.len() as u32 / 2;
    let mut indices = Vec::new();
    for i in 0..points {
        let (outer, inner) = (2 * i, 2 * i + 1);
        let (next_outer, next_inner) = (2 * ((i + 1) % points), 2 * ((i + 1) % points) + 1);
        indices.extend([outer, next_outer, next_inner, outer, next_inner, inner]);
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

/// Where a bracket of `size` around `center` puts its count: the middle of
/// its first side, in order of preference, that keeps clear of `taken`
/// spots, e.g. the matching's counts. The long sides come first: top and
/// bottom of a pair in a row, right and left of a pair in a column.
fn count_spot(center: Vec2, size: Vec2, taken: &[Vec2]) -> Vec2 {
    let (top, bottom) = (Vec2::new(0.0, size.y / 2.0), Vec2::new(0.0, -size.y / 2.0));
    let (right, left) = (Vec2::new(size.x / 2.0, 0.0), Vec2::new(-size.x / 2.0, 0.0));
    let sides = if size.x >= size.y {
        vec![top, bottom]
    } else {
        vec![right, left, top, bottom]
    };
    let clear = |spot: Vec2| taken.iter().all(|t| t.distance(spot) >= TILE_SIZE / 2.0);
    sides
        .iter()
        .map(|&side| center + side)
        .find(|&spot| clear(spot))
        .unwrap_or(center + sides[0])
}

/// The level's root, the tile size in physical pixels, the conflicts that
/// are drawn and where the matching's counts are.
type Drawing = (Option<Entity>, f32, Vec<[Pos; 2]>, Vec<(Pos, Pos)>);

/// Frames each conflicting pair in a bracket around both tiles, with "+2" on
/// a side, see `count_spot`. Like the matching, the marks follow the tile
/// size, so they're rebuilt when it changes.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_conflicts(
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
    let shown = if layers.is_on(Layer::Conflicts) {
        position.conflicts.clone()
    } else {
        Vec::new()
    };
    // The matching's counts are where its lines leave the boxes' tiles.
    let lines: Vec<(Pos, Pos)> = match &position.matching {
        Some(matching) if layers.is_on(Layer::Matching) && !shown.is_empty() => matching
            .pairs
            .iter()
            .filter(|pair| pair.pushes > 0)
            .map(|pair| (pair.box_at, pair.goal))
            .collect(),
        _ => Vec::new(),
    };
    let tile = tile_pixels.0;
    // A new level has a new root, whose marks are drawn anew.
    if !drawn.update((root.single().ok(), tile, shown.clone(), lines.clone())) {
        return;
    }
    commands.despawn_all::<With<ConflictMark>>();
    let Ok(root) = root.single() else {
        return;
    };
    if shown.is_empty() || tile <= 0.0 {
        return;
    }
    let pixels = window.scale_factor();
    let grid = Grid::of(&static_lvl);
    let per_48 = TILE_SIZE / 48.0;
    let inset = INSET_OF_48 * per_48;
    let width = (tile * LINE_OF_48 / 48.0).max(MIN_LINE_WIDTH) * TILE_SIZE / tile;
    let color = materials.add(CONFLICT_COLOR);
    let counts: Vec<Vec2> = lines
        .iter()
        .map(|&(from, to)| tile_exit(grid.center(from), grid.center(to)))
        .collect();
    commands.entity(root).with_children(|board| {
        for [a, b] in shown {
            let (a, b) = (grid.center(a), grid.center(b));
            let center = (a + b) / 2.0;
            let size = (a - b).abs() + Vec2::splat(TILE_SIZE - 2.0 * inset);
            let outline = rounded_outline(size, RADIUS_OF_48 * per_48, width);
            // Around the crates, which it doesn't touch, but under the
            // count and the walls.
            board.spawn((
                ConflictMark,
                Mesh2d(meshes.add(outline)),
                MeshMaterial2d(color.clone()),
                Transform::from_translation(center.extend(Z_BOX - 0.1)),
            ));
            let count = Count {
                text: "+2".to_owned(),
                at: count_spot(center, size, &counts),
                frame: color.clone(),
                fill: color.clone(),
                color: LABEL_COLOR,
            };
            spawn_count(board, ConflictMark, count, tile, pixels, &mut meshes);
        }
    });
}

pub(super) fn conflicts_status(conflicts: &[[Pos; 2]]) -> Status {
    if conflicts.is_empty() {
        Status {
            head: "No linear conflicts".to_owned(),
            detail: None,
            body: "Boxes side by side that block each other's way to the goals show up here.",
            color: CONFLICT_COLOR,
            deadlock: false,
        }
    } else {
        Status {
            head: format!("Linear conflicts: +{} pushes", 2 * conflicts.len()),
            detail: None,
            body: "Boxes in a pink bracket block each other's only way to the goals. One has to step aside first, which takes 2 more pushes.",
            color: CONFLICT_COLOR,
            deadlock: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{count_spot, rounded_outline};
    use crate::board::TILE_SIZE;
    use bevy::math::Vec2;

    #[test]
    fn counts_go_on_the_first_free_side() {
        let center = Vec2::ZERO;
        let column = Vec2::new(TILE_SIZE, 2.0 * TILE_SIZE);
        let right = Vec2::new(TILE_SIZE / 2.0, 0.0);
        assert_eq!(count_spot(center, column, &[]), right);
        // A match count on the right side moves it to the left.
        assert_eq!(count_spot(center, column, &[right]), -right);
        // A pair in a row prefers its top.
        let row = Vec2::new(2.0 * TILE_SIZE, TILE_SIZE);
        assert_eq!(
            count_spot(center, row, &[]),
            Vec2::new(0.0, TILE_SIZE / 2.0)
        );
    }
    use bevy::mesh::{Mesh, VertexAttributeValues};

    #[test]
    fn the_outline_stays_inside_its_size_and_keeps_its_width() {
        let size = Vec2::new(90.0, 40.0);
        let mesh = rounded_outline(size, 10.0, 2.5);
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("no positions");
        };
        let eps = 1e-4;
        for p in positions {
            assert!(p[0].abs() <= size.x / 2.0 + eps && p[1].abs() <= size.y / 2.0 + eps);
        }
        // Outer and inner points alternate, `width` apart.
        for pair in positions.chunks(2) {
            let d = Vec2::new(pair[0][0] - pair[1][0], pair[0][1] - pair[1][1]).length();
            assert!((d - 2.5).abs() < eps, "{d}");
        }
        // The straight sides reach the edges.
        let max_x = positions.iter().map(|p| p[0]).fold(f32::MIN, f32::max);
        assert!((max_x - size.x / 2.0).abs() < eps);
    }
}
