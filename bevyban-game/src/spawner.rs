use crate::components::{
    BoxTile, Goal, GridPos, HudBar, HudText, KeyHints, LevelInfoText, LevelRoot, Player,
    ProgressText, SolverText,
};
use crate::loader::LevelPack;
use crate::look::{
    BOX_COLOR, BOX_FILL_INSET, BOX_FRONT_COLOR, BOX_INSET, BOX_RIM_COLOR, Edge, FLOOR_COLOR,
    FLOOR_INSET, GOAL_COLOR, GOAL_INSET, GOAL_TINT_COLOR, GoalAt, PlayerShape, Shape, StripHeight,
    WALL_EDGE_COLOR, WALL_FRONT_COLOR, WALL_INSET, WALL_TOP_COLOR, spawn_player_parts,
};
use crate::mode::Pick;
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
use bevyban_core::{LevelIR, Pos};

pub const TILE_SIZE: f32 = 48.0;

pub const Z_FLOOR: f32 = 0.0;
pub const Z_GOAL: f32 = 0.5;
pub const Z_BOX: f32 = 1.0;
pub const Z_PLAYER: f32 = 2.0;
pub const Z_WALL: f32 = 3.0;

#[allow(clippy::too_many_arguments)]
pub fn spawn_level(
    mut commands: Commands,
    mut target_level: ResMut<TargetLevel>,
    packs: Res<Assets<LevelPack>>,
    pack: If<Res<CurrentLevelPack>>,
    player_shape: Res<PlayerShape>,
    level_entities: Query<Entity, With<LevelRoot>>,
    mut progress_text: Query<&mut Text, With<ProgressText>>,
    mut pick: ResMut<NextState<Pick>>,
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
        spawn_from_ir(&mut commands, level, &player_shape);
        // A picked box belonged to the previous level.
        pick.set_if_different(Pick::Nothing);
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

pub fn spawn_from_ir(commands: &mut Commands, ir: &LevelIR, player_shape: &PlayerShape) {
    let mut static_lvl = StaticLevel::new(ir.width, ir.height);
    let mut boxes = HashMap::new();
    let mut player = Pos(0);

    let level_root = commands
        .spawn((LevelRoot, Transform::default(), Visible))
        .id();

    let idx_at = |x: usize, y: usize| y * ir.width + x;

    commands.entity(level_root).with_children(|parent| {
        for y in 0..ir.height {
            for x in 0..ir.width {
                let pos = GridPos(IVec2::new(x as i32, y as i32));
                let idx = idx_at(x, y);

                // Walls cover their whole cell, so only open cells get floor.
                if matches!(ir.tiles[idx], Tile::Floor(_) | Tile::Goal(_)) {
                    spawn_floor(parent, pos, ir.width, ir.height);
                }

                match ir.tiles[idx] {
                    Tile::Outside => {
                        static_lvl.walls.insert(idx);
                    }

                    Tile::Wall => {
                        static_lvl.walls.insert(idx);
                        let wall_at = |y: usize| matches!(ir.tiles[idx_at(x, y)], Tile::Wall);
                        let above = y > 0 && wall_at(y - 1);
                        let below = y + 1 < ir.height && wall_at(y + 1);
                        spawn_wall(parent, pos, ir.width, ir.height, above, below);
                    }

                    Tile::Goal(e) => {
                        match e {
                            Occupant::Box => {
                                let e = spawn_box(parent, pos, ir.width, ir.height);
                                boxes.insert(Pos(idx), e);
                            }
                            Occupant::Player => {
                                spawn_player(parent, pos, ir.width, ir.height, player_shape);
                                player = Pos(idx);
                            }
                            Occupant::None => {}
                        }
                        static_lvl.goals.insert(idx);
                        spawn_goal(parent, pos, Pos(idx), ir.width, ir.height);
                    }

                    Tile::Floor(e) => match e {
                        Occupant::Box => {
                            let e = spawn_box(parent, pos, ir.width, ir.height);
                            boxes.insert(Pos(idx), e);
                        }
                        Occupant::Player => {
                            spawn_player(parent, pos, ir.width, ir.height, player_shape);
                            player = Pos(idx);
                        }
                        Occupant::None => {}
                    },
                }
            }
        }
    });

    commands.insert_resource(static_lvl);
    commands.insert_resource(DynamicLevel::new(MoveEntityState { player, boxes }));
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
pub const KEYCAP_TEXT_DROP: f32 = 0.11;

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
        Sprite::from_color(FLOOR_COLOR, Vec2::splat(TILE_SIZE)),
        Shape::Square(FLOOR_INSET),
        Transform::from_translation(pos.to_world(width, height, Z_FLOOR)),
    ));
}

/// A raised wall: its top fills the cell, so neighbouring walls join into
/// blocks. Where no wall continues above, its upper edge is lit; where none
/// continues below, its dark front face shows.
fn spawn_wall(
    commands: &mut RelatedSpawnerCommands<ChildOf>,
    pos: GridPos,
    width: usize,
    height: usize,
    wall_above: bool,
    wall_below: bool,
) {
    let strip = |color: Color, edge: Edge, height: StripHeight| {
        (
            Sprite::from_color(color, Vec2::splat(TILE_SIZE)),
            Shape::Strip {
                inset: WALL_INSET,
                edge,
                height,
            },
            Transform::from_xyz(0.0, 0.0, 0.01),
        )
    };
    let mut wall = commands.spawn((
        Sprite::from_color(WALL_TOP_COLOR, Vec2::splat(TILE_SIZE)),
        Shape::Square(WALL_INSET),
        Transform::from_translation(pos.to_world(width, height, Z_WALL)),
    ));
    if !wall_above {
        wall.with_child(strip(WALL_EDGE_COLOR, Edge::Top, StripHeight::WallEdge));
    }
    if !wall_below {
        wall.with_child(strip(
            WALL_FRONT_COLOR,
            Edge::Bottom,
            StripHeight::WallFront,
        ));
    }
}

/// The player block, see `spawn_player_parts`.
fn spawn_player(
    commands: &mut RelatedSpawnerCommands<ChildOf>,
    pos: GridPos,
    width: usize,
    height: usize,
    shape: &PlayerShape,
) {
    commands
        .spawn((
            Player,
            Transform::from_translation(pos.to_world(width, height, Z_PLAYER)),
            Visibility::default(),
        ))
        .with_children(|player| spawn_player_parts(player, shape));
}

/// A painted spot: a tinted square with corner brackets, which `color_goals`
/// turns green while a box stands on it.
fn spawn_goal(
    commands: &mut RelatedSpawnerCommands<ChildOf>,
    pos: GridPos,
    at: Pos,
    width: usize,
    height: usize,
) {
    commands
        .spawn((
            Goal,
            GoalAt(at),
            Sprite::from_color(GOAL_TINT_COLOR, Vec2::splat(TILE_SIZE)),
            Shape::Square(GOAL_INSET),
            Transform::from_translation(pos.to_world(width, height, Z_GOAL)),
        ))
        .with_children(|goal| {
            for arm in 0..8 {
                goal.spawn((
                    Sprite::from_color(GOAL_COLOR, Vec2::ONE),
                    Shape::BracketArm(arm),
                    Transform::from_xyz(0.0, 0.0, 0.01),
                ));
            }
        });
}

/// A crate: the rim, the fill inside it, and a darker front edge.
fn spawn_box(
    commands: &mut RelatedSpawnerCommands<ChildOf>,
    pos: GridPos,
    width: usize,
    height: usize,
) -> Entity {
    commands
        .spawn((
            BoxTile,
            Sprite::from_color(BOX_RIM_COLOR, Vec2::splat(TILE_SIZE)),
            Shape::Square(BOX_INSET),
            Transform::from_translation(pos.to_world(width, height, Z_BOX)),
        ))
        .with_children(|crate_| {
            crate_.spawn((
                Sprite::from_color(BOX_COLOR, Vec2::splat(TILE_SIZE)),
                Shape::Square(BOX_FILL_INSET),
                Transform::from_xyz(0.0, 0.0, 0.01),
            ));
            crate_.spawn((
                Sprite::from_color(BOX_FRONT_COLOR, Vec2::splat(TILE_SIZE)),
                Shape::Strip {
                    inset: BOX_FILL_INSET,
                    edge: Edge::Bottom,
                    height: StripHeight::CrateFront,
                },
                Transform::from_xyz(0.0, 0.0, 0.02),
            ));
        })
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
