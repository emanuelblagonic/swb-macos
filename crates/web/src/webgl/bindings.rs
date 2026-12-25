//! The members of `WebGL2RenderingContext` for the state, the
//! buffers and the vertex attributes (`object_bindings.rs`,
//! `texture_bindings.rs` and `query_bindings.rs` have the others), and the
//! helpers of the members that are not done: the conversions between the
//! script's values and [`Context`]. `members.rs` calls them from the trait
//! of the generated glue.
//!
//! The context object's data ([`ContextData`]) holds the context and the
//! script objects of its buffers by id, so that a query returns the same
//! object that `createBuffer` made (`getParameter(ARRAY_BUFFER_BINDING) ===
//! buffer`, measured).

use std::collections::{HashMap, HashSet};

use swb_js::{ClassId, Gc, GenericData, Object, Runtime, Slots, Tracer, Value};

use super::context::{BufferInput, Context, ObjectKind, ObjectRef, Param};
use super::page::{OffscreenEntry, Owner};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::HTMLCanvasElementOrOffscreenCanvas as CanvasUnion;
use crate::generated::types::{PredefinedColorSpace, WebGLContextAttributes};

/// The data of a `WebGL2RenderingContext` object.
pub(crate) struct ContextData {
    pub(crate) ctx: Context,
    /// The canvas.
    pub(crate) owner: Owner,
    /// The `OffscreenCanvas` object of [`Owner::Offscreen`], and the
    /// context's place in the page's table.
    pub(crate) offscreen: Option<(Gc<Object>, OffscreenEntry)>,
    /// The script objects of the context's WebGL objects, by kind and id.
    pub(super) objects: HashMap<(ObjectKind, u32), Gc<Object>>,
    /// The objects that the script deleted and whose state stays (still
    /// attached or in use): the only script objects whose state can end
    /// later.
    pub(super) pending: HashSet<(ObjectKind, u32)>,
    /// `drawingBufferColorSpace` and `unpackColorSpace`. swb shows the
    /// drawing buffer as sRGB; a new `drawingBufferColorSpace` clears it,
    /// as in Chromium. An upload of an image source has the colors of
    /// `unpackColorSpace` (`unpack_colors.rs`).
    color_spaces: [PredefinedColorSpace; 2],
    /// The objects of the extensions that `getExtension` returned (ADR
    /// 0181 section 2, ADR 0183 section 1).
    pub(super) extensions: HashMap<swb_gpu_ipc::Extension, Gc<Object>>,
}

impl ContextData {
    /// The data of a new context of the canvas `owner`.
    pub(crate) fn new(ctx: Context, owner: Owner) -> ContextData {
        ContextData {
            ctx,
            owner,
            offscreen: None,
            objects: HashMap::new(),
            pending: HashSet::new(),
            color_spaces: [PredefinedColorSpace::Srgb; 2],
            extensions: HashMap::new(),
        }
    }
}

impl GenericData for ContextData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for object in self.objects.values().chain(self.extensions.values()) {
            tracer.object(*object);
        }
        if let Some((canvas, _)) = &self.offscreen {
            tracer.object(*canvas);
        }
    }

    /// The driver's memory and the shadow copies count against the page's
    /// WebGL budget, not the script heap.
    fn heap_size(&self) -> usize {
        self.objects.len() * 32
    }
}

/// The data of a WebGL object (`WebGLBuffer`, ...): its context's key and
/// its id; both 0 for an invalidated object.
#[derive(Debug)]
pub(crate) struct GlObject {
    pub(crate) object: ObjectRef,
}

impl GenericData for GlObject {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        0
    }
}

/// The data of `this`; the context first applies what the GPU process
/// reported since its last call (`Context::apply_reports`).
pub(crate) fn data<'a>(cx: &'a mut Cx<'_>, this: Platform) -> b::Result<&'a mut ContextData> {
    let data = b::glue::generic_data_mut::<ContextData>(cx.rt, this)?;
    data.ctx.apply_reports();
    Ok(data)
}

/// The context of `this`.
pub(super) fn ctx<'a>(cx: &'a mut Cx<'_>, this: Platform) -> b::Result<&'a mut Context> {
    Ok(&mut data(cx, this)?.ctx)
}

/// The object of a WebGL object argument.
pub(super) fn object_ref(rt: &Runtime, object: Platform) -> b::Result<ObjectRef> {
    Ok(b::glue::generic_data::<GlObject>(rt, object)?.object)
}

/// A new WebGL object of `class`.
pub(super) fn new_object(
    cx: &mut Cx<'_>,
    class: ClassId,
    object: ObjectRef,
) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    let data = cx.rt.alloc_host_data(GlObject { object })?;
    Ok(cx.rt.new_host_object(realm, class, data)?)
}

/// A new invalidated object of `class` (a `create*` of a lost context, of
/// a member that is not done, or past a cap).
pub(crate) fn invalidated(cx: &mut Cx<'_>, class: ClassId) -> b::Result<Gc<Object>> {
    new_object(cx, class, ObjectRef { context: 0, id: 0 })
}

/// The script value of a query's answer.
pub(super) fn param_value(cx: &mut Cx<'_>, this: Platform, param: Param) -> b::Result<Value> {
    let realm = cx.realm();
    let typed = |rt: &mut Runtime, kind: &'static str, bytes: Vec<u8>| -> b::Result<Value> {
        let length = bytes.len();
        let buffer = rt.create_array_buffer(realm, bytes, None)?;
        Ok(rt
            .create_view(realm, Some(kind), buffer, 0, Some(length))?
            .into())
    };
    Ok(match param {
        Param::Null => Value::Null,
        Param::Bool(v) => Value::Bool(v),
        #[allow(
            clippy::cast_precision_loss,
            reason = "GLint64 values in WebGL are below 2^53 but MAX_SERVER_WAIT_TIMEOUT, which is a number in Chromium too"
        )]
        Param::Int(v) => Value::number(v as f64),
        Param::Float(v) => Value::number(v),
        Param::Text(text) => cx.rt.string_value(text)?,
        Param::Int32Array(values) => typed(
            cx.rt,
            "Int32",
            values.iter().flat_map(|v| v.to_le_bytes()).collect(),
        )?,
        Param::Float32Array(values) => typed(
            cx.rt,
            "Float32",
            values.iter().flat_map(|v| v.to_le_bytes()).collect(),
        )?,
        Param::Uint32Array(values) => typed(
            cx.rt,
            "Uint32",
            values.iter().flat_map(|v| v.to_le_bytes()).collect(),
        )?,
        Param::Bools(values) => {
            let items: Vec<Value> = values.into_iter().map(Value::Bool).collect();
            cx.rt.new_array_of(realm, &items)?.into()
        }
        #[allow(
            clippy::cast_precision_loss,
            reason = "the GL types and sizes of uniforms, and -1"
        )]
        Param::Ints(values) => {
            let items: Vec<Value> = values
                .into_iter()
                .map(|v| Value::number(v as f64))
                .collect();
            cx.rt.new_array_of(realm, &items)?.into()
        }
        Param::Object(kind, id) => data(cx, this)?
            .objects
            .get(&(kind, id))
            .map_or(Value::Null, |object| Value::Object(*object)),
    })
}

// ----- Attributes and the context -----

/// `canvas`: the element, or the `OffscreenCanvas`.
pub(crate) fn canvas(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasUnion> {
    let data = data(cx, this)?;
    let (owner, offscreen) = (data.owner, data.offscreen.as_ref().map(|o| o.0));
    match (owner, offscreen) {
        (Owner::Element(node), _) => Ok(CanvasUnion::HTMLCanvasElement(node)),
        (Owner::Offscreen(_), Some(object)) => {
            let value = Value::Object(object);
            let canvas =
                b::convert::platform(cx.rt, value, g::OFFSCREEN_CANVAS, "OffscreenCanvas")?;
            Ok(CanvasUnion::OffscreenCanvas(canvas))
        }
        (Owner::Offscreen(_), None) => Err(b::glue::illegal_invocation()),
    }
}

fn side(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

pub(crate) fn drawing_buffer_width(cx: &mut Cx<'_>, this: Platform) -> b::Result<i32> {
    Ok(side(ctx(cx, this)?.drawing_buffer_size().0))
}

pub(crate) fn drawing_buffer_height(cx: &mut Cx<'_>, this: Platform) -> b::Result<i32> {
    Ok(side(ctx(cx, this)?.drawing_buffer_size().1))
}

pub(crate) fn drawing_buffer_format(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
    Ok(ctx(cx, this)?.drawing_buffer_format())
}

/// `drawingBufferStorage(sizedFormat, width, height)` (`drawing_storage.rs`).
pub(crate) fn drawing_buffer_storage(
    cx: &mut Cx<'_>,
    this: Platform,
    format: u32,
    [width, height]: [u32; 2],
) -> b::Result<()> {
    ctx(cx, this)?.drawing_buffer_storage(format, width, height);
    Ok(())
}

pub(crate) fn drawing_buffer_color_space(
    cx: &mut Cx<'_>,
    this: Platform,
) -> b::Result<PredefinedColorSpace> {
    Ok(data(cx, this)?.color_spaces[0])
}

pub(crate) fn set_drawing_buffer_color_space(
    cx: &mut Cx<'_>,
    this: Platform,
    value: PredefinedColorSpace,
) -> b::Result<()> {
    let data = data(cx, this)?;
    if data.color_spaces[0] != value {
        data.color_spaces[0] = value;
        data.ctx.color_space_changed();
    }
    Ok(())
}

pub(crate) fn unpack_color_space(
    cx: &mut Cx<'_>,
    this: Platform,
) -> b::Result<PredefinedColorSpace> {
    Ok(data(cx, this)?.color_spaces[1])
}

pub(crate) fn set_unpack_color_space(
    cx: &mut Cx<'_>,
    this: Platform,
    value: PredefinedColorSpace,
) -> b::Result<()> {
    data(cx, this)?.color_spaces[1] = value;
    Ok(())
}

/// `getContextAttributes()`: the actual parameters, `null` when lost.
pub(crate) fn get_context_attributes(
    cx: &mut Cx<'_>,
    this: Platform,
) -> b::Result<Option<WebGLContextAttributes>> {
    let ctx = ctx(cx, this)?;
    if !ctx.live() {
        return Ok(None);
    }
    let a = ctx.attributes;
    Ok(Some(WebGLContextAttributes {
        alpha: a.alpha,
        antialias: a.antialias,
        depth: a.depth,
        desynchronized: a.desynchronized,
        fail_if_major_performance_caveat: a.fail_if_major_performance_caveat,
        power_preference: a.power_preference,
        premultiplied_alpha: a.premultiplied_alpha,
        preserve_drawing_buffer: a.preserve_drawing_buffer,
        stencil: a.stencil,
        xr_compatible: a.xr_compatible,
    }))
}

pub(crate) fn is_context_lost(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
    Ok(!ctx(cx, this)?.live())
}

pub(crate) fn get_parameter(cx: &mut Cx<'_>, this: Platform, pname: u32) -> b::Result<Value> {
    let param = ctx(cx, this)?.parameter(pname);
    param_value(cx, this, param)
}

pub(crate) fn get_error(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
    Ok(ctx(cx, this)?.get_error())
}

/// `flush()` and `finish()`: the records go at the end of the task anyway;
/// `finish()` waits for nothing that a page can see (ADR 0060 section 3).
pub(crate) fn flush(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
    let _ = data(cx, this)?;
    Ok(())
}

pub(crate) fn finish(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
    flush(cx, this)
}

/// `makeXRCompatible()`: swb has no `WebXR`; the promise is rejected with
/// `InvalidStateError` (ADR 0060 section 10).
pub(crate) fn make_xr_compatible(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    let ctx = ctx(cx, this)?;
    if ctx.live() {
        ctx.warn_once("makeXRCompatible");
    }
    let realm = cx.realm();
    let error = b::dom_exception::create(
        cx.rt,
        realm,
        g::DOM_EXCEPTION,
        "InvalidStateError",
        "swb has no WebXR.",
    )?;
    b::convert::rejected_promise(cx.rt, realm, error.into())
}

// ----- State -----

pub(crate) fn enable(cx: &mut Cx<'_>, this: Platform, cap: u32) -> b::Result<()> {
    ctx(cx, this)?.set_capability(cap, true);
    Ok(())
}

pub(crate) fn disable(cx: &mut Cx<'_>, this: Platform, cap: u32) -> b::Result<()> {
    ctx(cx, this)?.set_capability(cap, false);
    Ok(())
}

pub(crate) fn is_enabled(cx: &mut Cx<'_>, this: Platform, cap: u32) -> b::Result<bool> {
    Ok(ctx(cx, this)?.is_enabled(cap))
}

pub(crate) fn blend_func(
    cx: &mut Cx<'_>,
    this: Platform,
    sfactor: u32,
    dfactor: u32,
) -> b::Result<()> {
    ctx(cx, this)?.blend_func(sfactor, dfactor);
    Ok(())
}

pub(crate) fn depth_mask(cx: &mut Cx<'_>, this: Platform, flag: bool) -> b::Result<()> {
    ctx(cx, this)?.depth_mask(flag);
    Ok(())
}

pub(crate) fn viewport(
    cx: &mut Cx<'_>,
    this: Platform,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> b::Result<()> {
    ctx(cx, this)?.viewport(x, y, width, height);
    Ok(())
}

pub(crate) fn clear(cx: &mut Cx<'_>, this: Platform, mask: u32) -> b::Result<()> {
    ctx(cx, this)?.clear(mask);
    Ok(())
}

// ----- Buffers -----

pub(crate) fn create_buffer(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    let ctx = ctx(cx, this)?;
    let key = ctx.key();
    let Some(id) = ctx.create_buffer() else {
        return invalidated(cx, g::WEB_GL_BUFFER);
    };
    let object = new_object(cx, g::WEB_GL_BUFFER, ObjectRef { context: key, id })?;
    data(cx, this)?
        .objects
        .insert((ObjectKind::Buffer, id), object);
    Ok(object)
}

pub(crate) fn delete_buffer(
    cx: &mut Cx<'_>,
    this: Platform,
    buffer: Option<Platform>,
) -> b::Result<()> {
    let object = buffer.map(|b| object_ref(cx.rt, b)).transpose()?;
    let data = data(cx, this)?;
    data.ctx.delete_buffer(object);
    // A vertex array that is not bound keeps a deleted buffer: its object
    // stays while the context has its state.
    let deleted = object
        .filter(|o| o.context == data.ctx.key())
        .map(|o| (ObjectKind::Buffer, o.id));
    super::object_bindings::forget_ended(data, deleted);
    Ok(())
}

pub(crate) fn is_buffer(
    cx: &mut Cx<'_>,
    this: Platform,
    buffer: Option<Platform>,
) -> b::Result<bool> {
    let object = buffer.map(|b| object_ref(cx.rt, b)).transpose()?;
    Ok(ctx(cx, this)?.is_buffer(object))
}

pub(crate) fn bind_buffer(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    buffer: Option<Platform>,
) -> b::Result<()> {
    let object = buffer.map(|b| object_ref(cx.rt, b)).transpose()?;
    let data = data(cx, this)?;
    data.ctx.bind_buffer(target, object);
    super::object_bindings::forget_ended(data, None);
    Ok(())
}

/// `bufferData(target, size, usage)`.
pub(crate) fn buffer_data_1(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    size: i64,
    usage: u32,
) -> b::Result<()> {
    ctx(cx, this)?.buffer_data(target, BufferInput::Size(size), usage);
    Ok(())
}

/// `bufferData(target, srcData, usage)` with a buffer or a view, or `null`.
pub(crate) fn buffer_data_2(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    src_data: Option<Gc<Object>>,
    usage: u32,
) -> b::Result<()> {
    let bytes = match src_data {
        Some(object) => {
            let (buffer, offset, length) = crate::text_codec::byte_range(cx.rt, object)?;
            Some(cx.rt.buffer_range(buffer, offset, length)?)
        }
        None => None,
    };
    let input = bytes
        .as_deref()
        .map_or(BufferInput::Null, BufferInput::Bytes);
    ctx(cx, this)?.buffer_data(target, input, usage);
    Ok(())
}

/// `bufferData(target, srcData, usage, srcOffset, length)` (WebGL 2
/// §5.14.5): `srcOffset` and `length` count elements of the view; a
/// `length` of 0 takes the rest.
pub(crate) fn buffer_data_3(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    src_data: Gc<Object>,
    usage: u32,
    src_offset: u64,
    length: u32,
) -> b::Result<()> {
    let range = view_range(cx.rt, src_data, src_offset, length)?;
    let bytes = match range {
        Some((buffer, start, len)) => Some(cx.rt.buffer_range(buffer, start, len)?),
        None => None,
    };
    let input = bytes
        .as_deref()
        .map_or(BufferInput::OutOfRange, BufferInput::Bytes);
    ctx(cx, this)?.buffer_data(target, input, usage);
    Ok(())
}

/// The bytes of `length` elements of a view from element `offset` (all
/// after `offset` for a length of 0): the buffer, the start and the length
/// in bytes, or `None` past the end of the view.
pub(super) fn view_range(
    rt: &mut Runtime,
    view: Gc<Object>,
    offset: u64,
    length: u32,
) -> b::Result<Option<(Gc<Object>, usize, usize)>> {
    let element = match rt.slots_of(view)? {
        Slots::View { element, .. } => element_size(element),
        _ => return Err(Exception::NotOfType("ArrayBufferView".into())),
    };
    let (buffer, start, bytes) = crate::text_codec::byte_range(rt, view)?;
    let count = (bytes / element) as u64;
    if offset > count {
        return Ok(None);
    }
    let take = if length == 0 {
        count - offset
    } else {
        u64::from(length)
    };
    if offset + take > count {
        return Ok(None);
    }
    let (Ok(first), Ok(take)) = (usize::try_from(offset), usize::try_from(take)) else {
        return Ok(None);
    };
    Ok(Some((buffer, start + first * element, take * element)))
}

/// The bytes of an element of a view (1 for a `DataView`).
pub(super) fn element_size(element: Option<&str>) -> usize {
    match element {
        Some("Int16" | "Uint16" | "Float16") => 2,
        Some("Int32" | "Uint32" | "Float32") => 4,
        Some("Float64" | "BigInt64" | "BigUint64") => 8,
        _ => 1,
    }
}

pub(crate) fn get_buffer_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    pname: u32,
) -> b::Result<Value> {
    let param = ctx(cx, this)?.buffer_parameter(target, pname);
    param_value(cx, this, param)
}

// ----- Vertex attributes -----

pub(crate) fn enable_vertex_attrib_array(
    cx: &mut Cx<'_>,
    this: Platform,
    index: u32,
) -> b::Result<()> {
    ctx(cx, this)?.set_attrib_array(index, true);
    Ok(())
}

pub(crate) fn disable_vertex_attrib_array(
    cx: &mut Cx<'_>,
    this: Platform,
    index: u32,
) -> b::Result<()> {
    ctx(cx, this)?.set_attrib_array(index, false);
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    reason = "the arguments of vertexAttribPointer"
)]
pub(crate) fn vertex_attrib_pointer(
    cx: &mut Cx<'_>,
    this: Platform,
    index: u32,
    size: i32,
    type_: u32,
    normalized: bool,
    stride: i32,
    offset: i64,
) -> b::Result<()> {
    let data = data(cx, this)?;
    data.ctx
        .vertex_attrib_pointer(index, size, type_, normalized, stride, offset, false);
    super::object_bindings::forget_ended(data, None);
    Ok(())
}

pub(crate) fn get_vertex_attrib(
    cx: &mut Cx<'_>,
    this: Platform,
    index: u32,
    pname: u32,
) -> b::Result<Value> {
    let param = ctx(cx, this)?.vertex_attrib(index, pname);
    param_value(cx, this, param)
}

pub(crate) fn get_vertex_attrib_offset(
    cx: &mut Cx<'_>,
    this: Platform,
    index: u32,
    pname: u32,
) -> b::Result<i64> {
    Ok(ctx(cx, this)?.vertex_attrib_offset(index, pname))
}

// ----- Textures, framebuffers and draws -----

pub(crate) fn active_texture(cx: &mut Cx<'_>, this: Platform, texture: u32) -> b::Result<()> {
    ctx(cx, this)?.active_texture(texture);
    Ok(())
}

pub(crate) fn tex_storage_2d(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    levels: i32,
    format: u32,
    width: i32,
    height: i32,
) -> b::Result<()> {
    ctx(cx, this)?.tex_storage_2d(target, levels, format, width, height);
    Ok(())
}

pub(crate) fn tex_storage_3d(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    levels: i32,
    format: u32,
    size: [i32; 3],
) -> b::Result<()> {
    ctx(cx, this)?.tex_storage_3d(target, levels, format, size);
    Ok(())
}

/// `texParameteri` and `texParameterf`.
pub(crate) fn tex_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    pname: u32,
    value: f64,
    float: bool,
) -> b::Result<()> {
    ctx(cx, this)?.tex_parameter(target, pname, value, float);
    Ok(())
}

pub(crate) fn get_tex_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    pname: u32,
) -> b::Result<Value> {
    let param = ctx(cx, this)?.tex_parameter_value(target, pname);
    param_value(cx, this, param)
}

pub(crate) fn generate_mipmap(cx: &mut Cx<'_>, this: Platform, target: u32) -> b::Result<()> {
    ctx(cx, this)?.generate_mipmap(target);
    Ok(())
}

pub(crate) fn pixel_storei(
    cx: &mut Cx<'_>,
    this: Platform,
    pname: u32,
    param: i32,
) -> b::Result<()> {
    ctx(cx, this)?.pixel_store(pname, param);
    Ok(())
}

pub(crate) fn check_framebuffer_status(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
) -> b::Result<u32> {
    Ok(ctx(cx, this)?.check_framebuffer_status(target))
}

pub(crate) fn draw_buffers(cx: &mut Cx<'_>, this: Platform, buffers: &[u32]) -> b::Result<()> {
    ctx(cx, this)?.draw_buffers(buffers);
    Ok(())
}

pub(crate) fn read_buffer(cx: &mut Cx<'_>, this: Platform, source: u32) -> b::Result<()> {
    ctx(cx, this)?.read_buffer(source);
    Ok(())
}

pub(crate) fn draw_arrays(
    cx: &mut Cx<'_>,
    this: Platform,
    mode: u32,
    first: i32,
    count: i32,
) -> b::Result<()> {
    ctx(cx, this)?.draw_arrays(mode, first, count);
    Ok(())
}

pub(crate) fn draw_elements(
    cx: &mut Cx<'_>,
    this: Platform,
    mode: u32,
    count: i32,
    kind: u32,
    offset: i64,
) -> b::Result<()> {
    ctx(cx, this)?.draw_elements(mode, count, kind, offset);
    Ok(())
}

/// `vertexAttribIPointer`.
pub(crate) fn vertex_attrib_i_pointer(
    cx: &mut Cx<'_>,
    this: Platform,
    index: u32,
    (size, type_): (i32, u32),
    stride: i32,
    offset: i64,
) -> b::Result<()> {
    let data = data(cx, this)?;
    data.ctx
        .vertex_attrib_pointer(index, size, type_, false, stride, offset, true);
    super::object_bindings::forget_ended(data, None);
    Ok(())
}
