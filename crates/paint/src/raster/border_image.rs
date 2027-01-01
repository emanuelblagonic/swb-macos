//! Drawing a border image (CSS Backgrounds 3 §6): each part of the image is
//! drawn at the scale of its area. Neighboring parts do not blend at their
//! edges, as in Chromium.

use std::ops::Range;

use swb_layout::{Point, Rect};
use swb_style::Rgba;
use swb_text::Glyphs;
use tiny_skia::{FilterQuality, Paint, Pattern, Pixmap, SpreadMode, Transform};

use super::gradient::{GradientRef, degenerate_color, gradient_line, gradient_shader};
use super::shaded::PointShader;
use super::{ImageSource, Rasterizer, skia_rect, snap, vector_render_size};
use crate::border_image::{BorderImage, BorderImageSource, Copies, Part};
use crate::image::ImageKind;

/// The most copies of a part that are drawn one by one (gradients, and
/// images with `space`); a part with more is stretched.
const MAX_COPIES: i64 = 1024;

/// The most visible copies of a part, without gaps, that are drawn one by one; with more, a
/// part whose copies are whole pixmaps is drawn as one repeating pattern.
const MAX_SEPARATE: i64 = 64;

/// The most pixels of a part of an image that is copied so that its edge
/// pixels do not blend with the parts beside it.
const MAX_CROP: u64 = 1 << 20;

impl Rasterizer<'_> {
    /// Draws a border image. `current` is `currentColor`.
    pub(super) fn border_image(
        &mut self,
        image: &BorderImage,
        nearest: bool,
        current: Rgba,
        (images, fonts): (&dyn ImageSource, &Glyphs<'_>),
    ) {
        let area = snap(self.to_device(image.area));
        let visible = self.visible_area();
        if visible.and_then(|v| v.intersection(&area)).is_none() {
            return;
        }
        let scale = self.params.scale;
        // Chromium rounds the widths of the parts down; the margin keeps a
        // width that is whole but for a rounding error.
        let widths = image.widths.map(|w| (w * scale + 0.01).floor());
        let parts = image.parts(area, widths, scale);
        match &image.source {
            BorderImageSource::Image(source) => {
                let Some(decoded) = images.image(source) else {
                    return;
                };
                match decoded.kind() {
                    ImageKind::Raster(pixmap) => self.image_parts(pixmap, image, &parts, nearest),
                    ImageKind::Vector(svg) => {
                        let (width, height) = image.size;
                        let device = Rect::new(0.0, 0.0, width * scale, height * scale);
                        let Some(size) = vector_render_size(device) else {
                            return;
                        };
                        let pixmap = match images.vector_cache() {
                            Some(cache) => cache.get(svg, size, image.size, self.vectors, fonts),
                            None if self.vectors.take(svg.render_work(size, image.size)) => {
                                svg.render(size, image.size, fonts).map(std::sync::Arc::new)
                            }
                            None => None,
                        };
                        if let Some(pixmap) = pixmap {
                            self.image_parts(&pixmap, image, &parts, nearest);
                        }
                    }
                }
            }
            BorderImageSource::Linear(g) => {
                self.gradient_parts(GradientRef::Linear(g), image.size, &parts, current);
            }
            BorderImageSource::Radial(g) => {
                self.gradient_parts(GradientRef::Radial(g), image.size, &parts, current);
            }
            BorderImageSource::Conic(g) => {
                self.gradient_parts(GradientRef::Conic(g), image.size, &parts, current);
            }
        }
    }

    /// Draws the parts of `pixmap`.
    fn image_parts(&mut self, pixmap: &Pixmap, image: &BorderImage, parts: &[Part], nearest: bool) {
        let (sx, sy) = (
            pixmap.width() as f32 / image.size.0,
            pixmap.height() as f32 / image.size.1,
        );
        for part in parts {
            let from = Rect::new(
                part.from.x * sx,
                part.from.y * sy,
                part.from.width * sx,
                part.from.height * sy,
            );
            let crop = crop(pixmap, from);
            let (source, from) = match &crop {
                Some((cropped, x, y)) => (cropped, from.translate(Point::new(-x, -y))),
                None => (pixmap, from),
            };
            let whole =
                source.width() as f32 == from.width && source.height() as f32 == from.height;
            let gaps = part.x.step != part.x.size || part.y.step != part.y.size;
            // Many copies side by side of a whole pixmap are one pattern. A few are drawn one
            // by one: Chromium clamps each copy at its edges, and a pattern would blend the
            // opposite edges of two copies (measured: `px-width-round-5`).
            if whole && !gaps && self.copies_in_view(part) > MAX_SEPARATE {
                let Some(visible) = self.visible_area().and_then(|v| v.intersection(&part.to))
                else {
                    continue;
                };
                // The pattern starts at the first visible copy: far from
                // it, its coordinates would lose their precision.
                let x = visible_copies(&part.x, part.to.x, visible.x, visible.right());
                let y = visible_copies(&part.y, part.to.y, visible.y, visible.bottom());
                let start = Point::new(
                    start_of_copy(&part.x, part.to.x, x.start),
                    start_of_copy(&part.y, part.to.y, y.start),
                );
                self.part_of_image(source, from, part, part.to, start, nearest);
                continue;
            }
            self.each_copy(part, |this, part, area, start| {
                this.part_of_image(source, from, part, area, start, nearest);
            });
        }
    }

    /// The number of copies of `part` that show.
    fn copies_in_view(&self, part: &Part) -> i64 {
        let Some(visible) = self.visible_area().and_then(|v| v.intersection(&part.to)) else {
            return 0;
        };
        let x = visible_copies(&part.x, part.to.x, visible.x, visible.right());
        let y = visible_copies(&part.y, part.to.y, visible.y, visible.bottom());
        let length = |r: &Range<i64>| r.end.saturating_sub(r.start).max(0);
        length(&x).saturating_mul(length(&y))
    }

    /// Calls `draw` for each visible copy of `part`, with its area and its
    /// start. The copies are counted in integers and
    /// placed in `f64`: in an area of 30,000,000 px an `f32` has no number
    /// for each copy.
    fn each_copy(&mut self, part: &Part, mut draw: impl FnMut(&mut Self, &Part, Rect, Point)) {
        let Some(visible) = self.visible_area().and_then(|v| v.intersection(&part.to)) else {
            return;
        };
        let ranges = |part: &Part| {
            (
                visible_copies(&part.x, part.to.x, visible.x, visible.right()),
                visible_copies(&part.y, part.to.y, visible.y, visible.bottom()),
            )
        };
        let mut part = *part;
        let (mut across, mut down) = ranges(&part);
        let length = |r: &Range<i64>| r.end.saturating_sub(r.start).max(0);
        if length(&across).saturating_mul(length(&down)) > MAX_COPIES {
            part = part.stretched();
            (across, down) = ranges(&part);
        }
        for j in down {
            let y = start_of_copy(&part.y, part.to.y, j);
            for i in across.clone() {
                let start = Point::new(start_of_copy(&part.x, part.to.x, i), y);
                let area = Rect::new(start.x, start.y, part.x.size, part.y.size);
                if let Some(area) = area.intersection(&part.to) {
                    draw(self, &part, area, start);
                }
            }
        }
    }

    /// Fills `area` with the part `from` of `source`; `start` is the start
    /// of a copy of `part`.
    fn part_of_image(
        &mut self,
        source: &Pixmap,
        from: Rect,
        part: &Part,
        area: Rect,
        start: Point,
        nearest: bool,
    ) {
        let (sx, sy) = (part.x.size / from.width, part.y.size / from.height);
        let x = start.x - from.x * sx;
        let y = start.y - from.y * sy;
        let exact = sx == 1.0 && sy == 1.0 && x.fract() == 0.0 && y.fract() == 0.0;
        // A copy drawn on its own clamps at its edges; the pattern of many copies repeats.
        let own = area.width <= part.x.size + 0.01 && area.height <= part.y.size + 0.01;
        let paint = Paint {
            shader: Pattern::new(
                source.as_ref(),
                if own {
                    SpreadMode::Pad
                } else {
                    SpreadMode::Repeat
                },
                if nearest || exact {
                    FilterQuality::Nearest
                } else {
                    FilterQuality::Bilinear
                },
                1.0,
                Transform::from_row(sx, 0.0, 0.0, sy, x, y),
            ),
            anti_alias: false,
            ..Paint::default()
        };
        self.fill_part(area, &paint);
    }

    /// Fills the whole pixels of `area`.
    fn fill_part(&mut self, area: Rect, paint: &Paint<'_>) {
        for piece in self.pieces(snap(area)) {
            if let Some(r) = skia_rect(piece) {
                self.draw(piece, |p, t, m| p.fill_rect(r, paint, t, m));
            }
        }
    }

    /// Draws the parts of a gradient whose box has `size`: the gradient is
    /// computed at the scale of each part.
    fn gradient_parts(
        &mut self,
        gradient: GradientRef<'_>,
        size: (f32, f32),
        parts: &[Part],
        current: Rgba,
    ) {
        let shaded = PointShader::new(gradient, current, size.0, size.1);
        if shaded.is_none() && gradient.is_shaded() {
            return;
        }
        for part in parts {
            self.each_copy(part, |this, part, area, start| {
                // From the box of the gradient to device px.
                let (sx, sy) = (
                    part.x.size / part.from.width,
                    part.y.size / part.from.height,
                );
                let x = start.x - part.from.x * sx;
                let y = start.y - part.from.y * sy;
                match (gradient, &shaded) {
                    (GradientRef::Linear(g), None) => {
                        let whole = Rect::new(0.0, 0.0, size.0, size.1);
                        let (start, end, length) = gradient_line(whole, g.angle_in(size.0, size.1));
                        let to_device = Transform::from_row(sx, 0.0, 0.0, sy, x, y);
                        let shader = gradient_shader(g, current, length, (start, end), to_device);
                        if let Some(shader) = shader {
                            let paint = Paint {
                                shader,
                                anti_alias: false,
                                ..Paint::default()
                            };
                            this.fill_part(area, &paint);
                        } else if let Some(color) = degenerate_color(g) {
                            let mut paint = Paint::default();
                            let c = color.resolve(current);
                            paint.set_color_rgba8(c.r, c.g, c.b, c.a);
                            this.fill_part(area, &paint);
                        }
                    }
                    (_, Some(shader)) => {
                        this.shaded_part(shader, snap(area), (x, y), (sx, sy));
                    }
                    _ => {}
                }
            });
        }
    }

    /// Draws the pixels of `area` (whole device px) of a shaded gradient
    /// whose box starts at `origin` and is scaled by `scale`.
    fn shaded_part(
        &mut self,
        shader: &PointShader,
        area: Rect,
        origin: (f32, f32),
        scale: (f32, f32),
    ) {
        let Some(area) = self
            .visible_area()
            .and_then(|v| v.intersection(&area))
            .map(snap)
        else {
            return;
        };
        let step = (1.0 / f64::from(scale.0), 1.0 / f64::from(scale.1));
        let start = (
            f64::from(area.x - origin.0) * step.0,
            f64::from(area.y - origin.1) * step.1,
        );
        if !(step.0.is_finite() && step.1.is_finite()) {
            return;
        }
        // The area is inside the surface, which bounds the memory.
        let pixels = shader.render((area.width as u32, area.height as u32), start, step);
        let Some(pixels) = pixels else {
            return;
        };
        let paint = Paint {
            shader: Pattern::new(
                pixels.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Nearest,
                1.0,
                Transform::from_translate(area.x, area.y),
            ),
            anti_alias: false,
            ..Paint::default()
        };
        self.fill_part(area, &paint);
    }
}

/// The numbers of the copies that show between `from` and `to` (device px),
/// for an area that starts at `area`. The first is at most the last copy.
fn visible_copies(copies: &Copies, area: f32, from: f32, to: f32) -> Range<i64> {
    let start = f64::from(area) + f64::from(copies.first);
    let (step, count) = (f64::from(copies.step), f64::from(copies.count));
    // The casts saturate, and NaN is 0.
    let first = ((f64::from(from) - start) / step).floor().max(0.0) as i64;
    let end = ((f64::from(to) - start) / step).ceil().min(count) as i64;
    first..end
}

/// Where the copy `i` starts (device px).
fn start_of_copy(copies: &Copies, area: f32, i: i64) -> f32 {
    (f64::from(area) + f64::from(copies.first) + i as f64 * f64::from(copies.step)) as f32
}

/// The pixels of `pixmap` that `from` touches, with their place; `None`
/// for a part that is large or empty.
fn crop(pixmap: &Pixmap, from: Rect) -> Option<(Pixmap, f32, f32)> {
    let left = (from.x.floor().max(0.0) as u32).min(pixmap.width());
    let top = (from.y.floor().max(0.0) as u32).min(pixmap.height());
    let right = (from.right().ceil().max(0.0) as u32).min(pixmap.width());
    let bottom = (from.bottom().ceil().max(0.0) as u32).min(pixmap.height());
    let (width, height) = (right.checked_sub(left)?, bottom.checked_sub(top)?);
    if u64::from(width) * u64::from(height) > MAX_CROP {
        return None;
    }
    let mut out = Pixmap::new(width, height)?;
    let stride = pixmap.width() as usize;
    let rows = pixmap.pixels().chunks_exact(stride).skip(top as usize);
    for (to, row) in out.pixels_mut().chunks_exact_mut(width as usize).zip(rows) {
        to.copy_from_slice(row.get(left as usize..right as usize)?);
    }
    Some((out, left as f32, top as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_beyond_the_integers_of_f32() {
        let copies = Copies {
            first: 0.0,
            size: 1.5,
            step: 1.5,
            count: 4e7,
        };
        // 17,000,000 copies above the window: `f32` counts to 16,777,216.
        let area = -25_500_000.0;
        let range = visible_copies(&copies, area, 0.0, 600.0);
        assert_eq!(range, 17_000_000..17_000_400);
        assert_eq!(start_of_copy(&copies, area, 17_000_001), 1.5);
        for bad in [0.0, f32::NAN, f32::INFINITY, -1.0, 1e-30] {
            let copies = Copies {
                step: bad,
                ..copies
            };
            let range = visible_copies(&copies, area, 0.0, 600.0);
            assert!(range.start >= 0, "{bad}");
        }
    }
}
