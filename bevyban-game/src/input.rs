use bevy::input::ButtonInput;
use bevy::input::keyboard::Key;

/// Whether the key that types `c` on the current keyboard layout was just
/// pressed. Letters match in either case, so Shift and Caps Lock don't
/// matter.
///
/// `KeyCode` is the physical key, named after its place on a US keyboard, so
/// on other layouts it doesn't match the printed key: on a German one, `+`
/// is `KeyCode::BracketRight`.
pub fn typed(keys: &ButtonInput<Key>, c: char) -> bool {
    keys.get_just_pressed().any(|key| match key {
        Key::Character(text) => {
            let mut chars = text.chars();
            chars
                .next()
                .is_some_and(|typed| typed.eq_ignore_ascii_case(&c))
                && chars.next().is_none()
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::typed;
    use bevy::input::ButtonInput;
    use bevy::input::keyboard::Key;

    fn pressed(key: Key) -> ButtonInput<Key> {
        let mut keys = ButtonInput::default();
        keys.press(key);
        keys
    }

    #[test]
    fn matches_the_typed_character() {
        assert!(typed(&pressed(Key::Character("+".into())), '+'));
        assert!(!typed(&pressed(Key::Character("+".into())), '-'));
        assert!(!typed(&pressed(Key::Space), ' '));
    }

    /// Shortcuts still work with Shift or Caps Lock.
    #[test]
    fn letters_ignore_case() {
        assert!(typed(&pressed(Key::Character("Z".into())), 'z'));
        assert!(typed(&pressed(Key::Character("z".into())), 'z'));
    }
}
