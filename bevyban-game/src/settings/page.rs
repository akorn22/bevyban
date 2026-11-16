//! The settings page, shown while `Mode::Settings`: sections on the left,
//! the highlighted section's settings on the right. F10 opens and closes
//! it; its own keys are `SettingsKey`. Every change applies at once, and
//! the settings plugin saves it.

use crate::chooser::list::{scroll_for, wheel_rows};
use crate::hud::hints::{KEY_COLOR, KEYCAP_COLOR, KEYCAP_TEXT_DROP, spawn_key_hint};
use crate::hud::{
    BACKDROP_COLOR, BOLD, CURSOR_COLOR, FONT_SIZE, HINT_COLOR, PANEL_COLOR, PANEL_MARGIN,
    RULE_COLOR, SMALL_FONT_SIZE, fit_between_bars,
};
use crate::keymap::{Actions, Column, Columns, KeySettings, Keymap, Keys, Keystroke, SettingsKey};
use crate::look::palette::{GOAL_COLOR, PICK_COLOR};
use crate::mode::Mode;
use crate::replay::{ReplaySpeed, ReplaySteps};
use crate::solving::{SolverKind, SolverSettings, all_but_one_core};
use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::MouseWheel;
use bevy::picking::events::PointerPress;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::text::LetterSpacing;
use bevyban_solver::solver::HeuristicKind;
use std::num::NonZeroUsize;

pub struct PagePlugin;

impl Plugin for PagePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Page>()
            .init_resource::<PagePress>()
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
/// The space between rows of the section.
const KEY_ROW_GAP: f32 = 2.0;
const NAV_WIDTH: f32 = 170.0;

/// A part of the page, listed on its left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Solver,
    Replay,
    /// Every key back to the defaults.
    Reset,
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
    const ALL: [Section; 11] = [
        Self::Solver,
        Self::Replay,
        Self::Reset,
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
            Self::Reset => "Reset keys",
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
            Self::Reset => "back to the keys the game starts with",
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
        !matches!(self, Self::Solver | Self::Replay | Self::Reset)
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
    /// Waiting for the key to bind to the cell under the cursor.
    pub waiting: bool,
    /// What the last change did, until the next key.
    pub message: Option<Message>,
    /// Asked once whether to reset every key; the next Enter does.
    confirm_reset: bool,
    /// The first row in view, see `chooser::list::scroll_for`.
    scroll: usize,
}

/// A line under the page about the last change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// It worked, and also moved another key.
    Note(String),
    /// It was refused, or wants a second look.
    Warning(String),
}

impl Message {
    fn of(result: Result<Option<String>, String>) -> Option<Self> {
        match result {
            Ok(note) => note.map(Self::Note),
            Err(reason) => Some(Self::Warning(reason)),
        }
    }
}

impl Page {
    /// The first column the cursor can be on: the page's own key 1 is
    /// fixed.
    fn first_column(&self) -> usize {
        usize::from(self.section == Section::Page)
    }
}

/// Opens the page from playing or the lists, and closes it again. A search
/// or a replay keeps the keyboard until it ends.
pub fn toggle_page(
    keys: Res<ButtonInput<KeyCode>>,
    mode: Res<State<Mode>>,
    page: Res<Page>,
    mut next: ResMut<NextState<Mode>>,
) {
    // While the page waits for a key, F10 cancels that instead, see
    // `page_input`.
    if !keys.just_pressed(KeyCode::F10) || page.waiting {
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
    about: String,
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
                about: "BFS finds the fewest pushes too, but searches far more states. S cycles it while playing.".into(),
                active: true,
            },
            Value {
                name: "Heuristic",
                value: solver.heuristic.label().into(),
                about: format!("{} E cycles it while playing.", solver.heuristic.description()),
                active: a_star,
            },
            Value {
                name: "Tunnels",
                value: on(solver.tunnels),
                about: "Push a box through a tunnel in one step.".into(),
                active: a_star,
            },
            Value {
                name: "PI-corrals",
                value: on(solver.corrals),
                about: "When an area must be opened first, only push the boxes around it.".into(),
                active: a_star,
            },
            Value {
                name: "Threads",
                value: threads_label(solver.threads),
                about: "Keeping a core free leaves the game and other apps smooth.".into(),
                active: a_star,
            },
            Value {
                name: "Check moves",
                value: on(solver.check_moves),
                about: "After every move, a quick search says whether the level can still be solved.".into(),
                active: true,
            },
        ],
        Section::Replay => vec![
            Value {
                name: "Speed",
                value: format!("{} {}/s", speed.steps_per_second(), steps.unit()),
                about: "+ and - change it during a replay.".into(),
                active: true,
            },
            Value {
                name: "Show",
                value: match steps {
                    ReplaySteps::All => "every step",
                    ReplaySteps::PushesOnly => "only pushes",
                }
                .into(),
                about: "W switches it while playing or replaying.".into(),
                active: true,
            },
        ],
        Section::Reset => vec![Value {
            name: "All keys",
            value: "reset".into(),
            about: "Every section back to its default presets (this includes this settings page).".into(),
            active: true,
        }],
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
        (Section::Solver, 5) => solver.check_moves = !solver.check_moves,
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

/// The actions the page shows, in order: row 1 is the first.
fn listed<A: Actions>() -> Vec<A> {
    A::ALL
        .iter()
        .copied()
        .filter(|action| action.listed())
        .collect()
}

fn key_table<A: Actions>(columns: &Columns<A>) -> KeyTable {
    let keymap = Keymap::new(columns);
    let fixed = A::FIXED.is_some();
    let column = |slot: usize| match &columns.0[slot] {
        _ if fixed && slot == 0 => "fixed".to_string(),
        Column::Preset(name) => name.clone(),
        Column::Empty => "none".to_string(),
        Column::Custom(_) => "custom".to_string(),
    };
    KeyTable {
        columns: [column(0), column(1)],
        fixed,
        rows: listed::<A>()
            .into_iter()
            .map(|action| KeyRow {
                name: action.name(),
                keys: keymap.slots(action).map(|key| key.map(|key| key.label())),
                needed: A::REQUIRED.iter().any(|group| group.contains(&action)),
            })
            .collect(),
    }
}

/// The table of `section`, from the settings themselves rather than the
/// keymaps, which are only rebuilt in the next frame.
fn section_keys(section: Section, keys: &KeySettings) -> Option<KeyTable> {
    Some(match section {
        Section::Solver | Section::Replay | Section::Reset => return None,
        Section::Playing => key_table(&keys.playing),
        Section::Analysis => key_table(&keys.overlay),
        Section::PickedBox => key_table(&keys.picked),
        Section::Labels => key_table(&keys.labels),
        Section::Solving => key_table(&keys.solving),
        Section::Replaying => key_table(&keys.replaying),
        Section::Lists => key_table(&keys.choosing),
        Section::Page => key_table(&keys.page),
    })
}

/// How many rows the cursor can be on in `section`.
fn row_count(section: Section, keys: &KeySettings) -> usize {
    match section_keys(section, keys) {
        Some(table) => table.rows.len() + 1,
        // The rows don't depend on the settings' values, only on the section.
        None => values(
            section,
            &SolverSettings::default(),
            &ReplaySpeed::default(),
            ReplaySteps::default(),
        )
        .len(),
    }
}

/// A context's keys as the page edits them, whatever their action type.
trait KeyColumns {
    /// `Columns::set_key` for the action on `row` (0 is the first action).
    fn set_key(&mut self, row: usize, slot: usize, key: Option<Keystroke>) -> Edit;
    /// `Columns::choose` with the choice `step` places on for `slot`.
    fn next_preset(&mut self, slot: usize, step: isize) -> Edit;
    /// The name of the action that has `key`, if any.
    fn holder(&self, key: Keystroke) -> Option<String>;
}

type Edit = Result<Option<String>, String>;

impl<A: Actions> KeyColumns for Columns<A> {
    fn set_key(&mut self, row: usize, slot: usize, key: Option<Keystroke>) -> Edit {
        match listed::<A>().get(row) {
            Some(&action) => Columns::set_key(self, action, slot, key),
            None => Ok(None),
        }
    }

    fn next_preset(&mut self, slot: usize, step: isize) -> Edit {
        let choice = self.next_choice(slot, step);
        self.choose(slot, choice)
    }

    fn holder(&self, key: Keystroke) -> Option<String> {
        let keymap = Keymap::new(self);
        A::ALL
            .iter()
            .find(|&&action| keymap.slots(action).contains(&Some(key)))
            .map(|action| action.name())
    }
}

fn columns(section: Section, keys: &mut KeySettings) -> Option<&mut dyn KeyColumns> {
    Some(match section {
        Section::Solver | Section::Replay | Section::Reset => return None,
        Section::Playing => &mut keys.playing,
        Section::Analysis => &mut keys.overlay,
        Section::PickedBox => &mut keys.picked,
        Section::Labels => &mut keys.labels,
        Section::Solving => &mut keys.solving,
        Section::Replaying => &mut keys.replaying,
        Section::Lists => &mut keys.choosing,
        Section::Page => &mut keys.page,
    })
}

/// The sections whose keys work at the same time as `section`'s, so a key
/// can't do something in both. A picked box's nudges replace the moves on
/// purpose, so they don't count.
fn alongside(section: Section) -> &'static [Section] {
    match section {
        Section::Playing | Section::Replaying => &[Section::Analysis],
        Section::Analysis => &[Section::Playing, Section::Replaying],
        _ => &[],
    }
}

/// Binds `key` to the cell under the cursor, or clears it for `None`.
fn edit_key(page: &Page, keys: &mut KeySettings, key: Option<Keystroke>) -> Edit {
    if let Some(key) = key {
        for &other in alongside(page.section) {
            let holder = columns(other, keys).and_then(|columns| columns.holder(key));
            if let Some(holder) = holder {
                return Err(format!("{} is {holder} in {}.", key.label(), other.name()));
            }
        }
    }
    match columns(page.section, keys) {
        Some(columns) => columns.set_key(page.row - 1, page.column, key),
        None => Ok(None),
    }
}

/// What Enter in "Reset keys" does with `keys`: say they are the defaults
/// already, ask to press it again (a warning), or, once `confirmed`, reset
/// them (`true`).
fn reset_keys(keys: &KeySettings, confirmed: bool) -> (Message, bool) {
    if *keys == KeySettings::default() {
        (
            Message::Note("The keys are the defaults already.".into()),
            false,
        )
    } else if confirmed {
        (
            Message::Note("Every key is back to its default.".into()),
            true,
        )
    } else {
        let ask = "Press Enter again to reset every key.";
        (Message::Warning(ask.into()), false)
    }
}

/// The key `event` stands for, as it is bound: a typed character, else
/// the physical key, with Shift if held. `None` for keys that only modify
/// others, which the page waits past.
fn keystroke(event: &KeyboardInput, shift: bool) -> Option<Keystroke> {
    use KeyCode::*;
    if matches!(
        event.key_code,
        ShiftLeft
            | ShiftRight
            | ControlLeft
            | ControlRight
            | AltLeft
            | AltRight
            | SuperLeft
            | SuperRight
            | CapsLock
            | Unidentified(_)
    ) {
        return None;
    }
    if let Key::Character(text) = &event.logical_key {
        let mut chars = text.chars();
        if let (Some(c), None) = (chars.next(), chars.next())
            && !c.is_whitespace()
        {
            return Some(Keystroke::Char(c.to_ascii_lowercase()));
        }
    }
    // The keypad's Enter is Enter, see `keymap::is_code`.
    let code = if event.key_code == NumpadEnter {
        Enter
    } else {
        event.key_code
    };
    Some(if shift {
        Keystroke::Shifted(code)
    } else {
        Keystroke::Code(code)
    })
}

/// What a key or a click asks of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Key(SettingsKey),
    /// The preset before the one under the cursor, as a right click on a
    /// preset asks.
    PreviousPreset,
    /// Go to `Section`, as a click in the section list asks.
    Open(Section),
}

/// What on the page a press was on, see `on_press`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Section(Section),
    /// A row of the Solver, Replay or Reset section.
    Row(usize),
    /// The ‹ (-1) or › (1) of a row's value.
    Arrow(usize, isize),
    /// A cell of a key table: row 0 is the presets.
    Cell(usize, usize),
}

/// The last press on the page, for `page_input`, which takes it.
#[derive(Resource, Debug, Default)]
pub struct PagePress(Option<(Spot, PointerButton)>);

/// Keeps a press on `spot` for `page_input`. The press goes no further, so
/// a cell's press isn't taken for its row's.
fn on_press(spot: Spot) -> impl FnMut(On<PointerPress>, ResMut<PagePress>) {
    move |mut press, mut last| {
        press.propagate(false);
        last.0 = Some((spot, press.button));
    }
}

/// Where a press moves the cursor, and what it does there: a click works
/// like Enter, or like ‹ and › on their arrows; a right click clears a key
/// or takes the preset before.
fn press_acts(spot: Spot, button: PointerButton, page: &mut Page) -> Option<Act> {
    let primary = button == PointerButton::Primary;
    match spot {
        Spot::Section(section) if primary => return Some(Act::Open(section)),
        Spot::Section(_) => return None,
        Spot::Row(row) | Spot::Arrow(row, _) => page.row = row,
        Spot::Cell(row, column) => (page.row, page.column) = (row, column),
    }
    match (spot, primary) {
        (Spot::Arrow(_, -1), true) => Some(Act::Key(SettingsKey::Left)),
        (Spot::Arrow(..), true) => Some(Act::Key(SettingsKey::Right)),
        // Reset asks before it resets; the others' values have arrows.
        (Spot::Row(_), true) if page.section == Section::Reset => {
            Some(Act::Key(SettingsKey::Change))
        }
        (Spot::Cell(..), true) => Some(Act::Key(SettingsKey::Change)),
        (Spot::Cell(0, _), false) => Some(Act::PreviousPreset),
        (Spot::Cell(..), false) => Some(Act::Key(SettingsKey::Clear)),
        _ => None,
    }
}

/// The settings the page changes, and the mode, which it closes.
#[derive(SystemParam)]
pub struct PageTargets<'w> {
    keys: ResMut<'w, KeySettings>,
    solver: ResMut<'w, SolverSettings>,
    speed: ResMut<'w, ReplaySpeed>,
    steps: ResMut<'w, ReplaySteps>,
    next: ResMut<'w, NextState<Mode>>,
}

/// Does `act`; `false` if the rest of this frame's input has to wait, e.g.
/// after the page started to wait for a key.
fn act(act: Act, page: &mut Page, targets: &mut PageTargets) -> bool {
    let PageTargets {
        keys,
        solver,
        speed,
        steps,
        next,
    } = targets;
    page.message = None;
    let confirmed = std::mem::take(&mut page.confirm_reset);
    let has_keys = page.section.has_keys();
    let rows = row_count(page.section, keys);
    let (section, row, column) = (page.section, page.row, page.column);
    let action = match act {
        Act::Key(action) => action,
        Act::PreviousPreset => {
            let edit = columns(section, keys).map_or(Ok(None), |c| c.next_preset(column, -1));
            page.message = Message::of(edit);
            return true;
        }
        Act::Open(to) => {
            page.section = to;
            page.row = 0;
            page.scroll = 0;
            page.column = page.first_column();
            return false;
        }
    };
    match action {
        // Every custom key would be gone, so it asks once.
        SettingsKey::Change if section == Section::Reset => {
            let (message, reset) = reset_keys(keys, confirmed);
            if reset {
                **keys = KeySettings::default();
            }
            page.confirm_reset = matches!(message, Message::Warning(_));
            page.message = Some(message);
        }
        SettingsKey::Up => page.row = row.checked_sub(1).unwrap_or(rows - 1),
        SettingsKey::Down => page.row = (row + 1) % rows,
        // Between the key columns, or through a setting's values.
        SettingsKey::Left | SettingsKey::Right => {
            let step = if action == SettingsKey::Left { -1 } else { 1 };
            if has_keys {
                page.column = usize::from(step > 0).max(page.first_column());
            } else {
                change_value(section, row, step, solver, speed, steps);
            }
        }
        SettingsKey::Change if !has_keys => change_value(section, row, 1, solver, speed, steps),
        SettingsKey::Change if row == 0 => {
            let edit = columns(section, keys).map_or(Ok(None), |c| c.next_preset(column, 1));
            page.message = Message::of(edit);
        }
        SettingsKey::Change => {
            // The rest of this frame's presses would be bound otherwise.
            page.waiting = true;
            return false;
        }
        SettingsKey::Clear if has_keys && row > 0 => {
            page.message = Message::of(edit_key(page, keys, None));
        }
        SettingsKey::NextSection | SettingsKey::PreviousSection => {
            let by = if action == SettingsKey::NextSection {
                1
            } else {
                -1
            };
            return self::act(Act::Open(section.step(by)), page, targets);
        }
        SettingsKey::Close => next.set(Mode::Playing),
        SettingsKey::Clear => {}
    }
    true
}

/// Moving through the page, changing values and keys, closing it, by keys
/// and by mouse. While the page waits for a key, the next key is bound,
/// except F10, which cancels, and Del, which clears the cell as it does
/// outside of waiting: players reach for it there too. So neither can be
/// bound from the page. A click cancels waiting too.
#[allow(clippy::too_many_arguments)]
pub fn page_input(
    mut keys: Keys<SettingsKey>,
    mut events: MessageReader<KeyboardInput>,
    codes: Res<ButtonInput<KeyCode>>,
    mode: Res<State<Mode>>,
    mut page: ResMut<Page>,
    mut targets: PageTargets,
    mouse: (ResMut<PagePress>, MessageReader<MouseWheel>, Local<f32>),
) {
    let (mut pressed, mut wheel, mut wheel_rest) = mouse;
    let presses = keys.presses();
    let typed: Vec<KeyboardInput> = events.read().cloned().collect();
    let press = pressed.0.take();
    let turned: isize = wheel
        .read()
        .map(|turn| wheel_rows(&mut wheel_rest, turn))
        .sum();
    // Input from before the page opened is still queued.
    if mode.is_changed() {
        return;
    }

    if page.waiting {
        if press.is_some() {
            page.waiting = false;
            return;
        }
        let shift = codes.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        for event in typed {
            if event.state != ButtonState::Pressed || event.repeat {
                continue;
            }
            if event.key_code == KeyCode::F10 {
                page.waiting = false;
                return;
            }
            let key = if event.key_code == KeyCode::Delete {
                None
            } else {
                let Some(key) = keystroke(&event, shift) else {
                    continue;
                };
                Some(key)
            };
            page.waiting = false;
            page.message = Message::of(edit_key(&page, &mut targets.keys, key));
            return;
        }
        return;
    }

    let wheel_key = if turned < 0 {
        SettingsKey::Up
    } else {
        SettingsKey::Down
    };
    let acts = presses
        .into_iter()
        .map(Act::Key)
        .chain(std::iter::repeat_n(
            Act::Key(wheel_key),
            turned.unsigned_abs(),
        ))
        .chain(press.and_then(|(spot, button)| press_acts(spot, button, &mut page)));
    for next in acts {
        if !act(next, &mut page, &mut targets) {
            return;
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

#[derive(Component)]
struct PageMessage;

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
    page.scroll = 0;
    page.column = page.first_column();
    page.waiting = false;
    page.message = None;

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
                                    // Never over the message and the hints, even
                                    // in a short window.
                                    overflow: Overflow::clip(),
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
                                        row_gap: px(KEY_ROW_GAP),
                                        overflow: Overflow::scroll_y(),
                                        ..default()
                                    },
                                    ScrollPosition::DEFAULT,
                                    PageContent,
                                ));
                            });
                        });
                    panel.spawn(rule());
                    // What the last change did, if anything, see `Message`.
                    panel.spawn((
                        Node {
                            padding: UiRect::horizontal(px(8)),
                            flex_shrink: 0.0,
                            ..default()
                        },
                        PageMessage,
                    ));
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
    mut page: ResMut<Page>,
    solver: Res<SolverSettings>,
    speed: Res<ReplaySpeed>,
    steps: Res<ReplaySteps>,
    key_settings: Res<KeySettings>,
    parts: (
        Query<Entity, With<PageNav>>,
        Query<(Entity, &ComputedNode, &mut ScrollPosition), With<PageContent>>,
        Query<Entity, With<PageHints>>,
        Query<Entity, With<PageMessage>>,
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
    let (nav, mut content, hints, message) = parts;
    let (
        Ok(nav),
        Ok((content, content_node, mut scroll)),
        Ok(hints),
        Ok(message),
        Ok((title_entity, mut title)),
    ) = (
        nav.single(),
        content.single_mut(),
        hints.single(),
        message.single(),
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
                if section == Section::Reset {
                    nav_heading(nav, "Keys");
                }
                let current = section == page.section;
                nav.spawn((
                    Node {
                        min_height: px(26),
                        padding: UiRect::horizontal(px(10)),
                        align_items: AlignItems::Center,
                        border_radius: BorderRadius::all(px(3)),
                        ..default()
                    },
                    BackgroundColor(if current { CURSOR_COLOR } else { Color::NONE }),
                ))
                .observe(on_press(Spot::Section(section)))
                .with_child((
                    Text::new(section.name()),
                    font(FONT_SIZE),
                    TextColor(if current { KEY_COLOR } else { HINT_COLOR }),
                ));
            }
        });

    let table = section_keys(page.section, &key_settings);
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
                    spawn_value(content, &value, row, row == page.row);
                }
            }
        });

    // Scrolls by whole rows as the lists do, keeping a few in view around
    // the cursor. Key rows have one height, so that needs no layout; the
    // column heads and the presets row come first.
    match &table {
        // Before the first layout, the view has no height yet.
        Some(_) if content_node.size().y == 0.0 => {}
        Some(table) => {
            let step = KEY_ROW_HEIGHT + KEY_ROW_GAP;
            let view = content_node.size().y * content_node.inverse_scale_factor();
            let visible = ((view + KEY_ROW_GAP) / step).floor().max(1.0) as usize;
            let len = table.rows.len() + 2;
            let first = scroll_for(page.row + 1, page.scroll, visible, len);
            // Not a change to redraw for.
            page.bypass_change_detection().scroll = first;
            scroll.0.y = first as f32 * step;
        }
        None => scroll.0.y = 0.0,
    }

    let page_keys = &Keymap::new(&key_settings.page);
    let pair = |a, b| pair_label(page_keys, a, b);
    let close = format!("F10/{}", page_keys.label(SettingsKey::Close));
    let section = [SettingsKey::NextSection, SettingsKey::PreviousSection]
        .map(|action| page_keys.label(action))
        .into_iter()
        .filter(|label| !label.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    let change = page_keys.label(SettingsKey::Change);
    let shown: Vec<(String, &str)> = if page.waiting {
        vec![
            ("any key".into(), "bind it"),
            ("Del".into(), "clear"),
            ("F10".into(), "cancel"),
        ]
    } else if page.row == 0 && table.is_some() {
        vec![
            (pair(SettingsKey::Up, SettingsKey::Down), "row"),
            (pair(SettingsKey::Left, SettingsKey::Right), "key 1/2"),
            (change, "next preset"),
            (section, "section"),
            (close, "close"),
        ]
    } else if table.is_some() {
        vec![
            (pair(SettingsKey::Up, SettingsKey::Down), "action"),
            (pair(SettingsKey::Left, SettingsKey::Right), "key 1/2"),
            (change, "change"),
            (page_keys.label(SettingsKey::Clear), "clear"),
            (section, "section"),
            (close, "close"),
        ]
    } else if page.section == Section::Reset {
        vec![(change, "reset"), (section, "section"), (close, "close")]
    } else {
        vec![
            (pair(SettingsKey::Up, SettingsKey::Down), "setting"),
            (pair(SettingsKey::Left, SettingsKey::Right), "change"),
            (section, "section"),
            (close, "close"),
        ]
    };
    commands.entity(message).despawn_children();
    if let Some(shown) = &page.message
        && !page.waiting
    {
        let (text, color) = match shown {
            Message::Note(text) => (text, PICK_COLOR),
            Message::Warning(text) => (text, GOAL_COLOR),
        };
        commands.entity(message).with_child((
            Text::new(text.clone()),
            font(SMALL_FONT_SIZE),
            TextColor(color),
        ));
    }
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

fn spawn_value(content: &mut ChildSpawnerCommands, value: &Value, index: usize, current: bool) {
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
        .observe(on_press(Spot::Row(index)))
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
                choice
                    .spawn((Text::new("‹"), font(FONT_SIZE), TextColor(arrow)))
                    .observe(on_press(Spot::Arrow(index, -1)));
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
                choice
                    .spawn((Text::new("›"), font(FONT_SIZE), TextColor(arrow)))
                    .observe(on_press(Spot::Arrow(index, 1)));
            });
            let about = if value.active {
                value.about.clone()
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
    key_row(content, false, None, |row| {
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
    key_row(content, page.row == 0, Some(Spot::Row(0)), |row| {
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
            let mut cell = row.spawn((
                Node {
                    width: px(KEY_CELL_WIDTH),
                    height: px(KEY_ROW_HEIGHT - 2.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::all(px(3)),
                    ..default()
                },
                cell_outline(focused, !fixed),
            ));
            if !fixed {
                cell.observe(on_press(Spot::Cell(0, slot)));
            }
            cell.with_child((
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
        key_row(content, current, Some(Spot::Row(row_index)), |row| {
            let unbound = key_row_data.keys.iter().all(Option::is_none);
            let note = if unbound {
                "  no key"
            } else if key_row_data.needed {
                "  needs a key"
            } else {
                ""
            };
            // One line, cut at the key columns: text isn't clipped by its own
            // node, only by a parent's.
            row.spawn(Node {
                flex_grow: 1.0,
                min_width: px(0),
                overflow: Overflow::clip(),
                ..default()
            })
            .with_child((
                Text::new(key_row_data.name.clone()),
                font(FONT_SIZE),
                TextLayout::no_wrap(),
                children![(
                    TextSpan::new(note),
                    font(SMALL_FONT_SIZE),
                    TextColor(if unbound { GOAL_COLOR } else { FAINT_COLOR }),
                )],
            ));
            for (slot, key) in key_row_data.keys.iter().enumerate() {
                let fixed = table.fixed && slot == 0;
                let focused = current && page.column == slot && !fixed;
                if focused && page.waiting {
                    row.spawn((
                        Node {
                            width: px(KEY_CELL_WIDTH),
                            height: px(KEY_ROW_HEIGHT - 4.0),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                        cell_outline(true, false),
                    ))
                    .observe(on_press(Spot::Cell(row_index, slot)))
                    .with_child((
                        Text::new("press a key"),
                        font(SMALL_FONT_SIZE),
                        TextColor(PICK_COLOR),
                    ));
                    continue;
                }
                let background = match key {
                    _ if fixed => FIXED_KEYCAP_COLOR,
                    Some(_) => KEYCAP_COLOR,
                    None => Color::NONE,
                };
                let mut cell = row.spawn((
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
                ));
                // A fixed key's press goes on to its row.
                if !fixed {
                    cell.observe(on_press(Spot::Cell(row_index, slot)));
                }
                cell.with_child((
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
    spot: Option<Spot>,
    cells: impl FnOnce(&mut ChildSpawnerCommands),
) {
    let mut row = content.spawn((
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
    ));
    // A press on the row selects it; its cells take their own presses.
    if let Some(spot) = spot {
        row.observe(on_press(spot));
    }
    row.with_children(cells);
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
    use super::{
        Act, Message, Page, Section, Spot, edit_key, keystroke, listed, press_acts, reset_keys,
        step_in, thread_choices,
    };
    use crate::keymap::SettingsKey;
    use crate::keymap::{ChoosingKey, Column};
    use crate::keymap::{KeySettings, Keystroke};
    use bevy::input::ButtonState;
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::picking::pointer::PointerButton;
    use bevy::prelude::{Entity, KeyCode};

    fn press(key_code: KeyCode, logical_key: Key) -> KeyboardInput {
        KeyboardInput {
            key_code,
            logical_key,
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        }
    }

    #[test]
    fn presses_move_the_cursor_and_act_like_keys() {
        let (left, right) = (PointerButton::Primary, PointerButton::Secondary);
        let mut page = Page {
            section: Section::Playing,
            ..Page::default()
        };
        let change = Some(Act::Key(SettingsKey::Change));
        assert_eq!(press_acts(Spot::Cell(3, 1), left, &mut page), change);
        assert_eq!((page.row, page.column), (3, 1));
        let clear = Some(Act::Key(SettingsKey::Clear));
        assert_eq!(press_acts(Spot::Cell(2, 0), right, &mut page), clear);
        assert_eq!(
            press_acts(Spot::Cell(0, 1), right, &mut page),
            Some(Act::PreviousPreset)
        );
        // A row's name only selects it.
        assert_eq!(press_acts(Spot::Row(5), left, &mut page), None);
        assert_eq!(page.row, 5);

        let mut page = Page::default();
        let back = Some(Act::Key(SettingsKey::Left));
        assert_eq!(press_acts(Spot::Arrow(1, -1), left, &mut page), back);
        assert_eq!(page.row, 1);
        let open = Some(Act::Open(Section::Reset));
        assert_eq!(
            press_acts(Spot::Section(Section::Reset), left, &mut page),
            open
        );

        let mut page = Page {
            section: Section::Reset,
            ..Page::default()
        };
        assert_eq!(press_acts(Spot::Row(0), left, &mut page), change);
    }

    #[test]
    fn resetting_the_keys_asks_once() {
        let defaults = KeySettings::default();
        assert!(matches!(
            reset_keys(&defaults, false),
            (Message::Note(_), false)
        ));
        let mut changed = KeySettings::default();
        changed.solving.0[1] = Column::Empty;
        assert!(matches!(
            reset_keys(&changed, false),
            (Message::Warning(_), false)
        ));
        assert!(matches!(
            reset_keys(&changed, true),
            (Message::Note(_), true)
        ));
    }

    #[test]
    fn the_lists_digits_arent_listed() {
        let actions = listed::<ChoosingKey>();
        assert!(!actions.iter().any(|a| matches!(a, ChoosingKey::Digit(_))));
        assert_eq!(actions.last(), Some(&ChoosingKey::Levels));
    }

    #[test]
    fn keys_of_contexts_that_work_together_dont_clash() {
        let page = Page {
            section: Section::Playing,
            row: 1,
            ..Page::default()
        };
        let mut keys = KeySettings::default();
        let tab = Some(Keystroke::Code(KeyCode::Tab));
        let refused = edit_key(&page, &mut keys, tab);
        assert_eq!(
            refused,
            Err("Tab is Open or close the panel in Analysis.".into())
        );
        assert_eq!(keys, KeySettings::default());
    }

    #[test]
    fn keys_are_bound_as_typed_or_by_place() {
        let typed = press(KeyCode::KeyZ, Key::Character("Z".into()));
        assert_eq!(keystroke(&typed, true), Some(Keystroke::Char('z')));
        let tab = press(KeyCode::Tab, Key::Tab);
        assert_eq!(
            keystroke(&tab, true),
            Some(Keystroke::Shifted(KeyCode::Tab))
        );
        assert_eq!(keystroke(&tab, false), Some(Keystroke::Code(KeyCode::Tab)));
        let keypad = press(KeyCode::NumpadEnter, Key::Enter);
        assert_eq!(
            keystroke(&keypad, false),
            Some(Keystroke::Code(KeyCode::Enter))
        );
        let space = press(KeyCode::Space, Key::Space);
        assert_eq!(
            keystroke(&space, false),
            Some(Keystroke::Code(KeyCode::Space))
        );
        // The page waits past a lone Shift.
        assert_eq!(
            keystroke(&press(KeyCode::ShiftLeft, Key::Shift), true),
            None
        );
    }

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
