//! The members of `WebGL2RenderingContext` for framebuffers, renderbuffers,
//! `readPixels` and `getInternalformatParameter`: the conversions between the
//! script's values and [`Context`].

use swb_js::{Gc, Object, Slots, Value};

use super::bindings::{ctx, data, param_value};
use super::context::ObjectKind;
use super::object_bindings::{forget_ended, made, optional};
use super::reads::ReadDestination;
use crate::bindings::{self as b, Cx, Exception, Platform};

/// `readPixels` into a view: the view's element type and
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

pub(crate) fn framebuffer_texture_layer(
    cx: &mut Cx<'_>,
    this: Platform,
    (target, attachment): (u32, u32),
    texture: Option<Platform>,
    level: i32,
    layer: i32,
) -> b::Result<()> {
    let object = optional(cx.rt, texture)?;
    let data = data(cx, this)?;
    data.ctx
        .framebuffer_texture_layer(target, attachment, object, level, layer);
    forget_ended(data, None);
    Ok(())
}

// ----- Renderbuffers -----

pub(crate) fn create_renderbuffer(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    let id = ctx(cx, this)?.create_renderbuffer();
    made(cx, this, ObjectKind::Renderbuffer, id)
}

pub(crate) fn bind_renderbuffer(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    renderbuffer: Option<Platform>,
) -> b::Result<()> {
    let object = optional(cx.rt, renderbuffer)?;
    ctx(cx, this)?.bind_renderbuffer(target, object);
    Ok(())
}

pub(crate) fn framebuffer_renderbuffer(
    cx: &mut Cx<'_>,
    this: Platform,
    (target, attachment, renderbuffer_target): (u32, u32, u32),
    renderbuffer: Option<Platform>,
) -> b::Result<()> {
    let object = optional(cx.rt, renderbuffer)?;
    let data = data(cx, this)?;
    data.ctx
        .framebuffer_renderbuffer(target, attachment, renderbuffer_target, object);
    forget_ended(data, None);
    Ok(())
}

pub(crate) fn get_renderbuffer_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    pname: u32,
) -> b::Result<Value> {
    let param = ctx(cx, this)?.renderbuffer_parameter(target, pname);
    param_value(cx, this, param)
}

pub(crate) fn get_internalformat_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    (target, internal): (u32, u32),
    pname: u32,
) -> b::Result<Value> {
    let param = ctx(cx, this)?.internalformat_parameter(target, internal, pname);
    param_value(cx, this, param)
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
