//! The settings page, shown while `Mode::Settings`: sections on the left,
//! the highlighted section's settings on the right. F10 opens and closes
//! it; its own keys are `SettingsKey`. Every change applies at once, and
//! the settings plugin saves it.

use crate::hud::hints::{KEY_COLOR, KEYCAP_COLOR, KEYCAP_TEXT_DROP, spawn_key_hint};
use crate::hud::{
    BACKDROP_COLOR, BOLD, CURSOR_COLOR, FONT_SIZE, HINT_COLOR, PANEL_COLOR, PANEL_MARGIN,
    RULE_COLOR, SMALL_FONT_SIZE, fit_between_bars,
};
use crate::keymap::{Actions, Column, Columns, KeySettings, Keymap, Keymaps, Keys, SettingsKey};
use crate::look::palette::{GOAL_COLOR, PICK_COLOR};
use crate::mode::Mode;
use crate::replay::{ReplaySpeed, ReplaySteps};
use crate::solving::{SolverKind, SolverSettings, all_but_one_core};
use bevy::prelude::*;
use bevy::text::LetterSpacing;
use bevyban_solver::solver::HeuristicKind;
use std::num::NonZeroUsize;

pub struct PagePlugin;

impl Plugin for PagePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Page>()
            .add_systems(Update, toggle_page)
            .add_systems(OnEnter(Mode::Settings), spawn_page)
            .add_systems(
                Update,
                (page_input, show_page, fit_between_bars::<PageBackdrop>)
                    .chain()
                    .after(toggle_page)
                    .run_if(in_state(Mode::Settings)),
            );
    }
}

/// The "GAME" and "KEYS" headings of the section list.
const HEADING_COLOR: Color = Color::srgb(0.8, 0.8, 0.84);
/// A faint grey for what isn't there: empty keys, notes.
const FAINT_COLOR: Color = Color::srgb(0.42, 0.42, 0.47);
/// A fixed key's keycap, darker than one that can change.
const FIXED_KEYCAP_COLOR: Color = Color::srgb(0.165, 0.165, 0.196);
const KEY_CELL_WIDTH: f32 = 140.0;
const KEY_ROW_HEIGHT: f32 = 26.0;
const NAV_WIDTH: f32 = 170.0;

/// A part of the page, listed on its left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Solver,
    Replay,
    Playing,
    Analysis,
    PickedBox,
    Labels,
    Solving,
    Replaying,
    Lists,
    Page,
}

impl Section {
    const ALL: [Section; 10] = [
        Self::Solver,
        Self::Replay,
        Self::Playing,
        Self::Analysis,
        Self::PickedBox,
        Self::Labels,
        Self::Solving,
        Self::Replaying,
        Self::Lists,
        Self::Page,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Solver => "Solver",
            Self::Replay => "Replay",
            Self::Playing => "Playing",
            Self::Analysis => "Analysis",
            Self::PickedBox => "Picked box",
            Self::Labels => "Labels",
            Self::Solving => "Solving",
            Self::Replaying => "Replaying",
            Self::Lists => "Packs & levels",
            Self::Page => "Settings page",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::Solver => "what the solve key starts",
            Self::Replay => "how solutions and picked moves play",
            Self::Playing => "while moving on the board",
            Self::Analysis => "while playing or replaying",
            Self::PickedBox => "a box picked with the mouse",
            Self::Labels => "while picking by keyboard; letters type labels",
            Self::Solving => "while a search runs",
            Self::Replaying => "while a replay plays or is paused",
            Self::Lists => "the lists of packs and levels",
            Self::Page => "key 1 is fixed, so the page always works",
        }
    }

    fn has_keys(self) -> bool {
        !matches!(self, Self::Solver | Self::Replay)
    }

    /// The section `by` places after this one, wrapping around.
    fn step(self, by: isize) -> Self {
        step_in(&Self::ALL, self, by)
    }
}

/// Where the page's cursor is. In a section with keys, row 0 is the presets
/// row and `column` picks key 1 or 2.
#[derive(Resource, Debug, Default)]
pub struct Page {
    pub section: Section,
    pub row: usize,
    pub column: usize,
}

/// Opens the page from playing or the lists, and closes it again. A search
/// or a replay keeps the keyboard until it ends.
pub fn toggle_page(
    keys: Res<ButtonInput<KeyCode>>,
    mode: Res<State<Mode>>,
    mut next: ResMut<NextState<Mode>>,
) {
    if !keys.just_pressed(KeyCode::F10) {
        return;
    }
    match mode.get() {
        Mode::Playing | Mode::Choosing(_) => next.set(Mode::Settings),
        Mode::Settings => next.set(Mode::Playing),
        Mode::Solving | Mode::Replaying => {}
    }
}

/// One setting of the Solver or Replay section.
struct Value {
    name: &'static str,
    value: String,
    about: &'static str,
    /// Whether the setting matters with the chosen solver: A*'s don't for
    /// BFS, which shows them greyed out but still lets them change.
    active: bool,
}

/// The settings of a section without keys.
fn values(
    section: Section,
    solver: &SolverSettings,
    speed: &ReplaySpeed,
    steps: ReplaySteps,
) -> Vec<Value> {
    let on = |on: bool| if on { "on" } else { "off" }.to_string();
    let a_star = solver.solver == SolverKind::AStar;
    match section {
        Section::Solver => vec![
            Value {
                name: "Solver",
                value: solver.solver.label().into(),
                about: "BFS finds the fewest pushes too, but searches far more states. S cycles it while playing.",
                active: true,
            },
            Value {
                name: "Heuristic",
                value: solver.heuristic.label().into(),
                about: "How A* estimates the pushes left. E cycles it while playing.",
                active: a_star,
            },
            Value {
                name: "Tunnels",
                value: on(solver.tunnels),
                about: "Push a box through a tunnel in one step.",
                active: a_star,
            },
            Value {
                name: "PI-corrals",
                value: on(solver.corrals),
                about: "When an area must be opened first, only push the boxes around it.",
                active: a_star,
            },
            Value {
                name: "Threads",
                value: threads_label(solver.threads),
                about: "Keeping a core free leaves the game and other apps smooth.",
                active: a_star,
            },
        ],
        Section::Replay => vec![
            Value {
                name: "Speed",
                value: format!("{} {}/s", speed.steps_per_second(), steps.unit()),
                about: "+ and - change it during a replay.",
                active: true,
            },
            Value {
                name: "Show",
                value: match steps {
                    ReplaySteps::All => "every step",
                    ReplaySteps::PushesOnly => "only pushes",
                }
                .into(),
                about: "W switches it while playing or replaying.",
                active: true,
            },
        ],
        _ => Vec::new(),
    }
}

fn threads_label(threads: Option<NonZeroUsize>) -> String {
    match threads {
        Some(threads) => threads.to_string(),
        None => format!("all but one ({})", all_but_one_core()),
    }
}

/// The thread counts to choose from: all cores but one, then powers of two
/// up to the number of cores, and that number itself.
fn thread_choices() -> Vec<Option<NonZeroUsize>> {
    let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    let mut choices = vec![None];
    let mut threads = 1;
    while threads < cores {
        choices.push(NonZeroUsize::new(threads));
        threads *= 2;
    }
    choices.push(NonZeroUsize::new(cores));
    choices
}

/// The element `step` places after `current` in `all`, wrapping around.
fn step_in<T: Copy + PartialEq>(all: &[T], current: T, step: isize) -> T {
    let index = all.iter().position(|&x| x == current).unwrap_or(0) as isize;
    all[(index + step).rem_euclid(all.len() as isize) as usize]
}

/// Changes the setting on `row` of `section` one step forward or back.
fn change_value(
    section: Section,
    row: usize,
    step: isize,
    solver: &mut SolverSettings,
    speed: &mut ReplaySpeed,
    steps: &mut ReplaySteps,
) {
    match (section, row) {
        (Section::Solver, 0) => solver.solver = step_in(&SolverKind::ALL, solver.solver, step),
        (Section::Solver, 1) => {
            solver.heuristic = step_in(&HeuristicKind::ALL, solver.heuristic, step);
        }
        (Section::Solver, 2) => solver.tunnels = !solver.tunnels,
        (Section::Solver, 3) => solver.corrals = !solver.corrals,
        (Section::Solver, 4) => solver.threads = step_in(&thread_choices(), solver.threads, step),
        (Section::Replay, 0) if step > 0 => speed.faster(),
        (Section::Replay, 0) => speed.slower(),
        (Section::Replay, 1) => steps.toggle(),
        _ => {}
    }
}

/// A key section as the page shows it.
struct KeyTable {
    /// Where each column's keys come from: a preset's name, "none",
    /// "custom" or "fixed".
    columns: [String; 2],
    fixed: bool,
    rows: Vec<KeyRow>,
}

struct KeyRow {
    name: String,
    keys: [Option<String>; 2],
    /// A way out, which keeps a key.
    needed: bool,
}

fn key_table<A: Actions>(keymap: &Keymap<A>, columns: &Columns<A>) -> KeyTable {
    let fixed = A::FIXED.is_some();
    let column = |slot: usize| match &columns.0[slot] {
        _ if fixed && slot == 0 => "fixed".to_string(),
        Column::Preset(name) => name.clone(),
        Column::None => "none".to_string(),
        Column::Custom(_) => "custom".to_string(),
    };
    KeyTable {
        columns: [column(0), column(1)],
        fixed,
        rows: A::ALL
            .iter()
            .map(|&action| KeyRow {
                name: action.name(),
                keys: keymap.slots(action).map(|key| key.map(|key| key.label())),
                needed: A::REQUIRED.iter().any(|group| group.contains(&action)),
            })
            .collect(),
    }
}

fn section_keys(section: Section, keymaps: &Keymaps, keys: &KeySettings) -> Option<KeyTable> {
    Some(match section {
        Section::Solver | Section::Replay => return None,
        Section::Playing => key_table(&keymaps.playing, &keys.playing),
        Section::Analysis => key_table(&keymaps.overlay, &keys.overlay),
        Section::PickedBox => key_table(&keymaps.picked, &keys.picked),
        Section::Labels => key_table(&keymaps.labels, &keys.labels),
        Section::Solving => key_table(&keymaps.solving, &keys.solving),
        Section::Replaying => key_table(&keymaps.replaying, &keys.replaying),
        Section::Lists => key_table(&keymaps.choosing, &keys.choosing),
        Section::Page => key_table(&keymaps.page, &keys.page),
    })
}

/// How many rows the cursor can be on in `section`.
fn row_count(section: Section, keymaps: &Keymaps, keys: &KeySettings) -> usize {
    match section_keys(section, keymaps, keys) {
        Some(table) => table.rows.len() + 1,
        None if section == Section::Solver => 5,
        None => 2,
    }
}

/// Moving through the page, changing values, closing it.
#[allow(clippy::too_many_arguments)]
pub fn page_input(
    mut keys: Keys<SettingsKey>,
    mode: Res<State<Mode>>,
    mut next: ResMut<NextState<Mode>>,
    mut page: ResMut<Page>,
    keymaps: Keymaps,
    key_settings: Res<KeySettings>,
    mut solver: ResMut<SolverSettings>,
    mut speed: ResMut<ReplaySpeed>,
    mut steps: ResMut<ReplaySteps>,
) {
    let presses = keys.presses();
    // Presses from before the page opened are still queued.
    if mode.is_changed() {
        return;
    }
    let rows = row_count(page.section, &keymaps, &key_settings);
    for action in presses {
        let has_keys = page.section.has_keys();
        match action {
            SettingsKey::Up => page.row = page.row.checked_sub(1).unwrap_or(rows - 1),
            SettingsKey::Down => page.row = (page.row + 1) % rows,
            SettingsKey::Left | SettingsKey::Right if has_keys => {
                page.column = usize::from(action == SettingsKey::Right);
            }
            SettingsKey::Left | SettingsKey::Right | SettingsKey::Change if !has_keys => {
                let step = if action == SettingsKey::Left { -1 } else { 1 };
                let (section, row) = (page.section, page.row);
                change_value(section, row, step, &mut solver, &mut speed, &mut steps);
            }
            SettingsKey::NextSection | SettingsKey::PreviousSection => {
                let by = if action == SettingsKey::NextSection {
                    1
                } else {
                    -1
                };
                page.section = page.section.step(by);
                page.row = 0;
                page.column = 0;
                return;
            }
            SettingsKey::Close => next.set(Mode::Playing),
            // Rebinding comes with the next step.
            SettingsKey::Left | SettingsKey::Right | SettingsKey::Change | SettingsKey::Clear => {}
        }
    }
}

#[derive(Component)]
pub struct PageBackdrop;

#[derive(Component)]
struct PageNav;

#[derive(Component)]
struct PageTitle;

#[derive(Component)]
struct PageContent;

#[derive(Component)]
struct PageHints;

fn font(size: f32) -> TextFont {
    TextFont {
        font_size: FontSize::Px(size),
        ..default()
    }
}

/// `font` in SemiBold, for headings.
fn bold(size: f32) -> TextFont {
    TextFont {
        font: BOLD.into(),
        ..font(size)
    }
}

fn rule() -> impl Bundle {
    (
        Node {
            height: px(1),
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(RULE_COLOR),
    )
}

pub fn spawn_page(mut page: ResMut<Page>, mut commands: Commands) {
    // The section stays, as the player may come back to the same keys.
    page.row = 0;
    page.column = 0;

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                justify_content: JustifyContent::Center,
                padding: UiRect::all(px(PANEL_MARGIN)),
                ..default()
            },
            BackgroundColor(BACKDROP_COLOR),
            GlobalZIndex(10),
            DespawnOnExit(Mode::Settings),
            PageBackdrop,
        ))
        .with_children(|backdrop| {
            backdrop
                .spawn((
                    Node {
                        width: percent(100),
                        max_width: px(1000),
                        height: percent(100),
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::all(px(12)),
                        row_gap: px(8),
                        border_radius: BorderRadius::all(px(6)),
                        ..default()
                    },
                    BackgroundColor(PANEL_COLOR),
                ))
                .with_children(|panel| {
                    panel
                        .spawn(Node {
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Baseline,
                            padding: UiRect::horizontal(px(8)),
                            flex_shrink: 0.0,
                            ..default()
                        })
                        .with_children(|header| {
                            header.spawn((Text::new("Settings"), bold(FONT_SIZE + 2.0)));
                            header.spawn((
                                Text::new("saved as you go"),
                                font(SMALL_FONT_SIZE),
                                TextColor(HINT_COLOR),
                            ));
                        });
                    panel.spawn(rule());
                    panel
                        .spawn(Node {
                            flex_grow: 1.0,
                            min_height: px(0),
                            column_gap: px(16),
                            ..default()
                        })
                        .with_children(|body| {
                            body.spawn((
                                Node {
                                    width: px(NAV_WIDTH),
                                    flex_shrink: 0.0,
                                    flex_direction: FlexDirection::Column,
                                    row_gap: px(2),
                                    ..default()
                                },
                                PageNav,
                            ));
                            body.spawn((
                                Node {
                                    width: px(1),
                                    flex_shrink: 0.0,
                                    ..default()
                                },
                                BackgroundColor(RULE_COLOR),
                            ));
                            body.spawn(Node {
                                flex_grow: 1.0,
                                min_width: px(0),
                                flex_direction: FlexDirection::Column,
                                row_gap: px(6),
                                ..default()
                            })
                            .with_children(|section| {
                                section.spawn((
                                    Text::new(""),
                                    bold(FONT_SIZE),
                                    Node {
                                        padding: UiRect::horizontal(px(8)),
                                        flex_shrink: 0.0,
                                        ..default()
                                    },
                                    PageTitle,
                                ));
                                section.spawn((
                                    Node {
                                        flex_grow: 1.0,
                                        min_height: px(0),
                                        flex_direction: FlexDirection::Column,
                                        row_gap: px(2),
                                        overflow: Overflow::scroll_y(),
                                        ..default()
                                    },
                                    ScrollPosition::DEFAULT,
                                    PageContent,
                                ));
                            });
                        });
                    panel.spawn(rule());
                    panel.spawn((
                        Node {
                            flex_wrap: FlexWrap::Wrap,
                            column_gap: px(14),
                            row_gap: px(4),
                            padding: UiRect::horizontal(px(8)),
                            flex_shrink: 0.0,
                            ..default()
                        },
                        PageHints,
                    ));
                });
        });
}

/// Fills the page anew whenever the cursor or a setting changes, and keeps
/// the cursor's row in view.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn show_page(
    page: Res<Page>,
    solver: Res<SolverSettings>,
    speed: Res<ReplaySpeed>,
    steps: Res<ReplaySteps>,
    keymaps: Keymaps,
    key_settings: Res<KeySettings>,
    parts: (
        Query<Entity, With<PageNav>>,
        Query<(Entity, &ComputedNode, &mut ScrollPosition), With<PageContent>>,
        Query<Entity, With<PageHints>>,
    ),
    mut title: Query<(Entity, &mut Text), With<PageTitle>>,
    added: Query<(), Added<PageContent>>,
    mut commands: Commands,
) {
    let changed = page.is_changed()
        || solver.is_changed()
        || speed.is_changed()
        || steps.is_changed()
        || key_settings.is_changed()
        || !added.is_empty();
    let (nav, mut content, hints) = parts;
    let (
        Ok(nav),
        Ok((content, content_node, mut scroll)),
        Ok(hints),
        Ok((title_entity, mut title)),
    ) = (
        nav.single(),
        content.single_mut(),
        hints.single(),
        title.single_mut(),
    )
    else {
        return;
    };
    if !changed {
        return;
    }

    title.0 = page.section.name().to_string();
    commands
        .entity(title_entity)
        .despawn_children()
        .with_child((
            TextSpan::new(format!("  {}", page.section.subtitle())),
            font(SMALL_FONT_SIZE),
            TextColor(HINT_COLOR),
        ));
    commands
        .entity(nav)
        .despawn_children()
        .with_children(|nav| {
            for section in Section::ALL {
                if section == Section::Solver {
                    nav_heading(nav, "Game");
                }
                if section == Section::Playing {
                    nav_heading(nav, "Keys");
                }
                let current = section == page.section;
                nav.spawn((
                    Node {
                        min_height: px(30),
                        padding: UiRect::horizontal(px(10)),
                        align_items: AlignItems::Center,
                        border_radius: BorderRadius::all(px(3)),
                        ..default()
                    },
                    BackgroundColor(if current { CURSOR_COLOR } else { Color::NONE }),
                ))
                .with_child((
                    Text::new(section.name()),
                    font(FONT_SIZE),
                    TextColor(if current { KEY_COLOR } else { HINT_COLOR }),
                ));
            }
        });

    let table = section_keys(page.section, &keymaps, &key_settings);
    commands
        .entity(content)
        .despawn_children()
        .with_children(|content| match &table {
            Some(table) => spawn_key_table(content, table, &page),
            None => {
                for (row, value) in values(page.section, &solver, &speed, *steps)
                    .into_iter()
                    .enumerate()
                {
                    spawn_value(content, &value, row == page.row);
                }
            }
        });

    // Key rows have one height, so the cursor's place is known before the
    // layout; the presets row and the column heads come first.
    if table.is_some() {
        let view = content_node.size().y * content_node.inverse_scale_factor();
        let bottom = (page.row as f32 + 2.0) * (KEY_ROW_HEIGHT + 2.0) + 12.0;
        let top = bottom - KEY_ROW_HEIGHT - 2.0;
        if bottom > scroll.0.y + view {
            scroll.0.y = bottom - view;
        } else if top < scroll.0.y {
            scroll.0.y = top.max(0.0);
        }
        if page.row == 0 {
            scroll.0.y = 0.0;
        }
    } else {
        scroll.0.y = 0.0;
    }

    let page_keys = &keymaps.page;
    let pair = |a, b| pair_label(page_keys, a, b);
    let close = format!("F10/{}", page_keys.label(SettingsKey::Close));
    let section = [SettingsKey::NextSection, SettingsKey::PreviousSection]
        .map(|action| page_keys.label(action))
        .into_iter()
        .filter(|label| !label.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    let shown: Vec<(String, &str)> = if table.is_some() {
        vec![
            (pair(SettingsKey::Up, SettingsKey::Down), "action"),
            (pair(SettingsKey::Left, SettingsKey::Right), "key 1/2"),
            (section, "section"),
            (close, "close"),
        ]
    } else {
        vec![
            (pair(SettingsKey::Up, SettingsKey::Down), "setting"),
            (pair(SettingsKey::Left, SettingsKey::Right), "change"),
            (section, "section"),
            (close, "close"),
        ]
    };
    commands
        .entity(hints)
        .despawn_children()
        .with_children(|grid| {
            for (key, text) in &shown {
                spawn_key_hint(grid, key, text);
            }
        });
}

/// The keys of `a` and `b` side by side, per column: e.g. `↑↓/KJ`.
fn pair_label(keymap: &Keymap<SettingsKey>, a: SettingsKey, b: SettingsKey) -> String {
    (0..2)
        .filter_map(|slot| {
            let (a, b) = (keymap.slots(a)[slot]?, keymap.slots(b)[slot]?);
            Some(format!("{}{}", a.label(), b.label()))
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn nav_heading(nav: &mut ChildSpawnerCommands, text: &str) {
    nav.spawn((
        Text::new(text.to_uppercase()),
        bold(SMALL_FONT_SIZE - 1.0),
        LetterSpacing::Px(1.0),
        TextColor(HEADING_COLOR),
        Node {
            padding: UiRect::new(px(10), px(10), px(10), px(4)),
            ..default()
        },
    ));
}

fn spawn_value(content: &mut ChildSpawnerCommands, value: &Value, current: bool) {
    content
        .spawn((
            Node {
                min_height: px(44),
                column_gap: px(12),
                padding: UiRect::axes(px(8), px(4)),
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(px(3)),
                flex_shrink: 0.0,
                ..default()
            },
            BackgroundColor(if current { CURSOR_COLOR } else { Color::NONE }),
        ))
        .with_children(|row| {
            // Settings the chosen solver ignores are greyed out.
            let text = if value.active { KEY_COLOR } else { FAINT_COLOR };
            row.spawn((
                Text::new(value.name),
                font(FONT_SIZE),
                TextColor(text),
                Node {
                    width: px(110),
                    flex_shrink: 0.0,
                    ..default()
                },
            ));
            let arrow = if current && value.active {
                KEY_COLOR
            } else {
                FAINT_COLOR
            };
            row.spawn(Node {
                width: px(210),
                flex_shrink: 0.0,
                column_gap: px(8),
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(|choice| {
                choice.spawn((Text::new("‹"), font(FONT_SIZE), TextColor(arrow)));
                choice
                    .spawn((
                        Node {
                            flex_grow: 1.0,
                            justify_content: JustifyContent::Center,
                            padding: UiRect::vertical(px(3)),
                            border_radius: BorderRadius::all(px(3)),
                            ..default()
                        },
                        BackgroundColor(if value.active {
                            KEYCAP_COLOR
                        } else {
                            FIXED_KEYCAP_COLOR
                        }),
                    ))
                    .with_child((
                        Text::new(value.value.clone()),
                        font(SMALL_FONT_SIZE),
                        TextColor(text),
                    ));
                choice.spawn((Text::new("›"), font(FONT_SIZE), TextColor(arrow)));
            });
            let about = if value.active {
                value.about.to_string()
            } else {
                format!("A* only. {}", value.about)
            };
            row.spawn((
                Text::new(about),
                font(SMALL_FONT_SIZE),
                TextColor(if value.active {
                    HINT_COLOR
                } else {
                    FAINT_COLOR
                }),
                Node {
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    min_width: px(0),
                    ..default()
                },
            ));
        });
}

fn spawn_key_table(content: &mut ChildSpawnerCommands, table: &KeyTable, page: &Page) {
    // Column heads.
    key_row(content, false, |row| {
        row.spawn(Node {
            flex_grow: 1.0,
            ..default()
        });
        for head in ["key 1", "key 2"] {
            row.spawn((
                Node {
                    width: px(KEY_CELL_WIDTH),
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                children![(
                    Text::new(head),
                    font(SMALL_FONT_SIZE),
                    TextColor(HINT_COLOR)
                )],
            ));
        }
    });

    // Where each column's keys come from.
    key_row(content, page.row == 0, |row| {
        row.spawn((
            Text::new("preset"),
            font(FONT_SIZE),
            TextColor(HINT_COLOR),
            Node {
                flex_grow: 1.0,
                ..default()
            },
        ));
        for (slot, name) in table.columns.iter().enumerate() {
            let fixed = table.fixed && slot == 0;
            let focused = page.row == 0 && page.column == slot && !fixed;
            let plain = !matches!(name.as_str(), "none" | "custom");
            row.spawn((
                Node {
                    width: px(KEY_CELL_WIDTH),
                    height: px(KEY_ROW_HEIGHT - 2.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::all(px(3)),
                    ..default()
                },
                cell_outline(focused, !fixed),
            ))
            .with_child((
                Text::new(if fixed {
                    name.clone()
                } else {
                    format!("‹ {name} ›")
                }),
                font(SMALL_FONT_SIZE),
                TextColor(if fixed || !plain {
                    HINT_COLOR
                } else {
                    KEY_COLOR
                }),
            ));
        }
    });

    for (index, key_row_data) in table.rows.iter().enumerate() {
        let row_index = index + 1;
        let current = page.row == row_index;
        key_row(content, current, |row| {
            let unbound = key_row_data.keys.iter().all(Option::is_none);
            let note = if unbound {
                "  no key"
            } else if key_row_data.needed {
                "  needs a key"
            } else {
                ""
            };
            row.spawn((
                Text::new(key_row_data.name.clone()),
                font(FONT_SIZE),
                Node {
                    flex_grow: 1.0,
                    min_width: px(0),
                    ..default()
                },
            ))
            .with_child((
                TextSpan::new(note),
                font(SMALL_FONT_SIZE),
                TextColor(if unbound { GOAL_COLOR } else { FAINT_COLOR }),
            ));
            for (slot, key) in key_row_data.keys.iter().enumerate() {
                let fixed = table.fixed && slot == 0;
                let focused = current && page.column == slot && !fixed;
                let background = match key {
                    _ if fixed => FIXED_KEYCAP_COLOR,
                    Some(_) => KEYCAP_COLOR,
                    None => Color::NONE,
                };
                row.spawn((
                    Node {
                        width: px(KEY_CELL_WIDTH),
                        height: px(KEY_ROW_HEIGHT - 4.0),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border_radius: BorderRadius::all(px(3)),
                        ..default()
                    },
                    BackgroundColor(background),
                    cell_outline(focused, key.is_none() && !fixed),
                ))
                .with_child((
                    Text::new(key.clone().unwrap_or_else(|| "—".into())),
                    font(SMALL_FONT_SIZE),
                    TextColor(match key {
                        _ if fixed => HINT_COLOR,
                        Some(_) => KEY_COLOR,
                        None => FAINT_COLOR,
                    }),
                    Node {
                        top: px(SMALL_FONT_SIZE * KEYCAP_TEXT_DROP),
                        ..default()
                    },
                ));
            }
        });
    }
}

/// A row of a key table, `KEY_ROW_HEIGHT` high, highlighted if `current`.
fn key_row(
    content: &mut ChildSpawnerCommands,
    current: bool,
    cells: impl FnOnce(&mut ChildSpawnerCommands),
) {
    content
        .spawn((
            Node {
                height: px(KEY_ROW_HEIGHT),
                flex_shrink: 0.0,
                column_gap: px(12),
                padding: UiRect::horizontal(px(8)),
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(px(3)),
                ..default()
            },
            BackgroundColor(if current { CURSOR_COLOR } else { Color::NONE }),
        ))
        .with_children(cells);
}

/// The cyan ring of the focused cell, or a faint frame for an empty one.
fn cell_outline(focused: bool, framed: bool) -> Outline {
    let color = match (focused, framed) {
        (true, _) => PICK_COLOR,
        (false, true) => RULE_COLOR,
        (false, false) => Color::NONE,
    };
    Outline::new(px(if focused { 2 } else { 1 }), px(-2), color)
}

#[cfg(test)]
mod tests {
    use super::{Section, step_in, thread_choices};

    #[test]
    fn sections_cycle() {
        assert_eq!(Section::Page.step(1), Section::Solver);
        assert_eq!(Section::Solver.step(1), Section::Replay);
        assert_eq!(Section::Solver.step(-1), Section::Page);
    }

    #[test]
    fn steps_wrap_both_ways() {
        assert_eq!(step_in(&[1, 2, 3], 1, -1), 3);
        assert_eq!(step_in(&[1, 2, 3], 3, 1), 1);
    }

    #[test]
    fn threads_start_with_all_but_one() {
        let choices = thread_choices();
        assert_eq!(choices[0], None);
        assert!(choices[1..].windows(2).all(|pair| pair[0] < pair[1]));
    }
}
