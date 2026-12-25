//! Shaders and programs of a context (ADR 0060 section 3, ADR 0061
//! sections 1, 4 to 6): `compileShader` runs the checker (`swb_glsl`) in the
//! browser and keeps its result; `linkProgram` runs its link with the
//! bindings of `bindAttribLocation`; the status, the logs, the locations and
//! the reflection come from the checker, never from the driver. A link that
//! passes records the emitted text of both shaders (the driver never sees
//! the page's source), the link, and the list of the active uniforms whose
//! locations the GPU process resolves.
//!
//! The rules are those of WebGL 1 §5.14.9 (object validation: another
//! context's object is `INVALID_OPERATION`, a deleted program or shader is
//! `INVALID_VALUE`), WebGL 2 §5.14.9 and OpenGL ES 3.0.6 §2.12 (attach,
//! detach, delete while attached or in use).
//!
//! <https://registry.khronos.org/webgl/specs/latest/1.0/#5.14.9>,
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>

use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

use swb_glsl::{Bindings, Program, Shader, Stage};
use swb_gpu_ipc::{
    Command, Data, ErrorCode, INLINE_DATA_MAX, ShaderKind, UniformName, encode_uniform_names,
};

use super::context::{Context, ObjectKind, ObjectRef, Param};
use super::extensions::COMPLETION_STATUS;
use super::limits::MAX_VERTEX_ATTRIBS;
use super::transform_feedback::Captured;

/// The most shader objects of a context (ADR 0060 section 6).
pub(crate) const MAX_SHADERS: usize = 4096;
/// The most program objects of a context.
pub(crate) const MAX_PROGRAMS: usize = 1024;
/// The longest name of `bindAttribLocation` and the location queries
/// (WebGL 2 §6.20: 1024 characters).
const MAX_NAME: usize = 1024;
/// The info log of a program that the driver rejected (ADR 0060 section 3).
pub(crate) const REJECTED_LOG: &str = "swb: the driver rejected the program";
/// The link log of a program without a vertex or a fragment shader
/// (Chromium's, measured).
const MISSING_STAGE: &str =
    "The program must contain objects to form both a vertex and fragment shader.\n\0";

// The names of `getShaderParameter` and `getProgramParameter`.
const SHADER_TYPE: u32 = 0x8B4F;
const DELETE_STATUS: u32 = 0x8B80;
const COMPILE_STATUS: u32 = 0x8B81;
const LINK_STATUS: u32 = 0x8B82;
const VALIDATE_STATUS: u32 = 0x8B83;
const ATTACHED_SHADERS: u32 = 0x8B85;
const ACTIVE_UNIFORMS: u32 = 0x8B86;
const ACTIVE_ATTRIBUTES: u32 = 0x8B89;
const TRANSFORM_FEEDBACK_BUFFER_MODE: u32 = 0x8C7F;
const TRANSFORM_FEEDBACK_VARYINGS: u32 = 0x8C83;
const ACTIVE_UNIFORM_BLOCKS: u32 = 0x8A36;

/// A shader object.
#[derive(Debug)]
pub(super) struct ShaderState {
    pub(super) kind: ShaderKind,
    /// The source of the last `shaderSource`.
    source: String,
    /// The source of the last `compileShader`, while `source` is a later
    /// one (`WEBGL_debug_shaders`). Its bytes stay in the page's count of
    /// retained bytes.
    compiled_source: Option<String>,
    /// The result of the last `compileShader`.
    compiled: Option<Rc<Shader>>,
    /// `deleteShader` was called: the shader ends when no program has it.
    deleted: bool,
    /// The programs that have it attached.
    attached: u32,
}

/// A program object.
#[derive(Debug, Default)]
pub(super) struct ProgramState {
    /// The attached shaders.
    vertex: Option<u32>,
    fragment: Option<u32>,
    /// The bindings of `bindAttribLocation` for the next link.
    bindings: Bindings,
    /// The result of the last link (`None` before the first).
    pub(super) link: Option<Rc<Program>>,
    /// Counts the links: a uniform location of an older link is invalid.
    pub(super) link_number: u32,
    /// The info log of the last link.
    log: String,
    /// The GPU process reported that the driver rejected the last link.
    rejected: bool,
    /// `VALIDATE_STATUS`.
    validated: bool,
    /// The binding point of each uniform block of the last link
    /// (`uniformBlockBinding`; 0 after a link, `uniform_buffers.rs`).
    pub(super) block_bindings: Vec<u32>,
    /// `deleteProgram` was called: the program ends when it is not in use.
    deleted: bool,
    /// The values of the active uniforms (ADR 0060 section 3: `getUniform`
    /// answers from them): per entry of the reflection, `size *
    /// components` words (the bits of an `f32`, an `i32` or a `u32`).
    pub(super) values: Vec<Vec<u32>>,
    /// The first element of each entry in the GPU process's list of
    /// uniform elements (the `location` of a `Uniform` record).
    pub(super) first_element: Vec<u32>,
    /// The bytes of the link result that count against the retained limit
    /// and of the value shadow that count against the page's memory.
    retained: u64,
    value_bytes: u64,
    /// The outputs that transform feedback captures
    /// (`transform_feedback.rs`).
    pub(super) feedback: super::transform_feedback::ProgramFeedback,
}

impl ProgramState {
    /// `LINK_STATUS`: the checker linked it and the driver did not reject
    /// it.
    pub(super) fn linked(&self) -> bool {
        !self.rejected && self.link.as_ref().is_some_and(|l| l.linked)
    }

    /// The link result of a linked program.
    pub(super) fn linked_program(&self) -> Option<&Rc<Program>> {
        self.link.as_ref().filter(|l| l.linked && !self.rejected)
    }
}

/// The checker's link of a program: the result with its log, the outputs
/// that transform feedback captures, and the ids of the program's two
/// shaders.
struct LinkOutcome {
    result: Program,
    log: String,
    captured: Captured,
    vertex_id: Option<u32>,
    fragment_id: Option<u32>,
}

/// The shaders and programs of a context and the program in use.
#[derive(Debug, Default)]
pub(crate) struct ShaderPrograms {
    pub(super) shaders: HashMap<u32, ShaderState>,
    pub(super) programs: HashMap<u32, ProgramState>,
    /// `CURRENT_PROGRAM`.
    pub(super) current: Option<u32>,
}

/// A uniform location (`WebGLUniformLocation`, ADR 0060 section 3): the
/// program, its link, the entry of the reflection and the array element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Location {
    pub(crate) context: u64,
    pub(crate) program: u32,
    pub(crate) link: u32,
    pub(crate) index: u32,
    pub(crate) element: u32,
}

/// What `getActiveUniform` and `getActiveAttrib` answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveEntry {
    pub(crate) name: String,
    pub(crate) size: i32,
    pub(crate) kind: u32,
}

/// The characters that a name of the location queries may have: the GLSL
/// ES source character set (WebGL 1 §6.18), without the control
/// characters other than the white space.
pub(super) fn valid_name(name: &str) -> bool {
    name.chars().all(|c| {
        matches!(c, ' '..='~' | '\t' | '\n' | '\x0B' | '\x0C' | '\r')
            && !matches!(c, '"' | '$' | '\'' | '@' | '\\' | '`')
    })
}

/// The prefixes that WebGL reserves (WebGL 1 §6.20): a location query of
/// such a name answers "none" without an error.
fn reserved(name: &str) -> bool {
    name.starts_with("webgl_") || name.starts_with("_webgl_")
}

/// The words of one value of a uniform of the GL type `kind` (the
/// components; a sampler is one integer).
pub(super) fn components(kind: u32) -> u32 {
    match kind {
        0x8B50 | 0x8B53 | 0x8DC6 | 0x8B57 => 2,
        0x8B51 | 0x8B54 | 0x8DC7 | 0x8B58 => 3,
        0x8B52 | 0x8B55 | 0x8DC8 | 0x8B59 | 0x8B5A => 4,
        0x8B5B => 9,
        0x8B5C => 16,
        0x8B65 | 0x8B67 => 6,
        0x8B66 | 0x8B69 => 8,
        0x8B68 | 0x8B6A => 12,
        _ => 1,
    }
}

/// The log of a link that the GPU process could not take: its uniform
/// list is over the protocol's sizes (ADR 0060 section 3; the uniform
/// vector limits of the driver allow scalars to pack past them).
const TOO_MANY_UNIFORMS: &str = "ERROR: too many uniforms\n";

/// The uniforms of a link that have locations: those of the default
/// block. A uniform of a uniform block has no location and no value in the
/// program (OpenGL ES 3.0.6 §2.12.6); the GPU process does not get it.
fn located(result: &Program) -> impl Iterator<Item = &swb_glsl::ActiveUniform> {
    result.uniforms.iter().filter(|u| u.has_location())
}

/// True if the uniform list of a link is one that the GPU process's
/// decoder accepts (`decode_uniform_names`): the counts, the name lengths
/// and the sum of the elements.
fn uniform_list_fits(result: &Program) -> bool {
    let mut elements: u64 = 0;
    for u in located(result) {
        elements += u64::from(if u.array { u.size } else { 1 });
        if u.emitted.len() > swb_gpu_ipc::MAX_UNIFORM_NAME || u.emitted.is_empty() {
            return false;
        }
    }
    let blocks_fit = result
        .blocks
        .iter()
        .all(|b| !b.emitted.is_empty() && b.emitted.len() <= swb_gpu_ipc::MAX_UNIFORM_NAME);
    blocks_fit
        && located(result).count() <= swb_gpu_ipc::MAX_UNIFORMS as usize
        && elements <= swb_gpu_ipc::MAX_UNIFORM_ELEMENTS
}

/// A parameter of a shader or a program of a lost context: `null`, but
/// `COMPLETION_STATUS_KHR` is true, so that a page that waits for it ends
/// (`KHR_parallel_shader_compile`; Chrome 159, measured, also without the
/// extension).
fn lost_parameter(pname: u32) -> Param {
    if pname == COMPLETION_STATUS {
        Param::Bool(true)
    } else {
        Param::Null
    }
}

impl Context {
    /// The checker's limits: the context's (ADR 0060 section 6), and the
    /// dialect of the emitted text that the system's driver takes (GLSL ES
    /// 3.00; on macOS GLSL 4.10, ADR 0179 section 6).
    fn checker_limits(&self) -> swb_glsl::Limits {
        let count = |pname: u32| self.limits.count(pname);
        let int = |pname: u32| i32::try_from(self.limits.int(pname)).unwrap_or(0);
        swb_glsl::Limits {
            max_vertex_attribs: count(MAX_VERTEX_ATTRIBS),
            max_vertex_uniform_vectors: count(0x8DFB),
            max_fragment_uniform_vectors: count(0x8DFD),
            max_varying_vectors: count(0x8DFC),
            max_vertex_output_components: count(0x9122),
            max_fragment_input_components: count(0x9125),
            max_vertex_texture_image_units: count(0x8B4C),
            max_texture_image_units: count(0x8872),
            max_combined_texture_image_units: count(0x8B4D),
            max_draw_buffers: count(0x8824),
            min_program_texel_offset: int(0x8904),
            max_program_texel_offset: int(0x8905),
            max_vertex_uniform_blocks: count(0x8A2B),
            max_fragment_uniform_blocks: count(0x8A2D),
            max_combined_uniform_blocks: count(0x8A2E),
            max_uniform_block_size: count(0x8A30),
            dialect: swb_glsl::Dialect::native(),
            ..self.webgl1_checker_limits()
        }
    }

    /// A shader argument: `INVALID_OPERATION` for another context's or an
    /// invalidated one, `INVALID_VALUE` for a deleted one (WebGL 1 §5.14.9).
    /// A shader that `deleteShader` marked but that a program still has is
    /// not deleted yet (OpenGL ES 3.0.6 §2.12.1; Chromium, measured: probe
    /// case `program-calls`).
    fn shader_arg(&mut self, object: ObjectRef) -> Option<u32> {
        self.object_arg(
            object,
            |shadow, id| shadow.programs.shaders.contains_key(&id),
            ErrorCode::InvalidValue,
        )
    }

    /// A program argument, as [`Context::shader_arg`]: a program in use
    /// that `deleteProgram` marked is not deleted yet.
    pub(super) fn program_arg(&mut self, object: ObjectRef) -> Option<u32> {
        self.object_arg(
            object,
            |shadow, id| shadow.programs.programs.contains_key(&id),
            ErrorCode::InvalidValue,
        )
    }

    // ----- Shaders -----

    /// `createShader`: `Err(())` (`null`, `INVALID_ENUM`) for a type that
    /// is not a shader type, `Ok(None)` for an invalidated object (a lost
    /// context, the cap).
    pub(crate) fn create_shader(&mut self, kind: u32) -> Result<Option<u32>, ()> {
        if !self.live() {
            return Ok(None);
        }
        let Some(kind) = ShaderKind::from_gl(kind) else {
            self.error(ErrorCode::InvalidEnum);
            return Err(());
        };
        let live = self.shadow.programs.shaders.len();
        let Some(id) = self.new_id(ObjectKind::Shader, live, MAX_SHADERS) else {
            return Ok(None);
        };
        self.shadow.programs.shaders.insert(
            id,
            ShaderState {
                kind,
                source: String::new(),
                compiled_source: None,
                compiled: None,
                deleted: false,
                attached: 0,
            },
        );
        self.record(&Command::CreateShader { shader: id, kind });
        Ok(Some(id))
    }

    /// `shaderSource`: keeps the source; past the page's limit of retained
    /// bytes it does nothing and sets `OUT_OF_MEMORY` (ADR 0060 section 6).
    pub(crate) fn shader_source(&mut self, shader: ObjectRef, source: String) {
        if !self.live() {
            return;
        }
        let Some(id) = self.shader_arg(shader) else {
            return;
        };
        if !self.page.retain(&self.shared, source.len() as u64) {
            self.error(ErrorCode::OutOfMemory);
            return;
        }
        let Some(state) = self.shadow.programs.shaders.get_mut(&id) else {
            return;
        };
        let old = std::mem::replace(&mut state.source, source);
        // The first source after a compile is kept: it is what
        // `getTranslatedShaderSource` answers with until the next compile.
        let compiled = state.compiled.as_ref().is_some_and(|c| c.compiled);
        if compiled && state.compiled_source.is_none() {
            state.compiled_source = Some(old);
        } else {
            self.page.release_retained(&self.shared, old.len() as u64);
        }
    }

    /// `compileShader`: runs the checker at once (ADR 0061 section 1); the
    /// status and the log are its result.
    pub(crate) fn compile_shader(&mut self, shader: ObjectRef) {
        if !self.live() {
            return;
        }
        let Some(id) = self.shader_arg(shader) else {
            return;
        };
        let limits = self.checker_limits();
        let Some(state) = self.shadow.programs.shaders.get(&id) else {
            return;
        };
        let stage = match state.kind {
            ShaderKind::Vertex => Stage::Vertex,
            ShaderKind::Fragment => Stage::Fragment,
        };
        let result = swb_glsl::compile(stage, &state.source, &limits);
        if let Some(state) = self.shadow.programs.shaders.get_mut(&id) {
            state.compiled = Some(Rc::new(result));
            if let Some(old) = state.compiled_source.take() {
                self.page.release_retained(&self.shared, old.len() as u64);
            }
        }
    }

    /// `getShaderParameter`: `SHADER_TYPE`, `DELETE_STATUS`,
    /// `COMPILE_STATUS`; `null` with `INVALID_ENUM` for another name.
    pub(crate) fn shader_parameter(&mut self, shader: ObjectRef, pname: u32) -> Param {
        if !self.live() {
            return lost_parameter(pname);
        }
        let Some(id) = self.own(shader) else {
            return Param::Null;
        };
        let parallel = self
            .extensions
            .has(swb_gpu_ipc::Extension::ParallelShaderCompile);
        let Some(state) = self.shadow.programs.shaders.get(&id) else {
            self.error(ErrorCode::InvalidValue);
            return Param::Null;
        };
        match pname {
            SHADER_TYPE => Param::Int(i64::from(state.kind.gl())),
            DELETE_STATUS => Param::Bool(state.deleted),
            COMPILE_STATUS => Param::Bool(state.compiled.as_ref().is_some_and(|c| c.compiled)),
            // `KHR_parallel_shader_compile`: swb compiles in the call.
            COMPLETION_STATUS if parallel => Param::Bool(true),
            _ => {
                self.error(ErrorCode::InvalidEnum);
                Param::Null
            }
        }
    }

    /// The source that the last compile of shader `id` had, if the compile
    /// succeeded, "" if not; `None` for a shader without state
    /// (`WEBGL_debug_shaders`). A `shaderSource` after the compile does not
    /// change the answer (the Khronos page
    /// `conformance/extensions/webgl-debug-shaders`).
    pub(super) fn shader_source_if_compiled(&self, id: u32) -> Option<String> {
        let state = self.shadow.programs.shaders.get(&id)?;
        let compiled = state.compiled.as_ref().is_some_and(|c| c.compiled);
        Some(if compiled {
            state
                .compiled_source
                .clone()
                .unwrap_or_else(|| state.source.clone())
        } else {
            String::new()
        })
    }

    /// `getShaderInfoLog`: the checker's log ("" before a compile).
    pub(crate) fn shader_info_log(&mut self, shader: ObjectRef) -> Option<String> {
        if !self.live() {
            return None;
        }
        let id = self.shader_arg(shader)?;
        let state = self.shadow.programs.shaders.get(&id)?;
        Some(
            state
                .compiled
                .as_ref()
                .map_or_else(String::new, |c| c.log.clone()),
        )
    }

    /// `getShaderSource`.
    pub(crate) fn shader_source_text(&mut self, shader: ObjectRef) -> Option<String> {
        if !self.live() {
            return None;
        }
        let id = self.shader_arg(shader)?;
        Some(self.shadow.programs.shaders.get(&id)?.source.clone())
    }

    /// `deleteShader`: marks the shader; it ends when no program has it
    /// (OpenGL ES 3.0.6 §2.12.1).
    pub(crate) fn delete_shader(&mut self, shader: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(shader) = shader else { return };
        let Some(id) = self.own(shader) else { return };
        let Some(state) = self.shadow.programs.shaders.get_mut(&id) else {
            return;
        };
        state.deleted = true;
        self.end_shader_if_free(id);
    }

    /// Ends a deleted shader that no program has.
    fn end_shader_if_free(&mut self, id: u32) {
        let free = self
            .shadow
            .programs
            .shaders
            .get(&id)
            .is_some_and(|s| s.deleted && s.attached == 0);
        if free && let Some(state) = self.shadow.programs.shaders.remove(&id) {
            let kept = state.compiled_source.as_ref().map_or(0, String::len);
            self.page
                .release_retained(&self.shared, (state.source.len() + kept) as u64);
            self.record(&Command::DeleteShader { shader: id });
        }
    }

    /// `isShader`: a shader of this context that exists (also one that is
    /// marked for deletion and still attached, measured).
    pub(crate) fn is_shader(&mut self, shader: Option<ObjectRef>) -> bool {
        if !self.live() {
            return false;
        }
        shader.is_some_and(|s| {
            s.context == self.shared.key && self.shadow.programs.shaders.contains_key(&s.id)
        })
    }

    // ----- Programs -----

    /// `createProgram`: the id, or `None` for an invalidated object.
    pub(crate) fn create_program(&mut self) -> Option<u32> {
        if !self.live() {
            return None;
        }
        let live = self.shadow.programs.programs.len();
        let id = self.new_id(ObjectKind::Program, live, MAX_PROGRAMS)?;
        self.shadow
            .programs
            .programs
            .insert(id, ProgramState::default());
        self.record(&Command::CreateProgram { program: id });
        Some(id)
    }

    /// `deleteProgram`: marks the program; it ends when it is not in use
    /// (OpenGL ES 3.0.6 §2.12.3).
    pub(crate) fn delete_program(&mut self, program: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(program) = program else { return };
        let Some(id) = self.own(program) else { return };
        let Some(state) = self.shadow.programs.programs.get_mut(&id) else {
            return;
        };
        state.deleted = true;
        self.end_program_if_free(id);
    }

    /// Ends a deleted program that is not in use: its shaders are detached
    /// (and end if they were deleted), its memory is given back.
    fn end_program_if_free(&mut self, id: u32) {
        let free = self.shadow.programs.current != Some(id)
            && self
                .shadow
                .programs
                .programs
                .get(&id)
                .is_some_and(|p| p.deleted);
        if !free {
            return;
        }
        let Some(state) = self.shadow.programs.programs.remove(&id) else {
            return;
        };
        self.page.release_retained(&self.shared, state.retained);
        self.page.refund(&self.shared, state.value_bytes, 0);
        self.record(&Command::DeleteProgram { program: id });
        for shader in [state.vertex, state.fragment].into_iter().flatten() {
            if let Some(s) = self.shadow.programs.shaders.get_mut(&shader) {
                s.attached = s.attached.saturating_sub(1);
            }
            self.end_shader_if_free(shader);
        }
    }

    /// `isProgram`: a program of this context that exists (also one that is
    /// marked for deletion and still in use, measured).
    pub(crate) fn is_program(&mut self, program: Option<ObjectRef>) -> bool {
        if !self.live() {
            return false;
        }
        program.is_some_and(|p| {
            p.context == self.shared.key && self.shadow.programs.programs.contains_key(&p.id)
        })
    }

    /// `attachShader`: a shader that the program has already, or a second
    /// shader of one type, is `INVALID_OPERATION` (OpenGL ES 3.0.6
    /// §2.12.3).
    pub(crate) fn attach_shader(&mut self, program: ObjectRef, shader: ObjectRef) {
        if !self.live() {
            return;
        }
        let Some(p) = self.program_arg(program) else {
            return;
        };
        let Some(s) = self.shader_arg(shader) else {
            return;
        };
        let Some(kind) = self.shadow.programs.shaders.get(&s).map(|s| s.kind) else {
            return;
        };
        let Some(state) = self.shadow.programs.programs.get_mut(&p) else {
            return;
        };
        let slot = match kind {
            ShaderKind::Vertex => &mut state.vertex,
            ShaderKind::Fragment => &mut state.fragment,
        };
        if slot.is_some() {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        *slot = Some(s);
        if let Some(shader) = self.shadow.programs.shaders.get_mut(&s) {
            shader.attached += 1;
        }
        self.record(&Command::AttachShader {
            program: p,
            shader: s,
        });
    }

    /// `detachShader`: a shader that the program does not have is
    /// `INVALID_OPERATION`; a deleted shader ends when no program has it.
    pub(crate) fn detach_shader(&mut self, program: ObjectRef, shader: ObjectRef) {
        if !self.live() {
            return;
        }
        let Some(p) = self.program_arg(program) else {
            return;
        };
        // A shader marked for deletion can still be detached (OpenGL ES
        // 3.0.6 §2.12.1).
        let Some(s) = self.own(shader) else { return };
        if !self.shadow.programs.shaders.contains_key(&s) {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let Some(state) = self.shadow.programs.programs.get_mut(&p) else {
            return;
        };
        if state.vertex == Some(s) {
            state.vertex = None;
        } else if state.fragment == Some(s) {
            state.fragment = None;
        } else {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        if let Some(shader) = self.shadow.programs.shaders.get_mut(&s) {
            shader.attached = shader.attached.saturating_sub(1);
        }
        self.record(&Command::DetachShader {
            program: p,
            shader: s,
        });
        self.end_shader_if_free(s);
    }

    /// `getAttachedShaders`.
    pub(crate) fn attached_shaders(&mut self, program: ObjectRef) -> Option<Vec<u32>> {
        if !self.live() {
            return None;
        }
        let id = self.program_arg(program)?;
        let state = self.shadow.programs.programs.get(&id)?;
        Some(
            [state.vertex, state.fragment]
                .into_iter()
                .flatten()
                .collect(),
        )
    }

    /// `bindAttribLocation` (WebGL 1 §5.14.9 and §6.20, OpenGL ES 3.0.6
    /// §2.12.5): for the next link.
    pub(crate) fn bind_attrib_location(&mut self, program: ObjectRef, index: u32, name: &str) {
        if !self.live() {
            return;
        }
        let Some(id) = self.program_arg(program) else {
            return;
        };
        if index >= self.limits.count(MAX_VERTEX_ATTRIBS) {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        if name.chars().count() > self.name_limit(MAX_NAME) || !valid_name(name) {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        if reserved(name) || name.starts_with("gl_") {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        if let Some(state) = self.shadow.programs.programs.get_mut(&id) {
            state.bindings.bind(index, name);
        }
    }

    /// `linkProgram`: the checker's link (ADR 0061 section 4). A link that
    /// passes records the emitted shaders, the link and the uniform list.
    pub(crate) fn link_program(&mut self, program: ObjectRef) {
        if !self.live() {
            return;
        }
        let Some(id) = self.program_arg(program) else {
            return;
        };
        // The program of a capture, also of a paused one (OpenGL ES 3.0.6
        // §2.15.2).
        if self.shadow.feedback.holds_program(id) {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let Some(outcome) = self.link_outcome(id) else {
            return;
        };
        let LinkOutcome {
            result,
            log,
            captured,
            vertex_id,
            fragment_id,
        } = outcome;
        let retained = result
            .vertex
            .iter()
            .chain(result.fragment.iter())
            .map(|e| e.text.len() as u64)
            .sum::<u64>()
            + log.len() as u64;
        let value_words: u64 = located(&result)
            .map(|u| u64::from(u.size) * u64::from(components(u.ty)))
            .sum();
        if !self.charge_link(id, retained, value_words * 4) {
            return;
        }
        let records = result.linked.then(|| {
            let texts = [
                (vertex_id, result.vertex.as_ref().map(|e| e.text.clone())),
                (
                    fragment_id,
                    result.fragment.as_ref().map(|e| e.text.clone()),
                ),
            ];
            let names: Vec<UniformName> = located(&result)
                .map(|u| UniformName {
                    name: u.emitted.clone(),
                    size: if u.array { u.size } else { 1 },
                })
                .collect();
            (texts, encode_uniform_names(&names))
        });
        self.store_link(id, (result, log, captured), (retained, value_words * 4));
        let Some((texts, uniforms)) = records else {
            return;
        };
        self.record_link(id, texts, &uniforms);
    }

    /// The checker's link of the program `id` with its shaders (a missing or
    /// uncompiled one fails the link), and the log of the link. `None` if
    /// the program is gone.
    fn link_outcome(&self, id: u32) -> Option<LinkOutcome> {
        let limits = self.checker_limits();
        let state = self.shadow.programs.programs.get(&id)?;
        let shader = |slot: Option<u32>, stage: Stage| -> Rc<Shader> {
            slot.and_then(|s| self.shadow.programs.shaders.get(&s))
                .and_then(|s| s.compiled.clone())
                .unwrap_or_else(|| Rc::new(not_compiled(stage)))
        };
        let (vertex_id, fragment_id) = (state.vertex, state.fragment);
        let vertex = shader(vertex_id, Stage::Vertex);
        let fragment = shader(fragment_id, Stage::Fragment);
        // A missing stage fails with Chromium's sentence (measured: probe
        // case `program-calls`); the checker's link reports shaders that
        // did not compile.
        let (result, log) = if vertex_id.is_none() || fragment_id.is_none() {
            (Program::default(), MISSING_STAGE.to_owned())
        } else {
            let result = swb_glsl::link(&vertex, &fragment, &state.bindings, &limits);
            if result.linked && !uniform_list_fits(&result) {
                (Program::default(), TOO_MANY_UNIFORMS.to_owned())
            } else {
                let log = result.log.clone();
                (result, log)
            }
        };
        let (result, log, captured) =
            super::transform_feedback::link(&state.feedback, &vertex, result, log);
        Some(LinkOutcome {
            result,
            log,
            captured,
            vertex_id,
            fragment_id,
        })
    }

    /// Charges the page's budgets for the new link of the program `id`
    /// (`retained` bytes of text, `value_bytes` of uniform values) and
    /// refunds the old link's. `false` (and `OUT_OF_MEMORY`) if a budget
    /// refuses; then nothing changes.
    fn charge_link(&mut self, id: u32, retained: u64, value_bytes: u64) -> bool {
        let Some(state) = self.shadow.programs.programs.get(&id) else {
            return false;
        };
        let (old_retained, old_values) = (state.retained, state.value_bytes);
        if !self.page.retain(&self.shared, retained) {
            self.error(ErrorCode::OutOfMemory);
            return false;
        }
        if !self.page.charge(&self.shared, value_bytes, 0) {
            self.page.release_retained(&self.shared, retained);
            self.error(ErrorCode::OutOfMemory);
            return false;
        }
        self.page.release_retained(&self.shared, old_retained);
        self.page.refund(&self.shared, old_values, 0);
        true
    }

    /// Keeps the link `result` in the shadow of the program `id`: the log,
    /// the captured outputs, the zeroed uniform values, the first element of
    /// each uniform and the charged sizes `(retained, value_bytes)`.
    fn store_link(
        &mut self,
        id: u32,
        (result, log, captured): (Program, String, Captured),
        charged: (u64, u64),
    ) {
        let linked = result.linked;
        let mut first = 0u32;
        let first_element: Vec<u32> = result
            .uniforms
            .iter()
            .map(|u| {
                let at = first;
                if u.has_location() {
                    first = first.saturating_add(if u.array { u.size } else { 1 });
                }
                at
            })
            .collect();
        let values = result
            .uniforms
            .iter()
            .map(|u| {
                if u.has_location() {
                    vec![0u32; (u.size * components(u.ty)) as usize]
                } else {
                    Vec::new()
                }
            })
            .collect();
        let block_bindings = vec![0; result.blocks.len()];
        if let Some(state) = self.shadow.programs.programs.get_mut(&id) {
            state.link = Some(Rc::new(result));
            state.log = log;
            state.link_number = state.link_number.wrapping_add(1);
            state.rejected = false;
            state.validated = false;
            state.values = values;
            state.block_bindings = block_bindings;
            state.first_element = first_element;
            (state.retained, state.value_bytes) = charged;
            state.feedback.linked(linked, captured);
        }
    }

    /// Records the linked program `id`: the emitted text of each shader
    /// (`texts`: its id and text), then the link with the uniform list.
    fn record_link(&mut self, id: u32, texts: [(Option<u32>, Option<String>); 2], uniforms: &[u8]) {
        for (shader, text) in texts {
            let (Some(shader), Some(text)) = (shader, text) else {
                continue;
            };
            let Some(source) = self.inline_or_transfer(text.as_bytes()) else {
                return;
            };
            self.record(&Command::CompileShader { shader, source });
        }
        let Some(uniforms) = self.inline_or_transfer(uniforms) else {
            return;
        };
        self.record_feedback_varyings(id);
        self.record(&Command::LinkProgram {
            program: id,
            uniforms,
        });
    }

    /// The data of a record: inline up to 64 KiB, else in the transfer
    /// area (`None`: the context is lost).
    pub(super) fn inline_or_transfer<'a>(&mut self, bytes: &'a [u8]) -> Option<Data<'a>> {
        if bytes.len() <= INLINE_DATA_MAX {
            Some(Data::Inline(bytes))
        } else {
            self.data(bytes)
        }
    }

    /// The GPU process reported that the driver rejected a program that
    /// the checker linked (`ProgramFailed`, ADR 0060 section 3): a
    /// warning with both logs; the program counts as not linked from now
    /// on. The engine's poll calls this between tasks.
    pub(crate) fn program_failed(&mut self, program: u32, shader_log: &str, link_log: &str) {
        let Some(state) = self.shadow.programs.programs.get_mut(&program) else {
            return;
        };
        log::warn!(
            "WebGL: the driver rejected a program that swb's shader checker linked (a checker bug): {shader_log} {link_log}"
        );
        if let Some(link) = &state.link {
            for emitted in link.vertex.iter().chain(link.fragment.iter()) {
                log::warn!("WebGL: the emitted shader:\n{}", numbered(&emitted.text));
            }
        }
        state.rejected = true;
        state.validated = false;
    }

    /// `useProgram`: a program that is not linked is `INVALID_OPERATION`; a
    /// deleted program that stops being in use ends.
    pub(crate) fn use_program(&mut self, program: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let id = match program {
            None => None,
            Some(object) => {
                let Some(id) = self.program_arg(object) else {
                    return;
                };
                if !self
                    .shadow
                    .programs
                    .programs
                    .get(&id)
                    .is_some_and(ProgramState::linked)
                {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                }
                Some(id)
            }
        };
        // Not while a capture runs, also for the program in use (OpenGL
        // ES 3.0.6 §2.15.2; Chrome, measured).
        if self.shadow.feedback.capturing() {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let old = std::mem::replace(&mut self.shadow.programs.current, id);
        self.record(&Command::UseProgram { program: id });
        if let Some(old) = old
            && Some(old) != id
        {
            self.end_program_if_free(old);
        }
    }

    /// `getProgramParameter` (WebGL 2 §5.14.9): the counts of the last link
    /// that passed; `null` with `INVALID_ENUM` for another name.
    pub(crate) fn program_parameter(&mut self, program: ObjectRef, pname: u32) -> Param {
        if !self.live() {
            return lost_parameter(pname);
        }
        let Some(id) = self.own(program) else {
            return Param::Null;
        };
        let Some(state) = self.shadow.programs.programs.get(&id) else {
            self.error(ErrorCode::InvalidValue);
            return Param::Null;
        };
        let count = |n: usize| Param::Int(i64::try_from(n).unwrap_or(i64::MAX));
        let linked = state.linked_program();
        match pname {
            // `KHR_parallel_shader_compile`: swb links in the call.
            COMPLETION_STATUS
                if self
                    .extensions
                    .has(swb_gpu_ipc::Extension::ParallelShaderCompile) =>
            {
                Param::Bool(true)
            }
            DELETE_STATUS => Param::Bool(state.deleted),
            LINK_STATUS => Param::Bool(state.linked()),
            VALIDATE_STATUS => Param::Bool(state.validated),
            ATTACHED_SHADERS => count(
                [state.vertex, state.fragment]
                    .iter()
                    .filter(|s| s.is_some())
                    .count(),
            ),
            ACTIVE_ATTRIBUTES => count(linked.map_or(0, |l| l.attributes.len())),
            ACTIVE_UNIFORMS => count(linked.map_or(0, |l| l.uniforms.len())),
            TRANSFORM_FEEDBACK_BUFFER_MODE => Param::Int(state.feedback.mode()),
            TRANSFORM_FEEDBACK_VARYINGS => Param::Int(state.feedback.count()),
            ACTIVE_UNIFORM_BLOCKS => count(linked.map_or(0, |l| l.blocks.len())),
            _ => {
                self.error(ErrorCode::InvalidEnum);
                Param::Null
            }
        }
    }

    /// `getProgramInfoLog`: the checker's link log, or the sentence of a
    /// program that the driver rejected.
    pub(crate) fn program_info_log(&mut self, program: ObjectRef) -> Option<String> {
        if !self.live() {
            return None;
        }
        let id = self.program_arg(program)?;
        let state = self.shadow.programs.programs.get(&id)?;
        if state.rejected {
            return Some(REJECTED_LOG.to_owned());
        }
        Some(state.log.clone())
    }

    /// `validateProgram` (OpenGL ES 3.0.6 §2.12.10): `VALIDATE_STATUS` is
    /// true for a linked program whose samplers of different types do not
    /// share a texture unit.
    pub(crate) fn validate_program(&mut self, program: ObjectRef) {
        if !self.live() {
            return;
        }
        let Some(id) = self.program_arg(program) else {
            return;
        };
        let ok = self.samplers_agree(id);
        if let Some(state) = self.shadow.programs.programs.get_mut(&id) {
            state.validated = state.linked() && ok;
        }
    }

    /// The link of a program argument of a location query: `None` with the
    /// query's error (another context, deleted, not linked).
    fn linked_arg(&mut self, program: ObjectRef) -> Option<(u32, Rc<Program>)> {
        let id = self.program_arg(program)?;
        let link = self
            .shadow
            .programs
            .programs
            .get(&id)
            .and_then(|p| p.linked_program().cloned());
        if link.is_none() {
            self.error(ErrorCode::InvalidOperation);
        }
        Some((id, link?))
    }

    /// The checks of a name of a location query (WebGL 1 §5.14.9):
    /// `INVALID_VALUE` for a long name or a character outside the GLSL
    /// set; false (no error) for a reserved prefix.
    fn query_name(&mut self, name: &str) -> bool {
        if name.chars().count() > self.name_limit(MAX_NAME) || !valid_name(name) {
            self.error(ErrorCode::InvalidValue);
            return false;
        }
        !reserved(name)
    }

    /// `getAttribLocation`: the location of the checker's link, -1 when
    /// none.
    pub(crate) fn attrib_location(&mut self, program: ObjectRef, name: &str) -> i32 {
        if !self.live() {
            return -1;
        }
        let Some((_, link)) = self.linked_arg(program) else {
            return -1;
        };
        if !self.query_name(name) {
            return -1;
        }
        link.attrib_location(name)
    }

    /// `getFragDataLocation`.
    pub(crate) fn frag_data_location(&mut self, program: ObjectRef, name: &str) -> i32 {
        if !self.live() {
            return -1;
        }
        let Some((_, link)) = self.linked_arg(program) else {
            return -1;
        };
        if !self.query_name(name) {
            return -1;
        }
        link.frag_data_location(name)
    }

    /// `getUniformLocation`: a new location at each call (ADR 0060 section
    /// 3), `None` for a name that is not an active uniform.
    pub(crate) fn uniform_location(&mut self, program: ObjectRef, name: &str) -> Option<Location> {
        if !self.live() {
            return None;
        }
        let (id, link) = self.linked_arg(program)?;
        if !self.query_name(name) {
            return None;
        }
        let (index, element) = link.uniform_location(name)?;
        let number = self.shadow.programs.programs.get(&id)?.link_number;
        Some(Location {
            context: self.shared.key,
            program: id,
            link: number,
            index: u32::try_from(index).ok()?,
            element,
        })
    }

    /// `getActiveUniform`: `INVALID_VALUE` for an index past the active
    /// uniforms.
    pub(crate) fn active_uniform(&mut self, program: ObjectRef, index: u32) -> Option<ActiveEntry> {
        self.active_entry(program, index, |link, i| {
            link.uniforms.get(i).map(|u| ActiveEntry {
                name: u.name.clone(),
                size: i32::try_from(u.size).unwrap_or(i32::MAX),
                kind: u.ty,
            })
        })
    }

    /// `getActiveAttrib`, as [`Context::active_uniform`].
    pub(crate) fn active_attrib(&mut self, program: ObjectRef, index: u32) -> Option<ActiveEntry> {
        self.active_entry(program, index, |link, i| {
            link.attributes.get(i).map(|a| ActiveEntry {
                name: a.name.clone(),
                size: i32::try_from(a.size).unwrap_or(i32::MAX),
                kind: a.ty,
            })
        })
    }

    /// `getUniformIndices` (OpenGL ES 3.0.6 §2.12.6): the index of each
    /// name (`INVALID_INDEX` for a name that is not an active uniform; all
    /// of them for a program that did not link, without an error); an
    /// empty list with the error of another context's or a deleted program
    /// (Chromium, measured: probe case `uniform-indices`).
    pub(crate) fn uniform_indices(
        &mut self,
        program: ObjectRef,
        names: &[String],
    ) -> Option<Vec<u32>> {
        if !self.live() {
            return None;
        }
        let Some(id) = self.program_arg(program) else {
            return Some(Vec::new());
        };
        let link = self
            .shadow
            .programs
            .programs
            .get(&id)
            .and_then(|p| p.linked_program().cloned());
        Some(
            names
                .iter()
                .map(|name| {
                    link.as_ref()
                        .and_then(|l| l.uniform_index(name))
                        .and_then(|i| u32::try_from(i).ok())
                        .unwrap_or(u32::MAX)
                })
                .collect(),
        )
    }

    /// `getActiveUniforms` (WebGL 2 §5.14.11, OpenGL ES 3.0.6 §2.12.6):
    /// the name (`INVALID_ENUM`; `UNIFORM_NAME_LENGTH` is not a WebGL
    /// name), an index past the active uniforms (`INVALID_VALUE`), then a
    /// list of the uniforms' types or sizes, or of what the uniform has in
    /// its uniform block: the block's index, the offset, the strides
    /// (std140, ADR 0180) and whether a matrix is row major. A uniform of
    /// the default block has -1 and false there.
    pub(crate) fn active_uniforms(
        &mut self,
        program: ObjectRef,
        indices: &[u32],
        pname: u32,
    ) -> Param {
        const TYPE: u32 = 0x8A37;
        const SIZE: u32 = 0x8A38;
        const BLOCK_INDEX: u32 = 0x8A3A;
        const OFFSET: u32 = 0x8A3B;
        const ARRAY_STRIDE: u32 = 0x8A3C;
        const IS_ROW_MAJOR: u32 = 0x8A3E;
        if !self.live() {
            return Param::Null;
        }
        let Some(id) = self.program_arg(program) else {
            return Param::Null;
        };
        if !matches!(pname, TYPE | SIZE | IS_ROW_MAJOR | 0x8A3A..=0x8A3D) {
            self.error(ErrorCode::InvalidEnum);
            return Param::Null;
        }
        let link = self
            .shadow
            .programs
            .programs
            .get(&id)
            .and_then(|p| p.linked_program().cloned());
        let count = link.as_ref().map_or(0, |l| l.uniforms.len());
        let entries: Option<Vec<&swb_glsl::ActiveUniform>> = indices
            .iter()
            .map(|&i| {
                usize::try_from(i)
                    .ok()
                    .filter(|&i| i < count)
                    .and_then(|i| link.as_ref()?.uniforms.get(i))
            })
            .collect();
        let Some(entries) = entries else {
            self.error(ErrorCode::InvalidValue);
            return Param::Null;
        };
        match pname {
            TYPE => Param::Ints(entries.iter().map(|u| i64::from(u.ty)).collect()),
            SIZE => Param::Ints(entries.iter().map(|u| i64::from(u.size)).collect()),
            IS_ROW_MAJOR => Param::Bools(
                entries
                    .iter()
                    .map(|u| u.block.is_some_and(|b| b.row_major))
                    .collect(),
            ),
            _ => Param::Ints(
                entries
                    .iter()
                    .map(|u| {
                        u.block.map_or(-1, |b| match pname {
                            BLOCK_INDEX => i64::from(b.block),
                            OFFSET => i64::from(b.offset),
                            ARRAY_STRIDE => i64::from(b.array_stride),
                            // UNIFORM_MATRIX_STRIDE.
                            _ => i64::from(b.matrix_stride),
                        })
                    })
                    .collect(),
            ),
        }
    }

    fn active_entry(
        &mut self,
        program: ObjectRef,
        index: u32,
        entry: impl Fn(&Program, usize) -> Option<ActiveEntry>,
    ) -> Option<ActiveEntry> {
        if !self.live() {
            return None;
        }
        let id = self.program_arg(program)?;
        let state = self.shadow.programs.programs.get(&id)?;
        // A program that did not link has no active entries.
        let found = state
            .linked_program()
            .and_then(|l| entry(l, usize::try_from(index).ok()?));
        if found.is_none() {
            self.error(ErrorCode::InvalidValue);
        }
        found
    }

    /// True if no two samplers of different types of the program `id` use
    /// one texture unit (OpenGL ES 3.0.6 §2.12.10).
    pub(super) fn samplers_agree(&self, id: u32) -> bool {
        let Some(state) = self.shadow.programs.programs.get(&id) else {
            return false;
        };
        let Some(link) = state.linked_program() else {
            return false;
        };
        let mut units: HashMap<u32, u32> = HashMap::new();
        for (u, values) in link.uniforms.iter().zip(&state.values) {
            if super::uniforms::sampler(u.ty).is_none() {
                continue;
            }
            for &unit in values {
                if *units.entry(unit).or_insert(u.ty) != u.ty {
                    return false;
                }
            }
        }
        true
    }
}

/// A shader that did not compile, for a link that misses a stage.
fn not_compiled(stage: Stage) -> Shader {
    Shader {
        stage,
        version: swb_glsl::Version::default(),
        compiled: false,
        log: String::new(),
        diagnostics: Vec::new(),
        tree: None,
        info: None,
    }
}

/// `text` with line numbers, for the warning of a rejected program (ADR
/// 0061 section 5).
fn numbered(text: &str) -> String {
    let mut out = String::new();
    for (i, line) in text.lines().enumerate() {
        let _ = writeln!(out, "{:4} {line}", i + 1);
    }
    out
}
