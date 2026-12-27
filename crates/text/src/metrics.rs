//! Font-wide metrics in pixels.
//!
//! The values follow Skia's `FreeType` port
//! (`SkScalerContext_FreeType::generateFontMetrics`), which Chromium uses on
//! Linux:
//!
//! - ascent, descent and line gap: the OS/2 typographic values if
//!   `fsSelection` has `USE_TYPO_METRICS`; otherwise the `hhea` values; if
//!   both `hhea` ascender and descender are zero, the OS/2 typographic values,
//!   then the OS/2 Windows values. (`FreeType` itself ignores
//!   `USE_TYPO_METRICS` in older versions, but Skia checks the flag.)
//! - x-height and cap height: OS/2 `sxHeight` and `sCapHeight` (version 2 and
//!   later) if not zero, otherwise measured from the outlines of `x` and `H`.
//!   Without both, the x-height is 0.56 times the ascent, as in Blink
//!   (`SimpleFontData::PlatformInit`), and the cap height is the ascent.
//! - underline: the `post` table; strikeout: the OS/2 table.
//! - average character width: OS/2 `xAvgCharWidth`; maximum character
//!   width: the width of the `head` bounding box (as Skia's `fXMax -
//!   fXMin`). Text fields use them for their width.
//!
//! All values are unrounded. Blink rounds ascent and descent to integers
//! for line layout on Linux; that is the caller's decision.

use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::DrawSettings;
use skrifa::outline::pen::ControlBoundsPen;
use skrifa::{FontRef, MetadataProvider};

use crate::face::LoadedFace;

/// Font metrics in pixels for one font size. Vertical offsets use y down.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FontMetrics {
    /// Distance from the baseline up to the top of the line box area
    /// (positive).
    pub ascent: f32,
    /// Distance from the baseline down to the bottom (positive).
    pub descent: f32,
    /// Recommended extra space between lines.
    pub line_gap: f32,
    /// Height of lowercase `x`: the OS/2 value, else the top of the outline
    /// of `x`, else 0.56 times the ascent.
    pub x_height: f32,
    /// Height of uppercase `H`: the OS/2 value, else the top of the outline
    /// of `H`, else the ascent.
    pub cap_height: f32,
    /// Offset from the baseline to the top of the underline; positive is
    /// below the baseline.
    pub underline_offset: f32,
    /// Thickness of the underline.
    pub underline_thickness: f32,
    /// Offset from the baseline to the top of the strikeout line; negative
    /// is above the baseline.
    pub strikeout_offset: f32,
    /// Thickness of the strikeout line.
    pub strikeout_thickness: f32,
    /// The average width of characters (OS/2 `xAvgCharWidth`), if the
    /// font has a positive one.
    pub avg_char_width: Option<f32>,
    /// The width of the font's bounding box (`head` `xMax - xMin`), 0 if
    /// unknown.
    pub max_char_width: f32,
    /// Font design units per em.
    pub units_per_em: u16,
    /// The OS/2 typographic ascender in pixels (`sTypoAscender`), else the
    /// `ascent` (a font without an OS/2 table). The canvas `top`, `middle`
    /// and `bottom` baselines use it (measured in Chromium 148).
    pub typo_ascent: f32,
    /// The OS/2 typographic descender in pixels, positive down
    /// (`sTypoDescender`), else the `descent`.
    pub typo_descent: f32,
}

impl FontMetrics {
    /// Metrics for the placeholder font that is used when no fonts exist.
    pub(crate) fn placeholder(size: f32) -> Self {
        let thickness = size / 14.0;
        FontMetrics {
            ascent: size * 0.8,
            descent: size * 0.2,
            line_gap: 0.0,
            x_height: size * 0.5,
            cap_height: size * 0.7,
            underline_offset: size * 0.1,
            underline_thickness: thickness,
            strikeout_offset: -(size * 0.25 + thickness / 2.0),
            strikeout_thickness: thickness,
            avg_char_width: None,
            max_char_width: size,
            units_per_em: 1000,
            typo_ascent: size * 0.8,
            typo_descent: size * 0.2,
        }
    }
}

/// Computes the metrics of a face at `size` pixels.
pub(crate) fn compute(face: &LoadedFace, coords: &[NormalizedCoord], size: f32) -> FontMetrics {
    let Some(font) = face.font() else {
        return FontMetrics::placeholder(size);
    };
    let location = LocationRef::new(coords);
    let m = font.metrics(Size::new(size), location);
    let ascent = m.ascent;
    let x_height = x_height(
        m.x_height,
        || measure_height(face, &font, 'x', size, coords),
        ascent,
    );
    let cap_height = m
        .cap_height
        .filter(|h| *h > 0.0)
        .or_else(|| measure_height(face, &font, 'H', size, coords))
        .unwrap_or(ascent);
    let default_thickness = size / 14.0;
    let (underline_offset, underline_thickness) = match m.underline {
        Some(u) if u.thickness > 0.0 => (-u.offset, u.thickness),
        Some(u) => (-u.offset, default_thickness),
        None => (size * 0.1, default_thickness),
    };
    let (strikeout_offset, strikeout_thickness) = match m.strikeout {
        Some(s) if s.thickness > 0.0 => (-s.offset, s.thickness),
        _ => (
            -(x_height / 2.0 + underline_thickness / 2.0),
            underline_thickness,
        ),
    };
    let (typo_ascent, typo_descent) = typographic(&font, size).unwrap_or((ascent, -m.descent));
    FontMetrics {
        ascent,
        descent: -m.descent,
        line_gap: m.leading,
        x_height,
        cap_height,
        underline_offset,
        underline_thickness,
        strikeout_offset,
        strikeout_thickness,
        avg_char_width: m.average_width.filter(|w| *w > 0.0),
        max_char_width: m.bounds.map_or(0.0, |b| (b.x_max - b.x_min).max(0.0)),
        units_per_em: face.units_per_em,
        typo_ascent,
        typo_descent,
    }
}

/// The OS/2 `sTypoAscender` and `-sTypoDescender` in pixels, `None` without
/// an OS/2 table or units per em.
fn typographic(font: &FontRef<'_>, size: f32) -> Option<(f32, f32)> {
    use skrifa::raw::TableProvider;
    let os2 = font.os2().ok()?;
    let upm = f32::from(font.head().ok()?.units_per_em());
    (upm > 0.0).then(|| {
        (
            f32::from(os2.s_typo_ascender()) * size / upm,
            -f32::from(os2.s_typo_descender()) * size / upm,
        )
    })
}

/// The x-height: the OS/2 value if it is positive, else the measured
/// height of `x`, else Blink's approximation of 0.56 times the ascent.
fn x_height(os2: Option<f32>, measure: impl FnOnce() -> Option<f32>, ascent: f32) -> f32 {
    os2.filter(|h| *h > 0.0)
        .or_else(measure)
        .unwrap_or(ascent * 0.56)
}

/// The top of the outline of the glyph for `c`, in pixels above the
/// baseline.
fn measure_height(
    face: &LoadedFace,
    font: &FontRef<'_>,
    c: char,
    size: f32,
    coords: &[NormalizedCoord],
) -> Option<f32> {
    let glyph = face.glyph(c)?;
    let outline = font.outline_glyphs().get(glyph)?;
    let mut pen = ControlBoundsPen::default();
    outline
        .draw(
            DrawSettings::unhinted(Size::new(size), LocationRef::new(coords)),
            &mut pen,
        )
        .ok()?;
    pen.bounding_box().map(|b| b.y_max).filter(|h| *h > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x_height_sources_in_order() {
        // The OS/2 value wins; the outline is not measured.
        let measured = || -> Option<f32> { panic!("not measured") };
        assert_eq!(x_height(Some(5.0), measured, 10.0), 5.0);
        // A zero OS/2 value means "not set".
        assert_eq!(x_height(Some(0.0), || Some(4.0), 10.0), 4.0);
        assert_eq!(x_height(None, || Some(4.0), 10.0), 4.0);
        // Neither: Blink's 0.56 * ascent.
        assert_eq!(x_height(None, || None, 10.0), 10.0 * 0.56);
    }
}
