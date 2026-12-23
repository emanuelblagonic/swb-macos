//! The older names of the break properties: `page-break-*` (CSS
//! Fragmentation 3 §3.4, <https://www.w3.org/TR/css-break-3/#page-break-properties>)
//! and `-webkit-column-break-*` (CSS Compatibility). They set `break-*`,
//! but take fewer keywords, and `always` is the break of their own
//! fragmentation: a page or a column (measured in Chrome 159).

use std::borrow::Cow;

use swb_css::ComponentValue;

/// `value` of the property `name` as a value of the `break-*` longhand that
/// `name` stands for; unchanged for the other properties. `None` if the
/// older name does not take the value.
pub(crate) fn translate<'a>(
    name: &str,
    value: &'a [ComponentValue],
) -> Option<Cow<'a, [ComponentValue]>> {
    let (always, sides) = match name {
        "page-break-before" | "page-break-after" => (Some("page"), true),
        "-webkit-column-break-before" | "-webkit-column-break-after" => (Some("column"), false),
        "page-break-inside" | "-webkit-column-break-inside" => (None, false),
        _ => return Some(Cow::Borrowed(value)),
    };
    let mut words = value
        .iter()
        .filter(|v| !matches!(v, ComponentValue::Whitespace));
    let (Some(ComponentValue::Ident(word)), None) = (words.next(), words.next()) else {
        return None;
    };
    let word = word.to_ascii_lowercase();
    match word.as_str() {
        "auto" | "avoid" => Some(Cow::Borrowed(value)),
        "left" | "right" if sides => Some(Cow::Borrowed(value)),
        "always" => always.map(|to| Cow::Owned(vec![ComponentValue::Ident(to.into())])),
        _ => None,
    }
}

/// The value of the property `name` that `getComputedStyle` gives for the
/// value `text` of the `break-*` longhand.
pub(crate) fn resolved(name: &str, text: String) -> String {
    let own = match name {
        "page-break-before" | "page-break-after" => "page",
        "-webkit-column-break-before" | "-webkit-column-break-after" => "column",
        _ => return text,
    };
    if text == own {
        "always".to_owned()
    } else {
        text
    }
}
