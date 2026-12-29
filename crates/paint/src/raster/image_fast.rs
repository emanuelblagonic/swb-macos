//! Fast paths of [`Rasterizer::image`] (M23 step 8c) for a single image
//! drawn with opacity 1 over a rectangle of whole pixels, or instead of its
//! pixels (a video frame): the drawing of a canvas, a video or an image that
//! fills the window in each frame. Each gives the bytes of the general path
//! (a tiny-skia pattern fill), measured as a black box (the tests here):
//!
//! - An image drawn 1:1 at whole pixels (nearest sampling, `sx = sy = 1`):
//!   [`composite::blend_over`], the integer source-over of a layer; an
//!   opaque pixel is a copy and a transparent one leaves the surface. The
//!   frame of a video replaces the pixels ([`composite::copy`]).
//! - An image scaled with bilinear sampling ([`bilinear`]): the
//!   arithmetic of the general path in `f32`, with the sample positions and
//!   weights of each column and each row computed once, and each source row
//!   converted to `f32` once instead of once for each sample.
//!
//! Large draws are divided among threads (`raster/parallel.rs`); the rows
//! are independent, so the bytes are the same.
//!
//! Other draws (tiles, nearest sampling at another scale, another blend
//! mode or opacity) take the general path, and so does a draw whose
//! rectangles are not whole pixels. The tests
//! (`raster/tests/image_fast.rs`) compare every combination of a source
//! channel, a source alpha and a backdrop channel at 1:1, and random draws,
//! with the general path; they pin the arithmetic to the pinned version of
//! tiny-skia.

use swb_layout::Rect;
use tiny_skia::{FilterQuality, Pixmap, PixmapMut};

use super::{REGION_SLACK, Rasterizer, composite, parallel, top_pixmap};

#[cfg(test)]
thread_local! {
    /// Tests: draw every image with the general path.
    pub(super) static GENERAL_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Tests: the draws of each fast path (1:1, bilinear) so far.
    pub(super) static FAST_DRAWS: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
}

/// The largest coordinate (device px) of a fast draw: whole numbers up to
/// it are exact in `f32` and in `i32`.
const MAX_COORDINATE: f32 = 16_777_216.0;

/// The longest side (px) of a surface that the general path draws in one
/// part: [`bilinear`] gives its bytes only on such surfaces (see
/// [`Rasterizer::draw_fast`]). 8192 is the measured limit; one pixel less
/// keeps a margin.
const MAX_UNSPLIT_SIDE: f32 = 8191.0;

/// `1 / 255` as the general path converts a channel to `f32`.
const CHANNEL_SCALE: f32 = 1.0 / 255.0;

/// A fast path that applies to a draw (see the module documentation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FastImage {
    sampling: Sampling,
    /// Source-over; else the image replaces the pixels of the surface.
    over: bool,
}

/// How a fast path samples the image.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sampling {
    /// 1:1 at whole pixels.
    OneToOne,
    /// Bilinear sampling with the scale factors `sx` and `sy` (the general
    /// path's, `tile.width / source width`).
    Bilinear { sx: f32, sy: f32 },
}

impl FastImage {
    /// The fast path for a draw of `tile` (device px, snapped to whole
    /// pixels) with `quality` and the scale factors `sx` and `sy`, if one
    /// applies. The draw is one of a single image (no tiles) with opacity
    /// 1; `over`: with source-over, else instead of the surface's pixels.
    pub(super) fn choose(
        over: bool,
        tile: Rect,
        quality: FilterQuality,
        (sx, sy): (f32, f32),
    ) -> Option<FastImage> {
        #[cfg(test)]
        if GENERAL_ONLY.with(std::cell::Cell::get)
            || parallel::TEST_BANDS.with(std::cell::Cell::get)
        {
            return None;
        }
        whole(tile)?;
        let sampling = match quality {
            FilterQuality::Nearest if sx == 1.0 && sy == 1.0 => Sampling::OneToOne,
            FilterQuality::Bilinear if sx.is_finite() && sy.is_finite() && sx > 0.0 && sy > 0.0 => {
                Sampling::Bilinear { sx, sy }
            }
            _ => return None,
        };
        Some(FastImage { sampling, over })
    }
}

/// The edges of `r` (`x0, y0, x1, y1`) if they are whole numbers of at most
/// [`MAX_COORDINATE`].
fn whole(r: Rect) -> Option<(i32, i32, i32, i32)> {
    let edges = [r.x, r.y, r.right(), r.bottom()];
    edges
        .iter()
        .all(|v| v.fract() == 0.0 && v.abs() <= MAX_COORDINATE)
        .then(|| {
            let [x0, y0, x1, y1] = edges.map(|v| v as i32);
            (x0, y0, x1, y1)
        })
}

impl Rasterizer<'_> {
    /// Draws `src` as `tile` into `piece` (target device px, whole pixels)
    /// with `fast`, where [`Rasterizer::draw`] with the general path's paint
    /// would draw: the part of `piece` inside the clip and the surface, if
    /// that part touches the region. False if the rectangles are not whole
    /// pixels or a 1:1 draw reaches beyond its tile: the general path draws
    /// the piece then.
    pub(super) fn draw_fast(
        &mut self,
        piece: Rect,
        src: &Pixmap,
        tile: Rect,
        fast: FastImage,
    ) -> bool {
        let Some(surface) = self.surface_rect() else {
            return true;
        };
        let shown = self
            .visible_in(surface)
            .and_then(|v| v.intersection(&piece));
        let in_region = |v: &Rect| {
            self.region
                .as_ref()
                .is_none_or(|r| r.touches(&v.outset(REGION_SLACK)))
        };
        let Some(shown) = shown.filter(in_region) else {
            return true;
        };
        let (Some((sx0, sy0, _, _)), Some((x0, y0, x1, y1)), Some((tx, ty, tx1, ty1))) =
            (whole(surface), whole(shown), whole(tile))
        else {
            return false;
        };
        // The area of an image snaps to at least one pixel, which can lie
        // outside its tile: the general path repeats the edge pixels there
        // (`SpreadMode::Pad`), as `bilinear` does; `blend_over` draws
        // only the image.
        if fast.sampling == Sampling::OneToOne && (x0 < tx || y0 < ty || x1 > tx1 || y1 > ty1) {
            return false;
        }
        // tiny-skia draws into a surface wider or higher than 8192 px in
        // parts with their own origin (measured: from 8193 px on, the
        // bilinear samples move by the rounding of other coordinates), which
        // `bilinear` does not repeat. Such surfaces are full-page
        // screenshots, not frames. The test is on the surface, where the
        // limit was measured; every piece lies inside its surface.
        if matches!(fast.sampling, Sampling::Bilinear { .. })
            && (surface.width > MAX_UNSPLIT_SIDE || surface.height > MAX_UNSPLIT_SIDE)
        {
            return false;
        }
        let limit = (x0 - sx0, y0 - sy0, x1 - sx0, y1 - sy0);
        let at = (tx - sx0, ty - sy0);
        let Rasterizer {
            target,
            target_size,
            layers,
            ..
        } = self;
        let Some(mut pixmap) = top_pixmap(layers, target, *target_size) else {
            return true;
        };
        #[cfg(test)]
        FAST_DRAWS.with(|n| {
            let (one, scaled) = n.get();
            n.set(match fast.sampling {
                Sampling::OneToOne => (one + 1, scaled),
                Sampling::Bilinear { .. } => (one, scaled + 1),
            });
        });
        match fast.sampling {
            Sampling::OneToOne if fast.over => {
                composite::blend_over(&mut pixmap, at, src, Some(limit));
            }
            Sampling::OneToOne => composite::copy(&mut pixmap, at, src, Some(limit)),
            Sampling::Bilinear { sx, sy } => {
                bilinear(&mut pixmap, src, (at, (sx, sy)), limit, fast.over);
            }
        }
        true
    }
}

/// The samples of one output column (or row) of a bilinear draw: the two
/// source columns and their weights.
#[derive(Clone, Copy, Debug, Default)]
struct Taps {
    near: u32,
    far: u32,
    near_weight: f32,
    far_weight: f32,
}

/// The taps of the output pixels `start..end` of an axis on which the
/// image starts at `at` (whole px) with the scale factor `scale`, for a
/// source of `len` pixels: the general path maps the center of the pixel
/// with the inverse of its transform (`u = (x + 0.5) * (1 / scale) - at *
/// (1 / scale)`), samples at `u - 0.5` and `u + 0.5` clamped to the
/// source, and weighs them with `1 - f` and `f` for `f = fract(u + 0.5)`.
fn taps(start: i32, end: i32, at: i32, scale: f32, len: usize) -> Vec<Taps> {
    let inverse = 1.0 / scale;
    let offset = -(at as f32) * inverse;
    let last = len.saturating_sub(1) as f32;
    (start..end)
        .map(|x| {
            let u = (x as f32 + 0.5) * inverse + offset;
            let f = (u + 0.5) - (u + 0.5).floor();
            let index = |v: f32| v.max(0.0).min(last) as u32;
            Taps {
                near: index(u - 0.5),
                far: index(u + 0.5),
                near_weight: 1.0 - f,
                far_weight: f,
            }
        })
        .collect()
}

/// Draws `src` with its top-left corner at `at` (whole px of `dst`) scaled
/// by `(sx, sy)` with bilinear sampling, clamped at its edges, inside
/// `limit` (`x0, y0, x1, y1` in px of `dst`), with source-over if `over` and
/// else instead of the pixels of `dst`: the pixels of the general path (a
/// tiny-skia pattern with bilinear filtering and `SpreadMode::Pad`), bit for
/// bit.
///
/// For each pixel, in the general path's order: the four samples as `c /
/// 255` in `f32`, each times the product of its column and row weight,
/// summed starting at the top-left sample; then, with source-over, `r = s +
/// d / 255 * (1 - sa)`, clamped to `[0, 1]` and stored as `r * 255` rounded
/// half to even.
fn bilinear(
    dst: &mut PixmapMut<'_>,
    src: &Pixmap,
    (at, (sx, sy)): ((i32, i32), (f32, f32)),
    limit: (i32, i32, i32, i32),
    over: bool,
) {
    let (dw, dh) = (dst.width() as i32, dst.height() as i32);
    let (x0, y0) = (limit.0.max(0), limit.1.max(0));
    let (x1, y1) = (limit.2.min(dw), limit.3.min(dh));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let (src_width, src_height) = (src.width() as usize, src.height() as usize);
    let columns = taps(x0, x1, at.0, sx, src_width);
    let rows = taps(y0, y1, at.1, sy, src_height);
    // The source columns that the samples read, and the samples of each
    // output column relative to the first one.
    let first = columns.iter().map(|t| t.near).min().unwrap_or(0);
    let last = columns.iter().map(|t| t.far).max().unwrap_or(0);
    let sources: Vec<[u32; 2]> = columns
        .iter()
        .map(|t| [t.near - first, t.far - first])
        .collect();
    let weights: Vec<[[f32; 4]; 2]> = columns
        .iter()
        .map(|t| [[t.near_weight; 4], [t.far_weight; 4]])
        .collect();
    let src_pixels = src.data().as_chunks::<4>().0;
    let dst_width = dw as usize;
    let dst_pixels = dst.data_mut().as_chunks_mut::<4>().0;
    // `x0 < x1 <= dw` and `y0 < y1 <= dh`.
    let shown = x0 as usize..x1 as usize;
    let Some(lines) = dst_pixels.get_mut(y0 as usize * dst_width..y1 as usize * dst_width) else {
        return;
    };
    let pixels = shown.len() * rows.len();
    parallel::for_bands(lines, dst_width, pixels, |band, lines| {
        let mut pair = RowPair::new(first as usize..=last as usize);
        let rows = rows.get(band..).unwrap_or_default();
        for (line, row) in lines.chunks_mut(dst_width).zip(rows) {
            pair.load(src_pixels, src_width, [row.near as usize, row.far as usize]);
            let Some(out) = line.get_mut(shown.clone()) else {
                return;
            };
            let row_weights = [[row.near_weight; 4], [row.far_weight; 4]];
            let samples = (&sources[..], &weights[..]);
            if over {
                sample_row::<true>(out, samples, &pair.pixels, row_weights);
            } else {
                sample_row::<false>(out, samples, &pair.pixels, row_weights);
            }
        }
    });
}

/// The two source rows that an output row samples, as `c / 255` in `f32`
/// for each channel, interleaved: for each source column of `range` (from
/// its start), the near row's pixel and the far row's. `range` is the
/// source columns that the shown pixels read: at most the source width
/// (32 bytes for each column), more than the shown width for a downscale.
struct RowPair {
    range: std::ops::RangeInclusive<usize>,
    /// The source rows held: near, far.
    rows: [Option<usize>; 2],
    pixels: Vec<[[f32; 4]; 2]>,
}

impl RowPair {
    fn new(range: std::ops::RangeInclusive<usize>) -> RowPair {
        let len = range.end() + 1 - range.start();
        RowPair {
            range,
            rows: [None; 2],
            pixels: vec![[[0.0; 4]; 2]; len],
        }
    }

    /// Holds the source rows `[near, far]`: keeps a row that it holds (the
    /// far row of the last output row is often the near one of the next)
    /// and converts the others.
    fn load(&mut self, src: &[[u8; 4]], src_width: usize, [near, far]: [usize; 2]) {
        if self.rows == [Some(near), Some(far)] {
            return;
        }
        if self.rows[1] == Some(near) {
            for p in &mut self.pixels {
                p[0] = p[1];
            }
        } else if self.rows[0] != Some(near) {
            self.convert(src, src_width, near, 0);
        }
        self.rows[0] = Some(near);
        if self.rows[1] != Some(far) {
            self.convert(src, src_width, far, 1);
            self.rows[1] = Some(far);
        }
    }

    /// Converts the source row `index` into the lane `lane` (0 or 1;
    /// transparent where the source has no such pixels).
    fn convert(&mut self, src: &[[u8; 4]], src_width: usize, index: usize, lane: usize) {
        let start = index * src_width;
        let line = src
            .get(start + self.range.start()..=start + self.range.end())
            .unwrap_or_default();
        let convert = |p: &[u8; 4]| p.map(|c| f32::from(c) * CHANNEL_SCALE);
        let held = line.len().min(self.pixels.len());
        let (held, rest) = self.pixels.split_at_mut(held);
        if lane == 0 {
            for (p, s) in held.iter_mut().zip(line) {
                p[0] = convert(s);
            }
            for p in rest {
                p[0] = [0.0; 4];
            }
        } else {
            for (p, s) in held.iter_mut().zip(line) {
                p[1] = convert(s);
            }
            for p in rest {
                p[1] = [0.0; 4];
            }
        }
    }
}

/// One output row of [`bilinear`]: `out` gets the samples of the
/// source columns `sources` (near, far; indices into `pair`, which holds
/// every column that they name) with the column weights `weights` (near,
/// far) times the row weights (near, far), each in four lanes; with `OVER`
/// drawn over its pixels.
///
/// The surface's share `d / 255 * (1 - sa)` is added to every pixel: for an
/// opaque sample (`sa = 1`) it is 0 and changes nothing, as in the general
/// path, and four lanes without a branch cost less than the test.
fn sample_row<const OVER: bool>(
    out: &mut [[u8; 4]],
    (sources, weights): (&[[u32; 2]], &[[[f32; 4]; 2]]),
    pair: &[[[f32; 4]; 2]],
    [row_near, row_far]: [[f32; 4]; 2],
) {
    for ((d, [near, far]), [column_near, column_far]) in out.iter_mut().zip(sources).zip(weights) {
        let [top_left, bottom_left] = pair[*near as usize];
        let [top_right, bottom_right] = pair[*far as usize];
        let s = add(
            add(
                add(
                    multiply(top_left, multiply(*column_near, row_near)),
                    multiply(top_right, multiply(*column_far, row_near)),
                ),
                multiply(bottom_left, multiply(*column_near, row_far)),
            ),
            multiply(bottom_right, multiply(*column_far, row_far)),
        );
        let s = if OVER {
            let surface = scale(
                [
                    f32::from(d[0]),
                    f32::from(d[1]),
                    f32::from(d[2]),
                    f32::from(d[3]),
                ],
                CHANNEL_SCALE,
            );
            add(s, scale(surface, 1.0 - s[3]))
        } else {
            s
        };
        *d = [
            to_channel(s[0]),
            to_channel(s[1]),
            to_channel(s[2]),
            to_channel(s[3]),
        ];
    }
}

/// `a * k` for each lane.
fn scale(a: [f32; 4], k: f32) -> [f32; 4] {
    [a[0] * k, a[1] * k, a[2] * k, a[3] * k]
}

/// `a * b` for each lane.
fn multiply(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2], a[3] * b[3]]
}

/// `a + b` for each lane.
fn add(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}

/// `v` (premultiplied) clamped to `[0, 1]` as a byte value: `v * 255`
/// rounded half to even, as the general path stores it. Adding 1.5 x 2^23
/// rounds a number in `0..=255` to a whole number (half to even, the
/// rounding of `f32` addition) in the low bits of the sum.
fn to_channel(v: f32) -> u8 {
    const ROUND: f32 = 12_582_912.0;
    let v = if v > 0.0 { v } else { 0.0 };
    let v = if v < 1.0 { v } else { 1.0 };
    // `v * 255` is in `0..=255`, so the difference is at most 255.
    ((v * 255.0 + ROUND).to_bits() - ROUND.to_bits()) as u8
}
