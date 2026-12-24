//! `OffscreenCanvas` (HTML "the `OffscreenCanvas` interface",
//! <https://html.spec.whatwg.org/multipage/canvas.html#the-offscreencanvas-interface>):
//! a canvas without an element, with a `2d` context or, with the feature
//! `webgl`, a WebGL context (ADR 0183 section 2). It is in windows and in
//! workers. It is an `EventTarget`; its only events are those of a WebGL
//! context (`webglcontextlost`, `webglcontextrestored`,
//! `webglcontextcreationerror`).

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
    /// The context is a WebGL context: the canvas has no bitmap then (its
    /// pixels are the drawing buffer of the context).
    webgl: bool,
}

/// What an `OffscreenCanvas` gives as an image source.
pub(crate) enum OffscreenPixels {
    /// The bitmap of the canvas.
    Canvas(Rc<RefCell<Canvas>>),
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
    /// so that a loop that makes canvases collects them.
    pub(crate) fn heap_size(&self) -> usize {
        let bytes = self.size.0.saturating_mul(self.size.1).saturating_mul(4);
        let bytes = bytes.min(swb_canvas::DOCUMENT_BYTES);
        size_of::<OffscreenData>() + usize::try_from(bytes / 16).unwrap_or(0)
    }

    /// The WebGL context of the canvas.
    #[cfg(feature = "webgl")]
    fn gl_context(&self) -> Option<Gc<Object>> {
        self.context.filter(|_| self.webgl)
    }

    /// What the canvas gives as an image source.
    fn pixels(&self) -> OffscreenPixels {
        #[cfg(feature = "webgl")]
        if let Some(context) = self.gl_context() {
            return OffscreenPixels::WebGl(context, (clamp(self.size.0), clamp(self.size.1)));
        }
        OffscreenPixels::Canvas(Rc::clone(&self.canvas))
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

/// The pixels of the `OffscreenCanvas` `this` as a texture source of WebGL,
/// and whether the canvas has a context.
#[cfg(feature = "webgl")]
pub(crate) fn texture_pixels(rt: &Runtime, this: Platform) -> b::Result<(OffscreenPixels, bool)> {
    let data = data_of(rt, this)?;
    Ok((data.pixels(), data.context.is_some()))
}

/// The size of the `OffscreenCanvas` object `canvas` (`width` and `height`
/// within 32 bits), for the drawing buffer of its WebGL context.
#[cfg(feature = "webgl")]
pub(crate) fn canvas_size(rt: &Runtime, canvas: Gc<Object>) -> Option<(u32, u32)> {
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(Value::Object(canvas))? else {
        return None;
    };
    let data = rt.heap().generic::<TargetData>(handle).ok()?;
    let size = data.offscreen.as_ref()?.size;
    Some((clamp(size.0), clamp(size.1)))
}

/// Sets `width` or `height`: the bitmap and the context state reset. With
/// a WebGL context the drawing buffer gets the size (WebGL 1 §2.2).
fn resize(
    rt: &mut Runtime,
    this: Platform,
    width: Option<u64>,
    height: Option<u64>,
) -> b::Result<()> {
    let data = data_of(rt, this)?;
    let canvas = Rc::clone(&data.canvas);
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
    #[cfg(feature = "webgl")]
    if let Some(context) = gl {
        crate::webgl::offscreen_resized(rt, context, (clamp(size.0), clamp(size.1)));
        return Ok(());
    }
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
            webgl: false,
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
        match context_id.as_str() {
            "2d" => {}
            "webgl" | "webgl2" => {
                #[cfg(feature = "webgl")]
                return gl_context(cx, this, options, &context_id);
                // A build without WebGL: a context that swb does not have.
                #[cfg(not(feature = "webgl"))]
                return Ok(None);
            }
            // The other values of `OffscreenRenderingContextId`: contexts
            // that swb does not have.
            "bitmaprenderer" | "webgpu" => return Ok(None),
            // HTML's `getContext` takes the enumeration: another string is
            // a `TypeError` (Chromium, measured, also for
            // `experimental-webgl`).
            _ => {
                return Err(Exception::type_error(format!(
                    "Failed to execute 'getContext' on 'OffscreenCanvas': The provided value '{context_id}' is not a valid enum value of type OffscreenRenderingContextId."
                )));
            }
        }
        let data = data_of(cx.rt, this)?;
        if let Some(context) = data.context {
            return Ok((!data.webgl).then_some(context));
        }
        let (canvas, budget) = (Rc::clone(&data.canvas), data.budget.clone());
        let settings = read_settings(cx, options)?;
        // A getter of the settings may have made a context.
        let data = data_of(cx.rt, this)?;
        if let Some(context) = data.context {
            return Ok((!data.webgl).then_some(context));
        }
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
        #[cfg(feature = "webgl")]
        if let Some(context) = data.gl_context() {
            // A lost context has no drawing buffer to give (Chromium,
            // measured: `InvalidStateError`).
            let pixels = crate::webgl::take_offscreen_image(cx.rt, context).ok_or_else(failed)?;
            let realm = cx.realm();
            return crate::canvas_bitmap::new_bitmap(cx.rt, realm, pixels, true)?
                .ok_or_else(failed);
        }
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
        let data = data_of(cx.rt, this)?;
        let canvas = Rc::clone(&data.canvas);
        let realm = cx.realm();
        #[cfg(feature = "webgl")]
        if let Some(context) = data.gl_context() {
            let size = (clamp(data.size.0), clamp(data.size.1));
            let blob = gl_blob(cx, context, size, &canvas, &options)?;
            return b::convert::promise(cx.rt, realm, Value::Object(blob));
        }
        let blob = crate::canvas_blob::offscreen_blob(cx.rt, realm, &canvas, &options)?;
        b::convert::promise(cx.rt, realm, Value::Object(blob))
    }
}

/// `getContext("webgl" | "webgl2")`: the context of `version` (HTML's
/// table of `getContext`: the same object for the same kind of context,
/// `null` when the canvas has another kind).
#[cfg(feature = "webgl")]
fn gl_context(
    cx: &mut Cx<'_>,
    this: Platform,
    options: Value,
    id: &str,
) -> b::Result<Option<Gc<Object>>> {
    let version = match id {
        "webgl" => crate::webgl::Version::WebGl1,
        _ => crate::webgl::Version::WebGl2,
    };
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
    // The pixels are the drawing buffer now: the bitmap leaves the budget.
    if let Ok(mut canvas) = data.canvas.try_borrow_mut() {
        canvas.set_size(0, 0);
    }
    Ok(Some(context))
}

/// The blob of `convertToBlob()` of a canvas of `size` with the WebGL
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
            "The size of the OffscreenCanvas is zero.",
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
    crate::canvas_blob::drawing_blob(cx.rt, realm, pixels, canvas, options)
}
