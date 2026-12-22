//! WebGL 2 (`getContext('webgl2')`, ADR 0060, M23 step 5a3a): the context
//! object and the WebGL object interfaces, with the browser's validation
//! of each call on a shadow of the context's state; the calls that pass
//! become records for the GPU process (`swb_gpu_ipc::Command`).
//!
//! - `context.rs`: [`context::Context`], the ids, the shadow, the state
//!   calls, the buffers and vertex attributes, `getParameter`.
//! - `programs.rs`, `uniforms.rs`, `textures.rs`, `framebuffers.rs`,
//!   `draws.rs`: the shaders and programs with the checker (`swb_glsl`),
//!   the uniforms, the textures, the framebuffers and the draws (step
//!   5a3b), each with its shadow and its rules.
//! - `bindings.rs`, `object_bindings.rs` and `members.rs`: the members of
//!   the generated trait; the members that are not done follow the rule of
//!   ADR 0060 section 10.
//! - `page.rs`: what a page's contexts share (the sink, the memory budgets,
//!   the context count, the end of a task).
//! - `sink.rs`: [`GpuSink`] (a page's `swb_gpu_ipc::Channel`, or the
//!   [`Recorder`] of the tests) and [`HostBudget`].
//! - `limits.rs`, `drawing.rs`, `errors.rs`: the limits, the attributes
//!   and the drawing buffer's size, the error flags.
//!
//! The module exists only with the Cargo feature `webgl`; the IDL of its
//! interfaces has `[SwbFeature=webgl]` (ADR 0060 section 9). A runtime
//! without a sink ([`crate::ScriptRuntime::set_webgl_sink`]) has no WebGL:
//! `getContext('webgl2')` returns `null`. Step 5a4 gives each page the
//! channel of its `GpuHost`.

mod bindings;
mod context;
mod drawing;
mod draws;
mod errors;
mod framebuffers;
mod limits;
mod members;
mod object_bindings;
mod page;
mod programs;
mod sink;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_objects;
mod textures;
mod uniforms;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_js::{Gc, Object, Runtime, Value, VmResult};

use crate::bindings::{self as b, Cx, Platform};
use crate::generated as g;
use crate::generated::types::WebGLContextAttributes;
use crate::state::{DocKey, Slot, WebState, dom, set_side_object, side_object, state, state_mut};

pub(crate) use bindings::ContextData;
use context::Context;
use drawing::Attributes;
use limits::Limits;
pub(crate) use page::PageGl;
use page::{ContextShared, HOST_CONTEXTS};
pub use sink::{GpuSink, HostBudget, Recorder};

/// The message of `webglcontextcreationerror` (Chromium's).
const CREATION_FAILED: &str = "Failed to create WebGL2RenderingContext.";

/// Gives the runtime `sink` for its WebGL contexts, on the host whose
/// budget is `host` (one per `GpuHost`).
pub(crate) fn set_sink(rt: &mut Runtime, sink: Rc<RefCell<dyn GpuSink>>, host: Arc<HostBudget>) {
    if let Ok(state) = state_mut(rt) {
        state.webgl = Some(Rc::new(PageGl::new(sink, host)));
    }
}

/// `getContext('webgl2', options)` of the canvas element `node` (WebGL 1
/// §5.2.1, ADR 0060 section 4): the same object at each call; `None` (and
/// the event `webglcontextcreationerror`) if the context cannot be made.
/// The caller answers `null` for a canvas with another context.
pub(crate) fn get_context(
    cx: &mut Cx<'_>,
    node: NodeId,
    options: Value,
) -> b::Result<Option<Gc<Object>>> {
    if let Some(context) = side_object(cx.rt, node, Slot::WebGl)? {
        return Ok(Some(context));
    }
    let realm = cx.realm();
    let options = match options {
        Value::Object(_) => options,
        // As for `2d`: options that are no dictionary count as none.
        _ => Value::Undefined,
    };
    let attributes = attributes_of(&WebGLContextAttributes::from_js(cx.rt, realm, options)?);
    // An option getter may have called `getContext` on this canvas.
    if let Some(context) = side_object(cx.rt, node, Slot::WebGl)? {
        return Ok(Some(context));
    }
    let made = if let Some(page) = state(cx.rt)?.webgl.clone() {
        make_context(cx.rt, &page, node, attributes)?
    } else {
        log::debug!("getContext('webgl2'): the page has no GPU host; null");
        None
    };
    let Some(ctx) = made else {
        fire_context_event(
            cx.rt,
            node,
            "webglcontextcreationerror",
            true,
            CREATION_FAILED,
        )?;
        return Ok(None);
    };
    let data = cx.rt.alloc_host_data(ContextData::new(ctx, node))?;
    let object = cx
        .rt
        .new_host_object(realm, g::WEB_GL2_RENDERING_CONTEXT, data)?;
    set_side_object(cx.rt, node, Slot::WebGl, object)?;
    queue_lost_events(cx.rt)?;
    Ok(Some(object))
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

/// Makes the context of the canvas `node` (see [`create`]).
fn make_context(
    rt: &mut Runtime,
    page: &Rc<PageGl>,
    node: NodeId,
    attributes: Attributes,
) -> VmResult<Option<Context>> {
    let canvas = dom(rt)?
        .element(node)
        .map_or((300, 150), swb_dom::canvas_size);
    let doc = state(rt)?.doc.key;
    Ok(create(page, node, doc, canvas, attributes))
}

/// Makes a context in the page's sink for a canvas of `canvas` pixels: the
/// limits of the driver, room among the page's and the host's contexts, the
/// size of the drawing buffer within the memory budgets (ADR 0060 sections
/// 4 and 6). `None` if any of them fails.
pub(crate) fn create(
    page: &Rc<PageGl>,
    node: NodeId,
    doc: DocKey,
    canvas: (u32, u32),
    attributes: Attributes,
) -> Option<Context> {
    let ready = match page.sink.try_borrow_mut().map(|mut sink| sink.ready()) {
        Ok(Ok(ready)) => ready,
        Ok(Err(error)) => {
            log::warn!("WebGL: no GPU process: {error}");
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
    let shared = Rc::new(ContextShared {
        key: page.new_key(),
        id,
        element: node,
        doc,
        lost: Cell::new(false),
        page_bytes: Cell::new(0),
        host_bytes: Cell::new(0),
        copies: RefCell::default(),
        retained: Cell::new(0),
    });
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
    let Some(context) = side_object(rt, element, Slot::WebGl)? else {
        return Ok(());
    };
    let Some(size) = dom(rt)?.element(element).map(swb_dom::canvas_size) else {
        return Ok(());
    };
    let Some((_, swb_js::HostData::Generic(handle))) = rt.host_object(context.into()) else {
        return Ok(());
    };
    if let Ok(data) = rt.heap_mut().generic_mut::<ContextData>(handle) {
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
}

/// Runs the end of task of the page's WebGL and queues a task for each
/// context that the page lost in the current document.
fn queue_lost_events(rt: &mut Runtime) -> VmResult<()> {
    let Some(page) = state(rt)?.webgl.clone() else {
        return Ok(());
    };
    let doc = state(rt)?.doc.key;
    for (lost_doc, node) in page.end_of_task() {
        if lost_doc == doc {
            crate::event_loop::queue_task(rt, crate::event_loop::Task::WebGlContextLost(node))?;
        }
    }
    Ok(())
}

/// The task of a lost context: fires `webglcontextlost` at the canvas
/// (WebGL 1 §5.15.2: cancelable, `statusMessage` "").
pub(crate) fn fire_context_lost(rt: &mut Runtime, node: NodeId) -> VmResult<()> {
    fire_context_event(rt, node, "webglcontextlost", true, "").map(drop)
}

/// Fires a `WebGLContextEvent` at the canvas `node`.
fn fire_context_event(
    rt: &mut Runtime,
    node: NodeId,
    kind: &str,
    cancelable: bool,
    message: &str,
) -> VmResult<bool> {
    let realm = crate::state::doc_realm(rt)?;
    let target = <WebState as b::Host>::wrap_node(rt, realm, node)?;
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

/// The data of a `WebGLShaderPrecisionFormat` (`getShaderPrecisionFormat`;
/// step 5a3b makes them).
#[derive(Debug)]
#[allow(dead_code, reason = "step 5a3b makes them")]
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
