//! Input event types that hosts (the GUI and the automation server) pass
//! to a page, and the attributes that keyboard events show for a key.

/// Keyboard modifiers held during an event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// Shift.
    pub shift: bool,
    /// Control.
    pub ctrl: bool,
    /// Alt.
    pub alt: bool,
    /// Meta (the "Windows" or "Command" key).
    pub meta: bool,
}

impl Modifiers {
    /// No modifiers.
    pub const NONE: Modifiers = Modifiers {
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    };

    /// True if no modifier is held.
    pub fn is_empty(self) -> bool {
        self == Modifiers::NONE
    }
}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    /// The primary (usually left) button.
    Primary,
    /// The middle button or wheel.
    Middle,
    /// The secondary (usually right) button.
    Secondary,
    /// The "back" side button.
    Back,
    /// The "forward" side button.
    Forward,
}

/// Which of the two keys of a modifier is meant (`KeyboardEvent.location` 1
/// or 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The left key (`location` 1).
    Left,
    /// The right key (`location` 2).
    Right,
}

impl Side {
    /// `KeyboardEvent.location`.
    fn location(self) -> u32 {
        match self {
            Side::Left => 1,
            Side::Right => 2,
        }
    }

    /// The suffix of `code`.
    fn suffix(self) -> &'static str {
        match self {
            Side::Left => "Left",
            Side::Right => "Right",
        }
    }
}

/// A key. The names are the DOM `KeyboardEvent.key` values
/// (<https://www.w3.org/TR/uievents-key/>).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    /// A key that produces a character (`" "` for the space bar).
    Character(String),
    /// `Tab`.
    Tab,
    /// `Enter`.
    Enter,
    /// `Escape`.
    Escape,
    /// `Backspace`.
    Backspace,
    /// `Delete`.
    Delete,
    /// `ArrowUp`.
    ArrowUp,
    /// `ArrowDown`.
    ArrowDown,
    /// `ArrowLeft`.
    ArrowLeft,
    /// `ArrowRight`.
    ArrowRight,
    /// `PageUp`.
    PageUp,
    /// `PageDown`.
    PageDown,
    /// `Home`.
    Home,
    /// `End`.
    End,
    /// `Insert`.
    Insert,
    /// `Pause`.
    Pause,
    /// `CapsLock`.
    CapsLock,
    /// `NumLock`.
    NumLock,
    /// `ScrollLock`.
    ScrollLock,
    /// `PrintScreen`.
    PrintScreen,
    /// A function key `F1` to `F12` (the number).
    Function(u8),
    /// A Shift key pressed or released alone (`key` `Shift`, `code`
    /// `ShiftLeft` or `ShiftRight`).
    Shift(Side),
    /// A Control key (`key` `Control`).
    Control(Side),
    /// An Alt key (`key` `Alt`).
    Alt(Side),
    /// A Meta key (`key` `Meta`).
    Meta(Side),
    /// A key of the numeric keypad (`location` 3). `num_lock` is the state
    /// of Num Lock: it decides `key` of the digits and the decimal key.
    Keypad {
        /// The key.
        button: KeypadButton,
        /// True if Num Lock is on.
        num_lock: bool,
    },
}

/// A key of the numeric keypad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeypadButton {
    /// A digit key, 0 to 9 (with Num Lock off: Insert, End, the arrows,
    /// Page Down, Page Up, Home, and Clear on 5).
    Digit(u8),
    /// `+` (`NumpadAdd`).
    Add,
    /// `-` (`NumpadSubtract`).
    Subtract,
    /// `*` (`NumpadMultiply`).
    Multiply,
    /// `/` (`NumpadDivide`).
    Divide,
    /// `.` with Num Lock on, Delete with it off (`NumpadDecimal`).
    Decimal,
    /// `Enter` (`NumpadEnter`).
    Enter,
}

/// `key` and `keyCode` of the keypad's digit keys with Num Lock off (the
/// navigation keys that they stand for).
const KEYPAD_NAVIGATION: [(&str, i32); 10] = [
    ("Insert", 45),
    ("End", 35),
    ("ArrowDown", 40),
    ("PageDown", 34),
    ("ArrowLeft", 37),
    ("Clear", 12),
    ("ArrowRight", 39),
    ("Home", 36),
    ("ArrowUp", 38),
    ("PageUp", 33),
];

/// The function keys `F1` to `F12`.
const FUNCTION_KEYS: std::ops::RangeInclusive<u8> = 1..=12;

/// Named keys and their DOM names.
const NAMED_KEYS: [(Key, &str); 19] = [
    (Key::Tab, "Tab"),
    (Key::Enter, "Enter"),
    (Key::Escape, "Escape"),
    (Key::Backspace, "Backspace"),
    (Key::Delete, "Delete"),
    (Key::ArrowUp, "ArrowUp"),
    (Key::ArrowDown, "ArrowDown"),
    (Key::ArrowLeft, "ArrowLeft"),
    (Key::ArrowRight, "ArrowRight"),
    (Key::PageUp, "PageUp"),
    (Key::PageDown, "PageDown"),
    (Key::Home, "Home"),
    (Key::End, "End"),
    (Key::Insert, "Insert"),
    (Key::Pause, "Pause"),
    (Key::CapsLock, "CapsLock"),
    (Key::NumLock, "NumLock"),
    (Key::ScrollLock, "ScrollLock"),
    (Key::PrintScreen, "PrintScreen"),
];

impl Key {
    /// Parses a DOM key value: one character, or a key name such as
    /// `Enter`. `Space` is accepted for `" "`, as in Playwright.
    pub fn from_dom(value: &str) -> Option<Key> {
        if value == "Space" {
            return Some(Key::Character(" ".to_owned()));
        }
        if let Some(key) = Key::modifier_from_dom(value) {
            return Some(key);
        }
        if let Some((key, _)) = NAMED_KEYS.iter().find(|(_, name)| *name == value) {
            return Some(key.clone());
        }
        if let Some(number) = value
            .strip_prefix('F')
            .filter(|digits| !digits.starts_with('0') && digits.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|digits| digits.parse::<u8>().ok())
            .filter(|number| FUNCTION_KEYS.contains(number))
        {
            return Some(Key::Function(number));
        }
        let mut chars = value.chars();
        match (chars.next(), chars.next()) {
            (Some(_), None) => Some(Key::Character(value.to_owned())),
            _ => None,
        }
    }

    /// A modifier key from its `key` (`Shift`: the left key) or its `code`
    /// (`ShiftRight`).
    fn modifier_from_dom(value: &str) -> Option<Key> {
        let (name, side) = match value.strip_suffix("Left") {
            Some(name) => (name, Side::Left),
            None => match value.strip_suffix("Right") {
                Some(name) => (name, Side::Right),
                None => (value, Side::Left),
            },
        };
        match name {
            "Shift" => Some(Key::Shift(side)),
            "Control" => Some(Key::Control(side)),
            "Alt" => Some(Key::Alt(side)),
            "Meta" => Some(Key::Meta(side)),
            _ => None,
        }
    }

    /// True for Shift, Control, Alt and Meta: keys with events and no
    /// default action.
    pub fn is_modifier(&self) -> bool {
        matches!(
            self,
            Key::Shift(_) | Key::Control(_) | Key::Alt(_) | Key::Meta(_)
        )
    }

    /// True for the keys that make the keyboard the modality of
    /// `:focus-visible`: every key but Control, Alt and Meta alone
    /// (measured in Chromium 148 with `tools/probes/modifier-keys.json`:
    /// Shift alone does).
    pub(crate) fn sets_keyboard_modality(&self) -> bool {
        !matches!(self, Key::Control(_) | Key::Alt(_) | Key::Meta(_))
    }

    /// True if the key is a character that a US keyboard has (a key press
    /// with key events), or a named key.
    pub fn is_on_us_layout(&self) -> bool {
        self.info().on_layout
    }

    /// True if the key is the given character, ignoring ASCII case.
    pub(crate) fn is_char(&self, c: char) -> bool {
        match self {
            Key::Character(s) => {
                let mut chars = s.chars();
                chars.next().is_some_and(|k| k.eq_ignore_ascii_case(&c)) && chars.next().is_none()
            }
            _ => false,
        }
    }
}

/// The attributes of the keyboard events of a key (UI Events: `key`, `code`
/// and the legacy `keyCode` and `charCode`), for a US keyboard
/// layout as Chromium 148 shows them for Playwright's keys (measured with
/// `tools/probes/web-input-real.json`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeyInfo {
    /// `key`.
    pub(crate) key: String,
    /// `code` (empty for a character that is not on the US layout).
    pub(crate) code: String,
    /// `keyCode` of `keydown` and `keyup`.
    pub(crate) key_code: i32,
    /// `charCode` and `keyCode` of `keypress`.
    pub(crate) char_code: i32,
    /// True if the key makes a `keypress` event: printable characters and
    /// Enter.
    pub(crate) keypress: bool,
    /// True if the character is on the US layout. Playwright types other
    /// characters as text without key events.
    pub(crate) on_layout: bool,
    /// `location`: 0, or 1 and 2 for the left and right modifier keys.
    pub(crate) location: u32,
}

/// Keys of the US layout that are not letters or digits: the characters
/// of the key (unshifted first), its `code` and its `keyCode`.
const SYMBOL_KEYS: [(&str, &str, i32); 11] = [
    (" ", "Space", 32),
    (";:", "Semicolon", 186),
    ("=+", "Equal", 187),
    (",<", "Comma", 188),
    ("-_", "Minus", 189),
    (".>", "Period", 190),
    ("/?", "Slash", 191),
    ("`~", "Backquote", 192),
    ("[{", "BracketLeft", 219),
    ("]}", "BracketRight", 221),
    ("'\"", "Quote", 222),
];

/// The digit keys and the symbols above them.
const SHIFTED_DIGITS: &str = ")!@#$%^&*(";

/// The `code` and `keyCode` of the character `c` on a US keyboard (the
/// shifted symbols have the code of their key), or `None`.
fn us_layout(c: char) -> Option<(String, i32)> {
    let letter = c.to_ascii_uppercase();
    if letter.is_ascii_uppercase() {
        return Some((format!("Key{letter}"), letter as i32));
    }
    if c.is_ascii_digit() {
        return Some((format!("Digit{c}"), c as i32));
    }
    if let Some(digit) = SHIFTED_DIGITS.find(c) {
        return Some((format!("Digit{digit}"), 48 + digit as i32));
    }
    if c == '\\' || c == '|' {
        return Some(("Backslash".to_owned(), 220));
    }
    SYMBOL_KEYS
        .iter()
        .find(|(chars, _, _)| chars.contains(c))
        .map(|(_, code, key_code)| ((*code).to_owned(), *key_code))
}

impl Key {
    /// The attributes of the keyboard events of this key.
    pub(crate) fn info(&self) -> KeyInfo {
        let named = |key: &str, key_code: i32, keypress: bool| KeyInfo {
            key: key.to_owned(),
            code: key.to_owned(),
            key_code,
            char_code: if keypress { key_code } else { 0 },
            keypress,
            on_layout: true,
            location: 0,
        };
        let modifier = |key: &str, key_code: i32, side: Side| KeyInfo {
            key: key.to_owned(),
            code: format!("{key}{}", side.suffix()),
            key_code,
            char_code: 0,
            keypress: false,
            on_layout: true,
            location: side.location(),
        };
        match self {
            Key::Tab => named("Tab", 9, false),
            Key::Enter => named("Enter", 13, true),
            Key::Escape => named("Escape", 27, false),
            Key::Backspace => named("Backspace", 8, false),
            Key::Delete => named("Delete", 46, false),
            Key::ArrowUp => named("ArrowUp", 38, false),
            Key::ArrowDown => named("ArrowDown", 40, false),
            Key::ArrowLeft => named("ArrowLeft", 37, false),
            Key::ArrowRight => named("ArrowRight", 39, false),
            Key::PageUp => named("PageUp", 33, false),
            Key::PageDown => named("PageDown", 34, false),
            Key::Home => named("Home", 36, false),
            Key::End => named("End", 35, false),
            Key::Insert => named("Insert", 45, false),
            Key::Pause => named("Pause", 19, false),
            Key::CapsLock => named("CapsLock", 20, false),
            Key::NumLock => named("NumLock", 144, false),
            Key::ScrollLock => named("ScrollLock", 145, false),
            Key::PrintScreen => named("PrintScreen", 44, false),
            // F1 is 112 (measured with `tools/probes/function-keys.json`).
            Key::Function(n) => named(&format!("F{n}"), 111 + i32::from(*n), false),
            // Measured with `tools/probes/modifier-keys.json` (Chromium 148):
            // `keyCode` 16, 17 and 18; Meta is 91 on the left and 92 on the
            // right; no `keypress`.
            Key::Shift(side) => modifier("Shift", 16, *side),
            Key::Control(side) => modifier("Control", 17, *side),
            Key::Alt(side) => modifier("Alt", 18, *side),
            Key::Meta(side) => modifier("Meta", if *side == Side::Left { 91 } else { 92 }, *side),
            Key::Keypad { button, num_lock } => keypad_info(*button, *num_lock),
            Key::Character(text) => {
                let c = text.chars().next().unwrap_or(' ');
                let layout = us_layout(c);
                KeyInfo {
                    key: text.clone(),
                    code: layout.as_ref().map(|l| l.0.clone()).unwrap_or_default(),
                    // 229 is the code of a key that an input method handled.
                    key_code: layout.as_ref().map_or(229, |l| l.1),
                    char_code: c as i32,
                    keypress: !c.is_control(),
                    on_layout: layout.is_some(),
                    location: 0,
                }
            }
        }
    }
}

/// The attributes of the keyboard events of a keypad key (UI Events
/// "Keyboard Event code Values", the numpad section; measured in Chromium
/// 148 with `tools/probes/zoom-chromium.json`: `form-*` cases).
fn keypad_info(button: KeypadButton, num_lock: bool) -> KeyInfo {
    let info = |key: &str, code: String, key_code: i32, char_code: i32| KeyInfo {
        key: key.to_owned(),
        code,
        key_code,
        char_code,
        keypress: char_code != 0,
        on_layout: true,
        location: 3,
    };
    let named = |key: &str, code: &str, key_code: i32, char_code: i32| {
        info(key, code.to_owned(), key_code, char_code)
    };
    match button {
        KeypadButton::Digit(n) => {
            let n = n.min(9);
            let code = format!("Numpad{n}");
            if num_lock {
                info(&n.to_string(), code, 96 + i32::from(n), 48 + i32::from(n))
            } else {
                let (key, key_code) = KEYPAD_NAVIGATION[usize::from(n)];
                info(key, code, key_code, 0)
            }
        }
        KeypadButton::Add => named("+", "NumpadAdd", 107, 43),
        KeypadButton::Subtract => named("-", "NumpadSubtract", 109, 45),
        KeypadButton::Multiply => named("*", "NumpadMultiply", 106, 42),
        KeypadButton::Divide => named("/", "NumpadDivide", 111, 47),
        KeypadButton::Decimal if num_lock => named(".", "NumpadDecimal", 110, 46),
        KeypadButton::Decimal => named("Delete", "NumpadDecimal", 46, 0),
        KeypadButton::Enter => named("Enter", "NumpadEnter", 13, 13),
    }
}

impl Key {
    /// The key whose default action this key has: a keypad key acts as the
    /// character or the navigation key that it stands for (the digits and
    /// the decimal key by Num Lock), any other key as itself.
    pub(crate) fn acting_as(&self) -> Key {
        let Key::Keypad { button, num_lock } = self else {
            return self.clone();
        };
        let character = |c: &str| Key::Character(c.to_owned());
        match button {
            KeypadButton::Digit(n) if *num_lock => character(&n.min(&9).to_string()),
            KeypadButton::Digit(n) => match n {
                0 => Key::Insert,
                1 => Key::End,
                2 => Key::ArrowDown,
                3 => Key::PageDown,
                4 => Key::ArrowLeft,
                6 => Key::ArrowRight,
                7 => Key::Home,
                8 => Key::ArrowUp,
                9 => Key::PageUp,
                // Clear has no default action.
                _ => self.clone(),
            },
            KeypadButton::Add => character("+"),
            KeypadButton::Subtract => character("-"),
            KeypadButton::Multiply => character("*"),
            KeypadButton::Divide => character("/"),
            KeypadButton::Decimal if *num_lock => character("."),
            KeypadButton::Decimal => Key::Delete,
            KeypadButton::Enter => Key::Enter,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_info_matches_chromium() {
        // Measured: keydown of "a" has keyCode 65 and code KeyA, keypress
        // has keyCode and charCode 97; "B" gives 66 and 66; "!" is on the
        // key Digit1 (keyCode 49) with charCode 33.
        let a = Key::Character("a".to_owned()).info();
        assert_eq!((a.code.as_str(), a.key_code, a.char_code), ("KeyA", 65, 97));
        let b = Key::Character("B".to_owned()).info();
        assert_eq!((b.code.as_str(), b.key_code, b.char_code), ("KeyB", 66, 66));
        let bang = Key::Character("!".to_owned()).info();
        assert_eq!(
            (bang.code.as_str(), bang.key_code, bang.char_code),
            ("Digit1", 49, 33)
        );
        let zero = Key::Character(")".to_owned()).info();
        assert_eq!((zero.code.as_str(), zero.key_code), ("Digit0", 48));
        let space = Key::Character(" ".to_owned()).info();
        assert_eq!((space.code.as_str(), space.key_code), ("Space", 32));
        let enter = Key::Enter.info();
        assert_eq!(
            (enter.key_code, enter.char_code, enter.keypress),
            (13, 13, true)
        );
        assert!(!Key::Tab.info().keypress);
        assert!(!Key::Character("\u{e9}".to_owned()).info().on_layout);
    }

    #[test]
    fn function_keys_and_pause_match_chromium() {
        // Measured with `tools/probes/function-keys.json` (Chromium 148): key and code are
        // the name, keyCode = which, no keypress event.
        for (name, key_code) in [
            ("F1", 112),
            ("F9", 120),
            ("F10", 121),
            ("F11", 122),
            ("F12", 123),
            ("Pause", 19),
            ("Insert", 45),
            ("CapsLock", 20),
            ("NumLock", 144),
            ("ScrollLock", 145),
            ("PrintScreen", 44),
        ] {
            let key = Key::from_dom(name).unwrap();
            let info = key.info();
            assert_eq!((info.key.as_str(), info.code.as_str()), (name, name));
            assert_eq!(info.key_code, key_code, "{name}");
            assert!(!info.keypress && info.on_layout && info.char_code == 0);
        }
        for bad in ["F0", "F13", "F01", "F1 ", "f1", "F+1", "F256"] {
            assert_eq!(Key::from_dom(bad), None, "{bad}");
        }
        // One character is the key of that character: `F` is the letter.
        assert_eq!(Key::from_dom("F"), Some(Key::Character("F".to_owned())));
    }

    #[test]
    fn modifier_keys_match_chromium() {
        // Measured with `tools/probes/modifier-keys.json` (Chromium 148).
        for (name, key, code, key_code, location) in [
            ("Shift", "Shift", "ShiftLeft", 16, 1),
            ("ShiftRight", "Shift", "ShiftRight", 16, 2),
            ("Control", "Control", "ControlLeft", 17, 1),
            ("ControlRight", "Control", "ControlRight", 17, 2),
            ("Alt", "Alt", "AltLeft", 18, 1),
            ("AltRight", "Alt", "AltRight", 18, 2),
            ("Meta", "Meta", "MetaLeft", 91, 1),
            ("MetaRight", "Meta", "MetaRight", 92, 2),
        ] {
            let parsed = Key::from_dom(name).unwrap();
            assert!(parsed.is_modifier(), "{name}");
            let info = parsed.info();
            assert_eq!((info.key.as_str(), info.code.as_str()), (key, code));
            assert_eq!((info.key_code, info.location), (key_code, location));
            assert!(!info.keypress && info.char_code == 0);
        }
        assert_eq!(Key::from_dom("ShiftLeft"), Some(Key::Shift(Side::Left)));
        assert_eq!(Key::from_dom("Shiftx"), None);
        assert!(Key::Shift(Side::Left).sets_keyboard_modality());
        assert!(!Key::Alt(Side::Left).sets_keyboard_modality());
        assert!(!Key::Enter.is_modifier());
    }

    #[test]
    fn dom_key_values() {
        assert_eq!(Key::from_dom("Enter"), Some(Key::Enter));
        assert_eq!(Key::from_dom("a"), Some(Key::Character("a".to_owned())));
        assert_eq!(Key::from_dom("č"), Some(Key::Character("č".to_owned())));
        assert_eq!(Key::from_dom("Space"), Some(Key::Character(" ".to_owned())));
        assert_eq!(Key::from_dom("enter"), None);
        assert_eq!(Key::from_dom(""), None);
        assert!(Key::Character("A".to_owned()).is_char('a'));
        assert!(!Key::Tab.is_char('a'));
    }
}
