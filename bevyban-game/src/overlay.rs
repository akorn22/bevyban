//! The analysis overlay: what the solver knows about the position, drawn on
//! the board in layers. `Tab` opens a side panel listing them, where each
//! layer's number toggles it; layers stay on with the panel closed.

use crate::components::{HudBar, LevelRoot};
use crate::grid_to_world;
use crate::input::typed;
use crate::look::{
    CORRAL_COLOR, CORRAL_RING_INSET, CORRAL_TINT_COLOR, DASHES, DEAD_COLOR, DEAD_HATCH_COLOR,
    FLOOR_INSET, FREEZE_COLOR, FREEZE_RING_INSET, LABEL_COLOR, MATCH_COLOR, MATCH_FRAME_COLOR,
    Shape, Side, Toward, square,
};
use crate::mode::Mode;
use crate::pointer::Cursor;
use crate::resources::{DynamicLevel, StaticLevel, TilePixels};
use crate::spawner::{KEYCAP_TEXT_DROP, TILE_SIZE, Z_BOX, Z_FLOOR, Z_GOAL, Z_WALL};
use crate::ui::{
    BAR_COLOR, BOTTOM_BAR_HEIGHT, FONT_SIZE, HINT_COLOR, KEY_COLOR, KEYCAP_COLOR, RIGHT_PANEL_GAP,
    SMALL_FONT_SIZE, TOP_BAR_HEIGHT,
};
use bevy::asset::RenderAssetUsages;
use bevy::gizmos::config::{GizmoConfigGroup, GizmoConfigStore, GizmoLineStyle};
use bevy::image::ImageSampler;
use bevy::input::keyboard::Key;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevyban_core::{Direction, MoveState, Pos};
use bevyban_solver::analysis::{Analysis, Corral, Matching};

pub struct OverlayPlugin;

impl Plugin for OverlayPlugin {
    fn build(&self, app: &mut App) {
        let playing_or_replaying = in_state(Mode::Playing).or_else(in_state(Mode::Replaying));
        app.init_resource::<Layers>()
            .init_gizmo_group::<MatchLines>()
            .init_gizmo_group::<MatchRings>()
            .init_state::<Panel>()
            .add_computed_state::<PanelShown>()
            .add_systems(Startup, (setup_hatch, setup_badge))
            .add_systems(OnEnter(PanelShown), spawn_panel)
            .add_systems(OnExit(PanelShown), despawn_panel)
            .add_systems(
                Update,
                (
                    analyse.run_if(
                        resource_exists::<StaticLevel>.and_then(resource_exists::<DynamicLevel>),
                    ),
                    toggle_panel.run_if(playing_or_replaying.clone()),
                    toggle_layers.run_if(playing_or_replaying.and_then(in_state(Panel::Open))),
                    fit_hatch,
                    show_dead_squares.after(analyse).run_if(
                        resource_exists::<LevelAnalysis>.and_then(
                            resource_changed::<Layers>.or_else(resource_changed::<LevelAnalysis>),
                        ),
                    ),
                    show_corral.after(analyse).run_if(
                        resource_exists::<PositionAnalysis>.and_then(
                            resource_changed::<Layers>
                                .or_else(resource_changed::<PositionAnalysis>),
                        ),
                    ),
                    (fit_match_gizmos, draw_matching).chain().run_if(
                        resource_exists::<PositionAnalysis>.and_then(layer_on(Layer::Matching)),
                    ),
                    show_match_counts.after(analyse).run_if(
                        resource_exists::<PositionAnalysis>.and_then(
                            resource_changed::<Layers>
                                .or_else(resource_changed::<PositionAnalysis>),
                        ),
                    ),
                    place_match_counts
                        .after(show_match_counts)
                        .run_if(layer_on(Layer::Matching)),
                    show_frozen_boxes.after(analyse).run_if(
                        resource_exists::<PositionAnalysis>.and_then(
                            resource_changed::<Layers>
                                .or_else(resource_changed::<PositionAnalysis>),
                        ),
                    ),
                    update_panel
                        .after(toggle_layers)
                        .after(analyse)
                        .run_if(resource_exists::<PositionAnalysis>.and_then(in_state(PanelShown))),
                ),
            );
    }
}

/// Something the solver knows that the overlay can draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    DeadSquares,
    FrozenBoxes,
    Corral,
    Matching,
}

impl Layer {
    /// In panel order; a layer's number is its place here, from 1.
    pub const ALL: [Layer; 4] = [
        Layer::DeadSquares,
        Layer::FrozenBoxes,
        Layer::Corral,
        Layer::Matching,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn label(self) -> &'static str {
        match self {
            Layer::DeadSquares => "Dead squares",
            Layer::FrozenBoxes => "Freeze deadlocks",
            Layer::Corral => "PI-corrals",
            Layer::Matching => "Box → goal matching",
        }
    }

    /// The colour the layer is drawn in, for its swatch in the panel.
    fn color(self) -> Color {
        match self {
            Layer::DeadSquares => DEAD_COLOR,
            Layer::FrozenBoxes => FREEZE_COLOR,
            Layer::Corral => CORRAL_COLOR,
            Layer::Matching => MATCH_COLOR,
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

/// A run condition: whether `layer` is on.
fn layer_on(layer: Layer) -> impl Fn(Res<Layers>) -> bool + Clone {
    move |layers| layers.is_on(layer)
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

/// What the solver finds in the current position, kept until it changes.
#[derive(Resource, Debug, Default)]
pub struct PositionAnalysis {
    /// Boxes that can never move again, in cell order.
    frozen: Vec<Pos>,
    /// The PI-corral the solver would deal with first, if any.
    corral: Option<Corral>,
    /// The box-goal matching, `None` if there is none: a deadlock.
    matching: Option<Matching>,
}

impl PositionAnalysis {
    fn new(analysis: &mut Analysis, state: &MoveState) -> Self {
        Self {
            frozen: analysis.frozen_boxes(state),
            corral: analysis.pi_corral(state),
            matching: analysis.matching(state),
        }
    }
}

/// Analyses each new level and each new position. The analysis knows its
/// level, so a position is never analysed with another level's analysis,
/// whenever in a frame a new level's resources arrive.
fn analyse(
    analysis: Option<ResMut<LevelAnalysis>>,
    static_lvl: Res<StaticLevel>,
    dynamic_lvl: Res<DynamicLevel>,
    mut commands: Commands,
) {
    let state = || dynamic_lvl.current().to_move_state(&static_lvl);
    match analysis {
        Some(mut analysis) if analysis.level() == &static_lvl.0 => {
            if dynamic_lvl.is_changed() {
                // The analysis only needs `mut` for its buffers, which isn't
                // a change to show.
                let analysis = analysis.bypass_change_detection();
                commands.insert_resource(PositionAnalysis::new(analysis, &state()));
            }
        }
        _ => {
            let mut analysis = Analysis::new(&static_lvl);
            commands.insert_resource(PositionAnalysis::new(&mut analysis, &state()));
            commands.insert_resource(LevelAnalysis(analysis));
        }
    }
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

/// The dashed lines from boxes to their matched goals.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct MatchLines;

/// The small solid rings where those lines end.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct MatchRings;

/// Line widths follow the tile size, so the lines keep their weight.
fn fit_match_gizmos(tile_pixels: Res<TilePixels>, mut store: ResMut<GizmoConfigStore>) {
    if !tile_pixels.is_changed() {
        return;
    }
    let width = (tile_pixels.0 / 24.0).max(1.5);
    let (lines, _) = store.config_mut::<MatchLines>();
    lines.line.width = width;
    lines.line.style = GizmoLineStyle::Dashed {
        gap_scale: 2.5,
        line_scale: 3.0,
    };
    let (rings, _) = store.config_mut::<MatchRings>();
    rings.line.width = width;
}

/// Draws a dashed line from each box off its goal to its matched goal,
/// from the crate's edge to a ring on the goal. Gizmos last one frame, so
/// this runs every frame.
fn draw_matching(
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    mut lines: Gizmos<MatchLines>,
    mut rings: Gizmos<MatchRings>,
) {
    let Some(matching) = &position.matching else {
        return;
    };
    let (width, height) = (static_lvl.width, static_lvl.height);
    let center = |cell: Pos| grid_to_world(cell.0, width, height, 0.0).truncate();
    let ring = 0.12 * TILE_SIZE;
    for pair in matching.pairs.iter().filter(|pair| pair.pushes > 0) {
        let (from, to) = (center(pair.box_at), center(pair.goal));
        let direction = (to - from).normalize();
        lines.line_2d(
            from + direction * 0.34 * TILE_SIZE,
            to - direction * ring,
            MATCH_COLOR,
        );
        rings.circle_2d(Isometry2d::from_translation(to), ring, MATCH_COLOR);
    }
}

/// The UI layer the push counts are drawn on, under the rest of the UI.
#[derive(Component)]
struct MatchCountLayer;

/// A push count's box, centered on a point of the board by
/// `place_match_counts`.
#[derive(Component)]
struct MatchCountAt(Vec2);

/// The box a push count is centered in, in UI units.
const MATCH_COUNT_BOX: Vec2 = Vec2::new(40.0, 24.0);

/// Puts each line's push count, framed, at its middle.
fn show_match_counts(
    layers: Res<Layers>,
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    count_layers: Query<Entity, With<MatchCountLayer>>,
    mut commands: Commands,
) {
    for layer in &count_layers {
        commands.entity(layer).despawn();
    }
    let Some(matching) = &position.matching else {
        return;
    };
    if !layers.is_on(Layer::Matching) {
        return;
    }
    let (width, height) = (static_lvl.width, static_lvl.height);
    let center = |cell: Pos| grid_to_world(cell.0, width, height, 0.0).truncate();
    commands
        .spawn((
            MatchCountLayer,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
            // Under the bars, the panel and the chooser.
            GlobalZIndex(-1),
        ))
        .with_children(|count_layer| {
            for pair in matching.pairs.iter().filter(|pair| pair.pushes > 0) {
                let middle = (center(pair.box_at) + center(pair.goal)) / 2.0;
                count_layer
                    .spawn((
                        MatchCountAt(middle),
                        Node {
                            position_type: PositionType::Absolute,
                            width: px(MATCH_COUNT_BOX.x),
                            height: px(MATCH_COUNT_BOX.y),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ))
                    .with_children(|count| {
                        count
                            .spawn((
                                Node {
                                    padding: UiRect::axes(px(4), px(0)),
                                    border: UiRect::all(px(1)),
                                    border_radius: BorderRadius::all(px(4)),
                                    ..default()
                                },
                                BorderColor::all(MATCH_FRAME_COLOR),
                                BackgroundColor(LABEL_COLOR),
                            ))
                            .with_child((
                                Text::new(pair.pushes.to_string()),
                                TextFont {
                                    font_size: FontSize::Px(SMALL_FONT_SIZE),
                                    ..default()
                                },
                                TextColor(MATCH_COLOR),
                                // See `spawn_key_hint`.
                                Node {
                                    top: px(SMALL_FONT_SIZE * KEYCAP_TEXT_DROP),
                                    ..default()
                                },
                            ));
                    });
            }
        });
}

/// Centers each push count on its point, every frame, since the camera
/// moves the board when the window or the panel changes.
fn place_match_counts(
    cursor: Cursor,
    ui_scale: Res<UiScale>,
    mut counts: Query<(&MatchCountAt, &mut Node)>,
) {
    let Some((_, camera, camera_transform)) = cursor.parts() else {
        return;
    };
    for (MatchCountAt(point), mut node) in &mut counts {
        let Ok(at) = camera.world_to_viewport(camera_transform, point.extend(0.0)) else {
            continue;
        };
        let corner = at / ui_scale.0 - MATCH_COUNT_BOX / 2.0;
        let (left, top) = (px(corner.x), px(corner.y));
        if node.left != left || node.top != top {
            node.left = left;
            node.top = top;
        }
    }
}

/// Marks the PI-corral on the board: its area, outline and boxes.
#[derive(Component)]
struct CorralMark;

/// Tints the corral's area, outlines it with dashes where it meets the
/// rest of the board, and rings its boxes with dashes.
fn show_corral(
    layers: Res<Layers>,
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    marks: Query<Entity, With<CorralMark>>,
    root: Query<Entity, With<LevelRoot>>,
    mut commands: Commands,
) {
    for mark in &marks {
        commands.entity(mark).despawn();
    }
    let (Ok(root), Some(corral)) = (root.single(), &position.corral) else {
        return;
    };
    if !layers.is_on(Layer::Corral) {
        return;
    }
    let (width, height) = (static_lvl.width, static_lvl.height);
    let at =
        |cell: Pos, z: f32| Transform::from_translation(grid_to_world(cell.0, width, height, z));
    let dashed = |cell: &mut ChildSpawnerCommands, inset, side| {
        for index in 0..DASHES {
            cell.spawn((
                Sprite::from_color(CORRAL_COLOR, Vec2::splat(TILE_SIZE)),
                Shape::Dash { inset, side, index },
                Transform::default(),
            ));
        }
    };
    commands.entity(root).with_children(|board| {
        for &cell in &corral.cells {
            board.spawn((
                CorralMark,
                Sprite::from_color(CORRAL_TINT_COLOR, Vec2::splat(TILE_SIZE)),
                Shape::Square(FLOOR_INSET),
                at(cell, Z_FLOOR + 0.25),
            ));
            let open: Vec<Side> = Side::ALL
                .into_iter()
                .filter(|&side| {
                    let direction = match side {
                        Side::Top => Direction::Up,
                        Side::Bottom => Direction::Down,
                        Side::Left => Direction::Left,
                        Side::Right => Direction::Right,
                    };
                    cell.add_dir(direction, width, height)
                        .is_none_or(|next| !corral.cells.contains(&next))
                })
                .collect();
            // Above the goals inside the corral.
            board
                .spawn((CorralMark, at(cell, Z_GOAL + 0.3), Visibility::default()))
                .with_children(|cell| {
                    for side in open {
                        dashed(cell, FLOOR_INSET, side);
                    }
                });
        }
        for &cell in &corral.boxes {
            // Outside the crate, above the other rings.
            board
                .spawn((CorralMark, at(cell, Z_BOX - 0.05), Visibility::default()))
                .with_children(|cell| {
                    for side in Side::ALL {
                        dashed(cell, CORRAL_RING_INSET, side);
                    }
                });
        }
    });
}

/// Marks a frozen box, or the link between two, on the board.
#[derive(Component)]
struct FreezeMark;

/// The round "!" badge on a group of frozen boxes.
#[derive(Resource)]
pub struct Badge {
    circle: Handle<Mesh>,
    color: Handle<ColorMaterial>,
    /// The "!": a bar and a dot.
    bar: Handle<Mesh>,
    dot: Handle<Mesh>,
    glyph: Handle<ColorMaterial>,
}

fn setup_badge(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut commands: Commands,
) {
    commands.insert_resource(Badge {
        circle: meshes.add(Circle::new(0.17 * TILE_SIZE)),
        color: materials.add(FREEZE_COLOR),
        bar: meshes.add(Rectangle::new(0.05 * TILE_SIZE, 0.15 * TILE_SIZE)),
        dot: meshes.add(Rectangle::new(0.05 * TILE_SIZE, 0.05 * TILE_SIZE)),
        glyph: materials.add(LABEL_COLOR),
    });
}

/// Rings the frozen boxes, links neighbouring ones and puts a badge on the
/// last box of each group.
fn show_frozen_boxes(
    layers: Res<Layers>,
    position: Res<PositionAnalysis>,
    static_lvl: Res<StaticLevel>,
    badge: Res<Badge>,
    marks: Query<Entity, With<FreezeMark>>,
    root: Query<Entity, With<LevelRoot>>,
    mut commands: Commands,
) {
    for mark in &marks {
        commands.entity(mark).despawn();
    }
    let Ok(root) = root.single() else {
        return;
    };
    if !layers.is_on(Layer::FrozenBoxes) || position.frozen.is_empty() {
        return;
    }
    let (width, height) = (static_lvl.width, static_lvl.height);
    let frozen = &position.frozen;
    let at =
        |cell: Pos, z: f32| Transform::from_translation(grid_to_world(cell.0, width, height, z));
    commands.entity(root).with_children(|board| {
        for &cell in frozen {
            // Behind the crate, which covers all but a ring.
            board.spawn((
                FreezeMark,
                Sprite::from_color(FREEZE_COLOR, Vec2::splat(TILE_SIZE)),
                Shape::Square(FREEZE_RING_INSET),
                at(cell, Z_BOX - 0.15),
            ));
            for (toward, next) in [(Toward::Right, cell.0 + 1), (Toward::Down, cell.0 + width)] {
                let wraps = toward == Toward::Right && next % width == 0;
                if !wraps && frozen.contains(&Pos(next)) {
                    board
                        .spawn((FreezeMark, at(cell, Z_BOX - 0.15), Visibility::default()))
                        .with_child((
                            Sprite::from_color(FREEZE_COLOR, Vec2::splat(TILE_SIZE)),
                            Shape::Link(toward),
                            Transform::default(),
                        ));
                }
            }
        }
        for last in group_ends(frozen, width) {
            let corner = Vec3::new(0.38 * TILE_SIZE, 0.38 * TILE_SIZE, 0.0);
            board
                .spawn((
                    FreezeMark,
                    Mesh2d(badge.circle.clone()),
                    MeshMaterial2d(badge.color.clone()),
                    // Above walls, so it shows next to them too.
                    Transform::from_translation(
                        grid_to_world(last.0, width, height, Z_WALL + 0.5) + corner,
                    ),
                ))
                .with_children(|badge_node| {
                    badge_node.spawn((
                        Mesh2d(badge.bar.clone()),
                        MeshMaterial2d(badge.glyph.clone()),
                        Transform::from_xyz(0.0, 0.035 * TILE_SIZE, 0.01),
                    ));
                    badge_node.spawn((
                        Mesh2d(badge.dot.clone()),
                        MeshMaterial2d(badge.glyph.clone()),
                        Transform::from_xyz(0.0, -0.085 * TILE_SIZE, 0.01),
                    ));
                });
        }
    });
}

/// The last box, in cell order, of each group of neighbouring `boxes`.
fn group_ends(boxes: &[Pos], width: usize) -> Vec<Pos> {
    let neighbours = |a: Pos, b: Pos| {
        let (ax, ay, bx, by) = (a.0 % width, a.0 / width, b.0 % width, b.0 / width);
        ax.abs_diff(bx) + ay.abs_diff(by) == 1
    };
    let mut group = vec![usize::MAX; boxes.len()];
    let mut ends = Vec::new();
    for start in 0..boxes.len() {
        if group[start] != usize::MAX {
            continue;
        }
        group[start] = start;
        let mut stack = vec![start];
        let mut last = boxes[start];
        while let Some(i) = stack.pop() {
            if boxes[i].0 > last.0 {
                last = boxes[i];
            }
            for j in 0..boxes.len() {
                if group[j] == usize::MAX && neighbours(boxes[i], boxes[j]) {
                    group[j] = start;
                    stack.push(j);
                }
            }
        }
        ends.push(last);
    }
    ends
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

fn matching_status(matching: Option<&Matching>) -> Status {
    match matching {
        Some(matching) => Status {
            head: format!("Pushes to go: at least {}", matching.lower_bound),
            body: "Each box counted to the goal it's matched with, as if the other boxes weren't there.",
            color: MATCH_COLOR,
        },
        None => Status {
            head: "Deadlock: no matching".to_owned(),
            body: "The boxes can't all get onto goals of their own. Undo to get out.",
            color: MATCH_COLOR,
        },
    }
}

fn corral_status(corral: Option<&Corral>) -> Status {
    match corral {
        Some(_) => Status {
            head: "PI-corral: boxes to push first".to_owned(),
            body: "One of the boxes ringed in violet has to go into the closed area some time. Doing it first loses nothing.",
            color: CORRAL_COLOR,
        },
        None => Status {
            head: "No PI-corral".to_owned(),
            body: "Areas the player can't reach, closed off by boxes that can only be pushed in, show up here.",
            color: CORRAL_COLOR,
        },
    }
}

fn frozen_boxes_status(frozen: &[Pos]) -> Status {
    if frozen.is_empty() {
        Status {
            head: "No frozen boxes".to_owned(),
            body: "Boxes that walls and other boxes hold for good show up here.",
            color: FREEZE_COLOR,
        }
    } else {
        Status {
            head: "Deadlock: frozen boxes".to_owned(),
            body: "Boxes ringed in red can never get out. Undo to free them.",
            color: FREEZE_COLOR,
        }
    }
}

fn dead_squares_status(analysis: &Analysis, boxes: impl Iterator<Item = Pos>) -> Status {
    let dead: Vec<Pos> = analysis.dead_squares().collect();
    if boxes.into_iter().any(|cell| dead.contains(&cell)) {
        Status {
            head: "Deadlock: boxes on dead squares".to_owned(),
            body: "Boxes on hatched squares can never reach a goal. Undo to get out.",
            color: DEAD_COLOR,
        }
    } else {
        Status {
            head: format!("Dead squares: {}", dead.len()),
            body: "Boxes on hatched squares can never reach a goal.",
            color: DEAD_COLOR,
        }
    }
}

/// Rebuilds the layer rows and the status of the enabled layers.
fn update_panel(
    layers: Res<Layers>,
    analysis: Res<LevelAnalysis>,
    position: Res<PositionAnalysis>,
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
        && !position.is_changed()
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
            Layer::FrozenBoxes => frozen_boxes_status(&position.frozen),
            Layer::Corral => corral_status(position.corral.as_ref()),
            Layer::Matching => matching_status(position.matching.as_ref()),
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
    use super::{group_ends, hatch_image};
    use bevyban_core::Pos;

    #[test]
    fn each_group_of_neighbours_ends_at_its_last_box() {
        // On a 10-wide board: a pair in a row, a column of two, a lone box.
        let boxes = [Pos(11), Pos(12), Pos(35), Pos(45), Pos(70)];
        assert_eq!(group_ends(&boxes, 10), vec![Pos(12), Pos(45), Pos(70)]);
        // Cells 19 and 20 are only next to each other across a row's end.
        assert_eq!(group_ends(&[Pos(19), Pos(20)], 10), vec![Pos(19), Pos(20)]);
    }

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
