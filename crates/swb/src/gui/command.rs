//! The commands of the browser UI ([`super::BROWSER_UI`]) and their keys. The menu
//! bar (`mac.rs`) and the keys share one table, so the menu shows the key that
//! works.

use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

/// A command of the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    NewTab,
    CloseTab,
    ReopenTab,
    Quit,
    Copy,
    Cut,
    Paste,
    SelectAll,
    FocusAddress,
    Find,
    FindNext,
    FindPrevious,
    Reload,
    /// Loads the page again without the HTTP cache.
    ReloadAroundCache,
    Back,
    Forward,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleJavaScript,
    Bookmark,
    ReopenSession,
    ClearData,
    ShowDownloads,
    NextTab,
    PreviousTab,
    /// The tab with this index; [`LAST_TAB`] is the last one.
    SelectTab(u32),
}

/// The index of [`Command::SelectTab`] for the last tab (Command+9).
pub(super) const LAST_TAB: u32 = 8;

/// The commands with their title in the menu and their key: the character with
/// Command, Shift and Option.
pub(super) const TABLE: &[(Command, &str, &str, bool, bool)] = &[
    (Command::NewTab, "New Tab", "t", false, false),
    (Command::CloseTab, "Close Tab", "w", false, false),
    (Command::ReopenTab, "Reopen Closed Tab", "t", true, false),
    (Command::Quit, "Quit swb", "q", false, false),
    (Command::Copy, "Copy", "c", false, false),
    (Command::Cut, "Cut", "x", false, false),
    (Command::Paste, "Paste", "v", false, false),
    (Command::SelectAll, "Select All", "a", false, false),
    (Command::FocusAddress, "Open Location…", "l", false, false),
    (Command::Find, "Find…", "f", false, false),
    (Command::FindNext, "Find Next", "g", false, false),
    (Command::FindPrevious, "Find Previous", "g", true, false),
    (Command::Reload, "Reload", "r", false, false),
    (
        Command::ReloadAroundCache,
        "Reload Without Cache",
        "r",
        true,
        false,
    ),
    (Command::Back, "Back", "[", false, false),
    (Command::Forward, "Forward", "]", false, false),
    (Command::ZoomIn, "Zoom In", "+", false, false),
    (Command::ZoomOut, "Zoom Out", "-", false, false),
    (Command::ZoomReset, "Actual Size", "0", false, false),
    (
        Command::ToggleJavaScript,
        "Allow JavaScript",
        "j",
        true,
        false,
    ),
    (Command::Bookmark, "Bookmark This Page", "d", false, false),
    (
        Command::ReopenSession,
        "Reopen Last Session",
        "",
        false,
        false,
    ),
    (
        Command::ClearData,
        "Clear History and Site Data…",
        "",
        false,
        false,
    ),
    (Command::ShowDownloads, "Downloads", "l", false, true),
    (Command::NextTab, "Show Next Tab", "}", false, false),
    (Command::PreviousTab, "Show Previous Tab", "{", false, false),
];

impl Command {
    /// The command of a key press. The menu takes the keys that it shows before
    /// the window sees them; the rest (and all of them if there is no menu) come
    /// here.
    pub(super) fn of_key(
        logical_key: &Key,
        physical_key: PhysicalKey,
        modifiers: ModifiersState,
    ) -> Option<Command> {
        let shift = modifiers.shift_key();
        if matches!(logical_key, Key::Named(NamedKey::Tab)) && modifiers.control_key() {
            return Some(if shift {
                Command::PreviousTab
            } else {
                Command::NextTab
            });
        }
        if !modifiers.super_key() || modifiers.control_key() {
            return None;
        }
        // Command+1 to Command+9 by the place of the key: some layouts write other
        // characters there.
        if let PhysicalKey::Code(code) = physical_key
            && !shift
            && !modifiers.alt_key()
            && let Some(index) = digit(code)
        {
            return Some(Command::SelectTab(index));
        }
        match logical_key {
            Key::Named(NamedKey::ArrowRight) if modifiers.alt_key() => {
                return Some(Command::NextTab);
            }
            Key::Named(NamedKey::ArrowLeft) if modifiers.alt_key() => {
                return Some(Command::PreviousTab);
            }
            _ => {}
        }
        let Key::Character(text) = logical_key else {
            return None;
        };
        of_text(text, shift, modifiers.alt_key())
    }
}

/// The index of a tab for the key of a digit from 1 to 9.
fn digit(code: KeyCode) -> Option<u32> {
    const KEYS: [KeyCode; 9] = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    KEYS.iter().position(|&key| key == code).map(|k| k as u32)
}

/// The command of a character with Command.
fn of_text(text: &str, shift: bool, option: bool) -> Option<Command> {
    // `+` is the key of `=` with Shift on many keyboards.
    if text == "=" || text == "+" {
        return Some(Command::ZoomIn);
    }
    let lower = text.to_lowercase();
    TABLE
        .iter()
        .find(|row| {
            !row.2.is_empty()
                && row.2 == lower
                && row.4 == option
                && (row.3 == shift || !lower.starts_with(char::is_alphabetic))
        })
        .map(|row| row.0)
}

/// The tab that a [`Command::SelectTab`] means, of `count` tabs: a menu item names
/// one tab, a key the tabs 1 to 8 and the last one.
pub(super) fn tab_of(index: u32, count: usize) -> Option<usize> {
    let index = match index {
        LAST_TAB => count.checked_sub(1)?,
        _ if index >= 100 => index as usize - 100,
        _ => index as usize,
    };
    (index < count).then_some(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_give_their_commands() {
        assert_eq!(of_text("t", false, false), Some(Command::NewTab));
        assert_eq!(of_text("T", true, false), Some(Command::ReopenTab));
        assert_eq!(of_text("r", false, false), Some(Command::Reload));
        assert_eq!(of_text("R", true, false), Some(Command::ReloadAroundCache));
        assert_eq!(of_text("=", false, false), Some(Command::ZoomIn));
        assert_eq!(of_text("+", true, false), Some(Command::ZoomIn));
        assert_eq!(of_text("}", true, false), Some(Command::NextTab));
        assert_eq!(of_text("t", false, true), None);
        assert_eq!(of_text("k", false, false), None);
    }

    #[test]
    fn a_number_selects_a_tab() {
        assert_eq!(tab_of(0, 3), Some(0));
        assert_eq!(tab_of(3, 3), None);
        assert_eq!(tab_of(LAST_TAB, 3), Some(2));
        assert_eq!(tab_of(102, 3), Some(2));
        assert_eq!(tab_of(108, 20), Some(8));
    }
}
