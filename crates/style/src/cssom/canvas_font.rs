//! The `font` of the Canvas 2D context and the font strings of
//! `document.fonts.load()` and `check()` (HTML "2D context", text styles:
//! <https://html.spec.whatwg.org/multipage/canvas.html#text-styles>; CSS
//! Font Loading §4.2, <https://drafts.csswg.org/css-font-loading/>): a
//! string parsed as the CSS `font` shorthand and computed against the style
//! of the canvas element, and the serialization that the attribute returns.
//!
//! Chromium's rules (measured, cases `font-property-values` and
//! `font-api-load-check-forms` of `tools/probes/canvas-2d.json`): the
//! line height is dropped (`12px/20px serif` reads `12px serif`); relative
//! sizes resolve against the element (`1em serif` is `16px serif` at the
//! default, `larger serif` `19.2px serif`); a size without a family, an
//! unquoted family with a digit-start word, a negative size, CSS-wide
//! keywords and `var()` are invalid; family names that are not one plain
//! identifier get quotes; the `font-stretch` keywords are accepted but not
//! part of the serialization.

use std::sync::Arc;

use swb_css::{parse_component_values, trim_whitespace};

use super::longhand::is_plain_identifier;
use crate::ComputedStyle;
use crate::parse::ParserContext;
use crate::properties::compute::{ComputeContext, apply};
use crate::properties::{
    CssWideKeyword, LonghandId, PropertyDeclaration, has_references, parse_declaration,
};
use crate::values::{FontFamily, FontStyle, GenericFamily, LengthContext};

/// A parsed canvas font: the properties that select and size a font.
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasFont {
    /// `font-style`.
    pub style: FontStyle,
    /// True for `font-variant: small-caps`.
    pub small_caps: bool,
    /// `font-weight`, 1 to 1000.
    pub weight: f32,
    /// `font-stretch` in percent.
    pub stretch: f32,
    /// The computed `font-size` in px.
    pub size: f32,
    /// `font-family`.
    pub families: Arc<[FontFamily]>,
    /// The string that the `font` attribute returns.
    pub text: String,
}

/// The font of the string `text` as the `font` shorthand, computed against
/// `parent` (the style of the canvas element; `ComputedStyle::initial()`
/// without one). `None` if the string is not a valid font: the attribute
/// keeps its old value.
pub fn parse_canvas_font(text: &str, parent: &ComputedStyle) -> Option<CanvasFont> {
    let values = parse_component_values(text);
    let values = trim_whitespace(&values);
    if values.is_empty() || CssWideKeyword::from_value(values).is_some() || has_references(values) {
        return None;
    }
    let mut declarations = Vec::new();
    let context = ParserContext::author(None, false);
    if !parse_declaration("font", values, &context, &mut declarations) {
        return None;
    }
    let mut style = ComputedStyle::inherit_from(parent);
    let mut ccx = ComputeContext {
        parent,
        lengths: LengthContext {
            font_size: parent.font_size,
            root_font_size: 16.0,
            ..LengthContext::DEFAULT
        },
        element: None,
        quirks: false,
        scale: 1.0,
    };
    let mut values = Vec::new();
    for declaration in &declarations {
        let PropertyDeclaration::Value(value) = declaration else {
            return None;
        };
        values.push(value);
    }
    // The family first (the monospace default size), then the size against
    // the parent's, then the rest against the new size (the cascade's
    // order).
    let first = |id: LonghandId| matches!(id, LonghandId::FontFamily | LonghandId::FontSize);
    for value in values.iter().filter(|v| v.id() == LonghandId::FontFamily) {
        apply(value, &ccx, &mut style);
    }
    for value in values.iter().filter(|v| v.id() == LonghandId::FontSize) {
        apply(value, &ccx, &mut style);
    }
    ccx.lengths.font_size = style.font_size;
    for value in values.iter().filter(|v| !first(v.id())) {
        apply(value, &ccx, &mut style);
    }
    let font = CanvasFont {
        style: style.font_style,
        small_caps: style.font_variant_caps == crate::values::FontVariantCaps::SmallCaps,
        weight: style.font_weight,
        stretch: style.font_stretch,
        size: style.font_size,
        families: Arc::clone(&style.font_family),
        text: String::new(),
    };
    Some(CanvasFont {
        text: serialize(&font),
        ..font
    })
}

/// The serialization of a font: `[italic] [weight] [small-caps] size
/// family, ...`. Measured in Chromium 148: the order is style, weight, then
/// `small-caps`, and `oblique` is written `italic`.
fn serialize(font: &CanvasFont) -> String {
    let mut parts: Vec<String> = Vec::new();
    match font.style {
        FontStyle::Normal => {}
        FontStyle::Italic | FontStyle::Oblique => parts.push("italic".to_owned()),
    }
    if font.weight == 700.0 {
        parts.push("bold".to_owned());
    } else if font.weight != 400.0 {
        parts.push(super::value::format_number(f64::from(font.weight)));
    }
    if font.small_caps {
        parts.push("small-caps".to_owned());
    }
    parts.push(format!(
        "{}px",
        super::value::format_number(f64::from(font.size))
    ));
    let families: Vec<String> = font.families.iter().map(family_text).collect();
    parts.push(families.join(", "));
    parts.join(" ")
}

/// One family as Chromium writes it: a generic keyword, a plain identifier
/// alone, any other name as a string.
fn family_text(family: &FontFamily) -> String {
    match family {
        FontFamily::Generic(g) => g.css_name().to_owned(),
        FontFamily::Named(name) => {
            if is_plain_identifier(name) && GenericFamily::from_ident(name).is_none() {
                name.to_string()
            } else {
                let mut out = String::new();
                swb_css::serialize_string(name, &mut out);
                out
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Option<String> {
        parse_canvas_font(s, &ComputedStyle::initial()).map(|f| f.text)
    }

    #[test]
    fn the_serialization_follows_chromium() {
        let cases: &[(&str, Option<&str>)] = &[
            (
                "8px \"Press Start 2P\", monospace",
                Some("8px \"Press Start 2P\", monospace"),
            ),
            ("16px \"Press Start 2P\"", Some("16px \"Press Start 2P\"")),
            ("bold 12px serif", Some("bold 12px serif")),
            ("italic 12px serif", Some("italic 12px serif")),
            ("12px/20px serif", Some("12px serif")),
            ("small-caps 12px serif", Some("small-caps 12px serif")),
            ("oblique 12px serif", Some("italic 12px serif")),
            (
                "italic small-caps bold 12px serif",
                Some("italic bold small-caps 12px serif"),
            ),
            ("1em serif", Some("16px serif")),
            ("12pt serif", Some("16px serif")),
            ("larger serif", Some("19.2px serif")),
            ("normal normal 12px Arial", Some("12px Arial")),
            ("12px Arial, sans-serif", Some("12px Arial, sans-serif")),
            ("12px \"A B\"", Some("12px \"A B\"")),
            ("0px serif", Some("0px serif")),
            ("12.5px serif", Some("12.5px serif")),
            ("condensed 12px serif", Some("12px serif")),
            ("12px system-ui", Some("12px system-ui")),
            ("12px \"\"", Some("12px \"\"")),
            ("600 12px serif", Some("600 12px serif")),
            ("12px", None),
            ("12 px serif", None),
            ("", None),
            ("bad", None),
            ("inherit", None),
            ("-5px serif", None),
            ("8px Press Start 2P", None),
            ("12px var(--x)", None),
        ];
        for (input, expected) in cases {
            assert_eq!(text(input).as_deref(), *expected, "{input}");
        }
    }

    #[test]
    fn relative_sizes_follow_the_parent() {
        let mut parent = (*ComputedStyle::initial()).clone();
        parent.font_size = 30.0;
        let font = parse_canvas_font("2em serif", &parent).map(|f| f.size);
        assert_eq!(font, Some(60.0));
        let font = parse_canvas_font("bolder 10px serif", &parent).map(|f| f.weight);
        assert_eq!(font, Some(700.0));
    }
}
