//! The colors of the Canvas 2D API (`fillStyle`; HTML "2D context", fill
//! and stroke styles:
//! <https://html.spec.whatwg.org/multipage/canvas.html#fill-and-stroke-styles>):
//! a string parsed as a CSS `<color>`, and the serialization that the
//! attribute returns.
//!
//! Chromium's rules (measured, cases `fillstyle-*` of
//! `tools/probes/canvas-2d.json`): whitespace around the color is allowed;
//! `light-dark()`, `contrast-color()` (Chrome 159), `var()`, CSS-wide keywords and anything after the color
//! are invalid; an opaque color serializes as `#rrggbb`, another as
//! `rgba(r, g, b, a)` with the alpha in 2 or 3 decimals; `color()`, `lab()`,
//! `lch()`, `oklab()`, `oklch()` and `color-mix()` keep their CSS
//! serialization (a mix computed).

use swb_css::{ComponentValue, Parser, parse_component_values};

use crate::parse::color::{parse_color, parse_hex};
use crate::values::{Color, Rgba};

/// The color of `#rgb`, `#rgba`, `#rrggbb` and `#rrggbbaa` (any case, no
/// spaces): the strings that a caller can read without the CSS parser.
pub fn parse_hex_color(text: &str) -> Option<Rgba> {
    parse_hex(text.strip_prefix('#')?)
}

/// The color of the string `text`, or `None` if it is not a valid color.
/// `currentcolor` stays [`Color::CurrentColor`]: the caller resolves it with
/// the canvas element's `color`.
pub fn parse_canvas_color(text: &str) -> Option<Color> {
    let values = parse_component_values(text);
    let start = values
        .iter()
        .position(|v| !matches!(v, ComponentValue::Whitespace))?;
    let end = values
        .iter()
        .rposition(|v| !matches!(v, ComponentValue::Whitespace))?;
    let values = values.get(start..=end)?;
    if let [ComponentValue::Function(f)] = values
        && ["light-dark", "contrast-color"]
            .iter()
            .any(|name| f.name.eq_ignore_ascii_case(name))
    {
        return None;
    }
    Parser::new(values).parse_entirely(parse_color).ok()
}

/// The 8-bit color that `color` paints with and, for a color that keeps its
/// own serialization, that serialization. `current` is the canvas
/// element's `color` (for `currentcolor` and mixes with it).
pub fn canvas_color_parts(color: Color, current: Rgba) -> (Rgba, Option<String>) {
    let rgba = color.resolve(current);
    match color {
        Color::Special(_) => (rgba, Some(color.resolved_text(current))),
        _ => (rgba, None),
    }
}

/// The serialization of an 8-bit color as `fillStyle` returns it.
pub fn canvas_color_text(c: Rgba) -> String {
    if c.a == 255 {
        format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
    } else {
        format!(
            "rgba({}, {}, {}, {})",
            c.r,
            c.g,
            c.b,
            crate::cssom::format_alpha(c.a)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_parse_without_the_css_parser() {
        assert_eq!(parse_hex_color("#f00"), Some(Rgba::rgb(255, 0, 0)));
        assert_eq!(parse_hex_color("#F008"), Some(Rgba::new(255, 0, 0, 136)));
        assert_eq!(
            parse_hex_color("#12aBcD"),
            Some(Rgba::rgb(0x12, 0xab, 0xcd))
        );
        assert_eq!(
            parse_hex_color("#aabbccdd"),
            Some(Rgba::new(0xaa, 0xbb, 0xcc, 0xdd))
        );
        for bad in ["#ff", "#fffff", "#gggggg", " #f00", "red", "#"] {
            assert_eq!(parse_hex_color(bad), None);
        }
    }

    fn text(s: &str) -> Option<String> {
        let color = parse_canvas_color(s)?;
        let (rgba, special) = canvas_color_parts(color, Rgba::BLACK);
        Some(special.unwrap_or_else(|| canvas_color_text(rgba)))
    }

    #[test]
    fn parses_and_serializes_as_chromium() {
        assert_eq!(text("#f00").as_deref(), Some("#ff0000"));
        assert_eq!(text("  #f00  ").as_deref(), Some("#ff0000"));
        assert_eq!(text("#f008").as_deref(), Some("rgba(255, 0, 0, 0.533)"));
        assert_eq!(
            text("rgba(1,2,3,0.123)").as_deref(),
            Some("rgba(1, 2, 3, 0.12)")
        );
        assert_eq!(text("rgba(1,2,3,0.999)").as_deref(), Some("#010203"));
        assert_eq!(
            text("rgba(1,2,3,0.005)").as_deref(),
            Some("rgba(1, 2, 3, 0.004)")
        );
        assert_eq!(text("transparent").as_deref(), Some("rgba(0, 0, 0, 0)"));
        assert_eq!(text("currentColor").as_deref(), Some("#000000"));
        assert_eq!(
            text("color(srgb 1 0 0)").as_deref(),
            Some("color(srgb 1 0 0)")
        );
        assert_eq!(text("lab(50% 40 59)").as_deref(), Some("lab(50 40 59)"));
        assert_eq!(
            text("color-mix(in srgb, red, blue)").as_deref(),
            Some("color(srgb 0.5 0 0.5)")
        );
        for bad in [
            "",
            " ",
            "inherit",
            "#ff",
            "red blue",
            "red;",
            "light-dark(red, blue)",
            "var(--x)",
            "calc(1+1)",
            "\\tred",
        ] {
            assert_eq!(text(bad), None, "{bad:?}");
        }
    }
}
