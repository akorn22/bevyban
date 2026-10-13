use crate::components::{
    HudBar, HudText, Inset, KeyHints, LevelInfoText, ProgressText, SolverText,
};
use crate::loader::LevelPack;
use crate::mode::Mode;
use crate::mode::{List, Replay};
use crate::resources::{
    CurrentLevelPack, DynamicLevel, LevelPacks, ProgressStats, ReplaySpeed, Solution, SolutionTask,
    SolverSettings, StaticLevel, TargetLevel, TilePixels,
};
use crate::spawner::TILE_SIZE;
use crate::spawner::spawn_key_hint;
use bevy::asset::Assets;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevyban_core::MoveType;
use std::time::{Duration, Instant};

/// Minimum height of the HUD bars in logical pixels. They grow when their
/// text wraps; `fit_camera` measures their actual size.
pub const TOP_BAR_HEIGHT: f32 = 32.0;
pub const BOTTOM_BAR_HEIGHT: f32 = 48.0;
/// Free space around the board.
const BOARD_MARGIN: f32 = 16.0;
/// Small levels are enlarged up to this factor, not further.
const MAX_ZOOM: f32 = 2.0;

pub const BAR_COLOR: Color = Color::srgba(0.08, 0.08, 0.1, 0.85);
pub const HINT_COLOR: Color = Color::srgb(0.6, 0.6, 0.65);
pub const FONT_SIZE: f32 = 15.0;
pub const SMALL_FONT_SIZE: f32 = 13.0;

/// `(key, action)` pairs shown in the bottom bar in `mode`, laid out in
/// `KEY_HINT_ROWS` rows of `KEY_HINT_COLUMNS`. The chooser overlay shows its
/// own, see `chooser_key_hints`.
pub fn key_hints(mode: Mode) -> &'static [(&'static str, &'static str)] {
    match mode {
        Mode::Playing => &[
            ("Z", "solve"),
            ("S", "solver"),
            ("E", "heuristic"),
            ("U", "undo"),
            ("R", "reset"),
            ("N/M", "level"),
            ("P", "packs"),
            ("G", "levels"),
        ],
        Mode::Solving => &[("Esc", "cancel")],
        Mode::Replaying => &[
            ("Esc", "stop"),
            ("F", "finish"),
            ("Space", "pause"),
            ("+/-", "speed"),
        ],
        Mode::Choosing(_) => &[],
    }
}

/// `(key, action)` pairs shown in the chooser overlay for `list`.
pub fn chooser_key_hints(list: List) -> &'static [(&'static str, &'static str)] {
    match list {
        List::Packs => &[
            ("Enter", "open"),
            ("Esc", "close"),
            ("j/k", "move"),
            ("PgUp/Dn", "page"),
            ("0-9", "go to"),
            ("G", "levels"),
        ],
        List::Levels => &[
            ("Enter", "play"),
            ("Esc", "close"),
            ("j/k", "move"),
            ("PgUp/Dn", "page"),
            ("0-9", "go to"),
            ("P", "packs"),
        ],
    }
}
pub const KEY_HINT_COLUMNS: u16 = 4;
/// Fixed, so the bottom bar keeps its height when the hints change.
pub const KEY_HINT_ROWS: u16 = 2;
pub const KEY_HINT_ROW_HEIGHT: f32 = 18.0;
pub const KEY_COLOR: Color = Color::srgb(0.95, 0.95, 0.95);
pub const KEYCAP_COLOR: Color = Color::srgb(0.25, 0.25, 0.3);

/// The window size the UI layout is designed for.
const DESIGN_SIZE: Vec2 = Vec2::new(800.0, 600.0);
const MAX_UI_SCALE: f32 = 3.0;

/// Scales the UI with the window, so text and bars stay readable on large
/// screens: by how many times the design size fits, in quarter steps, since
/// every new scale renders the fonts at new sizes.
pub fn scale_ui(window: Query<&Window, With<PrimaryWindow>>, mut ui_scale: ResMut<UiScale>) {
    let Ok(window) = window.single() else {
        return;
    };
    let scale = ui_scale_for(window.size());
    if ui_scale.0 != scale {
        ui_scale.0 = scale;
    }
}

fn ui_scale_for(window: Vec2) -> f32 {
    let fits = (window / DESIGN_SIZE).min_element();
    ((fits * 4.0).floor() / 4.0).clamp(1.0, MAX_UI_SCALE)
}

/// Scales and moves the camera so the level fills the space between the HUD
/// bars, for every level and window size.
pub fn fit_camera(
    static_lvl: If<Res<StaticLevel>>,
    window: Query<&Window, With<PrimaryWindow>>,
    ui_scale: Res<UiScale>,
    bars: Query<(&HudBar, &ComputedNode)>,
    mut camera: Query<(&mut Projection, &mut Transform), With<Camera2d>>,
    mut tile_pixels: ResMut<TilePixels>,
) {
    let (Ok(window), Ok((mut projection, mut transform))) = (window.single(), camera.single_mut())
    else {
        return;
    };
    let Projection::Orthographic(ortho) = projection.as_ref() else {
        return;
    };
    let current_scale = ortho.scale;

    // Heights of the bars in window pixels (not UI units, which `UiScale`
    // enlarges), falling back to their minimum before the first layout.
    let (mut top, mut bottom) = (TOP_BAR_HEIGHT * ui_scale.0, BOTTOM_BAR_HEIGHT * ui_scale.0);
    let margin = BOARD_MARGIN * ui_scale.0;
    for (bar, node) in &bars {
        let height = node.size().y / window.scale_factor();
        match bar {
            HudBar::Top => top = top.max(height),
            HudBar::Bottom => bottom = bottom.max(height),
        }
    }

    // Everything below is in physical pixels, so that tiles are a whole
    // number of them and their edges land exactly on pixels: otherwise the
    // gaps between tiles come out one or two pixels wide.
    let pixels = window.scale_factor();
    let (width, height) = (static_lvl.width as f32, static_lvl.height as f32);
    let free_width = ((window.width() - 2.0 * margin) * pixels).max(1.0);
    let free_height = ((window.height() - top - bottom - 2.0 * margin) * pixels).max(1.0);
    let tile = (free_width / width)
        .min(free_height / height)
        .min(TILE_SIZE * MAX_ZOOM * pixels)
        .floor()
        .max(1.0);
    // Physical pixels per world unit, and world units per window pixel.
    let zoom = tile / TILE_SIZE;
    let scale = pixels / zoom;

    // The level is centered on the origin. The camera centers it between the
    // bars instead of in the whole window, moved by less than a pixel so the
    // board's top left corner falls on one.
    let (window_width, window_height) = (
        window.physical_width() as f32,
        window.physical_height() as f32,
    );
    let left = window_width / 2.0 - width * tile / 2.0;
    let x = left.fract() / zoom;
    let centered_y = (top - bottom) / 2.0 * pixels;
    let board_top = (window_height / 2.0 - height * tile / 2.0 + centered_y).round();
    let y = (board_top - window_height / 2.0 + height * tile / 2.0) / zoom;

    // Only write on change, so change detection stays quiet.
    if current_scale != scale
        && let Projection::Orthographic(ortho) = projection.as_mut()
    {
        ortho.scale = scale;
    }
    if transform.translation.x != x || transform.translation.y != y {
        transform.translation.x = x;
        transform.translation.y = y;
    }
    tile_pixels.set_if_neq(TilePixels(tile));
}

/// Sizes the board's sprites for the tile size in `TilePixels`, with each
/// `Inset` rounded to whole pixels (at least one, so neighbouring tiles stay
/// apart), so every gap on the board is equally wide.
pub fn fit_tile_sprites(
    tile_pixels: Res<TilePixels>,
    mut sprites: Query<(Ref<Inset>, &mut Sprite)>,
) {
    let tile = tile_pixels.0;
    if tile <= 0.0 {
        return;
    }
    for (inset, mut sprite) in &mut sprites {
        if !tile_pixels.is_changed() && !inset.is_added() {
            continue;
        }
        // At most what leaves one pixel of sprite, for tiny tiles.
        let pixels = (tile * inset.0 / TILE_SIZE)
            .round()
            .max(1.0)
            .min(((tile - 1.0) / 2.0).floor().max(0.0));
        let side = (tile - 2.0 * pixels) * TILE_SIZE / tile;
        let size = Some(Vec2::splat(side));
        if sprite.custom_size != size {
            sprite.custom_size = size;
        }
    }
}

pub fn update_hud(
    static_lvl: If<Res<StaticLevel>>,
    dynamic_lvl: If<Res<DynamicLevel>>,
    mut query: Query<&mut Text, With<HudText>>,
) {
    let Ok(mut text) = query.single_mut() else {
        return;
    };

    let (moves, pushes) = (*dynamic_lvl)
        .iter()
        .fold((0, 0), |(moves, pushes), i| match i.0 {
            MoveType::Init => (moves, pushes),
            MoveType::Move => (moves + 1, pushes),
            MoveType::Push => (moves, pushes + 1),
        });
    let won = dynamic_lvl
        .last()
        .unwrap()
        .1
        .boxes
        .keys()
        .all(|pos| static_lvl.0.goals.contains(pos.0));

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
    solution: If<Res<SolutionTask>>,
    mut stats: ResMut<ProgressStats>,
    mut query: Query<&mut Text, With<ProgressText>>,
) {
    let Some(p) = solution.receiver.try_iter().last() else {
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
    current_pack: If<Res<CurrentLevelPack>>,
    target_level: Res<TargetLevel>,
    level_pack_assets: Res<Assets<LevelPack>>,
    mut text: Query<&mut Text, With<LevelInfoText>>,
) {
    let Ok(mut text) = text.single_mut() else {
        return;
    };

    let Some(pack) = level_pack_assets.get(&current_pack.handle) else {
        return;
    };

    let Some(pack_info) = packs.packs.get(current_pack.index) else {
        return;
    };

    let number = target_level.level + 1;
    text.0 = format!(
        "{}{SEPARATOR}Level {number} / {}",
        pack_info.name,
        pack.levels.len(),
    );

    let Some(level) = pack.levels.get(target_level.level) else {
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
    solution: If<Res<Solution>>,
    speed: Res<ReplaySpeed>,
    replay: Res<State<Replay>>,
    mut query: Query<&mut Text, With<ProgressText>>,
) {
    let Ok(mut text) = query.single_mut() else {
        return;
    };

    text.0 = format!(
        "Replay {} / {}{SEPARATOR}{} steps/s",
        solution.i,
        solution.s.len(),
        speed.steps_per_second(),
    );
    if *replay.get() == Replay::Paused {
        text.0.push_str(&format!("{SEPARATOR}paused"));
    }
}

/// Shows the keys of the current mode in the bottom bar.
pub fn update_key_hints(
    mode: Res<State<Mode>>,
    mut shown: Local<Option<Mode>>,
    grid: Query<Entity, With<KeyHints>>,
    mut commands: Commands,
) {
    let mode = *mode.get();
    if *shown == Some(mode) {
        return;
    }
    let Ok(grid) = grid.single() else {
        return;
    };

    commands
        .entity(grid)
        .despawn_children()
        .with_children(|grid| {
            for &(key, action) in key_hints(mode) {
                spawn_key_hint(grid, key, action);
            }
        });
    *shown = Some(mode);
}

/// `author` without a repeated title: some packs write "Name - Title".
pub fn author_without_title<'a>(author: &'a str, title: &str) -> &'a str {
    author
        .strip_suffix(title)
        .and_then(|author| author.strip_suffix(" - "))
        .unwrap_or(author)
}

#[cfg(test)]
mod tests {
    use super::{author_without_title, ui_scale_for};
    use bevy::math::Vec2;

    #[test]
    fn ui_scales_in_quarter_steps() {
        assert_eq!(ui_scale_for(Vec2::new(800.0, 600.0)), 1.0);
        // Never smaller than designed, never larger than 3x.
        assert_eq!(ui_scale_for(Vec2::new(640.0, 480.0)), 1.0);
        assert_eq!(ui_scale_for(Vec2::new(7680.0, 4320.0)), 3.0);
        // 2560x1440 minus window decorations: the height decides.
        assert_eq!(ui_scale_for(Vec2::new(2560.0, 1400.0)), 2.25);
        // A wide but low window stays small.
        assert_eq!(ui_scale_for(Vec2::new(2560.0, 700.0)), 1.0);
    }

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
