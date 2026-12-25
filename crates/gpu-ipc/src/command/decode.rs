//! The decoder of the command records: the GPU process's side (see the parent module).

use super::{
    BufferSource, ClearValue, Command, Data, INLINE_DATA_MAX, IdKind, Ids, MAX_3D_TEXTURE_SIZE,
    MAX_COUNT, MAX_DRAW_BUFFERS, MAX_LEVELS, MAX_SAMPLES, MAX_SHADER_SOURCE, MAX_STRIDE,
    MAX_TEXTURE_SIZE, MAX_TEXTURE_UNITS, MAX_UNIFORM_BUFFER_BINDINGS, MAX_UNIFORM_ELEMENTS,
    MAX_UNIFORM_LIST, MAX_UNIFORM_NAME, MAX_UNIFORM_VALUES, MAX_UNIFORMS, MAX_VERTEX_ATTRIBS,
    PixelStore, UniformName, UniformValues, Vec4Value, ext, op,
};
use crate::Error;
use crate::enums::{
    Attachment, AttribType, BlendEquation, BlendFactor, BufferTarget, BufferUsage, CLEAR_BITS,
    Capability, ColorBuffer, CompareFunc, DrawMode, Face, FramebufferTarget, FrontFace, HintMode,
    HintTarget, ImageTarget, IndexType, InternalFormat, PixelFormat, PixelType, QueryTarget,
    RenderbufferFormat, ShaderKind, SizedFormat, StencilAction, TextureImageTarget,
    TextureParameter, TextureTarget,
};
use crate::wire::Reader;

pub(super) fn read_data<'a>(r: &mut Reader<'a>, transfer_len: u64) -> Result<Data<'a>, Error> {
    match r.u8()? {
        0 => Ok(Data::Inline(r.bytes("inline data", INLINE_DATA_MAX)?)),
        1 => {
            let (offset, len) = (r.u64()?, r.u64()?);
            match offset.checked_add(len) {
                Some(end) if end <= transfer_len => Ok(Data::Transfer { offset, len }),
                _ => Err(Error::OutsideArea {
                    offset,
                    len,
                    area: transfer_len,
                }),
            }
        }
        tag => Err(Error::BadEnum {
            what: "data tag",
            value: u32::from(tag),
        }),
    }
}

/// Data of at most `max` bytes (a shader source or a uniform list, which
/// the GPU process copies).
fn read_capped_data<'a>(
    r: &mut Reader<'a>,
    transfer_len: u64,
    what: &'static str,
    max: u64,
) -> Result<Data<'a>, Error> {
    let data = read_data(r, transfer_len)?;
    if data.len() > max {
        return Err(Error::TooLong {
            what,
            len: data.len(),
            max,
        });
    }
    Ok(data)
}

pub(super) fn read_enum<T>(
    r: &mut Reader<'_>,
    what: &'static str,
    from: fn(u32) -> Option<T>,
) -> Result<T, Error> {
    let value = r.u32()?;
    from(value).ok_or(Error::BadEnum { what, value })
}

/// An id of an existing object.
pub(super) fn read_id(r: &mut Reader<'_>, ids: &dyn Ids, kind: IdKind) -> Result<u32, Error> {
    let id = r.u32()?;
    if !ids.contains(kind, id) {
        return Err(Error::UnknownId { kind, id });
    }
    Ok(id)
}

/// An id of an existing object or 0 for none.
pub(super) fn read_optional_id(
    r: &mut Reader<'_>,
    ids: &dyn Ids,
    kind: IdKind,
) -> Result<Option<u32>, Error> {
    let id = r.u32()?;
    if id == 0 {
        return Ok(None);
    }
    if !ids.contains(kind, id) {
        return Err(Error::UnknownId { kind, id });
    }
    Ok(Some(id))
}

/// The id of a new object: not 0 and not in use.
pub(super) fn read_new_id(r: &mut Reader<'_>, ids: &dyn Ids, kind: IdKind) -> Result<u32, Error> {
    let id = r.u32()?;
    if id == 0 || ids.contains(kind, id) {
        return Err(Error::IdInUse { kind, id });
    }
    Ok(id)
}

pub(super) fn read_texture_target(
    r: &mut Reader<'_>,
    allowed: &[TextureTarget],
) -> Result<TextureTarget, Error> {
    let target = read_enum(r, "texture target", TextureTarget::from_gl)?;
    if !allowed.contains(&target) {
        return Err(Error::BadEnum {
            what: "texture target",
            value: target.gl(),
        });
    }
    Ok(target)
}

fn read_uniform(r: &mut Reader<'_>) -> Result<UniformValues, Error> {
    let kind = r.u8()?;
    let shape = r.u8()?;
    let count = r.u32_max("uniform values", MAX_UNIFORM_VALUES)?;
    // A matrix's shape is `columns * 16 + rows`, each 2 to 4; the other
    // kinds give their components (1 to 4).
    let (columns, rows) = (shape >> 4, shape & 15);
    let components = if kind == 3 {
        if (2..=4).contains(&columns) && (2..=4).contains(&rows) {
            columns * rows
        } else {
            0
        }
    } else if (1..=4).contains(&shape) {
        shape
    } else {
        0
    };
    if components == 0 || count == 0 || count % u32::from(components) != 0 {
        return Err(Error::OutOfRange {
            what: "uniform components",
            value: u64::from(count),
        });
    }
    // The count is checked against the bytes before anything is allocated.
    if (count as usize) * 4 > r.remaining() {
        return Err(Error::Truncated {
            needed: u64::from(count) * 4,
            available: r.remaining() as u64,
        });
    }
    match kind {
        0 => Ok(UniformValues::Float {
            components,
            values: (0..count).map(|_| r.f32()).collect::<Result<_, _>>()?,
        }),
        1 => Ok(UniformValues::Int {
            components,
            values: (0..count).map(|_| r.i32()).collect::<Result<_, _>>()?,
        }),
        2 => Ok(UniformValues::Uint {
            components,
            values: (0..count).map(|_| r.u32()).collect::<Result<_, _>>()?,
        }),
        3 => Ok(UniformValues::Matrix {
            columns,
            rows,
            values: (0..count).map(|_| r.f32()).collect::<Result<_, _>>()?,
        }),
        other => Err(Error::BadEnum {
            what: "uniform type",
            value: u32::from(other),
        }),
    }
}

fn read_vec4(r: &mut Reader<'_>) -> Result<Vec4Value, Error> {
    let tag = r.u8()?;
    let mut words = [0u32; 4];
    for word in &mut words {
        *word = r.u32()?;
    }
    match tag {
        0 => Ok(Vec4Value::Float(words.map(f32::from_bits))),
        1 => Ok(Vec4Value::Int(words.map(u32::cast_signed))),
        2 => Ok(Vec4Value::Uint(words)),
        other => Err(Error::BadEnum {
            what: "value type",
            value: u32::from(other),
        }),
    }
}

/// A `clearBuffer*` record: the buffer's draw buffer index is below
/// [`MAX_DRAW_BUFFERS`] for a color and 0 for depth and stencil (OpenGL
/// ES 3.0.6 §4.2.3).
fn read_clear_buffer<'a>(r: &mut Reader<'_>) -> Result<Command<'a>, Error> {
    let drawbuffer = r.u32()?;
    let value = match r.u8()? {
        0 => ClearValue::Color(read_vec4(r)?),
        1 => ClearValue::Depth(r.f32()?),
        2 => ClearValue::Stencil(r.i32()?),
        3 => ClearValue::DepthStencil {
            depth: r.f32()?,
            stencil: r.i32()?,
        },
        other => {
            return Err(Error::BadEnum {
                what: "clear buffer",
                value: u32::from(other),
            });
        }
    };
    let max = match value {
        ClearValue::Color(_) => MAX_DRAW_BUFFERS as u32 - 1,
        _ => 0,
    };
    if drawbuffer > max {
        return Err(Error::OutOfRange {
            what: "draw buffer",
            value: u64::from(drawbuffer),
        });
    }
    Ok(Command::ClearBuffer { drawbuffer, value })
}

/// A float in [0, 1] (not NaN).
fn read_unit(r: &mut Reader<'_>, what: &'static str) -> Result<f32, Error> {
    let value = r.f32()?;
    if !(0.0..=1.0).contains(&value) {
        return Err(Error::BadEnum {
            what,
            value: value.to_bits(),
        });
    }
    Ok(value)
}

fn read_floats<const N: usize>(r: &mut Reader<'_>) -> Result<[f32; N], Error> {
    let mut values = [0.0; N];
    for value in &mut values {
        *value = r.f32()?;
    }
    Ok(values)
}

/// A binding point of `UNIFORM_BUFFER` below
/// [`MAX_UNIFORM_BUFFER_BINDINGS`].
fn read_binding_point(r: &mut Reader<'_>) -> Result<u32, Error> {
    r.u32_max("uniform buffer binding", MAX_UNIFORM_BUFFER_BINDINGS - 1)
}

/// Decodes the records of the uniform buffers and of WebGL 1 (ADR 0180).
fn decode_uniform_buffers<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn Ids,
) -> Result<Command<'a>, Error> {
    match op {
        op::BIND_UNIFORM_BUFFER => read_bind_uniform_buffer(r, ids),
        op::UNIFORM_BLOCK_BINDING => {
            let program = read_id(r, ids, IdKind::Program)?;
            let block = r.str("uniform block name", MAX_UNIFORM_NAME)?;
            if block.is_empty() || block.contains('\0') {
                return Err(Error::BadText("uniform block name"));
            }
            Ok(Command::UniformBlockBinding {
                program,
                block,
                binding: read_binding_point(r)?,
            })
        }
        op::PRIMITIVE_RESTART => Ok(Command::PrimitiveRestart { on: r.bool()? }),
        other => Err(Error::UnknownCommand(other)),
    }
}

/// The payload of [`Command::BindUniformBuffer`]. A range has a size
/// above 0 and an end that a `u64` holds; no buffer has no range.
fn read_bind_uniform_buffer<'a>(r: &mut Reader<'_>, ids: &dyn Ids) -> Result<Command<'a>, Error> {
    let index = read_binding_point(r)?;
    let buffer = read_optional_id(r, ids, IdKind::Buffer)?;
    let ranged = r.bool()?;
    let (offset, size) = (r.u64()?, r.u64()?);
    let range = match (ranged, buffer) {
        (false, _) if offset == 0 && size == 0 => None,
        (true, Some(_)) if size > 0 && offset.checked_add(size).is_some() => Some((offset, size)),
        _ => {
            return Err(Error::OutOfRange {
                what: "uniform buffer range",
                value: size,
            });
        }
    };
    Ok(Command::BindUniformBuffer {
        index,
        buffer,
        range,
    })
}

/// An attribute index below [`MAX_VERTEX_ATTRIBS`].
fn read_attrib_index(r: &mut Reader<'_>) -> Result<u32, Error> {
    r.u32_max("attribute index", MAX_VERTEX_ATTRIBS - 1)
}

/// A side of a texture: 1 to `max`.
pub(super) fn read_side(r: &mut Reader<'_>, max: u32) -> Result<u32, Error> {
    let value = r.u32_max("texture size", max)?;
    if value == 0 {
        return Err(Error::OutOfRange {
            what: "texture size",
            value: 0,
        });
    }
    Ok(value)
}

/// Decodes the payload of a record of operation `op`.
#[allow(clippy::too_many_lines, reason = "one arm per command")]
fn decode_payload<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn Ids,
    transfer_len: u64,
) -> Result<Command<'a>, Error> {
    use IdKind::{Buffer, Context, Framebuffer, Program, Shader, Texture, Uniform};
    if op >= ext::FIRST_OP {
        return ext::decode(op, r, ids, transfer_len).map(Command::Ext);
    }
    Ok(match op {
        op::USE_CONTEXT => Command::UseContext {
            context: read_id(r, ids, Context)?,
        },
        op::CREATE_BUFFER => Command::CreateBuffer {
            buffer: read_new_id(r, ids, Buffer)?,
        },
        op::DELETE_BUFFER => Command::DeleteBuffer {
            buffer: read_id(r, ids, Buffer)?,
        },
        op::CREATE_TEXTURE => Command::CreateTexture {
            texture: read_new_id(r, ids, Texture)?,
        },
        op::DELETE_TEXTURE => Command::DeleteTexture {
            texture: read_id(r, ids, Texture)?,
        },
        op::CREATE_FRAMEBUFFER => Command::CreateFramebuffer {
            framebuffer: read_new_id(r, ids, Framebuffer)?,
        },
        op::DELETE_FRAMEBUFFER => Command::DeleteFramebuffer {
            framebuffer: read_id(r, ids, Framebuffer)?,
        },
        op::CREATE_SHADER => Command::CreateShader {
            shader: read_new_id(r, ids, Shader)?,
            kind: read_enum(r, "shader type", ShaderKind::from_gl)?,
        },
        op::DELETE_SHADER => Command::DeleteShader {
            shader: read_id(r, ids, Shader)?,
        },
        op::CREATE_PROGRAM => Command::CreateProgram {
            program: read_new_id(r, ids, Program)?,
        },
        op::DELETE_PROGRAM => Command::DeleteProgram {
            program: read_id(r, ids, Program)?,
        },
        op::COMPILE_SHADER => Command::CompileShader {
            shader: read_id(r, ids, Shader)?,
            source: read_capped_data(r, transfer_len, "shader source", MAX_SHADER_SOURCE)?,
        },
        op::ATTACH_SHADER => Command::AttachShader {
            program: read_id(r, ids, Program)?,
            shader: read_id(r, ids, Shader)?,
        },
        op::DETACH_SHADER => Command::DetachShader {
            program: read_id(r, ids, Program)?,
            shader: read_id(r, ids, Shader)?,
        },
        op::LINK_PROGRAM => Command::LinkProgram {
            program: read_id(r, ids, Program)?,
            uniforms: read_capped_data(r, transfer_len, "uniform list", MAX_UNIFORM_LIST)?,
        },
        op::USE_PROGRAM => Command::UseProgram {
            program: read_optional_id(r, ids, Program)?,
        },
        op::UNIFORM => Command::Uniform {
            location: read_id(r, ids, Uniform)?,
            values: read_uniform(r)?,
        },
        op::BIND_BUFFER => Command::BindBuffer {
            target: read_enum(r, "buffer target", BufferTarget::from_gl)?,
            buffer: read_optional_id(r, ids, Buffer)?,
        },
        op::BUFFER_DATA => {
            let target = read_enum(r, "buffer target", BufferTarget::from_gl)?;
            let usage = read_enum(r, "buffer usage", BufferUsage::from_gl)?;
            let source = match r.u8()? {
                0 => BufferSource::Data(read_data(r, transfer_len)?),
                1 => {
                    let size = r.u64()?;
                    if size > u64::from(MAX_COUNT) {
                        return Err(Error::OutOfRange {
                            what: "buffer size",
                            value: size,
                        });
                    }
                    BufferSource::Zeroed(size)
                }
                tag => {
                    return Err(Error::BadEnum {
                        what: "buffer source",
                        value: u32::from(tag),
                    });
                }
            };
            Command::BufferData {
                target,
                source,
                usage,
            }
        }
        op::ENABLE_VERTEX_ATTRIB_ARRAY => Command::EnableVertexAttribArray {
            index: r.u32_max("attribute index", MAX_VERTEX_ATTRIBS - 1)?,
        },
        op::DISABLE_VERTEX_ATTRIB_ARRAY => Command::DisableVertexAttribArray {
            index: r.u32_max("attribute index", MAX_VERTEX_ATTRIBS - 1)?,
        },
        op::VERTEX_ATTRIB_POINTER => {
            let index = r.u32_max("attribute index", MAX_VERTEX_ATTRIBS - 1)?;
            let size = r.u8()?;
            let kind = read_enum(r, "attribute type", AttribType::from_gl)?;
            let packed = matches!(
                kind,
                AttribType::Int2101010Rev | AttribType::UnsignedInt2101010Rev
            );
            if !(1..=4).contains(&size) || (packed && size != 4) {
                return Err(Error::OutOfRange {
                    what: "attribute size",
                    value: u64::from(size),
                });
            }
            Command::VertexAttribPointer {
                index,
                size,
                kind,
                normalized: r.bool()?,
                stride: r.u32_max("stride", MAX_STRIDE)?,
                offset: r.u32_max("offset", MAX_COUNT)?,
            }
        }
        op::DRAW_ARRAYS => Command::DrawArrays {
            mode: read_enum(r, "draw mode", DrawMode::from_gl)?,
            first: r.u32_max("first", MAX_COUNT)?,
            count: r.u32_max("count", MAX_COUNT)?,
        },
        op::DRAW_ELEMENTS => Command::DrawElements {
            mode: read_enum(r, "draw mode", DrawMode::from_gl)?,
            count: r.u32_max("count", MAX_COUNT)?,
            kind: read_enum(r, "index type", IndexType::from_gl)?,
            offset: r.u32_max("offset", MAX_COUNT)?,
        },
        op::ENABLE => Command::Enable {
            capability: read_enum(r, "capability", Capability::from_gl)?,
        },
        op::DISABLE => Command::Disable {
            capability: read_enum(r, "capability", Capability::from_gl)?,
        },
        op::BLEND_FUNC => Command::BlendFunc {
            source: read_enum(r, "blend factor", BlendFactor::from_gl)?,
            destination: read_enum(r, "blend factor", BlendFactor::from_gl)?,
        },
        op::DEPTH_MASK => Command::DepthMask { write: r.bool()? },
        op::VIEWPORT => Command::Viewport {
            x: r.i32()?,
            y: r.i32()?,
            width: r.u32_max("viewport width", MAX_COUNT)?,
            height: r.u32_max("viewport height", MAX_COUNT)?,
        },
        op::CLEAR => {
            let mask = r.u32()?;
            if mask & !CLEAR_BITS != 0 {
                return Err(Error::BadEnum {
                    what: "clear mask",
                    value: mask,
                });
            }
            Command::Clear { mask }
        }
        op::ACTIVE_TEXTURE => Command::ActiveTexture {
            unit: r.u32_max("texture unit", MAX_TEXTURE_UNITS - 1)?,
        },
        op::BIND_TEXTURE => Command::BindTexture {
            target: read_enum(r, "texture target", TextureTarget::from_gl)?,
            texture: read_optional_id(r, ids, Texture)?,
        },
        op::TEX_PARAMETER => {
            let target = read_enum(r, "texture target", TextureTarget::from_gl)?;
            let parameter = read_enum(r, "texture parameter", TextureParameter::from_gl)?;
            let value = r.i32()?;
            if !parameter.allows(value) {
                return Err(Error::BadEnum {
                    what: "texture parameter value",
                    value: value as u32,
                });
            }
            Command::TexParameter {
                target,
                parameter,
                value,
            }
        }
        op::TEX_PARAMETER_FLOAT => {
            let target = read_enum(r, "texture target", TextureTarget::from_gl)?;
            let parameter = read_enum(r, "texture parameter", TextureParameter::from_gl)?;
            let value = r.f32()?;
            if !parameter.allows_float(value) {
                return Err(Error::BadEnum {
                    what: "texture parameter value",
                    value: value.to_bits(),
                });
            }
            Command::TexParameterFloat {
                target,
                parameter,
                value,
            }
        }
        op::TEX_STORAGE_2D => Command::TexStorage2d {
            target: read_texture_target(r, &[TextureTarget::Texture2d, TextureTarget::CubeMap])?,
            levels: read_side(r, MAX_LEVELS)?,
            format: read_enum(r, "internal format", SizedFormat::from_gl)?,
            width: read_side(r, MAX_TEXTURE_SIZE)?,
            height: read_side(r, MAX_TEXTURE_SIZE)?,
        },
        op::TEX_STORAGE_3D => {
            let target = read_texture_target(
                r,
                &[TextureTarget::Texture3d, TextureTarget::Texture2dArray],
            )?;
            let levels = read_side(r, MAX_LEVELS)?;
            let format = read_enum(r, "internal format", SizedFormat::from_gl)?;
            let side = if target == TextureTarget::Texture3d {
                MAX_3D_TEXTURE_SIZE
            } else {
                MAX_TEXTURE_SIZE
            };
            let size = [
                read_side(r, side)?,
                read_side(r, side)?,
                read_side(r, MAX_3D_TEXTURE_SIZE)?,
            ];
            Command::TexStorage3d {
                target,
                levels,
                format,
                size,
            }
        }
        op::TEX_SUB_IMAGE_3D => {
            let target = read_texture_target(
                r,
                &[TextureTarget::Texture3d, TextureTarget::Texture2dArray],
            )?;
            let level = r.u32_max("level", MAX_LEVELS - 1)?;
            let mut numbers = [0u32; 6];
            for (i, number) in numbers.iter_mut().enumerate() {
                let max = if i % 3 == 2 {
                    MAX_3D_TEXTURE_SIZE
                } else {
                    MAX_TEXTURE_SIZE
                };
                *number = r.u32_max("texture region", max)?;
            }
            Command::TexSubImage3d {
                target,
                level,
                offset: [numbers[0], numbers[1], numbers[2]],
                size: [numbers[3], numbers[4], numbers[5]],
                format: read_enum(r, "pixel format", PixelFormat::from_gl)?,
                kind: read_enum(r, "pixel type", PixelType::from_gl)?,
                store: PixelStore::decode(r)?,
                pixels: read_data(r, transfer_len)?,
            }
        }
        op::GENERATE_MIPMAP => Command::GenerateMipmap {
            target: read_enum(r, "texture target", TextureTarget::from_gl)?,
        },
        op::BIND_FRAMEBUFFER => Command::BindFramebuffer {
            target: read_enum(r, "framebuffer target", FramebufferTarget::from_gl)?,
            framebuffer: read_optional_id(r, ids, Framebuffer)?,
        },
        op::FRAMEBUFFER_TEXTURE_2D => Command::FramebufferTexture2d {
            target: read_enum(r, "framebuffer target", FramebufferTarget::from_gl)?,
            attachment: read_enum(r, "attachment", Attachment::from_gl)?,
            texture_target: read_enum(r, "texture image target", TextureImageTarget::from_gl)?,
            texture: read_optional_id(r, ids, Texture)?,
            level: r.u32_max("level", MAX_LEVELS - 1)?,
        },
        op::DRAW_BUFFERS => {
            let count = r.u32_max("draw buffers", MAX_DRAW_BUFFERS as u32)?;
            let buffers = (0..count)
                .map(|_| read_enum(r, "draw buffer", ColorBuffer::from_gl))
                .collect::<Result<_, _>>()?;
            Command::DrawBuffers { buffers }
        }
        op::READ_BUFFER => Command::ReadBuffer {
            source: read_enum(r, "read buffer", ColorBuffer::from_gl)?,
        },
        other => return decode_state(other, r, ids, transfer_len),
    })
}

/// Decodes the records of the fixed-function state, buffer ranges, vertex
/// arrays and instanced draws.
#[allow(clippy::too_many_lines, reason = "one arm per command")]
fn decode_state<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn Ids,
    transfer_len: u64,
) -> Result<Command<'a>, Error> {
    let face = |r: &mut Reader<'_>| read_enum(r, "face", Face::from_gl);
    let action = |r: &mut Reader<'_>| read_enum(r, "stencil action", StencilAction::from_gl);
    let factor = |r: &mut Reader<'_>| read_enum(r, "blend factor", BlendFactor::from_gl);
    let target = |r: &mut Reader<'_>| read_enum(r, "buffer target", BufferTarget::from_gl);
    let count = |r: &mut Reader<'_>, what| r.u32_max(what, MAX_COUNT);
    let offset = |r: &mut Reader<'_>, what| {
        let value = r.u64()?;
        if value > u64::from(MAX_COUNT) {
            return Err(Error::OutOfRange { what, value });
        }
        Ok(value)
    };
    Ok(match op {
        op::CLEAR_COLOR => Command::ClearColor {
            color: read_floats(r)?,
        },
        op::CLEAR_DEPTH => Command::ClearDepth {
            depth: read_unit(r, "clear depth")?,
        },
        op::CLEAR_STENCIL => Command::ClearStencil { value: r.i32()? },
        op::COLOR_MASK => Command::ColorMask {
            mask: [r.bool()?, r.bool()?, r.bool()?, r.bool()?],
        },
        op::DEPTH_FUNC => Command::DepthFunc {
            func: read_enum(r, "compare function", CompareFunc::from_gl)?,
        },
        op::DEPTH_RANGE => Command::DepthRange {
            near: read_unit(r, "depth range")?,
            far: read_unit(r, "depth range")?,
        },
        op::CULL_FACE => Command::CullFace { face: face(r)? },
        op::FRONT_FACE => Command::FrontFace {
            mode: read_enum(r, "front face", FrontFace::from_gl)?,
        },
        op::BLEND_EQUATION => Command::BlendEquation {
            rgb: read_enum(r, "blend equation", BlendEquation::from_gl)?,
            alpha: read_enum(r, "blend equation", BlendEquation::from_gl)?,
        },
        op::BLEND_FUNC_SEPARATE => Command::BlendFuncSeparate {
            source_rgb: factor(r)?,
            destination_rgb: factor(r)?,
            source_alpha: factor(r)?,
            destination_alpha: factor(r)?,
        },
        op::BLEND_COLOR => Command::BlendColor {
            color: read_floats(r)?,
        },
        op::STENCIL_FUNC => Command::StencilFunc {
            face: face(r)?,
            func: read_enum(r, "compare function", CompareFunc::from_gl)?,
            reference: r.i32()?,
            mask: r.u32()?,
        },
        op::STENCIL_OP => Command::StencilOp {
            face: face(r)?,
            fail: action(r)?,
            depth_fail: action(r)?,
            pass: action(r)?,
        },
        op::STENCIL_MASK => Command::StencilMask {
            face: face(r)?,
            mask: r.u32()?,
        },
        op::SCISSOR => Command::Scissor {
            x: r.i32()?,
            y: r.i32()?,
            width: count(r, "scissor width")?,
            height: count(r, "scissor height")?,
        },
        op::LINE_WIDTH => {
            let width = r.f32()?;
            // Not `width > 0.0` alone: NaN fails it too.
            if width.is_nan() || width <= 0.0 {
                return Err(Error::BadEnum {
                    what: "line width",
                    value: width.to_bits(),
                });
            }
            Command::LineWidth { width }
        }
        op::POLYGON_OFFSET => Command::PolygonOffset {
            factor: r.f32()?,
            units: r.f32()?,
        },
        op::SAMPLE_COVERAGE => Command::SampleCoverage {
            value: read_unit(r, "sample coverage")?,
            invert: r.bool()?,
        },
        op::HINT => Command::Hint {
            target: read_enum(r, "hint target", HintTarget::from_gl)?,
            mode: read_enum(r, "hint mode", HintMode::from_gl)?,
        },
        op::CLEAR_BUFFER => read_clear_buffer(r)?,
        op::BUFFER_SUB_DATA => Command::BufferSubData {
            target: target(r)?,
            offset: offset(r, "buffer offset")?,
            data: read_data(r, transfer_len)?,
        },
        op::COPY_BUFFER_SUB_DATA => Command::CopyBufferSubData {
            read: target(r)?,
            write: target(r)?,
            read_offset: offset(r, "read offset")?,
            write_offset: offset(r, "write offset")?,
            size: offset(r, "copy size")?,
        },
        op::VERTEX_ATTRIB => Command::VertexAttrib {
            index: read_attrib_index(r)?,
            value: read_vec4(r)?,
        },
        op::VERTEX_ATTRIB_I_POINTER => {
            let index = read_attrib_index(r)?;
            let size = r.u8()?;
            let kind = read_enum(r, "attribute type", AttribType::from_gl)?;
            if !kind.is_integer() {
                return Err(Error::BadEnum {
                    what: "integer attribute type",
                    value: kind.gl(),
                });
            }
            if !(1..=4).contains(&size) {
                return Err(Error::OutOfRange {
                    what: "attribute size",
                    value: u64::from(size),
                });
            }
            Command::VertexAttribIPointer {
                index,
                size,
                kind,
                stride: r.u32_max("stride", MAX_STRIDE)?,
                offset: count(r, "offset")?,
            }
        }
        op::VERTEX_ATTRIB_DIVISOR => Command::VertexAttribDivisor {
            index: read_attrib_index(r)?,
            divisor: r.u32()?,
        },
        op::DRAW_ARRAYS_INSTANCED => Command::DrawArraysInstanced {
            mode: read_enum(r, "draw mode", DrawMode::from_gl)?,
            first: count(r, "first")?,
            count: count(r, "count")?,
            instances: count(r, "instances")?,
        },
        op::DRAW_ELEMENTS_INSTANCED => Command::DrawElementsInstanced {
            mode: read_enum(r, "draw mode", DrawMode::from_gl)?,
            count: count(r, "count")?,
            kind: read_enum(r, "index type", IndexType::from_gl)?,
            offset: count(r, "offset")?,
            instances: count(r, "instances")?,
        },
        op::CREATE_VERTEX_ARRAY => Command::CreateVertexArray {
            vertex_array: read_new_id(r, ids, IdKind::VertexArray)?,
        },
        op::DELETE_VERTEX_ARRAY => Command::DeleteVertexArray {
            vertex_array: read_id(r, ids, IdKind::VertexArray)?,
        },
        op::BIND_VERTEX_ARRAY => Command::BindVertexArray {
            vertex_array: read_optional_id(r, ids, IdKind::VertexArray)?,
        },
        other => return decode_textures(other, r, ids, transfer_len),
    })
}

/// The largest sides of an image of `target`: width and height, depth.
pub(super) fn image_limits(target: ImageTarget) -> ([u32; 2], u32) {
    match target {
        ImageTarget::Texture3d => ([MAX_3D_TEXTURE_SIZE; 2], MAX_3D_TEXTURE_SIZE),
        ImageTarget::Texture2dArray => ([MAX_TEXTURE_SIZE; 2], MAX_3D_TEXTURE_SIZE),
        _ => ([MAX_TEXTURE_SIZE; 2], 1),
    }
}

/// The unpack parameters of a record of a 2D target: no image height and
/// no image skips (OpenGL ES 3.0.6 §3.7.4 applies them to 3D images only).
pub(super) fn read_store(r: &mut Reader<'_>, target: ImageTarget) -> Result<PixelStore, Error> {
    let store = PixelStore::decode(r)?;
    if !target.is_3d() && (store.image_height != 0 || store.skip_images != 0) {
        return Err(Error::OutOfRange {
            what: "image parameters of a 2D upload",
            value: u64::from(store.image_height.max(store.skip_images)),
        });
    }
    Ok(store)
}

/// A sampler parameter: the parameters of `texParameteri` without the
/// levels (OpenGL ES 3.0.6 Table 6.10).
fn read_sampler_parameter(r: &mut Reader<'_>) -> Result<TextureParameter, Error> {
    let parameter = read_enum(r, "sampler parameter", TextureParameter::from_gl)?;
    if matches!(
        parameter,
        TextureParameter::BaseLevel | TextureParameter::MaxLevel
    ) {
        return Err(Error::BadEnum {
            what: "sampler parameter",
            value: parameter.gl(),
        });
    }
    Ok(parameter)
}

/// Decodes the records of textures and samplers.
#[allow(clippy::too_many_lines, reason = "one arm per command")]
fn decode_textures<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn Ids,
    transfer_len: u64,
) -> Result<Command<'a>, Error> {
    let sampler = |r: &mut Reader<'_>| read_id(r, ids, IdKind::Sampler);
    let image_target = |r: &mut Reader<'_>| read_enum(r, "image target", ImageTarget::from_gl);
    let level = |r: &mut Reader<'_>| r.u32_max("level", MAX_LEVELS - 1);
    Ok(match op {
        op::TEX_IMAGE => {
            let target = image_target(r)?;
            let level = level(r)?;
            let internal = read_enum(r, "internal format", InternalFormat::from_gl)?;
            let (side, max_depth) = image_limits(target);
            let size = [
                r.u32_max("texture size", side[0])?,
                r.u32_max("texture size", side[1])?,
                r.u32_max("texture depth", max_depth)?,
            ];
            if !target.is_3d() && size[2] != 1 {
                return Err(Error::OutOfRange {
                    what: "depth of a 2D image",
                    value: u64::from(size[2]),
                });
            }
            let format = read_enum(r, "pixel format", PixelFormat::from_gl)?;
            let kind = read_enum(r, "pixel type", PixelType::from_gl)?;
            let store = read_store(r, target)?;
            let pixels = match r.u8()? {
                0 => None,
                1 => Some(read_data(r, transfer_len)?),
                tag => {
                    return Err(Error::BadEnum {
                        what: "image source",
                        value: u32::from(tag),
                    });
                }
            };
            Command::TexImage {
                target,
                level,
                internal,
                size,
                format,
                kind,
                store,
                pixels,
            }
        }
        op::TEX_SUB_IMAGE_2D => {
            let target = image_target(r)?;
            if target.is_3d() {
                return Err(Error::BadEnum {
                    what: "image target",
                    value: target.gl(),
                });
            }
            let level = level(r)?;
            let mut numbers = [0u32; 4];
            for number in &mut numbers {
                *number = r.u32_max("texture region", MAX_TEXTURE_SIZE)?;
            }
            Command::TexSubImage2d {
                target,
                level,
                offset: [numbers[0], numbers[1]],
                size: [numbers[2], numbers[3]],
                format: read_enum(r, "pixel format", PixelFormat::from_gl)?,
                kind: read_enum(r, "pixel type", PixelType::from_gl)?,
                store: read_store(r, target)?,
                pixels: read_data(r, transfer_len)?,
            }
        }
        op::COPY_TEX_SUB_IMAGE => {
            let target = image_target(r)?;
            let level = level(r)?;
            let (side, max_depth) = image_limits(target);
            let offset = [
                r.u32_max("texture offset", side[0])?,
                r.u32_max("texture offset", side[1])?,
                r.u32_max("texture offset", max_depth.saturating_sub(1))?,
            ];
            Command::CopyTexSubImage {
                target,
                level,
                offset,
                x: r.u32_max("copy x", MAX_COUNT)?,
                y: r.u32_max("copy y", MAX_COUNT)?,
                width: r.u32_max("copy width", side[0])?,
                height: r.u32_max("copy height", side[1])?,
            }
        }
        op::CREATE_SAMPLER => Command::CreateSampler {
            sampler: read_new_id(r, ids, IdKind::Sampler)?,
        },
        op::DELETE_SAMPLER => Command::DeleteSampler {
            sampler: sampler(r)?,
        },
        op::BIND_SAMPLER => Command::BindSampler {
            unit: r.u32_max("texture unit", MAX_TEXTURE_UNITS - 1)?,
            sampler: read_optional_id(r, ids, IdKind::Sampler)?,
        },
        op::SAMPLER_PARAMETER => {
            let sampler = sampler(r)?;
            let parameter = read_sampler_parameter(r)?;
            let value = r.i32()?;
            if !parameter.allows(value) {
                return Err(Error::BadEnum {
                    what: "sampler parameter value",
                    value: value.cast_unsigned(),
                });
            }
            Command::SamplerParameter {
                sampler,
                parameter,
                value,
            }
        }
        op::SAMPLER_PARAMETER_FLOAT => {
            let sampler = sampler(r)?;
            let parameter = read_sampler_parameter(r)?;
            let value = r.f32()?;
            if !parameter.allows_float(value) {
                return Err(Error::BadEnum {
                    what: "sampler parameter value",
                    value: value.to_bits(),
                });
            }
            Command::SamplerParameterFloat {
                sampler,
                parameter,
                value,
            }
        }
        other => return decode_framebuffers(other, r, ids),
    })
}

/// A rectangle of a blit: x0, y0, x1, y1 whose spans fit an `i32` (WebGL 2
/// §5.14.6: the browser gives `INVALID_VALUE` for others).
fn read_rectangle(r: &mut Reader<'_>) -> Result<[i32; 4], Error> {
    let rect = [r.i32()?, r.i32()?, r.i32()?, r.i32()?];
    for (a, b) in [(rect[0], rect[2]), (rect[1], rect[3])] {
        let span = (i64::from(b) - i64::from(a)).unsigned_abs();
        if span > i32::MAX as u64 {
            return Err(Error::OutOfRange {
                what: "blit rectangle",
                value: span,
            });
        }
    }
    Ok(rect)
}

/// Decodes the records of renderbuffers, layers, blits,
/// queries).
fn decode_framebuffers<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn Ids,
) -> Result<Command<'a>, Error> {
    let framebuffer_target =
        |r: &mut Reader<'_>| read_enum(r, "framebuffer target", FramebufferTarget::from_gl);
    let attachment = |r: &mut Reader<'_>| read_enum(r, "attachment", Attachment::from_gl);
    let query_target = |r: &mut Reader<'_>| read_enum(r, "query target", QueryTarget::from_gl);
    Ok(match op {
        op::CREATE_RENDERBUFFER => Command::CreateRenderbuffer {
            renderbuffer: read_new_id(r, ids, IdKind::Renderbuffer)?,
        },
        op::DELETE_RENDERBUFFER => Command::DeleteRenderbuffer {
            renderbuffer: read_id(r, ids, IdKind::Renderbuffer)?,
        },
        op::RENDERBUFFER_STORAGE => {
            let renderbuffer = read_id(r, ids, IdKind::Renderbuffer)?;
            let samples = r.u32_max("samples", MAX_SAMPLES)?;
            let format = read_enum(r, "renderbuffer format", RenderbufferFormat::from_gl)?;
            if samples > 0 && format.integer().is_some() {
                return Err(Error::OutOfRange {
                    what: "samples of an integer renderbuffer",
                    value: u64::from(samples),
                });
            }
            Command::RenderbufferStorage {
                renderbuffer,
                samples,
                format,
                width: r.u32_max("renderbuffer width", MAX_TEXTURE_SIZE)?,
                height: r.u32_max("renderbuffer height", MAX_TEXTURE_SIZE)?,
            }
        }
        op::FRAMEBUFFER_RENDERBUFFER => Command::FramebufferRenderbuffer {
            target: framebuffer_target(r)?,
            attachment: attachment(r)?,
            renderbuffer: read_optional_id(r, ids, IdKind::Renderbuffer)?,
        },
        op::FRAMEBUFFER_TEXTURE_LAYER => Command::FramebufferTextureLayer {
            target: framebuffer_target(r)?,
            attachment: attachment(r)?,
            texture: read_optional_id(r, ids, IdKind::Texture)?,
            level: r.u32_max("level", MAX_LEVELS - 1)?,
            layer: r.u32_max("layer", MAX_3D_TEXTURE_SIZE - 1)?,
        },
        op::BLIT_FRAMEBUFFER => {
            let source = read_rectangle(r)?;
            let destination = read_rectangle(r)?;
            let mask = r.u32()?;
            let linear = r.bool()?;
            // `LINEAR` blits color only (OpenGL ES 3.0.6 §4.3.3).
            if mask & !CLEAR_BITS != 0 || (linear && mask & !0x4000 != 0) {
                return Err(Error::OutOfRange {
                    what: "blit mask",
                    value: u64::from(mask),
                });
            }
            Command::BlitFramebuffer {
                source,
                destination,
                mask,
                linear,
            }
        }
        op::CREATE_QUERY => Command::CreateQuery {
            query: read_new_id(r, ids, IdKind::Query)?,
        },
        op::DELETE_QUERY => Command::DeleteQuery {
            query: read_id(r, ids, IdKind::Query)?,
        },
        op::BEGIN_QUERY => Command::BeginQuery {
            target: query_target(r)?,
            query: read_id(r, ids, IdKind::Query)?,
        },
        op::END_QUERY => Command::EndQuery {
            target: query_target(r)?,
            serial: r.u32()?,
        },
        other => return decode_uniform_buffers(other, r, ids),
    })
}

/// The GPU process's side: reads the records of a flushed buffer, one at a
/// time, with the checks of the module docs. After an error it gives
/// nothing more.
#[derive(Debug)]
pub struct Decoder<'a> {
    reader: Reader<'a>,
    transfer_len: u64,
    failed: bool,
}

impl<'a> Decoder<'a> {
    /// A decoder of `bytes` (a private copy of the flushed range); data in
    /// the transfer area must lie within its first `transfer_len` bytes (0
    /// without an area).
    pub fn new(bytes: &'a [u8], transfer_len: u64) -> Decoder<'a> {
        Decoder {
            reader: Reader::new(bytes),
            transfer_len,
            failed: false,
        }
    }

    /// The next record, checked against `ids` as they are now; `None` at
    /// the end and after an error.
    pub fn next(&mut self, ids: &dyn Ids) -> Option<Result<Command<'a>, Error>> {
        if self.failed || self.reader.remaining() == 0 {
            return None;
        }
        let result = self.decode_record(ids);
        self.failed = result.is_err();
        Some(result)
    }

    fn decode_record(&mut self, ids: &dyn Ids) -> Result<Command<'a>, Error> {
        let op = self.reader.u32()?;
        let len = self.reader.u32()? as usize;
        let mut payload = Reader::new(self.reader.take(len)?);
        let command = decode_payload(op, &mut payload, ids, self.transfer_len)?;
        payload.finish()?;
        Ok(command)
    }
}

/// Reads a uniform list (from the record or the transfer area) with
/// checks: the count, each name's length, UTF-8 without NUL, the sizes and
/// their sum ([`MAX_UNIFORM_ELEMENTS`]).
pub fn decode_uniform_names(bytes: &[u8]) -> Result<Vec<UniformName>, Error> {
    let mut r = Reader::new(bytes);
    let count = r.u32_max("uniform count", MAX_UNIFORMS)?;
    let mut names = Vec::new();
    let mut elements: u64 = 0;
    for _ in 0..count {
        let name = r.str("uniform name", MAX_UNIFORM_NAME)?;
        if name.is_empty() || name.contains('\0') {
            return Err(Error::BadText("uniform name"));
        }
        let size = r.u32_max("uniform size", MAX_UNIFORM_VALUES)?;
        elements += u64::from(size);
        if size == 0 || elements > MAX_UNIFORM_ELEMENTS {
            return Err(Error::OutOfRange {
                what: "uniform size",
                value: u64::from(size),
            });
        }
        names.push(UniformName {
            name: name.to_owned(),
            size,
        });
    }
    r.finish()?;
    Ok(names)
}
