//! The analysis overlay: what the solver knows about the position, drawn on
//! the board in layers. `Tab` opens a side panel listing them, where each
//! layer's number toggles it; layers stay on with the panel closed.

use crate::components::{HudBar, LevelRoot};
use crate::grid_to_world;
use crate::input::typed;
use crate::look::{DEAD_COLOR, DEAD_HATCH_COLOR, FLOOR_INSET, Shape, square};
use crate::mode::Mode;
use crate::resources::{DynamicLevel, StaticLevel, TilePixels};
use crate::spawner::{KEYCAP_TEXT_DROP, Z_FLOOR};
use crate::ui::{
    BAR_COLOR, BOTTOM_BAR_HEIGHT, FONT_SIZE, HINT_COLOR, KEY_COLOR, KEYCAP_COLOR, RIGHT_PANEL_GAP,
    SMALL_FONT_SIZE, TOP_BAR_HEIGHT,
};
use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::input::keyboard::Key;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevyban_core::Pos;
use bevyban_solver::analysis::Analysis;

pub struct OverlayPlugin;

impl Plugin for OverlayPlugin {
    fn build(&self, app: &mut App) {
        let playing_or_replaying = in_state(Mode::Playing).or_else(in_state(Mode::Replaying));
        app.init_resource::<Layers>()
            .init_state::<Panel>()
            .add_computed_state::<PanelShown>()
            .add_systems(Startup, setup_hatch)
            .add_systems(OnEnter(PanelShown), spawn_panel)
            .add_systems(OnExit(PanelShown), despawn_panel)
            .add_systems(
                Update,
                (
                    analyse_level.run_if(resource_exists_and_changed::<StaticLevel>),
                    toggle_panel.run_if(playing_or_replaying.clone()),
                    toggle_layers.run_if(playing_or_replaying.and_then(in_state(Panel::Open))),
                    fit_hatch,
                    show_dead_squares.run_if(resource_exists::<LevelAnalysis>.and_then(
                        resource_changed::<Layers>.or_else(resource_changed::<LevelAnalysis>),
                    )),
                    update_panel
                        .after(toggle_layers)
                        .run_if(resource_exists::<LevelAnalysis>.and_then(in_state(PanelShown))),
                ),
            );
    }
}

/// Something the solver knows that the overlay can draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    DeadSquares,
}

impl Layer {
    /// In panel order; a layer's number is its place here, from 1.
    pub const ALL: [Layer; 1] = [Layer::DeadSquares];

    fn index(self) -> usize {
        self as usize
    }

    fn label(self) -> &'static str {
        match self {
            Layer::DeadSquares => "Dead squares",
        }
    }

    /// The color the layer is drawn in, for its swatch in the panel.
    fn color(self) -> Color {
        match self {
            Layer::DeadSquares => DEAD_COLOR,
        }
    }
}

/// The layers turned on, kept across levels.
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub struct Layers([bool; Layer::ALL.len()]);

impl Layers {
    pub fn is_on(&self, layer: Layer) -> bool {
        self.0[layer.index()]
    }

    fn toggle(&mut self, layer: Layer) {
        self.0[layer.index()] ^= true;
    }
}

/// Whether the player has the side panel open.
#[derive(States, Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Panel {
    #[default]
    Closed,
    Open,
}

/// The panel is on screen: open, and not covered by the chooser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PanelShown;

impl ComputedStates for PanelShown {
    type SourceStates = (Panel, Mode);

    fn compute((panel, mode): (Panel, Mode)) -> Option<Self> {
        (panel == Panel::Open && !matches!(mode, Mode::Choosing(_))).then_some(PanelShown)
    }
}

/// The solver's view of the current level.
#[derive(Resource, Deref, DerefMut)]
pub struct LevelAnalysis(pub Analysis);

fn analyse_level(static_lvl: Res<StaticLevel>, mut commands: Commands) {
    commands.insert_resource(LevelAnalysis(Analysis::new(&static_lvl)));
}

fn toggle_panel(
    keyboard: Res<ButtonInput<KeyCode>>,
    panel: Res<State<Panel>>,
    mut next: ResMut<NextState<Panel>>,
) {
    if keyboard.just_pressed(KeyCode::Tab) {
        next.set(match panel.get() {
            Panel::Closed => Panel::Open,
            Panel::Open => Panel::Closed,
        });
    }
}

/// A layer's number toggles it while the panel is open.
fn toggle_layers(keys: Res<ButtonInput<Key>>, mut layers: ResMut<Layers>) {
    for (number, layer) in (1..).zip(Layer::ALL) {
        let key = char::from_digit(number, 10).expect("fewer than ten layers");
        if typed(&keys, key) {
            layers.toggle(layer);
        }
    }
}

/// The hatching that marks dead squares, made for the tile size in whole
/// pixels so its lines stay sharp.
#[derive(Resource)]
pub struct Hatch(Handle<Image>);

fn setup_hatch(mut images: ResMut<Assets<Image>>, mut commands: Commands) {
    commands.insert_resource(Hatch(images.add(hatch_image(1))));
}

/// Makes the hatching for a new tile size. It gets a new handle, which the
/// marks switch to: an image replaced under its old handle kept showing at
/// its old size, stretched (seen in Bevy 0.20.0-rc.2).
fn fit_hatch(
    tile_pixels: Res<TilePixels>,
    mut hatch: ResMut<Hatch>,
    mut images: ResMut<Assets<Image>>,
    mut marks: Query<&mut Sprite, With<DeadMark>>,
) {
    let tile = tile_pixels.0;
    if !tile_pixels.is_changed() || tile <= 0.0 {
        return;
    }
    let size = square(tile, FLOOR_INSET).width as u32;
    hatch.0 = images.add(hatch_image(size));
    for mut sprite in &mut marks {
        sprite.image = hatch.0.clone();
    }
}

/// A square of `size` pixels with diagonal stripes 2 pixels wide every 7
/// at a 48-pixel tile, scaled to the tile and rounded to whole pixels.
fn hatch_image(size: u32) -> Image {
    let tile = size as f32 * 48.0 / 46.0;
    let period = ((tile * 7.0 / 48.0).round() as u32).max(4);
    let width = ((tile * 2.0 / 48.0).round() as u32).max(1);
    let stripe = DEAD_HATCH_COLOR.to_srgba().to_u8_array();
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let on = (x + y) % period < width;
            data.extend_from_slice(if on { &stripe } else { &[0; 4] });
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::nearest();
    image
}

/// Marks a dead square on the board.
#[derive(Component)]
struct DeadMark;

fn show_dead_squares(
    layers: Res<Layers>,
    analysis: Res<LevelAnalysis>,
    static_lvl: Res<StaticLevel>,
    hatch: Res<Hatch>,
    marks: Query<Entity, With<DeadMark>>,
    root: Query<Entity, With<LevelRoot>>,
    mut commands: Commands,
) {
    for mark in &marks {
        commands.entity(mark).despawn();
    }
    let Ok(root) = root.single() else {
        return;
    };
    if !layers.is_on(Layer::DeadSquares) {
        return;
    }
    let (width, height) = (static_lvl.width, static_lvl.height);
    commands.entity(root).with_children(|board| {
        for cell in analysis.dead_squares() {
            board.spawn((
                DeadMark,
                Sprite::from_image(hatch.0.clone()),
                Shape::Square(FLOOR_INSET),
                // On the floor, under everything else.
                Transform::from_translation(grid_to_world(cell.0, width, height, Z_FLOOR + 0.2)),
            ));
        }
    });
}

/// The side panel's root.
#[derive(Component)]
struct AnalysisPanel;

/// The part of the panel that changes: the layer rows and their status.
#[derive(Component)]
struct PanelBody;

const PANEL_WIDTH: f32 = 250.0;

fn spawn_panel(mut commands: Commands) {
    let font = |size: f32| TextFont {
        font_size: FontSize::Px(size),
        ..default()
    };
    // A column between the bars at the right, centering the panel in it.
    commands
        .spawn((
            AnalysisPanel,
            Node {
                position_type: PositionType::Absolute,
                right: px(RIGHT_PANEL_GAP),
                top: px(TOP_BAR_HEIGHT),
                bottom: px(BOTTOM_BAR_HEIGHT),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .with_children(|column| {
            column
                .spawn((
                    HudBar::Right,
                    Node {
                        width: px(PANEL_WIDTH),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(12),
                        padding: UiRect::axes(px(12), px(14)),
                        border_radius: BorderRadius::all(px(8)),
                        ..default()
                    },
                    BackgroundColor(BAR_COLOR),
                ))
                .with_children(|panel| {
                    panel
                        .spawn(Node {
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            ..default()
                        })
                        .with_children(|header| {
                            header.spawn((
                                Text::new("Analysis"),
                                font(FONT_SIZE),
                                TextColor(KEY_COLOR),
                            ));
                            header
                                .spawn(Node {
                                    column_gap: px(5),
                                    align_items: AlignItems::Center,
                                    ..default()
                                })
                                .with_children(|hint| {
                                    spawn_keycap(hint, "Tab");
                                    hint.spawn((
                                        Text::new("close"),
                                        font(SMALL_FONT_SIZE),
                                        TextColor(HINT_COLOR),
                                    ));
                                });
                        });
                    panel.spawn((
                        PanelBody,
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: px(12),
                            ..default()
                        },
                    ));
                });
        });
}

fn despawn_panel(panels: Query<Entity, With<AnalysisPanel>>, mut commands: Commands) {
    for panel in &panels {
        commands.entity(panel).despawn();
    }
}

fn spawn_keycap(parent: &mut ChildSpawnerCommands, key: &str) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(px(4), px(0)),
                border_radius: BorderRadius::all(px(3)),
                ..default()
            },
            BackgroundColor(KEYCAP_COLOR),
        ))
        .with_child((
            Text::new(key),
            TextFont {
                font_size: FontSize::Px(SMALL_FONT_SIZE),
                ..default()
            },
            TextColor(KEY_COLOR),
            // See `spawn_key_hint`.
            Node {
                top: px(SMALL_FONT_SIZE * KEYCAP_TEXT_DROP),
                ..default()
            },
        ));
}

/// A headline and an explanation for the panel, about an enabled layer.
struct Status {
    head: String,
    body: &'static str,
    color: Color,
}

fn dead_squares_status(analysis: &Analysis, boxes: impl Iterator<Item = Pos>) -> Status {
    let dead: Vec<Pos> = analysis.dead_squares().collect();
    let stuck = boxes.filter(|cell| dead.contains(cell)).count();
    if stuck > 0 {
        Status {
            head: match stuck {
                1 => "Deadlock: a box on a dead square".to_owned(),
                n => format!("Deadlock: {n} boxes on dead squares"),
            },
            body: "It can never reach a goal. Undo to get out.",
            color: DEAD_COLOR,
        }
    } else {
        Status {
            head: format!("{} dead squares", dead.len()),
            body: "A box there can never reach a goal.",
            color: DEAD_COLOR,
        }
    }
}

/// Rebuilds the layer rows and the status of the enabled layers.
fn update_panel(
    layers: Res<Layers>,
    analysis: Res<LevelAnalysis>,
    dynamic_lvl: Res<DynamicLevel>,
    body: Query<Entity, With<PanelBody>>,
    added: Query<(), Added<PanelBody>>,
    mut commands: Commands,
) {
    let Ok(body) = body.single() else {
        return;
    };
    if !layers.is_changed()
        && !analysis.is_changed()
        && !dynamic_lvl.is_changed()
        && added.is_empty()
    {
        return;
    }
    let small = || TextFont {
        font_size: FontSize::Px(SMALL_FONT_SIZE),
        ..default()
    };
    let statuses: Vec<Status> = Layer::ALL
        .into_iter()
        .filter(|&layer| layers.is_on(layer))
        .map(|layer| match layer {
            Layer::DeadSquares => {
                dead_squares_status(&analysis, dynamic_lvl.current().boxes.keys().copied())
            }
        })
        .collect();

    commands
        .entity(body)
        .despawn_children()
        .with_children(|body| {
            body.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(6),
                ..default()
            })
            .with_children(|rows| {
                for (number, layer) in (1..).zip(Layer::ALL) {
                    let on = layers.is_on(layer);
                    rows.spawn(Node {
                        column_gap: px(8),
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|row| {
                        spawn_keycap(row, &number.to_string());
                        row.spawn((
                            Node {
                                width: px(12),
                                height: px(12),
                                border: UiRect::all(px(2)),
                                border_radius: BorderRadius::all(px(3)),
                                ..default()
                            },
                            BorderColor::all(layer.color()),
                            BackgroundColor(if on { layer.color() } else { Color::NONE }),
                        ));
                        row.spawn((
                            Text::new(layer.label()),
                            small(),
                            TextColor(if on { KEY_COLOR } else { HINT_COLOR }),
                        ));
                    });
                }
            });
            if statuses.is_empty() {
                return;
            }
            body.spawn((
                Node {
                    height: px(1),
                    ..default()
                },
                BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.08)),
            ));
            for status in statuses {
                body.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: px(2),
                    ..default()
                })
                .with_children(|status_node| {
                    status_node.spawn((Text::new(status.head), small(), TextColor(status.color)));
                    status_node.spawn((Text::new(status.body), small(), TextColor(HINT_COLOR)));
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::hatch_image;

    #[test]
    fn hatching_fills_the_floor_square() {
        let image = hatch_image(46);
        assert_eq!(image.width(), 46);
        let data = image.data.as_ref().unwrap();
        let alpha: Vec<u8> = data.chunks(4).map(|pixel| pixel[3]).collect();
        // Stripes and gaps alternate along every row.
        assert!(alpha.iter().any(|&a| a > 0));
        assert!(alpha.contains(&0));
    }
}
