//! Resolved values for `getComputedStyle` (CSSOM §9 "Resolved values",
//! <https://drafts.csswg.org/cssom/#resolved-values>, ADR 0028 section
//! 10): the computed values of a [`ComputedStyle`] serialized as Chromium
//! serializes them, with the values that layout resolves taken from the
//! used box of the element ([`UsedBox`], which the engine finds in the
//! fragment tree).
//!
//! Chromium's rules (measured with `tools/probes/web-computed-style.json`):
//! colors are `rgb()`/`rgba()` with `currentcolor` resolved; lengths are in
//! `px` with six significant digits; values from layout are in Chromium's
//! layout units (multiples of 1/64 px, truncated); `width`, `height`, the
//! margins and the paddings come from layout for elements with a box that
//! is not a part of an inline box; the insets of positioned boxes come from
//! layout (`auto` stays for sticky boxes); `transform` is a `matrix()` with
//! percentages resolved against the border box (`none` without a box);
//! `line-height` numbers are `px`; `min-width: auto` is `0px` except for
//! flex and grid items. Shorthands serialize from their longhands
//! (`shorthand.rs`).
//!
//! Deliberate departures (the values swb does not keep): the track sizes of
//! grid containers stay as specified (Chromium gives the used sizes);
//! `aspect-ratio` gives the ratio as one number over 1; `oblique` with an
//! angle, `cursor` images, `safe`/`unsafe` alignment and the alternative
//! text of `content` are lost; `-apple-system` and `BlinkMacSystemFont` are
//! `system-ui`; the auto margins of flex items in the main axis and of grid
//! items are `0px`.

mod effects;
pub(crate) mod initial;
mod longhand;
pub(crate) use longhand::lp as length_percentage_text;
mod shape;
mod shorthand;
#[cfg(test)]
mod tests;

use std::sync::LazyLock;

use crate::ComputedStyle;
use crate::values::Rgba;

use super::props::{Property, TABLE};

/// What layout gave the box of an element (or pseudo-element), for the
/// values that layout resolves. Lengths in CSS px.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsedBox {
    /// What kind of box it is.
    pub kind: BoxKind,
    /// The position of the border box relative to the origin of the
    /// containing block (`containing_block`).
    pub x: f32,
    /// See `x`.
    pub y: f32,
    /// The width of the border box.
    pub width: f32,
    /// The height of the border box.
    pub height: f32,
    /// The used paddings: top, right, bottom, left.
    pub padding: [f32; 4],
    /// The used border widths: top, right, bottom, left.
    pub border: [f32; 4],
    /// The width of the containing block: the content box of the parent
    /// box for boxes in flow, the padding box of the containing block for
    /// absolutely positioned boxes, the viewport for fixed ones.
    pub cb_width: f32,
    /// The height of the containing block.
    pub cb_height: f32,
    /// The size of the scrollport that a sticky box sticks in (the
    /// nearest scroll container's padding box, or the viewport).
    pub scrollport: (f32, f32),
    /// The page scale of the layout: its layout units are 1/64 device px
    /// (ADR 0063 section 5). The engine sets it from the layout's scale. A
    /// scale that is not usable counts as 1.
    pub scale: f32,
}

/// The kinds of boxes whose resolved values differ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoxKind {
    /// A part of an inline box: `width`, `height`, margins and paddings
    /// stay computed (Chromium resolves them only for boxes that are not
    /// inline).
    Inline,
    /// A block-level box in the flow of a block container.
    #[default]
    Block,
    /// A flex item; `row` if the main axis of the container is
    /// horizontal.
    FlexItem {
        /// The main axis is horizontal.
        row: bool,
    },
    /// A grid item.
    GridItem,
    /// An absolutely positioned box (`absolute` or `fixed`).
    Absolute,
    /// Any other box: floats, atomic inlines, table parts.
    Other,
}

/// The pseudo-element of a `getComputedStyle` call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PseudoElement {
    /// One that swb styles: `::before`, `::after`, `::marker`, `::backdrop`,
    /// `::placeholder`.
    Styled(crate::PseudoKind),
    /// One that Chromium knows and swb does not style (`::first-line`,
    /// `::selection`, ...): its style inherits from the
    /// element and has no box (departure: its rules do not apply).
    Unstyled,
}

impl PseudoElement {
    /// The kind of a styled pseudo-element.
    pub fn kind(self) -> Option<crate::PseudoKind> {
        match self {
            PseudoElement::Styled(kind) => Some(kind),
            PseudoElement::Unstyled => None,
        }
    }
}

/// What the resolved values of one element depend on.
#[derive(Clone, Copy, Debug)]
pub struct Resolver<'a> {
    /// The computed style of the element or pseudo-element.
    pub style: &'a ComputedStyle,
    /// The box from layout; `None` if the element has no box (`display:
    /// none` or `contents`, not rendered) or layout did not run.
    pub used: Option<&'a UsedBox>,
    /// The pseudo-element, if the style is one's (`content` differs).
    pub pseudo: Option<crate::PseudoKind>,
}

/// The value of `property` (any case; aliases, logical longhands,
/// shorthands and custom properties) as `getPropertyValue` of a computed
/// style declaration gives it, or the empty string for a property that swb
/// does not know.
pub fn resolved_value(property: &str, resolver: &Resolver<'_>) -> String {
    if property.starts_with("--") {
        return custom_value(property, resolver.style);
    }
    let name = property.to_ascii_lowercase();
    match canonical(&name) {
        Some(Canonical::Longhand(canonical)) => {
            let text = longhand::value(canonical, resolver);
            crate::properties::rare::legacy_page_break_text(&name, &text, true).unwrap_or(text)
        }
        Some(Canonical::Shorthand(name)) => shorthand::value(name, resolver),
        None if initial::knows(&name) => {
            initial::value(&name, resolver.style, &longhand::value("color", resolver))
                .unwrap_or_default()
        }
        None => String::new(),
    }
}

/// The computed value of `property` as `commitStyles()` writes it and as a
/// transition's keyframes give it: as [`resolved_value`] without a box, but
/// `transform` keeps its functions (measured in Chromium 148:
/// `translateX(10%)`, not a matrix).
pub fn committed_value(
    property: &str,
    style: &ComputedStyle,
    pseudo: Option<crate::PseudoKind>,
) -> String {
    if property == "transform"
        && let Some(text) = longhand::transform_functions(style)
    {
        return text;
    }
    resolved_value(
        property,
        &Resolver {
            style,
            used: None,
            pseudo,
        },
    )
}

/// The resolved `transform` of an element inside inline SVG, which has no
/// CSS box: a `matrix()` of its transform (percentages of a zero box), as
/// Chromium 148 gives it (measured: an SVG element with a `transform`
/// attribute or a running `animateTransform` reads `matrix(...)`, cases
/// `transform-*` of `tools/probes/smil.json`), or `none`.
pub fn svg_transform(style: &ComputedStyle) -> String {
    longhand::transform_of(style, (0.0, 0.0))
}

/// The computed value of an SVG geometry property (`x`, `width`, `r`, ...)
/// from the text of its attribute, as Chromium 148 gives it (measured,
/// cases `type-length-*` of `tools/probes/smil.json`): a number or a length
/// in px with six significant digits (`em` and `ex` with `font_size`), a
/// percentage as it is; a negative size (`non_negative`) is 0 (measured:
/// `animate-negative-width`). `None` if `text` is not a length.
pub fn svg_geometry_value(text: &str, font_size: f32, non_negative: bool) -> Option<String> {
    let text = text.trim_matches(swb_dom::is_html_whitespace);
    let end = text
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || ((c == '-' || c == '+') && i == 0)))
        .map_or(text.len(), |(i, _)| i);
    let (number, unit) = text.split_at(end);
    let value: f64 = number.parse().ok().filter(|v: &f64| v.is_finite())?;
    let value = if non_negative { value.max(0.0) } else { value };
    let em = f64::from(font_size);
    let px = match unit.to_ascii_lowercase().as_str() {
        "%" => return Some(format!("{}%", super::value::format_number(value))),
        "" | "px" => value,
        "em" => value * em,
        "ex" => value * em / 2.0,
        "in" => value * 96.0,
        "cm" => value * 96.0 / 2.54,
        "mm" => value * 96.0 / 25.4,
        "pt" => value * 96.0 / 72.0,
        "pc" => value * 16.0,
        _ => return None,
    };
    Some(format!("{}px", super::value::format_number(px)))
}

/// True if the value of `property` can depend on layout (so a query needs
/// the layout of the document, not only the styles).
pub fn needs_layout(property: &str) -> bool {
    let name = property.to_ascii_lowercase();
    match canonical(&name) {
        Some(Canonical::Longhand(name)) => longhand::needs_layout(name),
        Some(Canonical::Shorthand(name)) => shorthand::needs_layout(name),
        None => false,
    }
}

/// The longhands that a computed style declaration lists (`length`,
/// `item()`), in Chromium's order: the standard names in alphabetical
/// order, then the `-webkit-` names. The custom properties of the element
/// follow them (Chromium lists them last).
pub fn property_names() -> &'static [&'static str] {
    &NAMES
}

static NAMES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut names: Vec<&'static str> = TABLE.longhands.iter().map(|l| l.name).collect();
    names.sort_by_key(|n| (n.starts_with('-'), *n));
    names.dedup();
    names
});

/// A property name, after its aliases.
enum Canonical {
    Longhand(&'static str),
    Shorthand(&'static str),
}

/// The canonical name of the property `name` (lower case): that of an alias
/// (`-webkit-transform`) is another one.
pub(crate) fn canonical_name(name: &str) -> Option<&'static str> {
    match canonical(name)? {
        Canonical::Longhand(name) | Canonical::Shorthand(name) => Some(name),
    }
}

fn canonical(name: &str) -> Option<Canonical> {
    let table = &*TABLE;
    match table.lookup(name) {
        Some(Property::Longhand(i)) => Some(Canonical::Longhand(table.longhand_name(i))),
        Some(Property::Shorthand(i)) => table.shorthand(i).map(|s| Canonical::Shorthand(s.name)),
        // The longhands that only shorthands set, and `border-image`
        // (swb does not parse it: its value is always the initial one).
        None => match table.longhand(name) {
            Some(i) => Some(Canonical::Longhand(table.longhand_name(i))),
            None => (name == "border-image").then_some(Canonical::Shorthand("border-image")),
        },
    }
}

/// The value of a custom property: its tokens as written, without the
/// white space around them (Chromium keeps runs of white space inside;
/// swb's tokens have them collapsed).
fn custom_value(name: &str, style: &ComputedStyle) -> String {
    let Some(value) = style
        .custom_properties
        .as_ref()
        .and_then(|props| props.get(name))
    else {
        return String::new();
    };
    swb_css::serialize_component_values(value)
        .trim_matches(|c: char| c.is_ascii_whitespace())
        .to_owned()
}

/// The names of the custom properties of `style`, sorted (Chromium lists
/// them after the other properties).
pub fn custom_property_names(style: &ComputedStyle) -> Vec<String> {
    let mut names: Vec<String> = style
        .custom_properties
        .as_ref()
        .map(|props| props.names().into_iter().map(ToString::to_string).collect())
        .unwrap_or_default();
    names.sort_unstable();
    names
}

// ----- Number forms -----

/// A number as Chromium writes it (six significant digits).
fn number(value: f32) -> String {
    super::value::format_number(f64::from(value))
}

/// A computed length.
fn px(value: f32) -> String {
    format!("{}px", number(value))
}

/// The largest value of Chromium's layout units, (2^31 - 1) / 64.
const LAYOUT_MAX: f64 = 33_554_431.984_375;

/// A length from layout, in Chromium's layout units at the page scale
/// `scale` (see [`layout_unit`]).
fn layout_px(value: f32, scale: f32) -> String {
    format!(
        "{}px",
        super::value::format_number(snap(f64::from(value), scale))
    )
}

/// `value` in Chromium's layout units at the page scale `scale`: a
/// multiple of 1/64 device px (1/(64 × `scale`) CSS px; ADR 0063 section
/// 5), truncated, within the range of those units. A value within 1/100 of
/// a unit of a multiple is that multiple: swb lays out in `f32`, so a value
/// that is exact in Chromium's units can come out just below it. The
/// geometry of scripts (`getBoundingClientRect`, `offsetWidth`) uses it
/// too. A scale that is not finite or not above 0 counts as 1.
pub fn layout_unit(value: f64, scale: f32) -> f64 {
    snap(value, scale)
}

/// `value` in layout units (see [`layout_unit`]).
fn snap(value: f64, scale: f32) -> f64 {
    let scale = f64::from(crate::sane_scale(scale));
    let per_px = 64.0 * scale;
    let units = value * per_px;
    let near = units.round();
    let units = if (units - near).abs() < 0.01 {
        near
    } else {
        units.trunc()
    };
    (units / per_px).clamp(-(LAYOUT_MAX + 1.0 / 64.0) / scale, LAYOUT_MAX / scale)
}

/// A color.
fn rgba(c: Rgba) -> String {
    let mut out = String::new();
    super::value::write_rgba(c, &mut out);
    out
}
