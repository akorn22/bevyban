//! The HUD: the level and move counts in the top bar, the solver's status
//! and the key hints in the bottom bar, see `hints`, and the camera that
//! fits the board between them, see `camera`.

pub mod camera;
pub mod hints;

use crate::check::CheckText;
use crate::level::{CurrentLevel, History, LevelPack, LevelPacks, StaticLevel};
use crate::mode::{Mode, Replay};
use crate::replay::{Playback, ReplayKind, ReplaySpeed, ReplaySteps};
use crate::solving::{ProgressStats, SolutionTask, SolverSettings, check_for_solution};
use bevy::asset::uuid_handle;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevyban_core::MoveType;
use camera::{TilePixels, fit_camera, scale_ui, spawn_camera};
use hints::{KEY_HINT_COLUMNS, KEY_HINT_ROW_HEIGHT, KEY_HINT_ROWS, KeyHints, update_key_hints};
use std::time::Duration;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TilePixels>()
            .add_systems(Startup, (use_full_font, spawn_hud, spawn_camera))
            .add_systems(
                Update,
                (
                    // Before the result check, so the final status isn't
                    // overwritten by the last progress report.
                    update_solver_progress
                        .before(check_for_solution)
                        .run_if(in_state(Mode::Solving)),
                    update_replay_text.run_if(in_state(Mode::Replaying)),
                    update_key_hints,
                    update_hud,
                    update_solver_text,
                    scale_ui.before(fit_camera),
                    fit_camera,
                    update_level_info,
                ),
            );
    }
}

/// Minimum height of the HUD bars in logical pixels. They grow when their
/// text wraps; `fit_camera` measures their actual size.
pub const TOP_BAR_HEIGHT: f32 = 32.0;
pub const BOTTOM_BAR_HEIGHT: f32 = 48.0;
/// The gap between a side panel and the window's right edge, see `overlay`.
pub const RIGHT_PANEL_GAP: f32 = 12.0;

pub const BAR_COLOR: Color = Color::srgba(0.08, 0.08, 0.1, 0.85);
pub const HINT_COLOR: Color = Color::srgb(0.6, 0.6, 0.65);
pub const FONT_SIZE: f32 = 15.0;
pub const SMALL_FONT_SIZE: f32 = 13.0;

/// The look of the panels that cover the board, the chooser and the settings
/// page: a darkened window with the panel between the HUD bars.
pub const BACKDROP_COLOR: Color = Color::srgba(0.0, 0.0, 0.0, 0.8);
pub const PANEL_COLOR: Color = Color::srgb(0.12, 0.12, 0.14);
/// The lines that divide a panel.
pub const RULE_COLOR: Color = Color::srgb(0.2, 0.2, 0.24);
/// The highlighted row of a list.
pub const CURSOR_COLOR: Color = Color::srgb(0.25, 0.25, 0.32);
/// Space between a panel and the HUD bars or window edges.
pub const PANEL_MARGIN: f32 = 12.0;

pub fn update_hud(
    static_lvl: If<Res<StaticLevel>>,
    history: If<Res<History>>,
    mut query: Query<&mut Text, With<HudText>>,
) {
    let Ok(mut text) = query.single_mut() else {
        return;
    };

    let (moves, pushes) = history
        .kinds()
        .fold((0, 0), |(moves, pushes), kind| match kind {
            MoveType::Init => (moves, pushes),
            MoveType::Move => (moves + 1, pushes),
            MoveType::Push => (moves, pushes + 1),
        });
    let won = static_lvl.all_on_goals(history.current().boxes.iter().copied());

    text.0 = format!("Moves {moves}{SEPARATOR}Pushes {pushes}");
    if won {
        text.0.push_str(&format!("{SEPARATOR}Solved!"));
    }
}

pub fn update_solver_text(
    settings: Res<SolverSettings>,
    mode: Res<State<Mode>>,
    mut query: Query<&mut Text, With<SolverText>>,
) {
    let Ok(mut text) = query.single_mut() else {
        return;
    };

    text.0 = format!("Solver: {}", settings.label());
    if *mode.get() == Mode::Solving {
        text.0.push_str(&format!("{SEPARATOR}solving..."));
    }
}

pub fn update_solver_progress(
    task: If<Res<SolutionTask>>,
    mut stats: ResMut<ProgressStats>,
    mut query: Query<&mut Text, With<ProgressText>>,
) {
    let Some(p) = task.receiver.try_iter().last() else {
        return;
    };
    let Ok(mut text) = query.single_mut() else {
        return;
    };

    let now = Instant::now();
    stats.samples.push_back((now, p.expanded));

    // Rate over the last 2 seconds.
    let window = Duration::from_secs(2);
    while stats
        .samples
        .front()
        .is_some_and(|(time, _)| now.duration_since(*time) > window)
    {
        stats.samples.pop_front();
    }

    let rate = stats.samples.front().and_then(|&(time, expanded)| {
        let dt = now.duration_since(time).as_secs_f64();
        (dt > 0.0).then(|| (p.expanded - expanded) as f64 / dt)
    });

    text.0 = format!("expanded {}", compact(p.expanded as f64));
    if let Some(rate) = rate {
        text.0.push_str(&format!(" ({}/s)", compact(rate)));
    }
    text.0.push_str(&format!(
        "{SEPARATOR}visited {}{SEPARATOR}frontier {}",
        compact(p.visited as f64),
        compact(p.frontier as f64),
    ));
}

/// Separates items on one HUD line. The default font has no middle dot.
pub const SEPARATOR: &str = " | ";

/// Short number for the HUD: 950, 12.3k, 4.5M.
fn compact(value: f64) -> String {
    if value < 1e3 {
        format!("{value:.0}")
    } else if value < 1e6 {
        format!("{:.1}k", value / 1e3)
    } else {
        format!("{:.1}M", value / 1e6)
    }
}

pub fn update_level_info(
    packs: Res<LevelPacks>,
    current: If<Res<CurrentLevel>>,
    level_pack_assets: Res<Assets<LevelPack>>,
    mut text: Query<&mut Text, With<LevelInfoText>>,
) {
    let Ok(mut text) = text.single_mut() else {
        return;
    };
    let Some(pack_info) = packs.packs.get(current.pack) else {
        return;
    };
    let Some(pack) = level_pack_assets.get(&pack_info.handle) else {
        return;
    };

    let number = current.level + 1;
    text.0 = format!(
        "{}{SEPARATOR}Level {number} / {}",
        pack_info.name,
        pack.levels.len(),
    );

    let Some(level) = pack.levels.get(current.level) else {
        return;
    };
    // Many packs title their levels with just the number.
    let title = level
        .title
        .as_deref()
        .filter(|title| *title != number.to_string());
    match (title, level.author.as_deref()) {
        (Some(title), Some(author)) => {
            let author = author_without_title(author, title);
            text.0 += &format!("{SEPARATOR}{title} by {author}");
        }
        (Some(title), None) => text.0 += &format!("{SEPARATOR}{title}"),
        (None, Some(author)) => text.0 += &format!("{SEPARATOR}by {author}"),
        (None, None) => {}
    }
}

pub fn update_replay_text(
    playback: If<Res<Playback>>,
    speed: Res<ReplaySpeed>,
    steps: Res<ReplaySteps>,
    replay: Res<State<Replay>>,
    mut query: Query<&mut Text, With<ProgressText>>,
) {
    let Ok(mut text) = query.single_mut() else {
        return;
    };
    if playback.kind != ReplayKind::Solution {
        return;
    }

    text.0 = format!(
        "Replay {} / {}{SEPARATOR}{} {}/s",
        playback.next,
        playback.steps.len(),
        speed.steps_per_second(),
        steps.unit(),
    );
    if *replay.get() == Replay::Paused {
        text.0.push_str(&format!("{SEPARATOR}paused"));
    }
}

/// `author` without a repeated title: some packs write "Name - Title".
pub fn author_without_title<'a>(author: &'a str, title: &str) -> &'a str {
    author
        .strip_suffix(title)
        .and_then(|author| author.strip_suffix(" - "))
        .unwrap_or(author)
}

#[derive(Component)]
pub struct HudText;

#[derive(Component)]
pub struct ProgressText;

#[derive(Component)]
pub struct SolverText;

/// A HUD bar or side panel; the board is fitted into the space they leave
/// free.
#[derive(Component)]
pub enum HudBar {
    Top,
    Bottom,
    /// A panel at the right, see `overlay`.
    Right,
}

#[derive(Component)]
pub struct LevelInfoText;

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
                    column
                        .spawn((Text::new(""), font(), SolverText))
                        .with_child((TextSpan::new(""), font(), TextColor(HINT_COLOR), CheckText));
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

/// Fira Code 6.2 (OFL-1.1, see `assets/fonts`). Bevy's built-in font only
/// covers ASCII, so names like "François" in the level packs would show as
/// "Fran?ois".
const FONT: &[u8] = include_bytes!("../../assets/fonts/FiraCode-Medium.ttf");

/// How wide a character of `FONT` is in font sizes: Fira Code's advance,
/// 1200 of its 1950 units per em. The font is monospaced, so text on the
/// board is measured without laying it out.
pub const ADVANCE_OF_FONT: f32 = 1200.0 / 1950.0;

/// A line of text's height in font sizes, Bevy's default `LineHeight`.
pub const LINE_OF_FONT: f32 = 1.2;

/// Fira Code's SemiBold, for headings, see `BOLD`.
const BOLD_FONT: &[u8] = include_bytes!("../../assets/fonts/FiraCode-SemiBold.ttf");

/// The heavier font for headings, e.g. `TextFont { font: BOLD.into(), .. }`.
pub const BOLD: Handle<Font> = uuid_handle!("255aa930-0a62-49c8-bbcb-a27c19977319");

/// Puts `FONT` in place of Bevy's default font, which all text here uses,
/// and loads `BOLD_FONT` for `BOLD`.
fn use_full_font(mut fonts: ResMut<Assets<Font>>) {
    fonts
        .insert(AssetId::default(), Font::from_bytes(FONT.to_vec()))
        .expect("the default font handle can be replaced");
    fonts
        .insert(&BOLD, Font::from_bytes(BOLD_FONT.to_vec()))
        .expect("the bold font handle is free");
}

/// Keeps the panel of the backdrop marked `M` between the HUD bars, whose
/// heights change with the window (the bottom one wraps), so it never covers
/// them.
pub fn fit_between_bars<M: Component>(
    bars: Query<(&HudBar, &ComputedNode)>,
    mut backdrop: Query<&mut Node, With<M>>,
) {
    let Ok(mut node) = backdrop.single_mut() else {
        return;
    };
    let (mut top, mut bottom) = (px(PANEL_MARGIN), px(PANEL_MARGIN));
    for (bar, computed) in &bars {
        let height = px(computed.size().y * computed.inverse_scale_factor() + PANEL_MARGIN);
        match bar {
            HudBar::Top => top = height,
            HudBar::Bottom => bottom = height,
            // The analysis panel is hidden behind these panels.
            HudBar::Right => {}
        }
    }
    // Only write on change, so change detection stays quiet.
    if node.padding.top != top || node.padding.bottom != bottom {
        node.padding.top = top;
        node.padding.bottom = bottom;
    }
}

#[cfg(test)]
mod tests {
    use super::author_without_title;

    #[test]
    fn repeated_titles_are_dropped_from_authors() {
        assert_eq!(
            author_without_title("GRIGoRusha - Bardak #01", "Bardak #01"),
            "GRIGoRusha"
        );
        assert_eq!(
            author_without_title("GRIGoRusha", "Bardak #01"),
            "GRIGoRusha"
        );
        // Only after the separator.
        assert_eq!(author_without_title("Mr Spade", "Spade"), "Mr Spade");
    }
}
