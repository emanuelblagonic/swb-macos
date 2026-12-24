//! The script side of the uniform buffer members of
//! `WebGL2RenderingContext` (ADR 0180): the conversions of the arguments
//! and the results of `uniform_buffers.rs`.

use swb_js::Value;

use super::bindings::{ctx, object_ref, param_value};
use super::object_bindings::optional;
use crate::bindings::{self as b, Cx, Platform};

pub(crate) fn bind_buffer_base(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    index: u32,
    buffer: Option<Platform>,
) -> b::Result<()> {
    let buffer = optional(cx.rt, buffer)?;
    ctx(cx, this)?.bind_buffer_base(target, index, buffer);
    Ok(())
}

pub(crate) fn bind_buffer_range(
    cx: &mut Cx<'_>,
    this: Platform,
    (target, index): (u32, u32),
    buffer: Option<Platform>,
    (offset, size): (i64, i64),
) -> b::Result<()> {
    let buffer = optional(cx.rt, buffer)?;
    ctx(cx, this)?.bind_buffer_range(target, index, buffer, offset, size);
    Ok(())
}

pub(crate) fn get_indexed_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    index: u32,
) -> b::Result<Value> {
    let param = ctx(cx, this)?.indexed_parameter(target, index);
    param_value(cx, this, param)
}

pub(crate) fn get_uniform_block_index(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    name: &str,
) -> b::Result<u32> {
    let program = object_ref(cx.rt, program)?;
    Ok(ctx(cx, this)?.uniform_block_index(program, name))
}

pub(crate) fn get_active_uniform_block_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    index: u32,
    pname: u32,
) -> b::Result<Value> {
    let program = object_ref(cx.rt, program)?;
    let param = ctx(cx, this)?.active_uniform_block_parameter(program, index, pname);
    param_value(cx, this, param)
}

pub(crate) fn get_active_uniform_block_name(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    index: u32,
) -> b::Result<Option<String>> {
    let program = object_ref(cx.rt, program)?;
    Ok(ctx(cx, this)?.active_uniform_block_name(program, index))
}

pub(crate) fn uniform_block_binding(
    cx: &mut Cx<'_>,
    this: Platform,
    program: Platform,
    index: u32,
    binding: u32,
) -> b::Result<()> {
    let program = object_ref(cx.rt, program)?;
    ctx(cx, this)?.uniform_block_binding(program, index, binding);
    Ok(())
}
