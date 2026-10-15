//! Putting a level's pieces on the board.

use super::history::{BoxEntities, History, Position, StaticLevel};
use crate::board::{Grid, TILE_SIZE, Z_BOX, Z_FLOOR, Z_GOAL, Z_PLAYER, Z_WALL};
use crate::look::palette::{
    BOX_COLOR, BOX_FRONT_COLOR, BOX_RIM_COLOR, FLOOR_COLOR, GOAL_COLOR, GOAL_TINT_COLOR,
    WALL_EDGE_COLOR, WALL_FRONT_COLOR, WALL_TOP_COLOR,
};
use crate::look::pieces::{GoalAt, PlayerShape, spawn_player_parts};
use crate::look::shapes::{
    BOX_FILL_INSET, BOX_INSET, Edge, FLOOR_INSET, GOAL_INSET, Shape, StripHeight, WALL_INSET,
};
use bevy::ecs::relationship::RelatedSpawnerCommands;
use bevy::prelude::Visibility::Visible;
use bevy::prelude::*;
use bevyban_core::level::{Occupant, Tile};
use bevyban_core::{LevelIR, Pos};

/// The parent of a level's pieces on the board, despawned with them when
/// another level loads.
#[derive(Component)]
pub struct LevelRoot;

#[derive(Component)]
pub struct Player;

#[derive(Component)]
pub struct Goal;

#[derive(Component)]
pub struct BoxTile;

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

/// A painted spot: a tinted square with corner brackets, which `colour_goals`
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
