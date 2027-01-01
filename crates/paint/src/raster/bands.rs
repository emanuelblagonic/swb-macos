//! A raster of parts on several threads (ADR 0186): the target is divided into
//! bands of rows, and each band is a raster of the parts inside it
//! ([`rasterize_region`](super::rasterize_region)).
//!
//! - A raster of parts gives the pixels of a full raster bit for bit, whatever
//!   the parts are (ADR 0044 section 18). So the bands change no pixel, and
//!   the frames after this one can have other bands.
//! - Each thread draws into a scratch pixmap of the size of the target, of
//!   which it touches the rows of its band (the system gives memory only to the
//!   rows that are touched), and copies its rows into the target.
//! - A `backdrop-filter` reads pixels around the ones that it changes. A band
//!   also draws the rows outside it that its pixels depend on this way, and
//!   does not copy them.
//! - Each band has the budgets of one raster. When a band leaves something out,
//!   or the bands do too much together (`Budget::most_of_bands`), one pass draws
//!   the frame. So a frame of the bands is complete, also where one pass is
//!   beyond a budget and would leave out the last groups: a band does not charge
//!   what is outside its rows, as a raster of parts does not. The bands share the
//!   budgets for new renderings of SVG images and for reduced images, as the
//!   strips of one pass do; the next frames draw what they left out.
//! - The bands share the caches of the document, and what one raster needs in
//!   several bands (`raster/share.rs`).

use std::sync::{Mutex, MutexGuard, PoisonError};

use swb_layout::{Point, Rect};
use swb_style::Rgba;
use swb_text::Glyphs;

use super::region::Region;
use super::share::Share;
use super::strips::{Strip, copy_part, fill_part, pixel_part, rasterize_strip};
use super::{ImageSource, PixelRect, RasterParams, Skipped, parallel, snap_out};
use crate::damage::{self, Backdrop, merge_until_disjoint};
use crate::display_list::{DisplayItem, DisplayList};
use crate::filter::grow;
use crate::svg::{FrameBudget, VectorCache};

/// Frames are drawn in bands on macOS, where the screens have 4 times the
/// pixels. The pixels are the same with and without them; nobody has measured
/// the time on the other systems.
const ON: bool = cfg!(target_os = "macos");

/// The bands of a target: two for each thread, because the work is not the same
/// in all of them.
const BANDS: u32 = 16;

/// The lowest band, in rows: each one goes through the whole list.
const MIN_ROWS: u32 = 48;

/// What the threads of a raster read.
pub(super) struct Shared<'a> {
    pub(super) list: &'a DisplayList,
    /// `transform_ends` of the list.
    pub(super) ends: &'a [usize],
    pub(super) params: RasterParams,
    pub(super) glyphs: &'a Glyphs<'a>,
    pub(super) images: &'a dyn ImageSource,
    /// The size of the target.
    pub(super) size: (u32, u32),
    /// The device px of its first pixel, if it is a part of a layer.
    pub(super) layer_origin: Option<(i32, i32)>,
    /// See [`super::rasterize_region`].
    pub(super) background: Option<Rgba>,
}

/// One band: the rows from `top` on that `rows` holds.
struct Band<'t> {
    /// Its number in the target: the scratch pixmap that it uses.
    slot: usize,
    top: u32,
    rows: &'t mut [u8],
    /// The parts inside its rows (px of the target), which do not overlap.
    parts: Vec<PixelRect>,
}

#[cfg(test)]
thread_local! {
    /// The rows of the bands of all rasters of this thread, for tests with
    /// small targets.
    pub(crate) static TEST_ROWS: std::cell::Cell<Option<u32>> =
        const { std::cell::Cell::new(None) };
}

/// The rows of a band for a raster of `parts` of a target of `size`; `None` if
/// one thread draws all of them. `filled`: the raster fills the parts first.
pub(super) fn plan(size: (u32, u32), parts: &[PixelRect], filled: bool) -> Option<u32> {
    // Without a background, the pixels below the list are in the target, where
    // the other bands write.
    if !filled {
        return None;
    }
    #[cfg(test)]
    if let Some(rows) = TEST_ROWS.with(std::cell::Cell::get) {
        return Some(rows);
    }
    let pixels = parts.iter().map(PixelRect::area).sum::<u64>();
    if !ON || parallel::threads(pixels as usize) <= 1 {
        return None;
    }
    let rows = size.1.div_ceil(BANDS).max(MIN_ROWS);
    (rows < size.1).then_some(rows)
}

/// The boxes of the list that read the pixels below them, in its order.
fn readers(shared: &Shared<'_>) -> Vec<Backdrop> {
    let reads_below = |item: &DisplayItem| {
        matches!(
            item,
            DisplayItem::BackdropFilter { .. } | DisplayItem::Frame { .. }
        )
    };
    if !shared.list.items.iter().any(reads_below) {
        return Vec::new();
    }
    let keys = damage::media_keys(shared.list, shared.images);
    let mut boxes = damage::backdrops(shared.list, &keys, shared.params);
    let (x, y) = shared.layer_origin.unwrap_or_default();
    for reader in &mut boxes {
        reader.rect = reader.rect.translate(Point::new(-(x as f32), -(y as f32)));
    }
    boxes
}

/// The parts that a band must draw so that the pixels of `parts` are right:
/// `parts`, and what the boxes `readers` read for them. A box can read what an
/// earlier one drew, so the last box is the first one here.
fn drawn_parts(parts: &[PixelRect], readers: &[Backdrop]) -> Vec<Rect> {
    let mut drawn: Vec<Rect> = parts.iter().map(|p| p.to_rect()).collect();
    for reader in readers.iter().rev() {
        // One px more for a box between two pixels.
        let area = reader.rect.outset(1.0);
        let read: Vec<Rect> = drawn
            .iter()
            .filter_map(|part| {
                let shown = part.intersection(&area)?;
                match reader.reach {
                    Some(reach) => grow(shown, reach).intersection(&area),
                    None => Some(area),
                }
            })
            .collect();
        drawn.extend(read.into_iter().map(snap_out));
        merge_until_disjoint(
            &mut drawn,
            |a, b| a.intersection(&b).is_some(),
            |a, b| a.union(&b),
        );
    }
    drawn
}

/// The rows where the bands of `rows` rows of a target of `height` rows start,
/// and `height`. A box of `readers` that every band in it would draw whole, or
/// almost, is in one band.
fn band_edges(height: u32, rows: u32, readers: &[Backdrop]) -> Vec<u32> {
    let mut edges: Vec<u32> = (0..height).step_by(rows.max(1) as usize).collect();
    for reader in readers {
        let (top, bottom) = (reader.rect.y, reader.rect.bottom());
        let whole = reader.reach.is_none_or(|reach| {
            let read = (reach.top + reach.bottom + rows) as f32;
            bottom - top <= read
        });
        if whole {
            edges.retain(|&e| e == 0 || e as f32 <= top || e as f32 >= bottom);
        }
    }
    edges.push(height);
    edges
}

/// Rasterizes the parts `parts` (px of `target`, which do not overlap) in bands
/// of `band_rows` rows (from [`plan`]; all rows for one pass). `None` if several
/// bands cannot draw them: the caller draws them in one pass.
pub(super) fn rasterize(
    shared: &Shared<'_>,
    target: &mut [u8],
    parts: &[PixelRect],
    band_rows: u32,
) -> Option<(Skipped, FrameBudget)> {
    let (width, height) = shared.size;
    let several = band_rows < height;
    let readers = if several { readers(shared) } else { Vec::new() };
    let mut bands = Vec::new();
    let mut rest = target;
    for pair in band_edges(height, band_rows, &readers).windows(2) {
        let &[top, bottom] = pair else {
            break;
        };
        let bytes = width as usize * 4 * (bottom - top) as usize;
        let Some((rows, below)) = std::mem::take(&mut rest).split_at_mut_checked(bytes) else {
            break;
        };
        rest = below;
        let slot = (top / band_rows.max(1)) as usize;
        let inside: Vec<PixelRect> = parts
            .iter()
            .map(|p| PixelRect::from_edges(p.x, p.y.max(top), p.right(), p.bottom().min(bottom)))
            .filter(|p| !p.is_empty())
            .collect();
        if !inside.is_empty() {
            bands.push(Band {
                slot,
                top,
                rows,
                parts: inside,
            });
        }
    }
    if several && bands.len() < 2 {
        return None;
    }
    let share = several.then(Share::default);
    let vectors = shared.images.vector_cache();
    let vectors = vectors.map_or_else(FrameBudget::new, VectorCache::new_frame);
    let total = Mutex::new((Skipped::default(), vectors));
    let pixels = parts.iter().map(PixelRect::area).sum::<u64>() as usize;
    parallel::for_each(bands, pixels, |mut band| {
        // The budgets of all bands belong to one frame.
        let vectors = lock(&total).1.same_frame();
        let left = vectors.left();
        let (skipped, vectors) = draw(shared, &mut band, (&readers, share.as_ref()), vectors);
        let mut total = lock(&total);
        total.0.merge(skipped);
        total.1.merge(&vectors, left);
    });
    let total = total.into_inner().unwrap_or_else(PoisonError::into_inner);
    let left_out = several && total.0.any();
    if left_out || share.is_some_and(|share| share.stopped()) {
        log::debug!("raster: one pass draws the frame (a band left something out: {left_out})");
        return None;
    }
    Some(total)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Rasterizes one band.
fn draw(
    shared: &Shared<'_>,
    band: &mut Band<'_>,
    (readers, share): (&[Backdrop], Option<&Share>),
    mut vectors: FrameBudget,
) -> (Skipped, FrameBudget) {
    let (width, height) = shared.size;
    let mut skipped = Skipped::default();
    let screen = Rect::new(0.0, 0.0, width as f32, height as f32);
    let drawn = drawn_parts(&band.parts, readers)
        .iter()
        .filter_map(|part| part.intersection(&screen))
        .collect();
    let Some(region) = Region::new(drawn) else {
        return (skipped, vectors);
    };
    let filled = parts_of(&region);
    let cache = shared.images.raster_cache();
    let scratch = match cache {
        Some(cache) => cache.take_scratch(band.slot, width, height),
        None => tiny_skia::Pixmap::new(width, height),
    };
    let Some(mut scratch) = scratch else {
        skipped.layers = true;
        return (skipped, vectors);
    };
    for &part in &filled {
        match shared.background {
            Some(color) => fill_part(scratch.data_mut(), width, part, color),
            None => copy_part((band.rows, band.top), (scratch.data_mut(), 0), width, part),
        }
    }
    let strip = Strip::whole(scratch.data_mut(), (width, height), shared.layer_origin);
    skipped.merge(rasterize_strip(
        shared.list,
        shared.ends,
        strip,
        shared.params,
        Some(region),
        (&mut vectors, share),
        shared.glyphs,
        shared.images,
    ));
    for &part in &band.parts {
        copy_part((scratch.data(), 0), (band.rows, band.top), width, part);
    }
    if let Some(cache) = cache {
        cache.put_scratch(band.slot, scratch);
    }
    (skipped, vectors)
}

/// The parts of `region` as rectangles of whole px.
pub(super) fn parts_of(region: &Region) -> Vec<PixelRect> {
    let whole: Rect = region.bounds();
    region.pieces(whole).into_iter().map(pixel_part).collect()
}
