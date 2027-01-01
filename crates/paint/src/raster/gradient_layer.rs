//! Drawing the gradients of a display list: one gradient in a box, and the
//! tiles of a gradient layer (CSS Images 3 §3.1, `background-image` and
//! mask layers). The color math is in `gradient.rs` and `linear.rs`, `radial.rs`
//! and `conic.rs`.

use swb_layout::{Point, Rect};
use swb_style::Rgba;
use tiny_skia::{FilterQuality, IntSize, Paint, Pattern, SpreadMode, Transform};

use super::gradient::{GradientRef, degenerate_color, gradient_line, gradient_shader};
use super::shaded::PointShader;
use super::{
    Edges, ROW_COST_PIXELS, Rasterizer, SHADER_BAND, is_tiled, render_size, skia_rect, snap,
};
use crate::svg::MAX_RENDER_PIXELS;

/// The most visible tiles of a gradient mask layer that are drawn one by
/// one; with more, one tile is rendered and repeated as an image.
pub(crate) const MAX_GRADIENT_TILES: i64 = 16;

/// The most pixels of a gradient of [`PointShader`] that are rendered at once, in
/// a band of rows (4 MB).
const SHADED_BAND_PIXELS: f64 = 1_048_576.0;

impl Rasterizer<'_> {
    /// Fills the part of `rect` inside `clip` with a linear gradient. The
    /// gradient line goes through the center of `rect` at the gradient
    /// angle, with the length that CSS Images 3 §3.1.1 defines
    /// (<https://www.w3.org/TR/css-images-3/#linear-gradient-syntax>).
    fn linear_gradient(
        &mut self,
        rect: Rect,
        clip: Rect,
        gradient: &swb_style::LinearGradient,
        current: Rgba,
    ) {
        let n = gradient.stops.len();
        let Some(fill) = rect.intersection(&clip) else {
            return;
        };
        if n == 0 {
            return;
        }
        let (start, end, line_len) =
            gradient_line(rect, gradient.angle_in(rect.width, rect.height));
        let start = self.to_device_point(start);
        let end = self.to_device_point(end);
        let shader = gradient_shader(
            gradient,
            current,
            line_len,
            (start, end),
            Transform::identity(),
        );
        let Some(shader) = shader else {
            // A single stop or degenerate line.
            if let Some(c) = degenerate_color(gradient) {
                self.fill_rect(fill, &[(0.0, 0.0); 4], c.resolve(current));
            }
            return;
        };
        let pieces = self.pieces(snap(self.to_device(fill)));
        for piece in pieces {
            if let Some(bands) = self.shader_bands(piece) {
                for (top, part) in bands {
                    self.linear_band(gradient, current, line_len, (start, end), (top, part));
                }
                continue;
            }
            let Some(r) = skia_rect(piece) else {
                continue;
            };
            let paint = Paint {
                shader: shader.clone(),
                anti_alias: false,
                ..Paint::default()
            };
            self.draw(piece, |p, t, m| p.fill_rect(r, &paint, t, m));
        }
    }

    /// Fills `part` (whole target device px, inside one band of
    /// `Rasterizer::shader_bands` that starts at the row `top`) with a
    /// linear gradient from `start` to `end` (target device px). The
    /// gradient is drawn into the rows of the band with coordinates that
    /// start at the band's first row and the surface's first column (or the
    /// surface's first row, if lower): the same values at every scroll
    /// offset of whole device px (ADR 0075). The clips are rectangles of
    /// whole pixels: they cut `part`.
    fn linear_band(
        &mut self,
        gradient: &swb_style::LinearGradient,
        current: Rgba,
        line_len: f32,
        (start, end): (Point, Point),
        (top, part): (f32, Rect),
    ) {
        let (Some(surface), Some(visible)) = (self.surface_rect(), self.visible_area()) else {
            return;
        };
        let Some(part) = part.intersection(&visible) else {
            return;
        };
        let Some((mut rows, first)) = self.surface_rows(top, top + SHADER_BAND) else {
            return;
        };
        let origin = Point::new(surface.x, first);
        let local = |p: Point| Point::new(p.x - origin.x, p.y - origin.y);
        let shader = gradient_shader(
            gradient,
            current,
            line_len,
            (local(start), local(end)),
            Transform::identity(),
        );
        let (Some(shader), Some(r)) = (shader, skia_rect(part.translate(local(Point::default()))))
        else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: false,
            ..Paint::default()
        };
        rows.fill_rect(r, &paint, Transform::identity(), None);
    }

    /// Fills the part of `rect` inside `clip` with tiles of a gradient. A
    /// tile that covers it is drawn as one gradient (the tile is the
    /// gradient's box); copies are drawn by `gradient_tiles`.
    pub(super) fn gradient_layer(
        &mut self,
        rect: Rect,
        tile: Rect,
        clip: Rect,
        gradient: GradientRef<'_>,
        current: Rgba,
    ) {
        let Some(area) = rect.intersection(&clip) else {
            return;
        };
        if is_tiled(area, tile) {
            self.gradient_tiles(gradient, current, area, tile);
        } else {
            let shader = PointShader::new(gradient, current, tile.width, tile.height);
            self.gradient_copy(tile, area, gradient, (current, shader.as_ref()));
        }
    }

    /// Draws one gradient whose box is `rect` in the part `clip` of it. `shader` is its
    /// [`PointShader`], made once for all copies.
    fn gradient_copy(
        &mut self,
        rect: Rect,
        clip: Rect,
        gradient: GradientRef<'_>,
        (current, shader): (Rgba, Option<&PointShader>),
    ) {
        match (gradient, shader) {
            (_, Some(shader)) => self.shaded_gradient(rect, clip, shader),
            (GradientRef::Linear(g), None) if !gradient.is_shaded() => {
                self.linear_gradient(rect, clip, g, current);
            }
            // No color stops.
            _ => {}
        }
    }

    /// Fills the part of `rect` inside `clip` with a gradient whose pixels swb computes: the color
    /// of each device pixel is the one at its center
    /// ([`PointShader`]), in bands that bound the memory.
    fn shaded_gradient(&mut self, rect: Rect, clip: Rect, shader: &PointShader) {
        let Some(fill) = rect.intersection(&clip) else {
            return;
        };
        if let Some(color) = shader.solid() {
            self.fill_rect(fill, &[(0.0, 0.0); 4], color);
            return;
        }
        let Some(visible) = self.visible_area() else {
            return;
        };
        let origin = self.to_device_point(rect.origin());
        let scale = f64::from(self.params.scale);
        for piece in self.pieces(snap(self.to_device(fill))) {
            if let Some(piece) = piece.intersection(&visible) {
                self.shaded_piece(shader, piece, (origin, scale));
            }
        }
    }

    /// Draws the device pixels of `piece` (whole pixels) of a shaded
    /// gradient whose box starts at the device point `origin` and is scaled
    /// by `scale`.
    fn shaded_piece(&mut self, shader: &PointShader, piece: Rect, (origin, scale): (Point, f64)) {
        let width = piece.width.max(1.0);
        // At most `SHADED_BAND_PIXELS` pixels in memory at a time.
        let rows = ((SHADED_BAND_PIXELS / f64::from(width)).floor() as f32).max(1.0);
        let mut y = piece.y;
        while y < piece.bottom() {
            let height = rows.min(piece.bottom() - y);
            let band = Rect::new(piece.x, y, width, height);
            y += height;
            let (Some(size), Some(r)) = (
                IntSize::from_wh(width as u32, height as u32),
                skia_rect(band),
            ) else {
                continue;
            };
            let to_box = |device: f32, from: f32| (f64::from(device) - f64::from(from)) / scale;
            let Some(pixmap) = shader.render(
                (size.width(), size.height()),
                (to_box(band.x, origin.x), to_box(band.y, origin.y)),
                (1.0 / scale, 1.0 / scale),
            ) else {
                continue;
            };
            let paint = Paint {
                shader: Pattern::new(
                    pixmap.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Nearest,
                    1.0,
                    Transform::from_translate(band.x, band.y),
                ),
                anti_alias: false,
                ..Paint::default()
            };
            self.draw(band, |p, t, m| p.fill_rect(r, &paint, t, m));
        }
    }

    /// Fills `area` with tiles of a gradient: each tile contains
    /// the whole gradient (CSS Images 3 §3.1). A few visible tiles are
    /// drawn one by one; more are rendered once and drawn like an image
    /// (charged to the mask work).
    pub(super) fn gradient_tiles(
        &mut self,
        gradient: GradientRef<'_>,
        current: Rgba,
        area: Rect,
        tile: Rect,
    ) {
        let Some(visible) = self
            .visible_area()
            .and_then(|v| v.intersection(&self.to_device(area)))
        else {
            return;
        };
        match self.tile_plan(area, tile, visible) {
            TilePlan::Copies { columns, rows, .. } => {
                let shader = PointShader::new(gradient, current, tile.width, tile.height);
                for row in rows.0..rows.1 {
                    for column in columns.0..columns.1 {
                        let copy = Rect::new(
                            tile.x + column as f32 * tile.width,
                            tile.y + row as f32 * tile.height,
                            tile.width,
                            tile.height,
                        );
                        if let Some(part) = copy.intersection(&area) {
                            self.gradient_copy(copy, part, gradient, (current, shader.as_ref()));
                        }
                    }
                }
            }
            TilePlan::Rendered { size, .. } => {
                if let Some(pixmap) = gradient.tile(current, tile, size) {
                    self.image(&pixmap, None, (area, tile, area), Edges::Snapped);
                }
            }
            TilePlan::Nothing => {}
        }
    }

    /// How a gradient layer with `tile`s in `area` (CSS px) is drawn where
    /// `visible` (device px) shows it: at most [`MAX_GRADIENT_TILES`]
    /// visible tiles one by one (exact, also for hard stops), else one
    /// rendered tile repeated as an image. The rendered tile has at most
    /// four times the visible pixels, but may always have 1 Mpx (a tile
    /// can be much longer than the area in one direction, and most of the
    /// area can be outside the layer); a smaller rendering is scaled up.
    pub(super) fn tile_plan(&self, area: Rect, tile: Rect, visible: Rect) -> TilePlan {
        let device_tile = self.to_device(tile);
        if !is_tiled(area, tile) {
            return TilePlan::Copies {
                columns: (0, 1),
                rows: (0, 1),
                visible_rows: visible.height,
            };
        }
        // The visible tiles, by column and row (saturating: NaN gives 0).
        let index = |v: f32| v as i64;
        let columns = (
            index(((visible.x - device_tile.x) / device_tile.width).floor()),
            index(((visible.right() - device_tile.x) / device_tile.width).ceil()),
        );
        let rows = (
            index(((visible.y - device_tile.y) / device_tile.height).floor()),
            index(((visible.bottom() - device_tile.y) / device_tile.height).ceil()),
        );
        let (column_count, row_count) = (
            columns.1.saturating_sub(columns.0),
            rows.1.saturating_sub(rows.0),
        );
        if column_count <= 0 || row_count <= 0 {
            return TilePlan::Nothing;
        }
        if column_count.saturating_mul(row_count) <= MAX_GRADIENT_TILES {
            return TilePlan::Copies {
                columns,
                rows,
                visible_rows: visible.height,
            };
        }
        let floor = (device_tile.width * device_tile.height).min(1024.0 * 1024.0);
        let max_pixels = (4.0 * visible.width * visible.height)
            .max(floor)
            .clamp(1.0, MAX_RENDER_PIXELS as f32) as u32;
        match render_size(device_tile, max_pixels) {
            Some(size) => TilePlan::Rendered {
                size,
                visible_rows: visible.height,
            },
            None => TilePlan::Nothing,
        }
    }
}

/// How a gradient mask layer is drawn (see [`Rasterizer::tile_plan`]).
pub(super) enum TilePlan {
    /// One gradient per visible tile: the columns and rows (end
    /// exclusive) relative to the first tile.
    Copies {
        columns: (i64, i64),
        rows: (i64, i64),
        /// The visible rows (device px).
        visible_rows: f32,
    },
    /// One tile rendered at `size` and repeated.
    Rendered { size: IntSize, visible_rows: f32 },
    /// Nothing to draw.
    Nothing,
}

impl TilePlan {
    /// The work beyond the layer's pixels, for the mask budget: the rows
    /// of each drawn copy, or the rendered tile (pixels and rows) and the
    /// rows of the image drawing.
    pub(super) fn work(&self) -> u64 {
        let rows = |r: f32| (r.max(0.0) as u64).saturating_mul(ROW_COST_PIXELS);
        match self {
            TilePlan::Copies {
                columns,
                rows: copy_rows,
                visible_rows,
            } => {
                let copies = columns
                    .1
                    .saturating_sub(columns.0)
                    .saturating_mul(copy_rows.1.saturating_sub(copy_rows.0));
                rows(*visible_rows).saturating_mul(u64::try_from(copies).unwrap_or(0))
            }
            TilePlan::Rendered { size, visible_rows } => {
                let tile = u64::from(size.height())
                    .saturating_mul(u64::from(size.width()).saturating_add(ROW_COST_PIXELS));
                tile.saturating_add(rows(*visible_rows))
            }
            TilePlan::Nothing => 0,
        }
    }
}
