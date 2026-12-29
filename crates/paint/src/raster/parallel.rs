//! Work on many rows of a pixmap, divided among threads.
//!
//! A frame of a video on a screen with 2 device pixels per CSS pixel is a
//! bilinear scale of millions of pixels, and often the composite of a layer
//! of the same size (a rounded clip). Both are independent for each row.

use std::cell::Cell;
use std::num::NonZeroUsize;
use std::sync::{Mutex, OnceLock, PoisonError};

use tiny_skia::{IntSize, Mask, Paint, PixmapMut, Rect, Transform};

/// Whether large images take the general path in bands ([`fill_in_bands`]):
/// on macOS, where the screens have 4 times the pixels. The bands are 3.5 to
/// 4.3 times faster than one pass for a full-window image (`time_of_bands`).
/// The other systems keep their pixels (ADR 0044, M25 step 5): a band samples
/// the image at positions with another rounding, so single pixels differ by
/// one level from one pass (7,123 pixels of the bbc fixture's full page,
/// which changes its snapshot). The fast paths of `image_fast.rs` use the
/// threads with the same bytes and need no bands.
const IMAGE_BANDS: bool = cfg!(target_os = "macos");

/// The rows of a band. Bands start at multiples of it, so that the pixels of
/// an image do not depend on the part of it that a raster draws.
const BAND_ROWS: u32 = 32;

/// The least number of pixels for which threads are worth their start (about
/// 30 µs for each).
const MIN_PIXELS: usize = 192 * 1024;

/// The most threads. More do not help: the memory is the limit.
const MAX_THREADS: usize = if cfg!(target_os = "macos") { 8 } else { 6 };

thread_local! {
    /// True on a thread that does one of several parts of a work: the work in
    /// it does not start more threads.
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

/// Sets [`BUSY`] until it is dropped, also when the work panics.
struct Busy;

impl Busy {
    fn start() -> Busy {
        BUSY.with(|busy| busy.set(true));
        Busy
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.with(|busy| busy.set(false));
    }
}

#[cfg(test)]
thread_local! {
    /// The number of threads in the tests of this thread, for any amount of
    /// work: several threads also on a machine with one core.
    pub(super) static TEST_THREADS: Cell<Option<usize>> = const { Cell::new(None) };
    /// Draws every image and every resampled layer of this thread in bands,
    /// of any size and on every system. The fast paths of `image_fast.rs`
    /// step aside, so that the bands draw the image.
    pub(crate) static TEST_BANDS: Cell<bool> = const { Cell::new(false) };
}

/// The threads to use for work on `pixels` pixels.
pub(super) fn threads(pixels: usize) -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    if BUSY.with(Cell::get) {
        return 1;
    }
    #[cfg(test)]
    if let Some(count) = TEST_THREADS.with(Cell::get) {
        return count;
    }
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
pub(super) fn for_each<T: Send>(parts: Vec<T>, pixels: usize, work: impl Fn(T) + Sync) {
    let count = threads(pixels).min(parts.len());
    if count <= 1 {
        parts.into_iter().for_each(work);
        return;
    }
    let queue = Mutex::new(parts.into_iter());
    let run = || {
        let _busy = Busy::start();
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
    if super::image_fast::GENERAL_ONLY.with(Cell::get) {
        return false;
    }
    #[cfg(test)]
    if TEST_BANDS.with(Cell::get) {
        return true;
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

/// `target.fill_rect(rect, paint, transform, mask)` for a transform that
/// resamples the paint, in bands of [`BAND_ROWS`] rows: those that `rows`
/// (first and last row of the target) touches.
pub(super) fn fill_transformed_in_bands(
    target: &mut PixmapMut<'_>,
    rect: Rect,
    paint: &Paint<'_>,
    transform: Transform,
    mask: Option<&Mask>,
    rows: (f32, f32),
) {
    let width = target.width() as usize;
    let bytes = width * 4 * BAND_ROWS as usize;
    let bands: Vec<(u32, &mut [u8])> = target
        .data_mut()
        .chunks_mut(bytes.max(4))
        .enumerate()
        .map(|(k, data)| (k as u32 * BAND_ROWS, data))
        .filter(|(first, _)| {
            (*first as f32) < rows.1 && first.saturating_add(BAND_ROWS) as f32 > rows.0
        })
        .collect();
    let pixels = bands.len() * BAND_ROWS as usize * width;
    for_each(bands, pixels, |(first, data)| {
        let height = (data.len() / (width * 4)) as u32;
        let from = first as usize * width;
        let rows_of = |m: &Mask| {
            let values = m.data().get(from..from + height as usize * width)?;
            Mask::from_vec(values.to_vec(), IntSize::from_wh(width as u32, height)?)
        };
        let part = mask.and_then(rows_of);
        if mask.is_some() && part.is_none() {
            return;
        }
        if let Some(mut band) = PixmapMut::from_bytes(data, width as u32, height) {
            band.fill_rect(
                rect,
                paint,
                transform.post_translate(0.0, -(first as f32)),
                part.as_ref(),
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

    /// The time of one fill and of bands for a full-window image at scales 1
    /// and 2 (`docs/performance.md`, M25 step 5):
    /// `cargo test --release -p swb-paint --lib parallel::tests::time_of_bands -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn time_of_bands() {
        let image = picture(1024, 1024);
        for (scale, width, height) in [(1.0_f32, 1280_u32, 818_u32), (2.0, 2560, 1636)] {
            let (w, h) = (width as f32, height as f32);
            let paint = Paint {
                shader: Pattern::new(
                    image.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Bilinear,
                    1.0,
                    Transform::from_row(w / 1024.0, 0.0, 0.0, h / 1024.0, 0.0, 0.0),
                ),
                blend_mode: BlendMode::SourceOver,
                anti_alias: false,
                ..Paint::default()
            };
            let rect = Rect::from_xywh(0.0, 0.0, w, h).unwrap();
            let mut target = Pixmap::new(width, height).unwrap();
            for _ in 0..3 {
                let start = std::time::Instant::now();
                target
                    .as_mut()
                    .fill_rect(rect, &paint, Transform::identity(), None);
                let one = start.elapsed();
                let start = std::time::Instant::now();
                fill_in_bands(&mut target.as_mut(), rect, &paint, Transform::identity());
                println!(
                    "scale {scale}: one pass {one:?}, bands {:?}",
                    start.elapsed()
                );
            }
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
