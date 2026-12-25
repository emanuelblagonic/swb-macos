//! The members of `WebGL2RenderingContext` for shaders and
//! programs, uniforms, vertex arrays, the list forms of the vertex
//! attributes and of `clearBuffer*`, and the buffer ranges. The conversions
//! between the script's values and [`Context`]; `members.rs` calls them
//! from the trait of the generated glue. The list arguments are in
//! `list_bindings.rs`, the framebuffers and renderbuffers in
//! `framebuffer_bindings.rs`.
//!
//! The script objects of the context's shaders, programs, textures and
//! framebuffers are kept in [`ContextData`] by id, so that a query returns
//! the object that `create*` made. A `WebGLUniformLocation` is a new object
//! at each `getUniformLocation` (ADR 0060 section 3, measured).

use swb_js::{ClassId, Gc, GenericData, Object, Runtime, Slots, Tracer, Value};

use super::ActiveInfo;
use super::bindings::{ContextData, ctx, data, invalidated, new_object, object_ref, param_value};
use super::buffers::{ReadInto, SubData};
use super::context::{Context, ObjectKind, ObjectRef};
use super::list_bindings::{Listed, float_list, int_list, list_bounds, uint_list};
use super::programs::{ActiveEntry, Location};
use super::state::ClearInput;
use super::uniforms::{Form, UniformData};
use super::vertex::AttribInput;
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types as t;

/// The data of a `WebGLUniformLocation`.
#[derive(Debug)]
pub(crate) struct LocationData {
    pub(crate) location: Location,
}

impl GenericData for LocationData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        0
    }
}

/// The class of the script objects of a kind.
fn class(kind: ObjectKind) -> ClassId {
    match kind {
        ObjectKind::Buffer => g::WEB_GL_BUFFER,
        ObjectKind::Shader => g::WEB_GL_SHADER,
        ObjectKind::Program => g::WEB_GL_PROGRAM,
        ObjectKind::Texture => g::WEB_GL_TEXTURE,
        ObjectKind::Framebuffer => g::WEB_GL_FRAMEBUFFER,
        ObjectKind::VertexArray => g::WEB_GL_VERTEX_ARRAY_OBJECT,
        ObjectKind::Sampler => g::WEB_GL_SAMPLER,
        ObjectKind::Renderbuffer => g::WEB_GL_RENDERBUFFER,
        ObjectKind::Query => g::WEB_GL_QUERY,
        ObjectKind::TransformFeedback => g::WEB_GL_TRANSFORM_FEEDBACK,
    }
}

/// A new object of `kind` for `id` (an invalidated one for `None`), kept
/// in the context's data.
pub(super) fn made(
    cx: &mut Cx<'_>,
    this: Platform,
    kind: ObjectKind,
    id: Option<u32>,
) -> b::Result<Gc<Object>> {
    let key = data(cx, this)?.ctx.key();
    // A vertex array object of WebGL 1 is of the extension's interface.
    let class = match kind {
        ObjectKind::VertexArray if data(cx, this)?.ctx.webgl1() => {
            g::WEB_GL_VERTEX_ARRAY_OBJECT_OES
        }
        _ => class(kind),
    };
    let Some(id) = id else {
        return invalidated(cx, class);
    };
    let object = new_object(cx, class, ObjectRef { context: key, id })?;
    data(cx, this)?.objects.insert((kind, id), object);
    Ok(object)
}

/// True if the context no longer has the state of the object.
fn ended(data: &ContextData, (kind, id): (ObjectKind, u32)) -> bool {
    let shadow = &data.ctx.shadow;
    match kind {
        ObjectKind::Buffer => !shadow.buffers.contains_key(&id),
        ObjectKind::VertexArray => !shadow.vertex.arrays.contains_key(&id),
        ObjectKind::Sampler => !shadow.samplers.objects.contains_key(&id),
        ObjectKind::Shader => !shadow.programs.shaders.contains_key(&id),
        ObjectKind::Program => !shadow.programs.programs.contains_key(&id),
        ObjectKind::Texture => !shadow.textures.textures.contains_key(&id),
        ObjectKind::Framebuffer => !shadow.framebuffers.framebuffers.contains_key(&id),
        ObjectKind::Renderbuffer => !shadow.renderbuffers.objects.contains_key(&id),
        ObjectKind::Query => !shadow.queries.objects.contains_key(&id),
        ObjectKind::TransformFeedback => !shadow.feedback.has(id),
    }
}

/// Drops the script objects whose state the context dropped. Only an
/// object that the script deleted can end, so this looks at the pending
/// ones and at `deleted`, the object of a delete that just ran: the cost
/// does not grow with the number of live objects.
pub(super) fn forget_ended(data: &mut ContextData, deleted: Option<(ObjectKind, u32)>) {
    if let Some(key) = deleted {
        data.pending.insert(key);
    }
    let gone: Vec<_> = data
        .pending
        .iter()
        .copied()
        .filter(|&key| ended(data, key))
        .collect();
    for key in gone {
        data.pending.remove(&key);
        data.objects.remove(&key);
    }
}

/// Runs `f` on the context and the object arguments.
pub(super) fn with<R>(
    cx: &mut Cx<'_>,
    this: Platform,
    objects: &[Platform],
    f: impl FnOnce(&mut Context, &[ObjectRef]) -> R,
) -> b::Result<R> {
    let refs = objects
        .iter()
        .map(|o| object_ref(cx.rt, *o))
        .collect::<b::Result<Vec<_>>>()?;
    Ok(f(ctx(cx, this)?, &refs))
}

pub(super) fn optional(rt: &Runtime, object: Option<Platform>) -> b::Result<Option<ObjectRef>> {
    object.map(|o| object_ref(rt, o)).transpose()
}

// ----- Shaders and programs -----

pub(crate) fn create_shader(
    cx: &mut Cx<'_>,
    this: Platform,
    kind: u32,
) -> b::Result<Option<Gc<Object>>> {
    match ctx(cx, this)?.create_shader(kind) {
        Err(()) => Ok(None),
        Ok(id) => made(cx, this, ObjectKind::Shader, id).map(Some),
    }
}

pub(crate) fn create_program(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    let id = ctx(cx, this)?.create_program();
    made(cx, this, ObjectKind::Program, id)
}

pub(crate) fn shader_source(
    cx: &mut Cx<'_>,
    this: Platform,
    shader: Platform,
    source: String,
) -> b::Result<()> {
    with(cx, this, &[shader], |gl, o| gl.shader_source(o[0], source))
}

pub(crate) fn compile_shader(cx: &mut Cx<'_>, this: Platform, shader: Platform) -> b::Result<()> {
    with(cx, this, &[shader], |gl, o| gl.compile_shader(o[0]))
}

pub(crate) fn get_shader_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    shader: Platform,
    pname: u32,
) -> b::Result<Value> {
    let param = with(cx, this, &[shader], |gl, o| {
        gl.shader_parameter(o[0], pname)
    })?;
    param_value(cx, this, param)
}

pub(crate) fn get_shader_info_log(
    cx: &mut Cx<'_>,
    this: Platform,
    shader: Platform,
) -> b::Result<Option<String>> {
    with(cx, this, &[shader], |gl, o| gl.shader_info_log(o[0]))
}

pub(crate) fn get_shader_source(
    cx: &mut Cx<'_>,
    this: Platform,
    shader: Platform,
) -> b::Result<Option<String>> {
    with(cx, this, &[shader], |gl, o| gl.shader_source_text(o[0]))
}

/// `deleteShader`, `deleteProgram`, `deleteTexture`, `deleteFramebuffer`.
pub(crate) fn delete(
    cx: &mut Cx<'_>,
    this: Platform,
    object: Option<Platform>,
    kind: ObjectKind,
) -> b::Result<()> {
    let object = optional(cx.rt, object)?;
    let data = data(cx, this)?;
    let key = data.ctx.key();
    let deleted = object.filter(|o| o.context == key).map(|o| (kind, o.id));
    match kind {
        ObjectKind::Shader => data.ctx.delete_shader(object),
        ObjectKind::Program => data.ctx.delete_program(object),
        ObjectKind::Texture => data.ctx.delete_texture(object),
        ObjectKind::Framebuffer => data.ctx.delete_framebuffer(object),
        ObjectKind::Buffer => data.ctx.delete_buffer(object),
        ObjectKind::VertexArray => data.ctx.delete_vertex_array(object),
        ObjectKind::Sampler => data.ctx.delete_sampler(object),
        ObjectKind::Renderbuffer => data.ctx.delete_renderbuffer(object),
        ObjectKind::Query => data.ctx.delete_query(object),
        ObjectKind::TransformFeedback => data.ctx.delete_transform_feedback(object),
    }
    forget_ended(data, deleted);
    Ok(())
}

/// `isShader`, `isProgram`, `isTexture`, `isFramebuffer`.
pub(crate) fn is(
    cx: &mut Cx<'_>,
    this: Platform,
    object: Option<Platform>,
    kind: ObjectKind,
) -> b::Result<bool> {
    let object = optional(cx.rt, object)?;
    let gl = ctx(cx, this)?;
    Ok(match kind {
        ObjectKind::Shader => gl.is_shader(object),
        ObjectKind::Program => gl.is_program(object),
        ObjectKind::Texture => gl.is_texture(object),
        ObjectKind::Framebuffer => gl.is_framebuffer(object),
        ObjectKind::Buffer => gl.is_buffer(object),
        ObjectKind::VertexArray => gl.is_vertex_array(object),
        ObjectKind::Sampler => gl.is_sampler(object),
        ObjectKind::Renderbuffer => gl.is_renderbuffer(object),
        ObjectKind::Query => gl.is_query(object),
        ObjectKind::TransformFeedback => gl.is_transform_feedback(object),
    })
}

pub(crate) fn attach_shader(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    shader: Platform,
) -> b::Result<()> {
    with(cx, this, &[program, shader], |gl, o| {
        gl.attach_shader(o[0], o[1]);
    })
}

pub(crate) fn detach_shader(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    shader: Platform,
) -> b::Result<()> {
    with(cx, this, &[program, shader], |gl, o| {
        gl.detach_shader(o[0], o[1]);
    })?;
    forget_ended(data(cx, this)?, None);
    Ok(())
}

pub(crate) fn bind_attrib_location(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    index: u32,
    name: &str,
) -> b::Result<()> {
    with(cx, this, &[program], |gl, o| {
        gl.bind_attrib_location(o[0], index, name);
    })
}

pub(crate) fn link_program(cx: &mut Cx<'_>, this: Platform, program: Platform) -> b::Result<()> {
    with(cx, this, &[program], |gl, o| gl.link_program(o[0]))
}

pub(crate) fn use_program(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Option<Platform>,
) -> b::Result<()> {
    let object = optional(cx.rt, program)?;
    let data = data(cx, this)?;
    data.ctx.use_program(object);
    forget_ended(data, None);
    Ok(())
}

pub(crate) fn validate_program(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
) -> b::Result<()> {
    with(cx, this, &[program], |gl, o| gl.validate_program(o[0]))
}

pub(crate) fn get_program_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    pname: u32,
) -> b::Result<Value> {
    let param = with(cx, this, &[program], |gl, o| {
        gl.program_parameter(o[0], pname)
    })?;
    param_value(cx, this, param)
}

pub(crate) fn get_program_info_log(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
) -> b::Result<Option<String>> {
    with(cx, this, &[program], |gl, o| gl.program_info_log(o[0]))
}

pub(crate) fn get_attached_shaders(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
) -> b::Result<Option<Vec<Gc<Object>>>> {
    let Some(ids) = with(cx, this, &[program], |gl, o| gl.attached_shaders(o[0]))? else {
        return Ok(None);
    };
    let data = data(cx, this)?;
    Ok(Some(
        ids.iter()
            .filter_map(|id| data.objects.get(&(ObjectKind::Shader, *id)).copied())
            .collect(),
    ))
}

pub(crate) fn get_attrib_location(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    name: &str,
) -> b::Result<i32> {
    with(cx, this, &[program], |gl, o| gl.attrib_location(o[0], name))
}

pub(crate) fn get_frag_data_location(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    name: &str,
) -> b::Result<i32> {
    with(cx, this, &[program], |gl, o| {
        gl.frag_data_location(o[0], name)
    })
}

pub(crate) fn get_uniform_location(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    name: &str,
) -> b::Result<Option<Gc<Object>>> {
    let Some(location) = with(cx, this, &[program], |gl, o| {
        gl.uniform_location(o[0], name)
    })?
    else {
        return Ok(None);
    };
    let realm = cx.realm();
    let data = cx.rt.alloc_host_data(LocationData { location })?;
    Ok(Some(cx.rt.new_host_object(
        realm,
        g::WEB_GL_UNIFORM_LOCATION,
        data,
    )?))
}

/// The location of a `WebGLUniformLocation` argument.
fn location_of(rt: &Runtime, location: Option<Platform>) -> b::Result<Option<Location>> {
    location
        .map(|l| Ok(b::glue::generic_data::<LocationData>(rt, l)?.location))
        .transpose()
}

/// A new `WebGLActiveInfo`.
pub(super) fn active_info(
    cx: &mut Cx<'_>,
    entry: Option<ActiveEntry>,
) -> b::Result<Option<Gc<Object>>> {
    let Some(entry) = entry else { return Ok(None) };
    let realm = cx.realm();
    let data = cx.rt.alloc_host_data(ActiveInfo {
        size: entry.size,
        kind: entry.kind,
        name: entry.name,
    })?;
    Ok(Some(cx.rt.new_host_object(
        realm,
        g::WEB_GL_ACTIVE_INFO,
        data,
    )?))
}

pub(crate) fn get_active_uniform(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    index: u32,
) -> b::Result<Option<Gc<Object>>> {
    let entry = with(cx, this, &[program], |gl, o| gl.active_uniform(o[0], index))?;
    active_info(cx, entry)
}

pub(crate) fn get_active_attrib(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    index: u32,
) -> b::Result<Option<Gc<Object>>> {
    let entry = with(cx, this, &[program], |gl, o| gl.active_attrib(o[0], index))?;
    active_info(cx, entry)
}

pub(crate) fn get_uniform(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    location: Platform,
) -> b::Result<Value> {
    let location = location_of(cx.rt, Some(location))?;
    let param = with(cx, this, &[program], |gl, o| match location {
        Some(l) => gl.get_uniform(o[0], l),
        None => super::context::Param::Null,
    })?;
    param_value(cx, this, param)
}

// ----- Uniforms -----

/// `uniform{n}{f,i,ui}` and their `v` forms, and `uniformMatrix*`.
pub(crate) fn uniform(
    cx: &mut Cx<'_>,
    this: Platform,
    location: Option<Platform>,
    form: Form,
    values: Option<UniformData>,
) -> b::Result<()> {
    let location = location_of(cx.rt, location)?;
    ctx(cx, this)?.uniform(location, form, values);
    Ok(())
}

/// The call of a `v` form: the context takes the values that the uniform
/// can hold, and the length of the list for its checks.
fn uniform_list<T>(
    cx: &mut Cx<'_>,
    this: Platform,
    location: Option<Platform>,
    form: Form,
    list: impl FnOnce(&mut Runtime, usize) -> b::Result<Listed<T>>,
    wrap: fn(Vec<T>) -> UniformData,
) -> b::Result<()> {
    let location = location_of(cx.rt, location)?;
    let cap = ctx(cx, this)?.uniform_cap(location);
    let listed = list(cx.rt, cap)?;
    let (values, total) = match listed {
        Some((values, total)) => (Some(wrap(values)), total),
        None => (None, 0),
    };
    ctx(cx, this)?.uniform_list(location, form, values, total);
    Ok(())
}

/// The `v` forms with a `Float32List`.
pub(crate) fn uniform_fv(
    cx: &mut Cx<'_>,
    this: Platform,
    location: Option<Platform>,
    form: Form,
    list: t::ObjectOrUnrestrictedFloatSequence,
    range: (u64, u32),
) -> b::Result<()> {
    let read = |rt: &mut Runtime, cap| float_list(rt, list, range, cap);
    uniform_list(cx, this, location, form, read, UniformData::Float)
}

/// The `v` forms with an `Int32List`.
pub(crate) fn uniform_iv(
    cx: &mut Cx<'_>,
    this: Platform,
    location: Option<Platform>,
    n: u8,
    list: t::ObjectOrLongSequence,
    range: (u64, u32),
) -> b::Result<()> {
    let read = |rt: &mut Runtime, cap| int_list(rt, list, range, cap);
    uniform_list(cx, this, location, Form::Vector(n), read, UniformData::Int)
}

/// The `v` forms with a `Uint32List`.
pub(crate) fn uniform_uiv(
    cx: &mut Cx<'_>,
    this: Platform,
    location: Option<Platform>,
    n: u8,
    list: t::ObjectOrUnsignedLongSequence,
    range: (u64, u32),
) -> b::Result<()> {
    let read = |rt: &mut Runtime, cap| uint_list(rt, list, range, cap);
    uniform_list(cx, this, location, Form::Vector(n), read, UniformData::Uint)
}

// ----- Vertex attributes, clearBuffer, buffer ranges -----

/// `vertexAttrib{n}fv`.
pub(crate) fn vertex_attrib_fv(
    cx: &mut Cx<'_>,
    this: Platform,
    index: u32,
    n: usize,
    values: t::ObjectOrUnrestrictedFloatSequence,
) -> b::Result<()> {
    let listed = float_list(cx.rt, values, (0, 0), 4)?;
    let values = listed.map(|(v, _)| v).unwrap_or_default();
    ctx(cx, this)?.vertex_attrib_value(index, AttribInput::Float(values, n));
    Ok(())
}

/// `vertexAttribI4iv`.
pub(crate) fn vertex_attrib_iv(
    cx: &mut Cx<'_>,
    this: Platform,
    index: u32,
    values: t::ObjectOrLongSequence,
) -> b::Result<()> {
    let listed = int_list(cx.rt, values, (0, 0), 4)?;
    let values = listed.map(|(v, _)| v).unwrap_or_default();
    ctx(cx, this)?.vertex_attrib_value(index, AttribInput::Int(values));
    Ok(())
}

/// `vertexAttribI4uiv`.
pub(crate) fn vertex_attrib_uiv(
    cx: &mut Cx<'_>,
    this: Platform,
    index: u32,
    values: t::ObjectOrUnsignedLongSequence,
) -> b::Result<()> {
    let listed = uint_list(cx.rt, values, (0, 0), 4)?;
    let values = listed.map(|(v, _)| v).unwrap_or_default();
    ctx(cx, this)?.vertex_attrib_value(index, AttribInput::Uint(values));
    Ok(())
}

/// `clearBufferfv`: the values from `srcOffset`.
pub(crate) fn clear_buffer_fv(
    cx: &mut Cx<'_>,
    this: Platform,
    (buffer, drawbuffer): (u32, i32),
    values: t::ObjectOrUnrestrictedFloatSequence,
    src_offset: u64,
) -> b::Result<()> {
    let listed = float_list(cx.rt, values, (src_offset, 0), 4)?;
    let input = ClearInput::Float(listed.map(|(v, _)| v));
    ctx(cx, this)?.clear_buffer(buffer, drawbuffer, input);
    Ok(())
}

/// `clearBufferiv`.
pub(crate) fn clear_buffer_iv(
    cx: &mut Cx<'_>,
    this: Platform,
    (buffer, drawbuffer): (u32, i32),
    values: t::ObjectOrLongSequence,
    src_offset: u64,
) -> b::Result<()> {
    let listed = int_list(cx.rt, values, (src_offset, 0), 4)?;
    let input = ClearInput::Int(listed.map(|(v, _)| v));
    ctx(cx, this)?.clear_buffer(buffer, drawbuffer, input);
    Ok(())
}

/// `clearBufferuiv`.
pub(crate) fn clear_buffer_uiv(
    cx: &mut Cx<'_>,
    this: Platform,
    (buffer, drawbuffer): (u32, i32),
    values: t::ObjectOrUnsignedLongSequence,
    src_offset: u64,
) -> b::Result<()> {
    let listed = uint_list(cx.rt, values, (src_offset, 0), 4)?;
    let input = ClearInput::Uint(listed.map(|(v, _)| v));
    ctx(cx, this)?.clear_buffer(buffer, drawbuffer, input);
    Ok(())
}

/// `bufferSubData(target, dstByteOffset, srcData)`: an `ArrayBuffer` or a
/// view.
pub(crate) fn buffer_sub_data(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    offset: i64,
    source: Gc<Object>,
) -> b::Result<()> {
    let (buffer, start, len) = crate::text_codec::byte_range(cx.rt, source)?;
    let bytes = cx.rt.buffer_range(buffer, start, len)?;
    ctx(cx, this)?.buffer_sub_data(target, offset, SubData::Bytes(&bytes));
    Ok(())
}

/// `bufferSubData(target, dstByteOffset, srcData, srcOffset, length)`: a
/// view; `srcOffset` and `length` count its elements.
pub(crate) fn buffer_sub_data_range(
    cx: &mut Cx<'_>,
    this: Platform,
    (target, offset): (u32, i64),
    source: Gc<Object>,
    (src_offset, length): (u64, u32),
) -> b::Result<()> {
    let range = super::bindings::view_range(cx.rt, source, src_offset, length)?;
    let bytes = match range {
        Some((buffer, start, len)) => Some(cx.rt.buffer_range(buffer, start, len)?),
        None => None,
    };
    let input = bytes.as_deref().map_or(SubData::OutOfRange, SubData::Bytes);
    ctx(cx, this)?.buffer_sub_data(target, offset, input);
    Ok(())
}

/// `getBufferSubData(target, srcByteOffset, dstBuffer, dstOffset,
/// length)`: a view; `dstOffset` and `length` (0: the rest) count its
/// elements. The bytes go into the view's buffer.
pub(crate) fn get_buffer_sub_data(
    cx: &mut Cx<'_>,
    this: Platform,
    (target, src_offset): (u32, i64),
    view: Gc<Object>,
    (dst_offset, length): (u64, u32),
) -> b::Result<()> {
    let Slots::View { element, .. } = cx.rt.slots_of(view)? else {
        return Err(Exception::NotOfType("ArrayBufferView".into()));
    };
    let size = super::bindings::element_size(element);
    let (buffer, start, bytes) = crate::text_codec::byte_range(cx.rt, view)?;
    let place = list_bounds(bytes / size, dst_offset, length);
    let into = match place {
        Some((_, count)) => ReadInto::Bytes(count * size),
        None => ReadInto::OutOfRange,
    };
    let read = ctx(cx, this)?.get_buffer_sub_data(target, src_offset, into);
    if let (Some(read), Some((first, _))) = (read, place) {
        cx.rt
            .write_buffer_bytes(buffer, start + first * size, &read)?;
    }
    Ok(())
}

// ----- Vertex array objects -----

pub(crate) fn create_vertex_array(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    let id = ctx(cx, this)?.create_vertex_array();
    made(cx, this, ObjectKind::VertexArray, id)
}

pub(crate) fn bind_vertex_array(
    cx: &mut Cx<'_>,
    this: Platform,
    array: Option<Platform>,
) -> b::Result<()> {
    let object = optional(cx.rt, array)?;
    ctx(cx, this)?.bind_vertex_array(object);
    Ok(())
}

// ----- Uniform indices -----

pub(crate) fn get_uniform_indices(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    names: &[String],
) -> b::Result<Option<Vec<u32>>> {
    with(cx, this, &[program], |gl, o| {
        gl.uniform_indices(o[0], names)
    })
}

pub(crate) fn get_active_uniforms(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    indices: &[u32],
    pname: u32,
) -> b::Result<Value> {
    let param = with(cx, this, &[program], |gl, o| {
        gl.active_uniforms(o[0], indices, pname)
    })?;
    param_value(cx, this, param)
}
