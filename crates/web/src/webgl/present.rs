//! The frames of a context and the reads of its canvas (ADR 0060 section
//! 4, M23 step 5a4a).
//!
//! The canvas element of a context gets a bitmap from the engine
//! (`EngineHost::new_canvas`, as a 2D canvas does) of the drawing buffer's
//! size, and [`Frames`] as its frame source. The engine asks each connected
//! canvas for a frame at the end of a rendering update and at the start of
//! a render ([`swb_canvas::FrameSource::request`]): if the context drew
//! since its last present, the sink sends the records and `Present`, and
//! the GPU process copies the drawing buffer into the frame file (and
//! clears it, with `preserveDrawingBuffer: false`). When the render needs
//! the image ([`swb_canvas::FrameSource::fill`]) the sink waits for
//! `Presented` and the frame is read into the bitmap, made premultiplied
//! (ADR 0051 section 3). A canvas that is not in the document is never
//! asked, so its drawing buffer is never cleared (Chromium, measured).
//!
//! A read of the canvas by a script (`toDataURL`, `drawImage` into a 2D
//! canvas) reads the drawing buffer as it is now ([`canvas_image`]); after
//! a present with `preserveDrawingBuffer: false` that is transparent black.
//!
//! An `OffscreenCanvas` with a placeholder canvas element has the same
//! frames in a bitmap of its own ([`show_in`]): the rendering update of its
//! window or worker asks for the frame, waits for it and gives the pixels
//! to the element (`canvas_offscreen.rs`). In a worker the wait is on the
//! worker's thread and on its own channel.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use swb_canvas::{Canvas, FrameSource, Pixmap, pixmap_from_rgba, premultiply_frame};
use swb_dom::NodeId;
use swb_js::{Runtime, VmResult};

use super::context::Context;
use super::page::{ContextShared, PageGl};
use crate::state::{Slot, engine_mut, side_object};

/// The frame source of a context's canvas.
pub(crate) struct Frames {
    page: Rc<PageGl>,
    shared: Rc<ContextShared>,
    /// `premultipliedAlpha`: the drawn colors are premultiplied.
    premultiplied: bool,
    /// `alpha: false`: the frames are opaque.
    opaque: bool,
}

impl std::fmt::Debug for Frames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frames")
            .field("context", &self.shared.id)
            .finish_non_exhaustive()
    }
}

impl Frames {
    /// The frames of `ctx`.
    pub(crate) fn of(ctx: &Context) -> Frames {
        Frames {
            page: Rc::clone(&ctx.page),
            shared: Rc::clone(&ctx.shared),
            premultiplied: ctx.attributes.premultiplied_alpha,
            opaque: !ctx.attributes.alpha,
        }
    }
}

impl FrameSource for Frames {
    fn request(&self) {
        let shared = &self.shared;
        if shared.lost.get() || !shared.drew.get() || !self.page.apply_resize(shared) {
            return;
        }
        let Ok(mut sink) = self.page.sink.try_borrow_mut() else {
            return;
        };
        match sink.present(shared.id) {
            Ok(sequence) => {
                shared.drew.set(false);
                shared.presented.set(sequence);
            }
            // The sink's events lose the context between tasks.
            Err(error) => log::debug!("WebGL: no present of context {}: {error}", shared.id),
        }
    }

    fn fill(&self, canvas: &mut Canvas) {
        let shared = &self.shared;
        let Some(sequence) = shared.presented.take() else {
            return;
        };
        if shared.lost.get() {
            return;
        }
        let Ok(mut sink) = self.page.sink.try_borrow_mut() else {
            return;
        };
        if let Err(error) = sink.wait_presented(shared.id, sequence) {
            log::debug!("WebGL: no frame of context {}: {error}", shared.id);
            return;
        }
        let (width, height) = shared.size.get();
        if (canvas.width(), canvas.height()) != (width, height) {
            canvas.set_size(width, height);
        }
        let Some(pixels) = canvas.frame_pixels() else {
            return;
        };
        if let Err(error) = sink.read_frame(shared.id, pixels) {
            log::debug!("WebGL: the frame of context {}: {error}", shared.id);
            pixels.fill(0);
            return;
        }
        premultiply_frame(pixels, self.premultiplied, self.opaque);
    }
}

/// Gives the canvas element `node` of `ctx` its bitmap from the engine, of
/// the drawing buffer's size, with the context's frames. Nothing if the
/// engine has no canvases (tests).
pub(crate) fn attach_canvas(rt: &mut Runtime, node: NodeId, ctx: &Context) -> VmResult<()> {
    let size = ctx.size();
    let Some(canvas) = engine_mut(rt)?.new_canvas(node, size, !ctx.attributes.alpha) else {
        return Ok(());
    };
    if let Ok(mut bitmap) = canvas.try_borrow_mut() {
        if (bitmap.width(), bitmap.height()) != size {
            bitmap.set_size(size.0, size.1);
        }
        bitmap.set_frame_source(Some(Rc::new(Frames::of(ctx))));
        bitmap.note_frame_change();
    }
    *ctx.shared.canvas.borrow_mut() = Rc::downgrade(&canvas);
    Ok(())
}

/// Makes `canvas` the bitmap that shows the frames of `ctx`, of the
/// drawing buffer's size: the bitmap of an `OffscreenCanvas` with a
/// placeholder canvas element, whose rendering update asks for a frame and
/// gives it to the element (ADR 0183 section 3).
pub(super) fn show_in(ctx: &Context, canvas: &Rc<RefCell<Canvas>>) {
    let size = ctx.size();
    if let Ok(mut bitmap) = canvas.try_borrow_mut() {
        bitmap.set_size(size.0, size.1);
        bitmap.set_frame_source(Some(Rc::new(Frames::of(ctx))));
        bitmap.note_frame_change();
    }
    *ctx.shared.canvas.borrow_mut() = Rc::downgrade(canvas);
}

/// The drawing buffer got a new size: so does the canvas bitmap.
pub(crate) fn canvas_resized(shared: &ContextShared) {
    let (width, height) = shared.size.get();
    if let Some(canvas) = shared.canvas.borrow().upgrade()
        && let Ok(mut bitmap) = canvas.try_borrow_mut()
    {
        bitmap.set_size(width, height);
    }
}

/// The pixels of the drawing buffer of the WebGL canvas `node` now (a sync
/// read; premultiplied, top row first) and the canvas bitmap that shows
/// them, for `drawImage` and `toDataURL` (ADR 0060 section 4, "Reads of
/// the canvas"). `None` if the canvas has no WebGL context; no pixels for a
/// lost context or a failed read (transparent).
pub(crate) fn canvas_image(rt: &mut Runtime, node: NodeId) -> VmResult<Option<CanvasImage>> {
    let Some(object) = side_object(rt, node, Slot::WebGl)? else {
        return Ok(None);
    };
    let Some((_, swb_js::HostData::Generic(handle))) = rt.host_object(object.into()) else {
        return Ok(None);
    };
    let Ok(data) = rt.heap_mut().generic_mut::<super::ContextData>(handle) else {
        return Ok(None);
    };
    Ok(Some(image_of(&mut data.ctx)))
}

/// The pixels of the drawing buffer of `ctx` now; no pixels for a lost
/// context or a failed read.
pub(super) fn image_of(ctx: &mut Context) -> CanvasImage {
    let canvas = ctx.shared.canvas.borrow().upgrade();
    let (pixels, straight) = if ctx.live() {
        read_drawing_buffer(ctx)
    } else {
        (None, None)
    };
    CanvasImage {
        pixels,
        straight,
        canvas,
    }
}

/// What [`canvas_image`] gives.
pub(crate) struct CanvasImage {
    /// The drawing buffer's pixels.
    pub(crate) pixels: Option<Arc<Pixmap>>,
    /// The straight pixels of a drawing buffer with alpha and
    /// `premultipliedAlpha: false`, as the page drew them: a texture
    /// upload takes these, because the premultiplied form loses the
    /// colors of a low alpha (Chromium, measured: the Khronos page
    /// `premultiplyalpha-test`).
    pub(crate) straight: Option<Arc<Vec<u8>>>,
    /// The canvas bitmap of a canvas element (for its document's
    /// budgets).
    pub(crate) canvas: Option<Rc<RefCell<Canvas>>>,
}

/// The premultiplied and, for a context with straight colors, the straight
/// pixels of a drawing buffer.
type Read = (Option<Arc<Pixmap>>, Option<Arc<Vec<u8>>>);

/// Reads the drawing buffer of `ctx` (the records of the task first).
fn read_drawing_buffer(ctx: &mut Context) -> Read {
    let (width, height) = ctx.size();
    let Some(mut bytes) = drawing_buffer_bytes(ctx) else {
        return (None, None);
    };
    let straight = (ctx.attributes.alpha && !ctx.attributes.premultiplied_alpha)
        .then(|| Arc::new(bytes.clone()));
    premultiply_frame(
        &mut bytes,
        ctx.attributes.premultiplied_alpha,
        !ctx.attributes.alpha,
    );
    let pixels = pixmap_from_rgba(width, height, bytes).map(Arc::new);
    (pixels, straight)
}

/// The bytes of the drawing buffer of `ctx` as the GPU process has them
/// (RGBA, top row first).
fn drawing_buffer_bytes(ctx: &mut Context) -> Option<Vec<u8>> {
    let (width, height) = ctx.size();
    let len = u64::from(width) * u64::from(height) * 4;
    if len > swb_gpu_ipc::AREA_MAX {
        if ctx.warned.insert("large canvas read") {
            log::warn!(
                "WebGL: a read of a canvas of {width} x {height} (more than the read area of 64 MiB): transparent"
            );
        }
        return None;
    }
    if !ctx.page.apply_resize(&ctx.shared) {
        return None;
    }
    let read = match ctx.page.sink.try_borrow_mut() {
        Ok(mut sink) => sink.read_drawing_buffer(ctx.shared.id, len),
        Err(_) => return None,
    };
    match read {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            log::debug!("WebGL: no read of the canvas: {error}");
            None
        }
    }
}
