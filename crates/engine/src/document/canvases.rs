//! The `<canvas>` elements of a document that have a 2D context (ADR 0051
//! section 6) or a WebGL context (ADR 0060 section 4). The bindings make
//! each canvas through `EngineHost::new_canvas` and draw into it; before a
//! frame, the engine takes a snapshot of each bitmap that changed into the
//! document's images, which bumps the image's content generation: the
//! damage of the frame is the canvas's box, and no style, layout or display
//! list work runs.
//!
//! The bitmap of a WebGL canvas comes from its frame source in two steps
//! (the present of ADR 0060 section 4): [`DocumentState::request_canvas_frames`]
//! asks the GPU process for the frames of the connected canvases whose
//! context drew (at the end of a rendering update and at the start of a
//! render); [`DocumentState::sync_canvas_images`], when the render needs
//! the images, waits for them and reads them into the bitmaps.
//!
//! A canvas that transferred its control (ADR 0183 section 3) shows the
//! frames of an `OffscreenCanvas`, which can be in a worker. Its frame
//! source is a `swb_canvas::PlaceholderSource`; the thread that gives a
//! frame calls the wake function of the link
//! ([`DocumentState::placeholder_frames`]), which sets two flags here and
//! wakes the page's loop. The page never waits for the other thread. The
//! frames that wait in the links count in `Canvases::transit`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use swb_canvas::{Canvas, DocumentCanvasState, FramesInTransit, PlaceholderFrames};
use swb_dom::NodeId;

use super::DocumentState;
use crate::workers::WorkerPool;

/// The canvases of a document and their shared budgets.
#[derive(Debug, Default)]
pub(crate) struct Canvases {
    /// What the canvases share: the memory and work budgets and the changed
    /// flag.
    budget: DocumentCanvasState,
    by_node: HashMap<NodeId, Rc<RefCell<Canvas>>>,
    /// A canvas outside the document changed since the last frame: its
    /// pixels are taken when it is connected.
    detached_changed: bool,
    /// The last answer of [`DocumentState::image_straight`] with the
    /// [`swb_paint::DecodedImage::id`] of its image.
    straight_image: Option<(u64, Arc<Vec<u8>>)>,
    /// A placeholder canvas got a frame that no render took yet. Set from
    /// the thread of the `OffscreenCanvas`.
    news: Arc<AtomicBool>,
    /// A placeholder canvas got a frame since the rendering update last
    /// gave the placeholders their sizes.
    sizes_due: Arc<AtomicBool>,
    /// The bytes of the frames that wait for the placeholder canvases.
    transit: Arc<FramesInTransit>,
}

/// The most bytes of straight pixels that a document keeps for the next
/// upload of the same image: one image of 2048 x 2048.
const MAX_KEPT_STRAIGHT: usize = 16 << 20;

impl Canvases {
    /// The canvas of the element `node`, made with a bitmap of `size` (the
    /// element's `width` and `height`) if it has none.
    pub(crate) fn create(
        &mut self,
        node: NodeId,
        (width, height): (u32, u32),
        opaque: bool,
    ) -> Rc<RefCell<Canvas>> {
        let budget = &self.budget;
        Rc::clone(
            self.by_node.entry(node).or_insert_with(|| {
                Rc::new(RefCell::new(Canvas::new(width, height, opaque, budget)))
            }),
        )
    }

    /// Drops the canvas of the element `node`, which no script can reach
    /// any more. The element is outside the document and stays there, so
    /// nothing shows it.
    pub(crate) fn forget(&mut self, node: NodeId) {
        self.by_node.remove(&node);
    }

    /// [`Canvases::forget`] for the elements that left the arena `dom`.
    pub(crate) fn drop_gone(&mut self, dom: &swb_dom::Document) {
        self.by_node.retain(|node, _| dom.has(*node));
    }

    /// The budgets that the document's canvases share.
    pub(crate) fn budget(&self) -> DocumentCanvasState {
        self.budget.clone()
    }

    /// The PNG of a transparent `width` by `height` image, charged to the
    /// document's work budget (`toDataURL()` of a canvas without context).
    pub(crate) fn blank_png(&self, width: u32, height: u32) -> Option<Vec<u8>> {
        Canvas::blank_png(width, height, &self.budget)
    }

    /// True if a script drew since the last frame took the bitmaps: the
    /// frame is outdated. A canvas outside the document does not count
    /// after that frame.
    pub(crate) fn drawn(&self) -> bool {
        self.budget.changed() || self.news.load(Ordering::Acquire)
    }

    /// True if a placeholder canvas got a frame since the last call of
    /// [`Canvases::take_sizes_due`].
    pub(crate) fn sizes_due(&self) -> bool {
        self.sizes_due.load(Ordering::Acquire)
    }

    /// True, once, if a placeholder canvas got a frame: the rendering
    /// update gives the placeholder elements the sizes of their frames.
    pub(crate) fn take_sizes_due(&self) -> bool {
        self.sizes_due.swap(false, Ordering::AcqRel)
    }

    /// The bytes of the bitmaps.
    pub(crate) fn bytes(&self) -> u64 {
        self.budget.used()
    }

    /// A task starts: the draws may do their share of work again (ADR 0051
    /// section 7).
    pub(crate) fn begin_task(&self) {
        self.budget.begin_task();
    }
}

impl DocumentState {
    /// A link for a placeholder canvas of this document and its
    /// `OffscreenCanvas`. After each frame, from the thread of the
    /// `OffscreenCanvas`, the document knows that it has a frame to show,
    /// and the page's loop wakes.
    pub(crate) fn placeholder_frames(&self) -> Arc<PlaceholderFrames> {
        let news = Arc::clone(&self.canvases.news);
        let sizes_due = Arc::clone(&self.canvases.sizes_due);
        let wake = self.workers.as_ref().map(WorkerPool::page_waker);
        let wake = Arc::new(move || {
            news.store(true, Ordering::Release);
            sizes_due.store(true, Ordering::Release);
            if let Some(wake) = &wake {
                wake();
            }
        });
        PlaceholderFrames::new(wake, Arc::clone(&self.canvases.transit))
    }

    /// Step 1 of the present of the WebGL canvases (ADR 0060 section 4):
    /// each connected canvas whose context drew since its last present asks
    /// the GPU process for its frame. A canvas outside the document is not
    /// presented (its drawing buffer is not cleared).
    pub(crate) fn request_canvas_frames(&self) {
        if !self.canvases.drawn() && !self.canvases.detached_changed {
            return;
        }
        for (&node, canvas) in &self.canvases.by_node {
            if !self.dom.is_connected(node) {
                continue;
            }
            if let Ok(canvas) = canvas.try_borrow()
                && canvas.changed()
            {
                canvas.request_frame();
            }
        }
    }

    /// Gives the images of the document the bitmaps of the connected
    /// canvases that changed since the last call; a WebGL canvas first gets
    /// the frame that [`DocumentState::request_canvas_frames`] asked for.
    pub(crate) fn sync_canvas_images(&mut self) {
        // A frame is also a point where the work budget is full again: a
        // document that is not the current one of a task (a script draws
        // into the canvas of another document) does not stay out of work.
        self.canvases.begin_task();
        // Before the bitmaps are read: a frame that comes during the loop
        // sets the flag again.
        let news = self.canvases.news.swap(false, Ordering::AcqRel);
        if !self.canvases.budget.take_changed() && !self.canvases.detached_changed && !news {
            return;
        }
        let mut detached_changed = false;
        for (&node, canvas) in &self.canvases.by_node {
            let Ok(mut canvas) = canvas.try_borrow_mut() else {
                detached_changed = true;
                continue;
            };
            // The frame of a WebGL canvas that was asked for, or the newest
            // frame of a placeholder canvas (also outside the document: it
            // shows when the canvas is connected).
            canvas.fill_frame();
            if !self.dom.is_connected(node) {
                detached_changed |= canvas.changed();
                continue;
            }
            if canvas.take_changed() {
                self.images.set_canvas(node, canvas.snapshot());
            }
        }
        self.canvases.detached_changed = detached_changed;
    }

    /// What the `img` element `node` gives `drawImage` of Canvas 2D: its
    /// raster pixels if it is complete and decoded; the size of an SVG
    /// image ([`DocumentState::vector_pixels`] draws it); nothing if it is
    /// not complete or has no `src`; the "broken" state if it is complete
    /// with a `src` and no image (a failed load). `default_size` is the
    /// size of an SVG image that has none (ADR 0071 section 9).
    pub(crate) fn image_pixels(
        &mut self,
        node: NodeId,
        default_size: (f32, f32),
    ) -> swb_web::ImageDraw {
        use swb_web::ImageDraw;
        let info = self.image_info(node);
        if !info.complete {
            return ImageDraw::Nothing;
        }
        if let Some(key) = self.image_request(node).cloned() {
            self.images.unpack(&key);
        }
        let drawn = self.images.draw_raster(node, self.image_request(node));
        self.sweep_blob_images(false);
        let Some((pixels, origin_clean)) = drawn else {
            if let Some((image, _)) = self.images.drawn_image(node, self.image_request(node))
                && image.is_vector()
            {
                let natural = self.density_corrected(node, image.natural_size());
                let both = natural.width.is_some() && natural.height.is_some();
                let one = natural.width.is_some() || natural.height.is_some();
                let (width, height) = natural.concrete(default_size);
                return ImageDraw::Vector(swb_web::VectorDraw {
                    width,
                    height,
                    has_width_and_height: both,
                    has_size: both || (one && natural.ratio.is_some()),
                });
            }
            let loaded = self.images.is_loaded(node, self.image_request(node));
            return if loaded || info.current_src.is_empty() {
                ImageDraw::Nothing
            } else {
                ImageDraw::Broken
            };
        };
        // A density-corrected size of 0 (a huge density) falls back to the
        // raster's own size.
        let width = if info.natural_width == 0 {
            pixels.width()
        } else {
            info.natural_width
        };
        let height = if info.natural_height == 0 {
            pixels.height()
        } else {
            info.natural_height
        };
        ImageDraw::Pixels(swb_web::ImagePixels {
            pixels,
            width,
            height,
            origin_clean,
        })
    }

    /// The straight pixels of the raster image that the `img` element `node` shows, where the
    /// premultiplied ones lost colors. The last answer stays for the next call: a page can
    /// upload one image to several textures, or in every frame.
    pub(crate) fn image_straight(&mut self, node: NodeId) -> Option<Arc<Vec<u8>>> {
        let (image, _) = self.images.drawn_image(node, self.image_request(node))?;
        let id = image.id();
        if let Some((last, pixels)) = &self.canvases.straight_image
            && *last == id
        {
            return Some(Arc::clone(pixels));
        }
        let pixels = Arc::new(image.straight()?);
        self.canvases.straight_image =
            (pixels.len() <= MAX_KEPT_STRAIGHT).then(|| (id, Arc::clone(&pixels)));
        Some(pixels)
    }

    /// The SVG image that the `img` element `node` shows, at about `size` pixels.
    pub(crate) fn vector_pixels(
        &mut self,
        node: NodeId,
        draw: swb_web::VectorDraw,
        size: (u32, u32),
    ) -> Option<swb_web::ImagePixels> {
        let (image, origin_clean) = self.images.drawn_image(node, self.image_request(node))?;
        let image = Arc::clone(image);
        let concrete = (draw.width, draw.height);
        let pixels = self.with_lent_fonts(|doc, fonts| {
            image.vector_pixels(concrete, size, doc.images.vector_cache(), fonts)
        });
        Some(swb_web::ImagePixels {
            pixels: pixels.flatten()?,
            width: draw.width as u32,
            height: draw.height as u32,
            origin_clean,
        })
    }

    /// The bytes of the document's canvas bitmaps.
    pub(crate) fn canvas_bytes(&self) -> u64 {
        self.canvases.bytes()
    }
}
