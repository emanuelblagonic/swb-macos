//! The serialization of specified values as Chromium writes them for
//! `element.style` (CSSOM §6.7.2 "serialize a CSS value",
//! <https://drafts.csswg.org/cssom/#serialize-a-css-value>): from the
//! component values of a declaration that the property's parser accepted.
//!
//! The rules were measured in Chromium 148
//! (`tools/probes/web-cssom-style.json`):
//!
//! - Whitespace collapses to one space; `,` is followed by one space and
//!   `/` has a space on each side.
//! - Keywords are lower case; names that a page chooses (font families,
//!   counter and grid line names, `attr()` arguments) keep their case.
//! - Numbers have at most six significant digits, in the form of C's `%g`
//!   (`1.23457e+08`, `1e-07`); units are lower case.
//! - A `0` where the property takes a length is `0px`; in an angle, `0deg`.
//!   In quirks mode a unitless length of the properties that allow it gets
//!   `px`.
//! - Colors given as `#hex` or by the functions `rgb()`, `rgba()`, `hsl()`,
//!   `hsla()` and `hwb()` become `rgb(r, g, b)` or `rgba(r, g, b, a)`;
//!   names and keywords stay names. Other color functions keep their form.
//! - Strings use double quotes; `url()` contains a quoted string.
//! - Math functions are simplified ([`math_text`]).
//!
//! Deliberate departures: numbers are the `f32` values of swb's tokenizer
//! (Chromium keeps doubles, so values past six digits of precision near
//! `f32` limits may print differently); `lab()` and the other color
//! functions of CSS Color 4 keep the units as written (Chromium converts
//! `50%` to `50` in `lab()`).

use std::fmt::Write as _;

use swb_css::{
    BlockKind, ComponentValue, Function, Number, serialize_identifier, split_on_commas,
    trim_whitespace,
};

use super::{gradient_text, math_text};

use super::color_text::{self, write_color_value};
use crate::counter_style::ListStyleType;
use crate::values::Rgba;

/// What a bare `0` (and in quirks mode any unitless number) is in a
/// context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Zero {
    /// A number: stays as written.
    Number,
    /// A length: `0px`.
    Length,
    /// An angle: `0deg`.
    Angle,
}

/// How to write the values of one property.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Style {
    /// What a bare number is at the top level.
    pub(crate) zero: Zero,
    /// True if identifiers keep their case (names that pages choose).
    pub(crate) keep_case: bool,
    /// True if every number is a length (`px`): at the top level of a
    /// length property, where a number other than `0` passed the parser
    /// only as a quirks mode unitless length.
    pub(crate) quirky_lengths: bool,
}

impl Style {
    /// Keywords and numbers.
    pub(crate) const PLAIN: Style = Style {
        zero: Zero::Number,
        keep_case: false,
        quirky_lengths: false,
    };
    /// Lengths and keywords. A number at the top level is a length: `0`,
    /// or in quirks mode a unitless length.
    pub(crate) const LENGTH: Style = Style {
        zero: Zero::Length,
        keep_case: false,
        quirky_lengths: true,
    };
    /// Values of several kinds kept as written (shorthands that swb keeps
    /// whole): a bare `0` is a length.
    pub(crate) const MIXED: Style = Style {
        zero: Zero::Length,
        keep_case: false,
        quirky_lengths: false,
    };
    /// Names that keep their case.
    pub(crate) const NAMES: Style = Style {
        zero: Zero::Number,
        keep_case: true,
        quirky_lengths: false,
    };
}

/// Serializes `values` in `style`.
pub(crate) fn serialize(values: &[ComponentValue], style: Style) -> String {
    let mut out = String::new();
    write_list(values, style, &mut out);
    out
}

/// Writes a list of component values: whitespace collapsed, separators
/// spaced.
pub(crate) fn write_list(values: &[ComponentValue], style: Style, out: &mut String) {
    let mut pending_space = false;
    for value in values {
        match value {
            ComponentValue::Whitespace => pending_space = true,
            ComponentValue::Comma => {
                out.push_str(", ");
                pending_space = false;
            }
            ComponentValue::Delim('/') => {
                trim_end_space(out);
                out.push_str(" / ");
                pending_space = false;
            }
            _ => {
                if pending_space && !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
                pending_space = false;
                write_value(value, style, out);
            }
        }
    }
    trim_end_space(out);
}

fn trim_end_space(out: &mut String) {
    while out.ends_with(' ') {
        out.pop();
    }
}

/// Writes one component value.
pub(super) fn write_value(value: &ComponentValue, style: Style, out: &mut String) {
    match value {
        ComponentValue::Ident(name) => {
            if style.keep_case {
                serialize_identifier(name, out);
            } else {
                serialize_identifier(&name.to_ascii_lowercase(), out);
            }
        }
        ComponentValue::Number(n) => write_number_in(n, style, out),
        ComponentValue::Percentage(n) => {
            out.push_str(&format_number(f64::from(n.value)));
            out.push('%');
        }
        ComponentValue::Dimension { number, unit } => {
            out.push_str(&format_number(f64::from(number.value)));
            out.push_str(&unit.to_ascii_lowercase());
        }
        ComponentValue::String(s) => swb_css::serialize_string(s, out),
        ComponentValue::Url(url) => write_url(url, out),
        ComponentValue::Hash { .. } => write_color_value(value, out),
        ComponentValue::Function(f) => write_function(f, style, out),
        ComponentValue::Block(block) => {
            out.push(block.kind.open());
            let inner = if block.kind == BlockKind::Square {
                // Grid line names keep their case.
                Style {
                    keep_case: true,
                    ..style
                }
            } else {
                style
            };
            write_list(&block.contents, inner, out);
            out.push(block.kind.close());
        }
        ComponentValue::Delim(c) => out.push(*c),
        other => out.push_str(&swb_css::serialize_component_values(std::slice::from_ref(
            other,
        ))),
    }
}

/// Writes a number token in a context.
fn write_number_in(n: &Number, style: Style, out: &mut String) {
    let text = format_number(f64::from(n.value));
    out.push_str(&text);
    match style.zero {
        Zero::Length if n.value == 0.0 || style.quirky_lengths => out.push_str("px"),
        Zero::Angle if n.value == 0.0 => out.push_str("deg"),
        _ => {}
    }
}

/// `url("...")`.
fn write_url(url: &str, out: &mut String) {
    out.push_str("url(");
    swb_css::serialize_string(url, out);
    out.push(')');
}

/// The canonical names of the functions whose names have upper case
/// letters (transform functions).
const CAMEL_CASE_FUNCTIONS: &[&str] = &[
    "translateX",
    "translateY",
    "translateZ",
    "scaleX",
    "scaleY",
    "scaleZ",
    "rotateX",
    "rotateY",
    "rotateZ",
    "skewX",
    "skewY",
];

/// Writes a function.
fn write_function(f: &Function, style: Style, out: &mut String) {
    let lower = f.name.to_ascii_lowercase();
    match lower.as_str() {
        "rgb" | "rgba" | "hsl" | "hsla" | "hwb" | "color-mix" => {
            write_color_value(&ComponentValue::Function(f.clone()), out);
            return;
        }
        name if color_text::holds_colors(f) => {
            out.push_str(&color_text::color_function_text(name, &f.arguments));
            return;
        }
        "url" => {
            if let [ComponentValue::String(s)] = trim_whitespace(&f.arguments) {
                write_url(s, out);
                return;
            }
        }
        name if math_text::is_math(name) => {
            math_text::write_math(f, name, style, out);
            return;
        }
        "counter" | "counters" => {
            write_counter(&f.arguments, lower == "counters", out);
            return;
        }
        _ => {}
    }
    let name = CAMEL_CASE_FUNCTIONS
        .iter()
        .find(|c| c.eq_ignore_ascii_case(&lower))
        .copied()
        .unwrap_or(&lower);
    let inner = Style {
        zero: function_zero(&lower, style.zero),
        keep_case: style.keep_case || lower == "attr",
        quirky_lengths: false,
    };
    out.push_str(name);
    out.push('(');
    if lower == "rect" {
        write_rect_arguments(&f.arguments, out);
    } else {
        let arguments = trim_whitespace(&f.arguments);
        if lower.ends_with("-gradient") {
            match gradient_text::arguments(&lower, arguments, inner) {
                Some(text) => out.push_str(&text),
                None => write_list(arguments, inner, out),
            }
        } else if lower.starts_with("scale") {
            // A factor in percent is written as a number (`scale3d(50%, 2, 3)`
            // is `scale3d(0.5, 2, 3)`, measured in Chromium 148).
            let factors: Vec<ComponentValue> = arguments
                .iter()
                .map(|v| match v {
                    ComponentValue::Percentage(n) => ComponentValue::Number(Number {
                        value: n.value / 100.0,
                        value_f64: n.value_f64 / 100.0,
                        int_value: None,
                        has_sign: n.has_sign,
                    }),
                    other => other.clone(),
                })
                .collect();
            write_list(&factors, inner, out);
        } else {
            write_list(arguments, inner, out);
        }
    }
    out.push(')');
}

/// What a bare `0` is among the arguments of the function `name`.
fn function_zero(name: &str, outer: Zero) -> Zero {
    match name {
        "translate"
        | "translatex"
        | "translatey"
        | "translatez"
        | "translate3d"
        | "perspective"
        | "blur"
        | "drop-shadow"
        | "inset"
        | "circle"
        | "ellipse"
        | "polygon"
        | "linear-gradient"
        | "radial-gradient"
        | "repeating-linear-gradient"
        | "repeating-radial-gradient"
        | "minmax"
        | "fit-content"
        | "repeat"
        | "rect" => Zero::Length,
        // A bare 0 is a stop, a hint or the `from` angle; the zeros of a
        // position are lengths (`gradient_text`).
        "rotate"
        | "rotatex"
        | "rotatey"
        | "rotatez"
        | "skew"
        | "skewx"
        | "skewy"
        | "hue-rotate"
        | "conic-gradient"
        | "repeating-conic-gradient" => Zero::Angle,
        "matrix" | "matrix3d" | "scale" | "scalex" | "scaley" | "scalez" | "scale3d"
        | "rotate3d" | "cubic-bezier" | "steps" | "lab" | "lch" | "oklab" | "oklch" | "color" => {
            Zero::Number
        }
        _ => outer,
    }
}

/// Writes `counter(name, style)` or `counters(name, "sep", style)`. The name keeps its case,
/// the style `decimal` is left out, and `counters()` with an empty text is `counter()`
/// (Chrome 159).
fn write_counter(args: &[ComponentValue], with_text: bool, out: &mut String) {
    let mut parts = split_commas(args).into_iter();
    let name = parts.next().unwrap_or_default();
    let text = if with_text { parts.next() } else { None };
    let text = text.filter(|text| !matches!(text, [ComponentValue::String(s)] if s.is_empty()));
    out.push_str(if text.is_some() {
        "counters("
    } else {
        "counter("
    });
    write_list(name, Style::NAMES, out);
    if let Some(text) = text {
        out.push_str(", ");
        write_list(text, Style::PLAIN, out);
    }
    let style = parts.next().map(counter_style);
    if let Some(style) = style.filter(|style| style != "decimal") {
        out.push_str(", ");
        out.push_str(&style);
    }
    out.push(')');
}

/// The text of a counter style. Only the names of the predefined styles are in lower case.
pub(crate) fn counter_style(values: &[ComponentValue]) -> String {
    match values {
        [ComponentValue::Ident(name)] if name.eq_ignore_ascii_case("none") => "none".to_owned(),
        [ComponentValue::Ident(name)] => ListStyleType::from_name(name).to_css(),
        _ => serialize(values, Style::PLAIN),
    }
}

/// `rect(a b c d)` and `rect(a, b, c, d)`: written with commas.
fn write_rect_arguments(args: &[ComponentValue], out: &mut String) {
    let mut first = true;
    for value in args {
        if matches!(value, ComponentValue::Whitespace | ComponentValue::Comma) {
            continue;
        }
        if !first {
            out.push_str(", ");
        }
        first = false;
        write_value(value, Style::LENGTH, out);
    }
}

/// Splits values at top-level commas.
pub(crate) fn split_commas(values: &[ComponentValue]) -> Vec<&[ComponentValue]> {
    split_on_commas(values).map(trim_whitespace).collect()
}

/// `rgb(r, g, b)` or `rgba(r, g, b, a)`.
pub(crate) fn write_rgba(c: Rgba, out: &mut String) {
    if c.a == 255 {
        let _ = write!(out, "rgb({}, {}, {})", c.r, c.g, c.b);
    } else {
        let _ = write!(
            out,
            "rgba({}, {}, {}, {})",
            c.r,
            c.g,
            c.b,
            format_alpha(c.a)
        );
    }
}

/// The alpha of an 8-bit channel as Chromium writes it: two decimals if
/// they give the same channel back, else three.
pub(crate) fn format_alpha(a: u8) -> String {
    let fraction = f64::from(a) / 255.0;
    let two = (fraction * 100.0).round() / 100.0;
    let value = if (two * 255.0).round() == f64::from(a) {
        two
    } else {
        (fraction * 1000.0).round() / 1000.0
    };
    format_number(value)
}

/// A number as C's `printf("%g")` writes it with six significant digits
/// (Chromium's form).
pub(crate) fn format_number(value: f64) -> String {
    if value == 0.0 || !value.is_finite() {
        return if value.is_finite() {
            "0".to_owned()
        } else {
            format!("{value}")
        };
    }
    // Rounded to six significant digits first: the exponent is that of the
    // rounded value (999999.5 is 1e+06).
    let scientific = format!("{value:.5e}");
    let (mantissa, exponent) = scientific
        .split_once('e')
        .unwrap_or((scientific.as_str(), "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if !(-4..6).contains(&exponent) {
        let mantissa = trim_zeros(mantissa);
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exponent.abs());
    }
    let decimals = usize::try_from(5 - exponent).unwrap_or(0);
    trim_zeros(&format!("{value:.decimals$}")).to_owned()
}

/// Removes trailing zeros of a decimal fraction (and its point).
fn trim_zeros(text: &str) -> &str {
    if !text.contains('.') {
        return text;
    }
    text.trim_end_matches('0').trim_end_matches('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ser(css: &str, style: Style) -> String {
        serialize(&swb_css::parse_component_values(css), style)
    }

    #[test]
    fn numbers_have_six_significant_digits() {
        let cases = [
            (1.234_567_89, "1.23457"),
            (0.0001, "0.0001"),
            (1e-7, "1e-07"),
            (123_456_789.0, "1.23457e+08"),
            (1_234_567.5, "1.23457e+06"),
            (33.333_333, "33.3333"),
            (1e21, "1e+21"),
            (0.000_001, "1e-06"),
            (-0.5, "-0.5"),
            (100.0, "100"),
            (999_999.5, "1e+06"),
            (2_147_483_647.0, "2.14748e+09"),
        ];
        for (value, text) in cases {
            assert_eq!(format_number(value), text, "{value}");
        }
    }

    #[test]
    fn alpha_has_two_or_three_decimals() {
        assert_eq!(format_alpha(136), "0.533");
        assert_eq!(format_alpha(128), "0.5");
        assert_eq!(format_alpha(31), "0.12");
        assert_eq!(format_alpha(77), "0.3");
        assert_eq!(format_alpha(0), "0");
    }

    #[test]
    fn values_are_normalized() {
        assert_eq!(ser("10.0PX", Style::LENGTH), "10px");
        assert_eq!(ser("0", Style::LENGTH), "0px");
        assert_eq!(ser("calc( 10px + 5px )", Style::LENGTH), "calc(15px)");
        assert_eq!(ser("calc(100% - 10px)", Style::LENGTH), "calc(100% - 10px)");
        assert_eq!(ser("calc(100%/3)", Style::LENGTH), "calc(33.3333%)");
        assert_eq!(ser("calc(10px*2)", Style::LENGTH), "calc(20px)");
        assert_eq!(ser("max(1px,2px)", Style::LENGTH), "calc(2px)");
        assert_eq!(ser("min(10px, 5%)", Style::LENGTH), "min(10px, 5%)");
        assert_eq!(ser("#f00", Style::PLAIN), "rgb(255, 0, 0)");
        assert_eq!(ser("rgba(0,0,0,.5)", Style::PLAIN), "rgba(0, 0, 0, 0.5)");
        assert_eq!(
            ser("TRANSLATE3D(10px,20px,0)", Style::PLAIN),
            "translate3d(10px, 20px, 0px)"
        );
        assert_eq!(ser("rotate(0)", Style::PLAIN), "rotate(0deg)");
        assert_eq!(ser("translatex(1PX)", Style::PLAIN), "translateX(1px)");
        assert_eq!(ser("url(a.png)", Style::PLAIN), "url(\"a.png\")");
        assert_eq!(ser("url( 'a b' )", Style::PLAIN), "url(\"a b\")");
        assert_eq!(ser("'x'  /  \"y\"", Style::PLAIN), "\"x\" / \"y\"");
        assert_eq!(
            ser("counters(Item, '.')", Style::PLAIN),
            "counters(Item, \".\")"
        );
        assert_eq!(
            ser("rect(1px 2px 3px 4px)", Style::PLAIN),
            "rect(1px, 2px, 3px, 4px)"
        );
        assert_eq!(ser("[A] 1fr", Style::LENGTH), "[A] 1fr");
    }
}
