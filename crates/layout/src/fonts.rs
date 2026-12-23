//! Bridges computed font properties to the `text` crate, and computes the
//! font metrics that line layout uses.

use swb_style::{ComputedStyle, FontFamily, FontUnitKey, FontUnitRatios, GenericFamily};
use swb_text::{FamilyName, FontContext, FontId, FontQuery, FontStyle as TextFontStyle};

use crate::fragment::PositionedGlyph;

/// Font metrics as line layout uses them, in px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LineMetrics {
    /// Distance from the baseline to the top of the content area.
    pub(crate) ascent: f32,
    /// Distance from the baseline to the bottom of the content area.
    pub(crate) descent: f32,
    /// The font's line gap.
    pub(crate) line_gap: f32,
    /// The x-height.
    pub(crate) x_height: f32,
    /// Device pixels per CSS px, for the rounding of the leading (always 1
    /// on systems other than macOS).
    pub(crate) device_scale: f32,
}

impl LineMetrics {
    /// The height of `line-height: normal`.
    pub(crate) fn normal_line_height(&self) -> f32 {
        self.ascent + self.descent + self.line_gap
    }
}

/// Converts a computed `font-family` list to `text` crate family names.
pub(crate) fn family_names(families: &[FontFamily]) -> Vec<FamilyName<'_>> {
    families
        .iter()
        .map(|f| match f {
            FontFamily::Named(name) => FamilyName::Named(name),
            FontFamily::Generic(g) => FamilyName::Generic(generic(*g)),
        })
        .collect()
}

fn generic(g: GenericFamily) -> swb_text::GenericFamily {
    match g {
        GenericFamily::Serif => swb_text::GenericFamily::Serif,
        GenericFamily::SansSerif => swb_text::GenericFamily::SansSerif,
        GenericFamily::Monospace => swb_text::GenericFamily::Monospace,
        GenericFamily::Cursive => swb_text::GenericFamily::Cursive,
        GenericFamily::Fantasy => swb_text::GenericFamily::Fantasy,
        GenericFamily::SystemUi => swb_text::GenericFamily::SystemUi,
        GenericFamily::Math => swb_text::GenericFamily::Math,
        GenericFamily::Emoji => swb_text::GenericFamily::Emoji,
    }
}

/// Builds a font query for a style. `families` must come from
/// [`family_names`] for the same style.
pub(crate) fn query<'a>(style: &'a ComputedStyle, families: &'a [FamilyName<'a>]) -> FontQuery<'a> {
    query_for(
        families,
        style.font_weight,
        style.font_style,
        style.font_stretch,
        &style.font_variation_settings,
        Some(style.font_size),
    )
}

fn query_for<'a>(
    families: &'a [FamilyName<'a>],
    weight: f32,
    style: swb_style::FontStyle,
    stretch: f32,
    variations: &'a [([u8; 4], f32)],
    size: Option<f32>,
) -> FontQuery<'a> {
    FontQuery {
        families,
        weight,
        style: match style {
            swb_style::FontStyle::Normal => TextFontStyle::Normal,
            swb_style::FontStyle::Italic => TextFontStyle::Italic,
            swb_style::FontStyle::Oblique => TextFontStyle::Oblique,
        },
        stretch,
        variations,
        size,
        language: None,
    }
}

/// The `ex` and `ch` units of the first available font for the font
/// properties of `key`, as fractions of the font size (ADR 0053). The
/// engine calls it for the fonts that styles used; a web font that is not
/// loaded is not available.
pub fn font_unit_ratios(fonts: &mut FontContext, key: &FontUnitKey) -> FontUnitRatios {
    let families = family_names(&key.families);
    let query = query_for(&families, key.weight, key.style, key.stretch, &[], None);
    let ratios = fonts.unit_ratios(&query);
    FontUnitRatios {
        ex: ratios.ex,
        ch: ratios.ch,
    }
}

/// The primary font of a style (the first available family).
pub(crate) fn primary_font(fonts: &mut FontContext, style: &ComputedStyle) -> FontId {
    let families = family_names(&style.font_family);
    fonts.select(&query(style, &families))
}

/// The glyphs of a shaped run, positioned relative to the pen position at
/// the start of the run on the baseline.
pub(crate) fn positioned_glyphs(run: &swb_text::ShapedRun) -> Vec<PositionedGlyph> {
    let mut pen = 0.0;
    run.glyphs
        .iter()
        .map(|g| {
            let p = PositionedGlyph {
                id: g.glyph,
                x: pen + g.x_offset,
                y: -g.y_offset,
            };
            pen += g.x_advance;
            p
        })
        .collect()
}

/// Metrics of `font` at `size`, rounded the way Blink rounds them
/// (`SimpleFontData::PlatformInit`): ascent, descent and line gap are
/// rounded to whole pixels (on macOS to device pixels).
pub(crate) fn line_metrics(fonts: &FontContext, font: FontId, size: f32) -> LineMetrics {
    let m = fonts.metrics(font, size);
    LineMetrics {
        ascent: m.line_ascent(),
        descent: m.line_descent(),
        line_gap: m.rounded_line_gap(),
        x_height: m.x_height,
        device_scale: m.device_scale,
    }
}
