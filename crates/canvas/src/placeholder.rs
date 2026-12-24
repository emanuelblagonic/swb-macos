//! The frames of an `OffscreenCanvas` for its placeholder canvas element
//! (HTML "the `OffscreenCanvas` interface",
//! <https://html.spec.whatwg.org/multipage/canvas.html#offscreencanvas-placeholder>;
//! ADR 0183 section 3).
//!
//! `transferControlToOffscreen()` makes a [`PlaceholderFrames`] that the
//! element and the `OffscreenCanvas` share. The `OffscreenCanvas` can go to a
//! worker, so the link is the one thing of a canvas that two threads use.
//! The side of the `OffscreenCanvas` puts the pixels of its bitmap there at
//! its rendering update ([`PlaceholderFrames::push`]); the element takes the
//! newest frame when it paints or when a script reads it
//! ([`PlaceholderSource`], the frame source of its canvas). Neither side
//! waits for the other: the lock is held for the exchange of a pointer.
//!
//! The pixels of a frame are shared, not copied: the canvas that drew them
//! copies its bitmap at its next draw (as after `Canvas::snapshot`).
//!
//! **Memory.** A link holds at most one frame, and only until the element
//! takes it. The frames that wait in the links of one document count in a
//! [`FramesInTransit`] of that document, because the budget of a document's
//! canvases (`DocumentCanvasState`) belongs to one thread. A frame past the
//! limit comes without pixels: the element shows a transparent image of its
//! size. So a worker that draws while the page's thread is busy cannot fill
//! the memory with frames that nobody takes.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::{Canvas, DOCUMENT_BYTES, FrameSource, Pixmap};

/// The bytes of the frames that wait for the placeholder elements of one
/// document, with their limit. See the module comment.
#[derive(Debug)]
pub struct FramesInTransit {
    used: AtomicU64,
    limit: u64,
    /// The warning of a frame past the limit was logged.
    warned: AtomicBool,
}

impl Default for FramesInTransit {
    /// The limit of the canvases of a document.
    fn default() -> FramesInTransit {
        FramesInTransit::new(DOCUMENT_BYTES)
    }
}

impl FramesInTransit {
    /// No frames; at most `limit` bytes wait.
    pub fn new(limit: u64) -> FramesInTransit {
        FramesInTransit {
            used: AtomicU64::new(0),
            limit,
            warned: AtomicBool::new(false),
        }
    }

    /// The bytes of the frames that wait.
    pub fn used(&self) -> u64 {
        self.used.load(Ordering::Acquire)
    }

    /// Counts `bytes` if they fit.
    fn reserve(&self, bytes: u64) -> bool {
        self.used
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes).filter(|total| *total <= self.limit)
            })
            .is_ok()
    }

    fn release(&self, bytes: u64) {
        // Each release follows its reserve, so this does not wrap.
        self.used.fetch_sub(bytes, Ordering::AcqRel);
    }

    /// Logs, once, that a frame of `size` did not fit.
    fn warn_full(&self, (width, height): (u32, u32)) {
        if !self.warned.swap(true, Ordering::Relaxed) {
            log::warn!(
                "a frame of {width}x{height} for a placeholder canvas is past the {} MiB of \
                 frames that wait for their elements: it has no pixels",
                self.limit >> 20
            );
        }
    }
}

/// A frame of an `OffscreenCanvas`.
struct Frame {
    /// The premultiplied pixels; `None` for a canvas without a bitmap (a
    /// size of 0, or past a limit).
    pixels: Option<Arc<Pixmap>>,
    /// The bytes of `pixels` that the link counts.
    bytes: u64,
    /// The size of the canvas.
    size: (u32, u32),
    /// HTML's origin-clean flag of the bitmap.
    origin_clean: bool,
}

/// What an `OffscreenCanvas` and its placeholder canvas element share. See
/// the module comment.
pub struct PlaceholderFrames {
    /// The newest frame, until the element takes it.
    frame: Mutex<Option<Frame>>,
    /// The number of frames that were pushed.
    pushed: AtomicU64,
    /// The element is gone: a frame that comes is dropped.
    closed: AtomicBool,
    /// Tells the thread of the element that a frame came.
    wake: Arc<dyn Fn() + Send + Sync>,
    transit: Arc<FramesInTransit>,
}

impl std::fmt::Debug for PlaceholderFrames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlaceholderFrames")
            .field("pushed", &self.pushed)
            .finish_non_exhaustive()
    }
}

impl PlaceholderFrames {
    /// A link without a frame. Each frame calls `wake` (from the thread of
    /// the `OffscreenCanvas`) and counts in `transit` while it waits.
    pub fn new(
        wake: Arc<dyn Fn() + Send + Sync>,
        transit: Arc<FramesInTransit>,
    ) -> Arc<PlaceholderFrames> {
        Arc::new(PlaceholderFrames {
            frame: Mutex::new(None),
            pushed: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            wake,
            transit,
        })
    }

    /// A new frame of a canvas of `size`: its pixels (`None` without a
    /// bitmap) and their origin-clean flag. Any thread. An older frame that
    /// the element did not take goes. Past the limit of the frames in
    /// transit the frame has no pixels. Without an element the frame goes.
    pub fn push(&self, pixels: Option<Arc<Pixmap>>, size: (u32, u32), origin_clean: bool) {
        let old = {
            let mut slot = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
            if self.closed.load(Ordering::Acquire) {
                return;
            }
            // The old frame leaves first: a canvas replaces its own frame
            // also at the limit.
            let old = slot.take();
            if let Some(old) = &old {
                self.transit.release(old.bytes);
            }
            let bytes = pixels.as_ref().map_or(0, |p| p.data().len() as u64);
            let fits = self.transit.reserve(bytes);
            if !fits {
                self.transit.warn_full(size);
            }
            let pixels = pixels.filter(|_| fits);
            *slot = Some(Frame {
                bytes: if fits { bytes } else { 0 },
                pixels,
                size,
                origin_clean,
            });
            self.pushed.fetch_add(1, Ordering::Release);
            old
        };
        // The pixels are freed without the lock.
        drop(old);
        (self.wake)();
    }

    /// The number of frames that were pushed (no lock).
    pub fn pushed(&self) -> u64 {
        self.pushed.load(Ordering::Acquire)
    }

    /// The element is gone: the frame that waits goes, and no other comes.
    fn close(&self) {
        let mut slot = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        self.closed.store(true, Ordering::Release);
        let old = slot.take();
        drop(slot);
        if let Some(old) = old {
            self.transit.release(old.bytes);
        }
    }

    /// Takes the newest frame, with its number, if it is newer than `seen`.
    fn take_newer(&self, seen: u64) -> Option<(u64, Frame)> {
        if self.pushed() == seen {
            return None;
        }
        let mut slot = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        let number = self.pushed();
        let frame = slot.take()?;
        self.transit.release(frame.bytes);
        Some((number, frame))
    }
}

impl Drop for PlaceholderFrames {
    /// A frame that nobody took does not count any more.
    fn drop(&mut self) {
        let slot = self.frame.get_mut().unwrap_or_else(PoisonError::into_inner);
        if let Some(frame) = slot.take() {
            self.transit.release(frame.bytes);
        }
    }
}

/// The frame source of the canvas of a placeholder element: its bitmap is
/// the newest frame of the `OffscreenCanvas`.
#[derive(Debug)]
pub struct PlaceholderSource {
    frames: Arc<PlaceholderFrames>,
    /// The number of the frame that the canvas shows.
    seen: Cell<u64>,
}

impl PlaceholderSource {
    /// The source of the frames of `frames`.
    pub fn new(frames: Arc<PlaceholderFrames>) -> PlaceholderSource {
        PlaceholderSource {
            frames,
            seen: Cell::new(0),
        }
    }

    /// The number of the frame that the canvas shows (0: none yet).
    pub fn shown(&self) -> u64 {
        self.seen.get()
    }
}

impl Drop for PlaceholderSource {
    /// The canvas of the element is gone.
    fn drop(&mut self) {
        self.frames.close();
    }
}

impl FrameSource for PlaceholderSource {
    /// Nothing: the `OffscreenCanvas` pushes its frames.
    fn request(&self) {}

    fn fill(&self, canvas: &mut Canvas) {
        if let Some((number, frame)) = self.frames.take_newer(self.seen.get()) {
            self.seen.set(number);
            canvas.show_frame(frame.pixels, frame.size, frame.origin_clean);
        }
    }
}

impl Canvas {
    /// Makes `pixels` (a frame of a canvas of `size`, `None` without a
    /// bitmap) the bitmap, with their origin-clean flag: the canvas of a
    /// placeholder element shows the frame of its `OffscreenCanvas`. The
    /// pixels are shared. They count in the budget of the document; past
    /// it the canvas has no bitmap. The bitmap counts as changed, and the
    /// document's changed flag is not set (as for
    /// [`Canvas::frame_pixels`]).
    pub fn show_frame(
        &mut self,
        pixels: Option<Arc<Pixmap>>,
        (width, height): (u32, u32),
        origin_clean: bool,
    ) {
        self.budget.release_bytes(self.bytes);
        self.bytes = 0;
        self.width = width;
        self.height = height;
        self.origin_clean = origin_clean;
        self.changed = true;
        let pixels = pixels.filter(|p| p.width() == width && p.height() == height);
        let bytes = u64::from(width) * u64::from(height) * 4;
        self.bitmap = pixels.filter(|_| self.budget.reserve_bytes(bytes));
        if self.bitmap.is_some() {
            self.bytes = bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::sync::atomic::AtomicU32;

    use super::*;
    use crate::DocumentCanvasState;

    fn frame(width: u32, height: u32, color: [u8; 4]) -> Arc<Pixmap> {
        let mut pixmap = Pixmap::new(width, height).expect("a size above 0");
        for pixel in pixmap.data_mut().as_chunks_mut::<4>().0 {
            *pixel = color;
        }
        Arc::new(pixmap)
    }

    #[test]
    fn the_canvas_of_the_element_shows_the_newest_frame() {
        let wakes = Arc::new(AtomicU32::new(0));
        let count = Arc::clone(&wakes);
        let transit = Arc::new(FramesInTransit::default());
        let wake = Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let frames = PlaceholderFrames::new(wake, Arc::clone(&transit));
        let budget = DocumentCanvasState::default();
        let mut canvas = Canvas::new(2, 2, false, &budget);
        canvas.set_frame_source(Some(Rc::new(PlaceholderSource::new(Arc::clone(&frames)))));
        assert!(canvas.take_changed());
        assert!(budget.take_changed());
        // No frame yet: the bitmap stays.
        canvas.fill_frame();
        assert!(!canvas.take_changed());
        // Two frames from another thread; the element takes the newer one.
        let pusher = Arc::clone(&frames);
        std::thread::spawn(move || {
            pusher.push(Some(frame(2, 2, [255, 0, 0, 255])), (2, 2), true);
            pusher.push(Some(frame(4, 3, [0, 0, 255, 255])), (4, 3), false);
        })
        .join()
        .expect("the thread ends");
        assert_eq!(wakes.load(Ordering::Relaxed), 2);
        assert_eq!(frames.pushed(), 2);
        // The frame that waits counts; the one it replaced does not.
        assert_eq!(transit.used(), 4 * 3 * 4);
        canvas.fill_frame();
        assert_eq!(transit.used(), 0);
        assert!(canvas.take_changed());
        assert!(
            !budget.take_changed(),
            "a frame sets no flag of the document"
        );
        assert_eq!((canvas.width(), canvas.height()), (4, 3));
        assert!(!canvas.origin_clean());
        let shown = canvas.snapshot().expect("a bitmap");
        assert_eq!(&shown.data()[..4], &[0, 0, 255, 255]);
        assert_eq!(budget.used(), 4 * 3 * 4);
        // The same frame is not taken twice.
        canvas.fill_frame();
        assert!(!canvas.take_changed());
    }

    #[test]
    fn a_frame_past_the_budget_leaves_no_bitmap() {
        let frames = PlaceholderFrames::new(Arc::new(|| {}), Arc::default());
        let budget = DocumentCanvasState::new(40);
        let mut canvas = Canvas::new(2, 2, false, &budget);
        canvas.set_frame_source(Some(Rc::new(PlaceholderSource::new(Arc::clone(&frames)))));
        frames.push(Some(frame(4, 4, [1, 2, 3, 255])), (4, 4), true);
        canvas.fill_frame();
        assert!(canvas.snapshot().is_none());
        assert_eq!(budget.used(), 0);
        // A canvas without a bitmap (a size of 0) clears the element.
        frames.push(Some(frame(2, 2, [1, 2, 3, 255])), (2, 2), true);
        canvas.fill_frame();
        assert!(canvas.snapshot().is_some());
        frames.push(None, (0, 4), true);
        canvas.fill_frame();
        assert!(canvas.snapshot().is_none());
        assert_eq!((canvas.width(), canvas.height()), (0, 4));
        assert_eq!(budget.used(), 0);
    }

    /// The frames that wait in the links of a document have a limit: a
    /// frame past it comes without pixels, and a frame that is taken,
    /// replaced or dropped with its link frees its bytes.
    #[test]
    fn frames_in_transit_have_a_limit() {
        let transit = Arc::new(FramesInTransit::new(100));
        let link = || PlaceholderFrames::new(Arc::new(|| {}), Arc::clone(&transit));
        let (one, two) = (link(), link());
        one.push(Some(frame(4, 4, [9, 9, 9, 255])), (4, 4), true);
        assert_eq!(transit.used(), 64);
        // The second link's frame does not fit: it has a size and no pixels.
        two.push(Some(frame(4, 4, [9, 9, 9, 255])), (4, 4), true);
        assert_eq!(transit.used(), 64);
        let budget = DocumentCanvasState::default();
        let mut canvas = Canvas::new(1, 1, false, &budget);
        canvas.set_frame_source(Some(Rc::new(PlaceholderSource::new(Arc::clone(&two)))));
        canvas.fill_frame();
        assert_eq!((canvas.width(), canvas.height()), (4, 4));
        assert!(canvas.snapshot().is_none());
        // A link replaces its own frame at the limit.
        one.push(Some(frame(5, 5, [9, 9, 9, 255])), (5, 5), true);
        assert_eq!(transit.used(), 100);
        drop(one);
        assert_eq!(transit.used(), 0);
        two.push(Some(frame(4, 4, [7, 7, 7, 255])), (4, 4), true);
        canvas.fill_frame();
        assert_eq!(transit.used(), 0);
        assert_eq!(
            &canvas.snapshot().expect("a bitmap").data()[..4],
            &[7, 7, 7, 255]
        );
    }
}
