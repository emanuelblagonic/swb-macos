//! The symbols of list items that are shapes ([`swb_layout::ListSymbol`]).

use std::sync::Arc;

use swb_layout::svg::{DrawPaint, PathSegment, StrokeStyle, SvgPath};
use swb_layout::{KAPPA, ListSymbol, ListSymbolShape, Matrix, Point};
use swb_style::{Rgba, StrokeLinecap, StrokeLinejoin};

use super::super::items::DisplayItem;

/// Draws a list symbol whose pen position is `origin`.
pub(super) fn item(symbol: &ListSymbol, origin: Point, color: Rgba) -> DisplayItem {
    let rect = symbol.rect.translate(origin);
    if let Some(corners) = symbol.shape.corners() {
        let corner =
            |(x, y): (f32, f32)| Point::new(rect.x + x * rect.width, rect.y + y * rect.height);
        return DisplayItem::Polygon {
            points: Arc::from(corners.map(corner)),
            color,
        };
    }
    let radius = rect.width / 2.0;
    if symbol.shape == ListSymbolShape::Circle
        && let Some(path) = circle(radius)
    {
        // The edge of a border would be moved to whole device pixels.
        return DisplayItem::StrokePath {
            path: Arc::new(path),
            transform: Matrix::translate(rect.x + radius, rect.y + radius),
            paint: DrawPaint::Color(color),
            stroke: Arc::new(StrokeStyle {
                width: symbol.stroke,
                cap: StrokeLinecap::Butt,
                join: StrokeLinejoin::Miter,
                miter_limit: 4.0,
                dashes: None,
                dash_offset: 0.0,
            }),
            anti_alias: true,
        };
    }
    let round = symbol.shape != ListSymbolShape::Square;
    DisplayItem::Rect {
        rect,
        radii: [if round { (radius, radius) } else { (0.0, 0.0) }; 4],
        color,
    }
}

/// A circle around the origin; `None` without a size.
fn circle(r: f32) -> Option<SvgPath> {
    const K: f32 = KAPPA;
    let p = |x: f32, y: f32| Point::new(x * r, y * r);
    SvgPath::from_segments(&[
        PathSegment::MoveTo(p(1.0, 0.0)),
        PathSegment::CubicTo(p(1.0, K), p(K, 1.0), p(0.0, 1.0)),
        PathSegment::CubicTo(p(-K, 1.0), p(-1.0, K), p(-1.0, 0.0)),
        PathSegment::CubicTo(p(-1.0, -K), p(-K, -1.0), p(0.0, -1.0)),
        PathSegment::CubicTo(p(K, -1.0), p(1.0, -K), p(1.0, 0.0)),
        PathSegment::Close,
    ])
}
