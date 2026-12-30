//! `OffscreenCanvas` (HTML "the `OffscreenCanvas` interface",
//! <https://html.spec.whatwg.org/multipage/canvas.html#the-offscreencanvas-interface>):
//! a canvas without an element, with a `2d` context or, with the feature
//! `webgl`, a WebGL context (ADR 0183 section 2). It is in windows and in
//! workers. It is an `EventTarget`; its only events are those of a WebGL
//! context (`webglcontextlost`, `webglcontextrestored`,
//! `webglcontextcreationerror`): a 2D context of swb is never lost.
//!
//! The bitmap counts in the canvas budget of the document or the worker, as the
//! bitmap of a canvas element does, and the script heap sees a share of it, so
//! that a loop that makes canvases collects them (ADR 0071 section 8). Sizes are
//! `unsigned long`; a size past the limits of a bitmap
//! ([`swb_canvas::bitmap_size_allowed`]) has no bitmap: its context draws
//! nothing and reads transparent black.
//!
//! **A placeholder canvas element** (ADR 0183 section 3).
//! `HTMLCanvasElement.transferControlToOffscreen()` gives an
//! `OffscreenCanvas` whose pixels the element shows. The two share a
//! `swb_canvas::PlaceholderFrames`. At the rendering update of its window or
//! worker, a canvas that changed gives its bitmap to the link
//! ([`push_frames`]); the canvas of the element takes the newest frame when
//! the page paints or reads it ([`element_canvas`]).
//!
//! **Transfer.** An `OffscreenCanvas` without a context is a transferable
//! object (`structured.rs`): the record carries its size and its link, and
//! the source is detached. A detached canvas has a size of 0 and gives no
//! context and no pixels.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use swb_canvas::{Canvas, DocumentCanvasState, PlaceholderFrames, PlaceholderSource};
use swb_dom::{Document, LocalName, NodeId, QualName, ns};
use swb_js::{Gc, Object, Runtime, Tracer, Value};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::canvas_2d::{new_context, read_settings};
use crate::canvas_source::{self, PIXELS_HEAP_DIVISOR};
use crate::events::TargetData;
use crate::generated as g;
use crate::generated::types::{ImageEncodeOptions, OffscreenRenderingContextType};
use crate::state::{Slot, WebState, engine_mut, side_object, state, state_mut};

/// An `OffscreenCanvas` with a placeholder canvas element: what the
/// rendering update needs of it.
#[derive(Debug)]
pub(crate) struct Linked {
    frames: Arc<PlaceholderFrames>,
    /// The bitmap of the canvas.
    canvas: Rc<RefCell<Canvas>>,
    /// The canvas was transferred: another object has the link now.
    moved: Cell<bool>,
}

impl Linked {
    /// True if the bitmap changed since the last frame.
    fn changed(&self) -> bool {
        !self.moved.get() && self.canvas.try_borrow().is_ok_and(|c| c.changed())
    }

    /// Gives the placeholder the bitmap, if it changed since the last
    /// frame.
    fn push(&self) {
        if self.moved.get() {
            return;
        }
        let Ok(mut canvas) = self.canvas.try_borrow_mut() else {
            return;
        };
        // The frame of a WebGL context comes into the bitmap first.
        canvas.request_frame();
        canvas.fill_frame();
        if canvas.take_changed() {
            let size = (canvas.width(), canvas.height());
            self.frames
                .push(canvas.snapshot(), size, canvas.origin_clean());
        }
    }
}

/// A canvas element that transferred its control.
#[derive(Debug)]
struct Placeholder {
    /// The frames that the element shows.
    canvas: Rc<RefCell<Canvas>>,
    /// The frame source of `canvas`.
    source: Rc<PlaceholderSource>,
    /// The number of the frame whose size the `width` and `height` content
    /// attributes got last.
    synced: u64,
}

/// The placeholder canvases of a document: the two ends that the document
/// has.
#[derive(Debug, Default)]
pub(crate) struct Placeholders {
    /// The canvas elements that transferred their control.
    elements: HashMap<NodeId, Placeholder>,
    /// The `OffscreenCanvas` objects with a placeholder that were made or
    /// received here. An entry goes at the rendering update after its
    /// object went, so that the last pixels of a canvas that no script
    /// holds any more reach the element.
    linked: Vec<Rc<Linked>>,
}

impl Placeholders {
    /// True if a canvas has pixels that its placeholder does not have yet.
    pub(crate) fn has_frames(&self) -> bool {
        self.linked.iter().any(|linked| linked.changed())
    }

    /// The elements that transferred their control.
    pub(crate) fn nodes(&self) -> impl Iterator<Item = NodeId> {
        self.elements.keys().copied()
    }

    /// The element `node`, which no script can reach any more, is no
    /// placeholder: its last frame goes, and its link takes no more.
    pub(crate) fn forget(&mut self, node: NodeId) {
        self.elements.remove(&node);
    }

    /// [`Placeholders::forget`] for the nodes that left the arena.
    pub(crate) fn drop_gone(&mut self, dom: &Document) {
        self.elements.retain(|node, _| dom.has(*node));
    }

    /// Each canvas gives its placeholder the bitmap, if it changed; the
    /// entries of the canvases that are gone or were transferred go.
    fn push_frames(&mut self) {
        self.linked.retain(|linked| {
            linked.push();
            !linked.moved.get() && Rc::strong_count(linked) > 1
        });
    }
}

/// The last step of a rendering update for the documents of the runtime
/// (HTML "update the rendering" and the event loop of a worker): each
/// `OffscreenCanvas` with a placeholder canvas element gives it its bitmap,
/// if it changed.
pub(crate) fn push_frames(rt: &mut Runtime) {
    let Ok(state) = state_mut(rt) else {
        return;
    };
    state.doc.placeholders.push_frames();
    for doc in state.docs_iter_mut() {
        doc.placeholders.push_frames();
    }
}

/// The canvas of the canvas element `node` with pixels to read: that of its
/// 2D context, or, after `transferControlToOffscreen()`, that of the
/// placeholder with the newest frame of its `OffscreenCanvas`.
pub(crate) fn element_canvas(
    rt: &mut Runtime,
    node: NodeId,
) -> swb_js::VmResult<Option<Rc<RefCell<Canvas>>>> {
    let placeholder = state(rt)?.doc.placeholders.elements.get(&node);
    if let Some(canvas) = placeholder.map(|p| Rc::clone(&p.canvas)) {
        let shows = canvas.try_borrow_mut().is_ok_and(|mut canvas| {
            canvas.fill_frame();
            canvas.snapshot().is_some()
        });
        // Without a frame, or with a frame without pixels, the element is
        // as a canvas without a context: transparent, of its own size.
        return Ok(shows.then_some(canvas));
    }
    Ok(side_object(rt, node, Slot::Canvas2d)?
        .and_then(|context| crate::canvas_2d::canvas_of_context(rt, context)))
}

/// A step of the rendering update of the current document: each placeholder
/// canvas element whose `OffscreenCanvas` gave a frame gets the size of the
/// frame in its `width` and `height` content attributes, if they say another
/// size (Chrome 159, measured, case `offscreen-transfer`: the attributes
/// follow at a frame, not at the assignment to the `OffscreenCanvas`). An
/// attribute that a script set in between stays until the next frame.
pub(crate) fn sync_placeholder_sizes(rt: &mut Runtime) -> b::Result<()> {
    let mut frames = Vec::new();
    for (&node, placeholder) in &mut state_mut(rt)?.doc.placeholders.elements {
        let Ok(mut canvas) = placeholder.canvas.try_borrow_mut() else {
            continue;
        };
        canvas.fill_frame();
        let shown = placeholder.source.shown();
        if shown != placeholder.synced {
            placeholder.synced = shown;
            frames.push((node, (canvas.width(), canvas.height())));
        }
    }
    for (node, size) in frames {
        let now = crate::state::dom(rt)?.element(node);
        let now = now.map_or((300, 150), swb_dom::canvas_size);
        if size == now {
            continue;
        }
        // Both, also the one that stays (a mutation observer sees it).
        for (name, value) in [("width", size.0), ("height", size.1)] {
            let name = QualName::new(None, ns!(), LocalName::from(name));
            crate::dom::set_attribute(rt, node, &name, &value.to_string())?;
        }
    }
    Ok(())
}

/// True if the canvas element `node` transferred its control.
pub(crate) fn is_placeholder(rt: &Runtime, node: NodeId) -> swb_js::VmResult<bool> {
    Ok(state(rt)?.doc.placeholders.elements.contains_key(&node))
}

/// `transferControlToOffscreen()` of the canvas element `node` of `size`
/// (HTML): a new `OffscreenCanvas` whose frames the element shows. The
/// caller checked that the element has no context and is no placeholder.
pub(crate) fn transfer_control(
    cx: &mut Cx<'_>,
    node: NodeId,
    size: (u32, u32),
) -> b::Result<Gc<Object>> {
    if let Some(budget) = engine_mut(cx.rt)?.canvas_budget()
        && budget.collection_due()
    {
        // The last frames of placeholder elements that the page dropped.
        canvas_source::collect_for_canvases(cx.rt, &budget);
    }
    let engine = engine_mut(cx.rt)?;
    // The element's canvas has a size and no bitmap until a frame comes: it
    // takes no memory of the canvas budget for pixels that nobody draws.
    let Some(canvas) = engine.new_canvas(node, (0, 0), false) else {
        return Err(unavailable());
    };
    let frames = engine.placeholder_frames();
    let source = Rc::new(PlaceholderSource::new(Arc::clone(&frames)));
    if let Ok(mut canvas) = canvas.try_borrow_mut() {
        canvas.show_frame(None, size, true);
        canvas.set_frame_source(Some(Rc::<PlaceholderSource>::clone(&source)));
    }
    let placeholder = Placeholder {
        canvas,
        source,
        synced: 0,
    };
    let placeholders = &mut state_mut(cx.rt)?.doc.placeholders;
    placeholders.elements.insert(node, placeholder);
    let realm = cx.realm();
    new_object(cx.rt, realm, size, Some(frames))
}

fn unavailable() -> Exception {
    Exception::dom(
        "NotSupportedError",
        "OffscreenCanvas is not available here.",
    )
}

/// A new `OffscreenCanvas` of `size` in `realm`, with the link to its
/// placeholder canvas element if it has one.
fn new_object(
    rt: &mut Runtime,
    realm: u32,
    size: (u32, u32),
    frames: Option<Arc<PlaceholderFrames>>,
) -> b::Result<Gc<Object>> {
    let Some(budget) = engine_mut(rt)?.canvas_budget() else {
        return Err(unavailable());
    };
    let canvas = Rc::new(RefCell::new(canvas_source::new_canvas(
        rt, &budget, size, false,
    )));
    let linked = frames.map(|frames| {
        Rc::new(Linked {
            frames,
            canvas: Rc::clone(&canvas),
            moved: Cell::new(false),
        })
    });
    if let Some(linked) = &linked {
        let placeholders = &mut state_mut(rt)?.doc.placeholders;
        placeholders.linked.push(Rc::clone(linked));
    }
    let mut target = TargetData::default();
    target.offscreen = Some(Box::new(OffscreenData {
        canvas,
        budget,
        size,
        context: None,
        webgl: false,
        linked,
        detached: false,
    }));
    let data = rt.alloc_host_data(target)?;
    Ok(rt.new_host_object(realm, g::OFFSCREEN_CANVAS, data)?)
}

/// What a message needs of an `OffscreenCanvas` (HTML, its transfer steps).
pub(crate) enum TransferState {
    /// It was transferred before.
    Detached,
    /// It has a context: it cannot move.
    HasContext,
    /// It can move.
    Free(Moving),
}

/// An `OffscreenCanvas` on its way to another realm: its size and the link
/// to its placeholder canvas element.
#[derive(Clone, Debug)]
pub(crate) struct Moving {
    size: (u32, u32),
    frames: Option<Arc<PlaceholderFrames>>,
}

impl Moving {
    /// True for the same canvas.
    pub(crate) fn same(&self, other: &Moving) -> bool {
        self.size == other.size
            && match (&self.frames, &other.frames) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// The transfer state of a value that is an `OffscreenCanvas`; `None` for
/// another value.
pub(crate) fn transfer_state(rt: &Runtime, value: Value) -> Option<TransferState> {
    if !rt.implements(value, g::OFFSCREEN_CANVAS) {
        return None;
    }
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(value)? else {
        return None;
    };
    let data = rt.heap().generic::<TargetData>(handle).ok()?;
    let data = data.offscreen.as_ref()?;
    Some(if data.detached {
        TransferState::Detached
    } else if data.context.is_some() {
        TransferState::HasContext
    } else {
        TransferState::Free(Moving {
            size: data.size,
            frames: data.linked.as_ref().map(|l| Arc::clone(&l.frames)),
        })
    })
}

/// Detaches the `OffscreenCanvas` object `canvas` after its transfer: no
/// size, no bitmap, no placeholder. Nothing for another object.
pub(crate) fn detach(rt: &mut Runtime, canvas: Gc<Object>) {
    let Some((_, swb_js::HostData::Generic(handle))) = rt.host_object(canvas.into()) else {
        return;
    };
    let resized = rt
        .heap_mut()
        .generic_resized::<TargetData, _>(handle, |target| {
            if let Some(data) = target.offscreen.as_deref_mut() {
                data.detached = true;
                data.size = (0, 0);
                if let Some(linked) = data.linked.take() {
                    linked.moved.set(true);
                }
                if let Ok(mut canvas) = data.canvas.try_borrow_mut() {
                    canvas.set_size(0, 0);
                }
            }
        });
    if resized.is_err() {
        log::debug!("an OffscreenCanvas without its data was transferred");
    }
}

/// The `OffscreenCanvas` of `moving` in `realm`: the other end of a
/// transfer.
pub(crate) fn new_moved(rt: &mut Runtime, realm: u32, moving: &Moving) -> b::Result<Gc<Object>> {
    new_object(rt, realm, moving.size, moving.frames.clone())
}

/// The state of an `OffscreenCanvas` object, in its [`TargetData`].
#[derive(Debug)]
pub(crate) struct OffscreenData {
    canvas: Rc<RefCell<Canvas>>,
    budget: DocumentCanvasState,
    /// What `width` and `height` return (the canvas has no bitmap past its
    /// limits).
    size: (u32, u32),
    context: Option<Gc<Object>>,
    /// The context is a WebGL context: the canvas has no bitmap then (its
    /// pixels are the drawing buffer of the context).
    webgl: bool,
    /// The link to the placeholder canvas element
    /// (`transferControlToOffscreen`).
    linked: Option<Rc<Linked>>,
    /// HTML's `[[Detached]]`: the canvas was transferred.
    detached: bool,
}

/// What an `OffscreenCanvas` gives as an image source.
pub(crate) enum OffscreenPixels {
    /// Nothing: the canvas was transferred.
    Detached,
    /// The bitmap of the canvas, and whether the canvas has a context.
    Canvas(Rc<RefCell<Canvas>>, bool),
    /// The drawing buffer of the WebGL context (the context object), for a
    /// canvas of this size.
    #[cfg(feature = "webgl")]
    WebGl(Gc<Object>, (u32, u32)),
}

impl OffscreenData {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(context) = self.context {
            tracer.object(context);
        }
    }

    /// The bitmap counts in the canvas budget; the heap sees a part of it,
    /// so that a loop that makes canvases collects them. A detached canvas
    /// has no bitmap, whatever its size says.
    pub(crate) fn heap_size(&self) -> usize {
        let bytes = if !self.detached && swb_canvas::bitmap_size_allowed(self.size.0, self.size.1) {
            u64::from(self.size.0) * u64::from(self.size.1) * 4
        } else {
            0
        };
        size_of::<OffscreenData>()
            + usize::try_from(bytes / PIXELS_HEAP_DIVISOR as u64).unwrap_or(usize::MAX)
    }

    /// The WebGL context of the canvas.
    #[cfg(feature = "webgl")]
    fn gl_context(&self) -> Option<Gc<Object>> {
        self.context.filter(|_| self.webgl)
    }

    /// What the canvas gives as an image source.
    fn pixels(&self) -> OffscreenPixels {
        if self.detached {
            return OffscreenPixels::Detached;
        }
        #[cfg(feature = "webgl")]
        if let Some(context) = self.gl_context() {
            return OffscreenPixels::WebGl(context, self.size);
        }
        OffscreenPixels::Canvas(Rc::clone(&self.canvas), self.context.is_some())
    }
}

fn data_of(rt: &Runtime, this: Platform) -> b::Result<&OffscreenData> {
    b::glue::generic_data::<TargetData>(rt, this)?
        .offscreen
        .as_deref()
        .ok_or_else(b::glue::illegal_invocation)
}

fn data_of_mut(rt: &mut Runtime, this: Platform) -> b::Result<&mut OffscreenData> {
    b::glue::generic_data_mut::<TargetData>(rt, this)?
        .offscreen
        .as_deref_mut()
        .ok_or_else(b::glue::illegal_invocation)
}

/// The pixels of a value that is an `OffscreenCanvas`.
pub(crate) fn pixels_of(rt: &Runtime, value: Value) -> Option<OffscreenPixels> {
    if !rt.implements(value, g::OFFSCREEN_CANVAS) {
        return None;
    }
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(value)? else {
        return None;
    };
    rt.heap()
        .generic::<TargetData>(handle)
        .ok()?
        .offscreen
        .as_ref()
        .map(|data| data.pixels())
}

/// The pixels of the `OffscreenCanvas` `this` as a texture source of WebGL.
#[cfg(feature = "webgl")]
pub(crate) fn texture_pixels(rt: &Runtime, this: Platform) -> b::Result<OffscreenPixels> {
    Ok(data_of(rt, this)?.pixels())
}

/// The size of the `OffscreenCanvas` object `canvas`, for the drawing buffer
/// of its WebGL context.
#[cfg(feature = "webgl")]
pub(crate) fn canvas_size(rt: &Runtime, canvas: Gc<Object>) -> Option<(u32, u32)> {
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(Value::Object(canvas))? else {
        return None;
    };
    let data = rt.heap().generic::<TargetData>(handle).ok()?;
    Some(data.offscreen.as_ref()?.size)
}

/// Sets `width` or `height`: the bitmap and the context state reset. With
/// a WebGL context the drawing buffer gets the size (WebGL 1 §2.2).
fn resize(
    rt: &mut Runtime,
    this: Platform,
    width: Option<u32>,
    height: Option<u32>,
) -> b::Result<()> {
    let data = data_of(rt, this)?;
    let canvas = Rc::clone(&data.canvas);
    let budget = data.budget.clone();
    let detached = data.detached;
    #[cfg(feature = "webgl")]
    let gl = data.gl_context();
    let swb_js::HostData::Generic(handle) = this.data else {
        return Err(b::glue::illegal_invocation());
    };
    // The estimate of the heap follows the size, so that a loop that resizes
    // new canvases collects them.
    let size = rt
        .heap_mut()
        .generic_resized::<TargetData, _>(handle, |target| {
            target.offscreen.as_deref_mut().map(|data| {
                data.size = (width.unwrap_or(data.size.0), height.unwrap_or(data.size.1));
                data.size
            })
        })
        .ok()
        .flatten()
        .ok_or_else(b::glue::illegal_invocation)?;
    if detached {
        // Chromium, measured: a detached canvas takes the number and has
        // no bitmap.
        return Ok(());
    }
    #[cfg(feature = "webgl")]
    if let Some(context) = gl {
        crate::webgl::offscreen_resized(rt, context, size);
        return Ok(());
    }
    let set = || {
        let mut canvas = canvas_source::borrow_mut(&canvas)?;
        canvas.set_size(size.0, size.1);
        Ok::<_, Exception>(canvas.lacks_bitmap())
    };
    if set()? && canvas_source::collect_for_canvases(rt, &budget) {
        set()?;
    }
    Ok(())
}

impl g::offscreen_canvas::OffscreenCanvasImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, width: u32, height: u32) -> b::Result<Gc<Object>> {
        let realm = cx.realm();
        new_object(cx.rt, realm, (width, height), None)
    }

    fn width(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Ok(data_of(cx.rt, this)?.size.0)
    }

    fn set_width(cx: &mut Cx<'_>, this: Platform, value: u32) -> b::Result<()> {
        resize(cx.rt, this, Some(value), None)
    }

    fn height(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Ok(data_of(cx.rt, this)?.size.1)
    }

    fn set_height(cx: &mut Cx<'_>, this: Platform, value: u32) -> b::Result<()> {
        resize(cx.rt, this, None, Some(value))
    }

    /// `getContext(contextType, options)`: the context of the canvas (the same object at each
    /// call), and `null` for a type that swb does not have and for a canvas with another kind of
    /// context.
    fn get_context(
        cx: &mut Cx<'_>,
        this: Platform,
        context_type: OffscreenRenderingContextType,
        options: Value,
    ) -> b::Result<Option<Gc<Object>>> {
        if data_of(cx.rt, this)?.detached {
            return Err(detached_error("OffscreenCanvas object is detached"));
        }
        match context_type {
            OffscreenRenderingContextType::V2d => {}
            #[cfg(feature = "webgl")]
            OffscreenRenderingContextType::Webgl => {
                return gl_context(cx, this, options, crate::webgl::Version::WebGl1);
            }
            #[cfg(feature = "webgl")]
            OffscreenRenderingContextType::Webgl2 => {
                return gl_context(cx, this, options, crate::webgl::Version::WebGl2);
            }
            _ => {
                log::debug!("OffscreenCanvas.getContext: swb has no such context; null");
                return Ok(None);
            }
        }
        let data = data_of(cx.rt, this)?;
        if let Some(context) = data.context {
            return Ok((!data.webgl).then_some(context));
        }
        let (canvas, budget) = (Rc::clone(&data.canvas), data.budget.clone());
        let settings = read_settings(cx, options)?;
        // A getter of the settings may have made a context or transferred
        // the canvas.
        let data = data_of(cx.rt, this)?;
        if data.detached {
            return Err(detached_error("OffscreenCanvas object is detached"));
        }
        if let Some(context) = data.context {
            return Ok((!data.webgl).then_some(context));
        }
        if !settings.alpha {
            let mut canvas = canvas_source::borrow_mut(&canvas)?;
            let (w, h) = (canvas.width(), canvas.height());
            // The old bitmap leaves the budget before the new one enters it.
            canvas.set_size(0, 0);
            *canvas = canvas_source::new_canvas(cx.rt, &budget, (w, h), true);
        }
        let context = new_context(cx, canvas, settings, None, Some(this.object))?;
        data_of_mut(cx.rt, this)?.context = Some(context);
        Ok(Some(context))
    }

    /// `transferToImageBitmap()`: the bitmap now as an `ImageBitmap`, and a transparent canvas
    /// instead (Chromium 148, measured: the state of the context stays; a canvas without a
    /// bitmap is an `UnknownError`).
    fn transfer_to_image_bitmap(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let data = data_of(cx.rt, this)?;
        if data.detached {
            return Err(detached_error(
                "Cannot transfer an ImageBitmap from a detached OffscreenCanvas",
            ));
        }
        if data.context.is_none() {
            return Err(Exception::dom(
                "InvalidStateError",
                "Cannot transfer an ImageBitmap from an OffscreenCanvas with no context",
            ));
        }
        let (canvas, budget, (w, h)) = (Rc::clone(&data.canvas), data.budget.clone(), data.size);
        #[cfg(feature = "webgl")]
        if let Some(context) = data.gl_context() {
            // A lost context has no drawing buffer to give (Chromium,
            // measured: `InvalidStateError`).
            let failed = || Exception::dom("InvalidStateError", "ImageBitmap construction failed");
            let pixels = crate::webgl::take_offscreen_image(cx.rt, context).ok_or_else(failed)?;
            let realm = cx.realm();
            return crate::canvas_bitmap::new_bitmap(cx.rt, realm, pixels, true)?
                .ok_or_else(failed);
        }
        let failed = || Exception::dom("UnknownError", "ImageBitmap construction failed");
        if !swb_canvas::bitmap_size_allowed(w, h) {
            return Err(failed());
        }
        // The bitmap's bytes are charged before the canvas gets a new one.
        let bytes = u64::from(w) * u64::from(h) * 4;
        let charge = canvas_source::charge(cx.rt, &budget, bytes).ok_or_else(failed)?;
        let (pixels, clean) = {
            let mut canvas = canvas_source::borrow_mut(&canvas)?;
            let clean = canvas.origin_clean();
            (canvas.take_bitmap().ok_or_else(failed)?, clean)
        };
        drop(charge);
        let realm = cx.realm();
        crate::canvas_bitmap::new_bitmap(cx.rt, realm, pixels, clean)?.ok_or_else(failed)
    }

    fn convert_to_blob(
        cx: &mut Cx<'_>,
        this: Platform,
        options: ImageEncodeOptions,
    ) -> b::Result<Gc<Object>> {
        let data = data_of(cx.rt, this)?;
        if data.detached {
            return Err(detached_error("OffscreenCanvas object is detached."));
        }
        let (canvas, has_context) = (Rc::clone(&data.canvas), data.context.is_some());
        let realm = cx.realm();
        #[cfg(feature = "webgl")]
        if let Some(context) = data.gl_context() {
            let size = data.size;
            return gl_blob(cx, context, size, &canvas, &options);
        }
        crate::canvas_blob::convert_to_blob(cx.rt, realm, &canvas, has_context, &options)
    }
}

/// The `InvalidStateError` of a detached canvas, with Chrome's words.
fn detached_error(message: &'static str) -> Exception {
    Exception::dom("InvalidStateError", message)
}

/// `getContext("webgl" | "webgl2")`: the context of `version` (HTML's
/// table of `getContext`: the same object for the same kind of context,
/// `null` when the canvas has another kind).
#[cfg(feature = "webgl")]
fn gl_context(
    cx: &mut Cx<'_>,
    this: Platform,
    options: Value,
    version: crate::webgl::Version,
) -> b::Result<Option<Gc<Object>>> {
    let existing = |rt: &mut Runtime| -> b::Result<Option<Option<Gc<Object>>>> {
        let data = data_of(rt, this)?;
        let (context, webgl) = (data.context, data.webgl);
        Ok(context.map(|context| {
            let same = webgl && crate::webgl::offscreen_version(rt, context) == Some(version);
            same.then_some(context)
        }))
    };
    if let Some(answer) = existing(cx.rt)? {
        return Ok(answer);
    }
    let attributes = crate::webgl::read_attributes(cx, options)?;
    if data_of(cx.rt, this)?.detached {
        return Err(detached_error("OffscreenCanvas object is detached"));
    }
    // A getter of the options may have made a context.
    if let Some(answer) = existing(cx.rt)? {
        return Ok(answer);
    }
    let Some(context) = crate::webgl::offscreen_context(cx, this, attributes, version)? else {
        return Ok(None);
    };
    let data = data_of_mut(cx.rt, this)?;
    data.context = Some(context);
    data.webgl = true;
    let (canvas, linked) = (Rc::clone(&data.canvas), data.linked.is_some());
    if linked {
        // The bitmap holds the frames for the placeholder element.
        crate::webgl::show_offscreen_in(cx.rt, context, &canvas);
    } else if let Ok(mut canvas) = canvas.try_borrow_mut() {
        // The pixels are the drawing buffer now: the bitmap leaves the
        // budget.
        canvas.set_size(0, 0);
    }
    Ok(Some(context))
}

/// The promise of `convertToBlob()` of a canvas of `size` with the WebGL
/// context `context`: the file of the drawing buffer now. `canvas` gives
/// the budgets of the work.
#[cfg(feature = "webgl")]
fn gl_blob(
    cx: &mut Cx<'_>,
    context: Gc<Object>,
    size: (u32, u32),
    canvas: &Rc<RefCell<Canvas>>,
    options: &ImageEncodeOptions,
) -> b::Result<Gc<Object>> {
    if size.0 == 0 || size.1 == 0 {
        return Err(Exception::dom(
            "IndexSizeError",
            "The size of \"OffscreenCanvas\" is zero.",
        ));
    }
    // Chromium, measured: a lost context is a `NotReadableError`.
    let unreadable = || Exception::dom("NotReadableError", "Readback of the source image failed.");
    if crate::webgl::offscreen_lost(cx.rt, context) {
        return Err(unreadable());
    }
    let pixels = crate::webgl::offscreen_image(cx.rt, context)
        .and_then(|image| image.pixels)
        .ok_or_else(unreadable)?;
    let realm = cx.realm();
    crate::canvas_blob::drawing_to_blob(cx.rt, realm, pixels, canvas, options)
}
