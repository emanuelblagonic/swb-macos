//! Bridges computed font properties to the `text` crate, and computes the
//! font metrics that line layout uses.

use swb_style::{
    ComputedStyle, FONT_UNIT_SIZES, FontFamily, FontUnitKey, FontUnitMeasure, FontUnitRatios,
    GenericFamily,
};
use swb_text::{
    FamilyName, FontContext, FontId, FontQuery, FontStyle as TextFontStyle, ShapeOptions, ShapedRun,
};

use crate::fragment::{DecorationBase, PositionedGlyph};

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
    /// Where the lines of `text-decoration` are ([`DecorationBase`]).
    pub(crate) under: f32,
    pub(crate) underline: f32,
    pub(crate) line_thickness: f32,
}

impl LineMetrics {
    /// The height of `line-height: normal`.
    pub(crate) fn normal_line_height(&self) -> f32 {
        self.ascent + self.descent + self.line_gap
    }

    /// What the lines of `text-decoration` need, for a baseline at `baseline`.
    pub(crate) fn decoration_base(&self, baseline: f32) -> DecorationBase {
        DecorationBase {
            baseline,
            ascent: self.ascent,
            under: self.under,
            underline: self.underline,
            thickness: self.line_thickness,
        }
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

/// Shapes `text` in `font` at `size` CSS px at the page scale `scale`: at
/// the device size `size × scale`, as Chromium does (ADR 0063 section 5),
/// with the advances and offsets of the result in CSS px.
pub(crate) fn shape(
    fonts: &mut FontContext,
    font: FontId,
    size: f32,
    scale: f32,
    text: &str,
    options: &ShapeOptions<'_>,
) -> ShapedRun {
    let options = ShapeOptions {
        css_size: Some(size),
        ..*options
    };
    let mut run = fonts.shape(font, size * scale, text, &options);
    if scale != 1.0 {
        for glyph in &mut run.glyphs {
            glyph.x_advance /= scale;
            glyph.x_offset /= scale;
            glyph.y_offset /= scale;
        }
        run.advance /= scale;
    }
    run
}

/// The glyphs of a shaped run, positioned relative to the pen position at
/// the start of the run on the baseline.
pub(crate) fn positioned_glyphs(run: &ShapedRun) -> Vec<PositionedGlyph> {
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

/// Metrics of `font` at `size` (CSS px), rounded the way Blink rounds them
/// (`SimpleFontData::PlatformInit`): ascent, descent and line gap are
/// rounded to whole device px at the page scale `scale`, from the
/// metrics of the font at the device size (ADR 0063 section 5). The result
/// is in CSS px.
///
/// Measured in Chromium 148 on Linux with a real device scale (`z4-metrics-*`,
/// `z4-webfont-*` and `z4-lines-*` of `tools/probes/zoom-scale.json`:
/// Liberation Sans, Serif and Mono from fontconfig and Roboto and
/// Liberation Sans as web fonts, 16 sizes at 8 scales): the `normal` line
/// height is whole device px at every scale. Ascent and descent are each
/// rounded, except for a font of the system (not a web font) at a scale
/// above 1: there the descent is rounded up and the ascent takes the rest
/// of the rounded sum (a descent of 3.39 device px is 4, the ascent one px
/// less than its rounded value). The metrics are those of the device size
/// truncated to 1/100 px, the size that Chromium keys its fonts by (see
/// `swb_text`'s `chromium_sizes`): 16 px serif at 0.667 is 10.66 device
/// px, whose ascent rounds to 9 (at 10.6667 it would be 10). The rule fits
/// all 640 measured cases. At scale 1 the size is used as it is (as before
/// this rule; whole sizes are the same).
///
/// Chrome on macOS rounds each value of the exact device size, at a scale of 2
/// too (measured with 21 families at 20 sizes; ADR 0006), and makes the
/// ascent of three families taller ([`swb_text::FontMetrics::line_ascent`]).
pub(crate) fn line_metrics(
    fonts: &FontContext,
    font: FontId,
    size: f32,
    scale: f32,
) -> LineMetrics {
    let mac = fonts.mac_rules();
    let device = if scale == 1.0 {
        size
    } else if mac {
        size * scale
    } else {
        (size * scale * 100.0).trunc() / 100.0
    };
    let m = fonts.metrics(font, device);
    let (ascent, descent) = if scale > 1.0 && !mac && !fonts.is_web_font(font) {
        // The ascent stays at 0 or more where the font is below about 2
        // device px: then the descent takes the whole sum.
        let sum = (m.ascent.round() + m.descent.round()).max(0.0);
        let descent = m.descent.ceil().min(sum);
        (sum - descent, descent)
    } else {
        (m.line_ascent(), m.line_descent())
    };
    LineMetrics {
        ascent: ascent / scale,
        descent: descent / scale,
        line_gap: m.rounded_line_gap() / scale,
        x_height: m.x_height / scale,
        under: under_edge(&m, device) / scale,
        underline: m.underline_offset / scale,
        line_thickness: m.underline_thickness / scale,
    }
}

/// The lower edge of the em box below the baseline: the part of the typographic ascent and
/// descent that the descent has, of the font size (`text-underline-position: under`; measured
/// in Chrome 159).
fn under_edge(m: &swb_text::FontMetrics, size: f32) -> f32 {
    let height = m.typo_ascent + m.typo_descent;
    if height > 0.0 {
        m.typo_descent / height * size
    } else {
        m.descent
    }
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn line_metrics_are_whole_device_px() {
        let mut fonts = FontContext::for_tests();
        let families = [FamilyName::Generic(swb_text::GenericFamily::SansSerif)];
        let font = fonts.select(&FontQuery::new(&families));
        for size in [8.0_f32, 10.0, 13.0, 16.0, 24.0] {
            for scale in [0.666_667_f32, 0.9, 1.1, 1.5, 2.0] {
                let m = line_metrics(&fonts, font, size, scale);
                let device = fonts.metrics(font, (size * scale * 100.0).trunc() / 100.0);
                let (ascent, descent) = (m.ascent * scale, m.descent * scale);
                assert!((ascent - ascent.round()).abs() < 1e-3);
                assert!((descent - descent.round()).abs() < 1e-3);
                // The sum is the sum of the rounded metrics; above a scale
                // of 1 the descent of a system font is rounded up.
                let sum = device.ascent.round() + device.descent.round();
                assert!((ascent + descent - sum).abs() < 1e-3, "{size} at {scale}");
                let want = if scale > 1.0 {
                    device.descent.ceil()
                } else {
                    device.descent.round()
                };
                assert!((descent - want).abs() < 1e-3, "{size} at {scale}");
            }
        }
        // Tiny fonts at a scale above 1: no negative ascent or descent, and
        // the sum is the sum of the rounded metrics.
        for size in [0.25_f32, 0.5, 1.0] {
            for scale in [1.5_f32, 2.0, 4.0] {
                let m = line_metrics(&fonts, font, size, scale);
                let device = fonts.metrics(font, (size * scale * 100.0).trunc() / 100.0);
                assert!(m.ascent >= 0.0 && m.descent >= 0.0, "{size} at {scale}");
                let sum = device.ascent.round() + device.descent.round();
                assert!(
                    ((m.ascent + m.descent) * scale - sum).abs() < 1e-3,
                    "{size} at {scale}"
                );
            }
        }
        // At scale 1 the metrics are the rounded metrics of the size.
        let m = line_metrics(&fonts, font, 14.4, 1.0);
        assert_eq!(m.ascent, fonts.metrics(font, 14.4).ascent.round());
    }
}
