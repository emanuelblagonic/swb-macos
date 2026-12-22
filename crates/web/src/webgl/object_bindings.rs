//! The members of `WebGL2RenderingContext` of step 5a3b (shaders and
//! programs, uniforms, textures, framebuffers and draws) and of step 5b1
//! (the list forms of the vertex attributes and of `clearBuffer*`, the
//! buffer ranges, the vertex array objects). The conversions
//! between the script's values and [`Context`]; `members.rs` calls them
//! from the trait of the generated glue.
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
use super::programs::{ActiveEntry, Location};
use super::reads::ReadDestination;
use super::state::ClearInput;
use super::textures::{PixelSource, Region};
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
    }
}

/// A new object of `kind` for `id` (an invalidated one for `None`), kept
/// in the context's data.
fn made(
    cx: &mut Cx<'_>,
    this: Platform,
    kind: ObjectKind,
    id: Option<u32>,
) -> b::Result<Gc<Object>> {
    let key = data(cx, this)?.ctx.key();
    let Some(id) = id else {
        return invalidated(cx, class(kind));
    };
    let object = new_object(cx, class(kind), ObjectRef { context: key, id })?;
    data(cx, this)?.objects.insert((kind, id), object);
    Ok(object)
}

/// True if the context no longer has the state of the object.
fn ended(data: &ContextData, (kind, id): (ObjectKind, u32)) -> bool {
    let shadow = &data.ctx.shadow;
    match kind {
        ObjectKind::Buffer => !shadow.buffers.contains_key(&id),
        ObjectKind::VertexArray => !shadow.vertex.arrays.contains_key(&id),
        ObjectKind::Shader => !shadow.programs.shaders.contains_key(&id),
        ObjectKind::Program => !shadow.programs.programs.contains_key(&id),
        ObjectKind::Texture => !shadow.textures.textures.contains_key(&id),
        ObjectKind::Framebuffer => !shadow.framebuffers.framebuffers.contains_key(&id),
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
fn with<R>(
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

fn optional(rt: &Runtime, object: Option<Platform>) -> b::Result<Option<ObjectRef>> {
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
fn active_info(cx: &mut Cx<'_>, entry: Option<ActiveEntry>) -> b::Result<Option<Gc<Object>>> {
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

/// The first element and the number of elements of a list argument of
/// `len` elements from `src_offset` for `src_length` elements (0: the
/// rest); `None` past the end (WebGL 2 §5.14.10).
fn list_bounds(len: usize, src_offset: u64, src_length: u32) -> Option<(usize, usize)> {
    let len = len as u64;
    if src_offset > len {
        return None;
    }
    let take = if src_length == 0 {
        len - src_offset
    } else {
        u64::from(src_length)
    };
    if src_offset + take > len {
        return None;
    }
    Some((
        usize::try_from(src_offset).ok()?,
        usize::try_from(take).ok()?,
    ))
}

/// The list values of a list argument: at most `cap` of them, and how many
/// the range holds.
type Listed<T> = Option<(Vec<T>, usize)>;

/// The values of a sequence argument in the range, at most `cap`.
fn sequence_range<T: Clone>(values: &[T], range: (u64, u32), cap: usize) -> Listed<T> {
    let (start, take) = list_bounds(values.len(), range.0, range.1)?;
    let part = values.get(start..start + take.min(cap))?;
    Some((part.to_vec(), take))
}

/// The reader of one element (its bytes) as a number.
type ElementReader = fn(&[u8]) -> f64;

/// The size and the reader of a typed array's elements as numbers.
fn element_reader(element: &str) -> Option<(usize, ElementReader)> {
    fn le<const N: usize>(b: &[u8]) -> [u8; N] {
        b.try_into().unwrap_or([0; N])
    }
    Some(match element {
        "Int8" => (1, |b| {
            f64::from(b.first().copied().unwrap_or(0).cast_signed())
        }),
        "Uint8" | "Uint8Clamped" => (1, |b| f64::from(b.first().copied().unwrap_or(0))),
        "Int16" => (2, |b| f64::from(i16::from_le_bytes(le(b)))),
        "Uint16" => (2, |b| f64::from(u16::from_le_bytes(le(b)))),
        "Int32" => (4, |b| f64::from(i32::from_le_bytes(le(b)))),
        "Uint32" => (4, |b| f64::from(u32::from_le_bytes(le(b)))),
        "Float32" => (4, |b| f64::from(f32::from_le_bytes(le(b)))),
        "Float64" => (8, |b| f64::from_le_bytes(le(b))),
        // BigInt elements do not convert to numbers.
        _ => return None,
    })
}

/// The values of a list argument that is an object: a typed array, from
/// `range` and at most `cap` values, converted once with `convert` (the
/// range and the cap apply to the view before any copy). The typed array
/// of the IDL type is read as it is; another typed array is iterated as a
/// sequence (Web IDL §3.2.25: it is not of the union's typed array type;
/// Chromium, measured: `uniform3fv` with an `Int32Array` sets the values),
/// so its elements are numbers; other objects are a `TypeError`.
fn view_list<T>(
    rt: &mut Runtime,
    object: Gc<Object>,
    list: &'static str,
    range: (u64, u32),
    cap: usize,
    convert: fn(f64) -> T,
) -> b::Result<Listed<T>> {
    let Slots::View {
        element: Some(element),
        ..
    } = rt.slots_of(object)?
    else {
        return Err(Exception::NotOfType(list.into()));
    };
    let Some((size, read)) = element_reader(element) else {
        return Err(Exception::NotOfType(list.into()));
    };
    let (buffer, offset, length) = crate::text_codec::byte_range(rt, object)?;
    let Some((start, take)) = list_bounds(length / size, range.0, range.1) else {
        return Ok(None);
    };
    let bytes = rt.buffer_range(buffer, offset + start * size, take.min(cap) * size)?;
    let values = bytes.chunks_exact(size).map(|c| convert(read(c))).collect();
    Ok(Some((values, take)))
}

/// Web IDL's `ToInt32`-style wrap of a number (`long`, `unsigned long`).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the modulo of Web IDL §3.2.4"
)]
fn wrap_u32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    x.trunc().rem_euclid(4_294_967_296.0) as u32
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "unrestricted float: the nearest f32"
)]
fn float_list(
    rt: &mut Runtime,
    data: t::ObjectOrUnrestrictedFloatSequence,
    range: (u64, u32),
    cap: usize,
) -> b::Result<Listed<f32>> {
    match data {
        t::ObjectOrUnrestrictedFloatSequence::UnrestrictedFloatSequence(v) => {
            Ok(sequence_range(&v, range, cap))
        }
        t::ObjectOrUnrestrictedFloatSequence::Object(object) => view_list(
            rt,
            object,
            "(Float32Array or sequence<unrestricted float>)",
            range,
            cap,
            |x| x as f32,
        ),
    }
}

fn int_list(
    rt: &mut Runtime,
    data: t::ObjectOrLongSequence,
    range: (u64, u32),
    cap: usize,
) -> b::Result<Listed<i32>> {
    match data {
        t::ObjectOrLongSequence::LongSequence(v) => Ok(sequence_range(&v, range, cap)),
        t::ObjectOrLongSequence::Object(object) => view_list(
            rt,
            object,
            "(Int32Array or sequence<long>)",
            range,
            cap,
            |x| wrap_u32(x).cast_signed(),
        ),
    }
}

fn uint_list(
    rt: &mut Runtime,
    data: t::ObjectOrUnsignedLongSequence,
    range: (u64, u32),
    cap: usize,
) -> b::Result<Listed<u32>> {
    match data {
        t::ObjectOrUnsignedLongSequence::UnsignedLongSequence(v) => {
            Ok(sequence_range(&v, range, cap))
        }
        t::ObjectOrUnsignedLongSequence::Object(object) => view_list(
            rt,
            object,
            "(Uint32Array or sequence<unsigned long>)",
            range,
            cap,
            wrap_u32,
        ),
    }
}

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

// ----- Vertex attributes, clearBuffer, buffer ranges (step 5b1) -----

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

// ----- Textures -----

pub(crate) fn create_texture(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    let id = ctx(cx, this)?.create_texture();
    made(cx, this, ObjectKind::Texture, id)
}

pub(crate) fn bind_texture(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    texture: Option<Platform>,
) -> b::Result<()> {
    let object = optional(cx.rt, texture)?;
    ctx(cx, this)?.bind_texture(target, object);
    Ok(())
}

/// `texSubImage3D` with an `ArrayBufferView` or `null` (`srcOffset` in
/// elements of the view, WebGL 2 §5.14.8).
pub(crate) fn tex_sub_image_3d_view(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    region: Region,
    format_type: (u32, u32),
    src_data: Option<Gc<Object>>,
    src_offset: u64,
) -> b::Result<()> {
    let Some(view) = src_data else {
        ctx(cx, this)?.tex_sub_image_3d(
            target,
            region,
            format_type.0,
            format_type.1,
            PixelSource::Null,
        );
        return Ok(());
    };
    let Slots::View { element, .. } = cx.rt.slots_of(view)? else {
        return Err(Exception::NotOfType("ArrayBufferView".into()));
    };
    let (buffer, start, length) = crate::text_codec::byte_range(cx.rt, view)?;
    let size = super::bindings::element_size(element);
    let skip = usize::try_from(src_offset)
        .ok()
        .and_then(|o| o.checked_mul(size))
        .filter(|&o| o <= length);
    let bytes = match skip {
        Some(skip) => Some(cx.rt.buffer_range(buffer, start + skip, length - skip)?),
        None => None,
    };
    let source = match &bytes {
        Some(bytes) => PixelSource::View { bytes, element },
        None => PixelSource::OutOfRange,
    };
    ctx(cx, this)?.tex_sub_image_3d(target, region, format_type.0, format_type.1, source);
    Ok(())
}

/// `texSubImage3D` with a `TexImageSource`: a 2D canvas or an `ImageData`
/// (with `UNPACK_FLIP_Y_WEBGL` and `UNPACK_PREMULTIPLY_ALPHA_WEBGL`, WebGL 1
/// §5.14.8: the pixels are not premultiplied by default). The other
/// sources follow the not-done rule.
pub(crate) fn tex_sub_image_3d_source(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    region: Region,
    format_type: (u32, u32),
    source: &t::ImageDataOrHTMLImageElementOrHTMLCanvasElementOrHTMLVideoElement,
) -> b::Result<()> {
    use t::ImageDataOrHTMLImageElementOrHTMLCanvasElementOrHTMLVideoElement as Source;
    let (flip, premultiply) = ctx(cx, this)?.unpack_flags();
    // The checks that do not need the pixels run before the source is read
    // and copied (a failing call stays cheap).
    let stateless = |cx: &mut Cx<'_>| -> b::Result<bool> {
        Ok(ctx(cx, this)?
            .tex_sub_image_3d_checks(target, region, format_type, true)
            .is_some())
    };
    let (width, height, mut rgba) = match *source {
        Source::HTMLCanvasElement(node) => {
            if super::has_context(cx.rt, node)? {
                ctx(cx, this)?.not_done("texSubImage3D (a WebGL canvas)");
                return Ok(());
            }
            if !stateless(cx)? {
                return Ok(());
            }
            crate::canvas_2d::canvas_pixels(cx.rt, node, premultiply)?
        }
        Source::ImageData(image) => {
            if !stateless(cx)? {
                return Ok(());
            }
            let Some(pixels) = crate::image_data::pixels_of(cx.rt, image.object)? else {
                return Err(Exception::NotOfType("ImageData".into()));
            };
            let mut bytes = pixels.bytes;
            if premultiply {
                premultiply_in_place(&mut bytes);
            }
            (pixels.width, pixels.height, bytes)
        }
        Source::HTMLImageElement(_) => {
            ctx(cx, this)?.not_done("texSubImage3D (HTMLImageElement)");
            return Ok(());
        }
        Source::HTMLVideoElement(_) => {
            ctx(cx, this)?.not_done("texSubImage3D (HTMLVideoElement)");
            return Ok(());
        }
    };
    if flip {
        flip_rows(&mut rgba, width);
    }
    let source = PixelSource::Image {
        width,
        height,
        rgba,
    };
    ctx(cx, this)?.tex_sub_image_3d(target, region, format_type.0, format_type.1, source);
    Ok(())
}

/// Premultiplies straight RGBA pixels by their alpha (rounded).
fn premultiply_in_place(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        for c in &mut p[..3] {
            *c = ((u32::from(*c) * a + 127) / 255) as u8;
        }
    }
}

/// Reverses the order of the rows of an image `width` pixels wide.
fn flip_rows(rgba: &mut [u8], width: u32) {
    let row = width as usize * 4;
    if row == 0 {
        return;
    }
    let rows = rgba.len() / row;
    for i in 0..rows / 2 {
        let (top, bottom) = rgba.split_at_mut((rows - 1 - i) * row);
        top[i * row..(i + 1) * row].swap_with_slice(&mut bottom[..row]);
    }
}

// ----- Framebuffers -----

/// `readPixels` into a view (M23 step 5a4b): the view's element type and
/// its bytes from `dstOffset` on go to the checks; the rows that the read
/// gives are written into the view's buffer.
pub(crate) fn read_pixels(
    cx: &mut Cx<'_>,
    this: Platform,
    rect: [i32; 4],
    format_type: (u32, u32),
    dst_data: Option<Gc<Object>>,
    dst_offset: u64,
) -> b::Result<()> {
    let mut target = None;
    let destination = match dst_data {
        None => ReadDestination::Null,
        Some(view) => {
            let Slots::View { element, .. } = cx.rt.slots_of(view)? else {
                return Err(Exception::NotOfType("ArrayBufferView".into()));
            };
            let (buffer, start, length) = crate::text_codec::byte_range(cx.rt, view)?;
            let size = super::bindings::element_size(element);
            let skip = usize::try_from(dst_offset)
                .ok()
                .and_then(|o| o.checked_mul(size))
                .filter(|&o| o <= length);
            match skip {
                Some(skip) => {
                    target = Some((buffer, start + skip));
                    ReadDestination::View {
                        element,
                        len: length - skip,
                    }
                }
                None => ReadDestination::OutOfRange,
            }
        }
    };
    let rows = ctx(cx, this)?.read_pixels(rect, format_type.0, format_type.1, destination);
    if let (Some(rows), Some((buffer, at))) = (rows, target) {
        // Each row at its own offset: no copy of the span between them.
        for (offset, bytes) in rows.segments() {
            cx.rt
                .write_buffer_bytes(buffer, at.saturating_add(offset), bytes)?;
        }
    }
    Ok(())
}

pub(crate) fn create_framebuffer(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    let id = ctx(cx, this)?.create_framebuffer();
    made(cx, this, ObjectKind::Framebuffer, id)
}

pub(crate) fn bind_framebuffer(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    framebuffer: Option<Platform>,
) -> b::Result<()> {
    let object = optional(cx.rt, framebuffer)?;
    ctx(cx, this)?.bind_framebuffer(target, object);
    Ok(())
}

pub(crate) fn framebuffer_texture_2d(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    attachment: u32,
    textarget: u32,
    texture: Option<Platform>,
    level: i32,
) -> b::Result<()> {
    let object = optional(cx.rt, texture)?;
    let data = data(cx, this)?;
    data.ctx
        .framebuffer_texture_2d(target, attachment, textarget, object, level);
    forget_ended(data, None);
    Ok(())
}

pub(crate) fn get_framebuffer_attachment_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    attachment: u32,
    pname: u32,
) -> b::Result<Value> {
    let param = ctx(cx, this)?.framebuffer_attachment_parameter(target, attachment, pname);
    param_value(cx, this, param)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_ranges() {
        assert_eq!(list_bounds(4, 0, 0), Some((0, 4)));
        assert_eq!(list_bounds(4, 1, 2), Some((1, 2)));
        assert_eq!(list_bounds(4, 4, 0), Some((4, 0)));
        assert_eq!(list_bounds(4, 5, 0), None);
        assert_eq!(list_bounds(4, 3, 2), None);
        // The cap cuts the values, not the count.
        let v = [1, 2, 3, 4];
        assert_eq!(sequence_range(&v, (0, 0), 2), Some((vec![1, 2], 4)));
        assert_eq!(sequence_range(&v, (1, 2), 8), Some((vec![2, 3], 2)));
    }

    #[test]
    fn flips_and_premultiplies() {
        let mut rgba = vec![1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3];
        flip_rows(&mut rgba, 1);
        assert_eq!(rgba, [3, 3, 3, 3, 2, 2, 2, 2, 1, 1, 1, 1]);
        let mut p = vec![255, 128, 0, 128];
        premultiply_in_place(&mut p);
        assert_eq!(p, [128, 64, 0, 128]);
    }
}
