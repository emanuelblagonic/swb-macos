//! The oracle of the damage of frames (ADR 0044 section 18): a pixmap kept
//! between frames and updated with `Page::render_update` (only the damage)
//! must equal a full render of the same frame bit for bit. A difference is a
//! bug of the display list diff, of an input of the render that gives no
//! damage, or of the region raster.
//!
//! After a scroll of the viewport, `render_update` moves the kept pixels
//! first (ADR 0075). The frame must still equal a full render bit for bit:
//! there is no tolerance for rounding.
//!
//! The frame in layers (ADR 0187) is compared too. It is not equal bit for
//! bit: a pixel is wrong if it is outside the range of the pixels around it
//! ([`LAYER_LEVELS`]), and few may be ([`LAYER_PIXELS`]).

use swb_engine::{FrameDamage, Page, PageLayers, Pixmap};
use swb_paint::scene::software::Software;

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
    /// More wrong pixels that a frame of layers may have, for a page whose images are
    /// sampled in another way there.
    pub(crate) sampled: usize,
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
        if damage.full {
            self.full_frames += 1;
        } else if damage.rects.is_empty() {
            self.empty_frames += 1;
        } else {
            self.region_frames += 1;
            self.region_pixels += damage.pixels();
        }
        let full = page.screenshot(false).expect("a viewport screenshot");
        if let Some((x, y, want, got)) = first_difference(&full, kept) {
            let all = differences(&full, kept);
            panic!(
                "{label}: pixel ({x}, {y}) is {got:?} after the damage {damage:?}, a full \
                 render gives {want:?} ({all})"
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
        } + self.sampled;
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
            "{} region frames ({} px, {} after a scroll that moved the pixels), {} full, {} \
             without damage, {} in layers ({} px)",
            self.region_frames,
            self.region_pixels,
            self.scrolled_frames,
            self.full_frames,
            self.empty_frames,
            self.layered.0,
            self.layered.1
        )
    }
}

/// What two pixmaps of the same size differ in, as a text for a failure:
/// the number of pixels, the largest difference of a channel and the box of
/// the pixels (left, top, right, bottom).
fn differences(a: &Pixmap, b: &Pixmap) -> String {
    let width = a.width() as usize;
    let (mut pixels, mut largest) = (0, 0);
    let mut area = (usize::MAX, usize::MAX, 0, 0);
    let pairs = a
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.data().as_chunks::<4>().0);
    for (i, (p, q)) in pairs.enumerate() {
        if p == q {
            continue;
        }
        pixels += 1;
        let most = p.iter().zip(q).map(|(p, q)| p.abs_diff(*q)).max();
        largest = largest.max(most.unwrap_or(0));
        let (column, row) = (i % width, i / width);
        area = (
            area.0.min(column),
            area.1.min(row),
            area.2.max(column),
            area.3.max(row),
        );
    }
    format!("{pixels} pixels differ, by up to {largest} levels, in {area:?}")
}

/// The places of the pixels of `got` that are outside the range of the 9 pixels
/// around them in `full` by more than [`LAYER_LEVELS`].
pub(crate) fn wrong_pixels(got: &Pixmap, full: &Pixmap) -> Vec<(usize, usize)> {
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
