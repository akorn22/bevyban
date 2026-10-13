use crate::components::{
    BoxTile, Goal, GridPos, HudBar, HudText, Inset, KeyHints, LevelInfoText, LevelRoot, Player,
    ProgressText, SolverText,
};
use crate::loader::LevelPack;
use crate::resources::{CurrentLevelPack, MoveEntityState, TargetLevel};
use crate::resources::{DynamicLevel, StaticLevel};
use crate::ui::{
    BAR_COLOR, BOTTOM_BAR_HEIGHT, FONT_SIZE, HINT_COLOR, KEY_COLOR, KEY_HINT_COLUMNS,
    KEY_HINT_ROW_HEIGHT, KEY_HINT_ROWS, KEYCAP_COLOR, SMALL_FONT_SIZE, TOP_BAR_HEIGHT,
};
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
    mut progress_text: Query<&mut Text, With<ProgressText>>,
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
        // The last search result belonged to the previous level.
        if let Ok(mut text) = progress_text.single_mut() {
            text.0.clear();
        }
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
    commands.spawn(Camera2d);
}

pub fn spawn_hud(mut commands: Commands) {
    let font = || TextFont {
        font_size: FontSize::Px(FONT_SIZE),
        ..default()
    };
    let small_font = || TextFont {
        font_size: FontSize::Px(SMALL_FONT_SIZE),
        ..default()
    };
    // Bars grow with their content when text wraps on narrow windows.
    let bar = |min_height: f32| Node {
        position_type: PositionType::Absolute,
        left: px(0),
        width: percent(100),
        min_height: px(min_height),
        padding: UiRect::axes(px(12), px(6)),
        column_gap: px(24),
        justify_content: JustifyContent::SpaceBetween,
        align_items: AlignItems::Center,
        ..default()
    };

    // Top: level on the left, moves and pushes on the right.
    commands
        .spawn((
            Node {
                top: px(0),
                ..bar(TOP_BAR_HEIGHT)
            },
            BackgroundColor(BAR_COLOR),
            HudBar::Top,
        ))
        .with_children(|parent| {
            parent.spawn((Text::new(""), font(), LevelInfoText));
            parent.spawn((Text::new(""), font(), HudText));
        });

    // Bottom: solver and search status on the left, key hints on the right.
    commands
        .spawn((
            Node {
                bottom: px(0),
                ..bar(BOTTOM_BAR_HEIGHT)
            },
            BackgroundColor(BAR_COLOR),
            HudBar::Bottom,
        ))
        .with_children(|parent| {
            // Solver and progress take the leftover width and wrap first.
            parent
                .spawn(Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: px(2),
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    min_width: px(0),
                    ..default()
                })
                .with_children(|column| {
                    column.spawn((Text::new(""), font(), SolverText));
                    column.spawn((
                        Text::new(""),
                        small_font(),
                        TextColor(HINT_COLOR),
                        ProgressText,
                    ));
                });
            // Key hints of the current mode, see `update_key_hints`. The
            // grid keeps its size so rows never break.
            parent.spawn((
                Node {
                    display: Display::Grid,
                    grid_template_columns: RepeatedGridTrack::auto(KEY_HINT_COLUMNS),
                    grid_template_rows: RepeatedGridTrack::px(KEY_HINT_ROWS, KEY_HINT_ROW_HEIGHT),
                    column_gap: px(14),
                    row_gap: px(4),
                    flex_shrink: 0.0,
                    ..default()
                },
                KeyHints,
            ));
        });
}

/// How far keycap text moves down, in ems, to center capitals on the cap:
/// measured as 1.5 px at 13 px in a screenshot (2026-10-13).
const KEYCAP_TEXT_DROP: f32 = 0.11;

/// One cell of the key hints: a keycap and its action.
pub fn spawn_key_hint(grid: &mut RelatedSpawnerCommands<ChildOf>, key: &str, action: &str) {
    let small_font = || TextFont {
        font_size: FontSize::Px(SMALL_FONT_SIZE),
        ..default()
    };

    grid.spawn(Node {
        column_gap: px(5),
        align_items: AlignItems::Center,
        ..default()
    })
    .with_children(|hint| {
        hint.spawn((
            Node {
                padding: UiRect::axes(px(4), px(0)),
                border_radius: BorderRadius::all(px(3)),
                ..default()
            },
            BackgroundColor(KEYCAP_COLOR),
        ))
        .with_child((
            Text::new(key.to_owned()),
            small_font(),
            TextColor(KEY_COLOR),
            // Fira Code's line box has more room below the baseline (0.31 em)
            // than above capitals (0.22 em), so they sit high on the keycap.
            // Moving the text down centers them without resizing the cap.
            Node {
                top: px(SMALL_FONT_SIZE * KEYCAP_TEXT_DROP),
                ..default()
            },
        ));
        hint.spawn((
            Text::new(action.to_owned()),
            small_font(),
            TextColor(HINT_COLOR),
        ));
    });
}

fn spawn_floor(
    commands: &mut RelatedSpawnerCommands<ChildOf>,
    pos: GridPos,
    width: usize,
    height: usize,
) {
    commands.spawn((
        Sprite::from_color(FLOOR_COLOR, Vec2::splat(TILE_SIZE - 2.0)),
        Inset(1.0),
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
        Inset(1.0),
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
        Inset(6.0),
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
        Inset(3.0),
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
            Inset(6.0),
            Transform::from_translation(pos.to_world(width, height, Z_BOX)),
        ))
        .id()
}

impl GridPos {
    fn to_world(self, width: usize, height: usize, z: f32) -> Vec3 {
        let offset_x = -(width as f32 * TILE_SIZE) / 2.0 + TILE_SIZE / 2.0;

        let offset_y = (height as f32 * TILE_SIZE) / 2.0 - TILE_SIZE / 2.0;

        Vec3::new(
            offset_x + self.x as f32 * TILE_SIZE,
            offset_y - self.y as f32 * TILE_SIZE,
            z,
        )
    }
}
