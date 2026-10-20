//! Which key does what: for every context the game can be in, a typed set of
//! actions and the keys bound to them.
//!
//! Every action has two slots for a key, so it can have a main key and a
//! second one, e.g. an arrow and its vim letter. A context's first slots
//! form its first column, the second slots its second; each column takes
//! its keys from one of the context's presets, or none, or the player's own,
//! see `Column`. The slots live in a `Keymap` resource per context, built
//! from `KeySettings`, so they can change at run time; hint labels are made
//! from whatever keys are bound.

use crate::overlay::Layer;
use crate::pick::labels::ALPHABET;
use Keystroke::{Char, Code, Shifted};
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
    world.insert_resource(Keymap::new(&settings.page));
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

/// Where one column of a context's keys comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Column<A> {
    /// The keys of the context's preset of this name. It is looked up when
    /// the keymap is built, so a later change to the preset reaches it.
    Preset(String),
    /// No keys.
    Empty,
    /// Keys the player chose.
    Custom(Vec<(A, Keystroke)>),
}

/// The two columns of a context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Columns<A>(pub [Column<A>; 2]);

impl<A: Actions> Default for Columns<A> {
    fn default() -> Self {
        Self(A::DEFAULTS.map(|name| match name {
            Some(name) => Column::Preset(name.to_string()),
            None => Column::Empty,
        }))
    }
}

/// Editing a context's keys, as the settings page does. A change that
/// would break something is refused with the reason, for the page to show;
/// one that moved another key says so. Every column a change touches
/// becomes `Column::Custom`, except one a preset was just chosen for.
impl<A: Actions> Columns<A> {
    /// Puts `key` into `slot` of `action`, or clears it for `None`. If
    /// another action has the key, the two swap: it gets the key `action`
    /// had there.
    pub fn set_key(
        &mut self,
        action: A,
        slot: usize,
        key: Option<Keystroke>,
    ) -> Result<Option<String>, String> {
        if A::FIXED.is_some() && slot == 0 {
            return Err("Key 1 of the page is fixed.".into());
        }
        let mut keymap = Keymap::new(self);
        let old = keymap.slots(action)[slot];
        let mut touched = vec![slot];
        let mut note = None;
        if let Some(key) = key {
            if !A::allows(key) {
                return Err(format!("{} types labels here.", key.label()));
            }
            if let Some(fixed) = A::FIXED
                && fixed.keys.iter().any(|&(_, fixed)| fixed == key)
            {
                return Err(format!("{} is a fixed key of the page.", key.label()));
            }
            if let Some((other, other_slot)) = keymap.holder(key, action, slot) {
                keymap.set(other, other_slot, old);
                touched.push(other_slot);
                note = Some(match old {
                    _ if other == action => {
                        format!("{} moved here from key {}.", key.label(), other_slot + 1)
                    }
                    Some(old) => format!(
                        "{} was {}'s key, so {} now has {}.",
                        key.label(),
                        other.name(),
                        other.name(),
                        old.label()
                    ),
                    None => format!("{} was {}'s key.", key.label(), other.name()),
                });
            }
        }
        keymap.set(action, slot, key);
        if let Some(way_out) = keymap.way_out_without_key() {
            return Err(format!("{way_out} is the way out here, so it keeps a key."));
        }
        for slot in touched {
            self.0[slot] = Column::Custom(keymap.column(slot));
        }
        Ok(note)
    }

    /// What `slot` can take next, `step` places on from what it has: the
    /// context's presets but the one of the other column, then `None`. A
    /// custom column starts over from the first preset.
    pub fn next_choice(&self, slot: usize, step: isize) -> Column<A> {
        let other = match &self.0[1 - slot] {
            Column::Preset(name) => Some(name.as_str()),
            _ => None,
        };
        let mut choices: Vec<Column<A>> = A::PRESETS
            .iter()
            .filter(|preset| Some(preset.name) != other)
            .map(|preset| Column::Preset(preset.name.into()))
            .collect();
        choices.push(Column::Empty);
        match choices.iter().position(|choice| *choice == self.0[slot]) {
            Some(index) => {
                let index = (index as isize + step).rem_euclid(choices.len() as isize);
                choices[index as usize].clone()
            }
            None => choices[0].clone(),
        }
    }

    /// Gives `slot` the keys of `choice`, a preset or none. The other column
    /// loses the keys that would clash with them; a fixed one keeps its
    /// keys, and the chosen column drops those instead.
    pub fn choose(&mut self, slot: usize, choice: Column<A>) -> Result<Option<String>, String> {
        if A::FIXED.is_some() && slot == 0 {
            return Err("Key 1 of the page is fixed.".into());
        }
        let other = 1 - slot;
        let current = Keymap::new(self);
        let mut next = self.clone();
        next.0[slot] = choice;
        let chosen = column_keys(&next.0[slot], slot);
        let clashes = |&(action, key): &(A, Keystroke)| {
            chosen
                .iter()
                .any(|&(by, new)| new == key && (by == action || !by.apart(action)))
        };
        let mut note = None;
        let lost: Vec<String> = current
            .column(other)
            .iter()
            .filter(|binding| clashes(binding))
            .map(|&(_, key)| key.label())
            .collect();
        if !lost.is_empty() && !(A::FIXED.is_some() && other == 0) {
            let kept = current
                .column(other)
                .into_iter()
                .filter(|b| !clashes(b))
                .collect();
            next.0[other] = Column::Custom(kept);
            note = Some(format!("Key {} gave up {}.", other + 1, lost.join(", ")));
        }
        if let Some(way_out) = Keymap::new_unchecked(&next).way_out_without_key() {
            return Err(format!("{way_out} is the way out here, so it keeps a key."));
        }
        *self = next;
        Ok(note)
    }
}

/// The keys of every context, kept between runs, see `settings`.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeySettings {
    pub playing: Columns<PlayingKey>,
    pub overlay: Columns<OverlayKey>,
    pub picked: Columns<PickedKey>,
    pub labels: Columns<LabelsKey>,
    pub solving: Columns<SolvingKey>,
    pub replaying: Columns<ReplayingKey>,
    pub choosing: Columns<ChoosingKey>,
    pub page: Columns<SettingsKey>,
}

/// Keys for some of a context's actions, to fill one column with.
#[derive(Debug)]
pub struct Preset<A: 'static> {
    pub name: &'static str,
    pub keys: &'static [(A, Keystroke)],
}

/// A key as the player presses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Keystroke {
    /// The key that types this character on the current layout, in either
    /// case, see `types`.
    Char(char),
    /// A key by its place on the keyboard, for keys that don't type. Enter
    /// is either Enter key, see `is_code`.
    Code(KeyCode),
    /// The same with Shift held, e.g. Shift+Tab, see `hit`.
    Shifted(KeyCode),
}

impl Keystroke {
    /// How the key is written on a keycap: letters in upper case.
    pub fn label(self) -> String {
        match self {
            Char(c) => c.to_uppercase().collect(),
            Code(code) => match code {
                KeyCode::Escape => "Esc".into(),
                KeyCode::Enter | KeyCode::NumpadEnter => "Enter".into(),
                KeyCode::Backspace => "Bksp".into(),
                KeyCode::Delete => "Del".into(),
                KeyCode::PageUp => "PgUp".into(),
                KeyCode::PageDown => "PgDn".into(),
                KeyCode::ArrowUp => "↑".into(),
                KeyCode::ArrowDown => "↓".into(),
                KeyCode::ArrowLeft => "←".into(),
                KeyCode::ArrowRight => "→".into(),
                other => format!("{other:?}"),
            },
            Self::Shifted(code) => format!("⇧{}", Self::Code(code).label()),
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

/// Whether the physical key `pressed` counts as `code`: the keypad's Enter
/// counts as Enter, as letters count in either case.
fn is_code(code: KeyCode, pressed: KeyCode) -> bool {
    pressed == code || (code == KeyCode::Enter && pressed == KeyCode::NumpadEnter)
}

/// Whether `key` is struck, given what was `typed`, which physical keys
/// were `pressed`, and whether Shift is held. While Shift is held, a plain
/// key doesn't count if its shifted one is bound too (`has_shifted`), so
/// Tab and Shift+Tab can do different things.
fn hit(
    key: Keystroke,
    shift: bool,
    has_shifted: impl Fn(KeyCode) -> bool,
    typed: impl Fn(char) -> bool,
    pressed: impl Fn(KeyCode) -> bool,
) -> bool {
    match key {
        Char(c) => typed(c),
        Code(code) => pressed(code) && !(shift && has_shifted(code)),
        Shifted(code) => shift && pressed(code),
    }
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

    /// The presets a column can take, in the order the settings page cycles
    /// through them.
    const PRESETS: &'static [Preset<Self>];

    /// The presets of the two columns before the player changes them, by
    /// name; `None` for an empty column.
    const DEFAULTS: [Option<&'static str>; 2];

    /// Keys the first column always has, whatever was saved, so the context
    /// can't lock the player out; only the settings page's own have them.
    const FIXED: Option<&'static Preset<Self>> = None;

    /// Groups of actions of which at least one keeps a key: the ways out of
    /// the context.
    const REQUIRED: &'static [&'static [Self]] = &[];

    /// What the action does, as the settings page names it.
    fn name(self) -> String;

    /// Whether the settings page lists the action, to rebind it.
    fn listed(self) -> bool {
        true
    }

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

/// The context's type name for messages, e.g. `PlayingKey`.
fn context<A>() -> &'static str {
    let name = std::any::type_name::<A>();
    name.rsplit("::").next().unwrap_or(name)
}

/// The keys bound to the actions `A`: two slots for each of `A::ALL`.
#[derive(Resource, Debug, Clone)]
pub struct Keymap<A: Actions> {
    slots: Vec<(A, Slots)>,
}

impl<A: Actions> Keymap<A> {
    /// The keys of `columns`, the first column taking `A::FIXED` if there is
    /// one. Keys that don't fit, as hand-edited settings may hold, are
    /// dropped, and a way out that ends up without a key gets its default
    /// key back, both with a warning.
    pub fn new(columns: &Columns<A>) -> Self {
        let mut keymap = Self::new_unchecked(columns);
        keymap.drop_misfits();
        keymap.restore_ways_out();
        keymap
    }

    /// Clears keys that can't be bound here or that are bound already: by
    /// another action, unless the two are `apart`, or by the action's other
    /// slot. First slots go first, so they win.
    fn drop_misfits(&mut self) {
        let mut taken: Vec<Binding<A>> = Vec::new();
        for slot in 0..2 {
            for (action, slots) in &mut self.slots {
                let Some(key) = slots[slot] else {
                    continue;
                };
                let clash = taken
                    .iter()
                    .find(|b| b.key == key && (b.action == *action || !b.action.apart(*action)));
                let reason = if !A::allows(key) {
                    format!("{} can't be bound here", key.label())
                } else if let Some(clash) = clash {
                    format!("{} is bound to {}", key.label(), clash.action.name())
                } else {
                    taken.push(Binding {
                        key,
                        action: *action,
                    });
                    continue;
                };
                warn!(
                    "Dropping a key of {} in {}: {reason}",
                    action.name(),
                    context::<A>()
                );
                slots[slot] = None;
            }
        }
    }

    /// Gives every group of `A::REQUIRED` without any key the default keys
    /// of its actions, where they are free.
    fn restore_ways_out(&mut self) {
        let defaults = Self::new_unchecked(&Columns::default());
        for &group in A::REQUIRED {
            if group.iter().any(|&action| self.slots(action) != [None; 2]) {
                continue;
            }
            for &action in group {
                for (slot, key) in defaults.slots(action).into_iter().enumerate() {
                    let Some(key) = key else {
                        continue;
                    };
                    if self.is_free(key, action) {
                        warn!(
                            "{} in {} needs a key; it gets {} back",
                            action.name(),
                            context::<A>(),
                            key.label()
                        );
                        self.set(action, slot, Some(key));
                    }
                }
            }
        }
    }

    /// The keys of `columns` as they are.
    fn new_unchecked(columns: &Columns<A>) -> Self {
        let mut keymap = Self {
            slots: A::ALL.iter().map(|&action| (action, [None; 2])).collect(),
        };
        for (slot, column) in columns.0.iter().enumerate() {
            let keys = match A::FIXED {
                Some(fixed) if slot == 0 => fixed.keys.to_vec(),
                _ => column_keys(column, slot),
            };
            for (action, key) in keys {
                keymap.set(action, slot, Some(key));
            }
        }
        keymap
    }

    /// Whether `key` could go to `action` without clashing with another
    /// action's.
    fn is_free(&self, key: Keystroke, action: A) -> bool {
        self.bindings()
            .all(|b| b.key != key || (b.action != action && b.action.apart(action)))
    }

    /// The action and slot other than `action`'s `slot` that has `key` in a
    /// way that clashes: the action's other slot, or another action that
    /// isn't `apart` from it.
    pub fn holder(&self, key: Keystroke, action: A, slot: usize) -> Option<(A, usize)> {
        self.slots.iter().find_map(|&(other, keys)| {
            (0..2).find_map(|other_slot| {
                let elsewhere = other != action || other_slot != slot;
                let clashes = other == action || !other.apart(action);
                (keys[other_slot] == Some(key) && elsewhere && clashes)
                    .then_some((other, other_slot))
            })
        })
    }

    /// The keys of column `slot`, in the order of `A::ALL`.
    fn column(&self, slot: usize) -> Vec<(A, Keystroke)> {
        self.slots
            .iter()
            .filter_map(|&(action, keys)| Some((action, keys[slot]?)))
            .collect()
    }

    /// A way out, see `A::REQUIRED`, that has no key, by name: e.g. "Back or
    /// Close".
    fn way_out_without_key(&self) -> Option<String> {
        A::REQUIRED
            .iter()
            .find(|group| group.iter().all(|&action| self.slots(action) == [None; 2]))
            .map(|group| {
                group
                    .iter()
                    .map(|action| action.name())
                    .collect::<Vec<_>>()
                    .join(" or ")
            })
    }

    fn set(&mut self, action: A, slot: usize, key: Option<Keystroke>) {
        if let Some((_, slots)) = self.slots.iter_mut().find(|(a, _)| *a == action) {
            slots[slot] = key;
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

/// The keys `column` puts into slot `slot`. A preset the context doesn't
/// have, e.g. one renamed since the settings were saved, falls back to the
/// slot's default with a warning.
fn column_keys<A: Actions>(column: &Column<A>, slot: usize) -> Vec<(A, Keystroke)> {
    let preset = |name: &str| A::PRESETS.iter().find(|preset| preset.name == name);
    match column {
        Column::Empty => Vec::new(),
        Column::Custom(keys) => keys.clone(),
        Column::Preset(name) => match preset(name) {
            Some(preset) => preset.keys.to_vec(),
            None => {
                warn!(
                    "{} has no preset {name:?}; using the default",
                    context::<A>()
                );
                A::DEFAULTS[slot]
                    .and_then(preset)
                    .map_or_else(Vec::new, |preset| preset.keys.to_vec())
            }
        },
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
        let events: Vec<KeyboardInput> = self.events.read().cloned().collect();
        let mut actions = Vec::new();
        for event in events {
            if event.state != ButtonState::Pressed {
                continue;
            }
            for binding in self.keymap.bindings() {
                let matches = self.hit(
                    binding.key,
                    |c| types(&event.logical_key, c),
                    |code| is_code(code, event.key_code),
                );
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
        self.hit(
            key,
            |c| self.typed.get_just_pressed().any(|key| types(key, c)),
            |code| {
                self.codes
                    .get_just_pressed()
                    .any(|&pressed| is_code(code, pressed))
            },
        )
    }

    /// `hit` with this context's keys and the Shift keys' state.
    fn hit(
        &self,
        key: Keystroke,
        typed: impl Fn(char) -> bool,
        pressed: impl Fn(KeyCode) -> bool,
    ) -> bool {
        let shift = self
            .codes
            .any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        let has_shifted = |code| self.keymap.bindings().any(|b| b.key == Shifted(code));
        hit(key, shift, has_shifted, typed, pressed)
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

    // Moves and `PushesOnly` aren't shown: the bar has room for ten.
    const ROWS: &'static [Row<Self>] = &[
        Row {
            text: "solve",
            actions: &[Self::Solve],
        },
        // One row for both, which leaves room for the settings key, see
        // `update_key_hints`.
        Row {
            text: "solver",
            actions: &[Self::NextSolver, Self::NextHeuristic],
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
    const PRESETS: &'static [Preset<Self>] = &[
        Preset {
            name: "standard",
            keys: &[
                (Self::Solve, Char('z')),
                (Self::NextSolver, Char('s')),
                (Self::NextHeuristic, Char('e')),
                (Self::Undo, Char('u')),
                (Self::Reset, Char('r')),
                (Self::Push, Char('f')),
                (Self::NextLevel, Char('n')),
                (Self::PrevLevel, Char('m')),
                (Self::Packs, Char('p')),
                (Self::Levels, Char('g')),
                (Self::PushesOnly, Char('w')),
                (Self::Move(Direction::Up), Code(KeyCode::ArrowUp)),
                (Self::Move(Direction::Down), Code(KeyCode::ArrowDown)),
                (Self::Move(Direction::Left), Code(KeyCode::ArrowLeft)),
                (Self::Move(Direction::Right), Code(KeyCode::ArrowRight)),
            ],
        },
        Preset {
            name: "vim",
            keys: &[
                (Self::Move(Direction::Up), Char('k')),
                (Self::Move(Direction::Down), Char('j')),
                (Self::Move(Direction::Left), Char('h')),
                (Self::Move(Direction::Right), Char('l')),
            ],
        },
    ];

    const DEFAULTS: [Option<&'static str>; 2] = [Some("standard"), Some("vim")];

    fn name(self) -> String {
        match self {
            Self::Solve => "Solve".into(),
            Self::NextSolver => "Next solver".into(),
            Self::NextHeuristic => "Next heuristic".into(),
            Self::Undo => "Undo".into(),
            Self::Reset => "Reset level".into(),
            Self::Push => "Push by label".into(),
            Self::NextLevel => "Next level".into(),
            Self::PrevLevel => "Previous level".into(),
            Self::Packs => "Packs".into(),
            Self::Levels => "Levels".into(),
            Self::PushesOnly => "Pushes only in replays".into(),
            Self::Move(direction) => format!("Move {}", direction_name(direction)),
        }
    }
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

    const ROWS: &'static [Row<Self>] = &[Row {
        text: "analysis",
        actions: &[Self::Panel],
    }];
    const PRESETS: &'static [Preset<Self>] = &[Preset {
        name: "standard",
        // A layer's number is its place in the panel, from 1.
        keys: &[
            (Self::Panel, Code(KeyCode::Tab)),
            (Self::Layer(Layer::ALL[0]), Char('1')),
            (Self::Layer(Layer::ALL[1]), Char('2')),
            (Self::Layer(Layer::ALL[2]), Char('3')),
            (Self::Layer(Layer::ALL[3]), Char('4')),
            (Self::Layer(Layer::ALL[4]), Char('5')),
        ],
    }];

    const DEFAULTS: [Option<&'static str>; 2] = [Some("standard"), None];

    fn name(self) -> String {
        match self {
            Self::Panel => "Open or close the panel".into(),
            Self::Layer(layer) => layer.label().into(),
        }
    }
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
    const PRESETS: &'static [Preset<Self>] = &[
        Preset {
            name: "standard",
            keys: &[
                (Self::Nudge(Direction::Left), Code(KeyCode::ArrowLeft)),
                (Self::Nudge(Direction::Down), Code(KeyCode::ArrowDown)),
                (Self::Nudge(Direction::Up), Code(KeyCode::ArrowUp)),
                (Self::Nudge(Direction::Right), Code(KeyCode::ArrowRight)),
                (Self::Drop, Code(KeyCode::Escape)),
            ],
        },
        Preset {
            name: "vim",
            keys: &[
                (Self::Nudge(Direction::Left), Char('h')),
                (Self::Nudge(Direction::Down), Char('j')),
                (Self::Nudge(Direction::Up), Char('k')),
                (Self::Nudge(Direction::Right), Char('l')),
            ],
        },
    ];

    const DEFAULTS: [Option<&'static str>; 2] = [Some("standard"), Some("vim")];

    fn name(self) -> String {
        match self {
            Self::Nudge(direction) => format!("Nudge {}", direction_name(direction)),
            Self::Drop => "Put the box down".into(),
        }
    }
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
    const PRESETS: &'static [Preset<Self>] = &[Preset {
        name: "standard",
        keys: &[
            (Self::Back, Code(KeyCode::Escape)),
            (Self::Close, Char('f')),
            (Self::Erase, Code(KeyCode::Backspace)),
            (Self::Nudge(Direction::Left), Code(KeyCode::ArrowLeft)),
            (Self::Nudge(Direction::Down), Code(KeyCode::ArrowDown)),
            (Self::Nudge(Direction::Up), Code(KeyCode::ArrowUp)),
            (Self::Nudge(Direction::Right), Code(KeyCode::ArrowRight)),
        ],
    }];
    const DEFAULTS: [Option<&'static str>; 2] = [Some("standard"), None];

    const REQUIRED: &'static [&'static [Self]] = &[&[Self::Back, Self::Close]];

    fn name(self) -> String {
        match self {
            Self::Back => "Back".into(),
            Self::Close => "Close".into(),
            Self::Erase => "Erase a letter".into(),
            Self::Nudge(direction) => format!("Nudge {}", direction_name(direction)),
        }
    }

    /// Letters that type labels can't do anything else.
    fn allows(key: Keystroke) -> bool {
        !matches!(key, Char(c) if ALPHABET.contains(&c.to_ascii_lowercase()))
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
        Self::Open,
        Self::Play,
        Self::Erase,
        Self::Close,
        Self::Packs,
        Self::Levels,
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
    ];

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
    const PRESETS: &'static [Preset<Self>] = &[
        Preset {
            name: "standard",
            keys: &[
                (Self::Up, Code(KeyCode::ArrowUp)),
                (Self::Down, Code(KeyCode::ArrowDown)),
                (Self::PageUp, Code(KeyCode::PageUp)),
                (Self::PageDown, Code(KeyCode::PageDown)),
                (Self::First, Code(KeyCode::Home)),
                (Self::Last, Code(KeyCode::End)),
                (Self::Digit(0), Char('0')),
                (Self::Digit(1), Char('1')),
                (Self::Digit(2), Char('2')),
                (Self::Digit(3), Char('3')),
                (Self::Digit(4), Char('4')),
                (Self::Digit(5), Char('5')),
                (Self::Digit(6), Char('6')),
                (Self::Digit(7), Char('7')),
                (Self::Digit(8), Char('8')),
                (Self::Digit(9), Char('9')),
                (Self::Open, Code(KeyCode::Enter)),
                (Self::Play, Code(KeyCode::Enter)),
                (Self::Erase, Code(KeyCode::Backspace)),
                (Self::Close, Code(KeyCode::Escape)),
                (Self::Packs, Char('p')),
                (Self::Levels, Char('g')),
            ],
        },
        Preset {
            name: "vim",
            keys: &[(Self::Up, Char('k')), (Self::Down, Char('j'))],
        },
    ];
    const DEFAULTS: [Option<&'static str>; 2] = [Some("standard"), Some("vim")];

    const REQUIRED: &'static [&'static [Self]] = &[&[Self::Close]];

    fn name(self) -> String {
        match self {
            Self::Up => "Up".into(),
            Self::Down => "Down".into(),
            Self::PageUp => "Page up".into(),
            Self::PageDown => "Page down".into(),
            Self::First => "First".into(),
            Self::Last => "Last".into(),
            Self::Digit(digit) => format!("Digit {digit}"),
            Self::Open => "Open pack".into(),
            Self::Play => "Play level".into(),
            Self::Erase => "Erase a digit".into(),
            Self::Close => "Close".into(),
            Self::Packs => "Packs".into(),
            Self::Levels => "Levels".into(),
        }
    }

    /// The digits go to a number in the list; there's no other use for
    /// them, so they aren't rebound.
    fn listed(self) -> bool {
        !matches!(self, Self::Digit(_))
    }

    /// Moving through the list; held digits don't repeat, as "1111" by
    /// accident is no help.
    fn repeats(self) -> bool {
        matches!(
            self,
            Self::Up | Self::Down | Self::PageUp | Self::PageDown | Self::First | Self::Last
        )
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SolvingKey {
    Cancel,
}

impl Actions for SolvingKey {
    const ALL: &'static [Self] = &[Self::Cancel];

    const ROWS: &'static [Row<Self>] = &[Row {
        text: "cancel",
        actions: &[Self::Cancel],
    }];
    const PRESETS: &'static [Preset<Self>] = &[
        Preset {
            name: "standard",
            keys: &[(Self::Cancel, Code(KeyCode::Escape))],
        },
        Preset {
            name: "solve key",
            keys: &[(Self::Cancel, Char('z'))],
        },
    ];
    const DEFAULTS: [Option<&'static str>; 2] = [Some("standard"), Some("solve key")];

    const REQUIRED: &'static [&'static [Self]] = &[&[Self::Cancel]];

    fn name(self) -> String {
        match self {
            Self::Cancel => "Cancel search".into(),
        }
    }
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
    const PRESETS: &'static [Preset<Self>] = &[Preset {
        name: "standard",
        keys: &[
            (Self::Stop, Code(KeyCode::Escape)),
            (Self::Finish, Char('f')),
            (Self::Pause, Code(KeyCode::Space)),
            (Self::Faster, Char('+')),
            (Self::Slower, Char('-')),
            (Self::PushesOnly, Char('w')),
        ],
    }];
    const DEFAULTS: [Option<&'static str>; 2] = [Some("standard"), None];

    const REQUIRED: &'static [&'static [Self]] = &[&[Self::Stop]];

    fn name(self) -> String {
        match self {
            Self::Stop => "Stop".into(),
            Self::Finish => "Finish".into(),
            Self::Pause => "Pause".into(),
            Self::Faster => "Faster".into(),
            Self::Slower => "Slower".into(),
            Self::PushesOnly => "Pushes only".into(),
        }
    }
}

/// On the settings page. Its first column is fixed, so the page always
/// works; the second can be the player's own, e.g. vim keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingsKey {
    Up,
    Down,
    /// The first key column, or the value before.
    Left,
    /// The second key column, or the value after.
    Right,
    NextSection,
    PreviousSection,
    /// Wait for a key to bind, or take the next preset or value.
    Change,
    /// Clear the key under the cursor.
    Clear,
    Close,
}

impl Actions for SettingsKey {
    const ALL: &'static [Self] = &[
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::NextSection,
        Self::PreviousSection,
        Self::Change,
        Self::Clear,
        Self::Close,
    ];

    const ROWS: &'static [Row<Self>] = &[
        Row {
            text: "move",
            actions: &[Self::Up, Self::Down, Self::Left, Self::Right],
        },
        Row {
            text: "section",
            actions: &[Self::NextSection, Self::PreviousSection],
        },
        Row {
            text: "change",
            actions: &[Self::Change],
        },
        Row {
            text: "clear",
            actions: &[Self::Clear],
        },
        Row {
            text: "close",
            actions: &[Self::Close],
        },
    ];

    const PRESETS: &'static [Preset<Self>] = &[Preset {
        name: "vim",
        keys: &[
            (Self::Up, Char('k')),
            (Self::Down, Char('j')),
            (Self::Left, Char('h')),
            (Self::Right, Char('l')),
        ],
    }];
    const DEFAULTS: [Option<&'static str>; 2] = [None, Some("vim")];
    const FIXED: Option<&'static Preset<Self>> = Some(&Preset {
        name: "fixed",
        keys: &[
            (Self::Up, Code(KeyCode::ArrowUp)),
            (Self::Down, Code(KeyCode::ArrowDown)),
            (Self::Left, Code(KeyCode::ArrowLeft)),
            (Self::Right, Code(KeyCode::ArrowRight)),
            (Self::NextSection, Code(KeyCode::Tab)),
            (Self::PreviousSection, Shifted(KeyCode::Tab)),
            (Self::Change, Code(KeyCode::Enter)),
            (Self::Clear, Code(KeyCode::Delete)),
            (Self::Close, Code(KeyCode::Escape)),
        ],
    });

    fn name(self) -> String {
        match self {
            Self::Up => "Up".into(),
            Self::Down => "Down".into(),
            Self::Left => "Left".into(),
            Self::Right => "Right".into(),
            Self::NextSection => "Next section".into(),
            Self::PreviousSection => "Previous section".into(),
            Self::Change => "Change".into(),
            Self::Clear => "Clear a key".into(),
            Self::Close => "Close".into(),
        }
    }

    /// Moving through the page.
    fn repeats(self) -> bool {
        matches!(self, Self::Up | Self::Down | Self::Left | Self::Right)
    }
}

/// A direction as action names use it, e.g. "Move up".
fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Up => "up",
        Direction::Down => "down",
        Direction::Left => "left",
        Direction::Right => "right",
    }
}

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
    use super::Keystroke::{Char, Code, Shifted};
    use super::{
        Actions, ChoosingKey, Column, Columns, KeySettings, Keymap, Keystroke, LabelsKey,
        OverlayKey, PickedKey, PlayingKey, ReplayingKey, SettingsKey, SolvingKey, hit, is_code,
        join_labels, types,
    };
    use crate::overlay::Layer;
    use bevy::input::keyboard::Key;
    use bevy::prelude::KeyCode;
    use bevyban_core::Direction;

    fn standard<A: Actions>() -> Keymap<A> {
        Keymap::new(&Columns::default())
    }

    /// The defaults give every action a key and no key twice, presets only
    /// have keys the context allows, and every action has its own name.
    fn assert_fits<A: Actions>() {
        let defaults = Keymap::<A>::new_unchecked(&Columns::default());
        for &action in A::ALL {
            assert_ne!(defaults.slots(action), [None; 2], "{action:?} has no key");
        }
        let bindings: Vec<_> = defaults.bindings().collect();
        for (i, a) in bindings.iter().enumerate() {
            for b in &bindings[i + 1..] {
                assert!(
                    a.key != b.key || (a.action != b.action && a.action.apart(b.action)),
                    "{:?} is bound twice",
                    a.key
                );
            }
        }
        for preset in A::PRESETS.iter().chain(A::FIXED) {
            for &(action, key) in preset.keys {
                assert!(
                    A::allows(key),
                    "{} binds {key:?} to {action:?}",
                    preset.name
                );
            }
        }
        for name in A::DEFAULTS.into_iter().flatten() {
            assert!(
                A::PRESETS.iter().any(|p| p.name == name),
                "no preset {name}"
            );
        }
        for (i, a) in A::ALL.iter().enumerate() {
            assert!(!a.name().is_empty());
            assert!(
                A::ALL[i + 1..].iter().all(|b| b.name() != a.name()),
                "{a:?}"
            );
        }
    }

    #[test]
    fn defaults_and_presets_fit_every_context() {
        assert_fits::<PlayingKey>();
        assert_fits::<OverlayKey>();
        assert_fits::<PickedKey>();
        assert_fits::<LabelsKey>();
        assert_fits::<SolvingKey>();
        assert_fits::<ReplayingKey>();
        assert_fits::<ChoosingKey>();
        assert_fits::<SettingsKey>();
    }

    #[test]
    fn defaults_are_the_familiar_keys() {
        let up = PlayingKey::Move(Direction::Up);
        assert_eq!(standard::<PlayingKey>().label(up), "↑/K");
        assert_eq!(standard::<SolvingKey>().label(SolvingKey::Cancel), "Esc/Z");
        assert_eq!(standard::<SettingsKey>().label(SettingsKey::Down), "↓/J");
    }

    #[test]
    fn a_column_takes_a_preset_none_or_custom_keys() {
        let up = PlayingKey::Move(Direction::Up);
        let x = Keystroke::Char('x');
        let columns = Columns([
            Column::Custom(vec![(PlayingKey::Solve, x)]),
            Column::Preset("standard".into()),
        ]);
        let keymap = Keymap::new(&columns);
        assert_eq!(
            keymap.slots(PlayingKey::Solve),
            [Some(x), Some(Keystroke::Char('z'))]
        );
        assert_eq!(keymap.label(up), "↑");

        let keymap = Keymap::new(&Columns([Column::Preset("vim".into()), Column::Empty]));
        assert_eq!(keymap.label(up), "K");
        assert_eq!(keymap.label(PlayingKey::Undo), "");
    }

    #[test]
    fn an_unknown_preset_falls_back_to_the_default() {
        let columns = Columns([Column::Preset("gone".into()), Column::Empty]);
        assert_eq!(Keymap::new(&columns).label(PlayingKey::Undo), "U");
    }

    #[test]
    fn the_fixed_column_ignores_what_was_saved() {
        let saved = Columns([Column::Empty, Column::Empty]);
        assert_eq!(Keymap::new(&saved).label(SettingsKey::Change), "Enter");

        // A second key can't take a fixed one.
        let enter = Keystroke::Code(KeyCode::Enter);
        let saved = Columns([
            Column::Empty,
            Column::Custom(vec![(SettingsKey::Clear, enter)]),
        ]);
        let keymap = Keymap::new(&saved);
        assert_eq!(
            keymap.slots(SettingsKey::Clear),
            [Some(Keystroke::Code(KeyCode::Delete)), None]
        );
    }

    #[test]
    fn keys_that_dont_fit_are_dropped() {
        // A key that types labels.
        let a = Keystroke::Char('a');
        let saved = Columns([
            Column::Preset("standard".into()),
            Column::Custom(vec![(LabelsKey::Erase, a)]),
        ]);
        assert_eq!(Keymap::new(&saved).label(LabelsKey::Erase), "Bksp");

        // Undo's key in the second column.
        let u = Keystroke::Char('u');
        let saved = Columns([
            Column::Preset("standard".into()),
            Column::Custom(vec![(PlayingKey::Solve, u)]),
        ]);
        let keymap = Keymap::new(&saved);
        assert_eq!(keymap.label(PlayingKey::Solve), "Z");
        assert_eq!(keymap.label(PlayingKey::Undo), "U");
    }

    #[test]
    fn a_way_out_without_a_key_gets_it_back() {
        let saved = Columns([Column::Empty, Column::Empty]);
        let keymap = Keymap::new(&saved);
        assert_eq!(keymap.label(ReplayingKey::Stop), "Esc");
        assert_eq!(keymap.label(ReplayingKey::Pause), "");

        // One of Back and Close is enough.
        let f = Keystroke::Char('f');
        let saved = Columns([Column::Custom(vec![(LabelsKey::Close, f)]), Column::Empty]);
        assert_eq!(Keymap::new(&saved).label(LabelsKey::Back), "");
    }

    #[test]
    fn a_taken_key_swaps() {
        let mut columns = Columns::<PlayingKey>::default();
        let note = columns.set_key(PlayingKey::Solve, 0, Some(Char('u')));
        assert_eq!(
            note,
            Ok(Some("U was Undo's key, so Undo now has Z.".into()))
        );
        let keymap = Keymap::new(&columns);
        assert_eq!(keymap.label(PlayingKey::Solve), "U");
        assert_eq!(keymap.label(PlayingKey::Undo), "Z");
        assert!(matches!(columns.0[0], Column::Custom(_)));
        assert_eq!(columns.0[1], Column::Preset("vim".into()));

        // The action's own other key moves over.
        let up = PlayingKey::Move(Direction::Up);
        let note = columns.set_key(up, 0, Some(Char('k')));
        assert_eq!(note, Ok(Some("K moved here from key 2.".into())));
        assert_eq!(Keymap::new(&columns).label(up), "K/↑");
    }

    #[test]
    fn keys_clear_but_ways_out_keep_one() {
        let mut columns = Columns::<PlayingKey>::default();
        assert_eq!(columns.set_key(PlayingKey::Undo, 0, None), Ok(None));
        assert_eq!(Keymap::new(&columns).label(PlayingKey::Undo), "");

        let mut columns = Columns::<ReplayingKey>::default();
        let refused = columns.set_key(ReplayingKey::Stop, 0, None);
        assert_eq!(
            refused,
            Err("Stop is the way out here, so it keeps a key.".into())
        );
        assert_eq!(columns, Columns::default());
    }

    #[test]
    fn keys_that_cant_be_bound_are_refused() {
        let mut labels = Columns::<LabelsKey>::default();
        assert!(
            labels
                .set_key(LabelsKey::Close, 1, Some(Char('a')))
                .is_err()
        );

        let mut page = Columns::<SettingsKey>::default();
        let enter = Some(Code(KeyCode::Enter));
        let refused = page.set_key(SettingsKey::Clear, 1, enter);
        assert_eq!(refused, Err("Enter is a fixed key of the page.".into()));
        assert!(page.set_key(SettingsKey::Clear, 0, None).is_err());
    }

    #[test]
    fn presets_cycle_without_the_other_columns() {
        let columns = Columns::<PlayingKey>::default();
        // Key 1 has standard, so key 2 only has vim and none.
        assert_eq!(columns.next_choice(1, 1), Column::Empty);
        assert_eq!(columns.next_choice(1, 2), Column::Preset("vim".into()));
        assert_eq!(columns.next_choice(0, 1), Column::Empty);
    }

    #[test]
    fn a_chosen_preset_takes_its_keys_from_the_other_column() {
        let mut columns = Columns::<SolvingKey>::default();
        let note = columns.choose(0, Column::Preset("solve key".into()));
        assert_eq!(note, Ok(Some("Key 2 gave up Z.".into())));
        assert_eq!(Keymap::new(&columns).label(SolvingKey::Cancel), "Z");

        let mut columns = Columns::<ReplayingKey>::default();
        let refused = columns.choose(0, Column::Empty);
        assert!(refused.is_err());
    }

    #[test]
    fn shift_picks_the_shifted_key() {
        let tab = |pressed: KeyCode| move |code| code == pressed;
        let no_char = |_| false;
        let both = |code| code == KeyCode::Tab;
        let neither = |_| false;
        // Tab alone, Shift+Tab with both bound, Shift+Tab with only Tab.
        assert!(hit(
            Code(KeyCode::Tab),
            false,
            both,
            no_char,
            tab(KeyCode::Tab)
        ));
        assert!(!hit(
            Code(KeyCode::Tab),
            true,
            both,
            no_char,
            tab(KeyCode::Tab)
        ));
        assert!(hit(
            Shifted(KeyCode::Tab),
            true,
            both,
            no_char,
            tab(KeyCode::Tab)
        ));
        assert!(!hit(
            Shifted(KeyCode::Tab),
            false,
            both,
            no_char,
            tab(KeyCode::Tab)
        ));
        assert!(hit(
            Code(KeyCode::Tab),
            true,
            neither,
            no_char,
            tab(KeyCode::Tab)
        ));
        assert_eq!(Shifted(KeyCode::Tab).label(), "⇧Tab");
    }

    #[test]
    fn both_enter_keys_are_enter() {
        assert!(is_code(KeyCode::Enter, KeyCode::NumpadEnter));
        assert!(is_code(KeyCode::Enter, KeyCode::Enter));
        assert!(!is_code(KeyCode::NumpadEnter, KeyCode::Enter));
    }

    #[test]
    fn list_moves_repeat_but_digits_dont() {
        assert!(ChoosingKey::Down.repeats());
        assert!(!ChoosingKey::Digit(1).repeats());
        assert!(!PlayingKey::Move(Direction::Up).repeats());
    }

    /// `None` is reserved in RON and would be written as `r#None`.
    #[test]
    fn an_empty_column_reads_well_in_the_file() {
        let text = ron::to_string(&Columns::<OverlayKey>::default()).unwrap();
        assert_eq!(text, r#"((Preset("standard"),Empty))"#);
    }

    #[test]
    fn key_settings_round_trip() {
        let settings = KeySettings {
            playing: Columns([
                Column::Preset("vim".into()),
                Column::Custom(vec![(PlayingKey::Solve, Keystroke::Code(KeyCode::KeyX))]),
            ]),
            ..Default::default()
        };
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
        assert_eq!(keys, ["Z", "S/E", "U", "R", "F", "N/M", "P", "G"]);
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
