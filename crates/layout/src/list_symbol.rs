//! The symbols `disc`, `circle` and `square` of list items, drawn as shapes.
//!
//! Chrome draws these symbols without a font. Their size and place come from
//! the ascent of the marker's font, in whole device pixels (measured in
//! Chrome 159 on macOS with four fonts at ten sizes, at one and at two device
//! pixels per CSS px). swb does so on macOS only
//! ([`swb_text::FontContext::mac_rules`]); on other systems it draws the
//! characters of a font.

use swb_style::ListStyleType;

use crate::fonts::LineMetrics;
use crate::geom::Rect;

/// The shape of a list symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListSymbolShape {
    /// A filled circle (`disc`).
    Disc,
    /// The outline of a circle (`circle`).
    Circle,
    /// A filled square (`square`).
    Square,
}

/// A list symbol that paint draws in place of glyphs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListSymbol {
    /// The shape.
    pub shape: ListSymbolShape,
    /// Its box, relative to the pen position at the start of the marker (y
    /// down from the baseline).
    pub rect: Rect,
    /// The width of the outline of a circle (one device pixel), centered on
    /// the edge of `rect`.
    pub stroke: f32,
}

/// The symbol of a marker of type `style` with the marker's advance. `text`
/// is the marker's text: an `@counter-style` can give these types another one.
pub(crate) fn symbol(
    style: ListStyleType,
    text: &str,
    metrics: &LineMetrics,
    font_size: f32,
    outside: bool,
    scale: f32,
) -> Option<(ListSymbol, f32)> {
    let (shape, character) = match style {
        ListStyleType::Disc => (ListSymbolShape::Disc, '\u{2022}'),
        ListStyleType::Circle => (ListSymbolShape::Circle, '\u{25E6}'),
        ListStyleType::Square => (ListSymbolShape::Square, '\u{25A0}'),
        _ => return None,
    };
    (text.trim_end().chars().eq([character]))
        .then(|| place(shape, metrics, font_size, outside, scale))
}

/// The place of a symbol at the page scale `scale`. All divisions are of whole device pixels.
fn place(
    shape: ListSymbolShape,
    metrics: &LineMetrics,
    font_size: f32,
    outside: bool,
    scale: f32,
) -> (ListSymbol, f32) {
    let ascent = (metrics.ascent * scale).round().max(0.0);
    let two_thirds = (ascent * 2.0 / 3.0).floor();
    let side = f32::midpoint(two_thirds, 1.0).floor();
    let top = (3.0 * (ascent - two_thirds) / 2.0).floor() - ascent;
    // An outside symbol starts a font-dependent distance before the text; an
    // inside one starts a pixel before the line and takes an em more.
    let (left, width) = if outside {
        (0.0, two_thirds + 7.0)
    } else {
        (-1.0, side + 1.0 + font_size * scale)
    };
    let symbol = ListSymbol {
        shape,
        rect: Rect::new(left / scale, top / scale, side / scale, side / scale),
        stroke: 1.0 / scale,
    };
    (symbol, width / scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics(ascent: f32) -> LineMetrics {
        LineMetrics {
            ascent,
            descent: 4.0,
            line_gap: 0.0,
            x_height: 7.0,
            under: 4.0,
            underline: 1.0,
            line_thickness: 1.0,
        }
    }

    #[test]
    fn outside_symbols_are_where_chrome_draws_them() {
        // Times: ascent and scale, then the distance from the symbol to the
        // text, its side and its top above the baseline.
        for (ascent, scale, distance, side, top) in [
            (9.0, 1.0, 13.0, 3.0, -5.0),
            (14.0, 1.0, 16.0, 5.0, -7.0),
            (43.0, 1.0, 35.0, 14.0, -21.0),
            (9.0, 2.0, 9.5, 3.0, -4.5),
            (14.5, 2.0, 13.0, 5.0, -7.0),
        ] {
            let (symbol, width) = place(ListSymbolShape::Disc, &metrics(ascent), 16.0, true, scale);
            assert_eq!(
                (width, symbol.rect.width, symbol.rect.y),
                (distance, side, top),
                "{ascent} at {scale}"
            );
        }
    }

    #[test]
    fn text_after_an_inside_symbol_starts_where_chrome_starts_it() {
        for (ascent, scale, size, start) in [
            (14.0, 1.0, 16.0, 22.0),
            (29.0, 1.0, 32.0, 43.0),
            (14.5, 2.0, 16.0, 21.5),
        ] {
            let (_, width) = place(
                ListSymbolShape::Square,
                &metrics(ascent),
                size,
                false,
                scale,
            );
            assert_eq!(width, start);
        }
    }
}
