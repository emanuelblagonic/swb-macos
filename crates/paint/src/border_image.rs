//! The geometry of `border-image` (CSS Backgrounds 3 §6,
//! <https://drafts.csswg.org/css-backgrounds-3/#border-images>): the nine
//! parts of the image and the areas that they fill. The rasterizer draws
//! them (`raster/border_image.rs`).

use std::sync::Arc;

use swb_layout::{NaturalSize, Rect};
use swb_style::{
    BorderImageRepeat, BorderImageSide, ComputedStyle, ConicGradient, Image, LinearGradient,
    RadialGradient, SliceEdge,
};

use crate::background;
use crate::display_list::ImageRef;

/// What a border image shows.
#[derive(Clone, Debug, PartialEq)]
pub enum BorderImageSource {
    /// An image at a URL.
    Image(ImageRef),
    /// A linear gradient.
    Linear(Arc<LinearGradient>),
    /// A radial gradient.
    Radial(Arc<RadialGradient>),
    /// A conic gradient.
    Conic(Arc<ConicGradient>),
}

/// A border image with its used values (CSS px).
#[derive(Clone, Debug, PartialEq)]
pub struct BorderImage {
    /// The image.
    pub source: BorderImageSource,
    /// The size of the image: its natural size, or that of `area` for an
    /// image without one.
    pub size: (f32, f32),
    /// The slices of the image: top, right, bottom, left, within its size.
    pub slices: [f32; 4],
    /// True if the middle part paints.
    pub fill: bool,
    /// The border image area.
    pub area: Rect,
    /// The widths of the parts inside the area: top, right, bottom, left.
    pub widths: [f32; 4],
    /// How the parts between the corners fill their areas: horizontal,
    /// vertical.
    pub repeat: [BorderImageRepeat; 2],
}

/// How the copies of one part lie along one axis of its area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Copies {
    /// The start of a copy, from the start of the area (the first one that
    /// shows, or before it).
    pub(crate) first: f32,
    /// The size of a copy.
    pub(crate) size: f32,
    /// The distance between the starts of two copies.
    pub(crate) step: f32,
    /// The number of copies that cover the area from `first`.
    pub(crate) count: f32,
}

impl Copies {
    fn one(size: f32) -> Copies {
        Copies {
            first: 0.0,
            size,
            step: size,
            count: 1.0,
        }
    }

    /// The copies of a part that is `size` px long, in an area of `length`
    /// px; `None` if none fits (`space`).
    fn new(size: f32, length: f32, repeat: BorderImageRepeat) -> Option<Copies> {
        // A part of no size, or a scale out of the range: one copy.
        if !(size > 0.0 && size.is_finite() && (length / size).is_finite()) {
            return Some(Copies::one(length));
        }
        Some(match repeat {
            BorderImageRepeat::Stretch => Copies::one(length),
            // One copy is centered.
            BorderImageRepeat::Repeat => {
                let start = (length - size) / 2.0;
                let before = (start / size).ceil().max(0.0);
                let first = start - before * size;
                Copies {
                    first,
                    size,
                    step: size,
                    count: ((length - first) / size).ceil(),
                }
            }
            BorderImageRepeat::Round => {
                let count = (length / size).round().max(1.0);
                Copies {
                    first: 0.0,
                    size: length / count,
                    step: length / count,
                    count,
                }
            }
            BorderImageRepeat::Space => {
                let count = (length / size).floor();
                if count < 1.0 {
                    return None;
                }
                let gap = (length - count * size) / (count + 1.0);
                Copies {
                    first: gap,
                    size,
                    step: size + gap,
                    count,
                }
            }
        })
    }
}

/// One of the nine parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Part {
    /// The part of the image, in the coordinates of [`BorderImage::size`].
    pub(crate) from: Rect,
    /// The area that it fills.
    pub(crate) to: Rect,
    /// Its copies in the area.
    pub(crate) x: Copies,
    /// See `x`.
    pub(crate) y: Copies,
}

impl Part {
    /// The part with one copy in its area.
    pub(crate) fn stretched(self) -> Part {
        Part {
            x: Copies::one(self.to.width),
            y: Copies::one(self.to.height),
            ..self
        }
    }
}

impl BorderImage {
    /// The border image of a box with the border box `rect` and the border
    /// widths `border` (top, right, bottom, left); `None` if the box has
    /// none or its image has no size yet, so that the border styles paint.
    pub(crate) fn new(
        style: &ComputedStyle,
        rect: Rect,
        border: [f32; 4],
        size: impl FnOnce(&ImageRef) -> Option<NaturalSize>,
    ) -> Option<BorderImage> {
        let rare = style.rare();
        let source = match rare.border_image_source.as_ref()? {
            Image::Url(url) => BorderImageSource::Image(ImageRef::Url(Arc::clone(url))),
            Image::LinearGradient(g) => BorderImageSource::Linear(Arc::clone(g)),
            Image::RadialGradient(g) => BorderImageSource::Radial(Arc::clone(g)),
            Image::ConicGradient(g) => BorderImageSource::Conic(Arc::clone(g)),
        };
        let mut outsets = [0.0; 4];
        let sides = outsets.iter_mut().zip(&rare.border_image_outset);
        for ((used, side), border) in sides.zip(border) {
            *used = match side {
                BorderImageSide::Number(n) => n * border,
                BorderImageSide::Length(l) => l.resolve(0.0),
                BorderImageSide::Auto => 0.0,
            };
        }
        let [top, right, bottom, left] = outsets;
        let area = Rect::new(
            rect.x - left,
            rect.y - top,
            rect.width + left + right,
            rect.height + top + bottom,
        );
        let natural = match &source {
            BorderImageSource::Image(image) => size(image)?,
            _ => NaturalSize::default(),
        };
        let (width, height) = background::concrete_size(area, &natural);
        // Along the axis of side `i`.
        let axis = |i: usize, (w, h): (f32, f32)| if i.is_multiple_of(2) { h } else { w };
        let mut slices = [0.0; 4];
        let edges = slices.iter_mut().zip(rare.border_image_slice.edges);
        for (i, (slice, edge)) in edges.enumerate() {
            let size = axis(i, (width, height));
            *slice = match edge {
                SliceEdge::Number(n) => n.min(size),
                SliceEdge::Percentage(f) => (f * size).min(size),
            };
        }
        let mut widths = [0.0; 4];
        let sides = widths.iter_mut().zip(&rare.border_image_width);
        for (i, ((used, side), (slice, border))) in sides.zip(slices.iter().zip(border)).enumerate()
        {
            *used = match side {
                BorderImageSide::Auto => *slice,
                BorderImageSide::Number(n) => n * border,
                BorderImageSide::Length(l) => l.resolve(axis(i, (area.width, area.height))),
            }
            .max(0.0);
        }
        // Opposite parts that would overlap: all become smaller.
        let [t, r, b, l] = widths;
        let factor = (area.width / (l + r)).min(area.height / (t + b));
        if factor < 1.0 {
            widths = widths.map(|w| w * factor);
        }
        let image = BorderImage {
            source,
            size: (width, height),
            slices,
            fill: rare.border_image_slice.fill,
            area,
            widths,
            repeat: rare.border_image_repeat,
        };
        let numbers = [area.x, area.y, area.width, area.height, width, height];
        let finite = numbers.iter().chain(&image.widths).all(|v| v.is_finite());
        finite.then_some(image)
    }

    /// The parts that paint. `area` is where the border image area is and
    /// `widths` are the widths there (both snapped to pixels), `scale` the
    /// pixels of a CSS px.
    pub(crate) fn parts(&self, area: Rect, widths: [f32; 4], scale: f32) -> Vec<Part> {
        let (width, height) = self.size;
        let [top, right, bottom, left] = self.slices;
        let columns = [
            (0.0, left, area.x, widths[3]),
            (
                left,
                width - left - right,
                area.x + widths[3],
                area.width - widths[3] - widths[1],
            ),
            (width - right, right, area.right() - widths[1], widths[1]),
        ];
        let rows = [
            (0.0, top, area.y, widths[0]),
            (
                top,
                height - top - bottom,
                area.y + widths[0],
                area.height - widths[0] - widths[2],
            ),
            (
                height - bottom,
                bottom,
                area.bottom() - widths[2],
                widths[2],
            ),
        ];
        // The scale of the parts beside each other: of the start side, or
        // the end side if that has none; else that of the page.
        let factor = |start: (f32, f32), end: (f32, f32)| {
            [start, end]
                .into_iter()
                .find(|(slice, width)| *slice > 0.0 && *width > 0.0)
                .map_or(scale, |(slice, width)| width / slice)
        };
        let across = factor((top, widths[0]), (bottom, widths[2]));
        let down = factor((left, widths[3]), (right, widths[1]));
        let mut parts = Vec::new();
        for (row, &(sy, sh, dy, dh)) in rows.iter().enumerate() {
            for (column, &(sx, sw, dx, dw)) in columns.iter().enumerate() {
                let empty = !(sw > 0.0 && sh > 0.0 && dw > 0.0 && dh > 0.0);
                if empty || (row == 1 && column == 1 && !self.fill) {
                    continue;
                }
                let x_factor = match row {
                    0 | 2 => dh / sh,
                    _ => across,
                };
                let y_factor = match column {
                    0 | 2 => dw / sw,
                    _ => down,
                };
                let x = if column == 1 {
                    Copies::new(sw * x_factor, dw, self.repeat[0])
                } else {
                    Some(Copies::one(dw))
                };
                let y = if row == 1 {
                    Copies::new(sh * y_factor, dh, self.repeat[1])
                } else {
                    Some(Copies::one(dh))
                };
                if let (Some(x), Some(y)) = (x, y) {
                    parts.push(Part {
                        from: Rect::new(sx, sy, sw, sh),
                        to: Rect::new(dx, dy, dw, dh),
                        x,
                        y,
                    });
                }
            }
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_fill_an_area() {
        let copies = |size, length, repeat| Copies::new(size, length, repeat);
        let c = copies(10.0, 75.0, BorderImageRepeat::Repeat).unwrap();
        assert_eq!((c.first, c.step, c.count), (-7.5, 10.0, 9.0));
        let c = copies(10.0, 75.0, BorderImageRepeat::Round).unwrap();
        assert_eq!((c.first, c.count), (0.0, 8.0));
        let c = copies(10.0, 75.0, BorderImageRepeat::Space).unwrap();
        assert_eq!((c.first, c.step, c.count), (0.625, 10.625, 7.0));
        assert_eq!(copies(80.0, 75.0, BorderImageRepeat::Space), None);
        // A size out of the range is one copy.
        for size in [0.0, f32::INFINITY, 1e-44] {
            let c = copies(size, 75.0, BorderImageRepeat::Round).unwrap();
            assert_eq!((c.size, c.count), (75.0, 1.0));
        }
    }
}
