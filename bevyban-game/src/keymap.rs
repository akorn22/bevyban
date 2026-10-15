//! Which key does what: for every context the game can be in, a typed set of
//! actions and the keys bound to them.
//!
//! Bindings live in a `Keymap` resource built from a `Preset`, so they can
//! change at run time; hint labels are made from whatever keys are bound.

use crate::overlay::Layer;
use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevyban_core::Direction;

pub struct KeymapPlugin;

impl Plugin for KeymapPlugin {
    fn build(&self, app: &mut App) {
        let preset = Preset::default();
        app.insert_resource(Keymap::<PlayingKey>::new(preset))
            .insert_resource(Keymap::<OverlayKey>::new(preset))
            .insert_resource(Keymap::<PickedKey>::new(preset))
            .insert_resource(Keymap::<LabelsKey>::new(preset))
            .insert_resource(Keymap::<SolvingKey>::new(preset))
            .insert_resource(Keymap::<ReplayingKey>::new(preset))
            .insert_resource(Keymap::<ChoosingKey>::new(preset));
    }
}

/// A key as the player presses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keystroke {
    /// The key that types this character on the current layout, in either
    /// case, see `types`.
    Char(char),
    /// A key by its place on the keyboard, for keys that don't type.
    Code(KeyCode),
}

impl Keystroke {
    /// How the key is written on a keycap: letters in upper case.
    pub fn label(self) -> String {
        match self {
            Self::Char(c) => c.to_uppercase().collect(),
            Self::Code(code) => match code {
                KeyCode::Escape => "Esc".into(),
                KeyCode::Enter | KeyCode::NumpadEnter => "Enter".into(),
                KeyCode::Backspace => "Bksp".into(),
                KeyCode::PageUp => "PgUp".into(),
                KeyCode::PageDown => "PgDn".into(),
                KeyCode::ArrowUp => "↑".into(),
                KeyCode::ArrowDown => "↓".into(),
                KeyCode::ArrowLeft => "←".into(),
                KeyCode::ArrowRight => "→".into(),
                other => format!("{other:?}"),
            },
        }
    }
}

/// Whether `key` types `c`. Letters match in either case, so Shift and Caps
/// Lock don't matter.
///
/// `KeyCode` is the physical key, named after its place on a US keyboard, so
/// on other layouts it doesn't match the printed key: on a German one, `+`
/// is `KeyCode::BracketRight`. Hence, `Keystroke::Char` for keys that type.
fn types(key: &Key, c: char) -> bool {
    let Key::Character(text) = key else {
        return false;
    };
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|typed| typed.eq_ignore_ascii_case(&c))
        && chars.next().is_none()
}

/// A key bound to an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding<A> {
    pub key: Keystroke,
    pub action: A,
    /// Whether holding the key repeats the action, at the system's key
    /// repeat rate; see `Keys::presses`.
    pub repeats: bool,
}

/// Shorthand for the binding tables.
const fn bind<A>(key: Keystroke, action: A) -> Binding<A> {
    Binding {
        key,
        action,
        repeats: false,
    }
}

/// A binding whose action repeats while the key is held.
const fn held<A>(key: Keystroke, action: A) -> Binding<A> {
    Binding {
        key,
        action,
        repeats: true,
    }
}

/// A set of default bindings. Only today's keys for now; a settings page
/// could add others, e.g. arrows only or vim keys only.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Standard,
}

/// One row of the hint bar: what the keys of `actions` do.
pub struct Row<A: 'static> {
    pub text: &'static str,
    pub actions: &'static [A],
}

/// The actions of one context.
pub trait Actions: Copy + Eq + Send + Sync + 'static {
    /// The hint bar's rows, in order. Actions in no row work, but aren't
    /// shown.
    const ROWS: &'static [Row<Self>];

    fn bindings(preset: Preset) -> Vec<Binding<Self>>;

    /// Whether `self` and `other` never work at the same time, so they may
    /// share a key.
    fn apart(self, _other: Self) -> bool {
        false
    }
}

/// The keys bound to the actions `A`.
#[derive(Resource, Debug, Clone)]
pub struct Keymap<A: Actions> {
    bindings: Vec<Binding<A>>,
}

impl<A: Actions> Keymap<A> {
    pub fn new(preset: Preset) -> Self {
        Self {
            bindings: A::bindings(preset),
        }
    }

    /// `(keys, text)` for every row of the hint bar, e.g. `("+/-", "speed")`.
    /// Rows without bound keys are left out.
    pub fn hints(&self) -> Vec<(String, &'static str)> {
        self.hints_where(|_| true)
    }

    /// `hints` for the rows whose actions all pass `filter`, for actions
    /// that only work some of the time.
    pub fn hints_where(&self, filter: impl Fn(A) -> bool) -> Vec<(String, &'static str)> {
        A::ROWS
            .iter()
            .filter(|row| row.actions.iter().all(|&action| filter(action)))
            .filter_map(|row| {
                let keys = self.labels(|action| row.actions.contains(&action));
                (!keys.is_empty()).then_some((keys, row.text))
            })
            .collect()
    }

    /// The keys bound to `action` as a keycap shows them, e.g. `Tab`; empty
    /// if none is.
    pub fn label(&self, action: A) -> String {
        self.labels(|bound| bound == action)
    }

    /// The labels of the keys bound to the actions in `of`, joined.
    fn labels(&self, of: impl Fn(A) -> bool) -> String {
        let mut labels: Vec<String> = Vec::new();
        for binding in &self.bindings {
            let label = binding.key.label();
            if of(binding.action) && !labels.contains(&label) {
                labels.push(label);
            }
        }
        join_labels(&labels)
    }
}

/// The keymaps of all contexts, e.g. for the hint bar.
#[derive(SystemParam)]
pub struct Keymaps<'w> {
    pub choosing: Res<'w, Keymap<ChoosingKey>>,
    pub playing: Res<'w, Keymap<PlayingKey>>,
    pub overlay: Res<'w, Keymap<OverlayKey>>,
    pub picked: Res<'w, Keymap<PickedKey>>,
    pub labels: Res<'w, Keymap<LabelsKey>>,
    pub solving: Res<'w, Keymap<SolvingKey>>,
    pub replaying: Res<'w, Keymap<ReplayingKey>>,
}

/// Labels joined by `/`, except that a run of three or more one-character
/// labels of one kind is written as one: digits counting up as a range
/// (`0-9`), others side by side (`HJKL`, `←↓↑→`).
fn join_labels(labels: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut run: Vec<char> = Vec::new();
    for label in labels {
        let mut chars = label.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => {
                if run.first().is_some_and(|&first| kind(first) != kind(c)) {
                    end_run(&mut run, &mut parts);
                }
                run.push(c);
            }
            _ => {
                end_run(&mut run, &mut parts);
                parts.push(label.clone());
            }
        }
    }
    end_run(&mut run, &mut parts);
    parts.join("/")
}

/// Runs only join labels of one kind.
#[derive(PartialEq)]
enum Kind {
    Digit,
    Letter,
    Sign,
}

fn kind(c: char) -> Kind {
    if c.is_ascii_digit() {
        Kind::Digit
    } else if c.is_alphabetic() {
        Kind::Letter
    } else {
        Kind::Sign
    }
}

/// Adds a run of one-character labels to `parts`, see `join_labels`.
fn end_run(run: &mut Vec<char>, parts: &mut Vec<String>) {
    if run.len() >= 3 {
        let digits: Option<Vec<u32>> = run.iter().map(|c| c.to_digit(10)).collect();
        parts.push(match digits {
            Some(d) if d.windows(2).all(|pair| pair[1] == pair[0] + 1) => {
                format!("{}-{}", run[0], run[run.len() - 1])
            }
            _ => run.iter().collect(),
        });
    } else {
        parts.extend(run.iter().map(char::to_string));
    }
    run.clear();
}

/// The actions of context `A` whose keys were just pressed.
#[derive(SystemParam)]
pub struct Keys<'w, 's, A: Actions> {
    typed: Res<'w, ButtonInput<Key>>,
    codes: Res<'w, ButtonInput<KeyCode>>,
    events: MessageReader<'w, 's, KeyboardInput>,
    keymap: Res<'w, Keymap<A>>,
}

impl<A: Actions> Keys<'_, '_, A> {
    /// The actions of the keys pressed since this was last called, in the
    /// order they were pressed, including the repeats of held keys bound
    /// with `held`. Unlike `just` and `pressed`, this sees several presses
    /// in one frame, and presses queued while the system didn't run.
    pub fn presses(&mut self) -> Vec<A> {
        let mut actions = Vec::new();
        for event in self.events.read() {
            if event.state != ButtonState::Pressed {
                continue;
            }
            for binding in &self.keymap.bindings {
                let matches = match binding.key {
                    Keystroke::Char(c) => types(&event.logical_key, c),
                    Keystroke::Code(code) => event.key_code == code,
                };
                if matches && (binding.repeats || !event.repeat) {
                    actions.push(binding.action);
                }
            }
        }
        actions
    }

    /// Whether a key bound to `action` was just pressed.
    pub fn just(&self, action: A) -> bool {
        self.keymap
            .bindings
            .iter()
            .any(|binding| binding.action == action && self.struck(binding.key))
    }

    /// The actions whose keys were just pressed, in the order of their
    /// bindings.
    pub fn pressed(&self) -> impl Iterator<Item = A> + '_ {
        self.keymap
            .bindings
            .iter()
            .filter(|binding| self.struck(binding.key))
            .map(|binding| binding.action)
    }

    fn struck(&self, key: Keystroke) -> bool {
        match key {
            Keystroke::Char(c) => self.typed.get_just_pressed().any(|key| types(key, c)),
            Keystroke::Code(code) => self.codes.just_pressed(code),
        }
    }
}

/// While playing, unless labels are shown: then letters type them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayingKey {
    Solve,
    NextSolver,
    NextHeuristic,
    Undo,
    Reset,
    /// Label the boxes that can be pushed, to pick one by keyboard.
    Push,
    NextLevel,
    PrevLevel,
    Packs,
    Levels,
    /// Switch between replaying every step and only the pushes.
    PushesOnly,
    Move(Direction),
}

impl Actions for PlayingKey {
    // Moves and `PushesOnly` aren't shown: the bar has room for ten.
    const ROWS: &'static [Row<Self>] = &[
        Row {
            text: "solve",
            actions: &[Self::Solve],
        },
        Row {
            text: "solver",
            actions: &[Self::NextSolver],
        },
        Row {
            text: "heuristic",
            actions: &[Self::NextHeuristic],
        },
        Row {
            text: "undo",
            actions: &[Self::Undo],
        },
        Row {
            text: "reset",
            actions: &[Self::Reset],
        },
        Row {
            text: "push",
            actions: &[Self::Push],
        },
        Row {
            text: "level",
            actions: &[Self::NextLevel, Self::PrevLevel],
        },
        Row {
            text: "packs",
            actions: &[Self::Packs],
        },
        Row {
            text: "levels",
            actions: &[Self::Levels],
        },
    ];

    fn bindings(Preset::Standard: Preset) -> Vec<Binding<Self>> {
        use Direction::{Down, Left, Right, Up};
        use Keystroke::{Char, Code};
        vec![
            bind(Char('z'), Self::Solve),
            bind(Char('s'), Self::NextSolver),
            bind(Char('e'), Self::NextHeuristic),
            bind(Char('u'), Self::Undo),
            bind(Char('r'), Self::Reset),
            bind(Char('f'), Self::Push),
            bind(Char('n'), Self::NextLevel),
            bind(Char('m'), Self::PrevLevel),
            bind(Char('p'), Self::Packs),
            bind(Char('g'), Self::Levels),
            bind(Char('w'), Self::PushesOnly),
            bind(Code(KeyCode::ArrowUp), Self::Move(Up)),
            bind(Code(KeyCode::ArrowDown), Self::Move(Down)),
            bind(Code(KeyCode::ArrowLeft), Self::Move(Left)),
            bind(Code(KeyCode::ArrowRight), Self::Move(Right)),
            // As in vim.
            bind(Char('k'), Self::Move(Up)),
            bind(Char('j'), Self::Move(Down)),
            bind(Char('h'), Self::Move(Left)),
            bind(Char('l'), Self::Move(Right)),
        ]
    }
}

/// The analysis overlay's keys, while playing or replaying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayKey {
    /// Open or close the panel.
    Panel,
    /// Turn a layer on or off, while the panel is open. The panel shows
    /// these keys itself.
    Layer(Layer),
}

impl Actions for OverlayKey {
    const ROWS: &'static [Row<Self>] = &[Row {
        text: "analysis",
        actions: &[Self::Panel],
    }];

    fn bindings(Preset::Standard: Preset) -> Vec<Binding<Self>> {
        use Keystroke::{Char, Code};
        let mut bindings = vec![bind(Code(KeyCode::Tab), Self::Panel)];
        // A layer's number is its place in the panel, from 1.
        for (digit, layer) in ('1'..).zip(Layer::ALL) {
            bindings.push(bind(Char(digit), Self::Layer(layer)));
        }
        bindings
    }
}

/// While a box picked with the mouse is marked, on top of `PlayingKey`,
/// whose moves then wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickedKey {
    /// Push the box one cell.
    Nudge(Direction),
    /// Put the box down.
    Drop,
}

impl Actions for PickedKey {
    const ROWS: &'static [Row<Self>] = &[
        Row {
            text: "nudge",
            actions: &[
                Self::Nudge(Direction::Left),
                Self::Nudge(Direction::Down),
                Self::Nudge(Direction::Up),
                Self::Nudge(Direction::Right),
            ],
        },
        Row {
            text: "drop",
            actions: &[Self::Drop],
        },
    ];

    fn bindings(Preset::Standard: Preset) -> Vec<Binding<Self>> {
        use Direction::{Down, Left, Right, Up};
        use Keystroke::{Char, Code};
        vec![
            bind(Code(KeyCode::ArrowLeft), Self::Nudge(Left)),
            bind(Code(KeyCode::ArrowDown), Self::Nudge(Down)),
            bind(Code(KeyCode::ArrowUp), Self::Nudge(Up)),
            bind(Code(KeyCode::ArrowRight), Self::Nudge(Right)),
            bind(Char('h'), Self::Nudge(Left)),
            bind(Char('j'), Self::Nudge(Down)),
            bind(Char('k'), Self::Nudge(Up)),
            bind(Char('l'), Self::Nudge(Right)),
            bind(Code(KeyCode::Escape), Self::Drop),
        ]
    }
}

/// While labels are shown: letters type them (see `labels`), so only keys
/// that type no label can do anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelsKey {
    /// From a box's targets back to the box labels, or from those back to
    /// playing.
    Back,
    /// Back to playing.
    Close,
    /// Take back a typed letter.
    Erase,
    /// Push the picked box one cell.
    Nudge(Direction),
}

impl Actions for LabelsKey {
    const ROWS: &'static [Row<Self>] = &[
        Row {
            text: "back",
            actions: &[Self::Back],
        },
        Row {
            text: "close",
            actions: &[Self::Close],
        },
        Row {
            text: "erase",
            actions: &[Self::Erase],
        },
        Row {
            text: "nudge",
            actions: &[
                Self::Nudge(Direction::Left),
                Self::Nudge(Direction::Down),
                Self::Nudge(Direction::Up),
                Self::Nudge(Direction::Right),
            ],
        },
    ];

    fn bindings(Preset::Standard: Preset) -> Vec<Binding<Self>> {
        use Direction::{Down, Left, Right, Up};
        use Keystroke::{Char, Code};
        vec![
            bind(Code(KeyCode::Escape), Self::Back),
            bind(Char('f'), Self::Close),
            bind(Code(KeyCode::Backspace), Self::Erase),
            bind(Code(KeyCode::ArrowLeft), Self::Nudge(Left)),
            bind(Code(KeyCode::ArrowDown), Self::Nudge(Down)),
            bind(Code(KeyCode::ArrowUp), Self::Nudge(Up)),
            bind(Code(KeyCode::ArrowRight), Self::Nudge(Right)),
        ]
    }
}

/// While the overlay lists packs or levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoosingKey {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    /// A digit of the number to go to.
    Digit(u8),
    /// Open the highlighted pack.
    Open,
    /// Play the highlighted level.
    Play,
    /// Take back a digit, or go from the levels back to the packs.
    Erase,
    /// Forget the number typed, or close the overlay.
    Close,
    Packs,
    Levels,
}

impl Actions for ChoosingKey {
    // Home, End and Backspace aren't shown.
    const ROWS: &'static [Row<Self>] = &[
        Row {
            text: "open",
            actions: &[Self::Open],
        },
        Row {
            text: "play",
            actions: &[Self::Play],
        },
        Row {
            text: "close",
            actions: &[Self::Close],
        },
        Row {
            text: "move",
            actions: &[Self::Down, Self::Up],
        },
        Row {
            text: "page",
            actions: &[Self::PageUp, Self::PageDown],
        },
        Row {
            text: "go to",
            actions: &[
                Self::Digit(0),
                Self::Digit(1),
                Self::Digit(2),
                Self::Digit(3),
                Self::Digit(4),
                Self::Digit(5),
                Self::Digit(6),
                Self::Digit(7),
                Self::Digit(8),
                Self::Digit(9),
            ],
        },
        Row {
            text: "levels",
            actions: &[Self::Levels],
        },
        Row {
            text: "packs",
            actions: &[Self::Packs],
        },
    ];

    fn bindings(Preset::Standard: Preset) -> Vec<Binding<Self>> {
        use Keystroke::{Char, Code};
        let mut bindings = vec![
            held(Code(KeyCode::ArrowDown), Self::Down),
            held(Code(KeyCode::ArrowUp), Self::Up),
            held(Char('j'), Self::Down),
            held(Char('k'), Self::Up),
            held(Code(KeyCode::PageUp), Self::PageUp),
            held(Code(KeyCode::PageDown), Self::PageDown),
            held(Code(KeyCode::Home), Self::First),
            held(Code(KeyCode::End), Self::Last),
        ];
        // Held digits don't repeat: "1111" by accident is no help.
        for (c, digit) in ('0'..='9').zip(0..) {
            bindings.push(bind(Char(c), Self::Digit(digit)));
        }
        bindings.extend([
            bind(Code(KeyCode::Enter), Self::Open),
            bind(Code(KeyCode::NumpadEnter), Self::Open),
            bind(Code(KeyCode::Enter), Self::Play),
            bind(Code(KeyCode::NumpadEnter), Self::Play),
            bind(Code(KeyCode::Escape), Self::Close),
            bind(Code(KeyCode::Backspace), Self::Erase),
            bind(Char('p'), Self::Packs),
            bind(Char('g'), Self::Levels),
        ]);
        bindings
    }

    /// Packs open, levels play.
    fn apart(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Open, Self::Play) | (Self::Play, Self::Open)
        )
    }
}

/// While a search runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolvingKey {
    Cancel,
}

impl Actions for SolvingKey {
    const ROWS: &'static [Row<Self>] = &[Row {
        text: "cancel",
        actions: &[Self::Cancel],
    }];

    fn bindings(Preset::Standard: Preset) -> Vec<Binding<Self>> {
        use Keystroke::{Char, Code};
        vec![
            bind(Code(KeyCode::Escape), Self::Cancel),
            // The solve key again.
            bind(Char('z'), Self::Cancel),
        ]
    }
}

/// While a replay plays or is paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayingKey {
    /// Stop where the replay is.
    Stop,
    /// Play the rest at once.
    Finish,
    Pause,
    Faster,
    Slower,
    /// Switch between replaying every step and only the pushes.
    PushesOnly,
}

impl Actions for ReplayingKey {
    const ROWS: &'static [Row<Self>] = &[
        Row {
            text: "stop",
            actions: &[Self::Stop],
        },
        Row {
            text: "finish",
            actions: &[Self::Finish],
        },
        Row {
            text: "pause",
            actions: &[Self::Pause],
        },
        Row {
            text: "speed",
            actions: &[Self::Faster, Self::Slower],
        },
        Row {
            text: "pushes only",
            actions: &[Self::PushesOnly],
        },
    ];

    fn bindings(Preset::Standard: Preset) -> Vec<Binding<Self>> {
        use Keystroke::{Char, Code};
        vec![
            bind(Code(KeyCode::Escape), Self::Stop),
            bind(Char('f'), Self::Finish),
            bind(Code(KeyCode::Space), Self::Pause),
            bind(Char('+'), Self::Faster),
            bind(Char('-'), Self::Slower),
            bind(Char('w'), Self::PushesOnly),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Actions, ChoosingKey, Keymap, Keystroke, LabelsKey, OverlayKey, PickedKey, PlayingKey,
        Preset, ReplayingKey, SolvingKey, join_labels, types,
    };
    use crate::overlay::Layer;
    use crate::pick::labels::ALPHABET;
    use bevy::input::keyboard::Key;

    /// No key does two things in one context.
    fn assert_no_key_twice<A: Actions + std::fmt::Debug>() {
        for preset in [Preset::Standard] {
            let bindings = A::bindings(preset);
            for (i, a) in bindings.iter().enumerate() {
                for b in &bindings[i + 1..] {
                    assert!(
                        a.key != b.key || a.action.apart(b.action),
                        "{:?} is bound twice in {preset:?}",
                        a.key
                    );
                }
            }
        }
    }

    #[test]
    fn no_key_is_bound_twice() {
        assert_no_key_twice::<PlayingKey>();
        assert_no_key_twice::<OverlayKey>();
        assert_no_key_twice::<PickedKey>();
        assert_no_key_twice::<LabelsKey>();
        assert_no_key_twice::<SolvingKey>();
        assert_no_key_twice::<ReplayingKey>();
        assert_no_key_twice::<ChoosingKey>();
    }

    #[test]
    fn hints_show_the_bound_keys() {
        let hints = Keymap::<ReplayingKey>::new(Preset::Standard).hints();
        assert_eq!(hints[0], ("Esc".to_string(), "stop"));
        assert_eq!(hints[3], ("+/-".to_string(), "speed"));
        assert_eq!(hints[4], ("W".to_string(), "pushes only"));
    }

    /// While labels are shown, letters type them.
    #[test]
    fn label_keys_type_no_label() {
        for binding in LabelsKey::bindings(Preset::Standard) {
            if let Keystroke::Char(c) = binding.key {
                assert!(!ALPHABET.contains(&c), "{c} types labels");
            }
        }
    }

    #[test]
    fn nudges_show_as_one_keycap() {
        let hints = Keymap::<PickedKey>::new(Preset::Standard).hints();
        assert_eq!(hints[0], ("←↓↑→/HJKL".to_string(), "nudge"));
    }

    #[test]
    fn matches_the_typed_character() {
        assert!(types(&Key::Character("+".into()), '+'));
        assert!(!types(&Key::Character("+".into()), '-'));
        assert!(!types(&Key::Space, ' '));
    }

    /// Shortcuts still work with Shift or Caps Lock.
    #[test]
    fn letters_ignore_case() {
        assert!(types(&Key::Character("Z".into()), 'z'));
        assert!(types(&Key::Character("z".into()), 'z'));
    }

    #[test]
    fn chooser_hints_show_ranges_and_pairs() {
        let hints = Keymap::<ChoosingKey>::new(Preset::Standard).hints();
        let keys = |text| {
            hints
                .iter()
                .find(|(_, t)| *t == text)
                .map(|(k, _)| k.as_str())
        };
        assert_eq!(keys("open"), Some("Enter"));
        assert_eq!(keys("page"), Some("PgUp/PgDn"));
        assert_eq!(keys("go to"), Some("0-9"));
    }

    #[test]
    fn playing_hints_keep_their_order() {
        let keys: Vec<String> = Keymap::<PlayingKey>::new(Preset::Standard)
            .hints()
            .into_iter()
            .map(|(keys, _)| keys)
            .collect();
        assert_eq!(keys, ["Z", "S", "E", "U", "R", "F", "N/M", "P", "G"]);
    }

    #[test]
    fn layers_are_numbered_from_one() {
        let keymap = Keymap::<OverlayKey>::new(Preset::Standard);
        assert_eq!(keymap.label(OverlayKey::Panel), "Tab");
        assert_eq!(keymap.label(OverlayKey::Layer(Layer::ALL[0])), "1");
        assert_eq!(keymap.label(OverlayKey::Layer(Layer::ALL[4])), "5");
    }

    #[test]
    fn runs_of_single_keys_are_one_label() {
        let labels = |all: &[&str]| all.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(join_labels(&labels(&["0", "1", "2", "3"])), "0-3");
        assert_eq!(join_labels(&labels(&["1", "2"])), "1/2");
        assert_eq!(join_labels(&labels(&["N", "M"])), "N/M");
        assert_eq!(join_labels(&labels(&["Esc", "Z"])), "Esc/Z");
        assert_eq!(join_labels(&labels(&["2", "1", "3"])), "213");
    }
}
