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
//!
//! Each frame is also drawn in layers (`Page::render_layers`, ADR 0187), with the
//! same textures from frame to frame, and put together in software. What is turned,
//! scaled or moved by a part of a pixel has other edges there: a pixel is wrong if
//! it is outside the range of the 9 pixels around its place in the full render
//! ([`LAYER_LEVELS`]), and few may be ([`LAYER_PIXELS`]).

use swb_engine::{FrameDamage, Page, PageLayers, Pixmap};
use swb_paint::scene::software::Software;

/// The levels by which a pixel can be off after a scroll.
const ROUNDING: u8 = 2;
/// One pixel in this many can be off.
const ROUNDED_SHARE: usize = 100;
/// One sample of the antialiasing: a 16th of the 256 levels. The last bit of a
/// position decides whether the edge of a curve covers it.
const EDGE_STEP: u8 = 16;
/// The pixels of a frame that can be off by one sample, at scale 1.25: 4 of 750,000
/// were on Linux, and 3 on macOS since the layout rounds differently (ADR 0190).
const EDGE_PIXELS: usize = 8;

/// A pixel of the layers is wrong if a channel is so many levels outside the
/// range of the pixels around it.
const LAYER_LEVELS: u8 = 24;
/// The wrong pixels that a frame of layers may have: corners of turned boxes.
const LAYER_PIXELS: usize = 40;
/// The same at a scale like 1.25: an edge there can be at half a pixel, and the
/// layers round it from a grid, so a row of a box can be one pixel away.
const LAYER_PIXELS_FRACTIONAL: usize = 1000;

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
    /// The kept layers and their pixels.
    layers: PageLayers,
    textures: Software,
    /// Frames drawn in layers, and the most wrong pixels of one.
    pub(crate) layered: (usize, usize),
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
        self.step_layers(page, label, &full);
        full
    }

    /// Draws the frame `full` in layers and compares.
    fn step_layers(&mut self, page: &mut Page, label: &str, full: &Pixmap) {
        let size = (full.width(), full.height());
        let Some(picture) = page.render_layers(&mut self.layers, size, &mut self.textures) else {
            return;
        };
        let got = self.textures.draw(&picture).expect("a picture of layers");
        let wrong = wrong_pixels(&got, full);
        let most = if page.scale().fract() == 0.0 {
            LAYER_PIXELS
        } else {
            LAYER_PIXELS_FRACTIONAL
        };
        self.layered.0 += 1;
        self.layered.1 = self.layered.1.max(wrong.len());
        assert!(
            wrong.len() <= most,
            "{label}: {} pixels of the layers are wrong, the first ones at {:?}; {:?}",
            wrong.len(),
            wrong.get(..5),
            self.layers.stats()
        );
    }

    /// A line with the counts.
    pub(crate) fn summary(&self) -> String {
        format!(
            "{} region frames ({} px, {} with a scroll, up to {} px not exact, {} beyond, {} \
             levels), {} full, {} \
             without damage, {} in layers ({} px)",
            self.region_frames,
            self.region_pixels,
            self.scrolled_frames,
            self.inexact.0,
            self.inexact.1,
            self.inexact.2,
            self.full_frames,
            self.empty_frames,
            self.layered.0,
            self.layered.1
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
        let edges = self.beyond <= EDGE_PIXELS && self.largest <= EDGE_STEP;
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

/// The places of the pixels of `got` that are outside the range of the 9 pixels
/// around them in `full` by more than [`LAYER_LEVELS`].
fn wrong_pixels(got: &Pixmap, full: &Pixmap) -> Vec<(usize, usize)> {
    let (width, height) = (full.width() as usize, full.height() as usize);
    let want = full.data().as_chunks::<4>().0;
    let pixels = got.data().as_chunks::<4>().0.iter().zip(want).enumerate();
    let wrong = |x: usize, y: usize, p: &[u8; 4]| {
        let mut low = [255u8; 4];
        let mut high = [0u8; 4];
        for y in y.saturating_sub(1)..(y + 2).min(height) {
            for q in &want[y * width + x.saturating_sub(1)..y * width + (x + 2).min(width)] {
                for c in 0..4 {
                    low[c] = low[c].min(q[c]);
                    high[c] = high[c].max(q[c]);
                }
            }
        }
        (0..4).any(|c| {
            p[c] < low[c].saturating_sub(LAYER_LEVELS)
                || p[c] > high[c].saturating_add(LAYER_LEVELS)
        })
    };
    pixels
        .filter(|(_, (p, q))| p != q)
        .map(|(i, (p, _))| (i % width, i / width, p))
        .filter(|(x, y, p)| wrong(*x, *y, p))
        .map(|(x, y, _)| (x, y))
        .collect()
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
