//! Reduced copies of raster images (ADR 0024): the mip levels that a
//! large reduction is drawn from.
//!
//! Bilinear sampling of an image that is drawn much smaller than it is skips
//! most source pixels and aliases (thin lines drop out). A reduction goes
//! through averaged halvings first, in each axis whose scale is below 0.5,
//! until the scale is at least 0.5; the bilinear draw starts from that
//! level (as GPU texture filtering picks a mip level).
//!
//! Averaging costs time proportional to the source pixels, so the levels
//! are kept with the decoded image and made lazily, one halving at a time.
//! A frame may average [`FRAME_PIXELS`] source pixels in all; past that the
//! image is drawn from the nearest level that exists, and a later frame
//! continues. An image keeps levels up to the size of its own pixels, so
//! the levels at most double its memory.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use tiny_skia::Pixmap;

/// The source pixels that the reductions of one frame may average in
/// total: 64 Mpx, about 90 ms. Measured (release build): the three halvings
/// of a 4000 x 3000 image average 16 Mpx of source pixels in 22 ms, about
/// 1.4 ns per pixel. It is also the largest image that a reduction
/// averages (larger images are sampled as they are), so that the first
/// halving of any image that is reduced fits into the budget of an empty
/// frame; such an image can use most of that budget.
const FRAME_PIXELS: u64 = 64 << 20;

/// The reduced levels of one raster image. A level is named by the number
/// of halvings in each axis.
#[derive(Debug, Default)]
pub(crate) struct Reductions {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    levels: HashMap<(u8, u8), Arc<Pixmap>>,
    /// The bytes of `levels`.
    bytes: usize,
}

/// What a frame may still average.
#[derive(Debug)]
pub(crate) struct ReduceBudget {
    pixels: u64,
    skipped: bool,
    /// How many levels the frame left out.
    skips: u32,
}

impl ReduceBudget {
    /// The budget of a new frame.
    pub(crate) fn new() -> Self {
        ReduceBudget {
            pixels: FRAME_PIXELS,
            skipped: false,
            skips: 0,
        }
    }

    /// A budget for another part of the same frame: what this one has left.
    pub(crate) fn same_frame(&self) -> Self {
        ReduceBudget {
            pixels: self.pixels,
            skipped: false,
            skips: 0,
        }
    }

    /// Takes what a part of the same frame took from its budget `other`, which
    /// had `pixels` at its start, and adds what it left out.
    pub(crate) fn merge(&mut self, other: &ReduceBudget, pixels: u64) {
        let taken = pixels.saturating_sub(other.pixels);
        self.pixels = self.pixels.saturating_sub(taken);
        self.skipped |= other.skipped;
        self.skips = self.skips.saturating_add(other.skips);
    }

    /// True if the frame left a level out.
    pub(crate) fn skipped(&self) -> bool {
        self.skipped
    }

    /// How many levels the frame left out so far.
    pub(crate) fn skips(&self) -> u32 {
        self.skips
    }

    /// The pixels that the frame may still reduce.
    pub(crate) fn left(&self) -> u64 {
        self.pixels
    }

    #[cfg(test)]
    pub(crate) fn with_pixels(pixels: u64) -> Self {
        ReduceBudget {
            pixels,
            skipped: false,
            skips: 0,
        }
    }

    fn take(&mut self, pixels: u64) -> bool {
        if pixels <= self.pixels {
            self.pixels -= pixels;
            true
        } else {
            self.skipped = true;
            self.skips = self.skips.saturating_add(1);
            false
        }
    }
}

impl Reductions {
    /// The level of `source` to draw from when it is drawn at the scale
    /// `sx` by `sy`: made now if the frame's `budget` allows, else the
    /// nearest level that exists. `None` if the source itself is the one
    /// to draw from (no reduction is needed, the image is too large, or
    /// no level exists and the budget has none).
    pub(crate) fn level(
        &self,
        source: &Pixmap,
        mut sx: f32,
        mut sy: f32,
        budget: &mut ReduceBudget,
    ) -> Option<Arc<Pixmap>> {
        if !(sx < 0.5 || sy < 0.5)
            || source.width() as usize * source.height() as usize > FRAME_PIXELS as usize
        {
            return None;
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let keep_bytes = source.data().len();
        let mut current: Option<Arc<Pixmap>> = None;
        let mut halvings = (0u8, 0u8);
        while sx < 0.5 || sy < 0.5 {
            let from = current.as_deref().unwrap_or(source);
            let (halve_x, halve_y) = (sx < 0.5 && from.width() > 1, sy < 0.5 && from.height() > 1);
            if !(halve_x || halve_y) {
                break;
            }
            halvings = (
                halvings.0 + u8::from(halve_x),
                halvings.1 + u8::from(halve_y),
            );
            let kept = state.levels.get(&halvings).map(Arc::clone);
            let next = if let Some(level) = kept {
                level
            } else {
                if !budget.take(u64::from(from.width()) * u64::from(from.height())) {
                    break;
                }
                let level = Arc::new(halve(from, halve_x, halve_y)?);
                if state.bytes + level.data().len() <= keep_bytes {
                    state.bytes += level.data().len();
                    state.levels.insert(halvings, Arc::clone(&level));
                }
                level
            };
            if halve_x {
                sx *= from.width() as f32 / next.width() as f32;
            }
            if halve_y {
                sy *= from.height() as f32 / next.height() as f32;
            }
            current = Some(next);
        }
        current
    }

    /// The bytes of the kept levels.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .bytes
    }
}

/// A reduced copy of `source` for an image drawn at most `width` x `height`
/// device pixels: the level that paint draws `source` from at that size
/// (the averaged halvings above), made at once. `None` when paint draws
/// `source` itself at that size (a scale of 0.5 or more in both axes), or
/// when `source` is larger than a reduction averages.
///
/// The video frames that a document keeps use it (M14 feature 10a, review
/// fixes, ADR 0047): paint draws the copy into a tile up to that size as
/// it draws the source, because it would draw the source from this level
/// or a smaller one, and the smaller levels of the copy are the same
/// halvings. Only the rounding of an average can differ (by 1 in a color
/// channel at a step), when the halvings of the copy and of the tile take
/// the axes in another order (odd sizes).
pub fn reduced_copy(source: &Pixmap, width: f32, height: f32) -> Option<Pixmap> {
    let sx = width / source.width() as f32;
    let sy = height / source.height() as f32;
    if !(sx.is_finite() && sy.is_finite() && sx > 0.0 && sy > 0.0) {
        return None;
    }
    let level = {
        // The levels on the way go with this set.
        let levels = Reductions::default();
        levels.level(source, sx, sy, &mut ReduceBudget::new())?
    };
    Some(Arc::try_unwrap(level).unwrap_or_else(|shared| (*shared).clone()))
}

/// `source` with every pair of columns (`across`) and rows (`down`)
/// averaged (in premultiplied color); an odd last column or row is kept as
/// it is.
fn halve(source: &Pixmap, across: bool, down: bool) -> Option<Pixmap> {
    let (width, height) = (source.width() as usize, source.height() as usize);
    let out_width = if across { width.div_ceil(2) } else { width };
    let out_height = if down { height.div_ceil(2) } else { height };
    let mut out = Pixmap::new(out_width as u32, out_height as u32)?;
    let src = source.data();
    let dst = out.data_mut();
    if across && down {
        halve_both(src, (width, height), dst);
        return Some(out);
    }
    // The general loop below runs for one axis only (both axes returned above), so `pair`
    // has `halved` false for one of its two calls. It stays general; the tests compare the
    // result with `halve_reference`.
    // The source indices of output index `i` along an axis.
    let pair = |halved: bool, i: usize, len: usize| {
        if halved {
            [2 * i, (2 * i + 1).min(len - 1)]
        } else {
            [i, i]
        }
    };
    for row in 0..out_height {
        let rows = pair(down, row, height);
        for col in 0..out_width {
            let cols = pair(across, col, width);
            let mut sum = [0u32; 4];
            for source_row in rows {
                for source_col in cols {
                    let at = (source_row * width + source_col) * 4;
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(src.get(at + channel).copied().unwrap_or(0));
                    }
                }
            }
            let at = (row * out_width + col) * 4;
            for (channel, total) in sum.iter().enumerate() {
                if let Some(byte) = dst.get_mut(at + channel) {
                    *byte = ((total + 2) / 4) as u8;
                }
            }
        }
    }
    Some(out)
}

// The four channels of a pixel are the bytes of a `u32`. The sum of four values of a
// channel needs 10 bits, so `halve_both` takes the channels in two halves (0 and 2, 1 and
// 3) with 16 bits each: `(sum + 2) >> 2` of each half is `(sum + 2) / 4`, and the bits that
// the shift moves into the lower half are masked away.
const LANES: u32 = 0x00FF_00FF;
const ROUND: u32 = 0x0002_0002;

/// [`halve`] for both axes, which is the case of a video frame (a 2160p frame is
/// drawn from 1080p): the same averages as the general loop (`(sum + 2) / 4` of the
/// four pixels, the last odd column and row repeated), over whole rows, four channels
/// at a time in `u32` words (the loop of the general case costs 12 ms for a 3840 x 2160
/// frame, this one 6 ms). `src` holds `width` x `height` pixels of 4 bytes, `dst` the
/// output (`ceil(width / 2)` x `ceil(height / 2)`).
fn halve_both(src: &[u8], (width, height): (usize, usize), dst: &mut [u8]) {
    let stride = width * 4;
    let out_stride = width.div_ceil(2) * 4;
    if stride == 0 || out_stride == 0 {
        return;
    }
    let average = |p: [u32; 4]| -> u32 {
        let even = (p[0] & LANES) + (p[1] & LANES) + (p[2] & LANES) + (p[3] & LANES) + ROUND;
        let odd = ((p[0] >> 8) & LANES)
            + ((p[1] >> 8) & LANES)
            + ((p[2] >> 8) & LANES)
            + ((p[3] >> 8) & LANES)
            + ROUND;
        ((even >> 2) & LANES) | (((odd >> 2) & LANES) << 8)
    };
    // The two pixels of each row that make one output pixel, then the odd last column (its
    // own pixel twice).
    let row_average = |a: &[u8], b: &[u8], out: &mut [u8]| {
        let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
        let pairs = a.as_chunks::<2>().0.iter().zip(b.as_chunks::<2>().0);
        for ((a, b), out) in pairs.zip(out.as_chunks_mut::<4>().0.iter_mut()) {
            let word = |p: &[u8; 4]| u32::from_le_bytes(*p);
            *out = average([word(&a[0]), word(&a[1]), word(&b[0]), word(&b[1])]).to_le_bytes();
        }
        if width % 2 == 1
            && let (Some(a), Some(b), Some(out)) =
                (a.last(), b.last(), out.as_chunks_mut::<4>().0.last_mut())
        {
            let (a, b) = (u32::from_le_bytes(*a), u32::from_le_bytes(*b));
            *out = average([a, a, b, b]).to_le_bytes();
        }
    };
    for (row, out) in dst.chunks_exact_mut(out_stride).enumerate() {
        let top = 2 * row;
        let bottom = (top + 1).min(height - 1);
        if let (Some(a), Some(b)) = (
            src.get(top * stride..(top + 1) * stride),
            src.get(bottom * stride..(bottom + 1) * stride),
        ) {
            row_average(a, b, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white(width: u32, height: u32) -> Pixmap {
        let mut pixmap = Pixmap::new(width, height).unwrap();
        pixmap.fill(tiny_skia::Color::WHITE);
        pixmap
    }

    /// A 1-pixel line in a 64 x 64 image is not lost when the image is
    /// reduced: the average of the blocks keeps its coverage.
    #[test]
    fn reduction_averages_thin_lines() {
        let mut pixmap = white(64, 64);
        let width = pixmap.width() as usize;
        for y in 0..64 {
            if let Some(p) = pixmap.pixels_mut().get_mut(y * width + 37) {
                *p = tiny_skia::PremultipliedColorU8::from_rgba(0, 0, 0, 255).unwrap();
            }
        }
        let levels = Reductions::default();
        let mut budget = ReduceBudget::new();
        assert!(levels.level(&pixmap, 0.5, 0.5, &mut budget).is_none());
        // The reduction stops at the level whose scale is at least 0.5.
        let reduced = levels
            .level(&pixmap, 1.0 / 16.0, 1.0 / 16.0, &mut budget)
            .unwrap();
        assert_eq!((reduced.width(), reduced.height()), (8, 8));
        // Column 37 is in block 4 (columns 32 to 39): 1/8 of it is black.
        let line = reduced.pixel(4, 1).unwrap();
        assert!((i32::from(line.red()) - 223).abs() <= 2, "{}", line.red());
        assert_eq!(reduced.pixel(0, 1).unwrap().red(), 255);
        // Only the axis that needs it is reduced; odd sizes keep the last
        // column.
        let wide = levels.level(&white(5, 3), 0.2, 1.0, &mut budget).unwrap();
        assert_eq!((wide.width(), wide.height()), (2, 3));
    }

    /// A second request for a level reuses it and costs no budget.
    #[test]
    fn levels_are_kept_and_reused() {
        let pixmap = white(256, 256);
        let levels = Reductions::default();
        let mut first = ReduceBudget::new();
        let a = levels.level(&pixmap, 0.1, 0.1, &mut first).unwrap();
        let spent = FRAME_PIXELS - first.pixels;
        // 256^2 + 128^2 + 64^2 source pixels for three halvings.
        assert_eq!(spent, 256 * 256 + 128 * 128 + 64 * 64);
        assert!(levels.bytes() > 0);
        let mut second = ReduceBudget::with_pixels(0);
        let b = levels.level(&pixmap, 0.1, 0.1, &mut second).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!second.skipped());
    }

    /// Without budget the nearest level that exists is used, and the
    /// frame records the skip; a later frame continues.
    #[test]
    fn the_frame_budget_bounds_the_work() {
        let pixmap = white(256, 256);
        let levels = Reductions::default();
        let mut none = ReduceBudget::with_pixels(0);
        assert!(levels.level(&pixmap, 0.1, 0.1, &mut none).is_none());
        assert!(none.skipped());
        // Enough for the first halving only.
        let mut some = ReduceBudget::with_pixels(256 * 256);
        let level = levels.level(&pixmap, 0.1, 0.1, &mut some).unwrap();
        assert_eq!((level.width(), level.height()), (128, 128));
        assert!(some.skipped());
        let mut later = ReduceBudget::new();
        let level = levels.level(&pixmap, 0.1, 0.1, &mut later).unwrap();
        assert_eq!((level.width(), level.height()), (32, 32));
        assert!(!later.skipped());
    }

    /// A `width` x `height` image of pseudo-random bytes (a linear congruential generator).
    fn noise(width: u32, height: u32) -> Pixmap {
        let mut image = Pixmap::new(width, height).unwrap();
        let mut x = 7u32;
        for byte in image.data_mut() {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            *byte = (x >> 16) as u8;
        }
        image
    }

    /// The averages of the pairs of columns and rows, one pixel at a time (the first
    /// version of `halve`, which `halve_both` replaces for both axes).
    fn halve_reference(source: &Pixmap) -> Vec<u8> {
        let (width, height) = (source.width() as usize, source.height() as usize);
        let (out_width, out_height) = (width.div_ceil(2), height.div_ceil(2));
        let mut out = Vec::new();
        for row in 0..out_height {
            for col in 0..out_width {
                let mut sum = [0u32; 4];
                for y in [2 * row, (2 * row + 1).min(height - 1)] {
                    for x in [2 * col, (2 * col + 1).min(width - 1)] {
                        for (channel, total) in sum.iter_mut().enumerate() {
                            *total += u32::from(source.data()[(y * width + x) * 4 + channel]);
                        }
                    }
                }
                out.extend(sum.iter().map(|total| ((total + 2) / 4) as u8));
            }
        }
        out
    }

    /// The fast halving of both axes gives the bytes of the first version, for odd and
    /// even sizes, a single row or column, and noise (every rounding case).
    #[test]
    fn halving_both_axes_equals_the_pixel_loop() {
        for (width, height) in [
            (1, 1),
            (2, 2),
            (3, 3),
            (1, 5),
            (6, 1),
            (5, 4),
            (7, 9),
            (64, 48),
            (321, 241),
        ] {
            let source = noise(width, height);
            let halved = halve(&source, true, true).unwrap();
            assert_eq!(
                (halved.width(), halved.height()),
                (width.div_ceil(2), height.div_ceil(2))
            );
            assert_eq!(
                halved.data(),
                halve_reference(&source),
                "{width} x {height}"
            );
        }
        // Premultiplied pixels with alpha below 255 average per channel too.
        let mut source = noise(9, 7);
        for (i, byte) in source.data_mut().iter_mut().enumerate() {
            if i % 4 == 3 {
                *byte = 200;
            }
        }
        let halved = halve(&source, true, true).unwrap();
        assert_eq!(halved.data(), halve_reference(&source));
    }

    /// The levels of an image never take more bytes than the image.
    #[test]
    fn kept_levels_are_bounded_by_the_image() {
        let pixmap = white(64, 64);
        let levels = Reductions::default();
        let mut budget = ReduceBudget::new();
        for (sx, sy) in [(0.2, 1.0), (1.0, 0.2), (0.2, 0.2), (0.01, 0.4), (0.4, 0.01)] {
            levels.level(&pixmap, sx, sy, &mut budget);
        }
        assert!(levels.bytes() <= pixmap.data().len());
    }
}
