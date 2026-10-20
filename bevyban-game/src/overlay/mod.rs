//! The analysis overlay: what the solver knows about the position, drawn on
//! the board in layers. `Tab` opens a side panel listing them, where each
//! layer's number toggles it; layers stay on with the panel closed.

mod corral;
mod dead;
mod distances;
mod freeze;
mod matching;
mod panel;

use crate::hud::camera::TilePixels;
use crate::keymap::{Keys, OverlayKey};
use crate::level::{History, StaticLevel};
use crate::look::palette::{CORRAL_COLOR, DEAD_COLOR, DISTANCE_COLOR, FREEZE_COLOR, MATCH_COLOR};
use crate::look::shapes::fit_shapes;
use crate::mode::Mode;
use crate::pick::mouse::Cursor;
use bevy::prelude::*;
use bevyban_core::{MoveState, Pos};
use bevyban_solver::analysis::{Analysis, Corral, Matching};
use corral::show_corral;
use dead::{fit_hatch, setup_hatch, show_dead_squares};
use distances::show_distances;
use freeze::{setup_badge, show_frozen_boxes};
use matching::{MatchLines, MatchRings, draw_matching, fit_match_gizmos, show_match_counts};
use panel::{despawn_panel, spawn_panel, update_panel};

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
                        resource_exists::<StaticLevel>.and_then(resource_exists::<History>),
                    ),
                    toggle_panel.run_if(playing_or_replaying.clone()),
                    toggle_layers.run_if(playing_or_replaying.and_then(in_state(Panel::Open))),
                    fit_hatch,
                    show_dead_squares.after(analyse).before(fit_shapes).run_if(
                        resource_exists::<LevelAnalysis>.and_then(
                            resource_changed::<Layers>.or_else(resource_changed::<LevelAnalysis>),
                        ),
                    ),
                    show_corral.after(analyse).before(fit_shapes).run_if(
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
                                .or_else(resource_changed::<PositionAnalysis>)
                                .or_else(resource_changed::<TilePixels>),
                        ),
                    ),
                    show_distances.after(analyse).run_if(
                        resource_exists::<LevelAnalysis>.and_then(
                            resource_changed::<Layers>
                                .or_else(resource_changed::<LevelAnalysis>)
                                .or_else(resource_changed::<History>)
                                .or_else(resource_changed::<TilePixels>),
                        ),
                    ),
                    place_pinned.after(show_match_counts).after(show_distances),
                    show_frozen_boxes.after(analyse).before(fit_shapes).run_if(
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Layer {
    DeadSquares,
    FrozenBoxes,
    Corral,
    Matching,
    Distances,
}

impl Layer {
    /// In panel order; a layer's number is its place here, from 1.
    pub const ALL: [Layer; 5] = [
        Layer::DeadSquares,
        Layer::FrozenBoxes,
        Layer::Corral,
        Layer::Matching,
        Layer::Distances,
    ];

    fn index(self) -> usize {
        self as usize
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Layer::DeadSquares => "Dead squares",
            Layer::FrozenBoxes => "Freeze deadlocks",
            Layer::Corral => "PI-corrals",
            Layer::Matching => "Box → goal matching",
            Layer::Distances => "Push distances",
        }
    }

    /// The colour the layer is drawn in, for its swatch in the panel.
    fn color(self) -> Color {
        match self {
            Layer::DeadSquares => DEAD_COLOR,
            Layer::FrozenBoxes => FREEZE_COLOR,
            Layer::Corral => CORRAL_COLOR,
            Layer::Matching => MATCH_COLOR,
            Layer::Distances => DISTANCE_COLOR,
        }
    }
}

/// The layers turned on, kept across levels.
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub struct Layers {
    on: [bool; Layer::ALL.len()],
    /// The layer turned on last, whose status the panel explains.
    explained: Option<Layer>,
}

impl Layers {
    pub fn is_on(&self, layer: Layer) -> bool {
        self.on[layer.index()]
    }

    fn toggle(&mut self, layer: Layer) {
        self.on[layer.index()] ^= true;
        if self.is_on(layer) {
            self.explained = Some(layer);
        } else if self.explained == Some(layer) {
            self.explained = None;
        }
    }

    /// Whether the panel explains `layer`'s status, see `Status::deadlock`.
    fn explains(&self, layer: Layer) -> bool {
        self.explained == Some(layer)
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

/// The panel is on screen: open, and not covered by the chooser or the
/// settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PanelShown;

impl ComputedStates for PanelShown {
    type SourceStates = (Panel, Mode);

    fn compute((panel, mode): (Panel, Mode)) -> Option<Self> {
        let covered = matches!(mode, Mode::Choosing(_) | Mode::Settings);
        (panel == Panel::Open && !covered).then_some(PanelShown)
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
    history: Res<History>,
    mut commands: Commands,
) {
    let state = || history.current().to_move_state(&static_lvl);
    match analysis {
        Some(mut analysis) if analysis.level() == &static_lvl.0 => {
            if history.is_changed() {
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
    keys: Keys<OverlayKey>,
    panel: Res<State<Panel>>,
    mut next: ResMut<NextState<Panel>>,
) {
    if keys.just(OverlayKey::Panel) {
        next.set(match panel.get() {
            Panel::Closed => Panel::Open,
            Panel::Open => Panel::Closed,
        });
    }
}

/// A layer's key toggles it while the panel is open.
fn toggle_layers(keys: Keys<OverlayKey>, mut layers: ResMut<Layers>) {
    for action in keys.pressed() {
        if let OverlayKey::Layer(layer) = action {
            layers.toggle(layer);
        }
    }
}

/// What a layer last drew, so it only redraws when that changes. Moves that
/// change nothing for a layer, or other layers being toggled, then leave
/// its marks alone instead of replacing them, which flickered.
pub(super) struct Drawn<T>(Option<T>);

impl<T> Default for Drawn<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: PartialEq> Drawn<T> {
    /// Records that `now` is drawn, returning whether it wasn't already.
    pub(super) fn update(&mut self, now: T) -> bool {
        let changed = self.0.as_ref() != Some(&now);
        self.0 = Some(now);
        changed
    }
}

/// A UI node pinned to a point of the board: its top left corner goes
/// `offset` UI units from where the point is on screen.
#[derive(Component)]
pub struct Pinned {
    pub point: Vec2,
    pub offset: Vec2,
}

/// Moves pinned nodes to their points, every frame, since the camera moves
/// the board when the window or the panel changes.
fn place_pinned(cursor: Cursor, ui_scale: Res<UiScale>, mut nodes: Query<(&Pinned, &mut Node)>) {
    let Some((_, camera, camera_transform)) = cursor.parts() else {
        return;
    };
    for (pinned, mut node) in &mut nodes {
        let Ok(at) = camera.world_to_viewport(camera_transform, pinned.point.extend(0.0)) else {
            continue;
        };
        let corner = at / ui_scale.0 + pinned.offset;
        let (left, top) = (px(corner.x), px(corner.y));
        if node.left != left || node.top != top {
            node.left = left;
            node.top = top;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Layer, Layers};

    #[test]
    fn the_layer_turned_on_last_is_explained() {
        let mut layers = Layers::default();
        layers.toggle(Layer::DeadSquares);
        layers.toggle(Layer::Corral);
        assert!(layers.explains(Layer::Corral));
        assert!(!layers.explains(Layer::DeadSquares));
        // Turning another layer off keeps the explanation.
        layers.toggle(Layer::DeadSquares);
        assert!(layers.explains(Layer::Corral));
        // Turning the explained one off drops it.
        layers.toggle(Layer::Corral);
        assert!(!layers.explains(Layer::Corral));
    }
}
