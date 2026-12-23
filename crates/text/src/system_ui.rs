//! How fonts change with the font size: the system font of macOS, and web fonts
//! with an optical size axis.
//!
//! San Francisco is one variable font for all sizes. Core Text, and so
//! Chrome, adapts it to the font size in two ways:
//!
//! - The optical size axis `opsz` gets the font size, so that small text has
//!   wider letters.
//! - Every glyph advance gets the tracking for the font size: the values of
//!   the normal track of the `trak` table, interpolated between the sizes of
//!   the table and constant outside of them.
//!   <https://developer.apple.com/fonts/TrueType-Reference-Manual/RM06/Chap6trak.html>
//!
//! Measured in Chrome 159 on macOS 26 (ADR 0006, "Update (2026-12-22)"):
//! `font-optical-sizing: none`, `"trak" 0` and `letter-spacing` change
//! nothing in this; `"opsz"` in `font-variation-settings` replaces the axis
//! value and leaves the tracking. Other fonts with a `trak` table (Skia,
//! Apple Chancery, a web font) get no tracking.
//!
//! Of the installed fonts only the system's hidden ones, whose PostScript names
//! start with `.`, are adapted. A page reaches them through `system-ui`.
//!
//! A web font gets the font size on its `opsz` axis
//! (<https://www.w3.org/TR/css-fonts-4/#font-optical-sizing-def>), but no
//! tracking. swb does this on macOS only and has no `font-optical-sizing`.

use skrifa::raw::TableProvider;
use skrifa::raw::types::NameId;
use skrifa::{FontRef, MetadataProvider};

use crate::face::{self, AxisRange};

/// The steps of the optical size per pixel. Without steps, an animated font
/// size would make a new font for every frame, without end.
const OPTICAL_STEPS: f32 = 64.0;

/// The largest optical size; the axis of San Francisco ends at 96.
const MAX_OPTICAL_SIZE: f32 = 256.0;

/// The size-dependent data of a system font.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SizeAdaptation {
    /// The range of the `opsz` axis.
    opsz: Option<AxisRange>,
    /// The tracking in em for ascending font sizes in pixels.
    tracking: Vec<(f32, f32)>,
}

impl SizeAdaptation {
    /// The data of an installed font (not of a web font). `None` if its size
    /// changes nothing, and always on other systems.
    pub(crate) fn of_installed_font(font: &FontRef<'_>) -> Option<Self> {
        if !cfg!(target_os = "macos") || !is_hidden(font) {
            return None;
        }
        let adaptation = SizeAdaptation {
            opsz: face::axis_range(font, *b"opsz"),
            tracking: normal_track(font).unwrap_or_default(),
        };
        (adaptation.opsz.is_some() || !adaptation.tracking.is_empty()).then_some(adaptation)
    }

    /// The data of a web font.
    pub(crate) fn of_web_font(font: &FontRef<'_>) -> Option<Self> {
        let opsz = face::axis_range(font, *b"opsz").filter(|_| cfg!(target_os = "macos"))?;
        Some(SizeAdaptation {
            opsz: Some(opsz),
            tracking: Vec::new(),
        })
    }

    /// The `opsz` value for an optical size from [`optical_size`].
    pub(crate) fn opsz(&self, optical_size: f32) -> Option<f32> {
        self.opsz.map(|axis| optical_size.clamp(axis.min, axis.max))
    }

    /// The tracking in em at a font size in pixels.
    pub(crate) fn tracking(&self, size: f32) -> f32 {
        interpolate(&self.tracking, size)
    }
}

/// True for the fonts that macOS hides from its font lists.
fn is_hidden(font: &FontRef<'_>) -> bool {
    font.localized_strings(NameId::POSTSCRIPT_NAME)
        .english_or_first()
        .is_some_and(|name| name.chars().next() == Some('.'))
}

/// The optical size for a font size in pixels: the size in steps of 1/64,
/// from 1 to 256. `None` if the size is not finite.
pub(crate) fn optical_size(size: f32) -> Option<f32> {
    size.is_finite()
        .then(|| (size.clamp(1.0, MAX_OPTICAL_SIZE) * OPTICAL_STEPS).round() / OPTICAL_STEPS)
}

/// The values of the track 0 for horizontal text, in em, by size. `None` if
/// the font has no such track or the table is malformed.
fn normal_track(font: &FontRef<'_>) -> Option<Vec<(f32, f32)>> {
    let trak = font.trak().ok()?;
    let units_per_em = f32::from(font.head().ok()?.units_per_em());
    if units_per_em <= 0.0 {
        return None;
    }
    let data = trak.horiz()?.ok()?;
    let sizes = data.size_table(trak.offset_data()).ok()?;
    let track = data
        .track_table()
        .iter()
        .find(|track| track.track().to_f32() == 0.0)?;
    let values = track
        .per_size_values(trak.offset_data(), data.n_sizes())
        .ok()?;
    let track: Vec<(f32, f32)> = sizes
        .iter()
        .zip(values)
        .map(|(size, value)| (size.get().to_f32(), f32::from(value.get()) / units_per_em))
        .collect();
    track.is_sorted_by(|a, b| a.0 < b.0).then_some(track)
}

/// The value at `x` of the line through `points` (ascending in the first
/// member), constant outside of them; 0 without points.
fn interpolate(points: &[(f32, f32)], x: f32) -> f32 {
    let after = points.partition_point(|&(size, _)| size < x);
    match (
        after.checked_sub(1).and_then(|i| points.get(i)),
        points.get(after),
    ) {
        (Some(&(x0, y0)), Some(&(x1, y1))) => y0 + (y1 - y0) * (x - x0) / (x1 - x0),
        (Some(&(_, y)), None) | (None, Some(&(_, y))) => y,
        (None, None) => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolation_is_constant_outside_the_points() {
        let points = [(6.0, 4.0), (10.0, 2.0), (20.0, -8.0)];
        for (x, expected) in [
            (1.0, 4.0),
            (6.0, 4.0),
            (8.0, 3.0),
            (10.0, 2.0),
            (15.0, -3.0),
            (20.0, -8.0),
            (1000.0, -8.0),
        ] {
            assert_eq!(interpolate(&points, x), expected, "{x}");
        }
        assert_eq!(interpolate(&[], 12.0), 0.0);
    }

    #[test]
    fn optical_sizes_have_steps_and_limits() {
        assert_eq!(optical_size(17.0), Some(17.0));
        assert_eq!(optical_size(17.001), Some(17.0));
        assert_eq!(optical_size(17.02), Some(17.015_625));
        assert_eq!(optical_size(-3.0), Some(1.0));
        assert_eq!(optical_size(1e9), Some(256.0));
        assert_eq!(optical_size(f32::NAN), None);
        assert_eq!(optical_size(f32::INFINITY), None);
    }

    #[test]
    fn opsz_stays_in_the_axis() {
        let adaptation = SizeAdaptation {
            opsz: Some(AxisRange {
                min: 17.0,
                max: 96.0,
            }),
            tracking: Vec::new(),
        };
        assert_eq!(adaptation.opsz(12.0), Some(17.0));
        assert_eq!(adaptation.opsz(20.5), Some(20.5));
        assert_eq!(adaptation.opsz(200.0), Some(96.0));
    }
}
