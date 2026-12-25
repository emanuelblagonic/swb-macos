//! Work on many rows of a pixmap, divided among threads.
//!
//! A frame of a video on a screen with 2 device pixels per CSS pixel is a
//! bilinear scale of millions of pixels, and often the composite of a layer
//! of the same size (a rounded clip). Both are independent for each row.

use std::num::NonZeroUsize;
use std::sync::{Mutex, OnceLock, PoisonError};

use tiny_skia::{Paint, PixmapMut, Rect, Transform};

/// Images are drawn in bands on macOS, where the screens have 4 times the
/// pixels. The other systems keep their pixels: a band samples the image at
/// positions with another rounding, so single pixels differ by one level.
const IMAGE_BANDS: bool = cfg!(target_os = "macos");

/// The rows of a band. Bands start at multiples of it, so that the pixels of
/// an image do not depend on the part of it that a raster draws.
const BAND_ROWS: u32 = 32;

/// The least number of pixels for which threads are worth their start (about
/// 30 µs for each).
const MIN_PIXELS: usize = 192 * 1024;

/// The most threads. More do not help: the memory is the limit.
const MAX_THREADS: usize = 6;

/// The threads to use for work on `pixels` pixels.
fn threads(pixels: usize) -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    if pixels < MIN_PIXELS {
        return 1;
    }
    let cores =
        *CORES.get_or_init(|| std::thread::available_parallelism().map_or(1, NonZeroUsize::get));
    cores.clamp(1, MAX_THREADS)
}

/// Runs `work` for each of `parts`, on several threads for `pixels` pixels of
/// work. Each thread takes the next part when it is done with one, so the
/// calling thread does not wait for threads that start late.
fn for_each<T: Send>(parts: Vec<T>, pixels: usize, work: impl Fn(T) + Sync) {
    let count = threads(pixels).min(parts.len());
    if count <= 1 {
        parts.into_iter().for_each(work);
        return;
    }
    let queue = Mutex::new(parts.into_iter());
    let run = || {
        // The lock is free again before `work` runs.
        let next = || queue.lock().unwrap_or_else(PoisonError::into_inner).next();
        while let Some(part) = next() {
            work(part);
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..count {
            // Without another thread the calling one does its work too.
            let _ = std::thread::Builder::new().spawn_scoped(scope, run);
        }
        run();
    });
}

/// True if an image whose whole drawn rectangle has this size is drawn with
/// [`fill_in_bands`], however small the part of it that is drawn now.
pub(super) fn in_bands(width: f32, height: f32) -> bool {
    #[cfg(test)]
    if super::image_fast::GENERAL_ONLY.with(std::cell::Cell::get) {
        return false;
    }
    IMAGE_BANDS && f64::from(width) * f64::from(height) >= MIN_PIXELS as f64
}

/// `target.fill_rect(rect, paint, transform, None)` in bands of
/// [`BAND_ROWS`] rows. `transform` is a translation by whole pixels.
pub(super) fn fill_in_bands(
    target: &mut PixmapMut<'_>,
    rect: Rect,
    paint: &Paint<'_>,
    transform: Transform,
) {
    let width = target.width();
    let (top, bottom) = (rect.top() + transform.ty, rect.bottom() + transform.ty);
    let columns = rect.width().min(width as f32).max(0.0);
    let rows = (bottom.min(target.height() as f32) - top.max(0.0)).max(0.0);
    let bytes = width as usize * 4 * BAND_ROWS as usize;
    let bands: Vec<(u32, &mut [u8])> = target
        .data_mut()
        .chunks_mut(bytes.max(4))
        .enumerate()
        .map(|(k, data)| (k as u32 * BAND_ROWS, data))
        .filter(|(first, _)| {
            (*first as f32) < bottom && first.saturating_add(BAND_ROWS) as f32 > top
        })
        .collect();
    for_each(bands, (columns * rows) as usize, |(first, data)| {
        let height = (data.len() / (width as usize * 4)) as u32;
        if let Some(mut band) = PixmapMut::from_bytes(data, width, height) {
            band.fill_rect(
                rect,
                paint,
                transform.post_translate(0.0, -(first as f32)),
                None,
            );
        }
    });
}

/// Calls `band(k, rows)` for the bands of [`BAND_ROWS`] rows of `data`
/// (`stride` values each; the last band can have fewer rows), on several
/// threads for `pixels` pixels of work. `k`: the first row of the band.
pub(super) fn for_bands<T: Send>(
    data: &mut [T],
    stride: usize,
    pixels: usize,
    band: impl Fn(usize, &mut [T]) + Sync,
) {
    let rows = BAND_ROWS as usize;
    let bands: Vec<(usize, &mut [T])> = data
        .chunks_mut((stride * rows).max(1))
        .enumerate()
        .collect();
    for_each(bands, pixels, |(k, data)| band(k * rows, data));
}

/// Calls `row(k, line)` for the rows `line` of `data` (`stride` values each,
/// `k` from 0), on several threads for `pixels` pixels of work.
pub(super) fn for_rows<T: Send>(
    data: &mut [T],
    stride: usize,
    pixels: usize,
    row: impl Fn(usize, &mut [T]) + Sync,
) {
    for_bands(data, stride, pixels, |first, band| {
        for (i, line) in band.chunks_mut(stride.max(1)).enumerate() {
            row(first + i, line);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::{BlendMode, FilterQuality, Pattern, Pixmap, SpreadMode};

    /// An opaque image with a pattern in every pixel.
    fn picture(width: u32, height: u32) -> Pixmap {
        let mut pixmap = Pixmap::new(width, height).unwrap();
        for (k, px) in pixmap
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            *px = [(k * 7) as u8, (k / 5) as u8, (k * 3 / 2) as u8, 255];
        }
        pixmap
    }

    /// Bands give the pixels of one fill, to one level (the positions in the
    /// image round otherwise), and touch nothing outside the rectangle.
    #[test]
    fn bands_equal_one_fill() {
        let image = picture(320, 180);
        let paint = Paint {
            shader: Pattern::new(
                image.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                1.0,
                Transform::from_row(2.75, 0.0, 0.0, 2.75, 13.0, 40.0),
            ),
            blend_mode: BlendMode::Source,
            anti_alias: false,
            ..Paint::default()
        };
        let rect = Rect::from_xywh(13.0, 40.0, 880.0, 495.0).unwrap();
        for shift in [0.0, -70.0] {
            let transform = Transform::from_translate(0.0, shift);
            let mut one = Pixmap::new(900, 400).unwrap();
            let mut bands = one.clone();
            one.as_mut().fill_rect(rect, &paint, transform, None);
            fill_in_bands(&mut bands.as_mut(), rect, &paint, transform);
            let worst = one
                .data()
                .iter()
                .zip(bands.data())
                .map(|(a, b)| a.abs_diff(*b))
                .max();
            assert!(worst <= Some(1), "{worst:?}");
            assert_eq!(one.pixel(12, 200), bands.pixel(12, 200));
        }
    }

    #[test]
    fn every_row_is_visited_once() {
        let mut data = vec![0_usize; 7 * 1000];
        for_rows(&mut data, 7, usize::MAX, |k, line| {
            for v in line {
                *v += k + 1;
            }
        });
        for (k, line) in data.chunks(7).enumerate() {
            assert_eq!(line, [k + 1; 7]);
        }
        for_rows(&mut data, 0, 0, |_, _| {});
        for_rows(&mut [0_u8; 0], 5, 0, |_, _| panic!("no rows"));
    }
}
