//! The font-relative CSS units `ex` and `ch`, measured in the first
//! available font of a query.
//!
//! <https://www.w3.org/TR/css-values-4/#font-relative-lengths>: `ex` is the
//! x-height of the first available font, `ch` the advance measure of the
//! "0" glyph in it. When a font has no x-height or no "0" glyph, or when no
//! font is available, the specification allows 0.5em; swb uses that. A font
//! that changes with the font size (the system font of macOS) has other
//! measures for each size of the query; its tracking does not count
//! (measured in Chrome).

use crate::query::FontQuery;
use crate::shape::ShapeOptions;
use crate::{FontContext, FontId};

/// The size at which the metrics are measured. The ratios do not depend on
/// it; a large size keeps rounding errors small.
const MEASURE_SIZE: f32 = 1000.0;

/// `ex` and `ch` as fractions of the font size (em).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UnitRatios {
    /// The x-height in em.
    pub ex: f32,
    /// The advance of "0" in em.
    pub ch: f32,
}

impl UnitRatios {
    /// The value when a font cannot give a measure: 0.5em for both.
    pub const FALLBACK: UnitRatios = UnitRatios { ex: 0.5, ch: 0.5 };
}

impl FontContext {
    /// The `ex` and `ch` units of the first available font for `query`
    /// (see [`FontContext::select`]; a web font that is not loaded is not
    /// available), as fractions of the font size. A measure that the font
    /// cannot give is 0.5em.
    pub fn unit_ratios(&mut self, query: &FontQuery<'_>) -> UnitRatios {
        let font = self.select(query);
        if let Some(&known) = self.unit_ratios.get(&font) {
            return known;
        }
        let measured = self.measure_units(font);
        self.unit_ratios.insert(font, measured);
        measured
    }

    fn measure_units(&mut self, font: FontId) -> UnitRatios {
        if self.font_info(font).is_none() {
            return UnitRatios::FALLBACK;
        }
        let metrics = self.metrics(font, MEASURE_SIZE);
        let ex = metrics.x_height / MEASURE_SIZE;
        let ch = if self.has_glyph(font, '0') {
            let run = self.shape(font, MEASURE_SIZE, "0", &ShapeOptions::default());
            (run.advance - self.tracking(font, MEASURE_SIZE)) / MEASURE_SIZE
        } else {
            0.0
        };
        UnitRatios {
            ex: usable(ex),
            ch: usable(ch),
        }
    }
}

/// `ratio` if it is a positive, finite and plausible measure, else 0.5.
fn usable(ratio: f32) -> f32 {
    if ratio.is_finite() && ratio > 0.0 && ratio < 10.0 {
        ratio
    } else {
        UnitRatios::FALLBACK.ex
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FamilyName, GenericFamily};

    #[test]
    fn measures_a_bundled_font() {
        let mut fonts = FontContext::for_tests();
        let families = [FamilyName::Generic(GenericFamily::SansSerif)];
        let ratios = fonts.unit_ratios(&FontQuery::new(&families));
        assert!(ratios.ch > 0.3 && ratios.ch < 0.8, "{ratios:?}");
        assert!(ratios.ex > 0.3 && ratios.ex < 0.7, "{ratios:?}");
        assert_ne!(ratios, UnitRatios::FALLBACK);
    }

    #[test]
    fn monospace_zero_is_wider_than_proportional_zero() {
        let mut fonts = FontContext::for_tests();
        let mono = [FamilyName::Generic(GenericFamily::Monospace)];
        let serif = [FamilyName::Generic(GenericFamily::Serif)];
        let a = fonts.unit_ratios(&FontQuery::new(&mono));
        let b = fonts.unit_ratios(&FontQuery::new(&serif));
        assert!(a.ch > b.ch, "{a:?} {b:?}");
    }

    #[test]
    fn a_context_without_fonts_gives_the_fallback() {
        let mut fonts = FontContext::empty();
        let families = [FamilyName::Generic(GenericFamily::SansSerif)];
        let ratios = fonts.unit_ratios(&FontQuery::new(&families));
        assert_eq!(ratios, UnitRatios::FALLBACK);
    }

    #[test]
    fn unusable_measures_become_the_fallback() {
        assert_eq!(usable(0.0), 0.5);
        assert_eq!(usable(f32::NAN), 0.5);
        assert_eq!(usable(f32::INFINITY), 0.5);
        assert_eq!(usable(-1.0), 0.5);
        assert_eq!(usable(0.42), 0.42);
    }
}
