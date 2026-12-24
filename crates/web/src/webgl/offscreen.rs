//! The WebGL context of an `OffscreenCanvas` (ADR 0183 section 2; HTML "the
//! `OffscreenCanvas` interface",
//! <https://html.spec.whatwg.org/multipage/canvas.html#the-offscreencanvas-interface>).
//!
//! It is the context of a canvas element without the element's parts. A
//! canvas without a placeholder element has no canvas bitmap of the engine
//! and no frames: nothing presents it,
//! so nothing clears its drawing buffer between tasks (Chromium 159,
//! measured, also with `preserveDrawingBuffer: false`). A canvas with a
//! placeholder (after `transferControlToOffscreen()`, ADR 0183 section 3)
//! is presented at each rendering update of its window or worker
//! ([`show_in`]), which clears the drawing buffer as the present of a
//! canvas element does. A read of the
//! canvas (`drawImage`, `createImageBitmap`, `convertToBlob`, a texture
//! upload) reads the drawing buffer as it is now, as a read of a canvas
//! element does (`present.rs`). `transferToImageBitmap` reads it and gives
//! the context a new, cleared drawing buffer.
//!
//! The page finds the context of an event or a restore by a number
//! ([`Owner::Offscreen`]) in a table that does not keep the object alive
//! (`PageGl::offscreen`): an `OffscreenCanvas` that the script dropped is
//! collected with its context, and the context then leaves the page's
//! limits (`Drop` of `Context`).

use std::sync::Arc;

use swb_canvas::Pixmap;
use swb_js::{Gc, Object, Runtime};

use super::drawing::Attributes;
use super::page::Owner;
use super::present::{self, CanvasImage};
use super::{
    ContextData, Version, class_of, data_of_object, make_context_or_event, queue_lost_events,
};
use crate::bindings::{self as b, Cx, Platform};
use crate::state::state;

/// `getContext("webgl" | "webgl2")` of the `OffscreenCanvas` `canvas` that
/// has no context: a new context object. `None`, after the event
/// `webglcontextcreationerror` at the canvas, if the context cannot be
/// made.
pub(crate) fn new_context(
    cx: &mut Cx<'_>,
    canvas: Platform,
    attributes: Attributes,
    version: Version,
) -> b::Result<Option<Gc<Object>>> {
    let realm = cx.realm();
    let page = state(cx.rt)?.webgl.clone();
    let id = page.as_ref().map_or(0, |page| page.new_offscreen_id());
    let owner = Owner::Offscreen(id);
    let made = make_context_or_event(cx.rt, owner, Some(canvas.object), attributes, version)?;
    let (Some(ctx), Some(page)) = (made, page) else {
        return Ok(None);
    };
    let data = cx.rt.alloc_host_data(ContextData::new(ctx, owner))?;
    let object = cx.rt.new_host_object(realm, class_of(version), data)?;
    let entry = page.add_offscreen(id, object);
    if let Some(data) = data_of_object(cx.rt, object) {
        data.offscreen = Some((canvas.object, entry));
    }
    queue_lost_events(cx.rt)?;
    Ok(Some(object))
}

/// The frames of the WebGL context `context` go into `canvas`, the bitmap
/// of its `OffscreenCanvas` (see [`present::show_in`]).
pub(crate) fn show_in(
    rt: &mut Runtime,
    context: Gc<Object>,
    canvas: &std::rc::Rc<std::cell::RefCell<swb_canvas::Canvas>>,
) {
    if let Some(data) = data_of_object(rt, context) {
        present::show_in(&data.ctx, canvas);
    }
}

/// The version of the context object `context`, `None` for an object that
/// is no WebGL context.
pub(crate) fn version(rt: &mut Runtime, context: Gc<Object>) -> Option<Version> {
    data_of_object(rt, context).map(|data| data.ctx.version)
}

/// True if the WebGL context `context` is lost.
pub(crate) fn is_lost(rt: &mut Runtime, context: Gc<Object>) -> bool {
    data_of_object(rt, context).is_none_or(|data| {
        data.ctx.apply_reports();
        !data.ctx.live()
    })
}

/// The `OffscreenCanvas` of `context` got the size `size`: so does the
/// drawing buffer (WebGL 1 §2.2). The same size changes nothing (Chromium,
/// measured: the drawing buffer is not cleared).
pub(crate) fn canvas_resized(rt: &mut Runtime, context: Gc<Object>, size: (u32, u32)) {
    if let Some(data) = data_of_object(rt, context) {
        data.ctx.resize(size);
    }
}

/// The pixels of the drawing buffer of `context` now (see
/// [`present::canvas_image`]); no pixels for a lost context or a failed
/// read.
pub(crate) fn image(rt: &mut Runtime, context: Gc<Object>) -> Option<CanvasImage> {
    data_of_object(rt, context).map(|data| present::image_of(&mut data.ctx))
}

/// `transferToImageBitmap()`: the pixels of the drawing buffer of
/// `context`, which gets a new drawing buffer of the same size, cleared
/// (HTML: "set the canvas's bitmap to a newly created bitmap"). `None` for
/// a lost context or a failed read; the drawing buffer stays then.
pub(crate) fn take_image(rt: &mut Runtime, context: Gc<Object>) -> Option<Arc<Pixmap>> {
    let data = data_of_object(rt, context)?;
    let pixels = present::image_of(&mut data.ctx).pixels?;
    data.ctx.replace_drawing_buffer();
    Some(pixels)
}
