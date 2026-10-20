//! Which key does what: for every context the game can be in, a typed set of
//! actions and the keys bound to them.
//!
//! Every action has two slots for a key, so it can have a main key and a
//! second one, e.g. an arrow and its vim letter. Presets fill one slot of
//! the actions they cover, see `Preset`. The slots live in a `Keymap`
//! resource per context, built from `KeySettings`, so they can change at run
//! time; hint labels are made from whatever keys are bound.

use crate::overlay::Layer;
use crate::pick::labels::ALPHABET;
use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevyban_core::Direction;
use serde::{Deserialize, Serialize};

pub struct KeymapPlugin;

impl Plugin for KeymapPlugin {
    /// Builds the keymaps right away from the `KeySettings` the settings
    /// plugin inserted, and again whenever they change.
    fn build(&self, app: &mut App) {
        let settings = app
            .world_mut()
            .get_resource_or_init::<KeySettings>()
            .clone();
        insert_keymaps(&settings, app.world_mut());
        app.add_systems(First, rebuild_keymaps.run_if(changed_after_start));
    }
}

fn insert_keymaps(settings: &KeySettings, world: &mut World) {
    world.insert_resource(Keymap::new(&settings.playing));
    world.insert_resource(Keymap::new(&settings.overlay));
    world.insert_resource(Keymap::new(&settings.picked));
    world.insert_resource(Keymap::new(&settings.labels));
    world.insert_resource(Keymap::new(&settings.solving));
    world.insert_resource(Keymap::new(&settings.replaying));
    world.insert_resource(Keymap::new(&settings.choosing));
}

/// Not when the settings were just inserted, as `build` used them already.
fn changed_after_start(settings: Res<KeySettings>) -> bool {
    settings.is_changed() && !settings.is_added()
}

fn rebuild_keymaps(world: &mut World) {
    let settings = world.resource::<KeySettings>().clone();
    insert_keymaps(&settings, world);
}

/// The two key slots of an action; either may be empty.
pub type Slots = [Option<Keystroke>; 2];

/// The keys of every context as the player set them, kept between runs, see
/// `settings`. An action missing from its list, e.g. because nothing was
/// saved yet, has its keys from `DEFAULT_LAYOUT`.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeySettings {
    pub playing: Vec<(PlayingKey, Slots)>,
    pub overlay: Vec<(OverlayKey, Slots)>,
    pub picked: Vec<(PickedKey, Slots)>,
    pub labels: Vec<(LabelsKey, Slots)>,
    pub solving: Vec<(SolvingKey, Slots)>,
    pub replaying: Vec<(ReplayingKey, Slots)>,
    pub choosing: Vec<(ChoosingKey, Slots)>,
}

impl KeySettings {
    /// Puts the keys of `preset` into `slot` of the actions it covers, in
    /// every context, and keeps all other keys.
    pub fn apply(&mut self, preset: &Preset, slot: usize) {
        fn apply<A: Actions>(saved: &mut Vec<(A, Slots)>, preset: &Preset, slot: usize) {
            let mut keymap = Keymap::new(saved);
            keymap.apply(A::keys_of(preset), slot);
            *saved = keymap.slots;
        }
        apply(&mut self.playing, preset, slot);
        apply(&mut self.overlay, preset, slot);
        apply(&mut self.picked, preset, slot);
        apply(&mut self.labels, preset, slot);
        apply(&mut self.solving, preset, slot);
        apply(&mut self.replaying, preset, slot);
        apply(&mut self.choosing, preset, slot);
    }
}

/// A key as the player presses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

/// A key bound to an action, one filled slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Binding<A> {
    key: Keystroke,
    action: A,
}

/// One row of the hint bar: what the keys of `actions` do.
pub struct Row<A: 'static> {
    pub text: &'static str,
    pub actions: &'static [A],
}

/// The actions of one context.
pub trait Actions: Copy + Eq + Send + Sync + std::fmt::Debug + 'static {
    /// Every action, in the order the settings page lists them.
    const ALL: &'static [Self];

    /// The hint bar's rows, in order. Actions in no row work, but aren't
    /// shown.
    const ROWS: &'static [Row<Self>];

    /// The keys `preset` has for this context.
    fn keys_of(preset: &Preset) -> &'static [(Self, Keystroke)];

    /// Whether holding a key repeats the action, at the system's key repeat
    /// rate; see `Keys::presses`.
    fn repeats(self) -> bool {
        false
    }

    /// Whether `key` can be bound in this context at all.
    fn allows(_key: Keystroke) -> bool {
        true
    }

    /// Whether `self` and `other` never work at the same time, so they may
    /// share a key.
    fn apart(self, _other: Self) -> bool {
        false
    }
}

/// The keys bound to the actions `A`: two slots for each of `A::ALL`.
#[derive(Resource, Debug, Clone)]
pub struct Keymap<A: Actions> {
    slots: Vec<(A, Slots)>,
}

impl<A: Actions> Keymap<A> {
    /// `DEFAULT_LAYOUT` with the `saved` slots on top. A saved key that
    /// doesn't fit, such as one another action has, is dropped with a
    /// warning.
    pub fn new(saved: &[(A, Slots)]) -> Self {
        let mut keymap = Self {
            slots: A::ALL.iter().map(|&action| (action, [None; 2])).collect(),
        };
        for &(preset, slot) in DEFAULT_LAYOUT {
            keymap.apply(A::keys_of(preset), slot);
        }
        for &(action, keys) in saved {
            if let Some((_, slots)) = keymap.slots.iter_mut().find(|(a, _)| *a == action) {
                *slots = keys;
            }
        }
        keymap.drop_misfits();
        keymap
    }

    /// Puts `keys` into `slot` of their actions. A key wins over the same
    /// key elsewhere, which is cleared.
    fn apply(&mut self, keys: &[(A, Keystroke)], slot: usize) {
        for &(action, key) in keys {
            debug_assert!(A::allows(key), "{key:?} can't be bound in a preset");
            for (other, slots) in &mut self.slots {
                for (index, bound) in slots.iter_mut().enumerate() {
                    let same_place = *other == action && index == slot;
                    let clashes = *other == action || !other.apart(action);
                    if *bound == Some(key) && !same_place && clashes {
                        *bound = None;
                    }
                }
            }
            if let Some((_, slots)) = self.slots.iter_mut().find(|(a, _)| *a == action) {
                slots[slot] = Some(key);
            }
        }
    }

    /// Clears keys that can't be bound here or that an action earlier in the
    /// list already has, as hand-edited settings may hold.
    fn drop_misfits(&mut self) {
        let mut taken: Vec<Binding<A>> = Vec::new();
        for (action, slots) in &mut self.slots {
            for bound in slots.iter_mut() {
                let Some(key) = *bound else {
                    continue;
                };
                let clash = taken
                    .iter()
                    .find(|b| b.key == key && (b.action == *action || !b.action.apart(*action)));
                let reason = if !A::allows(key) {
                    format!("{} can't be bound here", key.label())
                } else if let Some(clash) = clash {
                    format!("{} is bound to {:?}", key.label(), clash.action)
                } else {
                    taken.push(Binding {
                        key,
                        action: *action,
                    });
                    continue;
                };
                warn!("Dropping {:?}'s key: {reason}", action);
                *bound = None;
            }
        }
    }

    /// The two slots of `action`.
    pub fn slots(&self, action: A) -> Slots {
        self.slots
            .iter()
            .find(|(a, _)| *a == action)
            .map_or([None; 2], |&(_, slots)| slots)
    }

    /// The filled slots, first slots first.
    fn bindings(&self) -> impl Iterator<Item = Binding<A>> + '_ {
        (0..2).flat_map(move |slot| {
            self.slots.iter().filter_map(move |&(action, keys)| {
                Some(Binding {
                    key: keys[slot]?,
                    action,
                })
            })
        })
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
                let keys = self.labels(row.actions);
                (!keys.is_empty()).then_some((keys, row.text))
            })
            .collect()
    }

    /// The keys bound to `action` as a keycap shows them, e.g. `Tab`; empty
    /// if none is.
    pub fn label(&self, action: A) -> String {
        self.labels(&[action])
    }

    /// The labels of the keys bound to `actions`, joined: first slots first,
    /// each in the order of `actions`.
    fn labels(&self, actions: &[A]) -> String {
        let mut labels: Vec<String> = Vec::new();
        for slot in 0..2 {
            for &action in actions {
                if let Some(key) = self.slots(action)[slot]
                    && !labels.contains(&key.label())
                {
                    labels.push(key.label());
                }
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
    /// order they were pressed, including the repeats of held keys of
    /// actions that repeat. Unlike `just` and `pressed`, this sees several presses
    /// in one frame, and presses queued while the system didn't run.
    pub fn presses(&mut self) -> Vec<A> {
        let mut actions = Vec::new();
        for event in self.events.read() {
            if event.state != ButtonState::Pressed {
                continue;
            }
            for binding in self.keymap.bindings() {
                let matches = match binding.key {
                    Keystroke::Char(c) => types(&event.logical_key, c),
                    Keystroke::Code(code) => event.key_code == code,
                };
                if matches && (binding.action.repeats() || !event.repeat) {
                    actions.push(binding.action);
                }
            }
        }
        actions
    }

    /// Whether a key bound to `action` was just pressed.
    pub fn just(&self, action: A) -> bool {
        self.keymap
            .bindings()
            .any(|binding| binding.action == action && self.struck(binding.key))
    }

    /// The actions whose keys were just pressed, first slots first.
    pub fn pressed(&self) -> impl Iterator<Item = A> + '_ {
        self.keymap
            .bindings()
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    Move(#[serde(with = "DirectionName")] Direction),
}

impl Actions for PlayingKey {
    const ALL: &'static [Self] = &[
        Self::Solve,
        Self::NextSolver,
        Self::NextHeuristic,
        Self::Undo,
        Self::Reset,
        Self::Push,
        Self::NextLevel,
        Self::PrevLevel,
        Self::Packs,
        Self::Levels,
        Self::PushesOnly,
        Self::Move(Direction::Up),
        Self::Move(Direction::Down),
        Self::Move(Direction::Left),
        Self::Move(Direction::Right),
    ];

    fn keys_of(preset: &Preset) -> &'static [(Self, Keystroke)] {
        preset.playing
    }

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
}

/// The analysis overlay's keys, while playing or replaying.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverlayKey {
    /// Open or close the panel.
    Panel,
    /// Turn a layer on or off, while the panel is open. The panel shows
    /// these keys itself.
    Layer(Layer),
}

impl Actions for OverlayKey {
    const ALL: &'static [Self] = &[
        Self::Panel,
        Self::Layer(Layer::ALL[0]),
        Self::Layer(Layer::ALL[1]),
        Self::Layer(Layer::ALL[2]),
        Self::Layer(Layer::ALL[3]),
        Self::Layer(Layer::ALL[4]),
    ];

    fn keys_of(preset: &Preset) -> &'static [(Self, Keystroke)] {
        preset.overlay
    }

    const ROWS: &'static [Row<Self>] = &[Row {
        text: "analysis",
        actions: &[Self::Panel],
    }];
}

/// While a box picked with the mouse is marked, on top of `PlayingKey`,
/// whose moves then wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PickedKey {
    /// Push the box one cell.
    Nudge(#[serde(with = "DirectionName")] Direction),
    /// Put the box down.
    Drop,
}

impl Actions for PickedKey {
    const ALL: &'static [Self] = &[
        Self::Nudge(Direction::Left),
        Self::Nudge(Direction::Down),
        Self::Nudge(Direction::Up),
        Self::Nudge(Direction::Right),
        Self::Drop,
    ];

    fn keys_of(preset: &Preset) -> &'static [(Self, Keystroke)] {
        preset.picked
    }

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
}

/// While labels are shown: letters type them (see `labels`), so only keys
/// that type no label can do anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LabelsKey {
    /// From a box's targets back to the box labels, or from those back to
    /// playing.
    Back,
    /// Back to playing.
    Close,
    /// Take back a typed letter.
    Erase,
    /// Push the picked box one cell.
    Nudge(#[serde(with = "DirectionName")] Direction),
}

impl Actions for LabelsKey {
    const ALL: &'static [Self] = &[
        Self::Back,
        Self::Close,
        Self::Erase,
        Self::Nudge(Direction::Left),
        Self::Nudge(Direction::Down),
        Self::Nudge(Direction::Up),
        Self::Nudge(Direction::Right),
    ];

    fn keys_of(preset: &Preset) -> &'static [(Self, Keystroke)] {
        preset.labels
    }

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

    /// Letters that type labels can't do anything else.
    fn allows(key: Keystroke) -> bool {
        !matches!(key, Keystroke::Char(c) if ALPHABET.contains(&c.to_ascii_lowercase()))
    }
}

/// While the overlay lists packs or levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    const ALL: &'static [Self] = &[
        Self::Up,
        Self::Down,
        Self::PageUp,
        Self::PageDown,
        Self::First,
        Self::Last,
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
        Self::Open,
        Self::Play,
        Self::Erase,
        Self::Close,
        Self::Packs,
        Self::Levels,
    ];

    fn keys_of(preset: &Preset) -> &'static [(Self, Keystroke)] {
        preset.choosing
    }

    /// Moving through the list; held digits don't repeat, as "1111" by
    /// accident is no help.
    fn repeats(self) -> bool {
        matches!(
            self,
            Self::Up | Self::Down | Self::PageUp | Self::PageDown | Self::First | Self::Last
        )
    }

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

    /// Packs open, levels play.
    fn apart(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Open, Self::Play) | (Self::Play, Self::Open)
        )
    }
}

/// While a search runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SolvingKey {
    Cancel,
}

impl Actions for SolvingKey {
    const ALL: &'static [Self] = &[Self::Cancel];

    fn keys_of(preset: &Preset) -> &'static [(Self, Keystroke)] {
        preset.solving
    }

    const ROWS: &'static [Row<Self>] = &[Row {
        text: "cancel",
        actions: &[Self::Cancel],
    }];
}

/// While a replay plays or is paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    const ALL: &'static [Self] = &[
        Self::Stop,
        Self::Finish,
        Self::Pause,
        Self::Faster,
        Self::Slower,
        Self::PushesOnly,
    ];

    fn keys_of(preset: &Preset) -> &'static [(Self, Keystroke)] {
        preset.replaying
    }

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
}

/// Keys for some of the actions, to put into one slot of each, see
/// `KeySettings::apply`. A preset can cover a single context or a single
/// idea, like moving with the arrows, and leaves all other keys alone.
pub struct Preset {
    pub name: &'static str,
    pub playing: &'static [(PlayingKey, Keystroke)],
    pub overlay: &'static [(OverlayKey, Keystroke)],
    pub picked: &'static [(PickedKey, Keystroke)],
    pub labels: &'static [(LabelsKey, Keystroke)],
    pub solving: &'static [(SolvingKey, Keystroke)],
    pub replaying: &'static [(ReplayingKey, Keystroke)],
    pub choosing: &'static [(ChoosingKey, Keystroke)],
}

/// The base of the presets below: no keys.
const NO_KEYS: Preset = Preset {
    name: "",
    playing: &[],
    overlay: &[],
    picked: &[],
    labels: &[],
    solving: &[],
    replaying: &[],
    choosing: &[],
};

const UP: KeyCode = KeyCode::ArrowUp;
const DOWN: KeyCode = KeyCode::ArrowDown;
const LEFT: KeyCode = KeyCode::ArrowLeft;
const RIGHT: KeyCode = KeyCode::ArrowRight;

/// Moving, nudging and going through lists with the arrow keys.
pub const ARROWS: Preset = {
    use Direction::{Down, Left, Right, Up};
    use Keystroke::Code;
    Preset {
        name: "arrows",
        playing: &[
            (PlayingKey::Move(Up), Code(UP)),
            (PlayingKey::Move(Down), Code(DOWN)),
            (PlayingKey::Move(Left), Code(LEFT)),
            (PlayingKey::Move(Right), Code(RIGHT)),
        ],
        picked: &[
            (PickedKey::Nudge(Up), Code(UP)),
            (PickedKey::Nudge(Down), Code(DOWN)),
            (PickedKey::Nudge(Left), Code(LEFT)),
            (PickedKey::Nudge(Right), Code(RIGHT)),
        ],
        labels: &[
            (LabelsKey::Nudge(Up), Code(UP)),
            (LabelsKey::Nudge(Down), Code(DOWN)),
            (LabelsKey::Nudge(Left), Code(LEFT)),
            (LabelsKey::Nudge(Right), Code(RIGHT)),
        ],
        choosing: &[(ChoosingKey::Up, Code(UP)), (ChoosingKey::Down, Code(DOWN))],
        ..NO_KEYS
    }
};

/// The same with HJKL, as in vim. Not while labels are shown, where letters
/// type labels.
pub const VIM: Preset = {
    use Direction::{Down, Left, Right, Up};
    use Keystroke::Char;
    Preset {
        name: "vim",
        playing: &[
            (PlayingKey::Move(Up), Char('k')),
            (PlayingKey::Move(Down), Char('j')),
            (PlayingKey::Move(Left), Char('h')),
            (PlayingKey::Move(Right), Char('l')),
        ],
        picked: &[
            (PickedKey::Nudge(Up), Char('k')),
            (PickedKey::Nudge(Down), Char('j')),
            (PickedKey::Nudge(Left), Char('h')),
            (PickedKey::Nudge(Right), Char('l')),
        ],
        choosing: &[(ChoosingKey::Up, Char('k')), (ChoosingKey::Down, Char('j'))],
        ..NO_KEYS
    }
};

/// Every key that isn't for moving: letters while playing, Esc to go back,
/// and so on.
pub const STANDARD: Preset = {
    use Keystroke::{Char, Code};
    Preset {
        name: "standard",
        playing: &[
            (PlayingKey::Solve, Char('z')),
            (PlayingKey::NextSolver, Char('s')),
            (PlayingKey::NextHeuristic, Char('e')),
            (PlayingKey::Undo, Char('u')),
            (PlayingKey::Reset, Char('r')),
            (PlayingKey::Push, Char('f')),
            (PlayingKey::NextLevel, Char('n')),
            (PlayingKey::PrevLevel, Char('m')),
            (PlayingKey::Packs, Char('p')),
            (PlayingKey::Levels, Char('g')),
            (PlayingKey::PushesOnly, Char('w')),
        ],
        // A layer's number is its place in the panel, from 1.
        overlay: &[
            (OverlayKey::Panel, Code(KeyCode::Tab)),
            (OverlayKey::Layer(Layer::ALL[0]), Char('1')),
            (OverlayKey::Layer(Layer::ALL[1]), Char('2')),
            (OverlayKey::Layer(Layer::ALL[2]), Char('3')),
            (OverlayKey::Layer(Layer::ALL[3]), Char('4')),
            (OverlayKey::Layer(Layer::ALL[4]), Char('5')),
        ],
        picked: &[(PickedKey::Drop, Code(KeyCode::Escape))],
        labels: &[
            (LabelsKey::Back, Code(KeyCode::Escape)),
            (LabelsKey::Close, Char('f')),
            (LabelsKey::Erase, Code(KeyCode::Backspace)),
        ],
        solving: &[(SolvingKey::Cancel, Code(KeyCode::Escape))],
        replaying: &[
            (ReplayingKey::Stop, Code(KeyCode::Escape)),
            (ReplayingKey::Finish, Char('f')),
            (ReplayingKey::Pause, Code(KeyCode::Space)),
            (ReplayingKey::Faster, Char('+')),
            (ReplayingKey::Slower, Char('-')),
            (ReplayingKey::PushesOnly, Char('w')),
        ],
        choosing: &[
            (ChoosingKey::PageUp, Code(KeyCode::PageUp)),
            (ChoosingKey::PageDown, Code(KeyCode::PageDown)),
            (ChoosingKey::First, Code(KeyCode::Home)),
            (ChoosingKey::Last, Code(KeyCode::End)),
            (ChoosingKey::Digit(0), Char('0')),
            (ChoosingKey::Digit(1), Char('1')),
            (ChoosingKey::Digit(2), Char('2')),
            (ChoosingKey::Digit(3), Char('3')),
            (ChoosingKey::Digit(4), Char('4')),
            (ChoosingKey::Digit(5), Char('5')),
            (ChoosingKey::Digit(6), Char('6')),
            (ChoosingKey::Digit(7), Char('7')),
            (ChoosingKey::Digit(8), Char('8')),
            (ChoosingKey::Digit(9), Char('9')),
            (ChoosingKey::Open, Code(KeyCode::Enter)),
            (ChoosingKey::Play, Code(KeyCode::Enter)),
            (ChoosingKey::Close, Code(KeyCode::Escape)),
            (ChoosingKey::Erase, Code(KeyCode::Backspace)),
            (ChoosingKey::Packs, Char('p')),
            (ChoosingKey::Levels, Char('g')),
        ],
    }
};

/// Second keys for a few actions: the keypad's Enter, and the solve key
/// again to cancel a search.
pub const EXTRAS: Preset = {
    use Keystroke::{Char, Code};
    Preset {
        name: "extras",
        solving: &[(SolvingKey::Cancel, Char('z'))],
        choosing: &[
            (ChoosingKey::Open, Code(KeyCode::NumpadEnter)),
            (ChoosingKey::Play, Code(KeyCode::NumpadEnter)),
        ],
        ..NO_KEYS
    }
};

/// Every preset, e.g. for the settings page.
pub const PRESETS: [&Preset; 4] = [&STANDARD, &ARROWS, &VIM, &EXTRAS];

/// The keys before the player changes any: each preset with the slot it
/// fills.
pub const DEFAULT_LAYOUT: &[(&Preset, usize)] =
    &[(&STANDARD, 0), (&ARROWS, 0), (&VIM, 1), (&EXTRAS, 1)];

/// `Direction` by name in the settings file; it lives in core, which has no
/// serde.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Direction")]
enum DirectionName {
    Up,
    Right,
    Down,
    Left,
}

#[cfg(test)]
mod tests {
    use super::{
        ARROWS, Actions, ChoosingKey, DEFAULT_LAYOUT, KeySettings, Keymap, Keystroke, LabelsKey,
        OverlayKey, PRESETS, PickedKey, PlayingKey, ReplayingKey, SolvingKey, VIM, join_labels,
        types,
    };
    use crate::overlay::Layer;
    use bevy::input::keyboard::Key;
    use bevy::prelude::KeyCode;
    use bevyban_core::Direction;

    fn standard<A: Actions>() -> Keymap<A> {
        Keymap::new(&[])
    }

    /// The default layout gives every action a key and no key twice, and
    /// every preset only has keys its contexts allow.
    fn assert_fits<A: Actions>() {
        let keymap = standard::<A>();
        for &action in A::ALL {
            assert!(keymap.slots(action) != [None; 2], "{action:?} has no key");
        }
        let bindings: Vec<_> = keymap.bindings().collect();
        for (i, a) in bindings.iter().enumerate() {
            for b in &bindings[i + 1..] {
                assert!(
                    a.key != b.key || (a.action != b.action && a.action.apart(b.action)),
                    "{:?} is bound twice",
                    a.key
                );
            }
        }
        for preset in PRESETS {
            for &(action, key) in A::keys_of(preset) {
                assert!(
                    A::allows(key),
                    "{} binds {key:?} to {action:?}",
                    preset.name
                );
            }
        }
    }

    #[test]
    fn default_layout_and_presets_fit_every_context() {
        assert_fits::<PlayingKey>();
        assert_fits::<OverlayKey>();
        assert_fits::<PickedKey>();
        assert_fits::<LabelsKey>();
        assert_fits::<SolvingKey>();
        assert_fits::<ReplayingKey>();
        assert_fits::<ChoosingKey>();
    }

    #[test]
    fn default_layout_has_both_arrows_and_vim_keys() {
        let up = PlayingKey::Move(Direction::Up);
        assert_eq!(standard::<PlayingKey>().label(up), "↑/K");
        assert_eq!(standard::<SolvingKey>().label(SolvingKey::Cancel), "Esc/Z");
        assert!(
            DEFAULT_LAYOUT
                .iter()
                .any(|&(preset, _)| preset.name == "vim")
        );
    }

    #[test]
    fn a_preset_fills_one_slot_and_keeps_the_rest() {
        let up = PlayingKey::Move(Direction::Up);
        let mut settings = KeySettings::default();
        // Vim's K moves from the second slot to the first, over the arrow.
        settings.apply(&VIM, 0);
        let keymap = Keymap::new(&settings.playing);
        assert_eq!(keymap.slots(up), [Some(Keystroke::Char('k')), None]);
        assert_eq!(keymap.label(PlayingKey::Solve), "Z");

        settings.apply(&ARROWS, 1);
        let keymap = Keymap::new(&settings.playing);
        assert_eq!(keymap.label(up), "K/↑");
    }

    #[test]
    fn a_preset_key_moves_away_from_other_actions() {
        let mut keymap = standard::<PlayingKey>();
        keymap.apply(&[(PlayingKey::Solve, Keystroke::Char('u'))], 1);
        assert_eq!(keymap.label(PlayingKey::Solve), "Z/U");
        assert_eq!(keymap.label(PlayingKey::Undo), "");
    }

    #[test]
    fn saved_slots_replace_the_defaults() {
        let saved = [(PlayingKey::Solve, [Some(Keystroke::Char('x')), None])];
        let keymap = Keymap::new(&saved);
        assert_eq!(keymap.label(PlayingKey::Solve), "X");
        assert_eq!(keymap.label(PlayingKey::Undo), "U");
    }

    #[test]
    fn saved_keys_that_dont_fit_are_dropped() {
        // A key that types labels.
        let saved = [(LabelsKey::Close, [Some(Keystroke::Char('a')), None])];
        assert_eq!(Keymap::new(&saved).label(LabelsKey::Close), "");

        // The same key in both slots.
        let x = Some(Keystroke::Char('x'));
        let saved = [(PlayingKey::Solve, [x, x])];
        assert_eq!(Keymap::new(&saved).slots(PlayingKey::Solve), [x, None]);
    }

    #[test]
    fn list_moves_repeat_but_digits_dont() {
        assert!(ChoosingKey::Down.repeats());
        assert!(!ChoosingKey::Digit(1).repeats());
        assert!(!PlayingKey::Move(Direction::Up).repeats());
    }

    #[test]
    fn key_settings_round_trip() {
        let mut settings = KeySettings::default();
        settings.apply(&VIM, 0);
        settings.replaying = vec![(
            ReplayingKey::Pause,
            [Some(Keystroke::Code(KeyCode::KeyP)), None],
        )];
        let text = ron::to_string(&settings).unwrap();
        assert_eq!(ron::from_str::<KeySettings>(&text).unwrap(), settings);
    }

    #[test]
    fn hints_show_the_bound_keys() {
        let hints = standard::<ReplayingKey>().hints();
        assert_eq!(hints[0], ("Esc".to_string(), "stop"));
        assert_eq!(hints[3], ("+/-".to_string(), "speed"));
        assert_eq!(hints[4], ("W".to_string(), "pushes only"));
    }

    #[test]
    fn nudges_show_as_one_keycap() {
        let hints = standard::<PickedKey>().hints();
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
        let hints = standard::<ChoosingKey>().hints();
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
        let keys: Vec<String> = standard::<PlayingKey>()
            .hints()
            .into_iter()
            .map(|(keys, _)| keys)
            .collect();
        assert_eq!(keys, ["Z", "S", "E", "U", "R", "F", "N/M", "P", "G"]);
    }

    #[test]
    fn layers_are_numbered_from_one() {
        let keymap = standard::<OverlayKey>();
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
