//! The records of the fixed-function state, buffer ranges, vertex arrays and
//! instanced draws (a group of [`Live::execute`](super::Live)).

use swb_gl_ffi::{AttribValue, GL_COLOR, GL_DEPTH, GL_STENCIL};
use swb_gpu_ipc::{ClearValue, Command, Face, Vec4Value};

use super::{Env, Live, Lost, bytes, drawn, optional, refuse};

impl Live {
    /// The records of the fixed-function state (the values that
    /// the drawing buffer's own work restores go to `PageState`),
    /// `clearBuffer*`, buffer ranges, vertex attributes and arrays, the
    /// instanced draws.
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    pub(super) fn execute_state_and_draws(
        &mut self,
        command: &Command<'_>,
        env: &mut Env<'_>,
    ) -> Result<(), Lost> {
        let gl = &mut self.gl;
        let objects = &mut self.objects;
        let state = &mut self.state;
        let usable = objects.in_use.as_ref().is_some_and(|p| p.usable);
        match command {
            Command::ClearColor { color } => {
                gl.clear_color(*color)?;
                state.clear_color = *color;
            }
            Command::ClearDepth { depth } => {
                gl.clear_depth(*depth)?;
                state.clear_depth = *depth;
            }
            Command::ClearStencil { value } => {
                gl.clear_stencil(*value)?;
                state.clear_stencil = *value;
            }
            Command::ColorMask { mask } => {
                gl.color_mask(*mask)?;
                state.color_mask = *mask;
            }
            Command::StencilMask { face, mask } => {
                gl.stencil_mask_separate(face.gl(), *mask)?;
                if *face != Face::Back {
                    state.stencil_mask = *mask;
                }
                if *face != Face::Front {
                    state.stencil_back_mask = *mask;
                }
            }
            Command::DepthFunc { func } => gl.depth_func(func.gl())?,
            Command::DepthRange { near, far } => gl.depth_range(*near, *far)?,
            Command::CullFace { face } => gl.cull_face(face.gl())?,
            Command::FrontFace { mode } => gl.front_face(mode.gl())?,
            Command::BlendEquation { rgb, alpha } => gl.blend_equation(rgb.gl(), alpha.gl())?,
            Command::BlendFuncSeparate {
                source_rgb,
                destination_rgb,
                source_alpha,
                destination_alpha,
            } => gl.blend_func_separate(
                [source_rgb, destination_rgb, source_alpha, destination_alpha].map(|f| f.gl()),
            )?,
            Command::BlendColor { color } => gl.blend_color(*color)?,
            Command::StencilFunc {
                face,
                func,
                reference,
                mask,
            } => gl.stencil_func(face.gl(), func.gl(), *reference, *mask)?,
            Command::StencilOp {
                face,
                fail,
                depth_fail,
                pass,
            } => gl.stencil_op(face.gl(), [fail.gl(), depth_fail.gl(), pass.gl()])?,
            Command::Scissor {
                x,
                y,
                width,
                height,
            } => gl.scissor(*x, *y, *width as i32, *height as i32)?,
            Command::LineWidth { width } => gl.line_width(*width)?,
            Command::PolygonOffset { factor, units } => gl.polygon_offset(*factor, *units)?,
            Command::SampleCoverage { value, invert } => gl.sample_coverage(*value, *invert)?,
            Command::Hint { target, mode } => gl.hint(target.gl(), mode.gl())?,
            Command::ClearBuffer { drawbuffer, value } => {
                if *drawbuffer >= env.limits.draw_buffers {
                    return Err(refuse("a draw buffer past the driver's limit"));
                }
                let index = *drawbuffer as i32;
                match value {
                    ClearValue::Color(Vec4Value::Float(v)) => {
                        gl.clear_buffer_float(GL_COLOR, index, v)?;
                    }
                    ClearValue::Color(Vec4Value::Int(v)) => {
                        gl.clear_buffer_int(GL_COLOR, index, v)?;
                    }
                    ClearValue::Color(Vec4Value::Uint(v)) => gl.clear_buffer_uint(index, v)?,
                    ClearValue::Depth(depth) => {
                        gl.clear_buffer_float(GL_DEPTH, 0, &[*depth, 0.0, 0.0, 0.0])?;
                    }
                    ClearValue::Stencil(stencil) => {
                        gl.clear_buffer_int(GL_STENCIL, 0, &[*stencil, 0, 0, 0])?;
                    }
                    ClearValue::DepthStencil { depth, stencil } => {
                        gl.clear_buffer_depth_stencil(*depth, *stencil)?;
                    }
                }
            }
            Command::BufferSubData {
                target,
                offset,
                data,
            } => {
                let bytes = bytes(data, env.transfer)?;
                gl.buffer_sub_data(target.gl(), *offset, bytes)?;
            }
            Command::CopyBufferSubData {
                read,
                write,
                read_offset,
                write_offset,
                size,
            } => gl.copy_buffer_sub_data(
                [read.gl(), write.gl()],
                *read_offset,
                *write_offset,
                *size,
            )?,
            Command::VertexAttrib { index, value } => {
                let value = match *value {
                    Vec4Value::Float(v) => AttribValue::Float(v),
                    Vec4Value::Int(v) => AttribValue::Int(v),
                    Vec4Value::Uint(v) => AttribValue::Uint(v),
                };
                gl.vertex_attrib(*index, &value)?;
            }
            Command::VertexAttribIPointer {
                index,
                size,
                kind,
                stride,
                offset,
            } => gl.vertex_attrib_i_pointer(
                *index,
                i32::from(*size),
                kind.gl(),
                *stride as i32,
                u64::from(*offset),
            )?,
            Command::VertexAttribDivisor { index, divisor } => {
                gl.vertex_attrib_divisor(*index, *divisor)?;
            }
            Command::DrawArraysInstanced {
                mode,
                first,
                count,
                instances,
            } => {
                if usable {
                    let instances = Some(*instances as i32);
                    drawn(
                        gl.draw_arrays_instanced(
                            mode.gl(),
                            *first as i32,
                            *count as i32,
                            instances,
                        ),
                        env,
                    )?;
                }
            }
            Command::DrawElementsInstanced {
                mode,
                count,
                kind,
                offset,
                instances,
            } => {
                if usable {
                    let (offset, instances) = (u64::from(*offset), Some(*instances as i32));
                    drawn(
                        gl.draw_elements_instanced(
                            mode.gl(),
                            *count as i32,
                            kind.gl(),
                            offset,
                            instances,
                        ),
                        env,
                    )?;
                }
            }
            Command::CreateVertexArray { vertex_array } => {
                objects
                    .vertex_arrays
                    .insert(*vertex_array, gl.create_vertex_array()?);
            }
            Command::DeleteVertexArray { vertex_array } => {
                if let Some(handle) = objects.vertex_arrays.remove(vertex_array) {
                    gl.delete_vertex_array(handle)?;
                }
            }
            Command::BindVertexArray { vertex_array } => {
                let handle = optional(&objects.vertex_arrays, *vertex_array)?;
                gl.bind_vertex_array(handle)?;
            }
            other => return self.execute_textures(other, env),
        }
        Ok(())
    }
}
