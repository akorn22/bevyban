use crate::board::{Grid, TILE_SIZE, Z_BOX, Z_FLOOR, Z_GOAL, Z_PLAYER, Z_WALL};
use crate::components::{
    BoxTile, Goal, HudBar, HudText, KeyHints, LevelInfoText, LevelRoot, Player, ProgressText,
    SolverText,
};
use crate::loader::LevelPack;
use crate::look::{
    BOX_COLOR, BOX_FILL_INSET, BOX_FRONT_COLOR, BOX_INSET, BOX_RIM_COLOR, Edge, FLOOR_COLOR,
    FLOOR_INSET, GOAL_COLOR, GOAL_INSET, GOAL_TINT_COLOR, GoalAt, PlayerShape, Shape, StripHeight,
    WALL_EDGE_COLOR, WALL_FRONT_COLOR, WALL_INSET, WALL_TOP_COLOR, spawn_player_parts,
};
use crate::mode::Pick;
use crate::resources::{BoxEntities, CurrentLevel, LevelPacks, LoadLevel, Position};
use crate::resources::{History, StaticLevel};
use crate::ui::{
    BAR_COLOR, BOTTOM_BAR_HEIGHT, FONT_SIZE, HINT_COLOR, KEY_COLOR, KEY_HINT_COLUMNS,
    KEY_HINT_ROW_HEIGHT, KEY_HINT_ROWS, KEYCAP_COLOR, SMALL_FONT_SIZE, TOP_BAR_HEIGHT,
};
use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::prelude::Visibility::Visible;
use bevy::prelude::*;
use bevyban_core::level::{Occupant, Tile};
use bevyban_core::{LevelIR, Pos};

/// Puts the level `LoadLevel` asks for on the board, once its pack has
/// loaded, and makes it the `CurrentLevel`. A level the pack doesn't have
/// leaves the board as it is.
#[allow(clippy::too_many_arguments)]
pub fn load_level(
    request: Res<LoadLevel>,
    packs: Res<LevelPacks>,
    pack_assets: Res<Assets<LevelPack>>,
    player_shape: Res<PlayerShape>,
    level_entities: Query<Entity, With<LevelRoot>>,
    mut progress_text: Query<&mut Text, With<ProgressText>>,
    mut pick: ResMut<NextState<Pick>>,
    mut commands: Commands,
) {
    let request = *request;
    let Some(pack_info) = packs.packs.get(request.pack) else {
        warn!("No level pack {}", request.pack);
        commands.remove_resource::<LoadLevel>();
        return;
    };
    // Still loading: try again next frame.
    let Some(pack) = pack_assets.get(&pack_info.handle) else {
        return;
    };
    commands.remove_resource::<LoadLevel>();

    let Some(level) = pack.levels.get(request.level) else {
        info!("{} has no level {}", pack_info.name, request.level + 1);
        return;
    };
    for entity in &level_entities {
        commands.entity(entity).despawn_children().despawn();
    }
    spawn_from_ir(&mut commands, level, &player_shape);
    commands.insert_resource(CurrentLevel {
        pack: request.pack,
        level: request.level,
    });
    // A picked box belonged to the previous level.
    pick.set_if_different(Pick::Nothing);
    // The last search result belonged to the previous level.
    if let Ok(mut text) = progress_text.single_mut() {
        text.0.clear();
    }
    info!("Loaded level {} of {}", request.level + 1, pack_info.name);
}

pub fn spawn_from_ir(commands: &mut Commands, ir: &LevelIR, player_shape: &PlayerShape) {
    let mut static_lvl = StaticLevel::new(ir.width, ir.height);
    // Box `i` in the position is drawn by entity `i`.
    let mut boxes = Vec::new();
    let mut box_entities = Vec::new();
    let mut player = Pos(0);

    let level_root = commands
        .spawn((LevelRoot, Transform::default(), Visible))
        .id();

    let grid = Grid::new(ir.width, ir.height);
    let idx_at = |x: usize, y: usize| y * ir.width + x;

    commands.entity(level_root).with_children(|parent| {
        for y in 0..ir.height {
            for x in 0..ir.width {
                let idx = idx_at(x, y);

                // Walls cover their whole cell, so only open cells get floor.
                if matches!(ir.tiles[idx], Tile::Floor(_) | Tile::Goal(_)) {
                    spawn_floor(parent, grid, Pos(idx));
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
                        spawn_wall(parent, grid, Pos(idx), above, below);
                    }

                    Tile::Goal(e) => {
                        match e {
                            Occupant::Box => {
                                let e = spawn_box(parent, grid, Pos(idx));
                                boxes.push(Pos(idx));
                                box_entities.push(e);
                            }
                            Occupant::Player => {
                                spawn_player(parent, grid, Pos(idx), player_shape);
                                player = Pos(idx);
                            }
                            Occupant::None => {}
                        }
                        static_lvl.goals.insert(idx);
                        spawn_goal(parent, grid, Pos(idx));
                    }

                    Tile::Floor(e) => match e {
                        Occupant::Box => {
                            let e = spawn_box(parent, grid, Pos(idx));
                            boxes.push(Pos(idx));
                            box_entities.push(e);
                        }
                        Occupant::Player => {
                            spawn_player(parent, grid, Pos(idx), player_shape);
                            player = Pos(idx);
                        }
                        Occupant::None => {}
                    },
                }
            }
        }
    });

    commands.insert_resource(static_lvl);
    commands.insert_resource(BoxEntities(box_entities));
    commands.insert_resource(History::new(Position { player, boxes }));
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

fn spawn_floor(commands: &mut RelatedSpawnerCommands<ChildOf>, grid: Grid, cell: Pos) {
    commands.spawn((
        Sprite::from_color(FLOOR_COLOR, Vec2::splat(TILE_SIZE)),
        Shape::Square(FLOOR_INSET),
        Transform::from_translation(grid.at(cell, Z_FLOOR)),
    ));
}

/// A raised wall: its top fills the cell, so neighbouring walls join into
/// blocks. Where no wall continues above, its upper edge is lit; where none
/// continues below, its dark front face shows.
fn spawn_wall(
    commands: &mut RelatedSpawnerCommands<ChildOf>,
    grid: Grid,
    cell: Pos,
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
        Transform::from_translation(grid.at(cell, Z_WALL)),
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
    grid: Grid,
    cell: Pos,
    shape: &PlayerShape,
) {
    commands
        .spawn((
            Player,
            Transform::from_translation(grid.at(cell, Z_PLAYER)),
            Visibility::default(),
        ))
        .with_children(|player| spawn_player_parts(player, shape));
}

/// A painted spot: a tinted square with corner brackets, which `color_goals`
/// turns green while a box stands on it.
fn spawn_goal(commands: &mut RelatedSpawnerCommands<ChildOf>, grid: Grid, cell: Pos) {
    commands
        .spawn((
            Goal,
            GoalAt(cell),
            Sprite::from_color(GOAL_TINT_COLOR, Vec2::splat(TILE_SIZE)),
            Shape::Square(GOAL_INSET),
            Transform::from_translation(grid.at(cell, Z_GOAL)),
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
fn spawn_box(commands: &mut RelatedSpawnerCommands<ChildOf>, grid: Grid, cell: Pos) -> Entity {
    commands
        .spawn((
            BoxTile,
            Sprite::from_color(BOX_RIM_COLOR, Vec2::splat(TILE_SIZE)),
            Shape::Square(BOX_INSET),
            Transform::from_translation(grid.at(cell, Z_BOX)),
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
