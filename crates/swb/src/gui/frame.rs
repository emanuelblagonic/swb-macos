//! A frame of a page as data (ADR 0191): the changes of its textures and the steps
//! that put them together. The thread of the page draws it, the window shows it, and
//! shows it again with another toolbar without the page.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_engine::{FrameDamage, MediaSync, MovingPage, Page, PageLayers, Pixmap};
use swb_layout::{Matrix, Rect};
use swb_paint::PixelRect;
use swb_paint::scene::{PictureClip, Quad, Step, TextureId, Textures};

/// Bytes per pixel in `Pixmap` data (RGBA, 8 bits per channel).
const BYTES_PER_PIXEL: usize = 4;

/// How many frames the thread of the page keeps, so that the window does not free the
/// lists of a large page.
const KEPT: usize = 3;

/// The page as one texture.
pub(super) const PAGE: TextureId = PageLayers::NAMES;

/// A call of [`Textures`].
#[derive(Debug)]
pub(super) enum TextureChange {
    Create(TextureId, u32, u32),
    /// The rows of `at`, without space between them.
    Write(TextureId, PixelRect, Vec<u8>),
    Remove(TextureId),
}

/// A frame of a page.
#[derive(Debug)]
pub(super) struct PageFrame {
    /// The frames of one run build on each other; a new run starts without textures.
    pub(super) run: u32,
    /// The size of the page area, in device px.
    pub(super) size: (u32, u32),
    pub(super) changes: Vec<TextureChange>,
    /// In px of the page area.
    pub(super) steps: Vec<Step>,
    /// The same as a picture that the window can scroll (ADR 0192); `None` for a page
    /// that is one texture.
    pub(super) moving: Option<Arc<MovingPage>>,
    /// The number of the last order that it shows.
    pub(super) seen: u64,
    /// It shows the same as the frame before, but the window can scroll further.
    pub(super) ahead: bool,
    pub(super) damage: FrameDamage,
    /// How long the page took to draw.
    pub(super) took: Duration,
    /// The videos of the frame, for the frame log.
    pub(super) sync: Vec<MediaSync>,
}

/// Notes the changes of textures.
#[derive(Debug)]
struct Recorder {
    changes: Vec<TextureChange>,
    max_side: u32,
}

impl Textures for Recorder {
    fn create(&mut self, id: TextureId, width: u32, height: u32) -> bool {
        let fits = width <= self.max_side && height <= self.max_side;
        if fits {
            self.changes.push(TextureChange::Create(id, width, height));
        }
        fits
    }

    fn write(&mut self, id: TextureId, at: PixelRect, pixels: &[u8], stride: usize) {
        let row = at.width as usize * BYTES_PER_PIXEL;
        let rows = at.height as usize;
        let mut own = Vec::with_capacity(row * rows);
        for y in 0..rows {
            let from = y * stride;
            let Some(pixels) = pixels.get(from..from + row) else {
                log::warn!("a texture gets too few pixels");
                return;
            };
            own.extend_from_slice(pixels);
        }
        self.changes.push(TextureChange::Write(id, at, own));
    }

    fn remove(&mut self, id: TextureId) {
        self.changes.push(TextureChange::Remove(id));
    }
}

/// How the window takes the frames of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Target {
    /// The size of the page area, in device px.
    pub(super) size: (u32, u32),
    /// The graphics card puts layers together. If not, a frame is one picture.
    pub(super) layered: bool,
    /// The longest side of a texture.
    pub(super) max_side: u32,
}

/// Draws the frames of a page.
#[derive(Debug, Default)]
pub(super) struct Painter {
    layers: PageLayers,
    /// The last frame that was one picture, which `Page::render_update` goes on from.
    pixels: Option<Pixmap>,
    /// The size of the texture [`PAGE`], while there is one.
    whole: Option<(u32, u32)>,
    /// The last frames that were layers, the newest last.
    kept: VecDeque<Arc<MovingPage>>,
}

impl Painter {
    /// The page's frame. A page that cannot be divided into layers is one texture,
    /// of which a frame writes the damage.
    pub(super) fn draw(&mut self, page: &mut Page, target: Target, run: u32) -> PageFrame {
        let started = Instant::now();
        let mut textures = Recorder {
            changes: Vec::new(),
            max_side: target.max_side,
        };
        let size = target.size;
        let picture = target
            .layered
            .then(|| page.render_layers(&mut self.layers, size, &mut textures))
            .flatten();
        let (steps, damage) = if let Some(picture) = picture {
            if self.whole.take().is_some() {
                textures.remove(PAGE);
            }
            let drawn = self.layers.stats().drawn;
            (picture.steps, FrameDamage::layers(size, drawn))
        } else {
            self.kept.clear();
            self.draw_whole(page, size, &mut textures)
        };
        let layered = self.whole.is_none();
        PageFrame {
            run,
            size,
            changes: textures.changes,
            steps,
            moving: layered.then(|| self.moving(page, size)).flatten(),
            seen: 0,
            ahead: false,
            damage,
            took: started.elapsed(),
            sync: Vec::new(),
        }
    }

    /// The last frame, whose layers are up to date, as a picture that can scroll.
    fn moving(&mut self, page: &mut Page, size: (u32, u32)) -> Option<Arc<MovingPage>> {
        if !super::scroll::enabled() {
            return None;
        }
        let moving = Arc::new(page.moving_page(&mut self.layers, size)?);
        if self.kept.len() == KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back(Arc::clone(&moving));
        Some(moving)
    }

    /// Draws something near the viewport of the last frame, so that the window can scroll
    /// there without the page. `None` if there is nothing to draw. The page must not have
    /// changed since that frame.
    pub(super) fn draw_ahead(
        &mut self,
        page: &mut Page,
        target: Target,
        run: u32,
    ) -> Option<PageFrame> {
        if !self.has_layers(target) {
            return None;
        }
        let started = Instant::now();
        let mut textures = Recorder {
            changes: Vec::new(),
            max_side: target.max_side,
        };
        if !page.draw_ahead(&mut self.layers, target.size, &mut textures) {
            return None;
        }
        Some(PageFrame {
            run,
            size: target.size,
            changes: textures.changes,
            steps: Vec::new(),
            moving: self.moving(page, target.size),
            seen: 0,
            ahead: true,
            damage: FrameDamage::default(),
            took: started.elapsed(),
            sync: Vec::new(),
        })
    }

    /// When [`Painter::draw_ahead`] has something to do again although nothing happens.
    pub(super) fn ahead_due(&self, page: &Page, target: Target) -> Option<Instant> {
        self.has_layers(target)
            .then(|| page.ahead_due(&self.layers))
            .flatten()
    }

    /// True if the last frame was a picture that can scroll.
    fn has_layers(&self, target: Target) -> bool {
        target.layered && self.whole.is_none() && !self.kept.is_empty()
    }

    /// Draws the page's frame as one picture, and copies the damage into the texture.
    fn draw_whole(
        &mut self,
        page: &mut Page,
        size: (u32, u32),
        textures: &mut dyn Textures,
    ) -> (Vec<Step>, FrameDamage) {
        let kept = self
            .pixels
            .as_ref()
            .is_some_and(|p| (p.width(), p.height()) == size);
        if !kept {
            self.pixels = Pixmap::new(size.0, size.1);
        }
        let Some(target) = &mut self.pixels else {
            log::warn!("no memory for a page of {} x {} px", size.0, size.1);
            return (Vec::new(), FrameDamage::default());
        };
        let damage = if kept {
            page.render_update(target)
        } else {
            page.render(target);
            FrameDamage::full(size)
        };
        let known = self.whole == Some(size);
        if !known {
            self.whole = textures.create(PAGE, size.0, size.1).then_some(size);
        }
        let stride = size.0 as usize * BYTES_PER_PIXEL;
        let mut write = |x: Range<u32>, y: Range<u32>| {
            let first = y.start as usize * stride + x.start as usize * BYTES_PER_PIXEL;
            if let Some(pixels) = target.data().get(first..) {
                let at = PixelRect::from_edges(x.start, y.start, x.end, y.end);
                textures.write(PAGE, at, pixels, stride);
            }
        };
        if !known || damage.changes_every_row() {
            write(0..size.0, 0..size.1);
        } else {
            for r in &damage.rects {
                write(r.x..r.right(), r.y..r.bottom());
            }
        }
        let area = Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
        let step = Step::Quad(Quad {
            texture: PAGE,
            source: area,
            matrix: Matrix::IDENTITY,
            opacity: 1.0,
            clip: PictureClip {
                rect: area,
                rounded: Vec::new(),
            },
        });
        (vec![step], damage)
    }
}
