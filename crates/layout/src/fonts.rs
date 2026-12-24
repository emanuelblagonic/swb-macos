//! Bridges computed font properties to the `text` crate, and computes the
//! font metrics that line layout uses.

use swb_style::{
    ComputedStyle, FONT_UNIT_SIZES, FontFamily, FontUnitKey, FontUnitMeasure, FontUnitRatios,
    GenericFamily,
};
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
/// properties of `key`, as fractions of the font size (ADR 0053), at each size of
/// [`FONT_UNIT_SIZES`] if they depend on it. The engine calls it for the fonts
/// that styles used; a web font that is not loaded is not available.
pub fn font_unit_ratios(fonts: &mut FontContext, key: &FontUnitKey) -> FontUnitMeasure {
    let families = family_names(&key.families);
    let mut at = |size: Option<f32>| {
        let query = query_for(&families, key.weight, key.style, key.stretch, &[], size);
        let ratios = fonts.unit_ratios(&query);
        FontUnitRatios {
            ex: ratios.ex,
            ch: ratios.ch,
        }
    };
    if key.sized {
        FontUnitMeasure(FONT_UNIT_SIZES.map(|size| at(Some(size))))
    } else {
        at(None).into()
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

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    use super::*;

    /// The sizes of [`FONT_UNIT_SIZES`] are enough for the system font.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_measures_of_the_system_font_are_linear() {
        let mut fonts = FontContext::system();
        let families = [FontFamily::Generic(GenericFamily::SystemUi)];
        for (weight, stretch) in [(400.0, 100.0), (700.0, 100.0), (900.0, 150.0)] {
            let key = FontUnitKey {
                families: families.to_vec().into(),
                weight,
                style: swb_style::FontStyle::Normal,
                stretch,
                sized: true,
            };
            let measure = font_unit_ratios(&mut fonts, &key);
            let names = family_names(&families);
            for (size, (from, to)) in [(18.0, (0, 1)), (21.5, (1, 2)), (26.0, (2, 3))] {
                let style = swb_style::FontStyle::Normal;
                let query = query_for(&names, weight, style, stretch, &[], Some(size));
                let direct = fonts.unit_ratios(&query);
                let middle = f32::midpoint(measure.0[from].ch, measure.0[to].ch);
                assert!((direct.ch - middle).abs() < 0.001, "{size}: {direct:?}");
                let middle = f32::midpoint(measure.0[from].ex, measure.0[to].ex);
                assert!((direct.ex - middle).abs() < 0.001, "{size}: {direct:?}");
            }
        }
    }
}
