//! The records of shaders, programs, uniforms and buffer data (a group of
//! [`Live::execute`](super::Live)).

use swb_gl_ffi::{BufferData, Bytes};
use swb_gpu_ipc::{BufferSource, Command, UniformName, UniformValues};

use super::{Env, Live, Lost, ProgramObject, bytes, copy, link, optional, refuse, use_program};

impl Live {
    /// The records of shaders, programs, uniforms, uniform buffers,
    /// `bindBuffer` and `bufferData`.
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    pub(super) fn execute_objects(
        &mut self,
        command: &Command<'_>,
        uniform_names: Option<&[UniformName]>,
        env: &mut Env<'_>,
    ) -> Result<(), Lost> {
        let gl = &mut self.gl;
        let objects = &mut self.objects;
        match command {
            Command::CreateShader { shader, kind } => {
                objects
                    .shaders
                    .insert(*shader, (gl.create_shader(kind.gl())?, *kind));
            }
            Command::DeleteShader { shader } => {
                if let Some((handle, _)) = objects.shaders.remove(shader) {
                    gl.delete_shader(handle)?;
                }
            }
            Command::CreateProgram { program } => {
                let object = ProgramObject {
                    program: gl.create_program()?,
                    attached: Vec::new(),
                    linked: false,
                    uniforms: Vec::new(),
                };
                objects.programs.insert(*program, object);
            }
            Command::DeleteProgram { program } => {
                if let Some(object) = objects.programs.remove(program) {
                    gl.delete_program(object.program)?;
                }
            }
            Command::CompileShader { shader, source } => {
                let (handle, _) = objects
                    .shaders
                    .get(shader)
                    .ok_or_else(|| refuse("shader"))?;
                let source = copy(source, env.transfer)?;
                gl.shader_source(handle, &source)?;
                gl.compile_shader(handle)?;
            }
            Command::AttachShader { program, shader } => {
                let object = objects
                    .programs
                    .get_mut(program)
                    .ok_or_else(|| refuse("program"))?;
                let (handle, _) = objects
                    .shaders
                    .get(shader)
                    .ok_or_else(|| refuse("shader"))?;
                gl.attach_shader(&object.program, handle)?;
                object.attached.push(*shader);
            }
            Command::DetachShader { program, shader } => {
                let object = objects
                    .programs
                    .get_mut(program)
                    .ok_or_else(|| refuse("program"))?;
                let (handle, _) = objects
                    .shaders
                    .get(shader)
                    .ok_or_else(|| refuse("shader"))?;
                let Some(at) = object.attached.iter().position(|s| s == shader) else {
                    return Err(refuse("a shader that is not attached"));
                };
                gl.detach_shader(&object.program, handle)?;
                object.attached.remove(at);
            }
            Command::LinkProgram { program, .. } => {
                link(
                    gl,
                    objects,
                    *program,
                    uniform_names.unwrap_or_default(),
                    env,
                )?;
            }
            Command::UseProgram { program } => use_program(gl, objects, *program)?,
            Command::Uniform { location, values } => {
                let in_use = objects.in_use.as_ref().filter(|p| p.usable);
                let Some(Some(location)) = in_use.and_then(|p| p.uniforms.get(*location as usize))
                else {
                    // The driver did not keep the uniform, or rejected the
                    // program: nothing to set.
                    return Ok(());
                };
                match values {
                    UniformValues::Float { components, values } => {
                        gl.uniform_float(location, usize::from(*components), values)?;
                    }
                    UniformValues::Int { components, values } => {
                        gl.uniform_int(location, usize::from(*components), values)?;
                    }
                    UniformValues::Uint { components, values } => {
                        gl.uniform_uint(location, usize::from(*components), values)?;
                    }
                    UniformValues::Matrix {
                        columns,
                        rows,
                        values,
                    } => {
                        gl.uniform_matrix(
                            location,
                            usize::from(*columns),
                            usize::from(*rows),
                            values,
                        )?;
                    }
                }
            }
            Command::BindBuffer { target, buffer } => {
                let handle = optional(&objects.buffers, *buffer)?;
                gl.bind_buffer(target.gl(), handle)?;
            }
            Command::BindUniformBuffer {
                index,
                buffer,
                range,
            } => {
                let handle = optional(&objects.buffers, *buffer)?;
                gl.bind_uniform_buffer(*index, handle, *range)?;
            }
            Command::PrimitiveRestart { on } => gl.primitive_restart(*on)?,
            Command::UniformBlockBinding {
                program,
                block,
                binding,
            } => {
                let object = objects
                    .programs
                    .get(program)
                    .ok_or_else(|| refuse("program"))?;
                // A program that the driver rejected has no blocks, and
                // its draws are dropped.
                if object.linked
                    && let Some(index) = gl.uniform_block_index(&object.program, block)?
                {
                    gl.uniform_block_binding(&object.program, index, *binding)?;
                }
            }
            Command::BufferData {
                target,
                source,
                usage,
            } => match source {
                BufferSource::Data(data) => {
                    let bytes = bytes(data, env.transfer)?;
                    gl.buffer_data(target.gl(), BufferData::Bytes(bytes), usage.gl())?;
                }
                BufferSource::Zeroed(size) => {
                    gl.buffer_data(target.gl(), BufferData::Size(*size), usage.gl())?;
                    // Not past an `OUT_OF_MEMORY` of the allocation.
                    self.driver_errors(command, env)?;
                    let gl = &self.gl;
                    let mut offset = 0;
                    while offset < *size {
                        let part = (*size - offset).min(env.zeros.len() as u64) as usize;
                        let zeros = env.zeros.get(..part).unwrap_or_default();
                        gl.buffer_sub_data(target.gl(), offset, Bytes::Slice(zeros))?;
                        offset += part as u64;
                    }
                }
            },
            // `Live::execute` sends only the records above here.
            other => {
                return Err(refuse(&format!(
                    "an unknown record {}",
                    super::describe(other)
                )));
            }
        }
        Ok(())
    }
}
