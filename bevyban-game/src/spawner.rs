use crate::components::{
    BoxTile, Goal, GridPos, HudText, LevelInfoText, LevelRoot, Player, ProgressText,
};
use crate::loader::LevelPack;
use crate::resources::{CurrentLevelPack, MoveEntityState, TargetLevel};
use crate::resources::{DynamicLevel, StaticLevel};
use bevy::camera_controller::pan_camera::PanCamera;
use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::platform::collections::HashMap;
use bevy::prelude::Visibility::Visible;
use bevy::prelude::*;
use bevyban_core::level::{Occupant, Tile};
use bevyban_core::{LevelIR, MoveType, Pos};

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

pub fn spawn_level(
    mut commands: Commands,
    mut target_level: ResMut<TargetLevel>,
    packs: Res<Assets<LevelPack>>,
    pack: If<Res<CurrentLevelPack>>,
    level_entities: Query<Entity, With<LevelRoot>>,
) {
    if target_level.spawned {
        return;
    }

    //info!("Loading level");

    let Some(pack) = packs.get(&pack.handle) else {
        //warn!("No pack found for handle {:?}", pack.handle);
        return;
    };

    if let Some(level) = &pack.levels.get(target_level.level) {
        info!("Despawning old level entities");
        for entity in &level_entities {
            commands.entity(entity).despawn_children().despawn();
        }
        spawn_from_ir(&mut commands, level);
        info!("Successfully loaded new level");
    } else {
        info!("No next level found");
        target_level.level = target_level.level.saturating_sub(1);
    }

    target_level.spawned = true;
}

pub fn spawn_from_ir(commands: &mut Commands, ir: &LevelIR) {
    let mut static_lvl = StaticLevel::new(ir.width, ir.height);
    let mut dynamic_lvl = DynamicLevel::default();
    let mut boxes = HashMap::new();
    let mut player = Pos(0);

    let level_root = commands
        .spawn((LevelRoot, Transform::default(), Visible))
        .id();

    let idx = |x: usize, y: usize| y * ir.width + x;

    commands.entity(level_root).with_children(|parent| {
        for y in 0..ir.height {
            for x in 0..ir.width {
                let pos = GridPos(IVec2::new(x as i32, y as i32));
                let idx = idx(x, y);

                if !matches!(ir.tiles[idx], Tile::Outside) {
                    spawn_floor(parent, pos, ir.width, ir.height);
                }

                match ir.tiles[idx] {
                    Tile::Outside => {
                        static_lvl.walls.insert(idx);
                    }

                    Tile::Wall => {
                        static_lvl.walls.insert(idx);
                        spawn_wall(parent, pos, ir.width, ir.height);
                    }

                    Tile::Goal(e) => {
                        match e {
                            Occupant::Box => {
                                let e = spawn_box(parent, pos, ir.width, ir.height);
                                boxes.insert(Pos(idx), e);
                            }
                            Occupant::Player => {
                                spawn_player(parent, pos, ir.width, ir.height);
                                player = Pos(idx);
                            }
                            Occupant::None => {}
                        }
                        static_lvl.goals.insert(idx);
                        spawn_goal(parent, pos, ir.width, ir.height);
                    }

                    Tile::Floor(e) => {
                        match e {
                            Occupant::Box => {
                                let e = spawn_box(parent, pos, ir.width, ir.height);
                                boxes.insert(Pos(idx), e);
                            }
                            Occupant::Player => {
                                spawn_player(parent, pos, ir.width, ir.height);
                                player = Pos(idx);
                            }
                            Occupant::None => {}
                        }
                        spawn_floor(parent, pos, ir.width, ir.height);
                    }
                }
            }
        }
    });

    dynamic_lvl.push((MoveType::Init, MoveEntityState { player, boxes }));

    commands.insert_resource(static_lvl);
    commands.insert_resource(dynamic_lvl);
}

pub fn spawn_camera(mut commands: Commands) {
    commands.spawn((Camera2d, PanCamera::default()));
}

pub fn spawn_hud(mut commands: Commands) {
    commands
        .spawn((Node {
            position_type: PositionType::Absolute,
            top: px(10),
            left: px(10),
            flex_direction: FlexDirection::Column,
            column_gap: px(5),
            ..default()
        },))
        .with_children(|parent| {
            parent.spawn((Text::new("Moves: 0 | Pushes: 0"), HudText));

            parent.spawn((
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(12.0),
                    ..default()
                },
                ProgressText,
            ));
        });

    commands.spawn((
        Text::new(""),
        TextLayout {
            justify: Justify::Right,
            ..default()
        },
        LevelInfoText,
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(10.0),
            top: Val::Px(10.0),
            ..default()
        },
    ));
}

fn spawn_floor(
    commands: &mut RelatedSpawnerCommands<ChildOf>,
    pos: GridPos,
    width: usize,
    height: usize,
) {
    commands.spawn((
        Sprite::from_color(FLOOR_COLOR, Vec2::splat(TILE_SIZE - 2.0)),
        Transform::from_translation(pos.to_world(width, height, Z_FLOOR)),
    ));
}

fn spawn_wall(
    commands: &mut RelatedSpawnerCommands<ChildOf>,
    pos: GridPos,
    width: usize,
    height: usize,
) {
    commands.spawn((
        Sprite::from_color(WALL_COLOR, Vec2::splat(TILE_SIZE - 2.0)),
        Transform::from_translation(pos.to_world(width, height, Z_WALL)),
    ));
}

fn spawn_player(
    commands: &mut RelatedSpawnerCommands<ChildOf>,
    pos: GridPos,
    width: usize,
    height: usize,
) {
    commands.spawn((
        Player,
        Sprite::from_color(PLAYER_COLOR, Vec2::splat(TILE_SIZE - 12.0)),
        Transform::from_translation(pos.to_world(width, height, Z_PLAYER)),
    ));
}

fn spawn_goal(
    commands: &mut RelatedSpawnerCommands<ChildOf>,
    pos: GridPos,
    width: usize,
    height: usize,
) {
    commands.spawn((
        Goal,
        Sprite::from_color(GOAL_COLOR, Vec2::splat(TILE_SIZE - 6.0)),
        Transform::from_translation(pos.to_world(width, height, Z_GOAL)),
    ));
}

fn spawn_box(
    commands: &mut RelatedSpawnerCommands<ChildOf>,
    pos: GridPos,
    width: usize,
    height: usize,
) -> Entity {
    commands
        .spawn((
            BoxTile,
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
