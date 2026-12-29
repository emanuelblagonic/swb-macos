//! The composite of a layer onto its surface with source-over and opacity 1
//! (CSS Compositing and Blending 1 §5.1, "source over"), the common way that
//! a group's layer ends, and the way that a filter group's result is drawn;
//! also an image drawn 1:1 (`raster/image_fast.rs`).
//!
//! The blend is done in integers, row by row, instead of by the blend
//! pipeline of tiny-skia, which costs about 4 ns for each pixel. It gives
//! the same bytes: for each channel `d' = min(255, s + round(d * (255 - sa) /
//! 255))` with the rounding `(v + 127) / 255` (measured; the test
//! `blend_equals_draw_pixmap` compares every combination of a source
//! channel, a source alpha and a backdrop channel with `draw_pixmap`). A
//! pixel with alpha 255 replaces the surface's pixel and a pixel of 0 leaves
//! it (both are the formula's results, and need no multiplication). A layer
//! that is mostly opaque or empty (the isolating layer of a stacking
//! context with a blended box, the tiles of a map, a clip's layer of text
//! over a box) costs one pass over its bytes; one of blurred pixels
//! (a shadow) about 1 ns for each pixel. Each row goes four pixels at a
//! time (M23 step 8c): a run of opaque groups is copied, a run of
//! transparent ones skipped with one test of 16 bytes each, and other
//! groups blend in 16 lanes of `u16`.

use tiny_skia::{Pixmap, PixmapMut};

use super::parallel;

/// Draws `src` over `dst` with its top-left pixel at `at`, with source-over
/// and opacity 1, inside `limit` (`x0, y0, x1, y1` in px of `dst`; the clip
/// rectangle of whole pixels, which a mask of 0 and 255 stands for): the
/// pixels that `PixmapMut::draw_pixmap` gives with such a mask (or without
/// one), bit for bit, for any pixels, also when the color of a pixel
/// exceeds its alpha.
pub(super) fn blend_over(
    dst: &mut PixmapMut<'_>,
    at: (i32, i32),
    src: &Pixmap,
    limit: Option<(i32, i32, i32, i32)>,
) {
    for_rows(dst, at, src, limit, blend_row);
}

/// Copies the pixels of `src` into `dst` where [`blend_over`] would blend
/// them.
pub(super) fn copy(
    dst: &mut PixmapMut<'_>,
    at: (i32, i32),
    src: &Pixmap,
    limit: Option<(i32, i32, i32, i32)>,
) {
    for_rows(dst, at, src, limit, |line, out| out.copy_from_slice(line));
}

/// Calls `row` with each row of `src` that lies inside `dst` and `limit`,
/// cut to them, and the pixels of `dst` under it (as many), on several
/// threads for a large `src`.
fn for_rows(
    dst: &mut PixmapMut<'_>,
    at: (i32, i32),
    src: &Pixmap,
    limit: Option<(i32, i32, i32, i32)>,
    row: impl Fn(&[[u8; 4]], &mut [[u8; 4]]) + Sync,
) {
    let (sw, sh) = (i64::from(src.width()), i64::from(src.height()));
    let (dw, dh) = (i64::from(dst.width()), i64::from(dst.height()));
    let (mut x0, mut y0) = (i64::from(at.0).max(0), i64::from(at.1).max(0));
    let (mut x1, mut y1) = (
        (i64::from(at.0) + sw).min(dw),
        (i64::from(at.1) + sh).min(dh),
    );
    if let Some((lx0, ly0, lx1, ly1)) = limit {
        x0 = x0.max(i64::from(lx0));
        y0 = y0.max(i64::from(ly0));
        x1 = x1.min(i64::from(lx1));
        y1 = y1.min(i64::from(ly1));
    }
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let (Ok(sx), Ok(sy), Ok(width), Ok(rows)) = (
        usize::try_from(x0 - i64::from(at.0)),
        usize::try_from(y0 - i64::from(at.1)),
        usize::try_from(x1 - x0),
        usize::try_from(y1 - y0),
    ) else {
        return;
    };
    let (Ok(src_width), Ok(dst_width), Ok(dx), Ok(dy)) = (
        usize::try_from(sw),
        usize::try_from(dw),
        usize::try_from(x0),
        usize::try_from(y0),
    ) else {
        return;
    };
    let src_pixels = src.data().as_chunks::<4>().0;
    let dst_pixels = dst.data_mut().as_chunks_mut::<4>().0;
    let Some(lines) = dst_pixels.get_mut(dy * dst_width..(dy + rows) * dst_width) else {
        return;
    };
    parallel::for_rows(lines, dst_width, width * rows, |k, line| {
        let from = (sy + k) * src_width + sx;
        if let (Some(from), Some(out)) = (
            src_pixels.get(from..from + width),
            line.get_mut(dx..dx + width),
        ) {
            row(from, out);
        }
    });
}

/// Source-over of a row of premultiplied pixels (see [`blend_over`]), four
/// pixels at a time: a run of opaque pixels is copied, transparent ones
/// are skipped, and others blend in 16 lanes (an image that fills the
/// window, M23 step 8c).
fn blend_row(line: &[[u8; 4]], out: &mut [[u8; 4]]) {
    /// The alpha bytes of four pixels.
    const ALPHAS: u128 = 0xff00_0000_ff00_0000_ff00_0000_ff00_0000;
    /// A run of opaque quads at least this long is copied at once.
    const LONG_RUN: usize = 4;
    let opaque = |q: &[u8; 16]| u128::from_le_bytes(*q) & ALPHAS == ALPHAS;
    let (quads, rest) = line.as_flattened().as_chunks::<16>();
    let (out_quads, out_rest) = out.as_flattened_mut().as_chunks_mut::<16>();
    let len = quads.len().min(out_quads.len());
    let (quads, out_quads) = (&quads[..len], &mut out_quads[..len]);
    let mut at = 0;
    while at < len {
        let quad = &quads[at];
        let bits = u128::from_le_bytes(*quad);
        if bits == 0 {
            at = quads[at..]
                .iter()
                .position(|q| u128::from_le_bytes(*q) != 0)
                .map_or(len, |n| at + n);
            continue;
        }
        if bits & ALPHAS == ALPHAS {
            let end = quads[at..]
                .iter()
                .position(|q| !opaque(q))
                .map_or(len, |n| at + n);
            if end - at >= LONG_RUN {
                out_quads[at..end].copy_from_slice(&quads[at..end]);
            } else {
                for (to, from) in out_quads[at..end].iter_mut().zip(&quads[at..end]) {
                    *to = *from;
                }
            }
            at = end;
            continue;
        }
        blend_quad(quad, &mut out_quads[at]);
        at += 1;
    }
    let (rest, _) = rest.as_chunks::<4>();
    let (out_rest, _) = out_rest.as_chunks_mut::<4>();
    for (s, d) in rest.iter().zip(out_rest.iter_mut()) {
        blend_pixel(*s, d);
    }
}

/// Source-over of four premultiplied pixels (see [`blend_over`]), in 16
/// lanes. The formula also gives an opaque or a transparent pixel's
/// result. Not inlined: inlined into the loop that tests the bits of the
/// group, it unpacked the bytes from integer registers, with twice the
/// instructions.
#[inline(never)]
fn blend_quad(s: &[u8; 16], d: &mut [u8; 16]) {
    let (source, surface) = (s.map(u16::from), d.map(u16::from));
    // The rest of each lane's pixel: `255 - alpha`.
    let rest: [u16; 16] = std::array::from_fn(|i| 255 - source[i | 3]);
    let mut out = [0u16; 16];
    for i in 0..16 {
        let kept = (surface[i] * rest[i] + 127) / 255;
        out[i] = (source[i] + kept).min(255);
    }
    *d = out.map(|v| v as u8);
}

/// Source-over of one premultiplied pixel (see [`blend_over`]).
fn blend_pixel(s: [u8; 4], d: &mut [u8; 4]) {
    match s {
        // Transparent: `round(d * 255 / 255) = d`.
        [0, 0, 0, 0] => {}
        // Opaque: `round(d * 0 / 255) = 0`.
        [_, _, _, 255] => *d = s,
        _ => {
            let rest = u16::from(255 - s[3]);
            for (d, s) in d.iter_mut().zip(s) {
                let kept = (u16::from(*d) * rest + 127) / 255;
                *d = (u16::from(s) + kept).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::{PixmapPaint, Transform};

    /// A deterministic pixmap whose pixels are opaque, empty or translucent
    /// by `translucent_per_256` out of 256 (premultiplied).
    fn noise(width: u32, height: u32, seed: u32, translucent_per_256: u32) -> Pixmap {
        let mut pixmap = Pixmap::new(width, height).unwrap();
        let mut state = seed;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state >> 8
        };
        for px in pixmap.data_mut().as_chunks_mut::<4>().0.iter_mut() {
            let kind = next() % 256;
            let alpha = if kind < translucent_per_256 {
                1 + next() % 254
            } else if kind % 2 == 0 {
                255
            } else {
                0
            };
            for c in &mut px[..3] {
                *c = (next() % 256 * alpha / 255) as u8;
            }
            px[3] = alpha as u8;
        }
        pixmap
    }

    /// `blend_over` is the blend of tiny-skia's `draw_pixmap`: every source
    /// channel (also above its alpha) over every backdrop channel at every
    /// alpha, with an opaque backdrop and with a backdrop whose alpha is its
    /// channel. This test pins the formula to the pinned version of
    /// tiny-skia.
    #[test]
    fn blend_equals_draw_pixmap() {
        for opaque_backdrop in [true, false] {
            // One source alpha at a time (small pixmaps). Row `r`: backdrop
            // channel `r`; column `c`: source channel `c`.
            for alpha in 0..=255u8 {
                let mut src = Pixmap::new(256, 256).unwrap();
                let mut dst = Pixmap::new(256, 256).unwrap();
                let (s_rows, _) = src.data_mut().as_chunks_mut::<{ 256 * 4 }>();
                let (d_rows, _) = dst.data_mut().as_chunks_mut::<{ 256 * 4 }>();
                for (r, (s_row, d_row)) in s_rows.iter_mut().zip(d_rows.iter_mut()).enumerate() {
                    let backdrop = r as u8;
                    let (s_row, _) = s_row.as_chunks_mut::<4>();
                    let (d_row, _) = d_row.as_chunks_mut::<4>();
                    for (c, (s, d)) in s_row.iter_mut().zip(d_row.iter_mut()).enumerate() {
                        // The three channels differ, to see mixed lanes.
                        let c = c as u8;
                        *s = [c, c.wrapping_mul(3), 255 - c, alpha];
                        let da = if opaque_backdrop { 255 } else { backdrop };
                        *d = [backdrop, backdrop.wrapping_add(c), c, da];
                    }
                }
                let mut want = dst.clone();
                want.draw_pixmap(
                    0,
                    0,
                    src.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
                let mut got = dst;
                blend_over(&mut got.as_mut(), (0, 0), &src, None);
                assert!(
                    got.data() == want.data(),
                    "opaque backdrop {opaque_backdrop}, source alpha {alpha}"
                );
            }
        }
    }

    /// At any place, with the clip of a mask (a rectangle of whole
    /// pixels) or without.
    #[test]
    fn blend_equals_draw_pixmap_in_a_clip() {
        use swb_layout::Rect;
        let surface = Rect::new(0.0, 0.0, 70.0, 50.0);
        let backdrop = noise(70, 50, 21, 0);
        let clips = [
            None,
            Some(Rect::new(0.0, 0.0, 70.0, 50.0)),
            Some(Rect::new(10.0, 5.0, 30.0, 20.0)),
            Some(Rect::new(40.0, 30.0, 100.0, 100.0)),
            Some(Rect::new(-20.0, -20.0, 5.0, 5.0)),
            Some(Rect::new(12.0, 8.0, 0.0, 10.0)),
        ];
        let places = [
            (0, 0),
            (-10, -7),
            (30, 25),
            (60, 40),
            (-60, 3),
            (5, 80),
            (20, -40),
        ];
        for (n, (seed, translucent)) in [(1, 0), (2, 40), (3, 255), (4, 120)]
            .into_iter()
            .enumerate()
        {
            let src = noise(45, 33, seed, translucent);
            for at in places {
                for clip in clips {
                    let mask = clip.and_then(|c| super::super::geometry::clip_mask(c, surface));
                    let mut want = backdrop.clone();
                    want.draw_pixmap(
                        at.0,
                        at.1,
                        src.as_ref(),
                        &PixmapPaint::default(),
                        Transform::identity(),
                        mask.as_ref(),
                    );
                    let mut got = backdrop.clone();
                    let limit =
                        clip.map(|c| (c.x as i32, c.y as i32, c.right() as i32, c.bottom() as i32));
                    blend_over(&mut got.as_mut(), at, &src, limit);
                    assert!(
                        got.data() == want.data(),
                        "case {n} at {at:?} clip {clip:?}"
                    );
                }
            }
        }
    }

    /// A layer of 192 Ki pixels or more is drawn on several threads (`parallel`):
    /// the bytes are those of `draw_pixmap`, at odd sizes, at places that cut the
    /// bands, and in a clip (`copy` has its test with video frames in
    /// `tests/image_fast.rs`).
    #[test]
    fn threads_give_the_bytes_of_one_thread() {
        use swb_layout::Rect;
        // Four threads for every case, also the small clip and on one core.
        parallel::TEST_THREADS.with(|t| t.set(Some(4)));
        let surface = Rect::new(0.0, 0.0, 701.0, 453.0);
        let backdrop = noise(701, 453, 31, 0);
        let src = noise(613, 389, 5, 120);
        let opaque = noise(613, 389, 6, 0);
        let clips = [
            None,
            Some(Rect::new(30.0, 33.0, 600.0, 421.0)),
            Some(Rect::new(0.0, 31.0, 701.0, 65.0)),
        ];
        for at in [(0, 0), (-13, -29), (97, 61), (60, 100)] {
            for clip in clips {
                let mask = clip.and_then(|c| super::super::geometry::clip_mask(c, surface));
                let limit =
                    clip.map(|c| (c.x as i32, c.y as i32, c.right() as i32, c.bottom() as i32));
                let mut want = backdrop.clone();
                want.draw_pixmap(
                    at.0,
                    at.1,
                    src.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    mask.as_ref(),
                );
                let mut got = backdrop.clone();
                blend_over(&mut got.as_mut(), at, &src, limit);
                assert!(got.data() == want.data(), "blend at {at:?} clip {clip:?}");
                let mut want = backdrop.clone();
                want.draw_pixmap(
                    at.0,
                    at.1,
                    opaque.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    mask.as_ref(),
                );
                let mut got = backdrop.clone();
                blend_over(&mut got.as_mut(), at, &opaque, limit);
                assert!(got.data() == want.data(), "opaque at {at:?} clip {clip:?}");
            }
        }
    }
}
