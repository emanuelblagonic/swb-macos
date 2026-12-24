//! The members of `WebGL2RenderingContext` for transform feedback (ADR
//! 0181 section 4): the conversions between the script's values and
//! [`Context`](super::context::Context); `members.rs` calls them from the
//! trait of the generated glue. A `WebGLTransformFeedback` is kept in the
//! context's data by id (`getParameter(TRANSFORM_FEEDBACK_BINDING)`
//! returns it).

use swb_js::{Gc, Object, Value};

use super::bindings::{ctx, object_ref, param_value};
use super::context::ObjectKind;
use super::object_bindings::{active_info, made, optional};
use super::transform_feedback::TRANSFORM_FEEDBACK_BUFFER;
use crate::bindings::{self as b, Cx, Platform};

pub(crate) fn create(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    let id = ctx(cx, this)?.create_transform_feedback();
    made(cx, this, ObjectKind::TransformFeedback, id)
}

pub(crate) fn bind(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    object: Option<Platform>,
) -> b::Result<()> {
    let object = optional(cx.rt, object)?;
    ctx(cx, this)?.bind_transform_feedback(target, object);
    Ok(())
}

pub(crate) fn begin(cx: &mut Cx<'_>, this: Platform, mode: u32) -> b::Result<()> {
    ctx(cx, this)?.begin_transform_feedback(mode);
    Ok(())
}

pub(crate) fn end(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
    ctx(cx, this)?.end_transform_feedback();
    Ok(())
}

/// `pauseTransformFeedback` and, with `resume`, `resumeTransformFeedback`.
pub(crate) fn pause(cx: &mut Cx<'_>, this: Platform, resume: bool) -> b::Result<()> {
    ctx(cx, this)?.pause_transform_feedback(resume);
    Ok(())
}

pub(crate) fn varyings(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    names: Vec<String>,
    mode: u32,
) -> b::Result<()> {
    let program = object_ref(cx.rt, program)?;
    ctx(cx, this)?.transform_feedback_varyings(program, names, mode);
    Ok(())
}

pub(crate) fn get_varying(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    index: u32,
) -> b::Result<Option<Gc<Object>>> {
    let program = object_ref(cx.rt, program)?;
    let entry = ctx(cx, this)?.transform_feedback_varying(program, index);
    active_info(cx, entry)
}

/// The target of `bindBufferBase` and `bindBufferRange` that this module
/// does not handle.
const UNIFORM_BUFFER: u32 = 0x8A11;
/// The names of `getIndexedParameter` that this module does not handle:
/// `UNIFORM_BUFFER_BINDING`, `UNIFORM_BUFFER_START` and
/// `UNIFORM_BUFFER_SIZE`.
const UNIFORM_NAMES: std::ops::RangeInclusive<u32> = 0x8A28..=0x8A2A;

/// `bindBufferBase` and `bindBufferRange` (`range`: the offset and the
/// size) with the target `TRANSFORM_FEEDBACK_BUFFER`; false for
/// `UNIFORM_BUFFER`, which the caller handles. Another target is
/// `INVALID_ENUM`.
pub(crate) fn bind_buffer(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    index: u32,
    buffer: Option<Platform>,
    range: Option<(i64, i64)>,
) -> b::Result<bool> {
    if target == UNIFORM_BUFFER {
        return Ok(false);
    }
    let buffer = optional(cx.rt, buffer)?;
    if target != TRANSFORM_FEEDBACK_BUFFER {
        ctx(cx, this)?.indexed_target_unknown();
        return Ok(true);
    }
    ctx(cx, this)?.feedback_bind_buffer(index, buffer, range);
    Ok(true)
}

/// `getIndexedParameter` of the transform feedback names; `None` for the
/// names of the uniform buffers, which the caller handles. Another name
/// is `INVALID_ENUM`, with `null`.
pub(crate) fn get_indexed_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    index: u32,
) -> b::Result<Option<Value>> {
    if UNIFORM_NAMES.contains(&target) {
        return Ok(None);
    }
    let Some(param) = ctx(cx, this)?.feedback_indexed_parameter(target, index) else {
        ctx(cx, this)?.indexed_target_unknown();
        return Ok(Some(Value::Null));
    };
    param_value(cx, this, param).map(Some)
}
