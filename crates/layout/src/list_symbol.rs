//! The symbols `disc`, `circle` and `square` of list items, and the triangles of
//! `disclosure-open` and `disclosure-closed`, drawn as shapes.
//!
//! Chrome draws these symbols without a font. The size and the place of the first
//! three come from the ascent of the marker's font, in whole device pixels; those of
//! the triangles come from the font size (measured in Chrome 159 on macOS with four
//! fonts at ten sizes, at one and at two device pixels per CSS px). swb does so on macOS only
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
    /// A triangle that points down (`disclosure-open`).
    Open,
    /// A triangle that points to the right (`disclosure-closed`).
    Closed,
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

impl ListSymbolShape {
    /// The corners of a triangle, in parts of the symbol's box; `None` for other shapes.
    pub fn corners(self) -> Option<[(f32, f32); 3]> {
        match self {
            ListSymbolShape::Open => Some([(0.0, 0.07), (1.0, 0.07), (0.5, 0.93)]),
            ListSymbolShape::Closed => Some([(0.0, 0.0), (0.86, 0.5), (0.0, 1.0)]),
            _ => None,
        }
    }
}

/// The symbol of a marker of type `style` with the marker's advance. (No `@counter-style`
/// rule can give these types another text.)
pub(crate) fn symbol(
    style: &ListStyleType,
    metrics: &LineMetrics,
    font_size: f32,
    outside: bool,
    scale: f32,
) -> Option<(ListSymbol, f32)> {
    let shape = match style {
        ListStyleType::Disc => ListSymbolShape::Disc,
        ListStyleType::Circle => ListSymbolShape::Circle,
        ListStyleType::Square => ListSymbolShape::Square,
        ListStyleType::DisclosureOpen => {
            return Some(triangle(ListSymbolShape::Open, font_size, outside, scale));
        }
        ListStyleType::DisclosureClosed => {
            return Some(triangle(ListSymbolShape::Closed, font_size, outside, scale));
        }
        _ => return None,
    };
    Some(place(shape, metrics, font_size, outside, scale))
}

/// The place of a triangle at the page scale `scale`: its box is a square on the baseline.
fn triangle(
    shape: ListSymbolShape,
    font_size: f32,
    outside: bool,
    scale: f32,
) -> (ListSymbol, f32) {
    // Chrome's layout unit is 1/64 px.
    let units = |size: f32| (size * 64.0).floor() / 64.0;
    let side = 0.66 * font_size;
    let space = if outside { 8.0 } else { units(0.4 * font_size) };
    let symbol = ListSymbol {
        shape,
        rect: Rect::new(0.0, -side, side, side),
        stroke: 0.0,
    };
    (symbol, (units(side * scale) + space) / scale)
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
    // An outside symbol starts a font-dependent distance before the text; the text
    // after an inside one starts an em after it.
    let width = if outside {
        two_thirds + 7.0
    } else {
        side + 1.0 + font_size * scale
    };
    let symbol = ListSymbol {
        shape,
        rect: Rect::new(0.0, top / scale, side / scale, side / scale),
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
    fn text_after_a_triangle_starts_where_chrome_starts_it() {
        // The font size and the scale, and the distances from the start of the triangle to the
        // text in device pixels, inside and outside.
        for (size, scale, inside, outside) in [
            (16.0, 1.0, 16.937_5, 18.546_875),
            (10.0, 2.0, 17.187_5, 21.187_5),
            (12.0, 2.0, 20.625, 23.828_125),
            (13.0, 2.0, 22.343_75, 25.156_25),
        ] {
            let width = |outside| triangle(ListSymbolShape::Closed, size, outside, scale).1 * scale;
            assert_eq!((width(false), width(true)), (inside, outside), "{size}");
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
