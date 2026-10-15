//! Which key does what: for every context the game can be in, a typed set of
//! actions and the keys bound to them.
//!
//! Bindings live in a `Keymap` resource built from a `Preset`, so they can
//! change at run time; hint labels are made from whatever keys are bound.

use crate::input::typed;
use bevy::ecs::system::SystemParam;
use bevy::input::keyboard::Key;
use bevy::prelude::*;

pub struct KeymapPlugin;

impl Plugin for KeymapPlugin {
    fn build(&self, app: &mut App) {
        let preset = Preset::default();
        app.insert_resource(Keymap::<SolvingKey>::new(preset))
            .insert_resource(Keymap::<ReplayingKey>::new(preset));
    }
}

/// A key as the player presses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keystroke {
    /// The key that types this character on the current layout, in either
    /// case, see `typed`.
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

/// A key bound to an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding<A> {
    pub key: Keystroke,
    pub action: A,
}

/// Shorthand for the binding tables.
const fn bind<A>(key: Keystroke, action: A) -> Binding<A> {
    Binding { key, action }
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
        A::ROWS
            .iter()
            .filter_map(|row| {
                let mut labels: Vec<String> = Vec::new();
                for binding in &self.bindings {
                    let label = binding.key.label();
                    if row.actions.contains(&binding.action) && !labels.contains(&label) {
                        labels.push(label);
                    }
                }
                (!labels.is_empty()).then(|| (join_labels(&labels), row.text))
            })
            .collect()
    }
}

/// Labels joined by `/`, with a run of three or more digits as a range,
/// e.g. `0-9`.
fn join_labels(labels: &[String]) -> String {
    let digits: Option<Vec<u32>> = labels
        .iter()
        .map(|label| match label.as_bytes() {
            [d] => (*d as char).to_digit(10),
            _ => None,
        })
        .collect();
    if let Some(digits) = digits
        && digits.len() >= 3
        && digits.windows(2).all(|pair| pair[1] == pair[0] + 1)
    {
        return format!("{}-{}", digits[0], digits[digits.len() - 1]);
    }
    labels.join("/")
}

/// The actions of context `A` whose keys were just pressed.
#[derive(SystemParam)]
pub struct Keys<'w, A: Actions> {
    typed: Res<'w, ButtonInput<Key>>,
    codes: Res<'w, ButtonInput<KeyCode>>,
    keymap: Res<'w, Keymap<A>>,
}

impl<A: Actions> Keys<'_, A> {
    /// Whether a key bound to `action` was just pressed.
    pub fn just(&self, action: A) -> bool {
        self.keymap
            .bindings
            .iter()
            .any(|binding| binding.action == action && self.pressed(binding.key))
    }

    fn pressed(&self, key: Keystroke) -> bool {
        match key {
            Keystroke::Char(c) => typed(&self.typed, c),
            Keystroke::Code(code) => self.codes.just_pressed(code),
        }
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
    use super::{Actions, Keymap, Preset, ReplayingKey, SolvingKey, join_labels};

    /// No key does two things in one context.
    fn assert_no_key_twice<A: Actions + std::fmt::Debug>() {
        for preset in [Preset::Standard] {
            let bindings = A::bindings(preset);
            for (i, a) in bindings.iter().enumerate() {
                for b in &bindings[i + 1..] {
                    assert!(a.key != b.key, "{:?} is bound twice in {preset:?}", a.key);
                }
            }
        }
    }

    #[test]
    fn no_key_is_bound_twice() {
        assert_no_key_twice::<SolvingKey>();
        assert_no_key_twice::<ReplayingKey>();
    }

    #[test]
    fn hints_show_the_bound_keys() {
        let hints = Keymap::<ReplayingKey>::new(Preset::Standard).hints();
        assert_eq!(hints[0], ("Esc".to_string(), "stop"));
        assert_eq!(hints[3], ("+/-".to_string(), "speed"));
        assert_eq!(hints[4], ("W".to_string(), "pushes only"));
    }

    #[test]
    fn digit_runs_are_ranges() {
        let labels = |all: &[&str]| all.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(join_labels(&labels(&["0", "1", "2", "3"])), "0-3");
        assert_eq!(join_labels(&labels(&["1", "2"])), "1/2");
        assert_eq!(join_labels(&labels(&["N", "M"])), "N/M");
    }
}
