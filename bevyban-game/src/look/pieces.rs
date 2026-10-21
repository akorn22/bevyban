//! The pieces on the board that change with the position: goals, which turn
//! green under a box, and the player block, which faces where it last went.

use super::palette::{
    FILLED_GOAL_COLOR, FILLED_GOAL_TINT_COLOR, GOAL_COLOR, GOAL_TINT_COLOR, PLAYER_EYE_COLOR,
    PLAYER_OUTLINE_COLOR, PLAYER_SIDE_COLOR, PLAYER_TOP_COLOR, SHADOW_COLOR,
};
use super::shapes::player_outline;
use crate::board::TILE_SIZE;
use crate::hud::camera::TilePixels;
use crate::level::{History, StaticLevel};
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::sprite_render::AlphaMode2d;
use bevyban_core::Pos;
use std::f32::consts::FRAC_PI_2;

/// The player block, in shares of a tile: half its width, its corner radius,
/// and the height of its side face.
const PLAYER_HALF: f32 = 0.28;
const PLAYER_CORNER: f32 = 0.12;
const PLAYER_HEIGHT: f32 = 0.14;

/// Marker for a goal, with its cell, so it turns green under a box.
#[derive(Component)]
pub struct GoalAt(pub Pos);

/// Gives goals their colours: green with a box on them, yellow without.
pub fn color_goals(
    history: If<Res<History>>,
    mut goals: Query<(&GoalAt, &mut Sprite, &Children)>,
    mut arms: Query<&mut Sprite, Without<GoalAt>>,
) {
    let state = history.current();
    for (goal, mut tint, children) in &mut goals {
        let filled = state.has_box(goal.0);
        let (color, tint_color) = if filled {
            (FILLED_GOAL_COLOR, FILLED_GOAL_TINT_COLOR)
        } else {
            (GOAL_COLOR, GOAL_TINT_COLOR)
        };
        if tint.color != tint_color {
            tint.color = tint_color;
        }
        for &child in children {
            if let Ok(mut arm) = arms.get_mut(child)
                && arm.color != color
            {
                arm.color = color;
            }
        }
    }
}

/// The player block's meshes and materials. The outline meshes depend on
/// the zoom, see `fit_player_shape`.
#[derive(Resource)]
pub struct PlayerShape {
    pub shadow: Handle<Mesh>,
    pub outline: Handle<Mesh>,
    pub fill: Handle<Mesh>,
    pub eye: Handle<Mesh>,
    pub shadow_color: Handle<ColorMaterial>,
    pub outline_color: Handle<ColorMaterial>,
    pub side_color: Handle<ColorMaterial>,
    pub top_color: Handle<ColorMaterial>,
    pub eye_color: Handle<ColorMaterial>,
}

/// Marker for one of the player's eyes: -1 for the left one, 1 for the
/// right one, seen in the direction the player faces.
#[derive(Component)]
pub struct Eye(pub f32);

pub fn setup_player_shape(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    let shadow_color = materials.add(ColorMaterial {
        color: SHADOW_COLOR,
        alpha_mode: AlphaMode2d::Blend,
        ..default()
    });
    let mut color = |color: Color| materials.add(color);
    commands.insert_resource(PlayerShape {
        shadow: meshes.add(Ellipse::new(0.3 * TILE_SIZE, 0.09 * TILE_SIZE)),
        outline: meshes.add(rounded_rect(Vec2::ONE, 0.0)),
        fill: meshes.add(rounded_rect(Vec2::ONE, 0.0)),
        eye: meshes.add(Circle::new(0.045 * TILE_SIZE)),
        outline_color: color(PLAYER_OUTLINE_COLOR),
        side_color: color(PLAYER_SIDE_COLOR),
        top_color: color(PLAYER_TOP_COLOR),
        eye_color: color(PLAYER_EYE_COLOR),
        shadow_color,
    });
}

/// Rebuilds the player's block for the tile size in `TilePixels`, so its
/// outline is a whole number of pixels wide.
pub fn fit_player_shape(
    tile_pixels: Res<TilePixels>,
    shape: Res<PlayerShape>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let tile = tile_pixels.0;
    if !tile_pixels.is_changed() || tile <= 0.0 {
        return;
    }
    let (half, corner) = (PLAYER_HALF * TILE_SIZE, PLAYER_CORNER * TILE_SIZE);
    let outline = player_outline(tile) * TILE_SIZE / tile;
    meshes
        .insert(shape.fill.id(), rounded_rect(Vec2::splat(half), corner))
        .expect("the player's mesh handle is valid");
    meshes
        .insert(
            shape.outline.id(),
            rounded_rect(Vec2::splat(half + outline), corner + outline),
        )
        .expect("the player's mesh handle is valid");
}

/// The player's parts, as children of the player at its cell's centre: the
/// shadow, the side face (outline, fill), the top face (outline, fill) and
/// the eyes, back to front.
pub fn spawn_player_parts(player: &mut ChildSpawnerCommands, shape: &PlayerShape) {
    let height = PLAYER_HEIGHT * TILE_SIZE;
    // The top face is raised by the block's height above the side face.
    let top = height / 2.0 - 0.02 * TILE_SIZE;
    let side = top - height;
    let parts = [
        (&shape.shadow, &shape.shadow_color, -0.29 * TILE_SIZE),
        (&shape.outline, &shape.outline_color, side),
        (&shape.fill, &shape.side_color, side),
        (&shape.outline, &shape.outline_color, top),
        (&shape.fill, &shape.top_color, top),
    ];
    for (z, (mesh, material, y)) in parts.into_iter().enumerate() {
        player.spawn((
            Mesh2d(mesh.clone()),
            MeshMaterial2d(material.clone()),
            Transform::from_xyz(0.0, y, 0.01 * (z + 1) as f32),
        ));
    }
    for side in [-1.0, 1.0] {
        player.spawn((
            Eye(side),
            Mesh2d(shape.eye.clone()),
            MeshMaterial2d(shape.eye_color.clone()),
            Transform::from_xyz(0.0, top, 0.06),
        ));
    }
}

/// Turns the player's eyes the way it last moved, down at the start.
pub fn face_player(
    static_lvl: If<Res<StaticLevel>>,
    history: If<Res<History>>,
    mut eyes: Query<(&Eye, &mut Transform)>,
) {
    if !history.is_changed() {
        return;
    }
    let width = static_lvl.0.width as isize;
    let moved = history.previous().map_or(0, |previous| {
        history.current().player.0 as isize - previous.player.0 as isize
    });
    // World y points up, so moving down a row is -y.
    let facing = match moved {
        1 => Vec2::X,
        -1 => Vec2::NEG_X,
        m if m == -width => Vec2::Y,
        _ => Vec2::NEG_Y,
    };
    let across = Vec2::new(-facing.y, facing.x);
    let top = PLAYER_HEIGHT * TILE_SIZE / 2.0 - 0.02 * TILE_SIZE;
    for (eye, mut transform) in &mut eyes {
        let at = Vec2::new(0.0, top) + (facing * 0.08 + across * eye.0 * 0.09) * TILE_SIZE;
        if transform.translation.xy() != at {
            transform.translation.x = at.x;
            transform.translation.y = at.y;
        }
    }
}

/// A rectangle with rounded corners, `half` from its centre to each side, as
/// a fan around its centre.
pub fn rounded_rect(half: Vec2, corner: f32) -> Mesh {
    const STEPS: usize = 8;
    let corner = corner.min(half.min_element());
    let inner = half - corner;
    let mut positions = vec![[0.0, 0.0, 0.0]];
    // Counter-clockwise from the top right corner.
    for (k, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
        .into_iter()
        .enumerate()
    {
        for step in 0..=STEPS {
            let angle = (k as f32 + step as f32 / STEPS as f32) * FRAC_PI_2;
            positions.push([
                sx * inner.x + corner * angle.cos(),
                sy * inner.y + corner * angle.sin(),
                0.0,
            ]);
        }
    }
    let rim = positions.len() as u32 - 1;
    let mut indices = Vec::new();
    for i in 1..=rim {
        indices.extend([0, i, i % rim + 1]);
    }
    let normals = vec![[0.0, 0.0, 1.0]; positions.len()];
    let uvs: Vec<[f32; 2]> = positions
        .iter()
        .map(|[x, y, _]| {
            [
                0.5 + x / (2.0 * half.x.max(f32::EPSILON)),
                0.5 - y / (2.0 * half.y.max(f32::EPSILON)),
            ]
        })
        .collect();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices))
}
