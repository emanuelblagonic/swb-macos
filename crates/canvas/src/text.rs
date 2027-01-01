//! Text of the 2D context (ADR 0051 section 13, ADR 0071; HTML "text styles"
//! and "drawing text to the bitmap",
//! <https://html.spec.whatwg.org/multipage/canvas.html#text-styles>): the
//! state (`font`, `textAlign`, `textBaseline`, `direction` and the styles of
//! ADR 0071: spacing, kerning, stretch, caps, rendering, language),
//! `fillText` and `strokeText`.
//!
//! The text is shaped with swb's text stack ([`swb_text::FontContext`]:
//! font matching with the document's web faces and the system fallback,
//! itemization, shaping), so the canvas has the glyphs and advances that
//! HTML text has. The rules are Chromium's, measured (the cases `text-*` and
//! `font-*` of `tools/probes/canvas-2d.json`): the x position is not rounded
//! (the glyph masks are placed on quarter pixels, as the page's text is);
//! the baseline is rounded half up in device space; a newline or tab is a
//! space; a `maxWidth` narrower than the text compresses it horizontally; 0
//! or less draws nothing; the text is drawn in the fill style with the
//! global alpha, the composite operation and the clip as any shape.
//!
//! Under a transform that only translates or scales evenly the glyphs are
//! the masks of the font at the device size (crisp for a bitmap font); under
//! any other transform, a compression by `maxWidth` or a huge size, they are
//! the outlines of the glyphs filled as a path. `strokeText` strokes the
//! same outlines with the stroke style and the line styles.

use std::rc::Rc;
use std::sync::Arc;

use swb_text::{
    FamilyName, Feature, FontContext, FontId, FontQuery, FontStyle, GenericFamily, GlyphId,
    GlyphMask, OutlineSegment, ShapeOptions, Smoothing, UnitRatios,
};

use crate::coverage::{Coverage, Shape};
use crate::layer::Extent;
use crate::path::{Path, Pt};
use crate::raster::FillRule;
use crate::{Canvas, Composite, DrawState, Matrix};

/// The work of shaping and placing one character, in solid pixels (about
/// 70 ns).
const CHAR_WORK: u64 = 24;

/// The work of one point of a glyph outline that a draw turns into path
/// points.
const OUTLINE_POINT_WORK: u64 = 8;

/// The largest device size at which the masks of the font are used; larger
/// glyphs are drawn from their outlines (a mask has at most 4,096 pixels a
/// side).
const MAX_MASK_SIZE: f64 = 2048.0;

/// One family of a `font` value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Family {
    /// A family name.
    Named(Arc<str>),
    /// A generic family.
    Generic(GenericFamily),
}

/// The `font-style` of a `font` value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slant {
    /// `normal`.
    Normal,
    /// `italic`.
    Italic,
    /// `oblique`.
    Oblique,
}

/// The value of `font`: what selects and sizes the font.
#[derive(Clone, Debug, PartialEq)]
pub struct FontSpec {
    /// `font-style`.
    pub slant: Slant,
    /// `font-variant: small-caps` (parsed, not drawn).
    pub small_caps: bool,
    /// `font-weight`.
    pub weight: f32,
    /// `font-stretch` in percent.
    pub stretch: f32,
    /// The size in px.
    pub size: f32,
    /// The families, in order.
    pub families: Vec<Family>,
    /// What the getter of `font` returns.
    pub text: String,
}

impl FontSpec {
    /// The initial `font`: `10px sans-serif`.
    pub fn initial() -> FontSpec {
        FontSpec {
            slant: Slant::Normal,
            small_caps: false,
            weight: 400.0,
            stretch: 100.0,
            size: 10.0,
            families: vec![Family::Generic(GenericFamily::SansSerif)],
            text: "10px sans-serif".to_owned(),
        }
    }

    /// Runs `f` with the query of the text crate for this font.
    pub fn with_query<R>(&self, f: impl FnOnce(&FontQuery<'_>) -> R) -> R {
        let names: Vec<FamilyName<'_>> = self
            .families
            .iter()
            .map(|family| match family {
                Family::Named(name) => FamilyName::Named(name),
                Family::Generic(generic) => FamilyName::Generic(*generic),
            })
            .collect();
        let query = FontQuery {
            families: &names,
            weight: self.weight,
            style: match self.slant {
                Slant::Normal => FontStyle::Normal,
                Slant::Italic => FontStyle::Italic,
                Slant::Oblique => FontStyle::Oblique,
            },
            stretch: self.stretch,
            variations: &[],
            size: Some(self.size),
            language: None,
        };
        f(&query)
    }
}

/// `textAlign`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    /// `start` (the default).
    #[default]
    Start,
    /// `end`.
    End,
    /// `left`.
    Left,
    /// `right`.
    Right,
    /// `center`.
    Center,
}

impl TextAlign {
    /// The value of a name; `None` for other strings (case matters).
    pub fn from_name(name: &str) -> Option<TextAlign> {
        Some(match name {
            "start" => TextAlign::Start,
            "end" => TextAlign::End,
            "left" => TextAlign::Left,
            "right" => TextAlign::Right,
            "center" => TextAlign::Center,
            _ => return None,
        })
    }

    /// The name.
    pub fn name(self) -> &'static str {
        match self {
            TextAlign::Start => "start",
            TextAlign::End => "end",
            TextAlign::Left => "left",
            TextAlign::Right => "right",
            TextAlign::Center => "center",
        }
    }
}

/// `textBaseline`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextBaseline {
    /// `top`.
    Top,
    /// `hanging`.
    Hanging,
    /// `middle`.
    Middle,
    /// `alphabetic` (the default).
    #[default]
    Alphabetic,
    /// `ideographic`.
    Ideographic,
    /// `bottom`.
    Bottom,
}

impl TextBaseline {
    /// The value of a name; `None` for other strings (case matters).
    pub fn from_name(name: &str) -> Option<TextBaseline> {
        Some(match name {
            "top" => TextBaseline::Top,
            "hanging" => TextBaseline::Hanging,
            "middle" => TextBaseline::Middle,
            "alphabetic" => TextBaseline::Alphabetic,
            "ideographic" => TextBaseline::Ideographic,
            "bottom" => TextBaseline::Bottom,
            _ => return None,
        })
    }

    /// The name.
    pub fn name(self) -> &'static str {
        match self {
            TextBaseline::Top => "top",
            TextBaseline::Hanging => "hanging",
            TextBaseline::Middle => "middle",
            TextBaseline::Alphabetic => "alphabetic",
            TextBaseline::Ideographic => "ideographic",
            TextBaseline::Bottom => "bottom",
        }
    }

    /// The distance from the alignment point at `y` down to the alphabetic
    /// baseline of the text (the y of the baseline is `y` plus this).
    /// Measured in Chromium 148 (the cases `tm-baselines` of
    /// `tools/probes/canvas-2d-text-paths.json`): `top` is the top of the em
    /// box, `bottom` its bottom (`size` lower), `middle` its middle; the em
    /// box takes the OS/2 typographic ascent and descent as its proportions
    /// (`em_top` = `size * typoAscent / (typoAscent + typoDescent)`, in
    /// 1/64 px); `hanging` is 0.8 of the font's ascent and `ideographic` the
    /// font's descent above the point (the ascent and descent rounded as the
    /// page's line boxes round them).
    fn offset(self, metrics: &BoxMetrics, size: f64) -> f64 {
        match self {
            TextBaseline::Top => metrics.em_top,
            TextBaseline::Hanging => metrics.hanging(),
            TextBaseline::Middle => metrics.em_top - size / 2.0,
            TextBaseline::Alphabetic => 0.0,
            TextBaseline::Ideographic => -metrics.descent,
            TextBaseline::Bottom => metrics.em_top - size,
        }
    }
}

/// The vertical metrics of the primary font that the baselines and
/// `measureText` use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BoxMetrics {
    /// The ascent in whole px.
    pub(crate) ascent: f64,
    /// The descent in whole px.
    pub(crate) descent: f64,
    /// The ascent of the font box of `measureText`: that of a line box, which
    /// on macOS makes some families taller. The `textBaseline` of a call does
    /// not use it.
    pub(crate) box_ascent: f64,
    /// The distance from the alphabetic baseline up to the top of the em
    /// box.
    pub(crate) em_top: f64,
}

impl BoxMetrics {
    /// The distance from the alphabetic baseline up to the hanging baseline:
    /// 0.8 of the ascent, in `f32` as measured in Chromium 148.
    pub(crate) fn hanging(&self) -> f64 {
        f64::from((self.ascent * 0.8) as f32)
    }

    /// The metrics of a font at `size`.
    fn new(metrics: &swb_text::FontMetrics, size: f32) -> BoxMetrics {
        let (ascent, descent) = (metrics.ascent.round(), metrics.descent.round());
        let (typo_a, typo_d) = (metrics.typo_ascent, metrics.typo_descent);
        let total = typo_a + typo_d;
        let em_top = if total > 0.0 && typo_a >= 0.0 && typo_d >= 0.0 {
            // Chromium keeps the em box in 1/64 px.
            (f64::from(size) * f64::from(typo_a / total) * 64.0).round() / 64.0
        } else {
            f64::from(size) * f64::from(ascent / (ascent + descent).max(1.0))
        };
        BoxMetrics {
            ascent: f64::from(ascent),
            descent: f64::from(descent),
            box_ascent: f64::from(metrics.line_ascent()),
            em_top,
        }
    }
}

/// `direction`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextDirection {
    /// `ltr`.
    Ltr,
    /// `rtl`.
    Rtl,
    /// `inherit`: the canvas element's `direction` (the default; the getter
    /// reads back the element's direction, measured in Chromium 148).
    #[default]
    Inherit,
}

impl TextDirection {
    /// The value of a name; `None` for other strings (case matters).
    pub fn from_name(name: &str) -> Option<TextDirection> {
        Some(match name {
            "ltr" => TextDirection::Ltr,
            "rtl" => TextDirection::Rtl,
            "inherit" => TextDirection::Inherit,
            _ => return None,
        })
    }

    /// The name.
    pub fn name(self) -> &'static str {
        match self {
            TextDirection::Ltr => "ltr",
            TextDirection::Rtl => "rtl",
            TextDirection::Inherit => "inherit",
        }
    }
}

/// A unit of `letterSpacing` and `wordSpacing`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LengthUnit {
    /// `px` (the default).
    #[default]
    Px,
    /// `pt`.
    Pt,
    /// `pc`.
    Pc,
    /// `in`.
    In,
    /// `cm`.
    Cm,
    /// `mm`.
    Mm,
    /// `q`.
    Q,
    /// `em`: of the context's font.
    Em,
    /// `ex`: half of the font size (an approximation).
    Ex,
    /// `ch`: half of the font size (an approximation).
    Ch,
    /// `rem`: 16 px.
    Rem,
    /// A unit that Chromium accepts and that swb cannot resolve (`vw`,
    /// `lh`, `cqw` and the other viewport, container and font-relative
    /// units): kept for the getter, 0 px when used. Index into
    /// [`OTHER_UNITS`].
    Other(u8),
}

/// The units and their names and sizes in px (`em`, `ex`, `ch` and the
/// units of [`OTHER_UNITS`] are relative).
const UNITS: [(&str, LengthUnit, f64); 11] = [
    ("px", LengthUnit::Px, 1.0),
    ("pt", LengthUnit::Pt, 96.0 / 72.0),
    ("pc", LengthUnit::Pc, 16.0),
    ("in", LengthUnit::In, 96.0),
    ("cm", LengthUnit::Cm, 96.0 / 2.54),
    ("mm", LengthUnit::Mm, 96.0 / 25.4),
    ("q", LengthUnit::Q, 96.0 / 101.6),
    ("em", LengthUnit::Em, 0.0),
    ("ex", LengthUnit::Ex, 0.0),
    ("ch", LengthUnit::Ch, 0.0),
    ("rem", LengthUnit::Rem, 16.0),
];

/// The units that Chromium 148 accepts for `letterSpacing` and that need the
/// viewport, a container or the line height (measured; see
/// [`LengthUnit::Other`]).
const OTHER_UNITS: [&str; 38] = [
    "vw", "vh", "vi", "vb", "vmin", "vmax", "svw", "svh", "svi", "svb", "svmin", "svmax", "lvw",
    "lvh", "lvi", "lvb", "lvmin", "lvmax", "dvw", "dvh", "dvi", "dvb", "dvmin", "dvmax", "cqw",
    "cqh", "cqi", "cqb", "cqmin", "cqmax", "lh", "rlh", "cap", "ic", "rex", "rch", "rcap", "ric",
];

/// A CSS length (no `calc()`), as `letterSpacing` and `wordSpacing` take it:
/// a number with a unit (a `0` without one is not valid).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Length {
    /// The number.
    pub value: f64,
    /// The unit.
    pub unit: LengthUnit,
}

impl Length {
    /// The length of the string, or `None` for a string that is not one
    /// (measured: no space around it, no unit-less number, no `calc()`; the
    /// number is a CSS number with an optional exponent; a unit in any
    /// case; the value is clamped to the range of `f32`).
    pub fn parse(text: &str) -> Option<Length> {
        let text = strip_comments(text);
        let number_end = number_end(text)?;
        let (number, unit) = text.split_at(number_end);
        let value = number.parse::<f64>().ok()?;
        let unit = if let Some(u) = UNITS.iter().find(|u| u.0.eq_ignore_ascii_case(unit)) {
            u.1
        } else {
            let index = OTHER_UNITS
                .iter()
                .position(|name| name.eq_ignore_ascii_case(unit))?;
            LengthUnit::Other(u8::try_from(index).ok()?)
        };
        let max = f64::from(f32::MAX);
        Some(Length {
            value: value.clamp(-max, max),
            unit,
        })
    }

    /// The string that the getter returns: the number with at most 6
    /// significant digits and the unit.
    pub fn text(self) -> String {
        let name = match self.unit {
            LengthUnit::Other(i) => OTHER_UNITS.get(usize::from(i)).copied().unwrap_or("px"),
            unit => UNITS.iter().find(|u| u.1 == unit).map_or("px", |u| u.0),
        };
        format!("{}{name}", format_number(self.value))
    }

    /// The length in canvas pixels for a font of `size` px; `ratios` are the
    /// x-height and the advance of "0" of the font (the units `ex` and `ch`).
    pub(crate) fn to_px(self, size: f64, ratios: UnitRatios) -> f32 {
        let factor = match self.unit {
            LengthUnit::Em => size,
            LengthUnit::Ex => size * f64::from(ratios.ex),
            LengthUnit::Ch => size * f64::from(ratios.ch),
            LengthUnit::Other(_) => 0.0,
            unit => UNITS.iter().find(|u| u.1 == unit).map_or(1.0, |u| u.2),
        };
        ((self.value * factor) as f32).clamp(-1e6, 1e6)
    }
}

/// `text` without a CSS comment at its start or end.
fn strip_comments(mut text: &str) -> &str {
    while let Some(rest) = text.strip_prefix("/*") {
        match rest.find("*/") {
            Some(end) => text = &rest[end + 2..],
            None => return text,
        }
    }
    while text.ends_with("*/") {
        match text[..text.len() - 2].rfind("/*") {
            Some(start) => text = &text[..start],
            None => break,
        }
    }
    text
}

/// The end of the number at the start of `text` (CSS number: sign, digits
/// with an optional fraction, optional exponent); `None` if it has no
/// digits, ends in a dot or starts with another character.
fn number_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let digits = |i: &mut usize| {
        let start = *i;
        while bytes.get(*i).is_some_and(u8::is_ascii_digit) {
            *i += 1;
        }
        *i > start
    };
    let whole = digits(&mut i);
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        if !digits(&mut i) {
            return None;
        }
    } else if !whole {
        return None;
    }
    // An exponent only if digits follow (`1em` is not `1e` and `m`).
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(bytes.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if bytes.get(j).is_some_and(u8::is_ascii_digit) {
            i = j;
            digits(&mut i);
        }
    }
    Some(i)
}

/// A number as Chromium serializes a CSS number: 6 significant digits
/// without trailing zeros, `1.00000e+8` for 1e6 and above and `1.00000e-7`
/// below 1e-6.
fn format_number(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    if value.abs() >= 1e6 || value.abs() < 1e-6 {
        let text = format!("{value:.5e}");
        // Rust writes `1.00000e8`; CSS writes `1.00000e+8`.
        return match text.split_once('e') {
            Some((mantissa, exponent)) if !exponent.starts_with('-') => {
                format!("{mantissa}e+{exponent}")
            }
            _ => text,
        };
    }
    let digits = 5 - value.abs().log10().floor().clamp(-20.0, 5.0) as i32;
    let text = format!("{:.*}", digits.clamp(0, 25) as usize, value);
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// A list of keywords of an attribute.
macro_rules! keywords {
    ($(#[$doc:meta])* $name:ident { $first:ident = $first_name:literal, $($variant:ident = $text:literal),* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $name {
            #[default]
            #[doc = $first_name]
            $first,
            $(#[doc = $text] $variant),*
        }

        impl $name {
            /// The value of a name; `None` for other strings (case matters).
            pub fn from_name(name: &str) -> Option<$name> {
                Some(match name {
                    $first_name => $name::$first,
                    $($text => $name::$variant,)*
                    _ => return None,
                })
            }

            /// The name.
            pub fn name(self) -> &'static str {
                match self {
                    $name::$first => $first_name,
                    $($name::$variant => $text),*
                }
            }
        }
    };
}

keywords!(
    /// `fontKerning`.
    FontKerning { Auto = "auto", Normal = "normal", None = "none" }
);
keywords!(
    /// `fontVariantCaps`.
    FontCaps {
        Normal = "normal",
        SmallCaps = "small-caps",
        AllSmallCaps = "all-small-caps",
        PetiteCaps = "petite-caps",
        AllPetiteCaps = "all-petite-caps",
        Unicase = "unicase",
        TitlingCaps = "titling-caps"
    }
);
keywords!(
    /// `textRendering`.
    TextRendering {
        Auto = "auto",
        OptimizeSpeed = "optimizeSpeed",
        OptimizeLegibility = "optimizeLegibility",
        GeometricPrecision = "geometricPrecision"
    }
);
keywords!(
    /// `fontStretch`.
    FontStretch {
        Normal = "normal",
        UltraCondensed = "ultra-condensed",
        ExtraCondensed = "extra-condensed",
        Condensed = "condensed",
        SemiCondensed = "semi-condensed",
        SemiExpanded = "semi-expanded",
        Expanded = "expanded",
        ExtraExpanded = "extra-expanded",
        UltraExpanded = "ultra-expanded"
    }
);

impl FontStretch {
    /// The `font-stretch` percent of the keyword.
    pub fn percent(self) -> f32 {
        match self {
            FontStretch::UltraCondensed => 50.0,
            FontStretch::ExtraCondensed => 62.5,
            FontStretch::Condensed => 75.0,
            FontStretch::SemiCondensed => 87.5,
            FontStretch::Normal => 100.0,
            FontStretch::SemiExpanded => 112.5,
            FontStretch::Expanded => 125.0,
            FontStretch::ExtraExpanded => 150.0,
            FontStretch::UltraExpanded => 200.0,
        }
    }

    /// The keyword of a percent that a keyword gives, `Normal` for another.
    pub fn from_percent(percent: f32) -> FontStretch {
        [
            FontStretch::UltraCondensed,
            FontStretch::ExtraCondensed,
            FontStretch::Condensed,
            FontStretch::SemiCondensed,
            FontStretch::SemiExpanded,
            FontStretch::Expanded,
            FontStretch::ExtraExpanded,
            FontStretch::UltraExpanded,
        ]
        .into_iter()
        .find(|s| (s.percent() - percent).abs() < 0.01)
        .unwrap_or(FontStretch::Normal)
    }
}

/// The text styles beyond `font`, alignment and baseline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextStyle {
    /// `letterSpacing`.
    pub letter_spacing: Length,
    /// `wordSpacing`.
    pub word_spacing: Length,
    /// `fontKerning`.
    pub kerning: FontKerning,
    /// `fontStretch` (the `font` setter sets it from its value).
    pub stretch: FontStretch,
    /// `fontVariantCaps` (the `font` setter sets it from its value).
    pub caps: FontCaps,
    /// `textRendering`.
    pub rendering: TextRendering,
    /// `lang`; `None` is `inherit`.
    pub lang: Option<Rc<str>>,
}

/// The text part of the drawing state.
#[derive(Clone, Debug, PartialEq)]
pub struct TextState {
    /// `font`.
    pub font: Rc<FontSpec>,
    /// `textAlign`.
    pub align: TextAlign,
    /// `textBaseline`.
    pub baseline: TextBaseline,
    /// `direction`.
    pub direction: TextDirection,
    /// The other text styles.
    pub style: TextStyle,
}

impl Default for TextState {
    fn default() -> TextState {
        TextState {
            font: Rc::new(FontSpec::initial()),
            align: TextAlign::Start,
            baseline: TextBaseline::Alphabetic,
            direction: TextDirection::Inherit,
            style: TextStyle::default(),
        }
    }
}

impl TextState {
    /// Sets `font`. HTML: the `font` attribute also sets `fontStretch` and
    /// `fontVariantCaps` to the values of the shorthand (measured).
    pub fn set_font(&mut self, font: Rc<FontSpec>) {
        self.style.stretch = FontStretch::from_percent(font.stretch);
        self.style.caps = if font.small_caps {
            FontCaps::SmallCaps
        } else {
            FontCaps::Normal
        };
        self.font = font;
    }

    /// The value of the `font` attribute: the font's text with `small-caps`
    /// as `fontVariantCaps` says (measured: no other caps value and no
    /// stretch appear in it).
    pub fn font_text(&self) -> String {
        let wanted = self.style.caps == FontCaps::SmallCaps;
        if wanted == self.font.small_caps {
            return self.font.text.clone();
        }
        // The serialization is `[italic] [weight] [small-caps] size
        // family`: find the place of `small-caps` after the first two.
        let text = &self.font.text;
        let mut at = 0;
        let mut rest = text.as_str();
        let skip = |rest: &mut &str, at: &mut usize, is_token: &dyn Fn(&str) -> bool| {
            if let Some((token, tail)) = rest.split_once(' ')
                && is_token(token)
            {
                *at += token.len() + 1;
                *rest = tail;
            }
        };
        skip(&mut rest, &mut at, &|t| t == "italic");
        skip(&mut rest, &mut at, &|t| {
            t == "bold" || (!t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
        });
        let (head, tail) = text.split_at(at);
        let tail = tail.strip_prefix("small-caps ").unwrap_or(tail);
        if wanted {
            format!("{head}small-caps {tail}")
        } else {
            format!("{head}{tail}")
        }
    }
}

/// The size of synthesized small capitals relative to the font size
/// (Chromium, measured: the small size is the font size times 0.7, rounded
/// to whole px: `abc` in small caps of 24 px Liberation Serif is as wide as
/// `ABC` at 17 px).
const SMALL_CAPS_SCALE: f32 = 0.7;

/// One positioned glyph, relative to the pen at the start of the text on the
/// baseline (y down).
pub(crate) struct Glyph {
    pub(crate) id: GlyphId,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// The glyphs of one font at one size.
pub(crate) struct Run {
    pub(crate) font: FontId,
    pub(crate) size: f32,
    pub(crate) glyphs: Vec<Glyph>,
}

/// Shaped text.
pub(crate) struct Laid {
    pub(crate) advance: f32,
    pub(crate) metrics: BoxMetrics,
    pub(crate) runs: Vec<Run>,
}

/// How a font without the OpenType feature of a caps value gets its look
/// (Chromium, measured): `small-caps` and `petite-caps` draw the lower case
/// as upper case of the small size; `all-small-caps` and `all-petite-caps`
/// draw every character so (spaces too); `unicase` draws everything that is
/// not lower case in the small size, in its own case.
fn is_small(c: char, caps: FontCaps) -> bool {
    match caps {
        FontCaps::SmallCaps | FontCaps::PetiteCaps => c.is_lowercase(),
        FontCaps::AllSmallCaps | FontCaps::AllPetiteCaps => true,
        FontCaps::Unicase => !c.is_lowercase(),
        FontCaps::Normal | FontCaps::TitlingCaps => false,
    }
}

/// The parts of `text` that are shaped on their own, with the font size
/// factor of each: the text as it is, or for synthesized caps the runs of
/// characters that [`is_small`] says in upper case (`unicase` keeps their
/// case) at the small size.
fn case_parts(text: &str, caps: FontCaps, synthesize: bool, size: f32) -> Vec<(String, f32)> {
    if !synthesize {
        return vec![(text.to_owned(), size)];
    }
    let small_size = (size * SMALL_CAPS_SCALE).round().max(1.0);
    let mut parts: Vec<(String, f32)> = Vec::new();
    for c in text.chars() {
        let small = is_small(c, caps);
        let run_size = if small { small_size } else { size };
        match parts.last() {
            Some((_, s)) if *s == run_size => {}
            _ => parts.push((String::new(), run_size)),
        }
        if let Some((part, _)) = parts.last_mut() {
            if small && caps != FontCaps::Unicase {
                part.extend(c.to_uppercase());
            } else {
                part.push(c);
            }
        }
    }
    parts
}

/// The OpenType features that a caps value turns on; the first tells
/// whether the font has the look.
fn caps_features(caps: FontCaps) -> &'static [[u8; 4]] {
    const SMALL: &[[u8; 4]] = &[*b"smcp"];
    const ALL_SMALL: &[[u8; 4]] = &[*b"smcp", *b"c2sc"];
    const PETITE: &[[u8; 4]] = &[*b"pcap"];
    const ALL_PETITE: &[[u8; 4]] = &[*b"pcap", *b"c2pc"];
    const UNICASE: &[[u8; 4]] = &[*b"unic"];
    const TITLING: &[[u8; 4]] = &[*b"titl"];
    match caps {
        FontCaps::Normal => &[],
        FontCaps::SmallCaps => SMALL,
        FontCaps::AllSmallCaps => ALL_SMALL,
        FontCaps::PetiteCaps => PETITE,
        FontCaps::AllPetiteCaps => ALL_PETITE,
        FontCaps::Unicase => UNICASE,
        FontCaps::TitlingCaps => TITLING,
    }
}

/// The OpenType features of the styles.
fn features(style: &TextStyle, caps: FontCaps) -> Vec<Feature> {
    let mut features = Vec::new();
    let mut set = |tag: &[u8; 4], value: u32| features.push(Feature { tag: *tag, value });
    if style.kerning == FontKerning::None {
        set(b"kern", 0);
    }
    // Spacing between letters turns off the common ligatures (CSS Text 3).
    if style.letter_spacing.value != 0.0 {
        set(b"liga", 0);
        set(b"clig", 0);
    }
    for tag in caps_features(caps) {
        set(tag, 1);
    }
    features
}

/// True for the characters that `wordSpacing` widens (CSS Text 3 "word
/// separator": space, no-break space and a few script-specific ones).
fn is_word_separator(c: char) -> bool {
    matches!(
        c,
        '\u{20}' | '\u{a0}' | '\u{1361}' | '\u{10100}' | '\u{10101}' | '\u{1039f}' | '\u{1091f}'
    )
}

/// The pieces that the text is shaped in: each space alone and the stretches
/// between them, for the text of the default settings (Chromium shapes word
/// by word then, so that kerning never involves a space; measured:
/// `fontKerning = 'normal'` and `textRendering = 'optimizeLegibility'` shape
/// the whole text); the text as one piece otherwise.
fn pieces(text: &str, whole: bool) -> Vec<&str> {
    if whole || !text.contains(' ') {
        return vec![text];
    }
    let mut pieces = Vec::new();
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if c == ' ' {
            if start < i {
                pieces.push(&text[start..i]);
            }
            pieces.push(&text[i..=i]);
            start = i + 1;
        }
    }
    if start < text.len() {
        pieces.push(&text[start..]);
    }
    pieces
}

/// Shapes `text` in the font and styles of `state`: itemized by font (which
/// asks the font context for the web faces that the text needs), shaped run
/// by run. The ascent and descent are those of the primary font, rounded to
/// whole px as the page's line boxes round them.
pub(crate) fn lay_out(fonts: &mut FontContext, state: &TextState, text: &str) -> Laid {
    let style = &state.style;
    let mut spec = (*state.font).clone();
    spec.stretch = style.stretch.percent();
    let caps = style.caps;
    let size = spec.size;
    let whole = style.kerning == FontKerning::Normal
        || matches!(
            style.rendering,
            TextRendering::OptimizeLegibility | TextRendering::GeometricPrecision
        );
    spec.with_query(|query| {
        let items = fonts.itemize(text, query);
        let primary = fonts.select(query);
        let ratios = fonts.unit_ratios(query);
        let letter = style.letter_spacing.to_px(f64::from(size), ratios);
        let word = style.word_spacing.to_px(f64::from(size), ratios);
        let metrics = BoxMetrics::new(&fonts.metrics(primary, size), size);
        let synthesize = caps_features(caps)
            .first()
            .is_some_and(|tag| !fonts.has_feature(primary, *tag));
        let features = features(style, if synthesize { FontCaps::Normal } else { caps });
        let options = ShapeOptions {
            language: style.lang.as_deref(),
            features: &features,
            ..ShapeOptions::default()
        };
        let mut pen = 0.0f32;
        let mut runs = Vec::with_capacity(items.len());
        for item in items {
            let Some(item_text) = text.get(item.range.clone()) else {
                continue;
            };
            for (part, run_size) in case_parts(item_text, caps, synthesize, size) {
                let mut glyphs = Vec::new();
                for piece in pieces(&part, whole) {
                    let shaped = fonts.shape(item.font, run_size, piece, &options);
                    let mut x = pen;
                    for (i, g) in shaped.glyphs.iter().enumerate() {
                        glyphs.push(Glyph {
                            id: g.glyph,
                            x: x + g.x_offset,
                            y: -g.y_offset,
                        });
                        x += g.x_advance;
                        // The spacing follows the last glyph of a cluster.
                        let last = shaped
                            .glyphs
                            .get(i + 1)
                            .is_none_or(|n| n.cluster != g.cluster);
                        if last {
                            x += letter;
                            if piece
                                .get(g.cluster as usize..)
                                .and_then(|s| s.chars().next())
                                .is_some_and(is_word_separator)
                            {
                                x += word;
                            }
                        }
                    }
                    pen = x;
                }
                runs.push(Run {
                    font: item.font,
                    size: run_size,
                    glyphs,
                });
            }
        }
        Laid {
            advance: pen,
            metrics,
            runs,
        }
    })
}

/// Where the glyphs go: the origin of the pen in user space after the
/// alignment and the baseline, and the horizontal compression.
pub(crate) struct Placement {
    pub(crate) x: f64,
    pub(crate) baseline: f64,
    pub(crate) scale_x: f64,
}

/// `value` rounded half up.
fn half_up(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// The position of the glyph origin `x` in whole pixels and quarters, as the
/// page's text places it.
fn quarter_pixel(x: f32) -> (i64, u8) {
    let floor = x.floor();
    let quarters = ((x - floor) * 4.0).round();
    if quarters >= 4.0 {
        (floor as i64 + 1, 0)
    } else {
        (floor as i64, quarters as u8)
    }
}

/// A glyph mask placed on the bitmap.
struct Placed {
    left: i64,
    top: i64,
    mask: Arc<GlyphMask>,
}

impl Canvas {
    /// `fillText(text, x, y, maxWidth)`: the text in the fill style at
    /// `(x, y)` with the alignment and baseline of the state. `max_width` is
    /// the optional fourth argument. `inherited_rtl` is the canvas element's
    /// `direction` (for `direction = 'inherit'`). Nothing is drawn for a
    /// position that is not finite, a `max_width` that is not a positive
    /// finite number, an empty text, a singular matrix or a task whose work
    /// is used up.
    pub fn fill_text(
        &mut self,
        fonts: &mut FontContext,
        text: &str,
        x: f64,
        y: f64,
        max_width: Option<f64>,
        inherited_rtl: bool,
    ) {
        if self.has_effects() {
            let extent = self.text_extent(fonts, text, (x, y), max_width, inherited_rtl);
            self.with_effects(extent, false, &mut |c| {
                c.fill_text(fonts, text, x, y, max_width, inherited_rtl);
            });
            return;
        }
        let Some((laid, placement)) =
            self.place_text(fonts, text, (x, y), max_width, inherited_rtl)
        else {
            return;
        };
        let pictures = laid.runs.iter().any(|run| fonts.has_pictures(run.font));
        if pictures && self.state.composite != Composite::SourceOver {
            self.draw_in_layer(|layer| layer.draw_laid(fonts, &laid, &placement));
        } else {
            self.draw_laid(fonts, &laid, &placement);
        }
    }

    /// `strokeText(text, x, y, maxWidth)`: the outlines of the glyphs
    /// stroked with the stroke style and the line styles. Positions, the
    /// compression by `maxWidth` and the checks are those of
    /// [`Canvas::fill_text`].
    pub fn stroke_text(
        &mut self,
        fonts: &mut FontContext,
        text: &str,
        x: f64,
        y: f64,
        max_width: Option<f64>,
        inherited_rtl: bool,
    ) {
        if self.has_effects() {
            let extent = self.text_extent(fonts, text, (x, y), max_width, inherited_rtl);
            let extent = self.stroked(extent);
            self.with_effects(extent, false, &mut |c| {
                c.stroke_text(fonts, text, x, y, max_width, inherited_rtl);
            });
            return;
        }
        let Some((laid, placement)) =
            self.place_text(fonts, text, (x, y), max_width, inherited_rtl)
        else {
            return;
        };
        // The compression by `maxWidth` is a scale of the drawing (Chromium,
        // measured): the pen is compressed with the text.
        let saved = self.state.transform;
        let compress = Matrix::new(
            placement.scale_x,
            0.0,
            0.0,
            1.0,
            placement.x * (1.0 - placement.scale_x),
            0.0,
        );
        self.state.transform = saved.then_before(&compress);
        let placement = Placement {
            scale_x: 1.0,
            ..placement
        };
        if let Some(path) = self.outline_path(fonts, &laid, &placement)
            && path.len() > 0
        {
            // A width of 1 is no hairline (as in `strokeRect`, measured).
            self.stroke_path(&path, true);
        }
        self.state.transform = saved;
    }

    /// The device bounds of the ink of a `fillText` call, `None` if it
    /// draws none.
    fn text_extent(
        &mut self,
        fonts: &mut FontContext,
        text: &str,
        at: (f64, f64),
        max_width: Option<f64>,
        inherited_rtl: bool,
    ) -> Option<Extent> {
        let (laid, placement) = self.place_text(fonts, text, at, max_width, inherited_rtl)?;
        let [x0, y0, x1, y1] = crate::measure::ink(fonts, &mut self.glyph_bounds, &laid)?;
        let x = |v: f32| placement.x + placement.scale_x * f64::from(v);
        let y = |v: f32| placement.baseline + f64::from(v);
        self.rect_extent(x(x0), y(y0), x(x1) - x(x0), y(y1) - y(y0))
    }

    /// Where the glyphs of `text` go, or `None` if nothing is drawn.
    fn place_text(
        &mut self,
        fonts: &mut FontContext,
        text: &str,
        (x, y): (f64, f64),
        max_width: Option<f64>,
        inherited_rtl: bool,
    ) -> Option<(Laid, Placement)> {
        if !(x.is_finite() && y.is_finite()) {
            return None;
        }
        if max_width.is_some_and(|w| !(w.is_finite() && w > 0.0)) {
            return None;
        }
        let m = self.state.transform;
        if m.is_singular() || self.bitmap.is_none() || self.budget.exhausted() {
            return None;
        }
        let text = prepare(text);
        if text.is_empty() || !self.charge_text(&text) {
            return None;
        }
        let state = self.state.text.clone();
        let laid = lay_out(fonts, &state, &text);
        if laid.runs.is_empty() {
            return None;
        }
        let rtl = is_rtl(state.direction, inherited_rtl);
        let advance = f64::from(laid.advance);
        let scale_x = match max_width {
            Some(w) if advance > w => w / advance,
            _ => 1.0,
        };
        let width = advance * scale_x;
        let fraction = align_fraction(state.align, rtl);
        let baseline = y + baseline_offset(&state, &laid.metrics);
        let placement = Placement {
            x: x - width * fraction,
            baseline,
            scale_x,
        };
        Some((laid, placement))
    }

    /// Counts the work of shaping `text`; false if it does not fit.
    pub(crate) fn charge_text(&mut self, text: &str) -> bool {
        let cost = (text.len() as u64).saturating_mul(CHAR_WORK);
        if cost > self.budget.work_left() {
            self.budget.note_skipped("a text call");
            return false;
        }
        self.budget.spend_work(cost)
    }

    /// Draws text with emoji on a transparent bitmap and that bitmap on this
    /// one, so that `globalCompositeOperation` sees one source (as in
    /// Chromium, measured).
    fn draw_in_layer(&mut self, draw: impl FnOnce(&mut Canvas)) {
        let work = u64::from(self.width) * u64::from(self.height);
        if !self.budget.spend_work(work) {
            return;
        }
        let mut layer = Canvas::new(self.width, self.height, false, &self.budget);
        layer.state = DrawState {
            global_alpha: 1.0,
            composite: Composite::SourceOver,
            clip: None,
            shadow: crate::Shadow::default(),
            filter: crate::FilterState::default(),
            ..self.state.clone()
        };
        draw(&mut layer);
        let Some(bitmap) = layer.bitmap.clone() else {
            return;
        };
        let source = crate::ImageSource {
            width: self.width,
            height: self.height,
            data: bitmap.data(),
            origin_clean: true,
        };
        let all = [0.0, 0.0, f64::from(self.width), f64::from(self.height)];
        let transform = std::mem::replace(&mut self.state.transform, Matrix::IDENTITY);
        self.draw_image(&source, all, all);
        self.state.transform = transform;
    }

    /// Draws the glyphs of `laid`.
    fn draw_laid(&mut self, fonts: &mut FontContext, laid: &Laid, placement: &Placement) {
        self.draw_pictures(fonts, laid, placement);
        let size = f64::from(self.state.text.font.size);
        let m = self.state.transform;
        let uniform = m.b == 0.0 && m.c == 0.0 && m.a == m.d && m.a > 0.0;
        if uniform && placement.scale_x == 1.0 && size * m.a <= MAX_MASK_SIZE {
            self.draw_glyph_masks(fonts, laid, placement);
        } else {
            self.draw_glyph_outlines(fonts, laid, placement);
        }
    }

    /// Draws the glyphs that are pictures (emoji), as `drawImage` does. Of
    /// the fill style, only the alpha of a color has an effect; the
    /// smoothing of images has none (Chromium, measured).
    fn draw_pictures(&mut self, fonts: &mut FontContext, laid: &Laid, placement: &Placement) {
        let (alpha, smoothing) = (self.state.global_alpha, self.state.smoothing);
        if self.state.fill.gradient.is_none() && self.state.fill.pattern.is_none() {
            self.state.global_alpha *= f64::from(self.state.fill.color[3]) / 255.0;
        }
        self.state.smoothing = true;
        for run in &laid.runs {
            if !fonts.has_pictures(run.font) {
                continue;
            }
            for g in &run.glyphs {
                let Some(glyph) = fonts.color_glyph(run.font, g.id, run.size) else {
                    continue;
                };
                let picture = &*glyph.picture;
                let source = crate::ImageSource {
                    width: picture.width,
                    height: picture.height,
                    data: &picture.data,
                    origin_clean: true,
                };
                self.draw_image(
                    &source,
                    [
                        0.0,
                        0.0,
                        f64::from(picture.width),
                        f64::from(picture.height),
                    ],
                    [
                        placement.x + placement.scale_x * f64::from(g.x),
                        placement.baseline + f64::from(g.y) + f64::from(glyph.top),
                        placement.scale_x * f64::from(glyph.side),
                        f64::from(glyph.side),
                    ],
                );
            }
        }
        self.state.global_alpha = alpha;
        self.state.smoothing = smoothing;
    }

    /// Draws the glyphs as the masks of the font at the device size: the
    /// matrix is a translation and an even scale.
    fn draw_glyph_masks(&mut self, fonts: &mut FontContext, laid: &Laid, placement: &Placement) {
        let m = self.state.transform;
        let (origin_x, origin_y) = m.apply(placement.x, placement.baseline);
        if !(origin_x.is_finite() && origin_y.is_finite()) {
            return;
        }
        let origin_y = half_up(origin_y);
        let scale = m.a;
        let (width, height) = (f64::from(self.width), f64::from(self.height));
        let reach = f64::from(self.state.text.font.size) * scale;
        // The baseline is far from the bitmap: no glyph reaches it.
        if origin_y - 3.0 * reach > height || origin_y + 2.0 * reach < 0.0 {
            return;
        }
        let [r, g, b] = if let Some(gradient) = &self.state.fill.gradient {
            gradient.0.mean_color()
        } else if self.state.fill.pattern.is_some() {
            [0, 0, 0]
        } else {
            let [r, g, b, _] = self.state.fill.color;
            [r, g, b]
        };
        let smoothing = match self.state.text.style.rendering {
            TextRendering::GeometricPrecision => Smoothing::NONE,
            _ => Smoothing::for_color(r, g, b),
        };
        let mut placed: Vec<Placed> = Vec::new();
        for run in &laid.runs {
            for g in &run.glyphs {
                let x = origin_x + scale * f64::from(g.x);
                let y = origin_y + (scale * f64::from(g.y)).round();
                if x - reach > width || x + 4.0 * reach < 0.0 || !x.is_finite() {
                    continue;
                }
                let (pixel_x, subpixel) = quarter_pixel(x as f32);
                let run_size = (f64::from(run.size) * scale) as f32;
                let mask = fonts.smoothed_glyph_mask(run.font, g.id, run_size, subpixel, smoothing);
                let Some(mask) = mask else {
                    continue;
                };
                placed.push(Placed {
                    left: pixel_x.saturating_add(i64::from(mask.left)),
                    top: (y as i64).saturating_add(i64::from(mask.top)),
                    mask,
                });
            }
        }
        let Some(coverage) = self.masks_coverage(&placed) else {
            return;
        };
        let bytes = coverage.bytes();
        let shape = Shape::Map(coverage);
        self.fill_shape(&shape);
        self.budget.release_bytes(bytes);
    }

    /// The union of the masks as one coverage map over the part of the
    /// bitmap inside the clip's bounds, or `None` if they cover nothing
    /// there or the map does not fit the budgets. The map's bytes are held
    /// until the caller gives them back.
    fn masks_coverage(&self, placed: &[Placed]) -> Option<Coverage> {
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        let clip = (
            i64::from(cx0),
            i64::from(cy0),
            i64::from(cx1),
            i64::from(cy1),
        );
        let mut bounds: Option<(i64, i64, i64, i64)> = None;
        for p in placed {
            let right = p.left.saturating_add(i64::from(p.mask.width));
            let bottom = p.top.saturating_add(i64::from(p.mask.height));
            let (x0, y0) = (p.left.max(clip.0), p.top.max(clip.1));
            let (x1, y1) = (right.min(clip.2), bottom.min(clip.3));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            bounds = Some(match bounds {
                None => (x0, y0, x1, y1),
                Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
            });
        }
        let (x0, y0, x1, y1) = bounds?;
        let (w, h) = (u32::try_from(x1 - x0).ok()?, u32::try_from(y1 - y0).ok()?);
        let area = u64::from(w) * u64::from(h);
        if area > self.budget.work_left() {
            self.budget.note_skipped("a fillText");
            return None;
        }
        if !self.budget.reserve_bytes(area) {
            self.budget
                .note_skipped("a fillText: the memory of the canvases is used up");
            return None;
        }
        let mut data = vec![0u8; usize::try_from(area).ok()?];
        for p in placed {
            blend_mask(&mut data, (x0, y0, w), p);
        }
        Some(Coverage::new(
            u32::try_from(x0).ok()?,
            u32::try_from(y0).ok()?,
            w,
            h,
            data,
        ))
    }

    /// The outlines of the glyphs as one path in device space, or `None`
    /// if nothing of them can reach the bitmap or the work does not fit.
    fn outline_path(
        &mut self,
        fonts: &mut FontContext,
        laid: &Laid,
        placement: &Placement,
    ) -> Option<Path> {
        let m = self.state.transform;
        let (ox, oy) = m.apply(placement.x, placement.baseline);
        if !(ox.is_finite() && oy.is_finite()) {
            return None;
        }
        // Without rotation or shear the baseline is a device pixel row.
        let shift = if m.b == 0.0 && m.c == 0.0 {
            half_up(oy) - oy
        } else {
            0.0
        };
        let size = f64::from(self.state.text.font.size);
        let reach = size * m.a.abs().max(m.b.abs()).max(m.c.abs()).max(m.d.abs());
        // A wide stroke reaches farther than the glyph.
        let reach =
            reach + self.state.line.width().abs() * 4.0 * m.a.hypot(m.b).max(m.c.hypot(m.d));
        let (width, height) = (f64::from(self.width), f64::from(self.height));
        let mut path = Path::default();
        for run in &laid.runs {
            for g in &run.glyphs {
                // The glyph's origin in device space, to skip what cannot
                // reach the bitmap.
                let (gx, gy) = m.apply(
                    placement.x + placement.scale_x * f64::from(g.x),
                    placement.baseline + f64::from(g.y),
                );
                let gy = gy + shift;
                if !(gx.is_finite() && gy.is_finite())
                    || gx + 4.0 * reach < 0.0
                    || gx - 2.0 * reach > width
                    || gy + 4.0 * reach < 0.0
                    || gy - 4.0 * reach > height
                {
                    continue;
                }
                let Some(outline) = fonts.glyph_outline(run.font, g.id, run.size) else {
                    continue;
                };
                let before = path.len();
                let map = |px: f32, py: f32| -> Pt {
                    let (lx, ly) = (f64::from(px), f64::from(py));
                    let user_x = placement.x + placement.scale_x * (f64::from(g.x) + lx);
                    let user_y = placement.baseline + f64::from(g.y) + ly;
                    let (dx, dy) = m.apply(user_x, user_y);
                    (dx, dy + shift)
                };
                add_outline(&mut path, &outline, map);
                let added = path.len().saturating_sub(before) as u64;
                if !self
                    .budget
                    .spend_work(added.saturating_mul(OUTLINE_POINT_WORK))
                {
                    return None;
                }
            }
        }
        Some(path)
    }

    /// Draws the glyphs as outlines filled as one path (non-zero), under any
    /// matrix.
    fn draw_glyph_outlines(&mut self, fonts: &mut FontContext, laid: &Laid, placement: &Placement) {
        let Some(path) = self.outline_path(fonts, laid, placement) else {
            return;
        };
        if path.len() == 0 {
            return;
        }
        let Ok((coverage, _)) = self.coverage_of(&path, FillRule::NonZero) else {
            return;
        };
        let Some(coverage) = coverage else {
            return;
        };
        self.fill_shape(&Shape::Map(coverage));
    }
}

/// The part of the advance left of the alignment point.
pub(crate) fn align_fraction(align: TextAlign, rtl: bool) -> f64 {
    match (align, rtl) {
        (TextAlign::Left, _) | (TextAlign::Start, false) | (TextAlign::End, true) => 0.0,
        (TextAlign::Right, _) | (TextAlign::End, false) | (TextAlign::Start, true) => 1.0,
        (TextAlign::Center, _) => 0.5,
    }
}

/// True if the text runs right to left: `direction` of the state, or the
/// element's for `inherit`.
pub(crate) fn is_rtl(direction: TextDirection, inherited_rtl: bool) -> bool {
    match direction {
        TextDirection::Ltr => false,
        TextDirection::Rtl => true,
        TextDirection::Inherit => inherited_rtl,
    }
}

/// The distance from the alignment point down to the alphabetic baseline.
pub(crate) fn baseline_offset(state: &TextState, metrics: &BoxMetrics) -> f64 {
    state.baseline.offset(metrics, f64::from(state.font.size))
}

/// HTML: ASCII whitespace is replaced by U+0020.
pub(crate) fn prepare(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_ascii_whitespace() { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests;

/// Adds the contours of a glyph outline to `path`, each point mapped by
/// `map`.
fn add_outline(path: &mut Path, outline: &[OutlineSegment], map: impl Fn(f32, f32) -> Pt) {
    for segment in outline {
        match *segment {
            OutlineSegment::MoveTo(x, y) => path.move_to(map(x, y)),
            OutlineSegment::LineTo(x, y) => path.line_to(map(x, y)),
            OutlineSegment::QuadTo(cx, cy, x, y) => path.quad_to(map(cx, cy), map(x, y)),
            OutlineSegment::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
                path.cubic_to(map(c1x, c1y), map(c2x, c2y), map(x, y));
            }
            OutlineSegment::Close => path.close(),
        }
    }
}

/// Adds the coverage of the glyph mask `p` to `data`, a map of `w` pixels
/// per row whose top left pixel is `(x0, y0)`: the union of two coverages,
/// `a + b - a * b / 255`.
fn blend_mask(data: &mut [u8], (x0, y0, w): (i64, i64, u32), p: &Placed) {
    let mask = &p.mask;
    let rows = data.len() / (w as usize).max(1);
    for row in 0..i64::from(mask.height) {
        let y = p.top + row - y0;
        if y < 0 || y as usize >= rows {
            continue;
        }
        // Only the columns of the map.
        let first = (x0 - p.left).max(0);
        let last = (x0 + i64::from(w) - p.left).min(i64::from(mask.width));
        for col in first..last {
            let x = p.left + col - x0;
            let src = mask
                .data
                .get(row as usize * mask.width as usize + col as usize)
                .copied()
                .unwrap_or(0);
            if src == 0 {
                continue;
            }
            let Some(dst) = data.get_mut(y as usize * w as usize + x as usize) else {
                continue;
            };
            *dst = if *dst == 0 {
                src
            } else {
                let (a, b) = (u32::from(*dst), u32::from(src));
                u8::try_from(a + b - (a * b + 127) / 255).unwrap_or(u8::MAX)
            };
        }
    }
}
