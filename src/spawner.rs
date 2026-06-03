use std::collections::HashMap;
use crate::components::{BoxTile, Goal, GridPos, HudText, Player};
use crate::levels::{EntityKind, LevelIR, LevelPack, Tile};
use crate::resources::{DynamicLevel, MoveState, MoveType, StaticLevel};
use bevy::camera_controller::pan_camera::PanCamera;
use bevy::prelude::*;

pub const TILE_SIZE: f32 = 48.0;

pub const Z_FLOOR: f32 = 0.0;
pub const Z_GOAL: f32 = 0.5;
pub const Z_BOX: f32 = 1.0;
pub const Z_PLAYER: f32 = 2.0;
pub const Z_WALL: f32 = 3.0;

pub const FLOOR_COLOR: Color = Color::srgb(0.85, 0.85, 0.85);

pub const WALL_COLOR: Color = Color::srgb(0.2, 0.2, 0.2);

pub const PLAYER_COLOR: Color = Color::srgb(0.3, 0.9, 0.3);

pub const BOX_COLOR: Color = Color::srgb(0.8, 0.5, 0.2);

pub const GOAL_COLOR: Color = Color::srgb(0.9, 0.2, 0.2);

#[derive(Resource)]
pub struct CurrentLevelPack {
    pub handle: Handle<LevelPack>,
}

pub fn load_levels(mut commands: Commands, asset_server: Res<AssetServer>) {
    let handle: Handle<LevelPack> = asset_server.load("levels/XSokoban_90.xsb");

    commands.insert_resource(CurrentLevelPack { handle });
}

pub fn spawn_when_loaded(
    mut commands: Commands,
    packs: Res<Assets<LevelPack>>,
    pack: Res<CurrentLevelPack>,
    mut spawned: Local<bool>,
) {
    if *spawned {
        return;
    }

    let Some(pack) = packs.get(&pack.handle) else {
        return;
    };

    spawn_from_ir(&mut commands, &pack.levels[0]);    
    
    *spawned = true;
}

pub fn spawn_from_ir(commands: &mut Commands, ir: &LevelIR) {
    let mut static_lvl =  StaticLevel::default();
    let mut dynamic_lvl = DynamicLevel::default();
    let mut boxes = HashMap::new();
    let mut player = GridPos::default();

    static_lvl.width = ir.width;
    static_lvl.height = ir.height;

    let idx = |x: usize, y: usize| y * ir.width + x;

    // Tiles
    for y in 0..ir.height {
        for x in 0..ir.width {
            let pos = GridPos(IVec2::new(x as i32, y as i32));

            spawn_floor(commands, pos, ir.width, ir.height);

            match ir.tiles[idx(x, y)] {
                Tile::Wall => {
                    static_lvl.walls.insert(pos);
                    spawn_wall(commands, pos, ir.width, ir.height);
                }

                Tile::Goal => {
                    static_lvl.goals.insert(pos);
                    spawn_goal(commands, pos, ir.width, ir.height);
                }

                Tile::Floor => {}
            }
        }
    }

    // Entities
    for (pos, kind) in &ir.entities {
        let grid = GridPos(*pos);

        match kind {
            EntityKind::Player => {
                spawn_player(commands, grid, ir.width, ir.height);
                player = grid;
            }

            EntityKind::Box => {
                let e = spawn_box(commands, grid, ir.width, ir.height);
                boxes.insert(grid, e);
            }
        }
    }
    
    dynamic_lvl.push((MoveType::Init, MoveState {player, boxes}));
    
    commands.insert_resource(static_lvl);
    commands.insert_resource(dynamic_lvl);
}

pub fn spawn_camera(mut commands: Commands) {
    commands.spawn((Camera2d, PanCamera::default()));
}

pub fn spawn_hud(mut commands: Commands) {
    commands.spawn((
        Text::new("Moves: 0 | Pushes: 0"),
        Node {
            position_type: PositionType::Absolute,
            top: px(10),
            left: px(10),
            ..default()
        },
        HudText,
    ));
}

fn spawn_floor(commands: &mut Commands, pos: GridPos, width: usize, height: usize) {
    commands.spawn((
        Sprite::from_color(FLOOR_COLOR, Vec2::splat(TILE_SIZE - 2.0)),
        Transform::from_translation(pos.to_world(width, height, Z_FLOOR)),
    ));
}

fn spawn_wall(commands: &mut Commands, pos: GridPos, width: usize, height: usize) {
    commands.spawn((
        Sprite::from_color(WALL_COLOR, Vec2::splat(TILE_SIZE - 2.0)),
        Transform::from_translation(pos.to_world(width, height, Z_WALL)),
    ));
}

fn spawn_player(commands: &mut Commands, pos: GridPos, width: usize, height: usize) {
    commands.spawn((
        Player,
        Sprite::from_color(PLAYER_COLOR, Vec2::splat(TILE_SIZE - 12.0)),
        Transform::from_translation(pos.to_world(width, height, Z_PLAYER)),
    ));
}

fn spawn_goal(commands: &mut Commands, pos: GridPos, width: usize, height: usize) {
    commands.spawn((
        Goal,
        Sprite::from_color(GOAL_COLOR, Vec2::splat(TILE_SIZE - 6.0)),
        Transform::from_translation(pos.to_world(width, height, Z_GOAL)),
    ));
}

fn spawn_box(commands: &mut Commands, pos: GridPos, width: usize, height: usize) -> Entity {
    commands
        .spawn((
            BoxTile,
            pos,
            Sprite::from_color(BOX_COLOR, Vec2::splat(TILE_SIZE - 12.0)),
            Transform::from_translation(pos.to_world(width, height, Z_BOX)),
        ))
        .id()
}

impl GridPos {
    fn to_world(self: &Self, width: usize, height: usize, z: f32) -> Vec3 {
        let offset_x = -(width as f32 * TILE_SIZE) / 2.0 + TILE_SIZE / 2.0;

        let offset_y = (height as f32 * TILE_SIZE) / 2.0 - TILE_SIZE / 2.0;

        Vec3::new(
            offset_x + self.x as f32 * TILE_SIZE,
            offset_y - self.y as f32 * TILE_SIZE,
            z,
        )
    }
}
