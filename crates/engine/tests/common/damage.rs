//! The oracle of the damage of frames (ADR 0044 section 18): a pixmap kept
//! between frames and updated with `Page::render_update` (only the damage)
//! must equal a full render of the same frame bit for bit. A difference is a
//! bug of the display list diff, of an input of the render that gives no
//! damage, or of the region raster.
//!
//! After a scroll that moved the kept pixels, the frames are equal up to
//! rounding (ADR 0044 section 23): a kept pixel was drawn at another offset,
//! where the `f32` positions of curves, scaled images and gradients round
//! differently. The tolerance: few pixels ([`ROUNDED_SHARE`]) can be off, by at
//! most [`ROUNDING`] levels; and [`EDGE_PIXELS`] pixels on the edges of curves by
//! one step of the antialiasing ([`EDGE_STEP`]).

use swb_engine::{FrameDamage, Page, Pixmap};

/// The levels by which a pixel can be off after a scroll.
const ROUNDING: u8 = 2;
/// One pixel in this many can be off.
const ROUNDED_SHARE: usize = 100;
/// One sample of the antialiasing: a 16th of the 256 levels. The last bit of a
/// position decides whether the edge of a curve covers it.
const EDGE_STEP: u8 = 16;
/// The pixels of a frame that can be off by one sample: 4 of 750,000 were, on Linux
/// at scale 1.25; none on macOS.
const EDGE_PIXELS: usize = 8;

/// A kept pixmap and the counts of the frames.
#[derive(Default)]
pub(crate) struct DamageOracle {
    kept: Option<Pixmap>,
    /// Frames drawn with damage rectangles.
    pub(crate) region_frames: usize,
    /// Frames rasterized in full.
    pub(crate) full_frames: usize,
    /// Frames whose kept pixels moved with a scroll (region frames too).
    pub(crate) scrolled_frames: usize,
    /// True while the pixmap holds pixels that a scroll moved.
    moved: bool,
    /// The most pixels of a frame that differed after a scroll, those by
    /// more than [`ROUNDING`] levels, and the largest difference.
    pub(crate) inexact: (usize, usize, u8),
    /// Frames without damage.
    pub(crate) empty_frames: usize,
    /// The device pixels of the region frames.
    pub(crate) region_pixels: u64,
    /// The damage of the last frame.
    pub(crate) last: Option<FrameDamage>,
}

impl DamageOracle {
    /// Renders a frame into the kept pixmap (in full when the pixmap is new
    /// or the viewport changed size, as the GUI's composer does), renders
    /// the same frame in full, and compares. Returns the full render.
    pub(crate) fn step(&mut self, page: &mut Page, label: &str) -> Pixmap {
        let (width, height) =
            swb_engine::device_size(page.viewport(), page.scale()).expect("a viewport size");
        let fits = self
            .kept
            .as_ref()
            .is_some_and(|k| k.width() == width && k.height() == height);
        let kept = if fits {
            self.kept.as_mut().expect("the kept pixmap")
        } else {
            let mut pixmap = Pixmap::new(width, height).expect("a viewport pixmap");
            page.render(&mut pixmap);
            self.kept.insert(pixmap)
        };
        let damage = page.render_update(kept);
        if damage.shift.is_some() {
            self.scrolled_frames += 1;
        }
        self.moved = !damage.full && (self.moved || damage.shift.is_some());
        if damage.full {
            self.full_frames += 1;
        } else if damage.rects.is_empty() {
            self.empty_frames += 1;
        } else {
            self.region_frames += 1;
            self.region_pixels += damage.pixels();
        }
        let full = page.screenshot(false).expect("a viewport screenshot");
        let rounded = self.moved.then(|| differences(&full, kept));
        if let Some(d) = rounded {
            let (pixels, beyond, largest) = self.inexact;
            self.inexact = (
                pixels.max(d.pixels),
                beyond.max(d.beyond),
                largest.max(d.largest),
            );
        }
        let all = full.data().len() / 4;
        let allowed = rounded.is_some_and(|d| d.allowed(all));
        if let Some((x, y, want, got)) = first_difference(&full, kept).filter(|_| !allowed) {
            panic!(
                "{label}: pixel ({x}, {y}) is {got:?} after the damage {damage:?}, a full \
                 render gives {want:?} (after a scroll: {rounded:?})"
            );
        }
        // The raster caches (ADR 0044 section 19) give the pixels of a raster
        // without them.
        page.set_raster_cache(false);
        let cold = page.screenshot(false).expect("a viewport screenshot");
        page.set_raster_cache(true);
        if let Some((x, y, want, got)) = first_difference(&cold, &full) {
            panic!(
                "{label}: pixel ({x}, {y}) is {got:?} with the raster caches, {want:?} \
                 without them"
            );
        }
        self.last = Some(damage);
        full
    }

    /// A line with the counts.
    pub(crate) fn summary(&self) -> String {
        format!(
            "{} region frames ({} px, {} with a scroll, up to {} px not exact, {} beyond, {} \
             levels), {} full, {} \
             without damage",
            self.region_frames,
            self.region_pixels,
            self.scrolled_frames,
            self.inexact.0,
            self.inexact.1,
            self.inexact.2,
            self.full_frames,
            self.empty_frames
        )
    }
}

/// What two pixmaps differ in.
#[derive(Clone, Copy, Debug)]
struct Differences {
    pixels: usize,
    /// The pixels that differ by more than [`ROUNDING`] levels.
    beyond: usize,
    largest: u8,
    /// The edges of the box of the pixels beyond: left, top, right, bottom.
    area: (usize, usize, usize, usize),
}

impl Differences {
    /// True within the tolerance after a scroll.
    fn allowed(self, all: usize) -> bool {
        let edges =
            !cfg!(target_os = "macos") && self.beyond <= EDGE_PIXELS && self.largest <= EDGE_STEP;
        (self.largest <= ROUNDING || edges) && self.pixels <= all / ROUNDED_SHARE
    }
}

fn differences(full: &Pixmap, kept: &Pixmap) -> Differences {
    let mut found = Differences {
        pixels: 0,
        beyond: 0,
        largest: 0,
        area: (usize::MAX, usize::MAX, 0, 0),
    };
    let width = full.width() as usize;
    let want = full.data().as_chunks::<4>().0;
    let got = kept.data().as_chunks::<4>().0;
    for (i, (p, q)) in want.iter().zip(got).enumerate() {
        if p == q {
            continue;
        }
        let largest = p.iter().zip(q).map(|(p, q)| p.abs_diff(*q)).max();
        let largest = largest.unwrap_or(0);
        found.pixels += 1;
        found.largest = found.largest.max(largest);
        if largest > ROUNDING {
            found.beyond += 1;
            let (column, row) = (i % width, i / width);
            let (left, top, right, bottom) = found.area;
            found.area = (
                left.min(column),
                top.min(row),
                right.max(column),
                bottom.max(row),
            );
        }
    }
    found
}

/// The first pixel where `a` and `b` differ, with both values.
pub(crate) fn first_difference(a: &Pixmap, b: &Pixmap) -> Option<(u32, u32, [u8; 4], [u8; 4])> {
    let width = a.width();
    if a.width() != b.width() || a.height() != b.height() {
        return Some((0, 0, [0; 4], [0; 4]));
    }
    a.data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.data().as_chunks::<4>().0)
        .enumerate()
        .find(|(_, (p, q))| p != q)
        .map(|(i, (p, q))| {
            let i = i as u32;
            (i % width, i / width, *p, *q)
        })
}
