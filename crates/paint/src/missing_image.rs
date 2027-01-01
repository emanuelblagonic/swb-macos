//! The icon and the outline of images without a picture (ADR 0224). The boxes around them come
//! from layout (`swb_layout::MissingImage`).

use std::sync::Arc;

use swb_layout::svg::{PathSegment, SvgPath};
use swb_layout::{MISSING_FRAME_COLOR, Matrix, Point, Rect};
use swb_style::{BorderStyle, FillRule, Rgba};

use crate::display_list::DisplayItem;

/// The edge of the icon, an octagon, in units of a sixteenth of its size.
const EDGE: &[(f32, f32)] = &[
    (1.0, 3.5),
    (2.5, 2.0),
    (13.5, 2.0),
    (15.0, 3.5),
    (15.0, 12.5),
    (13.5, 14.0),
    (2.5, 14.0),
    (1.0, 12.5),
];
const SKY: &[(f32, f32)] = &[(2.0, 3.0), (14.0, 3.0), (14.0, 13.0), (2.0, 13.0)];
const SUN: &[(f32, f32)] = &[
    (4.1, 4.3),
    (5.3, 4.3),
    (6.1, 5.1),
    (6.1, 6.3),
    (5.3, 7.1),
    (4.1, 7.1),
    (3.3, 6.3),
    (3.3, 5.1),
];
const HILLS: &[(f32, f32)] = &[
    (2.0, 11.5),
    (5.0, 8.5),
    (7.5, 11.0),
    (11.0, 7.0),
    (14.0, 10.5),
    (14.0, 13.0),
    (2.0, 13.0),
];

/// The shapes of the icon, from the back to the front.
const SHAPES: [(&[(f32, f32)], Rgba); 4] = [
    (EDGE, Rgba::rgb(0x80, 0x8b, 0x9c)),
    (SKY, Rgba::rgb(0xdc, 0xe9, 0xfa)),
    (SUN, Rgba::rgb(0xf2, 0xb9, 0x3b)),
    (HILLS, Rgba::rgb(0x4f, 0x9d, 0x5b)),
];

/// Half the width of the crack through the picture.
const CRACK: f32 = 0.7;

/// The items of the icon in `rect`, which `origin` maps: a picture of hills that a crack
/// divides, through which the background shows.
pub(crate) fn icon(rect: Rect, origin: &Matrix) -> impl Iterator<Item = DisplayItem> {
    let (sx, sy) = (rect.width / 16.0, rect.height / 16.0);
    let place = origin.multiply(&Matrix::new(sx, 0.0, 0.0, sy, rect.x, rect.y));
    [1.0, -1.0]
        .into_iter()
        .filter(move |_| sx > 0.0 && sy > 0.0)
        .flat_map(|side| {
            SHAPES
                .iter()
                .map(move |(shape, color)| (side, shape, color))
        })
        .filter_map(move |(side, shape, color)| {
            let segments = part(shape, side);
            Some(DisplayItem::FillPath {
                path: Arc::new(SvgPath::from_segments(&segments)?),
                transform: place,
                paint: (*color).into(),
                rule: FillRule::NonZero,
                anti_alias: true,
            })
        })
}

/// The part of the polygon `shape` on one side of the crack: to the left of it (`side` 1) or to
/// the right (-1).
fn part(shape: &[(f32, f32)], side: f32) -> Vec<PathSegment> {
    // The distance from the edge of the crack, which goes from (11, 2) to (5, 14); negative in
    // it and behind it.
    let inside = |(x, y): (f32, f32)| {
        let across = ((x - 8.0) * 2.0 + (y - 8.0)) / 5.0_f32.sqrt();
        -side * across - CRACK
    };
    let mut out = Vec::new();
    let mut add = |(x, y): (f32, f32)| {
        let point = Point::new(x, y);
        out.push(if out.is_empty() {
            PathSegment::MoveTo(point)
        } else {
            PathSegment::LineTo(point)
        });
    };
    let next = shape.iter().cycle().skip(1);
    for (&a, &b) in shape.iter().zip(next) {
        let (da, db) = (inside(a), inside(b));
        if da >= 0.0 {
            add(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            let t = da / (da - db);
            add((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
    }
    if !out.is_empty() {
        out.push(PathSegment::Close);
    }
    out
}

/// The outline of an image without a source, one device pixel wide inside the edge of `rect`, at
/// `scale` device pixels for a CSS px.
pub(crate) fn outline(rect: Rect, scale: f32) -> Option<DisplayItem> {
    (rect.width > 0.0 && rect.height > 0.0).then(|| DisplayItem::Border {
        rect,
        widths: [1.0 / scale.max(f32::MIN_POSITIVE); 4],
        colors: [MISSING_FRAME_COLOR; 4],
        styles: [BorderStyle::Solid; 4],
        radii: [(0.0, 0.0); 4],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crack_divides_each_shape() {
        let count = |width| icon(Rect::new(1.0, 2.0, width, 16.0), &Matrix::IDENTITY).count();
        // The sun is on one side of the crack only.
        assert_eq!(count(16.0), 7);
        assert_eq!(count(0.0), 0);
    }

    #[test]
    fn the_outline_is_one_device_pixel_wide() {
        let Some(DisplayItem::Border { widths, .. }) = outline(Rect::new(0.0, 0.0, 9.0, 9.0), 2.0)
        else {
            panic!("no border");
        };
        assert_eq!(widths, [0.5; 4]);
        assert_eq!(outline(Rect::new(0.0, 0.0, 9.0, 0.0), 2.0), None);
    }
}
