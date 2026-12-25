//! The encoder of the command records: the browser's side (see the parent module).

use super::{
    BufferSource, ClearValue, Command, Data, INLINE_DATA_MAX, MAX_DRAW_BUFFERS, MAX_UNIFORM_NAME,
    MAX_UNIFORM_VALUES, UniformName, UniformValues, Vec4Value, op,
};
use crate::Error;
use crate::wire::Writer;

pub(super) fn write_data(w: &mut Writer, data: &Data<'_>) {
    match data {
        Data::Inline(bytes) => {
            w.u8(0);
            w.bytes(bytes);
        }
        Data::Transfer { offset, len } => {
            w.u8(1);
            w.u64(*offset);
            w.u64(*len);
        }
    }
}

fn write_uniform(w: &mut Writer, values: &UniformValues) {
    match values {
        UniformValues::Float { components, values } => {
            w.u8(0);
            w.u8(*components);
            w.u32(values.len() as u32);
            for v in values {
                w.u32(v.to_bits());
            }
        }
        UniformValues::Int { components, values } => {
            w.u8(1);
            w.u8(*components);
            w.u32(values.len() as u32);
            for v in values {
                w.i32(*v);
            }
        }
        UniformValues::Uint { components, values } => {
            w.u8(2);
            w.u8(*components);
            w.u32(values.len() as u32);
            for v in values {
                w.u32(*v);
            }
        }
        UniformValues::Matrix {
            columns,
            rows,
            values,
        } => {
            w.u8(3);
            // Shapes outside 2 to 4 never get here: `check_sizes` refuses them.
            w.u8(columns.wrapping_mul(16).wrapping_add(*rows));
            w.u32(values.len() as u32);
            for v in values {
                w.u32(v.to_bits());
            }
        }
    }
}

fn write_vec4(w: &mut Writer, value: &Vec4Value) {
    match value {
        Vec4Value::Float(v) => {
            w.u8(0);
            for x in v {
                w.u32(x.to_bits());
            }
        }
        Vec4Value::Int(v) => {
            w.u8(1);
            for x in v {
                w.i32(*x);
            }
        }
        Vec4Value::Uint(v) => {
            w.u8(2);
            for x in v {
                w.u32(*x);
            }
        }
    }
}

fn write_clear_value(w: &mut Writer, value: &ClearValue) {
    match value {
        ClearValue::Color(color) => {
            w.u8(0);
            write_vec4(w, color);
        }
        ClearValue::Depth(depth) => {
            w.u8(1);
            w.u32(depth.to_bits());
        }
        ClearValue::Stencil(stencil) => {
            w.u8(2);
            w.i32(*stencil);
        }
        ClearValue::DepthStencil { depth, stencil } => {
            w.u8(3);
            w.u32(depth.to_bits());
            w.i32(*stencil);
        }
    }
}

impl Command<'_> {
    /// The operation number.
    fn op(&self) -> u32 {
        match self {
            Command::Ext(command) => command.op(),
            Command::UseContext { .. } => op::USE_CONTEXT,
            Command::CreateBuffer { .. } => op::CREATE_BUFFER,
            Command::DeleteBuffer { .. } => op::DELETE_BUFFER,
            Command::CreateTexture { .. } => op::CREATE_TEXTURE,
            Command::DeleteTexture { .. } => op::DELETE_TEXTURE,
            Command::CreateFramebuffer { .. } => op::CREATE_FRAMEBUFFER,
            Command::DeleteFramebuffer { .. } => op::DELETE_FRAMEBUFFER,
            Command::CreateShader { .. } => op::CREATE_SHADER,
            Command::DeleteShader { .. } => op::DELETE_SHADER,
            Command::CreateProgram { .. } => op::CREATE_PROGRAM,
            Command::DeleteProgram { .. } => op::DELETE_PROGRAM,
            Command::CompileShader { .. } => op::COMPILE_SHADER,
            Command::AttachShader { .. } => op::ATTACH_SHADER,
            Command::DetachShader { .. } => op::DETACH_SHADER,
            Command::LinkProgram { .. } => op::LINK_PROGRAM,
            Command::UseProgram { .. } => op::USE_PROGRAM,
            Command::Uniform { .. } => op::UNIFORM,
            Command::BindBuffer { .. } => op::BIND_BUFFER,
            Command::BufferData { .. } => op::BUFFER_DATA,
            Command::EnableVertexAttribArray { .. } => op::ENABLE_VERTEX_ATTRIB_ARRAY,
            Command::DisableVertexAttribArray { .. } => op::DISABLE_VERTEX_ATTRIB_ARRAY,
            Command::VertexAttribPointer { .. } => op::VERTEX_ATTRIB_POINTER,
            Command::DrawArrays { .. } => op::DRAW_ARRAYS,
            Command::DrawElements { .. } => op::DRAW_ELEMENTS,
            Command::Enable { .. } => op::ENABLE,
            Command::Disable { .. } => op::DISABLE,
            Command::BlendFunc { .. } => op::BLEND_FUNC,
            Command::DepthMask { .. } => op::DEPTH_MASK,
            Command::Viewport { .. } => op::VIEWPORT,
            Command::Clear { .. } => op::CLEAR,
            Command::ActiveTexture { .. } => op::ACTIVE_TEXTURE,
            Command::BindTexture { .. } => op::BIND_TEXTURE,
            Command::TexParameter { .. } => op::TEX_PARAMETER,
            Command::TexParameterFloat { .. } => op::TEX_PARAMETER_FLOAT,
            Command::TexStorage2d { .. } => op::TEX_STORAGE_2D,
            Command::TexStorage3d { .. } => op::TEX_STORAGE_3D,
            Command::TexSubImage3d { .. } => op::TEX_SUB_IMAGE_3D,
            Command::GenerateMipmap { .. } => op::GENERATE_MIPMAP,
            Command::BindFramebuffer { .. } => op::BIND_FRAMEBUFFER,
            Command::FramebufferTexture2d { .. } => op::FRAMEBUFFER_TEXTURE_2D,
            Command::DrawBuffers { .. } => op::DRAW_BUFFERS,
            Command::ReadBuffer { .. } => op::READ_BUFFER,
            Command::ClearColor { .. } => op::CLEAR_COLOR,
            Command::ClearDepth { .. } => op::CLEAR_DEPTH,
            Command::ClearStencil { .. } => op::CLEAR_STENCIL,
            Command::ColorMask { .. } => op::COLOR_MASK,
            Command::DepthFunc { .. } => op::DEPTH_FUNC,
            Command::DepthRange { .. } => op::DEPTH_RANGE,
            Command::CullFace { .. } => op::CULL_FACE,
            Command::FrontFace { .. } => op::FRONT_FACE,
            Command::BlendEquation { .. } => op::BLEND_EQUATION,
            Command::BlendFuncSeparate { .. } => op::BLEND_FUNC_SEPARATE,
            Command::BlendColor { .. } => op::BLEND_COLOR,
            Command::StencilFunc { .. } => op::STENCIL_FUNC,
            Command::StencilOp { .. } => op::STENCIL_OP,
            Command::StencilMask { .. } => op::STENCIL_MASK,
            Command::Scissor { .. } => op::SCISSOR,
            Command::LineWidth { .. } => op::LINE_WIDTH,
            Command::PolygonOffset { .. } => op::POLYGON_OFFSET,
            Command::SampleCoverage { .. } => op::SAMPLE_COVERAGE,
            Command::Hint { .. } => op::HINT,
            Command::ClearBuffer { .. } => op::CLEAR_BUFFER,
            Command::BufferSubData { .. } => op::BUFFER_SUB_DATA,
            Command::CopyBufferSubData { .. } => op::COPY_BUFFER_SUB_DATA,
            Command::VertexAttrib { .. } => op::VERTEX_ATTRIB,
            Command::VertexAttribIPointer { .. } => op::VERTEX_ATTRIB_I_POINTER,
            Command::VertexAttribDivisor { .. } => op::VERTEX_ATTRIB_DIVISOR,
            Command::DrawArraysInstanced { .. } => op::DRAW_ARRAYS_INSTANCED,
            Command::DrawElementsInstanced { .. } => op::DRAW_ELEMENTS_INSTANCED,
            Command::CreateVertexArray { .. } => op::CREATE_VERTEX_ARRAY,
            Command::DeleteVertexArray { .. } => op::DELETE_VERTEX_ARRAY,
            Command::BindVertexArray { .. } => op::BIND_VERTEX_ARRAY,
            Command::TexImage { .. } => op::TEX_IMAGE,
            Command::TexSubImage2d { .. } => op::TEX_SUB_IMAGE_2D,
            Command::CopyTexSubImage { .. } => op::COPY_TEX_SUB_IMAGE,
            Command::CreateSampler { .. } => op::CREATE_SAMPLER,
            Command::DeleteSampler { .. } => op::DELETE_SAMPLER,
            Command::BindSampler { .. } => op::BIND_SAMPLER,
            Command::SamplerParameter { .. } => op::SAMPLER_PARAMETER,
            Command::SamplerParameterFloat { .. } => op::SAMPLER_PARAMETER_FLOAT,
            Command::CreateRenderbuffer { .. } => op::CREATE_RENDERBUFFER,
            Command::DeleteRenderbuffer { .. } => op::DELETE_RENDERBUFFER,
            Command::RenderbufferStorage { .. } => op::RENDERBUFFER_STORAGE,
            Command::FramebufferRenderbuffer { .. } => op::FRAMEBUFFER_RENDERBUFFER,
            Command::FramebufferTextureLayer { .. } => op::FRAMEBUFFER_TEXTURE_LAYER,
            Command::BlitFramebuffer { .. } => op::BLIT_FRAMEBUFFER,
            Command::CreateQuery { .. } => op::CREATE_QUERY,
            Command::DeleteQuery { .. } => op::DELETE_QUERY,
            Command::BeginQuery { .. } => op::BEGIN_QUERY,
            Command::EndQuery { .. } => op::END_QUERY,
            Command::BindUniformBuffer { .. } => op::BIND_UNIFORM_BUFFER,
            Command::UniformBlockBinding { .. } => op::UNIFORM_BLOCK_BINDING,
            Command::PrimitiveRestart { .. } => op::PRIMITIVE_RESTART,
        }
    }

    /// The payload of the record.
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    fn encode_payload(&self, w: &mut Writer) {
        match self {
            Command::UseContext { context: id }
            | Command::CreateBuffer { buffer: id }
            | Command::DeleteBuffer { buffer: id }
            | Command::CreateTexture { texture: id }
            | Command::DeleteTexture { texture: id }
            | Command::CreateFramebuffer { framebuffer: id }
            | Command::DeleteFramebuffer { framebuffer: id }
            | Command::DeleteShader { shader: id }
            | Command::CreateProgram { program: id }
            | Command::DeleteProgram { program: id }
            | Command::EnableVertexAttribArray { index: id }
            | Command::DisableVertexAttribArray { index: id }
            | Command::ActiveTexture { unit: id }
            | Command::Clear { mask: id }
            | Command::CreateVertexArray { vertex_array: id }
            | Command::DeleteVertexArray { vertex_array: id } => w.u32(*id),
            Command::CreateShader { shader, kind } => {
                w.u32(*shader);
                w.u32(kind.gl());
            }
            Command::CompileShader {
                shader: id,
                source: data,
            }
            | Command::LinkProgram {
                program: id,
                uniforms: data,
            } => {
                w.u32(*id);
                write_data(w, data);
            }
            Command::AttachShader { program, shader }
            | Command::DetachShader { program, shader } => {
                w.u32(*program);
                w.u32(*shader);
            }
            Command::UseProgram { program } => w.u32(program.unwrap_or(0)),
            Command::Uniform { location, values } => {
                w.u32(*location);
                write_uniform(w, values);
            }
            Command::BindBuffer { target, buffer } => {
                w.u32(target.gl());
                w.u32(buffer.unwrap_or(0));
            }
            Command::BufferData {
                target,
                source,
                usage,
            } => {
                w.u32(target.gl());
                w.u32(usage.gl());
                match source {
                    BufferSource::Data(data) => {
                        w.u8(0);
                        write_data(w, data);
                    }
                    BufferSource::Zeroed(size) => {
                        w.u8(1);
                        w.u64(*size);
                    }
                }
            }
            Command::VertexAttribPointer {
                index,
                size,
                kind,
                normalized,
                stride,
                offset,
            } => {
                w.u32(*index);
                w.u8(*size);
                w.u32(kind.gl());
                w.bool(*normalized);
                w.u32(*stride);
                w.u32(*offset);
            }
            Command::DrawArrays { mode, first, count } => {
                w.u32(mode.gl());
                w.u32(*first);
                w.u32(*count);
            }
            Command::DrawElements {
                mode,
                count,
                kind,
                offset,
            } => {
                w.u32(mode.gl());
                w.u32(*count);
                w.u32(kind.gl());
                w.u32(*offset);
            }
            Command::Enable { capability } | Command::Disable { capability } => {
                w.u32(capability.gl());
            }
            Command::BlendFunc {
                source,
                destination,
            } => {
                w.u32(source.gl());
                w.u32(destination.gl());
            }
            Command::DepthMask { write } => w.bool(*write),
            Command::Viewport {
                x,
                y,
                width,
                height,
            } => {
                w.i32(*x);
                w.i32(*y);
                w.u32(*width);
                w.u32(*height);
            }
            Command::BindTexture { target, texture } => {
                w.u32(target.gl());
                w.u32(texture.unwrap_or(0));
            }
            Command::TexParameter {
                target,
                parameter,
                value,
            } => {
                w.u32(target.gl());
                w.u32(parameter.gl());
                w.i32(*value);
            }
            Command::TexParameterFloat {
                target,
                parameter,
                value,
            } => {
                w.u32(target.gl());
                w.u32(parameter.gl());
                w.u32(value.to_bits());
            }
            Command::TexStorage2d {
                target,
                levels,
                format,
                width,
                height,
            } => {
                w.u32(target.gl());
                w.u32(*levels);
                w.u32(format.gl());
                w.u32(*width);
                w.u32(*height);
            }
            Command::TexStorage3d {
                target,
                levels,
                format,
                size,
            } => {
                w.u32(target.gl());
                w.u32(*levels);
                w.u32(format.gl());
                for &v in size {
                    w.u32(v);
                }
            }
            Command::TexSubImage3d {
                target,
                level,
                offset,
                size,
                format,
                kind,
                store,
                pixels,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                offset.iter().chain(size).for_each(|&v| w.u32(v));
                w.u32(format.gl());
                w.u32(kind.gl());
                store.encode(w);
                write_data(w, pixels);
            }
            Command::GenerateMipmap { target } => w.u32(target.gl()),
            Command::BindFramebuffer {
                target,
                framebuffer,
            } => {
                w.u32(target.gl());
                w.u32(framebuffer.unwrap_or(0));
            }
            Command::FramebufferTexture2d {
                target,
                attachment,
                texture_target,
                texture,
                level,
            } => {
                w.u32(target.gl());
                w.u32(attachment.gl());
                w.u32(texture_target.gl());
                w.u32(texture.unwrap_or(0));
                w.u32(*level);
            }
            Command::DrawBuffers { buffers } => {
                w.u32(buffers.len() as u32);
                for buffer in buffers {
                    w.u32(buffer.gl());
                }
            }
            Command::ReadBuffer { source } => w.u32(source.gl()),
            _ => self.encode_state(w),
        }
    }

    /// The payload of the records of the fixed-function state, buffer ranges,
    /// vertex arrays and instanced draws.
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    fn encode_state(&self, w: &mut Writer) {
        let floats =
            |w: &mut Writer, values: &[f32]| values.iter().for_each(|v| w.u32(v.to_bits()));
        match self {
            Command::ClearColor { color } | Command::BlendColor { color } => floats(w, color),
            Command::ClearDepth { depth: value } | Command::LineWidth { width: value } => {
                floats(w, &[*value]);
            }
            Command::ClearStencil { value } => w.i32(*value),
            Command::ColorMask { mask } => mask.iter().for_each(|m| w.bool(*m)),
            Command::DepthFunc { func } => w.u32(func.gl()),
            Command::DepthRange { near, far } => floats(w, &[*near, *far]),
            Command::PolygonOffset { factor, units } => floats(w, &[*factor, *units]),
            Command::CullFace { face } => w.u32(face.gl()),
            Command::FrontFace { mode } => w.u32(mode.gl()),
            Command::BlendEquation { rgb, alpha } => {
                w.u32(rgb.gl());
                w.u32(alpha.gl());
            }
            Command::BlendFuncSeparate {
                source_rgb,
                destination_rgb,
                source_alpha,
                destination_alpha,
            } => {
                for factor in [source_rgb, destination_rgb, source_alpha, destination_alpha] {
                    w.u32(factor.gl());
                }
            }
            Command::StencilFunc {
                face,
                func,
                reference,
                mask,
            } => {
                w.u32(face.gl());
                w.u32(func.gl());
                w.i32(*reference);
                w.u32(*mask);
            }
            Command::StencilOp {
                face,
                fail,
                depth_fail,
                pass,
            } => {
                w.u32(face.gl());
                for action in [fail, depth_fail, pass] {
                    w.u32(action.gl());
                }
            }
            Command::StencilMask { face, mask } => {
                w.u32(face.gl());
                w.u32(*mask);
            }
            Command::Scissor {
                x,
                y,
                width,
                height,
            } => {
                w.i32(*x);
                w.i32(*y);
                w.u32(*width);
                w.u32(*height);
            }
            Command::SampleCoverage { value, invert } => {
                floats(w, &[*value]);
                w.bool(*invert);
            }
            Command::Hint { target, mode } => {
                w.u32(target.gl());
                w.u32(mode.gl());
            }
            Command::ClearBuffer { drawbuffer, value } => {
                w.u32(*drawbuffer);
                write_clear_value(w, value);
            }
            Command::BufferSubData {
                target,
                offset,
                data,
            } => {
                w.u32(target.gl());
                w.u64(*offset);
                write_data(w, data);
            }
            Command::CopyBufferSubData {
                read,
                write,
                read_offset,
                write_offset,
                size,
            } => {
                w.u32(read.gl());
                w.u32(write.gl());
                w.u64(*read_offset);
                w.u64(*write_offset);
                w.u64(*size);
            }
            Command::VertexAttrib { index, value } => {
                w.u32(*index);
                write_vec4(w, value);
            }
            Command::VertexAttribIPointer {
                index,
                size,
                kind,
                stride,
                offset,
            } => {
                w.u32(*index);
                w.u8(*size);
                w.u32(kind.gl());
                w.u32(*stride);
                w.u32(*offset);
            }
            Command::VertexAttribDivisor { index, divisor } => {
                w.u32(*index);
                w.u32(*divisor);
            }
            Command::DrawArraysInstanced {
                mode,
                first,
                count,
                instances,
            } => {
                w.u32(mode.gl());
                w.u32(*first);
                w.u32(*count);
                w.u32(*instances);
            }
            Command::DrawElementsInstanced {
                mode,
                count,
                kind,
                offset,
                instances,
            } => {
                w.u32(mode.gl());
                w.u32(*count);
                w.u32(kind.gl());
                w.u32(*offset);
                w.u32(*instances);
            }
            Command::BindVertexArray { vertex_array } => w.u32(vertex_array.unwrap_or(0)),
            _ => self.encode_textures(w),
        }
    }

    /// The payload of the records of textures and samplers.
    fn encode_textures(&self, w: &mut Writer) {
        match self {
            Command::TexImage {
                target,
                level,
                internal,
                size,
                format,
                kind,
                store,
                pixels,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                w.u32(internal.gl());
                for &v in size {
                    w.u32(v);
                }
                w.u32(format.gl());
                w.u32(kind.gl());
                store.encode(w);
                match pixels {
                    None => w.u8(0),
                    Some(data) => {
                        w.u8(1);
                        write_data(w, data);
                    }
                }
            }
            Command::TexSubImage2d {
                target,
                level,
                offset,
                size,
                format,
                kind,
                store,
                pixels,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                offset.iter().chain(size).for_each(|&v| w.u32(v));
                w.u32(format.gl());
                w.u32(kind.gl());
                store.encode(w);
                write_data(w, pixels);
            }
            Command::CopyTexSubImage {
                target,
                level,
                offset,
                x,
                y,
                width,
                height,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                offset
                    .iter()
                    .chain([x, y, width, height])
                    .for_each(|&v| w.u32(v));
            }
            Command::CreateSampler { sampler } | Command::DeleteSampler { sampler } => {
                w.u32(*sampler);
            }
            Command::BindSampler { unit, sampler } => {
                w.u32(*unit);
                w.u32(sampler.unwrap_or(0));
            }
            Command::SamplerParameter {
                sampler,
                parameter,
                value,
            } => {
                w.u32(*sampler);
                w.u32(parameter.gl());
                w.i32(*value);
            }
            Command::SamplerParameterFloat {
                sampler,
                parameter,
                value,
            } => {
                w.u32(*sampler);
                w.u32(parameter.gl());
                w.u32(value.to_bits());
            }
            _ => self.encode_framebuffers(w),
        }
    }

    /// The payload of the records of renderbuffers, layers,
    /// blits, queries).
    fn encode_framebuffers(&self, w: &mut Writer) {
        match self {
            Command::CreateRenderbuffer { renderbuffer: id }
            | Command::DeleteRenderbuffer { renderbuffer: id }
            | Command::CreateQuery { query: id }
            | Command::DeleteQuery { query: id } => w.u32(*id),
            Command::RenderbufferStorage {
                renderbuffer,
                samples,
                format,
                width,
                height,
            } => {
                for v in [*renderbuffer, *samples, format.gl(), *width, *height] {
                    w.u32(v);
                }
            }
            Command::FramebufferRenderbuffer {
                target,
                attachment,
                renderbuffer,
            } => {
                w.u32(target.gl());
                w.u32(attachment.gl());
                w.u32(renderbuffer.unwrap_or(0));
            }
            Command::FramebufferTextureLayer {
                target,
                attachment,
                texture,
                level,
                layer,
            } => {
                for v in [
                    target.gl(),
                    attachment.gl(),
                    texture.unwrap_or(0),
                    *level,
                    *layer,
                ] {
                    w.u32(v);
                }
            }
            Command::BlitFramebuffer {
                source,
                destination,
                mask,
                linear,
            } => {
                source.iter().chain(destination).for_each(|&v| w.i32(v));
                w.u32(*mask);
                w.bool(*linear);
            }
            Command::BeginQuery { target, query } => {
                w.u32(target.gl());
                w.u32(*query);
            }
            Command::EndQuery { target, serial } => {
                w.u32(target.gl());
                w.u32(*serial);
            }
            Command::BindUniformBuffer {
                index,
                buffer,
                range,
            } => {
                w.u32(*index);
                w.u32(buffer.unwrap_or(0));
                w.bool(range.is_some());
                let (offset, size) = range.unwrap_or((0, 0));
                w.u64(offset);
                w.u64(size);
            }
            Command::UniformBlockBinding {
                program,
                block,
                binding,
            } => {
                w.u32(*program);
                w.str(block);
                w.u32(*binding);
            }
            Command::PrimitiveRestart { on } => w.bool(*on),
            Command::Ext(command) => command.encode(w),
            _ => {}
        }
    }

    /// The size limits that the encoder checks (the decoder checks them
    /// again): inline data and lists.
    fn check_sizes(&self) -> Result<(), Error> {
        let inline = |data: &Data<'_>| match data {
            Data::Inline(bytes) if bytes.len() > INLINE_DATA_MAX => Err(Error::TooLong {
                what: "inline data",
                len: bytes.len() as u64,
                max: INLINE_DATA_MAX as u64,
            }),
            _ => Ok(()),
        };
        match self {
            Command::Ext(command) => command.data().map_or(Ok(()), inline),
            Command::CompileShader { source: data, .. }
            | Command::LinkProgram { uniforms: data, .. }
            | Command::TexSubImage3d { pixels: data, .. }
            | Command::TexSubImage2d { pixels: data, .. }
            | Command::TexImage {
                pixels: Some(data), ..
            }
            | Command::BufferSubData { data, .. }
            | Command::BufferData {
                source: BufferSource::Data(data),
                ..
            } => inline(data),
            Command::DrawBuffers { buffers } if buffers.len() > MAX_DRAW_BUFFERS => {
                Err(Error::TooLong {
                    what: "draw buffers",
                    len: buffers.len() as u64,
                    max: MAX_DRAW_BUFFERS as u64,
                })
            }
            Command::Uniform { values, .. } if values.len() > MAX_UNIFORM_VALUES as usize => {
                Err(Error::TooLong {
                    what: "uniform values",
                    len: values.len() as u64,
                    max: u64::from(MAX_UNIFORM_VALUES),
                })
            }
            Command::UniformBlockBinding { block, .. } if block.len() > MAX_UNIFORM_NAME => {
                Err(Error::TooLong {
                    what: "uniform block name",
                    len: block.len() as u64,
                    max: MAX_UNIFORM_NAME as u64,
                })
            }
            // The shape that the decoder checks.
            Command::Uniform { values, .. } if !values.shape_ok() => Err(Error::OutOfRange {
                what: "uniform components",
                value: values.len() as u64,
            }),
            _ => Ok(()),
        }
    }
}

/// The browser's side: appends records to a command buffer of a fixed
/// capacity.
#[derive(Debug)]
pub struct Encoder {
    writer: Writer,
    capacity: usize,
}

impl Encoder {
    /// An empty buffer that holds at most `capacity` bytes.
    pub fn new(capacity: usize) -> Encoder {
        Encoder {
            writer: Writer::default(),
            capacity,
        }
    }

    /// Appends the record of `command`. [`Error::Full`] if it does not fit
    /// (the buffer is unchanged: the browser flushes and pushes again); an
    /// error for inline data or lists over the protocol's sizes.
    pub fn push(&mut self, command: &Command<'_>) -> Result<(), Error> {
        command.check_sizes()?;
        let start = self.writer.bytes.len();
        self.writer.u32(command.op());
        self.writer.u32(0);
        command.encode_payload(&mut self.writer);
        let end = self.writer.bytes.len();
        if end > self.capacity {
            self.writer.bytes.truncate(start);
            return Err(Error::Full);
        }
        let len = (end - start - 8) as u32;
        self.writer.bytes[start + 4..start + 8].copy_from_slice(&len.to_le_bytes());
        Ok(())
    }

    /// The records so far.
    pub fn bytes(&self) -> &[u8] {
        &self.writer.bytes
    }

    /// True if no record was pushed since the last clear.
    pub fn is_empty(&self) -> bool {
        self.writer.bytes.is_empty()
    }

    /// Removes all records (after a flush).
    pub fn clear(&mut self) {
        self.writer.bytes.clear();
    }

    /// Removes the records after the first `len` bytes (a length that
    /// [`Encoder::bytes`] had before a push).
    pub(crate) fn truncate(&mut self, len: usize) {
        self.writer.bytes.truncate(len);
    }
}

/// The bytes of a uniform list for [`Command::LinkProgram`].
pub fn encode_uniform_names(names: &[UniformName]) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(names.len() as u32);
    for uniform in names {
        w.str(&uniform.name);
        w.u32(uniform.size);
    }
    w.bytes
}
