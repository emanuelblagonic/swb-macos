//! `OffscreenCanvas` (HTML "the `OffscreenCanvas` interface",
//! <https://html.spec.whatwg.org/multipage/canvas.html#the-offscreencanvas-interface>;
//! ADR 0071 section 8): a canvas without an element, with a `2d` context. It
//! is in windows and in dedicated workers, and an `EventTarget` (its handlers
//! `oncontextlost` and `oncontextrestored` get no event: a 2D context of swb is
//! never lost).
//!
//! The bitmap counts in the canvas budget of the document or the worker, as the
//! bitmap of a canvas element does, and the script heap sees a share of it, so
//! that a loop that makes canvases collects them. Sizes are `unsigned long`;
//! a size past the limits of a bitmap ([`swb_canvas::bitmap_size_allowed`]) has
//! no bitmap: its context draws nothing and reads transparent black.
//!
//! Departures: `getContext` answers `null` for `webgl`, `webgl2`,
//! `bitmaprenderer` and `webgpu` (swb has no such context on an
//! `OffscreenCanvas`); there is no `transferControlToOffscreen`, and no
//! transfer of an `OffscreenCanvas` in a message.

use std::cell::RefCell;
use std::rc::Rc;

use swb_canvas::{Canvas, DocumentCanvasState};
use swb_js::{Gc, Object, Runtime, Tracer, Value};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::canvas_2d::{new_context, read_settings};
use crate::canvas_source::{self, PIXELS_HEAP_DIVISOR};
use crate::events::TargetData;
use crate::generated as g;
use crate::generated::types::{ImageEncodeOptions, OffscreenRenderingContextType};
use crate::state::{WebState, engine_mut};

/// The state of an `OffscreenCanvas` object, in its [`TargetData`].
#[derive(Debug)]
pub(crate) struct OffscreenData {
    canvas: Rc<RefCell<Canvas>>,
    budget: DocumentCanvasState,
    context: Option<Gc<Object>>,
}

impl OffscreenData {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(context) = self.context {
            tracer.object(context);
        }
    }

    /// The bitmap counts in the canvas budget; the heap sees a part of it,
    /// so that a loop that makes canvases collects them.
    pub(crate) fn heap_size(&self) -> usize {
        let bytes = self.canvas.try_borrow().map_or(0, |canvas| {
            if swb_canvas::bitmap_size_allowed(canvas.width(), canvas.height()) {
                u64::from(canvas.width()) * u64::from(canvas.height()) * 4
            } else {
                0
            }
        });
        size_of::<OffscreenData>()
            + usize::try_from(bytes / PIXELS_HEAP_DIVISOR as u64).unwrap_or(usize::MAX)
    }
}

/// The `NotSupportedError` of a host without canvases.
fn unavailable() -> Exception {
    Exception::dom(
        "NotSupportedError",
        "OffscreenCanvas is not available here.",
    )
}

/// A new `OffscreenCanvas` of `size` in `realm`.
fn new_object(rt: &mut Runtime, realm: u32, size: (u32, u32)) -> b::Result<Gc<Object>> {
    let Some(budget) = engine_mut(rt)?.canvas_budget() else {
        return Err(unavailable());
    };
    let canvas = Rc::new(RefCell::new(canvas_source::new_canvas(
        rt, &budget, size, false,
    )));
    let mut target = TargetData::default();
    target.offscreen = Some(Box::new(OffscreenData {
        canvas,
        budget,
        context: None,
    }));
    let data = rt.alloc_host_data(target)?;
    Ok(rt.new_host_object(realm, g::OFFSCREEN_CANVAS, data)?)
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

/// The canvas of a value that is an `OffscreenCanvas`, and whether it has a context; `None` for
/// another value.
pub(crate) fn canvas_of(rt: &Runtime, value: Value) -> Option<(Rc<RefCell<Canvas>>, bool)> {
    if !rt.implements(value, g::OFFSCREEN_CANVAS) {
        return None;
    }
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(value)? else {
        return None;
    };
    let data = rt
        .heap()
        .generic::<TargetData>(handle)
        .ok()?
        .offscreen
        .as_ref()?;
    Some((Rc::clone(&data.canvas), data.context.is_some()))
}

/// The size of `canvas`.
fn size_of_canvas(canvas: &Rc<RefCell<Canvas>>) -> b::Result<(u32, u32)> {
    let canvas = canvas
        .try_borrow()
        .map_err(|_| Exception::type_error("the canvas is in use"))?;
    Ok((canvas.width(), canvas.height()))
}

/// Sets `width` or `height`: the bitmap and the context state reset.
fn resize(
    rt: &mut Runtime,
    this: Platform,
    width: Option<u32>,
    height: Option<u32>,
) -> b::Result<()> {
    let canvas = Rc::clone(&data_of(rt, this)?.canvas);
    let (w, h) = size_of_canvas(&canvas)?;
    let (w, h) = (width.unwrap_or(w), height.unwrap_or(h));
    let swb_js::HostData::Generic(handle) = this.data else {
        return Err(b::glue::illegal_invocation());
    };
    // The estimate of the heap follows the size, so that a loop that resizes new canvases
    // collects them.
    rt.heap_mut()
        .generic_resized::<TargetData, _>(handle, |target| {
            if let Some(data) = target.offscreen.as_deref() {
                let mut canvas = data
                    .canvas
                    .try_borrow_mut()
                    .map_err(|_| Exception::type_error("the canvas is in use"))?;
                canvas.set_size(w, h);
            }
            Ok::<(), Exception>(())
        })
        .map_err(|_| b::glue::illegal_invocation())??;
    let lacks = canvas
        .try_borrow()
        .map_err(|_| Exception::type_error("the canvas is in use"))?
        .lacks_bitmap();
    if lacks && canvas_source::collect_for_canvases(rt) {
        canvas
            .try_borrow_mut()
            .map_err(|_| Exception::type_error("the canvas is in use"))?
            .set_size(w, h);
    }
    Ok(())
}

impl g::offscreen_canvas::OffscreenCanvasImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, width: u32, height: u32) -> b::Result<Gc<Object>> {
        let realm = cx.realm();
        new_object(cx.rt, realm, (width, height))
    }

    fn width(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Ok(size_of_canvas(&data_of(cx.rt, this)?.canvas)?.0)
    }

    fn set_width(cx: &mut Cx<'_>, this: Platform, value: u32) -> b::Result<()> {
        resize(cx.rt, this, Some(value), None)
    }

    fn height(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Ok(size_of_canvas(&data_of(cx.rt, this)?.canvas)?.1)
    }

    fn set_height(cx: &mut Cx<'_>, this: Platform, value: u32) -> b::Result<()> {
        resize(cx.rt, this, None, Some(value))
    }

    /// `getContext(contextType, options)`: the `2d` context (the same object at each call), and
    /// `null` for another type (swb has no other context on an `OffscreenCanvas`, and a canvas
    /// has one kind of context).
    fn get_context(
        cx: &mut Cx<'_>,
        this: Platform,
        context_type: OffscreenRenderingContextType,
        options: Value,
    ) -> b::Result<Option<Gc<Object>>> {
        if context_type != OffscreenRenderingContextType::V2d {
            log::debug!("OffscreenCanvas.getContext: swb has no such context; null");
            return Ok(None);
        }
        let data = data_of(cx.rt, this)?;
        if let Some(context) = data.context {
            return Ok(Some(context));
        }
        let (canvas, budget) = (Rc::clone(&data.canvas), data.budget.clone());
        let settings = read_settings(cx, options)?;
        // A getter of the settings may have made a context.
        if let Some(context) = data_of(cx.rt, this)?.context {
            return Ok(Some(context));
        }
        if !settings.alpha {
            let (w, h) = size_of_canvas(&canvas)?;
            let mut canvas = canvas
                .try_borrow_mut()
                .map_err(|_| Exception::type_error("the canvas is in use"))?;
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
        if data.context.is_none() {
            return Err(Exception::dom(
                "InvalidStateError",
                "Cannot transfer an ImageBitmap from an OffscreenCanvas with no context",
            ));
        }
        let (canvas, budget) = (Rc::clone(&data.canvas), data.budget.clone());
        let failed = || Exception::dom("UnknownError", "ImageBitmap construction failed");
        let (w, h) = size_of_canvas(&canvas)?;
        if !swb_canvas::bitmap_size_allowed(w, h) {
            return Err(failed());
        }
        // The bitmap's bytes are charged before the canvas gets a new one.
        let bytes = u64::from(w) * u64::from(h) * 4;
        let charge = canvas_source::charge(cx.rt, &budget, bytes).ok_or_else(failed)?;
        let (pixels, clean) = {
            let mut canvas = canvas
                .try_borrow_mut()
                .map_err(|_| Exception::type_error("the canvas is in use"))?;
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
        let (canvas, has_context) = (Rc::clone(&data.canvas), data.context.is_some());
        let realm = cx.realm();
        crate::canvas_blob::convert_to_blob(cx.rt, realm, &canvas, has_context, &options)
    }
}
