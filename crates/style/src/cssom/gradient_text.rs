//! The arguments of a specified gradient as Chrome 159 writes them (measured:
//! `crates/engine/tests/data/gradient-text.txt`): the parts before the first comma in one order and
//! without what is the default, and a stop with two positions as two stops.

use swb_css::ComponentValue;

use super::longhand::position;
use super::math_text;
use super::value::{Style, Zero, serialize, split_commas};
use crate::parse::image::written_method;
use crate::values::Interpolation;

/// The keywords that begin the part of a gradient before its stops.
const HEADER_WORDS: [&str; 14] = [
    "in",
    "to",
    "from",
    "at",
    "left",
    "right",
    "top",
    "bottom",
    "circle",
    "ellipse",
    "closest-side",
    "closest-corner",
    "farthest-side",
    "farthest-corner",
];

/// The arguments `args` of the gradient `function` (lower case) that its parser accepted; `None` for a
/// function with another syntax (`-webkit-radial-gradient()`, `-webkit-gradient()`).
pub(super) fn arguments(function: &str, args: &[ComponentValue], style: Style) -> Option<String> {
    let kind = match function.strip_prefix("repeating-").unwrap_or(function) {
        "linear-gradient" => Kind::Linear,
        "-webkit-linear-gradient" | "-webkit-repeating-linear-gradient" => Kind::PrefixedLinear,
        "radial-gradient" => Kind::Radial,
        "conic-gradient" => Kind::Conic,
        _ => return None,
    };
    let parts = split_commas(args);
    let mut stops = parts.as_slice();
    let mut header: Vec<ComponentValue> = Vec::new();
    if let Some((first, rest)) = stops.split_first()
        && begins_header(first)
    {
        header = words(first);
        stops = rest;
    }
    // Chrome looks at the color functions as written. swb parses its text again (a style attribute), so the method also stays
    // if the text would have another one without it: `in srgb` with `color-mix()`.
    let default = if stops.iter().any(|stop| is_modern_color(stop)) {
        Interpolation::OKLAB
    } else {
        Interpolation::SRGB
    };
    let method = take_method(&mut header)
        .then(|| written_method(function, args))
        .flatten()
        .filter(|(method, parsed)| *method != default || method != parsed)
        .map(|(method, _)| method.text());
    let header: Vec<String> = match kind {
        Kind::Linear | Kind::PrefixedLinear => direction(header, kind, style).into_iter().collect(),
        Kind::Radial => ending_shape(&header, style),
        Kind::Conic => from_and_center(&header, style),
    };
    let header: Vec<String> = header.into_iter().chain(method).collect();
    let zero = match kind {
        Kind::Conic => Zero::Angle,
        _ => Zero::Length,
    };
    let style = Style { zero, ..style };
    let mut out: Vec<String> = Vec::with_capacity(stops.len() + 1);
    if !header.is_empty() {
        out.push(header.join(" "));
    }
    for stop in stops {
        match words(stop).as_slice() {
            [color, from, to] => {
                let color = serialize(std::slice::from_ref(color), style);
                for at in [from, to] {
                    out.push(format!(
                        "{color} {}",
                        serialize(std::slice::from_ref(at), style)
                    ));
                }
            }
            _ => out.push(serialize(stop, style)),
        }
    }
    Some(out.join(", "))
}

/// The syntax of a gradient.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Linear,
    PrefixedLinear,
    Radial,
    Conic,
}

/// `values` without the whitespace between them.
fn words(values: &[ComponentValue]) -> Vec<ComponentValue> {
    let words = values.iter().filter(|v| !v.is_whitespace());
    words.cloned().collect()
}

/// True if a part of a gradient is not a color stop: it begins with a word of the header, a number, or a
/// math function.
fn begins_header(part: &[ComponentValue]) -> bool {
    match part.first() {
        Some(ComponentValue::Ident(name)) => {
            HEADER_WORDS.iter().any(|w| name.eq_ignore_ascii_case(w))
        }
        Some(
            ComponentValue::Number(_)
            | ComponentValue::Dimension { .. }
            | ComponentValue::Percentage(_),
        ) => true,
        Some(ComponentValue::Function(f)) => math_text::is_math(&f.name.to_ascii_lowercase()),
        _ => false,
    }
}

/// True if a color stop begins with a color function that is not a legacy one. Chrome does not look into
/// `color-mix()` or `light-dark()` here, though their computed values can be such colors.
fn is_modern_color(stop: &[ComponentValue]) -> bool {
    let first = stop.iter().find(|v| !v.is_whitespace());
    first
        .and_then(ComponentValue::as_function)
        .is_some_and(|f| {
            ["lab", "lch", "oklab", "oklch", "color"]
                .iter()
                .any(|name| f.name.eq_ignore_ascii_case(name))
        })
}

/// Removes `in <color space> [<method> hue]` from `header`; true if it was there.
fn take_method(header: &mut Vec<ComponentValue>) -> bool {
    let Some(at) = header.iter().position(|v| v.is_ident("in")) else {
        return false;
    };
    let end = if header.get(at + 3).is_some_and(|v| v.is_ident("hue")) {
        at + 4
    } else {
        at + 2
    };
    header.drain(at..end.min(header.len()));
    true
}

/// The direction of a linear gradient: the horizontal side first, nothing for `to bottom`; always one in
/// the `-webkit-` syntax.
fn direction(mut header: Vec<ComponentValue>, kind: Kind, style: Style) -> Option<String> {
    if kind == Kind::PrefixedLinear && header.is_empty() {
        return Some("top".to_owned());
    }
    if let [.., one, two] = header.as_mut_slice()
        && (one.is_ident("top") || one.is_ident("bottom"))
    {
        std::mem::swap(one, two);
    }
    let down = kind == Kind::Linear
        && match header.as_slice() {
            [to, side] => to.is_ident("to") && side.is_ident("bottom"),
            [ComponentValue::Dimension { number, unit }] => {
                crate::parse::angle_to_degrees(number.value, unit) == Some(180.0)
            }
            _ => false,
        };
    let angle = Style {
        zero: Zero::Angle,
        ..style
    };
    (!down && !header.is_empty()).then(|| texts(&header, angle).join(" "))
}

/// The shape, the size and the center of a radial gradient. The shape is left out if the size
/// tells it, and `farthest-corner` always.
fn ending_shape(header: &[ComponentValue], style: Style) -> Vec<String> {
    let at = center_index(header);
    let (shape, center) = header.split_at(at);
    let lengths = Style {
        zero: Zero::Length,
        ..style
    };
    let circle = shape.iter().any(|v| v.is_ident("circle"));
    let size: Vec<ComponentValue> = shape
        .iter()
        .filter(|v| {
            !["circle", "ellipse", "farthest-corner"]
                .iter()
                .any(|w| v.is_ident(w))
        })
        .cloned()
        .collect();
    let mut out = Vec::new();
    if circle && size.iter().all(|v| matches!(v, ComponentValue::Ident(_))) {
        out.push("circle".to_owned());
    }
    out.extend(texts(&size, lengths));
    out.extend(center_text(center, lengths));
    out
}

/// The start angle (unless it is 0) and the center of a conic gradient.
fn from_and_center(header: &[ComponentValue], style: Style) -> Vec<String> {
    let (from, center) = header.split_at(center_index(header));
    let angle = Style {
        zero: Zero::Angle,
        ..style
    };
    let lengths = Style {
        zero: Zero::Length,
        ..style
    };
    let zero = match from {
        [
            _,
            ComponentValue::Number(number) | ComponentValue::Dimension { number, .. },
        ] => number.value == 0.0,
        other => other.is_empty(),
    };
    let mut out = Vec::new();
    if !zero {
        out.extend(texts(from, angle));
    }
    out.extend(center_text(center, lengths));
    out
}

/// Where `at` is in `header`, or its end.
fn center_index(header: &[ComponentValue]) -> usize {
    let at = header.iter().position(|v| v.is_ident("at"));
    at.unwrap_or(header.len())
}

/// `at <position>` (`words` begin with `at`): two values, or two sides with their offsets, the
/// horizontal one first; `None` for the center.
fn center_text(words: &[ComponentValue], style: Style) -> Option<String> {
    let words = texts(words.get(1..)?, style);
    let text = match words.as_slice() {
        [a, b, c, d] if a == "top" || a == "bottom" => format!("{c} {d} {a} {b}"),
        words => position(words),
    };
    let center = matches!(
        text.as_str(),
        "center center" | "50% 50%" | "center 50%" | "50% center"
    );
    (!center).then(|| format!("at {text}"))
}

/// The text of each word.
fn texts(words: &[ComponentValue], style: Style) -> Vec<String> {
    let one = |w| serialize(std::slice::from_ref(w), style);
    words.iter().map(one).collect()
}
