//! The editing and scrolling keys of macOS, as the keys that the page
//! already handles.
//!
//! The page's key handling follows Chromium on Linux: Ctrl with an arrow
//! moves by words, Home and End go to the ends of the line. On macOS, Option
//! and Command do this. The functions here translate the keys after their
//! events: scripts see the key that was pressed.
//!
//! The functions exist on all systems, for the tests; [`ON`] says whether
//! the page uses them. Ctrl keeps its meaning from the other systems too.

use crate::input::{Key, Modifiers};

/// True on macOS: the page translates keys.
pub(super) const ON: bool = cfg!(target_os = "macos");

const CTRL: Modifiers = Modifiers {
    ctrl: true,
    ..Modifiers::NONE
};

/// The key for a text field. A key without a translation stays.
///
/// - Option with a character: the character (`@` and others are written so).
/// - Option with left, right, Backspace, Delete: by words.
/// - Option with up, down: the ends of the paragraph (Home and End do not see
///   the lines that a text area wraps).
/// - Command with left, right: the ends of the line; with up, down: the
///   ends of the text.
///
/// Command with Backspace stays: [`deletes_line`].
pub(super) fn editing_key(key: &Key, modifiers: Modifiers) -> (Key, Modifiers) {
    let shift = modifiers.shift;
    let held = Modifiers {
        shift: false,
        ..modifiers
    };
    let option = held
        == Modifiers {
            alt: true,
            ..Modifiers::NONE
        };
    let command = held
        == Modifiers {
            meta: true,
            ..Modifiers::NONE
        };
    let (key, held) = match key {
        Key::Character(_) if option => (key.clone(), Modifiers::NONE),
        Key::ArrowLeft | Key::ArrowRight | Key::Backspace | Key::Delete if option => {
            (key.clone(), CTRL)
        }
        Key::ArrowUp if option => (Key::Home, Modifiers::NONE),
        Key::ArrowDown if option => (Key::End, Modifiers::NONE),
        Key::ArrowLeft if command => (Key::Home, Modifiers::NONE),
        Key::ArrowRight if command => (Key::End, Modifiers::NONE),
        Key::ArrowUp if command => (Key::Home, CTRL),
        Key::ArrowDown if command => (Key::End, CTRL),
        _ => return (key.clone(), modifiers),
    };
    (key, Modifiers { shift, ..held })
}

/// True if Backspace or Delete with these modifiers deletes to the end of
/// the line (Command on macOS).
pub(super) fn deletes_line(modifiers: Modifiers) -> bool {
    ON && modifiers.meta && !modifiers.ctrl
}

/// The scrolling key that Command or Option with an up or down arrow stands
/// for: Command goes to the ends of the page, Option moves by pages.
pub(super) fn scroll_key(key: &Key, modifiers: Modifiers) -> Option<Key> {
    if modifiers.ctrl || modifiers.shift || modifiers.alt == modifiers.meta {
        return None;
    }
    match (key, modifiers.meta) {
        (Key::ArrowUp, true) => Some(Key::Home),
        (Key::ArrowDown, true) => Some(Key::End),
        (Key::ArrowUp, false) => Some(Key::PageUp),
        (Key::ArrowDown, false) => Some(Key::PageDown),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALT: Modifiers = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    const META: Modifiers = Modifiers {
        meta: true,
        ..Modifiers::NONE
    };

    fn shifted(modifiers: Modifiers) -> Modifiers {
        Modifiers {
            shift: true,
            ..modifiers
        }
    }

    #[test]
    fn option_moves_by_words_and_writes_characters() {
        assert_eq!(
            editing_key(&Key::ArrowLeft, shifted(ALT)),
            (Key::ArrowLeft, shifted(CTRL))
        );
        assert_eq!(editing_key(&Key::Backspace, ALT), (Key::Backspace, CTRL));
        let at = Key::Character("@".to_owned());
        assert_eq!(editing_key(&at, ALT), (at.clone(), Modifiers::NONE));
    }

    #[test]
    fn command_goes_to_the_ends() {
        assert_eq!(
            editing_key(&Key::ArrowRight, shifted(META)),
            (Key::End, shifted(Modifiers::NONE))
        );
        assert_eq!(editing_key(&Key::ArrowUp, META), (Key::Home, CTRL));
        let a = Key::Character("a".to_owned());
        assert_eq!(editing_key(&a, META), (a.clone(), META));
    }

    #[test]
    fn plain_and_ctrl_keys_stay() {
        for modifiers in [Modifiers::NONE, CTRL] {
            assert_eq!(
                editing_key(&Key::ArrowLeft, modifiers),
                (Key::ArrowLeft, modifiers)
            );
            assert_eq!(scroll_key(&Key::ArrowUp, modifiers), None);
        }
    }

    #[test]
    fn command_and_option_scroll_by_the_page() {
        assert_eq!(scroll_key(&Key::ArrowUp, META), Some(Key::Home));
        assert_eq!(scroll_key(&Key::ArrowDown, ALT), Some(Key::PageDown));
        assert_eq!(scroll_key(&Key::ArrowLeft, META), None);
    }
}
