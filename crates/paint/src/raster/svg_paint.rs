//! The paints of the paths of inline SVG (ADR 0194): a color, a gradient or a
//! pattern as a shader of tiny-skia, in the space of the path.
//!
//! A tile of a pattern is drawn once into a pixmap of whole pixels, at the
//! resolution of the target, and the pixmap repeats. The rasterizer keeps the
//! last tile: the shapes that share a pattern usually follow each other. A tile
//! above [`MAX_TILE_PIXELS`] is drawn at a lower resolution.

use std::rc::Rc;
use std::sync::Arc;

use swb_layout::svg::{
    DrawPaint, GradientLine, GradientPaint, PatternPaint, SpreadMethod, SvgDrawItem,
};
use swb_layout::{Matrix, Point, Rect};
use swb_text::Glyphs;
use tiny_skia::{
    FilterQuality, GradientStop, LinearGradient, Paint, Pattern, Pixmap, RadialGradient, Shader,
    SpreadMode,
};

use super::geometry::{solid_paint, to_skia_color};
use super::path::skia_transform;
use super::transform_layer::GroupItems;
use super::{ImageSource, MAX_TRANSFORM_DEPTH, Rasterizer};
use crate::path_cost::PATH;
use crate::{group_bounds, inline_svg};

/// The most pixels of the tile of a pattern: 4 Mpx.
const MAX_TILE_PIXELS: f64 = 4_194_304.0;

/// The most pixels of a side of the tile.
const MAX_TILE_SIDE: f64 = 8192.0;

/// The work of a pixel of a linear and of a radial gradient, in pixels of a color.
/// Measured on an Apple M1 Max with paths of 2000 x 1400 px (a color takes 3.6 ns per
/// pixel there): 1.9, and 2.4 to 3.1 (with a focal point).
const LINEAR: f64 = 2.0;
const RADIAL: f64 = 3.2;

/// The work that a stop adds to each pixel of a gradient, in the same unit: the
/// shader looks through the stops (measured: 16 stops add 0.9, 256 stops 4).
const STOP: f64 = 0.05;

/// The work of a pixel of a pattern, in the same unit: 3 where the tiles are
/// aligned to the pixels, 7 where they are turned.
const TILED: f64 = 7.0;

/// A tile of a pattern.
pub(super) struct Tile {
    items: Arc<[SvgDrawItem]>,
    /// From the space of the items to the pixels of the tile.
    content: Matrix,
    pixmap: Pixmap,
}

/// The paint of a path for tiny-skia, with what it borrows.
pub(super) struct PathPaint<'a> {
    paint: &'a DrawPaint,
    tile: Option<Rc<Tile>>,
}

impl PathPaint<'_> {
    /// The shader in the coordinates that `space` maps the coordinates of the
    /// path to; `None` if it paints nothing.
    pub(super) fn paint(&self, space: &Matrix, anti_alias: bool) -> Option<Paint<'_>> {
        let shader = match self.paint {
            DrawPaint::Color(color) => return Some(solid_paint(*color, anti_alias)),
            DrawPaint::Gradient(gradient) => gradient_shader(gradient, space)?,
            DrawPaint::Pattern(pattern) => {
                let pixmap = &self.tile.as_ref()?.pixmap;
                // From the pixels of the tile to its size.
                let pixels = Matrix::new(
                    pattern.size.width / pixmap.width() as f32,
                    0.0,
                    0.0,
                    pattern.size.height / pixmap.height() as f32,
                    0.0,
                    0.0,
                );
                let transform = space.multiply(&pattern.transform).multiply(&pixels);
                transform.invert()?;
                Pattern::new(
                    pixmap.as_ref(),
                    SpreadMode::Repeat,
                    FilterQuality::Bilinear,
                    pattern.opacity,
                    skia_transform(&transform),
                )
            }
        };
        Some(Paint {
            shader,
            anti_alias,
            ..Paint::default()
        })
    }
}

/// True if `paint` draws nothing.
pub(super) fn is_transparent(paint: &DrawPaint) -> bool {
    match paint {
        DrawPaint::Color(color) => color.is_transparent(),
        DrawPaint::Gradient(gradient) => gradient.opacity <= 0.0,
        DrawPaint::Pattern(pattern) => pattern.opacity <= 0.0 || pattern.items.is_empty(),
    }
}

/// The work of a pixel of `paint`, in pixels of a color.
pub(crate) fn pixel_work(paint: &DrawPaint) -> f64 {
    match paint {
        DrawPaint::Color(_) => 1.0,
        DrawPaint::Gradient(gradient) => {
            let line = match gradient.line {
                GradientLine::Linear(..) => LINEAR,
                GradientLine::Radial(..) => RADIAL,
            };
            line + STOP * gradient.stops.len() as f64
        }
        DrawPaint::Pattern(_) => TILED,
    }
}

fn gradient_shader(gradient: &GradientPaint, space: &Matrix) -> Option<Shader<'static>> {
    let stops: Vec<GradientStop> = gradient
        .stops
        .iter()
        .map(|&(offset, color)| GradientStop::new(offset, to_skia_color(color)))
        .collect();
    let mode = match gradient.spread {
        SpreadMethod::Pad => SpreadMode::Pad,
        SpreadMethod::Reflect => SpreadMode::Reflect,
        SpreadMethod::Repeat => SpreadMode::Repeat,
    };
    let transform = space.multiply(&gradient.transform);
    if !transform.is_finite() {
        return None;
    }
    let transform = skia_transform(&transform);
    let point = |p: Point| tiny_skia::Point::from_xy(p.x, p.y);
    let mut shader = match gradient.line {
        GradientLine::Linear(start, end) => {
            LinearGradient::new(point(start), point(end), stops, mode, transform)
        }
        GradientLine::Radial((start, start_radius), (end, end_radius)) => RadialGradient::new(
            point(start),
            start_radius,
            point(end),
            end_radius,
            stops,
            mode,
            transform,
        ),
    }?;
    if gradient.opacity < 1.0 {
        shader.apply_opacity(gradient.opacity);
    }
    Some(shader)
}

/// The size in pixels of a tile whose sides are `width` and `height` device px
/// long, at most the limits.
fn tile_pixels(width: f64, height: f64) -> Option<(u32, u32)> {
    let valid = |v: f64| v.is_finite() && v > 0.0;
    if !(valid(width) && valid(height)) {
        return None;
    }
    // A size that is a whole number but for rounding stays it.
    let whole = |v: f64| (v - 0.01).ceil().clamp(1.0, MAX_TILE_SIDE);
    let (mut w, mut h) = (whole(width), whole(height));
    let reduction = (MAX_TILE_PIXELS / (w * h)).sqrt();
    if reduction < 1.0 {
        w = (w * reduction).floor().max(1.0);
        h = (h * reduction).floor().max(1.0);
    }
    Some((w as u32, h as u32))
}

/// The pixels of a tile of `pattern` for a path that `device` maps to pixels, and the matrix
/// from the space of its items to them; `None` if the pattern draws nothing.
pub(crate) fn pattern_tile(
    pattern: &PatternPaint,
    device: &Matrix,
) -> Option<((u32, u32), Matrix)> {
    let m = device.multiply(&pattern.transform);
    let length = |x: f32, y: f32| f64::from(x).hypot(f64::from(y));
    let (size, across, down) = (pattern.size, length(m.a, m.b), length(m.c, m.d));
    let (width, height) = tile_pixels(
        f64::from(size.width) * across,
        f64::from(size.height) * down,
    )?;
    let content = Matrix::new(
        width as f32 / size.width,
        0.0,
        0.0,
        height as f32 / size.height,
        0.0,
        0.0,
    )
    .multiply(&pattern.content);
    Some(((width, height), content))
}

impl Rasterizer<'_> {
    /// `paint` with the tile that it needs, for a path that `device` maps to
    /// target device px; `None` if it draws nothing or the tile does not fit
    /// into the budgets.
    pub(super) fn path_paint<'p>(
        &mut self,
        paint: &'p DrawPaint,
        device: &Matrix,
        fonts: &Glyphs<'_>,
        images: &dyn ImageSource,
    ) -> Option<PathPaint<'p>> {
        let tile = match paint {
            DrawPaint::Pattern(pattern) => Some(self.pattern_tile(pattern, device, fonts, images)?),
            _ => None,
        };
        Some(PathPaint { paint, tile })
    }

    fn pattern_tile(
        &mut self,
        pattern: &PatternPaint,
        device: &Matrix,
        fonts: &Glyphs<'_>,
        images: &dyn ImageSource,
    ) -> Option<Rc<Tile>> {
        let ((width, height), content) = pattern_tile(pattern, device)?;
        if let Some(tile) = &self.tile
            && Arc::ptr_eq(&tile.items, &pattern.items)
            && tile.content == content
            && (tile.pixmap.width(), tile.pixmap.height()) == (width, height)
        {
            return Some(Rc::clone(tile));
        }
        let pixels = u64::from(width) * u64::from(height);
        let fits =
            self.budget.transform_pixels.saturating_add(pixels) <= self.budget.max_transform_pixels;
        if self.depth >= MAX_TRANSFORM_DEPTH || !fits {
            self.budget.skipped.transforms = true;
            return None;
        }
        // The conversion of the items, before it is done: without a budget, many
        // shapes with patterns of their own would repeat it.
        if !self.path_work_fits(PATH * pattern.items.len() as f64) {
            return None;
        }
        let mut pixmap = self.layer_pixmap(width, height)?;
        self.budget.transform_pixels += pixels;
        let mut items = inline_svg::items(pattern.items.iter().cloned(), &content);
        group_bounds::finish_groups(&mut items);
        let ends = group_bounds::transform_ends(&items);
        let group = GroupItems {
            items: &items,
            range: 0..items.len(),
            ends: &ends,
        };
        let whole = Rect::new(0.0, 0.0, width as f32, height as f32);
        self.draw_nested(
            &mut pixmap,
            (Point::default(), 1.0),
            (whole, None),
            group,
            (fonts, images),
        );
        self.release(&pixmap);
        let tile = Rc::new(Tile {
            items: Arc::clone(&pattern.items),
            content,
            pixmap,
        });
        self.tile = Some(Rc::clone(&tile));
        Some(tile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_has_whole_pixels_within_the_limits() {
        assert_eq!(tile_pixels(20.000_001, 9.5), Some((20, 10)));
        assert_eq!(tile_pixels(0.001, 3.0), Some((1, 3)));
        assert_eq!(tile_pixels(0.0, 3.0), None);
        assert_eq!(tile_pixels(f64::NAN, 3.0), None);
        let (w, h) = tile_pixels(1e9, 1e9).unwrap();
        assert!(f64::from(w) * f64::from(h) <= MAX_TILE_PIXELS);
        assert_eq!(tile_pixels(1e9, 1.0), Some((8192, 1)));
    }
}
