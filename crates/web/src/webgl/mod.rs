//! WebGL 2 (`getContext('webgl2')`, ADR 0060): the context object and the
//! WebGL object interfaces, with the browser's validation of each call on a
//! shadow of the context's state; the calls that pass become records for
//! the GPU process (`swb_gpu_ipc::Command`).
//!
//! The context and its state:
//!
//! - `context.rs`: [`context::Context`], the ids, the shadow, the basic
//!   state calls, the buffers, `getParameter`.
//! - `state.rs`, `vertex.rs`, `buffers.rs`: the other fixed-function state
//!   and `clearBuffer*`; the vertex attributes and the vertex array
//!   objects; the buffer ranges and the uploads in parts.
//! - `limits.rs`, `drawing.rs`, `errors.rs`: the limits, the attributes and
//!   the drawing buffer's size, the error flags.
//!
//! The objects and the calls on them, each with its shadow and its rules:
//!
//! - `programs.rs`, `uniforms.rs`: the shaders and programs with the
//!   checker (`swb_glsl`), the uniforms.
//! - `textures.rs`, `samplers.rs`, `uploads.rs`, `formats.rs`: the
//!   textures, the sampler objects, the uploads and copies of texels, and
//!   the format and type tables.
//! - `framebuffers.rs`, `renderbuffers.rs`, `blits.rs`: the framebuffers,
//!   the renderbuffers and `getInternalformatParameter`;
//!   `blitFramebuffer` and `invalidate(Sub)Framebuffer`.
//! - `draws.rs`, `reads.rs`: the draws; `readPixels`.
//! - `queries.rs`: the query and sync objects.
//!
//! The glue to the script (the members of the generated trait):
//!
//! - `members.rs`: the trait's one implementation; the members that are
//!   not done follow the rule of ADR 0060 section 10.
//! - `bindings.rs` (state, buffers, vertex attributes, the helpers of the
//!   members that are not done), `object_bindings.rs` (shaders, programs,
//!   uniforms, vertex arrays, buffer ranges),
//!   `list_bindings.rs` (the list arguments), `framebuffer_bindings.rs`
//!   (framebuffers, renderbuffers, `readPixels`), `texture_bindings.rs` (the
//!   texture members, samplers), `sources.rs` (the canvas and `ImageData`
//!   upload sources), `query_bindings.rs` (queries and syncs): the
//!   conversions between the script's values and [`context::Context`].
//!
//! The page and the GPU process:
//!
//! - `page.rs`: what a page's contexts share (the sink, the memory budgets,
//!   the context count, the end of a task, the reports of the GPU process).
//! - `present.rs`: the canvas bitmap of a context, its frames (the present
//!   of ADR 0060 section 4) and the reads of the canvas.
//! - `offscreen.rs`: the context of an `OffscreenCanvas` (ADR 0183
//!   section 2).
//! - `sink.rs`: [`GpuSink`] (a page's `swb_gpu_ipc::Channel`, or the
//!   [`Recorder`] of the tests) and [`HostBudget`].
//! - `tests*.rs`: the unit tests, against a [`Recorder`].
//!
//! The module exists only with the Cargo feature `webgl`; the IDL of its
//! interfaces has `[SwbFeature=webgl]` (ADR 0060 section 9). A runtime
//! without a sink ([`crate::ScriptRuntime::set_webgl_sink`]) has no WebGL:
//! `getContext('webgl2')` returns `null`. The engine gives each page the
//! channel of its `GpuHost`.
//!
//! Context loss (WebGL 1 §5.15, ADR 0060 section 5): the GPU process's
//! reports come between tasks ([`poll`]) and at the end of each task; a
//! lost context fires `webglcontextlost` in a task, and a page that
//! cancels it gets the context back in the next task (`restore`), unless
//! the loss came from the context limit or the sink allows no restore.

mod array_bounds;
mod bindings;
mod blits;
mod buffers;
mod compressed;
mod context;
mod drawing;
mod drawing_storage;
mod draws;
mod errors;
mod extension_bindings;
mod extensions;
mod formats;
mod framebuffer_bindings;
mod framebuffers;
mod limits;
mod list_bindings;
mod members;
mod object_bindings;
mod offscreen;
mod page;
mod pixel_buffers;
mod present;
mod programs;
mod queries;
mod query_bindings;
mod reads;
mod renderbuffers;
mod samplers;
mod sink;
mod sources;
mod state;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_extensions;
#[cfg(test)]
mod tests_framebuffers;
#[cfg(test)]
mod tests_objects;
#[cfg(test)]
mod tests_pixel_buffers;
#[cfg(test)]
mod tests_present;
#[cfg(test)]
mod tests_textures;
#[cfg(test)]
mod tests_transform_feedback;
#[cfg(test)]
mod tests_uniform_buffers;
mod texture_bindings;
mod textures;
mod transform_feedback;
mod transform_feedback_bindings;
mod uniform_buffer_bindings;
mod uniform_buffers;
mod uniforms;
mod unpack_colors;
mod uploads;
mod vertex;
mod webgl1;
mod webgl1_extensions;
mod webgl1_framebuffers;
mod webgl1_members;
mod webgl1_textures;

use std::cell::RefCell;
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_js::{Gc, Object, Runtime, Value, VmResult};

use crate::bindings::{self as b, Cx, Platform};
use crate::generated as g;
use crate::generated::types::WebGLContextAttributes;
use crate::html::canvas::{ContextKind, existing_context};
use crate::reach::collect_canvases;
use crate::state::{DocKey, Slot, WebState, dom, set_side_object, side_object, state, state_mut};

pub(crate) use bindings::ContextData;
use context::Context;
pub(crate) use drawing::Attributes;
use limits::Limits;
pub(crate) use offscreen::{
    canvas_resized as offscreen_resized, image as offscreen_image, is_lost as offscreen_lost,
    new_context as offscreen_context, show_in as show_offscreen_in,
    take_image as take_offscreen_image, version as offscreen_version,
};
use page::{ContextShared, HOST_CONTEXTS};
pub(crate) use page::{Owner, PageGl};
pub(crate) use present::{CanvasImage, canvas_image};
pub use sink::{GpuSink, HostBudget, Recorder};
pub(crate) use webgl1::Version;

/// The message of `webglcontextcreationerror` (Chromium's).
const CREATION_FAILED: &str = "Failed to create WebGL2RenderingContext.";
/// The same for a WebGL 1 context.
const CREATION_FAILED_1: &str = "Failed to create WebGLRenderingContext.";

/// Gives the runtime `sink` for its WebGL contexts, on the host whose
/// budget is `host` (one per `GpuHost`).
pub(crate) fn set_sink(rt: &mut Runtime, sink: Rc<RefCell<dyn GpuSink>>, host: Arc<HostBudget>) {
    let worker = crate::worker_global::is_worker(rt);
    if let Ok(state) = state_mut(rt) {
        let page = if worker {
            PageGl::for_worker(sink, host)
        } else {
            PageGl::new(sink, host)
        };
        state.webgl = Some(Rc::new(page));
    }
}

/// `getContext('webgl2', options)` of the canvas element `node` (WebGL 1
/// §5.2.1, ADR 0060 section 4), or `getContext('webgl', options)` for
/// [`Version::WebGl1`]: the same object at each call; `None` (and
/// the event `webglcontextcreationerror`) if the context cannot be made.
/// The caller answers `null` for a canvas with another context.
pub(crate) fn get_context(
    cx: &mut Cx<'_>,
    node: NodeId,
    options: Value,
    version: Version,
) -> b::Result<Option<Gc<Object>>> {
    if let ControlFlow::Break(answer) = existing_context(cx.rt, node, ContextKind::WebGl(version))?
    {
        return Ok(answer);
    }
    let realm = cx.realm();
    let attributes = read_attributes(cx, options)?;
    if let ControlFlow::Break(answer) = existing_context(cx.rt, node, ContextKind::WebGl(version))?
    {
        return Ok(answer);
    }
    let owner = Owner::Element(node);
    let Some(ctx) = make_context_or_event(cx.rt, owner, None, attributes, version)? else {
        return Ok(None);
    };
    present::attach_canvas(cx.rt, node, &ctx)?;
    let data = cx.rt.alloc_host_data(ContextData::new(ctx, owner))?;
    let object = cx.rt.new_host_object(realm, class_of(version), data)?;
    set_side_object(cx.rt, node, Slot::WebGl, object)?;
    queue_lost_events(cx.rt)?;
    Ok(Some(object))
}

/// The class of the context object of `version`.
fn class_of(version: Version) -> swb_js::ClassId {
    match version {
        Version::WebGl1 => g::WEB_GL_RENDERING_CONTEXT,
        Version::WebGl2 => g::WEB_GL2_RENDERING_CONTEXT,
    }
}

/// Makes the context of the canvas `owner` in the page's sink, after a
/// collection if the page made many or large contexts since the last one
/// ([`PageGl::collection_due`]). When it cannot be made, a collection runs
/// once and the page tries again: the contexts and drawing buffers of
/// dropped canvases count in the limits until their objects are collected.
/// `None` after the event
/// `webglcontextcreationerror` at the canvas (`target` is the
/// `OffscreenCanvas` object) if it still fails.
///
/// The caller must hold no object that only its Rust locals reach
/// (`target` is the receiver of the call of `getContext`).
fn make_context_or_event(
    rt: &mut Runtime,
    owner: Owner,
    target: Option<Gc<Object>>,
    attributes: Attributes,
    version: Version,
) -> VmResult<Option<Context>> {
    let made = if let Some(page) = state(rt)?.webgl.clone() {
        if page.collection_due() {
            collect_canvases(rt)?;
            page.collected();
        }
        let first = make_context(rt, &page, owner, target, attributes, version)?;
        if first.is_some() {
            first
        } else {
            collect_canvases(rt)?;
            page.collected();
            make_context(rt, &page, owner, target, attributes, version)?
        }
    } else {
        log::debug!("getContext of WebGL: the page has no GPU host; null");
        None
    };
    if made.is_none() {
        let message = match version {
            Version::WebGl1 => CREATION_FAILED_1,
            Version::WebGl2 => CREATION_FAILED,
        };
        let target = match (owner, target) {
            (Owner::Element(node), _) => Some(wrap_canvas(rt, node)?),
            (Owner::Offscreen(_), target) => target,
        };
        if let Some(target) = target {
            crate::events::misc::fire_webgl_context_event(
                rt,
                target,
                "webglcontextcreationerror",
                true,
                message,
            )?;
        }
    }
    Ok(made)
}

/// The attributes of the options of `getContext` (WebGL 1 §5.2). Options
/// that are no dictionary count as none, as for `2d`. The conversion can
/// run script.
pub(crate) fn read_attributes(cx: &mut Cx<'_>, options: Value) -> b::Result<Attributes> {
    let realm = cx.realm();
    let options = match options {
        Value::Object(_) => options,
        _ => Value::Undefined,
    };
    Ok(attributes_of(&WebGLContextAttributes::from_js(
        cx.rt, realm, options,
    )?))
}

/// The attributes of `getContext` (WebGL 1 §5.2).
fn attributes_of(a: &WebGLContextAttributes) -> Attributes {
    Attributes {
        alpha: a.alpha,
        depth: a.depth,
        stencil: a.stencil,
        antialias: a.antialias,
        premultiplied_alpha: a.premultiplied_alpha,
        preserve_drawing_buffer: a.preserve_drawing_buffer,
        power_preference: a.power_preference,
        fail_if_major_performance_caveat: a.fail_if_major_performance_caveat,
        desynchronized: a.desynchronized,
        xr_compatible: a.xr_compatible,
    }
}

/// Makes the context of the canvas `owner` (see [`create`]); `canvas` is
/// the `OffscreenCanvas` object.
fn make_context(
    rt: &mut Runtime,
    page: &Rc<PageGl>,
    owner: Owner,
    canvas: Option<Gc<Object>>,
    attributes: Attributes,
    version: Version,
) -> VmResult<Option<Context>> {
    let size = match owner {
        Owner::Element(node) => dom(rt)?
            .element(node)
            .map_or((300, 150), swb_dom::canvas_size),
        Owner::Offscreen(_) => canvas
            .and_then(|canvas| crate::canvas_offscreen::canvas_size(rt, canvas))
            .unwrap_or((300, 150)),
    };
    let doc = state(rt)?.doc.key;
    Ok(create(page, owner, doc, size, attributes).map(|mut ctx| {
        ctx.set_version(version);
        ctx
    }))
}

/// True if the canvas element `node` has a WebGL context that is lost.
pub(crate) fn canvas_lost(rt: &mut Runtime, node: NodeId) -> VmResult<bool> {
    let context = side_object(rt, node, Slot::WebGl)?;
    Ok(context.is_some_and(|context| offscreen_lost(rt, context)))
}

/// The version of the WebGL context of the canvas element `node`, if it
/// has one.
pub(crate) fn context_version(rt: &mut Runtime, node: NodeId) -> VmResult<Option<Version>> {
    Ok(context_data(rt, Owner::Element(node))?.map(|data| data.ctx.version))
}

/// Makes a context in the page's sink for a canvas of `canvas` pixels: the
/// limits of the driver, room among the page's and the host's contexts, the
/// size of the drawing buffer within the memory budgets (ADR 0060 sections
/// 4 and 6). `None` if any of them fails.
pub(crate) fn create(
    page: &Rc<PageGl>,
    owner: Owner,
    doc: DocKey,
    canvas: (u32, u32),
    attributes: Attributes,
) -> Option<Context> {
    let ready = match page.sink.try_borrow_mut().map(|mut sink| sink.ready()) {
        Ok(Ok(ready)) => ready,
        Ok(Err(error)) => {
            page.warn_no_process(&error);
            return None;
        }
        Err(_) => return None,
    };
    let limits = Limits::new(ready.as_deref());
    if !page.make_room() {
        log::warn!("WebGL: the GPU host has {HOST_CONTEXTS} contexts of other pages: no context");
        return None;
    }
    let per_pixel = attributes.bytes_per_pixel();
    let Some(size) =
        drawing::drawing_buffer_size(canvas, limits.viewport_dims(), per_pixel, page.available())
    else {
        log::warn!("WebGL: no memory left for a drawing buffer: no context");
        return None;
    };
    let created = page
        .sink
        .try_borrow_mut()
        .map(|mut sink| sink.create_context(attributes.gpu(), size.0, size.1));
    let id = match created {
        Ok(Ok(id)) => id,
        Ok(Err(error)) => {
            log::warn!("WebGL: the GPU process made no context: {error}");
            return None;
        }
        Err(_) => return None,
    };
    let shared = Rc::new(ContextShared::new(page.new_key(), id, owner, doc, size));
    page.add(Rc::clone(&shared));
    let bytes = u64::from(size.0) * u64::from(size.1) * per_pixel;
    if !page.charge(&shared, bytes, bytes) {
        page.release(&shared);
        return None;
    }
    Some(Context::new(
        shared,
        Rc::clone(page),
        attributes,
        limits,
        size,
    ))
}

/// The canvas element's `width` or `height` was set: the drawing buffer
/// gets the new size (WebGL 1 §2.2).
pub(crate) fn size_changed(rt: &mut Runtime, element: NodeId) -> VmResult<()> {
    let Some(size) = dom(rt)?.element(element).map(swb_dom::canvas_size) else {
        return Ok(());
    };
    if let Some(data) = context_data(rt, Owner::Element(element))? {
        data.ctx.resize(size);
    }
    Ok(())
}

/// True if the canvas element `node` has a WebGL context.
pub(crate) fn has_context(rt: &Runtime, node: NodeId) -> VmResult<bool> {
    Ok(side_object(rt, node, Slot::WebGl)?.is_some())
}

/// The end of a task (after its microtask checkpoint): the page's sink
/// sends the task's records, and the canvases whose context was lost get
/// their `webglcontextlost` task.
pub(crate) fn end_of_task(rt: &mut Runtime) {
    if let Err(error) = queue_lost_events(rt) {
        log::warn!("WebGL: the context lost events: {error:?}");
    }
    let Ok(Some(page)) = state(rt).map(|s| s.webgl.clone()) else {
        return;
    };
    let virtual_time = state(rt).is_ok_and(|s| s.doc.clock.page.is_virtual());
    page.end_epoch(virtual_time);
}

/// Runs the end of task of the page's WebGL and queues a task for each
/// context that the page lost in the current document.
fn queue_lost_events(rt: &mut Runtime) -> VmResult<()> {
    let Some(page) = state(rt)?.webgl.clone() else {
        return Ok(());
    };
    let doc = state(rt)?.doc.key;
    for (lost_doc, owner) in page.end_of_task() {
        if lost_doc == doc {
            crate::event_loop::queue_task(rt, crate::event_loop::Task::WebGlContextLost(owner))?;
        }
    }
    Ok(())
}

/// The task of a lost context: fires `webglcontextlost` at the canvas
/// (WebGL 1 §5.15.2: cancelable, `statusMessage` ""). If the page canceled
/// it and the loss can be undone, the restore follows in a task.
pub(crate) fn fire_context_lost(rt: &mut Runtime, owner: Owner) -> VmResult<()> {
    let not_canceled = fire_context_event(rt, owner, "webglcontextlost", true, "")?;
    // A loss by `WEBGL_lose_context` waits for `restoreContext`.
    if context_data(rt, owner)?.is_some_and(|d| d.ctx.shared.manual_loss_event(!not_canceled)) {
        return Ok(());
    }
    if !not_canceled && restorable(rt, owner)? {
        crate::event_loop::queue_task(rt, crate::event_loop::Task::WebGlContextRestore(owner))?;
    }
    Ok(())
}

/// True if the WebGL context of the canvas `owner` is lost and may come
/// back: a loss by the GPU process (not by the context limit), on a page
/// whose sink allows it.
fn restorable(rt: &mut Runtime, owner: Owner) -> VmResult<bool> {
    let Some(page) = state(rt)?.webgl.clone() else {
        return Ok(false);
    };
    let Some(data) = context_data(rt, owner)? else {
        return Ok(false);
    };
    let shared = &data.ctx.shared;
    Ok(shared.lost.get() && shared.restorable.get() && page.restore_allowed())
}

/// The context object of the canvas `owner`, if the canvas has one (and,
/// for an `OffscreenCanvas`, if the object is alive).
fn context_object(rt: &Runtime, owner: Owner) -> VmResult<Option<Gc<Object>>> {
    match owner {
        Owner::Element(node) => side_object(rt, node, Slot::WebGl),
        Owner::Offscreen(id) => Ok(state(rt)?
            .webgl
            .as_ref()
            .and_then(|page| page.offscreen(id))),
    }
}

/// The data of the context object `object`.
fn data_of_object(rt: &mut Runtime, object: Gc<Object>) -> Option<&mut ContextData> {
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(object.into())? else {
        return None;
    };
    rt.heap_mut().generic_mut::<ContextData>(handle).ok()
}

/// The data of the WebGL context of the canvas `owner`.
fn context_data(rt: &mut Runtime, owner: Owner) -> VmResult<Option<&mut ContextData>> {
    let Some(object) = context_object(rt, owner)? else {
        return Ok(None);
    };
    // The owner is compared, so that an entry of the table of
    // `OffscreenCanvas` contexts can never give another context.
    Ok(data_of_object(rt, object).filter(|data| data.owner == owner))
}

/// The task that restores the lost context of the canvas `owner` (WebGL 1
/// §5.15.3): a new drawing buffer of the canvas's size with the same
/// attributes, new state (the objects of the lost context stay invalid),
/// no errors; then `webglcontextrestored`. Nothing if the context cannot
/// be made now (the page stays without it).
pub(crate) fn restore_context(rt: &mut Runtime, owner: Owner) -> VmResult<()> {
    if !restorable(rt, owner)? {
        return Ok(());
    }
    let Some(page) = state(rt)?.webgl.clone() else {
        return Ok(());
    };
    let (attributes, version, canvas, bitmap) = match context_data(rt, owner)? {
        Some(data) => (
            data.ctx.attributes,
            data.ctx.version,
            data.offscreen.as_ref().map(|o| o.0),
            data.ctx.shared.canvas.borrow().upgrade(),
        ),
        None => return Ok(()),
    };
    let Some(ctx) = make_context(rt, &page, owner, canvas, attributes, version)? else {
        log::warn!("WebGL: a lost context could not be restored");
        return Ok(());
    };
    match (owner, bitmap) {
        (Owner::Element(node), _) => present::attach_canvas(rt, node, &ctx)?,
        // An `OffscreenCanvas` with a placeholder element: its bitmap
        // shows the frames of the new context.
        (Owner::Offscreen(_), Some(bitmap)) => present::show_in(&ctx, &bitmap),
        (Owner::Offscreen(_), None) => {}
    }
    if let Some(data) = context_data(rt, owner)? {
        data.restore(ctx);
    }
    queue_lost_events(rt)?;
    // WebGL 1 §5.15.1 "fire a WebGL context event": every such event is
    // cancelable (Chromium 159, measured, also this one).
    fire_context_event(rt, owner, "webglcontextrestored", true, "").map(drop)
}

/// Between tasks: applies what the GPU process reported (ADR 0060 section
/// 5) and queues the `webglcontextlost` tasks.
pub(crate) fn poll(rt: &mut Runtime) {
    let Ok(Some(page)) = state(rt).map(|s| s.webgl.clone()) else {
        return;
    };
    page.poll();
    if let Err(error) = queue_lost_events(rt) {
        log::warn!("WebGL: the context lost events: {error:?}");
    }
}

/// Between tasks: applies `events` of the page's channel that concern the
/// runtime's contexts (the engine polls a channel that several runtimes
/// share once, and gives every runtime the events).
pub(crate) fn handle_events(rt: &mut Runtime, events: &[swb_gpu_ipc::Event]) {
    let Ok(Some(page)) = state(rt).map(|s| s.webgl.clone()) else {
        return;
    };
    page.handle_events(events);
    page.check_lost();
    if let Err(error) = queue_lost_events(rt) {
        log::warn!("WebGL: the context lost events: {error:?}");
    }
}

/// Loses every context of the runtime as a killed GPU process would (the
/// tests' context loss, ADR 0060 section 5).
pub(crate) fn lose_all(rt: &mut Runtime) {
    let Ok(Some(page)) = state(rt).map(|s| s.webgl.clone()) else {
        return;
    };
    page.lose_all();
    if let Err(error) = queue_lost_events(rt) {
        log::warn!("WebGL: the context lost events: {error:?}");
    }
}

/// The script object of the canvas element `node`.
fn wrap_canvas(rt: &mut Runtime, node: NodeId) -> VmResult<Gc<Object>> {
    let realm = crate::state::doc_realm(rt)?;
    <WebState as b::Host>::wrap_node(rt, realm, node)
}

/// Fires a `WebGLContextEvent` at the canvas `owner`; true if it was not
/// canceled (and for an `OffscreenCanvas` that was collected, which gets
/// no event).
fn fire_context_event(
    rt: &mut Runtime,
    owner: Owner,
    kind: &str,
    cancelable: bool,
    message: &str,
) -> VmResult<bool> {
    let target = match owner {
        Owner::Element(node) => wrap_canvas(rt, node)?,
        Owner::Offscreen(_) => {
            let canvas = context_data(rt, owner)?.and_then(|d| d.offscreen.as_ref().map(|o| o.0));
            let Some(canvas) = canvas else {
                return Ok(true);
            };
            canvas
        }
    };
    crate::events::misc::fire_webgl_context_event(rt, target, kind, cancelable, message)
}

impl g::web_gl_active_info::WebGLActiveInfoImpl for WebState {
    fn size(cx: &mut Cx<'_>, this: Platform) -> b::Result<i32> {
        Ok(b::glue::generic_data::<ActiveInfo>(cx.rt, this)?.size)
    }

    fn type_(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Ok(b::glue::generic_data::<ActiveInfo>(cx.rt, this)?.kind)
    }

    fn name(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(b::glue::generic_data::<ActiveInfo>(cx.rt, this)?
            .name
            .clone())
    }
}

impl g::web_gl_shader_precision_format::WebGLShaderPrecisionFormatImpl for WebState {
    fn range_min(cx: &mut Cx<'_>, this: Platform) -> b::Result<i32> {
        Ok(b::glue::generic_data::<PrecisionFormat>(cx.rt, this)?.range[0])
    }

    fn range_max(cx: &mut Cx<'_>, this: Platform) -> b::Result<i32> {
        Ok(b::glue::generic_data::<PrecisionFormat>(cx.rt, this)?.range[1])
    }

    fn precision(cx: &mut Cx<'_>, this: Platform) -> b::Result<i32> {
        Ok(b::glue::generic_data::<PrecisionFormat>(cx.rt, this)?.precision)
    }
}

/// The data of a `WebGLActiveInfo` (`getActiveUniform`, `getActiveAttrib`).
#[derive(Debug)]
pub(crate) struct ActiveInfo {
    pub(crate) size: i32,
    pub(crate) kind: u32,
    pub(crate) name: String,
}

impl swb_js::GenericData for ActiveInfo {
    fn trace(&self, _tracer: &mut swb_js::Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        self.name.capacity()
    }
}

/// The data of a `WebGLShaderPrecisionFormat` (`getShaderPrecisionFormat`
/// makes them).
#[derive(Debug)]
pub(crate) struct PrecisionFormat {
    pub(crate) range: [i32; 2],
    pub(crate) precision: i32,
}

impl swb_js::GenericData for PrecisionFormat {
    fn trace(&self, _tracer: &mut swb_js::Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        0
    }
}
