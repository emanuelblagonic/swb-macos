//! One command record on a live context (ADR 0060 sections 2, 3 and 6).
//!
//! The browser validated the record by the WebGL rules and the decoder
//! checked it against the protocol's caps; here the GPU process checks it
//! again where the driver's own limits are lower than the caps (texture
//! sizes and layers, texture units, draw buffers and color attachments),
//! maps the browser's ids to the driver's objects, and keeps the state that
//! the drawing buffer needs ([`PageState`]). Data comes from the record or
//! from the transfer area; `BufferData::Zeroed` fills its zeros in parts of
//! [`ZERO_PART`] bytes, never the whole size at once.
//!
//! After each call the GPU process asks the driver for its errors:
//! `OUT_OF_MEMORY` loses the context (its state is undefined, OpenGL ES
//! 3.0.6 §2.5), `CONTEXT_LOST` starts the reset check, and any other code
//! is a gap in the browser's validation: logged with the command and
//! reported in `Errors`.

use std::collections::HashMap;

use swb_gl_ffi::{
    AttribValue, Buffer, BufferData, Bytes, BytesMut, Framebuffer, GL_COLOR, GL_COLOR_ATTACHMENT0,
    GL_CONTEXT_LOST, GL_DEPTH, GL_LINEAR, GL_NEAREST, GL_NO_ERROR, GL_NONE, GL_OUT_OF_MEMORY,
    GL_STENCIL, GlContext, PixelLayout, Program, Query, Renderbuffer, Sampler, Shader,
    SharedMemory, Texture, UniformLocation, VertexArray, group_size,
};
use swb_gpu_ipc::{
    Attachment, BufferSource, Capability, ClearValue, ColorBuffer, Command, Data, ErrorCode,
    ExtCommand, Face, FramebufferTarget, ImageTarget, LossReason, PixelFormat, PixelStore,
    PixelType, QueryTarget, ShaderKind, TextureTarget, ToBrowser, UniformName, UniformValues,
    Vec4Value, cut_log,
};

use crate::drawing::{DrawingBuffer, PageBindings, PageState};

mod compressed;
mod levels;
mod pixel_buffers;
mod transform_feedback;

/// The size of the parts in which `BufferData::Zeroed` fills its zeros.
pub(crate) const ZERO_PART: usize = 1 << 20;

/// The driver's limits that the GPU process checks itself (from `Ready`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DriverLimits {
    pub(crate) texture_size: u32,
    pub(crate) cube_map_size: u32,
    pub(crate) texture_3d_size: u32,
    pub(crate) array_layers: u32,
    pub(crate) renderbuffer_size: u32,
    pub(crate) viewport: [u32; 2],
    pub(crate) samples: i64,
    pub(crate) texture_units: u32,
    pub(crate) draw_buffers: u32,
    pub(crate) color_attachments: u32,
    /// The extensions of `Ready`: the process refuses the enums of every
    /// other one (ADR 0181 section 2).
    pub(crate) extensions: swb_gpu_ipc::ExtensionSet,
    /// The largest anisotropy of a texture or sampler; 0 without the
    /// extension.
    pub(crate) max_anisotropy: u32,
}

impl Default for DriverLimits {
    /// The minimums of OpenGL ES 3.0.6 (Table 6.31 and on).
    fn default() -> DriverLimits {
        DriverLimits {
            texture_size: 2048,
            cube_map_size: 2048,
            texture_3d_size: 256,
            array_layers: 256,
            renderbuffer_size: 2048,
            viewport: [2048, 2048],
            samples: 4,
            texture_units: 32,
            draw_buffers: 4,
            color_attachments: 4,
            extensions: swb_gpu_ipc::ExtensionSet::EMPTY,
            max_anisotropy: 0,
        }
    }
}

/// Why a command ended its context.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Lost {
    /// The context is lost for this reason.
    Reason(LossReason),
    /// The driver said `CONTEXT_LOST`: check the reset status.
    Reset,
}

impl From<swb_gl_ffi::Error> for Lost {
    fn from(error: swb_gl_ffi::Error) -> Lost {
        log::warn!("the safe layer refused a call: {error}");
        Lost::Reason(LossReason::BadCommand)
    }
}

impl From<crate::drawing::Failed> for Lost {
    fn from(failed: crate::drawing::Failed) -> Lost {
        log::warn!("the drawing buffer: {}{}", failed.0, crate::limit_note());
        Lost::Reason(LossReason::BadCommand)
    }
}

/// The result of a draw call of the safe layer. A draw that would read
/// outside a buffer is not done and gives `INVALID_OPERATION`, as WebGL
/// says (WebGL 1.0 §6.6, "Enabled Vertex Attributes and Range Checking");
/// the context lives on. The safe layer gives this result only where the
/// driver has no robust buffer access (macOS, ADR 0179). Any other refusal
/// ends the context.
fn drawn(result: Result<(), swb_gl_ffi::Error>, env: &mut Env<'_>) -> Result<(), Lost> {
    match result {
        Err(swb_gl_ffi::Error::OutOfRange) => {
            log::warn!("a draw would read outside a buffer: not done");
            if !env.errors.contains(&ErrorCode::InvalidOperation) {
                env.errors.push(ErrorCode::InvalidOperation);
            }
            Ok(())
        }
        other => Ok(other?),
    }
}

/// A command that breaks a rule that the browser checks: the context ends.
fn refuse(why: &str) -> Lost {
    log::warn!("a record breaks the driver's limits or the protocol: {why}");
    Lost::Reason(LossReason::BadCommand)
}

/// A program object and what its last link gave.
#[derive(Debug)]
struct ProgramObject {
    program: Program,
    /// The ids of the attached shaders, in attach order.
    attached: Vec<u32>,
    /// The driver linked it.
    linked: bool,
    /// The driver's location of each uniform element of the link's list.
    uniforms: Vec<Option<UniformLocation>>,
}

/// The executable in use (it stays after the program is deleted).
#[derive(Debug)]
struct InUse {
    /// The driver linked it; draws and uniforms of a program that the
    /// driver rejected are dropped.
    usable: bool,
    uniforms: Vec<Option<UniformLocation>>,
}

/// A query object and its last end.
#[derive(Debug)]
struct QueryObject {
    query: Query,
    /// The `serial` of its last `EndQuery`.
    last_end: Option<u32>,
    /// It is active (between `BeginQuery` and `EndQuery`).
    active: bool,
}

/// What a query of a completed flush gives ([`Live::query_result`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QueryAnswer {
    /// The query is gone, active again or ended again later: no result.
    Skip,
    /// The driver has no result yet.
    NotReady,
    /// `QUERY_RESULT`.
    Value(u32),
}

/// The driver's objects of a context, by the browser's ids.
#[derive(Debug, Default)]
struct Objects {
    buffers: HashMap<u32, Buffer>,
    textures: HashMap<u32, Texture>,
    framebuffers: HashMap<u32, Framebuffer>,
    renderbuffers: HashMap<u32, Renderbuffer>,
    queries: HashMap<u32, QueryObject>,
    /// The active query of each slot (`QueryTarget::slot`) and its target.
    active_queries: [Option<(u32, QueryTarget)>; 2],
    /// The framebuffer through which new renderbuffer images are cleared
    /// (made at the first one).
    scratch: Option<Framebuffer>,
    shaders: HashMap<u32, (Shader, ShaderKind)>,
    programs: HashMap<u32, ProgramObject>,
    vertex_arrays: HashMap<u32, VertexArray>,
    samplers: HashMap<u32, Sampler>,
    feedbacks: HashMap<u32, swb_gl_ffi::TransformFeedback>,
    in_use: Option<InUse>,
    /// The id of the program in use.
    current: Option<u32>,
    /// The texture bindings and the compressed images (ADR 0181).
    compressed: compressed::Shadow,
    /// The level parameters of the immutable textures.
    levels: levels::Levels,
}

/// A context that the driver has.
#[derive(Debug)]
pub(crate) struct Live {
    pub(crate) gl: GlContext,
    pub(crate) drawing: DrawingBuffer,
    /// The frame image (width x height x 4 bytes).
    pub(crate) frame: SharedMemory,
    pub(crate) state: PageState,
    /// `preserveDrawingBuffer`.
    pub(crate) preserve: bool,
    objects: Objects,
}

/// What a command needs besides the context.
pub(crate) struct Env<'a> {
    /// The channel's transfer area.
    pub(crate) transfer: Option<&'a SharedMemory>,
    pub(crate) limits: &'a DriverLimits,
    /// The context's id (for the messages).
    pub(crate) context: u32,
    /// Messages for the browser (`ProgramFailed`).
    pub(crate) messages: &'a mut Vec<ToBrowser>,
    /// The driver's errors of this flush for the context.
    pub(crate) errors: &'a mut Vec<ErrorCode>,
    /// [`ZERO_PART`] zero bytes.
    pub(crate) zeros: &'a [u8],
    /// The queries that ended in this flush: (query, serial).
    pub(crate) ended_queries: &'a mut Vec<(u32, u32)>,
}

impl Live {
    /// A live context with its drawing buffer and frame image.
    pub(crate) fn new(
        gl: GlContext,
        drawing: DrawingBuffer,
        frame: SharedMemory,
        preserve: bool,
    ) -> Live {
        Live {
            gl,
            drawing,
            frame,
            state: PageState::default(),
            preserve,
            objects: Objects::default(),
        }
    }

    /// Presents the drawing buffer into the frame image (and clears it
    /// without `preserveDrawingBuffer`).
    pub(crate) fn present(&mut self) -> Result<(), Lost> {
        let range = self.frame.range(0, self.frame.len() as u64)?;
        let page = page_bindings(&self.objects, &self.state);
        self.drawing.copy_out(
            &mut self.gl,
            BytesMut::Shared(range),
            &self.state,
            Some(page),
            !self.preserve,
        )?;
        Ok(())
    }

    /// Copies the drawing buffer, resolved, as RGBA rows top first into
    /// `out` (`width * height * 4` bytes): a read of the canvas.
    pub(crate) fn copy_drawing_buffer(&mut self, out: BytesMut<'_>) -> Result<(), Lost> {
        let page = page_bindings(&self.objects, &self.state);
        self.drawing
            .copy_out(&mut self.gl, out, &self.state, Some(page), false)?;
        Ok(())
    }

    /// `readPixels` of the page's read framebuffer into `out`; false if
    /// the driver refused it (a gap in the browser's validation).
    #[allow(clippy::too_many_arguments, reason = "the arguments of readPixels")]
    pub(crate) fn read_pixels(
        &mut self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        format: u32,
        kind: u32,
        pack: &PixelLayout,
        out: BytesMut<'_>,
    ) -> Result<bool, Lost> {
        if self.state.read_framebuffer.is_none() {
            self.drawing.prepare_read(&self.gl, &self.state)?;
        }
        let read = self
            .gl
            .read_pixels(x, y, width, height, format, kind, pack, out);
        let page = page_bindings(&self.objects, &self.state);
        self.drawing.rebind(&self.gl, &self.state, Some(page))?;
        if let Err(error) = read {
            log::warn!("readPixels refused: {error}");
            return Ok(false);
        }
        match self.gl.get_error()? {
            GL_NO_ERROR => Ok(true),
            GL_OUT_OF_MEMORY => Err(Lost::Reason(LossReason::OutOfMemory)),
            GL_CONTEXT_LOST => Err(Lost::Reset),
            code => {
                log::warn!("the driver gave the error {code:#x} after readPixels");
                Ok(false)
            }
        }
    }

    /// `getBufferSubData`: `out.len()` bytes from `offset` of the buffer
    /// `buffer` into `out`; false if the buffer does not exist or the
    /// driver refused the range (a gap in the browser's validation).
    pub(crate) fn read_buffer(
        &mut self,
        buffer: u32,
        offset: u64,
        out: BytesMut<'_>,
    ) -> Result<bool, Lost> {
        let Some(handle) = self.objects.buffers.get(&buffer) else {
            return Ok(false);
        };
        let read = self.gl.read_buffer_range(handle, offset, out)?;
        match self.gl.get_error()? {
            GL_NO_ERROR => Ok(read),
            GL_OUT_OF_MEMORY => Err(Lost::Reason(LossReason::OutOfMemory)),
            GL_CONTEXT_LOST => Err(Lost::Reset),
            code => {
                log::warn!("the driver gave the error {code:#x} after getBufferSubData");
                Ok(false)
            }
        }
    }

    /// A new size of the drawing buffer with its new frame image.
    pub(crate) fn resize(
        &mut self,
        width: u32,
        height: u32,
        frame: SharedMemory,
    ) -> Result<(), Lost> {
        let page = page_bindings(&self.objects, &self.state);
        self.drawing
            .resize(&self.gl, width, height, &self.state, Some(page))?;
        self.frame = frame;
        match self.gl.get_error()? {
            GL_NO_ERROR => Ok(()),
            GL_CONTEXT_LOST => Err(Lost::Reset),
            _ => Err(Lost::Reason(LossReason::OutOfMemory)),
        }
    }

    /// Runs one record (not `UseContext`), then reads the driver's errors.
    pub(crate) fn run(
        &mut self,
        command: &Command<'_>,
        uniform_names: Option<&[UniformName]>,
        env: &mut Env<'_>,
    ) -> Result<(), Lost> {
        self.execute(command, uniform_names, env)?;
        self.driver_errors(command, env)
    }

    /// Reads the driver's error flags after `command`.
    pub(crate) fn driver_errors(
        &self,
        command: &Command<'_>,
        env: &mut Env<'_>,
    ) -> Result<(), Lost> {
        // One flag per code (OpenGL ES 3.0.6 §2.5): at most a few.
        for _ in 0..8 {
            match self.gl.get_error()? {
                GL_NO_ERROR => return Ok(()),
                GL_OUT_OF_MEMORY => return Err(Lost::Reason(LossReason::OutOfMemory)),
                GL_CONTEXT_LOST => return Err(Lost::Reset),
                code => {
                    log::warn!(
                        "the driver gave the error {code:#x} after {}",
                        describe(command)
                    );
                    if let Some(code) = ErrorCode::from_gl(code)
                        && !env.errors.contains(&code)
                    {
                        env.errors.push(code);
                    }
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    fn execute(
        &mut self,
        command: &Command<'_>,
        uniform_names: Option<&[UniformName]>,
        env: &mut Env<'_>,
    ) -> Result<(), Lost> {
        let limits = env.limits;
        let needed = command.extensions();
        if !needed.is_empty() && !needed.iter().any(|e| limits.extensions.has(*e)) {
            return Err(refuse(
                "an enum of an extension that the driver does not have",
            ));
        }
        let gl = &mut self.gl;
        let objects = &mut self.objects;
        match command {
            Command::UseContext { .. } => {}
            Command::Ext(ExtCommand::Feedback(command)) => {
                transform_feedback::execute(gl, objects, command)?;
            }
            Command::Ext(ExtCommand::DrawingFormat { format }) => {
                self.drawing.set_format(format.gl());
            }
            Command::Ext(command) => {
                if !self.execute_pixel_buffer(command, env)? {
                    self.objects
                        .compressed
                        .execute(&mut self.gl, command, env)?;
                }
                if let ExtCommand::CompressedTexStorage { target, levels, .. } = command {
                    let updates = self.objects.levels.stored(*target, *levels);
                    set_levels(&self.gl, *target, updates)?;
                }
            }
            Command::CreateBuffer { buffer } => {
                objects.buffers.insert(*buffer, gl.create_buffer()?);
            }
            Command::DeleteBuffer { buffer } => {
                if let Some(handle) = objects.buffers.remove(buffer) {
                    gl.delete_buffer(handle)?;
                }
            }
            Command::CreateTexture { texture } => {
                objects.textures.insert(*texture, gl.create_texture()?);
            }
            Command::DeleteTexture { texture } => {
                objects.compressed.delete(*texture);
                objects.levels.delete(*texture);
                if let Some(handle) = objects.textures.remove(texture) {
                    gl.delete_texture(handle)?;
                }
            }
            Command::CreateFramebuffer { framebuffer } => {
                objects
                    .framebuffers
                    .insert(*framebuffer, gl.create_framebuffer()?);
            }
            Command::DeleteFramebuffer { framebuffer } => {
                if let Some(handle) = objects.framebuffers.remove(framebuffer) {
                    gl.delete_framebuffer(handle)?;
                    // A bound framebuffer reverts to framebuffer 0 (OpenGL
                    // ES 3.0.6 §4.4.1), which is the drawing buffer here.
                    let state = &mut self.state;
                    let main = Some(self.drawing.framebuffer());
                    if state.draw_framebuffer == Some(*framebuffer) {
                        state.draw_framebuffer = None;
                        gl.bind_framebuffer(FramebufferTarget::DrawFramebuffer.gl(), main)?;
                    }
                    if state.read_framebuffer == Some(*framebuffer) {
                        state.read_framebuffer = None;
                        gl.bind_framebuffer(FramebufferTarget::ReadFramebuffer.gl(), main)?;
                    }
                }
            }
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
            Command::EnableVertexAttribArray { index } => gl.enable_vertex_attrib_array(*index)?,
            Command::DisableVertexAttribArray { index } => {
                gl.disable_vertex_attrib_array(*index)?;
            }
            Command::VertexAttribPointer {
                index,
                size,
                kind,
                normalized,
                stride,
                offset,
            } => gl.vertex_attrib_pointer(
                *index,
                i32::from(*size),
                kind.gl(),
                *normalized,
                *stride as i32,
                u64::from(*offset),
            )?,
            Command::DrawArrays { mode, first, count } => {
                if objects.in_use.as_ref().is_some_and(|p| p.usable) {
                    drawn(gl.draw_arrays(mode.gl(), *first as i32, *count as i32), env)?;
                }
            }
            Command::DrawElements {
                mode,
                count,
                kind,
                offset,
            } => {
                if objects.in_use.as_ref().is_some_and(|p| p.usable) {
                    let offset = u64::from(*offset);
                    drawn(
                        gl.draw_elements(mode.gl(), *count as i32, kind.gl(), offset),
                        env,
                    )?;
                }
            }
            Command::Enable { capability } | Command::Disable { capability } => {
                let on = matches!(command, Command::Enable { .. });
                if on {
                    gl.enable(capability.gl())?;
                } else {
                    gl.disable(capability.gl())?;
                }
                match capability {
                    Capability::ScissorTest => self.state.scissor_test = on,
                    Capability::RasterizerDiscard => self.state.rasterizer_discard = on,
                    _ => {}
                }
            }
            Command::BlendFunc {
                source,
                destination,
            } => gl.blend_func(source.gl(), destination.gl())?,
            Command::DepthMask { write } => {
                gl.depth_mask(*write)?;
                self.state.depth_mask = *write;
            }
            Command::Viewport {
                x,
                y,
                width,
                height,
            } => gl.viewport(*x, *y, *width as i32, *height as i32)?,
            Command::Clear { mask } => gl.clear(*mask)?,
            Command::ActiveTexture { unit } => {
                if *unit >= limits.texture_units {
                    return Err(refuse("a texture unit past the driver's limit"));
                }
                gl.active_texture(*unit)?;
                objects.compressed.active(*unit);
                objects.levels.active(*unit);
            }
            Command::BindTexture { target, texture } => {
                let handle = optional(&objects.textures, *texture)?;
                objects.compressed.bind(*target, *texture);
                objects.levels.bind(*target, *texture);
                gl.bind_texture(target.gl(), handle)?;
            }
            Command::TexParameter {
                target,
                parameter,
                value,
            } => {
                objects.compressed.parameter(*target, *parameter, *value);
                let updates = objects.levels.parameter(*target, *parameter, *value);
                set_levels(gl, *target, updates)?;
            }
            Command::TexParameterFloat {
                target,
                parameter,
                value,
            } => gl.tex_parameterf(
                target.gl(),
                parameter.gl(),
                float_parameter(*parameter, *value, limits),
            )?,
            Command::TexStorage2d {
                target,
                levels,
                format,
                width,
                height,
            } => {
                let max = if *target == TextureTarget::CubeMap {
                    limits.cube_map_size
                } else {
                    limits.texture_size
                };
                if *width > max || *height > max {
                    return Err(refuse("a texture larger than the driver's limit"));
                }
                objects
                    .compressed
                    .stored(*target, *levels, [*width, *height, 1]);
                gl.tex_storage_2d(
                    target.gl(),
                    *levels as i32,
                    format.gl(),
                    *width as i32,
                    *height as i32,
                )?;
                set_levels(gl, *target, objects.levels.stored(*target, *levels))?;
                let faces: &[ImageTarget] = if *target == TextureTarget::CubeMap {
                    &CUBE_FACES
                } else {
                    &[ImageTarget::Texture2d]
                };
                for level in 0..*levels {
                    let side = |v: u32| (v >> level).max(1);
                    for &face in faces {
                        let image = Image {
                            target: face,
                            level,
                            size: [side(*width), side(*height), 1],
                        };
                        fill_zeros(gl, image, format.upload_pair(), env.zeros)?;
                    }
                }
            }
            Command::TexStorage3d {
                target,
                levels,
                format,
                size,
            } => {
                let [width, height, depth] = *size;
                let fits = if *target == TextureTarget::Texture3d {
                    size.iter().all(|&side| side <= limits.texture_3d_size)
                } else {
                    width <= limits.texture_size
                        && height <= limits.texture_size
                        && depth <= limits.array_layers
                };
                if !fits {
                    return Err(refuse("a texture larger than the driver's limit"));
                }
                objects.compressed.stored(*target, *levels, *size);
                gl.tex_storage_3d(
                    target.gl(),
                    *levels as i32,
                    format.gl(),
                    size.map(|side| side as i32),
                )?;
                set_levels(gl, *target, objects.levels.stored(*target, *levels))?;
                let image_target = if *target == TextureTarget::Texture3d {
                    ImageTarget::Texture3d
                } else {
                    ImageTarget::Texture2dArray
                };
                for level in 0..*levels {
                    let side = |v: u32| (v >> level).max(1);
                    let depth = if *target == TextureTarget::Texture3d {
                        side(depth)
                    } else {
                        depth
                    };
                    let image = Image {
                        target: image_target,
                        level,
                        size: [side(width), side(height), depth],
                    };
                    fill_zeros(gl, image, format.upload_pair(), env.zeros)?;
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
                let pixels = bytes(pixels, env.transfer)?;
                gl.tex_sub_image_3d(
                    target.gl(),
                    *level as i32,
                    offset.map(|v| v as i32),
                    *size,
                    format.gl(),
                    kind.gl(),
                    &layout(store),
                    pixels,
                )?;
            }
            Command::GenerateMipmap { target } => {
                objects.compressed.mipmaps(*target)?;
                gl.generate_mipmap(target.gl())?;
            }
            Command::BindFramebuffer {
                target,
                framebuffer,
            } => {
                let handle = optional(&objects.framebuffers, *framebuffer)?;
                gl.bind_framebuffer(
                    target.gl(),
                    Some(handle.unwrap_or(self.drawing.framebuffer())),
                )?;
                let state = &mut self.state;
                if *target != FramebufferTarget::ReadFramebuffer {
                    state.draw_framebuffer = *framebuffer;
                }
                if *target != FramebufferTarget::DrawFramebuffer {
                    state.read_framebuffer = *framebuffer;
                }
            }
            Command::FramebufferTexture2d {
                target,
                attachment,
                texture_target,
                texture,
                level,
            } => {
                let bound = if *target == FramebufferTarget::ReadFramebuffer {
                    self.state.read_framebuffer
                } else {
                    self.state.draw_framebuffer
                };
                if bound.is_none() {
                    return Err(refuse("an attachment to framebuffer 0"));
                }
                if color_index(*attachment).is_some_and(|i| i >= limits.color_attachments) {
                    return Err(refuse("a color attachment past the driver's limit"));
                }
                let handle = optional(&objects.textures, *texture)?;
                gl.framebuffer_texture_2d(
                    target.gl(),
                    attachment.gl(),
                    texture_target.gl(),
                    handle,
                    *level as i32,
                )?;
            }
            Command::DrawBuffers { buffers } => {
                if buffers.len() as u32 > limits.draw_buffers {
                    return Err(refuse("more draw buffers than the driver's limit"));
                }
                let list = if self.state.draw_framebuffer.is_none() {
                    let [buffer] = buffers.as_slice() else {
                        return Err(refuse("framebuffer 0 has one draw buffer"));
                    };
                    let mapped = default_buffer(*buffer)?;
                    self.state.default_draw_buffer = mapped;
                    vec![mapped]
                } else {
                    buffers
                        .iter()
                        .map(|&b| attachment_buffer(b, limits))
                        .collect::<Result<_, _>>()?
                };
                gl.draw_buffers(&list)?;
            }
            Command::ReadBuffer { source } => {
                let mapped = if self.state.read_framebuffer.is_none() {
                    let mapped = default_buffer(*source)?;
                    self.state.default_read_buffer = mapped;
                    mapped
                } else {
                    attachment_buffer(*source, limits)?
                };
                gl.read_buffer(mapped)?;
            }
            _ => self.execute_5b(command, env)?,
        }
        Ok(())
    }

    /// The result of the query `query` for its end `serial`, read after the
    /// fence of the flush of that end signaled (it does not wait).
    pub(crate) fn query_result(&self, query: u32, serial: u32) -> QueryAnswer {
        let Some(object) = self.objects.queries.get(&query) else {
            return QueryAnswer::Skip;
        };
        if object.active || object.last_end != Some(serial) {
            return QueryAnswer::Skip;
        }
        match self.gl.query_result_available(&object.query) {
            Ok(true) => self
                .gl
                .query_result(&object.query)
                .map_or(QueryAnswer::Skip, QueryAnswer::Value),
            Ok(false) => QueryAnswer::NotReady,
            Err(error) => {
                log::warn!("a query result: {error}");
                QueryAnswer::Skip
            }
        }
    }

    /// The records of step 5b1: the fixed-function state (the values that
    /// the drawing buffer's own work restores go to [`PageState`]),
    /// `clearBuffer*`, buffer ranges, vertex attributes and arrays, the
    /// instanced draws.
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    fn execute_5b(&mut self, command: &Command<'_>, env: &mut Env<'_>) -> Result<(), Lost> {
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

    /// The records of step 5b2: images, copies and samplers.
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    fn execute_textures(&mut self, command: &Command<'_>, env: &mut Env<'_>) -> Result<(), Lost> {
        let limits = env.limits;
        let gl = &mut self.gl;
        let objects = &mut self.objects;
        match command {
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
                check_image_size(*target, *size, limits)?;
                objects.compressed.replaced(*target, *level, *size);
                let data = match pixels {
                    Some(data) => Some(bytes(data, env.transfer)?),
                    None => None,
                };
                let layout = layout(store);
                let (t, l) = (target.gl(), *level as i32);
                if target.is_3d() {
                    gl.tex_image_3d(
                        t,
                        l,
                        internal.gl(),
                        *size,
                        format.gl(),
                        kind.gl(),
                        &layout,
                        data,
                    )?;
                } else {
                    let flat = [size[0], size[1]];
                    gl.tex_image_2d(
                        t,
                        l,
                        internal.gl(),
                        flat,
                        format.gl(),
                        kind.gl(),
                        &layout,
                        data,
                    )?;
                }
                if pixels.is_none() {
                    let image = Image {
                        target: *target,
                        level: *level,
                        size: *size,
                    };
                    fill_zeros(gl, image, (*format, *kind), env.zeros)?;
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
                let pixels = bytes(pixels, env.transfer)?;
                gl.tex_sub_image_2d(
                    target.gl(),
                    *level as i32,
                    offset.map(|v| v as i32),
                    *size,
                    format.gl(),
                    kind.gl(),
                    &layout(store),
                    pixels,
                )?;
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
                let from_drawing_buffer = self.state.read_framebuffer.is_none();
                if from_drawing_buffer {
                    self.drawing.prepare_read(gl, &self.state)?;
                }
                let source = [*x as i32, *y as i32];
                let copied = if target.is_3d() {
                    gl.copy_tex_sub_image_3d(
                        target.gl(),
                        *level as i32,
                        offset.map(|v| v as i32),
                        source,
                        [*width, *height],
                    )
                } else {
                    gl.copy_tex_sub_image_2d(
                        target.gl(),
                        *level as i32,
                        [offset[0] as i32, offset[1] as i32],
                        source,
                        [*width, *height],
                    )
                };
                if from_drawing_buffer {
                    let page = page_bindings(objects, &self.state);
                    self.drawing.rebind(gl, &self.state, Some(page))?;
                }
                copied?;
            }
            Command::CreateSampler { sampler } => {
                objects.samplers.insert(*sampler, gl.create_sampler()?);
            }
            Command::DeleteSampler { sampler } => {
                if let Some(handle) = objects.samplers.remove(sampler) {
                    gl.delete_sampler(handle)?;
                }
            }
            Command::BindSampler { unit, sampler } => {
                if *unit >= limits.texture_units {
                    return Err(refuse("a texture unit past the driver's limit"));
                }
                let handle = optional(&objects.samplers, *sampler)?;
                gl.bind_sampler(*unit, handle)?;
            }
            Command::SamplerParameter {
                sampler,
                parameter,
                value,
            } => {
                let handle = optional(&objects.samplers, Some(*sampler))?
                    .ok_or_else(|| refuse("sampler"))?;
                gl.sampler_parameteri(handle, parameter.gl(), *value)?;
            }
            Command::SamplerParameterFloat {
                sampler,
                parameter,
                value,
            } => {
                let handle = optional(&objects.samplers, Some(*sampler))?
                    .ok_or_else(|| refuse("sampler"))?;
                let value = float_parameter(*parameter, *value, limits);
                gl.sampler_parameterf(handle, parameter.gl(), value)?;
            }
            other => return self.execute_framebuffers(other, env),
        }
        Ok(())
    }

    /// The framebuffer bound to `target` by the page (`None`: the drawing
    /// buffer, which takes no attachments).
    fn bound_page_framebuffer(&self, target: FramebufferTarget) -> Result<u32, Lost> {
        let bound = if target == FramebufferTarget::ReadFramebuffer {
            self.state.read_framebuffer
        } else {
            self.state.draw_framebuffer
        };
        bound.ok_or_else(|| refuse("an attachment to framebuffer 0"))
    }

    /// The records of step 5b3: renderbuffers, layers, blits, queries.
    #[allow(clippy::too_many_lines, reason = "one arm per command")]
    fn execute_framebuffers(
        &mut self,
        command: &Command<'_>,
        env: &mut Env<'_>,
    ) -> Result<(), Lost> {
        let limits = env.limits;
        match command {
            Command::CreateRenderbuffer { renderbuffer } => {
                let handle = self.gl.create_renderbuffer()?;
                // A name is a renderbuffer object from its first bind
                // (OpenGL ES 3.0.6 §4.4.2.1): a page may attach the
                // renderbuffer before it gives it storage.
                self.gl.bind_renderbuffer(Some(&handle))?;
                self.gl.bind_renderbuffer(None)?;
                self.objects.renderbuffers.insert(*renderbuffer, handle);
            }
            Command::DeleteRenderbuffer { renderbuffer } => {
                if let Some(handle) = self.objects.renderbuffers.remove(renderbuffer) {
                    self.gl.delete_renderbuffer(handle)?;
                }
            }
            Command::RenderbufferStorage {
                renderbuffer,
                samples,
                format,
                width,
                height,
            } => {
                if *width > limits.renderbuffer_size || *height > limits.renderbuffer_size {
                    return Err(refuse("a renderbuffer larger than the driver's limit"));
                }
                if i64::from(*samples) > limits.samples {
                    return Err(refuse("more samples than the driver's limit"));
                }
                if self.objects.scratch.is_none() {
                    self.objects.scratch = Some(self.gl.create_framebuffer()?);
                }
                let objects = &self.objects;
                let (Some(handle), Some(scratch)) = (
                    objects.renderbuffers.get(renderbuffer),
                    objects.scratch.as_ref(),
                ) else {
                    return Err(refuse("renderbuffer"));
                };
                self.gl.bind_renderbuffer(Some(handle))?;
                self.gl.renderbuffer_storage(
                    *samples as i32,
                    format.gl(),
                    *width as i32,
                    *height as i32,
                )?;
                self.gl.bind_renderbuffer(None)?;
                if *width > 0 && *height > 0 {
                    let page = page_bindings(objects, &self.state);
                    crate::drawing::clear_renderbuffer(
                        &self.gl,
                        scratch,
                        handle,
                        *format,
                        &self.state,
                        (page, self.drawing.framebuffer()),
                    )?;
                }
            }
            Command::FramebufferRenderbuffer {
                target,
                attachment,
                renderbuffer,
            } => {
                self.bound_page_framebuffer(*target)?;
                if color_index(*attachment).is_some_and(|i| i >= limits.color_attachments) {
                    return Err(refuse("a color attachment past the driver's limit"));
                }
                let handle = optional(&self.objects.renderbuffers, *renderbuffer)?;
                self.gl
                    .framebuffer_renderbuffer(target.gl(), attachment.gl(), handle)?;
            }
            Command::FramebufferTextureLayer {
                target,
                attachment,
                texture,
                level,
                layer,
            } => {
                self.bound_page_framebuffer(*target)?;
                if color_index(*attachment).is_some_and(|i| i >= limits.color_attachments) {
                    return Err(refuse("a color attachment past the driver's limit"));
                }
                if *layer >= limits.array_layers.max(limits.texture_3d_size) {
                    return Err(refuse("a layer past the driver's limit"));
                }
                let handle = optional(&self.objects.textures, *texture)?;
                self.gl.framebuffer_texture_layer(
                    target.gl(),
                    attachment.gl(),
                    handle,
                    *level as i32,
                    *layer as i32,
                )?;
            }
            Command::BlitFramebuffer {
                source,
                destination,
                mask,
                linear,
            } => {
                // The page's framebuffer 0 is the drawing buffer's, which is
                // bound in its place (the driver checks the multisample
                // rules of OpenGL ES 3.0.6 §4.3.3 again).
                let filter = if *linear { GL_LINEAR } else { GL_NEAREST };
                self.gl
                    .blit_framebuffer(*source, *destination, *mask, filter)?;
            }
            Command::CreateQuery { query } => {
                let handle = self.gl.create_query()?;
                self.objects.queries.insert(
                    *query,
                    QueryObject {
                        query: handle,
                        last_end: None,
                        active: false,
                    },
                );
            }
            Command::DeleteQuery { query } => {
                if let Some(object) = self.objects.queries.remove(query) {
                    if object.active {
                        return Err(refuse("a delete of an active query"));
                    }
                    self.gl.delete_query(object.query)?;
                }
            }
            Command::BeginQuery { target, query } => {
                let objects = &mut self.objects;
                let slot = target.slot();
                let Some(object) = objects.queries.get_mut(query) else {
                    return Err(refuse("query"));
                };
                if objects.active_queries[slot].is_some() || object.active {
                    return Err(refuse("a begin of an active query or target"));
                }
                self.gl.begin_query(target.gl(), &object.query)?;
                object.active = true;
                objects.active_queries[slot] = Some((*query, *target));
            }
            Command::EndQuery { target, serial } => {
                let objects = &mut self.objects;
                let slot = target.slot();
                let Some((query, begun)) = objects.active_queries[slot] else {
                    return Err(refuse("an end without an active query"));
                };
                if begun != *target {
                    return Err(refuse("an end of another target"));
                }
                self.gl.end_query(target.gl())?;
                objects.active_queries[slot] = None;
                if let Some(object) = objects.queries.get_mut(&query) {
                    object.active = false;
                    object.last_end = Some(*serial);
                }
                env.ended_queries.push((query, *serial));
            }
            other => return Err(refuse(&format!("an unknown record {}", describe(other)))),
        }
        Ok(())
    }
}

/// The six faces of a cube map, in the order of their values.
const CUBE_FACES: [ImageTarget; 6] = [
    ImageTarget::CubeMapPositiveX,
    ImageTarget::CubeMapNegativeX,
    ImageTarget::CubeMapPositiveY,
    ImageTarget::CubeMapNegativeY,
    ImageTarget::CubeMapPositiveZ,
    ImageTarget::CubeMapNegativeZ,
];

/// One image of a texture: its target (a cube map face for a cube map),
/// level and size (depth 1 for the 2D targets).
#[derive(Clone, Copy, Debug)]
struct Image {
    target: ImageTarget,
    level: u32,
    size: [u32; 3],
}

/// Refuses an image larger than the driver's limits (the decoder checked
/// the protocol's).
fn check_image_size(
    target: ImageTarget,
    size: [u32; 3],
    limits: &DriverLimits,
) -> Result<(), Lost> {
    let [width, height, depth] = size;
    let fits = match target {
        ImageTarget::Texture2d => width <= limits.texture_size && height <= limits.texture_size,
        ImageTarget::Texture3d => size.iter().all(|&side| side <= limits.texture_3d_size),
        ImageTarget::Texture2dArray => {
            width <= limits.texture_size
                && height <= limits.texture_size
                && depth <= limits.array_layers
        }
        _ => width <= limits.cube_map_size && height <= limits.cube_map_size,
    };
    if fits {
        Ok(())
    } else {
        Err(refuse("a texture larger than the driver's limit"))
    }
}

/// Fills `image` with zeros of `format` and `kind` (WebGL 1 §5.14.8: new
/// images are zero; `glTexImage*` without data and `glTexStorage*` leave
/// them undefined), in uploads of at most [`ZERO_PART`] bytes: whole rows
/// of one slice at a time, from `zeros` (`ZERO_PART` zero bytes).
fn fill_zeros(
    gl: &mut GlContext,
    image: Image,
    (format, kind): (PixelFormat, PixelType),
    zeros: &[u8],
) -> Result<(), Lost> {
    let [width, height, depth] = image.size;
    if width == 0 || height == 0 || depth == 0 {
        return Ok(());
    }
    let group = group_size(format.gl(), kind.gl()).ok_or_else(|| refuse("pixel format"))?;
    let row = u64::from(width) * group;
    let rows = (zeros.len() as u64 / row).clamp(1, u64::from(height)) as u32;
    let tight = PixelLayout::TIGHT;
    let level = image.level as i32;
    for z in 0..depth {
        let mut y = 0;
        while y < height {
            let count = rows.min(height - y);
            let len = usize::try_from(row * u64::from(count)).map_err(|_| refuse("size"))?;
            let data = Bytes::Slice(
                zeros
                    .get(..len)
                    .ok_or_else(|| refuse("a row over the zero part"))?,
            );
            if image.target.is_3d() {
                gl.tex_sub_image_3d(
                    image.target.gl(),
                    level,
                    [0, y as i32, z as i32],
                    [width, count, 1],
                    format.gl(),
                    kind.gl(),
                    &tight,
                    data,
                )?;
            } else {
                gl.tex_sub_image_2d(
                    image.target.gl(),
                    level,
                    [0, y as i32],
                    [width, count],
                    format.gl(),
                    kind.gl(),
                    &tight,
                    data,
                )?;
            }
            y += count;
        }
    }
    Ok(())
}

/// The page's bound framebuffers as the driver's objects.
fn page_bindings<'a>(objects: &'a Objects, state: &PageState) -> PageBindings<'a> {
    PageBindings {
        draw: state
            .draw_framebuffer
            .and_then(|id| objects.framebuffers.get(&id)),
        read: state
            .read_framebuffer
            .and_then(|id| objects.framebuffers.get(&id)),
    }
}

/// `linkProgram` and, after a link, the driver's location of each uniform
/// element; `ProgramFailed` with the driver's logs if the driver rejects a
/// program that the checker accepted.
fn link(
    gl: &GlContext,
    objects: &mut Objects,
    program: u32,
    names: &[UniformName],
    env: &mut Env<'_>,
) -> Result<(), Lost> {
    let object = objects
        .programs
        .get_mut(&program)
        .ok_or_else(|| refuse("program"))?;
    gl.link_program(&object.program)?;
    object.linked = gl.link_status(&object.program)?;
    object.uniforms.clear();
    if object.linked {
        for name in names {
            for element in 0..name.size {
                let emitted = if name.size == 1 {
                    name.name.clone()
                } else {
                    format!("{}[{element}]", name.name)
                };
                object
                    .uniforms
                    .push(gl.uniform_location(&object.program, &emitted)?);
            }
        }
    } else {
        let mut shader_log = String::new();
        for id in &object.attached {
            let Some((shader, kind)) = objects.shaders.get(id) else {
                continue;
            };
            if !gl.compile_status(shader)? {
                let stage = match kind {
                    ShaderKind::Vertex => "vertex",
                    ShaderKind::Fragment => "fragment",
                };
                let log = gl.shader_info_log(shader)?;
                shader_log = format!("{stage} shader: {}", log.trim_end_matches(['\0', '\n']));
                break;
            }
        }
        let link_log = gl.program_info_log(&object.program)?;
        log::warn!(
            "the driver rejected program {program} that the checker accepted: {shader_log} {link_log}"
        );
        env.messages.push(ToBrowser::ProgramFailed {
            context: env.context,
            program,
            shader_log: cut_log(&shader_log).to_owned(),
            link_log: cut_log(link_log.trim_end_matches(['\0', '\n'])).to_owned(),
        });
    }
    // A relink of the program in use changes the executable in use
    // (OpenGL ES 3.0.6 §2.12.3).
    if objects.current == Some(program)
        && let (Some(in_use), Some(object)) =
            (objects.in_use.as_mut(), objects.programs.get(&program))
    {
        in_use.usable = object.linked;
        in_use.uniforms.clone_from(&object.uniforms);
    }
    Ok(())
}

/// `useProgram`: a program that the driver rejected is not used, and the
/// draws with it are dropped.
fn use_program(gl: &GlContext, objects: &mut Objects, program: Option<u32>) -> Result<(), Lost> {
    let Some(id) = program else {
        gl.use_program(None)?;
        objects.in_use = None;
        objects.current = None;
        return Ok(());
    };
    let object = objects.programs.get(&id).ok_or_else(|| refuse("program"))?;
    if object.linked {
        gl.use_program(Some(&object.program))?;
    } else {
        gl.use_program(None)?;
    }
    objects.in_use = Some(InUse {
        usable: object.linked,
        uniforms: object.uniforms.clone(),
    });
    objects.current = Some(id);
    Ok(())
}

/// The driver's object of an optional id (the decoder checked that the id
/// exists, so a missing object means that its create failed earlier).
fn optional<T>(map: &HashMap<u32, T>, id: Option<u32>) -> Result<Option<&T>, Lost> {
    match id {
        None => Ok(None),
        Some(id) => map.get(&id).map(Some).ok_or_else(|| refuse("object")),
    }
}

/// `glTexParameteri` of the parameters that [`levels::Levels`] gives for
/// the texture of `target`.
fn set_levels(gl: &GlContext, target: TextureTarget, updates: levels::Updates) -> Result<(), Lost> {
    for (parameter, value) in updates.into_iter().flatten() {
        gl.tex_parameteri(target.gl(), parameter.gl(), value)?;
    }
    Ok(())
}

/// The float value of a texture or sampler parameter for the driver: an
/// anisotropy is at most the driver's largest (the decoder checked that
/// it is at least 1).
fn float_parameter(
    parameter: swb_gpu_ipc::TextureParameter,
    value: f32,
    limits: &DriverLimits,
) -> f32 {
    if parameter == swb_gpu_ipc::TextureParameter::MaxAnisotropy {
        #[allow(clippy::cast_precision_loss, reason = "at most 64")]
        value.min(limits.max_anisotropy.max(1) as f32)
    } else {
        value
    }
}

/// The bytes of `data` for the driver: the record's, or a checked range of
/// the transfer area.
fn bytes<'a>(data: &Data<'a>, transfer: Option<&'a SharedMemory>) -> Result<Bytes<'a>, Lost> {
    match *data {
        Data::Inline(slice) => Ok(Bytes::Slice(slice)),
        Data::Transfer { offset, len } => {
            let area = transfer.ok_or_else(|| refuse("transfer data without an area"))?;
            Ok(Bytes::Shared(area.range(offset, len)?))
        }
    }
}

/// A private copy of `data` (sources and uniform lists; the decoder capped
/// their length).
pub(crate) fn copy(data: &Data<'_>, transfer: Option<&SharedMemory>) -> Result<Vec<u8>, Lost> {
    match *data {
        Data::Inline(slice) => Ok(slice.to_vec()),
        Data::Transfer { offset, len } => {
            let area = transfer.ok_or_else(|| refuse("transfer data without an area"))?;
            let mut out = vec![0u8; usize::try_from(len).map_err(|_| refuse("length"))?];
            area.read(offset, &mut out)?;
            Ok(out)
        }
    }
}

/// The unpack or pack parameters of a record.
pub(crate) fn layout(store: &PixelStore) -> PixelLayout {
    PixelLayout {
        alignment: store.alignment,
        row_length: store.row_length,
        image_height: store.image_height,
        skip_pixels: store.skip_pixels,
        skip_rows: store.skip_rows,
        skip_images: store.skip_images,
    }
}

/// The index of a color attachment.
fn color_index(attachment: Attachment) -> Option<u32> {
    let value = attachment.gl();
    (Attachment::Color0.gl()..=Attachment::Color5.gl())
        .contains(&value)
        .then(|| value - Attachment::Color0.gl())
}

/// `BACK` or `NONE` of framebuffer 0, as the drawing buffer's attachment.
fn default_buffer(buffer: ColorBuffer) -> Result<u32, Lost> {
    match buffer {
        ColorBuffer::Back => Ok(GL_COLOR_ATTACHMENT0),
        ColorBuffer::None => Ok(GL_NONE),
        _ => Err(refuse("a color attachment of framebuffer 0")),
    }
}

/// A buffer of a framebuffer object: `NONE` or an attachment below the
/// driver's limit (`BACK` belongs to framebuffer 0).
fn attachment_buffer(buffer: ColorBuffer, limits: &DriverLimits) -> Result<u32, Lost> {
    match buffer {
        ColorBuffer::None => Ok(GL_NONE),
        ColorBuffer::Back => Err(refuse("BACK of a framebuffer object")),
        other => {
            let index = other.gl() - ColorBuffer::Color0.gl();
            if index >= limits.color_attachments {
                return Err(refuse("a color attachment past the driver's limit"));
            }
            Ok(other.gl())
        }
    }
}

/// A short form of a record for the log (without its data).
pub(crate) fn describe(command: &Command<'_>) -> String {
    let text = format!("{command:?}");
    match text.char_indices().nth(160) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::{DriverLimits, attachment_buffer, color_index, default_buffer, describe, layout};
    use swb_gpu_ipc::{Attachment, ColorBuffer, Command, Data, PixelStore};

    #[test]
    fn color_buffers() {
        let limits = DriverLimits {
            color_attachments: 4,
            ..DriverLimits::default()
        };
        assert_eq!(color_index(Attachment::Color3), Some(3));
        assert_eq!(color_index(Attachment::Depth), None);
        assert_eq!(default_buffer(ColorBuffer::Back).ok(), Some(0x8CE0));
        assert_eq!(default_buffer(ColorBuffer::None).ok(), Some(0));
        assert!(default_buffer(ColorBuffer::Color1).is_err());
        assert_eq!(
            attachment_buffer(ColorBuffer::Color3, &limits).ok(),
            Some(0x8CE3)
        );
        assert!(attachment_buffer(ColorBuffer::Color4, &limits).is_err());
        assert!(attachment_buffer(ColorBuffer::Back, &limits).is_err());
    }

    #[test]
    fn records_in_the_log_are_short() {
        let data = vec![7u8; 10_000];
        let command = Command::CompileShader {
            shader: 1,
            source: Data::Inline(&data),
        };
        assert!(describe(&command).len() < 200);
        assert_eq!(layout(&PixelStore::TIGHT), swb_gl_ffi::PixelLayout::TIGHT);
    }
}
