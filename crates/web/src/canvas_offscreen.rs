//! `OffscreenCanvas` (HTML "the `OffscreenCanvas` interface",
//! <https://html.spec.whatwg.org/multipage/canvas.html#the-offscreencanvas-interface>):
//! a canvas without an element, with a `2d` context. It is in windows and in
//! workers. It is an `EventTarget` that gets no events (ADR 0167).

use std::cell::RefCell;
use std::rc::Rc;

use swb_canvas::{Canvas, DocumentCanvasState};
use swb_js::{Gc, Object, Runtime, Tracer, Value};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::canvas_2d::{new_context, read_settings};
use crate::canvas_source;
use crate::events::TargetData;
use crate::generated as g;
use crate::generated::types::ImageEncodeOptions;
use crate::state::{WebState, engine_mut};

/// The state of an `OffscreenCanvas` object, in its [`TargetData`].
#[derive(Debug)]
pub(crate) struct OffscreenData {
    canvas: Rc<RefCell<Canvas>>,
    budget: DocumentCanvasState,
    /// What `width` and `height` return (the canvas has no bitmap past its
    /// limits).
    size: (u64, u64),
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
        let bytes = self.size.0.saturating_mul(self.size.1).saturating_mul(4);
        let bytes = bytes.min(swb_canvas::DOCUMENT_BYTES);
        size_of::<OffscreenData>() + usize::try_from(bytes / 16).unwrap_or(0)
    }
}

fn clamp(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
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

/// The canvas of a value that is an `OffscreenCanvas`.
pub(crate) fn canvas_of(rt: &Runtime, value: Value) -> Option<Rc<RefCell<Canvas>>> {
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
        .map(|data| Rc::clone(&data.canvas))
}

/// The canvas of the `OffscreenCanvas` `this` as a texture source of WebGL,
/// and whether it has a context.
#[cfg(feature = "webgl")]
pub(crate) fn texture_canvas(
    rt: &Runtime,
    this: Platform,
) -> b::Result<(Rc<RefCell<Canvas>>, bool)> {
    let data = data_of(rt, this)?;
    Ok((Rc::clone(&data.canvas), data.context.is_some()))
}

/// Sets `width` or `height`: the bitmap and the context state reset.
fn resize(
    rt: &mut Runtime,
    this: Platform,
    width: Option<u64>,
    height: Option<u64>,
) -> b::Result<()> {
    let canvas = Rc::clone(&data_of(rt, this)?.canvas);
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
    let set = || {
        let mut canvas = canvas
            .try_borrow_mut()
            .map_err(|_| Exception::type_error("the canvas is in use"))?;
        canvas.set_size(clamp(size.0), clamp(size.1));
        Ok::<_, Exception>(canvas.lacks_bitmap())
    };
    if set()? && canvas_source::collect_for_canvases(rt) {
        set()?;
    }
    Ok(())
}

impl g::offscreen_canvas::OffscreenCanvasImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, width: u64, height: u64) -> b::Result<Gc<Object>> {
        let Some(budget) = engine_mut(cx.rt)?.canvas_budget() else {
            return Err(Exception::dom(
                "NotSupportedError",
                "OffscreenCanvas is not available here.",
            ));
        };
        let size = (clamp(width), clamp(height));
        let canvas = canvas_source::new_canvas(cx.rt, &budget, size, false);
        let mut target = TargetData::default();
        target.offscreen = Some(Box::new(OffscreenData {
            canvas: Rc::new(RefCell::new(canvas)),
            budget,
            size: (width, height),
            context: None,
        }));
        let data = cx.rt.alloc_host_data(target)?;
        let realm = cx.realm();
        Ok(cx.rt.new_host_object(realm, g::OFFSCREEN_CANVAS, data)?)
    }

    fn width(cx: &mut Cx<'_>, this: Platform) -> b::Result<u64> {
        Ok(data_of(cx.rt, this)?.size.0)
    }

    fn set_width(cx: &mut Cx<'_>, this: Platform, value: u64) -> b::Result<()> {
        resize(cx.rt, this, Some(value), None)
    }

    fn height(cx: &mut Cx<'_>, this: Platform) -> b::Result<u64> {
        Ok(data_of(cx.rt, this)?.size.1)
    }

    fn set_height(cx: &mut Cx<'_>, this: Platform, value: u64) -> b::Result<()> {
        resize(cx.rt, this, None, Some(value))
    }

    fn get_context(
        cx: &mut Cx<'_>,
        this: Platform,
        context_id: String,
        options: Value,
    ) -> b::Result<Option<Gc<Object>>> {
        if context_id != "2d" {
            return Ok(None);
        }
        let data = data_of(cx.rt, this)?;
        if let Some(context) = data.context {
            return Ok(Some(context));
        }
        let (canvas, budget) = (Rc::clone(&data.canvas), data.budget.clone());
        let settings = read_settings(cx, options)?;
        if !settings.alpha {
            let mut canvas = canvas
                .try_borrow_mut()
                .map_err(|_| Exception::type_error("the canvas is in use"))?;
            let (w, h) = (canvas.width(), canvas.height());
            // The old bitmap leaves the budget before the new one enters it.
            canvas.set_size(0, 0);
            *canvas = canvas_source::new_canvas(cx.rt, &budget, (w, h), true);
        }
        let context = new_context(cx, canvas, settings, None, Some(this.object))?;
        data_of_mut(cx.rt, this)?.context = Some(context);
        Ok(Some(context))
    }

    fn transfer_to_image_bitmap(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let data = data_of(cx.rt, this)?;
        if data.context.is_none() {
            return Err(Exception::dom(
                "InvalidStateError",
                "Cannot transfer an ImageBitmap from an OffscreenCanvas with no context",
            ));
        }
        let canvas = Rc::clone(&data.canvas);
        let failed = || Exception::dom("InvalidStateError", "ImageBitmap construction failed");
        let (pixels, clean) = {
            let mut canvas = canvas
                .try_borrow_mut()
                .map_err(|_| Exception::type_error("the canvas is in use"))?;
            let clean = canvas.origin_clean();
            (canvas.take_bitmap().ok_or_else(failed)?, clean)
        };
        let realm = cx.realm();
        crate::canvas_bitmap::new_bitmap(cx.rt, realm, pixels, clean)?.ok_or_else(failed)
    }

    fn convert_to_blob(
        cx: &mut Cx<'_>,
        this: Platform,
        options: ImageEncodeOptions,
    ) -> b::Result<Gc<Object>> {
        let canvas = Rc::clone(&data_of(cx.rt, this)?.canvas);
        let realm = cx.realm();
        let blob = crate::canvas_blob::offscreen_blob(cx.rt, realm, &canvas, &options)?;
        b::convert::promise(cx.rt, realm, Value::Object(blob))
    }
}
