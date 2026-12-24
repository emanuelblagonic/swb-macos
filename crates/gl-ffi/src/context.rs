//! An OpenGL ES 3.0 context and its safe methods (ADR 0060 section 8): the
//! context itself, the current context per thread, the queries (strings,
//! limits, errors, the reset status), the fixed-function state and the
//! fences. Buffers and draws are in `vertex.rs`, textures, framebuffers and
//! pixel reads in `images.rs`, shaders and programs in `program.rs`.
//!
//! Each method first makes its context current on the calling thread if
//! another one is (a thread-local id), so that the shadow state of the
//! context always describes the context that the driver uses. A method
//! returns an error, and calls nothing, when that fails.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::AtomicU64;
#[cfg(not(target_os = "macos"))]
use std::sync::atomic::Ordering;

use crate::Error;
#[cfg(not(target_os = "macos"))]
use crate::consts::{
    EGL_OPENGL_ES_API, EGL_TRUE, GL_CONTEXT_ROBUST_ACCESS, GL_LOSE_CONTEXT_ON_RESET, GL_RENDERER,
    GL_RESET_NOTIFICATION_STRATEGY, GL_SHADING_LANGUAGE_VERSION, GL_VENDOR, GL_VERSION,
};
use crate::consts::{
    GL_ALIASED_LINE_WIDTH_RANGE, GL_ALIASED_POINT_SIZE_RANGE, GL_EXTENSIONS,
    GL_MAX_3D_TEXTURE_SIZE, GL_MAX_ARRAY_TEXTURE_LAYERS, GL_MAX_COLOR_ATTACHMENTS,
    GL_MAX_COMBINED_TEXTURE_IMAGE_UNITS, GL_MAX_COMBINED_UNIFORM_BLOCKS,
    GL_MAX_CUBE_MAP_TEXTURE_SIZE, GL_MAX_DRAW_BUFFERS, GL_MAX_ELEMENT_INDEX,
    GL_MAX_ELEMENTS_INDICES, GL_MAX_ELEMENTS_VERTICES, GL_MAX_FRAGMENT_INPUT_COMPONENTS,
    GL_MAX_FRAGMENT_UNIFORM_BLOCKS, GL_MAX_FRAGMENT_UNIFORM_COMPONENTS,
    GL_MAX_FRAGMENT_UNIFORM_VECTORS, GL_MAX_PROGRAM_TEXEL_OFFSET, GL_MAX_RENDERBUFFER_SIZE,
    GL_MAX_SAMPLES, GL_MAX_SERVER_WAIT_TIMEOUT, GL_MAX_TEXTURE_IMAGE_UNITS,
    GL_MAX_TEXTURE_LOD_BIAS, GL_MAX_TEXTURE_SIZE, GL_MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS,
    GL_MAX_TRANSFORM_FEEDBACK_SEPARATE_ATTRIBS, GL_MAX_TRANSFORM_FEEDBACK_SEPARATE_COMPONENTS,
    GL_MAX_UNIFORM_BLOCK_SIZE, GL_MAX_UNIFORM_BUFFER_BINDINGS, GL_MAX_VARYING_COMPONENTS,
    GL_MAX_VARYING_VECTORS, GL_MAX_VERTEX_ATTRIBS, GL_MAX_VERTEX_OUTPUT_COMPONENTS,
    GL_MAX_VERTEX_TEXTURE_IMAGE_UNITS, GL_MAX_VERTEX_UNIFORM_BLOCKS,
    GL_MAX_VERTEX_UNIFORM_COMPONENTS, GL_MAX_VERTEX_UNIFORM_VECTORS, GL_MAX_VIEWPORT_DIMS,
    GL_MIN_PROGRAM_TEXEL_OFFSET, GL_NUM_EXTENSIONS, GL_SUBPIXEL_BITS, GL_SYNC_FLUSH_COMMANDS_BIT,
    GL_SYNC_GPU_COMMANDS_COMPLETE, GL_UNIFORM_BUFFER_OFFSET_ALIGNMENT,
};
use crate::display::Display;
#[cfg(not(target_os = "macos"))]
use crate::display::{create_context, egl_error, gles_version};
use crate::handles::Fence;
#[cfg(not(target_os = "macos"))]
use crate::loader::GlFunctions;
use crate::loader::{EglHandle, driver_string};
use crate::pixels::PixelLayout;
use crate::transform_feedback::FeedbackShadow;
use crate::vertex::VertexShadow;

// macOS: a CGL context instead of an EGL context (ADR 0179).
#[cfg(target_os = "macos")]
#[path = "mac/context.rs"]
mod mac;

thread_local! {
    /// The id of the context that is current on this thread (0: none).
    static CURRENT: Cell<u64> = const { Cell::new(0) };
}

/// Forgets which context is current on this thread, so that the next call
/// of any context makes its own context current again. For code that makes
/// a context current or releases one outside [`GlContext`] (the test
/// context of a candidate display, `display.rs`).
pub(crate) fn forget_current() {
    CURRENT.set(0);
}

/// The ids of contexts, unique in the process (0 is "none").
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The integer queries that [`GlContext::integer_limit`] answers, with the
/// number of values each writes (OpenGL ES 3.0.6 Tables 6.31 to 6.37).
/// Other queries are refused: some write a list of driver-defined length.
pub const INTEGER_LIMITS: &[(u32, usize)] = &[
    (GL_SUBPIXEL_BITS, 1),
    (GL_MAX_TEXTURE_SIZE, 1),
    (GL_MAX_3D_TEXTURE_SIZE, 1),
    (GL_MAX_ARRAY_TEXTURE_LAYERS, 1),
    (GL_MAX_CUBE_MAP_TEXTURE_SIZE, 1),
    (GL_MAX_RENDERBUFFER_SIZE, 1),
    (GL_MAX_VIEWPORT_DIMS, 2),
    (GL_MAX_SAMPLES, 1),
    (GL_MAX_ELEMENT_INDEX, 1),
    (GL_MAX_ELEMENTS_VERTICES, 1),
    (GL_MAX_ELEMENTS_INDICES, 1),
    (GL_MAX_VERTEX_ATTRIBS, 1),
    (GL_MAX_VERTEX_UNIFORM_VECTORS, 1),
    (GL_MAX_FRAGMENT_UNIFORM_VECTORS, 1),
    (GL_MAX_VARYING_VECTORS, 1),
    (GL_MAX_VERTEX_UNIFORM_COMPONENTS, 1),
    (GL_MAX_FRAGMENT_UNIFORM_COMPONENTS, 1),
    (GL_MAX_VERTEX_OUTPUT_COMPONENTS, 1),
    (GL_MAX_FRAGMENT_INPUT_COMPONENTS, 1),
    (GL_MAX_VARYING_COMPONENTS, 1),
    (GL_MAX_TEXTURE_IMAGE_UNITS, 1),
    (GL_MAX_VERTEX_TEXTURE_IMAGE_UNITS, 1),
    (GL_MAX_COMBINED_TEXTURE_IMAGE_UNITS, 1),
    (GL_MAX_DRAW_BUFFERS, 1),
    (GL_MAX_COLOR_ATTACHMENTS, 1),
    (GL_MAX_UNIFORM_BUFFER_BINDINGS, 1),
    (GL_MAX_UNIFORM_BLOCK_SIZE, 1),
    (GL_MAX_VERTEX_UNIFORM_BLOCKS, 1),
    (GL_MAX_FRAGMENT_UNIFORM_BLOCKS, 1),
    (GL_MAX_COMBINED_UNIFORM_BLOCKS, 1),
    (GL_UNIFORM_BUFFER_OFFSET_ALIGNMENT, 1),
    (GL_MAX_TRANSFORM_FEEDBACK_SEPARATE_ATTRIBS, 1),
    (GL_MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS, 1),
    (GL_MAX_TRANSFORM_FEEDBACK_SEPARATE_COMPONENTS, 1),
    (GL_MIN_PROGRAM_TEXEL_OFFSET, 1),
    (GL_MAX_PROGRAM_TEXEL_OFFSET, 1),
    (GL_MAX_SERVER_WAIT_TIMEOUT, 1),
];

/// The floating-point queries of [`GlContext::float_limit`], as
/// [`INTEGER_LIMITS`].
pub const FLOAT_LIMITS: &[(u32, usize)] = &[
    (GL_MAX_TEXTURE_LOD_BIAS, 1),
    (GL_ALIASED_LINE_WIDTH_RANGE, 2),
    (GL_ALIASED_POINT_SIZE_RANGE, 2),
];

/// What the driver reports about a context.
#[derive(Clone, Debug, Default)]
pub struct ContextInfo {
    /// `GL_VENDOR`.
    pub vendor: String,
    /// `GL_RENDERER`.
    pub renderer: String,
    /// `GL_VERSION`.
    pub version: String,
    /// `GL_SHADING_LANGUAGE_VERSION`.
    pub glsl: String,
    /// The extensions (`glGetStringi`).
    pub extensions: Vec<String>,
    /// `GL_CONTEXT_ROBUST_ACCESS` is 1 (always: [`Display::open`] takes no
    /// display without it).
    pub robust_access: bool,
    /// `GL_RESET_NOTIFICATION_STRATEGY` is `LOSE_CONTEXT_ON_RESET`.
    pub lose_context_on_reset: bool,
    /// The driver has `glGetGraphicsResetStatus` for this context.
    pub reset_status: bool,
}

/// Which `glGetGraphicsResetStatus` the context calls.
#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy, Debug)]
enum ResetStatus {
    None,
    Core,
    Khr,
    Ext,
}

/// An OpenGL ES 3.0 context with robust buffer access. Not `Send` and not
/// `Sync` (it holds an `Rc<Display>`): the GL thread owns all contexts.
pub struct GlContext {
    pub(crate) display: Rc<Display>,
    raw: EglHandle,
    pub(crate) id: u64,
    #[cfg(not(target_os = "macos"))]
    reset_status: ResetStatus,
    /// The private vertex array object and what it reads through.
    pub(crate) vertex: VertexShadow,
    /// The pack and unpack parameters that the driver has now.
    pub(crate) pack: PixelLayout,
    pub(crate) unpack: PixelLayout,
    /// The transform feedback objects and their captures.
    pub(crate) feedback: RefCell<FeedbackShadow>,
    /// What only the macOS layer keeps (ADR 0179).
    #[cfg(target_os = "macos")]
    pub(crate) mac: mac::MacState,
}

impl std::fmt::Debug for GlContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlContext")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl GlContext {
    /// A new context on `display`, with its private vertex array object
    /// bound (`vertex.rs`).
    #[cfg(not(target_os = "macos"))]
    pub fn new(display: &Rc<Display>) -> Result<GlContext, Error> {
        let api = display.api;
        // SAFETY: selects OpenGL ES for this thread's EGL calls (the API is
        // per thread, EGL 1.5 §3.7).
        if unsafe { (api.egl.bind_api)(EGL_OPENGL_ES_API) } != EGL_TRUE {
            return Err(egl_error(api, "eglBindAPI"));
        }
        let raw = create_context(api, display.raw, display.config, display.robustness)?;
        let mut context = GlContext {
            display: Rc::clone(display),
            raw,
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            reset_status: ResetStatus::None,
            vertex: VertexShadow::default(),
            pack: PixelLayout::INITIAL,
            unpack: PixelLayout::INITIAL,
            feedback: RefCell::default(),
        };
        let gl = context.gl()?;
        context.vertex = VertexShadow::create(gl);
        let version = gles_version(&context.string(GL_VERSION)?);
        let extensions = context.extensions()?;
        let has = |name: &str| extensions.iter().any(|e| e == name);
        context.reset_status = if version >= (3, 2) && api.reset_core.is_some() {
            ResetStatus::Core
        } else if has("GL_KHR_robustness") && api.reset_khr.is_some() {
            ResetStatus::Khr
        } else if has("GL_EXT_robustness") && api.reset_ext.is_some() {
            ResetStatus::Ext
        } else {
            ResetStatus::None
        };
        Ok(context)
    }

    /// Makes the context current on this thread if it is not, and gives
    /// the functions.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn gl(&self) -> Result<&'static GlFunctions, Error> {
        let api = self.display.api;
        if CURRENT.get() != self.id {
            let null = std::ptr::null_mut();
            // SAFETY: the display and the context are valid; no surface
            // (EGL_KHR_surfaceless_context, checked when the display was
            // opened).
            let ok = unsafe { (api.egl.make_current)(self.display.raw, null, null, self.raw) };
            if ok != EGL_TRUE {
                CURRENT.set(0);
                return Err(egl_error(api, "eglMakeCurrent"));
            }
            CURRENT.set(self.id);
        }
        Ok(&api.gl)
    }

    /// The display.
    pub fn display(&self) -> &Rc<Display> {
        &self.display
    }

    fn string(&self, name: u32) -> Result<String, Error> {
        let gl = self.gl()?;
        // SAFETY: a static string of the current context, or null.
        Ok(driver_string(unsafe { (gl.get_string)(name) }.cast()))
    }

    fn extensions(&self) -> Result<Vec<String>, Error> {
        let gl = self.gl()?;
        let mut count = 0;
        // SAFETY: the query gives one integer.
        unsafe { (gl.get_integerv)(GL_NUM_EXTENSIONS, &raw mut count) };
        Ok((0..count.clamp(0, 4096) as u32)
            .map(|i| {
                // SAFETY: `i` is below GL_NUM_EXTENSIONS; a static string
                // or null.
                driver_string(unsafe { (gl.get_stringi)(GL_EXTENSIONS, i) }.cast())
            })
            .collect())
    }

    /// What the driver reports: strings, extensions, robustness.
    #[cfg(not(target_os = "macos"))]
    pub fn info(&self) -> Result<ContextInfo, Error> {
        let gl = self.gl()?;
        let mut robust = 0;
        // SAFETY: the query gives one integer (checked to exist when the
        // display was opened).
        unsafe { (gl.get_integerv)(GL_CONTEXT_ROBUST_ACCESS, &raw mut robust) };
        let mut strategy = 0;
        // SAFETY: as above.
        unsafe { (gl.get_integerv)(GL_RESET_NOTIFICATION_STRATEGY, &raw mut strategy) };
        Ok(ContextInfo {
            vendor: self.string(GL_VENDOR)?,
            renderer: self.string(GL_RENDERER)?,
            version: self.string(GL_VERSION)?,
            glsl: self.string(GL_SHADING_LANGUAGE_VERSION)?,
            extensions: self.extensions()?,
            robust_access: robust == 1,
            lose_context_on_reset: strategy as u32 == GL_LOSE_CONTEXT_ON_RESET,
            reset_status: !matches!(self.reset_status, ResetStatus::None),
        })
    }

    /// The values of an integer query of [`INTEGER_LIMITS`]
    /// (`glGetInteger64v`); refused for other queries.
    pub fn integer_limit(&self, pname: u32) -> Result<Vec<i64>, Error> {
        let count = lookup(INTEGER_LIMITS, pname)?;
        #[cfg(target_os = "macos")]
        if let Some(values) = self.mac_integer_limit(pname)? {
            return Ok(values);
        }
        let gl = self.gl()?;
        let mut values = [0i64; 4];
        // SAFETY: the queries of the table write at most `count` <= 2
        // values; room for 4.
        unsafe { (gl.get_integer64v)(pname, values.as_mut_ptr()) };
        Ok(values[..count].to_vec())
    }

    /// The values of a floating-point query of [`FLOAT_LIMITS`]
    /// (`glGetFloatv`); refused for other queries.
    pub fn float_limit(&self, pname: u32) -> Result<Vec<f32>, Error> {
        let count = lookup(FLOAT_LIMITS, pname)?;
        #[cfg(target_os = "macos")]
        let pname = GlContext::mac_float_query(pname);
        let gl = self.gl()?;
        let mut values = [0f32; 4];
        // SAFETY: as in `integer_limit`.
        unsafe { (gl.get_floatv)(pname, values.as_mut_ptr()) };
        Ok(values[..count].to_vec())
    }

    /// `glGetShaderPrecisionFormat`: the range (two values) and the
    /// precision.
    pub fn shader_precision(&self, shader: u32, precision: u32) -> Result<[i32; 3], Error> {
        let gl = self.gl()?;
        let mut range = [0i32; 2];
        let mut bits = 0;
        // SAFETY: the call writes two integers to `range` and one to `bits`
        // (OpenGL ES 3.0.6 §6.1.12), or nothing for a wrong enum.
        unsafe {
            (gl.get_shader_precision_format)(shader, precision, range.as_mut_ptr(), &raw mut bits);
        };
        Ok([range[0], range[1], bits])
    }

    /// `glGetError()`.
    pub fn get_error(&self) -> Result<u32, Error> {
        let gl = self.gl()?;
        // SAFETY: no arguments.
        Ok(unsafe { (gl.get_error)() })
    }

    /// `glGetGraphicsResetStatus`, if the context has it (OpenGL ES 3.2,
    /// `KHR_robustness` or `EXT_robustness`).
    #[cfg(not(target_os = "macos"))]
    pub fn reset_status(&self) -> Result<Option<u32>, Error> {
        let api = self.display.api;
        let function = match self.reset_status {
            ResetStatus::None => return Ok(None),
            ResetStatus::Core => api.reset_core.as_ref().map(|t| t.get_graphics_reset_status),
            ResetStatus::Khr => api.reset_khr.as_ref().map(|t| t.get_graphics_reset_status),
            ResetStatus::Ext => api.reset_ext.as_ref().map(|t| t.get_graphics_reset_status),
        };
        let Some(function) = function else {
            return Ok(None);
        };
        self.gl()?;
        // SAFETY: no arguments; the context's version or extensions name the
        // function (EGL 1.5 §3.10: an address alone does not mean support).
        Ok(Some(unsafe { function() }))
    }

    /// `glFlush()`.
    pub fn flush(&self) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: no arguments.
        unsafe { (gl.flush)() };
        Ok(())
    }

    /// `glFenceSync(SYNC_GPU_COMMANDS_COMPLETE, 0)`.
    pub fn fence(&self) -> Result<Fence, Error> {
        let gl = self.gl()?;
        // SAFETY: values only.
        let sync = unsafe { (gl.fence_sync)(GL_SYNC_GPU_COMMANDS_COMPLETE, 0) };
        NonNull::new(sync)
            .map(|sync| Fence::new(sync, self.id))
            .ok_or(Error::Refused("glFenceSync failed"))
    }

    /// `glClientWaitSync` with a timeout in nanoseconds (0: a poll); gives
    /// `ALREADY_SIGNALED`, `CONDITION_SATISFIED`, `TIMEOUT_EXPIRED` or
    /// `WAIT_FAILED`. With `flush`, `SYNC_FLUSH_COMMANDS_BIT`.
    pub fn client_wait(&self, fence: &Fence, flush: bool, timeout_ns: u64) -> Result<u32, Error> {
        let sync = fence.sync_in(self.id)?;
        let gl = self.gl()?;
        let flags = if flush { GL_SYNC_FLUSH_COMMANDS_BIT } else { 0 };
        // SAFETY: `sync` is a live fence of this context (the handle is
        // consumed by `delete_fence`).
        Ok(unsafe { (gl.client_wait_sync)(sync, flags, timeout_ns) })
    }

    /// `glDeleteSync`.
    pub fn delete_fence(&self, fence: Fence) -> Result<(), Error> {
        let sync = fence.into_sync_in(self.id)?;
        let gl = self.gl()?;
        // SAFETY: deletes a live fence of this context; the handle is gone.
        unsafe { (gl.delete_sync)(sync) };
        Ok(())
    }

    // ----- Fixed-function state: values only, no memory. -----

    /// `glEnable`.
    pub fn enable(&self, capability: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: one enum.
        unsafe { (gl.enable)(capability) };
        Ok(())
    }

    /// `glDisable`.
    pub fn disable(&self, capability: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: one enum.
        unsafe { (gl.disable)(capability) };
        Ok(())
    }

    /// `glBlendFunc`.
    pub fn blend_func(&self, source: u32, destination: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: two enums.
        unsafe { (gl.blend_func)(source, destination) };
        Ok(())
    }

    /// `glDepthMask`.
    pub fn depth_mask(&self, write: bool) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: one value.
        unsafe { (gl.depth_mask)(u8::from(write)) };
        Ok(())
    }

    /// `glColorMask` of red, green, blue and alpha.
    pub fn color_mask(&self, mask: [bool; 4]) -> Result<(), Error> {
        let gl = self.gl()?;
        let [r, g, b, a] = mask.map(u8::from);
        // SAFETY: values only.
        unsafe { (gl.color_mask)(r, g, b, a) };
        Ok(())
    }

    /// `glStencilMask`.
    pub fn stencil_mask(&self, mask: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: one value.
        unsafe { (gl.stencil_mask)(mask) };
        Ok(())
    }

    /// `glViewport`.
    pub fn viewport(&self, x: i32, y: i32, width: i32, height: i32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.viewport)(x, y, width, height) };
        Ok(())
    }

    /// `glScissor`.
    pub fn scissor(&self, x: i32, y: i32, width: i32, height: i32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.scissor)(x, y, width, height) };
        Ok(())
    }

    /// `glClear`.
    pub fn clear(&self, mask: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: one value.
        unsafe { (gl.clear)(mask) };
        #[cfg(target_os = "macos")]
        if mask & crate::consts::GL_COLOR_BUFFER_BIT != 0 {
            self.note_clear(gl);
        }
        Ok(())
    }

    /// `glClearColor`.
    pub fn clear_color(&self, color: [f32; 4]) -> Result<(), Error> {
        let gl = self.gl()?;
        let [r, g, b, a] = color;
        // SAFETY: values only.
        unsafe { (gl.clear_color)(r, g, b, a) };
        Ok(())
    }

    /// `glClearDepthf`.
    pub fn clear_depth(&self, depth: f32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: one value.
        unsafe { (gl.clear_depthf)(depth) };
        Ok(())
    }

    /// `glClearStencil`.
    pub fn clear_stencil(&self, value: i32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: one value.
        unsafe { (gl.clear_stencil)(value) };
        Ok(())
    }

    /// `glDepthFunc`.
    pub fn depth_func(&self, func: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: one enum.
        unsafe { (gl.depth_func)(func) };
        Ok(())
    }

    /// `glDepthRangef`.
    pub fn depth_range(&self, near: f32, far: f32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.depth_rangef)(near, far) };
        Ok(())
    }

    /// `glCullFace`.
    pub fn cull_face(&self, face: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: one enum.
        unsafe { (gl.cull_face)(face) };
        Ok(())
    }

    /// `glFrontFace`.
    pub fn front_face(&self, mode: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: one enum.
        unsafe { (gl.front_face)(mode) };
        Ok(())
    }

    /// `glBlendEquationSeparate`.
    pub fn blend_equation(&self, rgb: u32, alpha: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: two enums.
        unsafe { (gl.blend_equation_separate)(rgb, alpha) };
        Ok(())
    }

    /// `glBlendFuncSeparate` of the source and destination factors of the
    /// color and of the alpha.
    pub fn blend_func_separate(&self, factors: [u32; 4]) -> Result<(), Error> {
        let gl = self.gl()?;
        let [a, b, c, d] = factors;
        // SAFETY: four enums.
        unsafe { (gl.blend_func_separate)(a, b, c, d) };
        Ok(())
    }

    /// `glBlendColor`.
    pub fn blend_color(&self, color: [f32; 4]) -> Result<(), Error> {
        let gl = self.gl()?;
        let [r, g, b, a] = color;
        // SAFETY: values only.
        unsafe { (gl.blend_color)(r, g, b, a) };
        Ok(())
    }

    /// `glStencilFuncSeparate`.
    pub fn stencil_func(
        &self,
        face: u32,
        func: u32,
        reference: i32,
        mask: u32,
    ) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.stencil_func_separate)(face, func, reference, mask) };
        Ok(())
    }

    /// `glStencilOpSeparate`: the actions on a stencil fail, a depth fail
    /// and a pass.
    pub fn stencil_op(&self, face: u32, actions: [u32; 3]) -> Result<(), Error> {
        let gl = self.gl()?;
        let [fail, depth_fail, pass] = actions;
        // SAFETY: four enums.
        unsafe { (gl.stencil_op_separate)(face, fail, depth_fail, pass) };
        Ok(())
    }

    /// `glStencilMaskSeparate`.
    pub fn stencil_mask_separate(&self, face: u32, mask: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.stencil_mask_separate)(face, mask) };
        Ok(())
    }

    /// `glLineWidth`.
    pub fn line_width(&self, width: f32) -> Result<(), Error> {
        let gl = self.gl()?;
        #[cfg(target_os = "macos")]
        let width = mac::line_width(width);
        // SAFETY: one value.
        unsafe { (gl.line_width)(width) };
        Ok(())
    }

    /// `glPolygonOffset`.
    pub fn polygon_offset(&self, factor: f32, units: f32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.polygon_offset)(factor, units) };
        Ok(())
    }

    /// `glSampleCoverage`.
    pub fn sample_coverage(&self, value: f32, invert: bool) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.sample_coverage)(value, u8::from(invert)) };
        Ok(())
    }

    /// `glHint`.
    pub fn hint(&self, target: u32, mode: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // The core profile has no mipmap hint (ADR 0179).
        #[cfg(target_os = "macos")]
        if target == crate::mac::consts::GL_GENERATE_MIPMAP_HINT {
            return Ok(());
        }
        // SAFETY: two enums.
        unsafe { (gl.hint)(target, mode) };
        Ok(())
    }

    /// `glClearBufferfv` of `buffer` (`COLOR` or `DEPTH`): the driver reads
    /// 4 values for a color and 1 for depth; `values` has 4.
    pub fn clear_buffer_float(
        &self,
        buffer: u32,
        drawbuffer: i32,
        values: &[f32; 4],
    ) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: the driver reads at most 4 values (OpenGL ES 3.0.6
        // §4.2.3), which `values` has.
        unsafe { (gl.clear_bufferfv)(buffer, drawbuffer, values.as_ptr()) };
        #[cfg(target_os = "macos")]
        self.note_clear(gl);
        Ok(())
    }

    /// `glClearBufferiv` of `buffer` (`COLOR` or `STENCIL`), as
    /// [`GlContext::clear_buffer_float`].
    pub fn clear_buffer_int(
        &self,
        buffer: u32,
        drawbuffer: i32,
        values: &[i32; 4],
    ) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: the driver reads at most 4 values, which `values` has.
        unsafe { (gl.clear_bufferiv)(buffer, drawbuffer, values.as_ptr()) };
        Ok(())
    }

    /// `glClearBufferuiv` of `COLOR`.
    pub fn clear_buffer_uint(&self, drawbuffer: i32, values: &[u32; 4]) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: the driver reads 4 values, which `values` has.
        unsafe { (gl.clear_bufferuiv)(crate::consts::GL_COLOR, drawbuffer, values.as_ptr()) };
        Ok(())
    }

    /// `glClearBufferfi` of `DEPTH_STENCIL` (draw buffer 0).
    pub fn clear_buffer_depth_stencil(&self, depth: f32, stencil: i32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.clear_bufferfi)(crate::consts::GL_DEPTH_STENCIL, 0, depth, stencil) };
        Ok(())
    }
}

/// The number of values of `pname` in `table`.
fn lookup(table: &[(u32, usize)], pname: u32) -> Result<usize, Error> {
    table
        .iter()
        .find(|(name, _)| *name == pname)
        .map(|&(_, count)| count)
        .ok_or(Error::Refused("a query outside the table"))
}

#[cfg(not(target_os = "macos"))]
impl Drop for GlContext {
    fn drop(&mut self) {
        let egl = &self.display.api.egl;
        if CURRENT.get() == self.id {
            let null = std::ptr::null_mut();
            // SAFETY: releases this context from the thread.
            unsafe { (egl.make_current)(self.display.raw, null, null, null) };
            CURRENT.set(0);
        }
        // SAFETY: destroys the context (its objects go with it). EGL defers
        // the destruction while another thread has it current, which no
        // code here does.
        unsafe { (egl.destroy_context)(self.display.raw, self.raw) };
    }
}

#[cfg(test)]
mod tests {
    use super::{FLOAT_LIMITS, INTEGER_LIMITS, lookup};

    #[test]
    fn queries_outside_the_tables_are_refused() {
        assert_eq!(lookup(INTEGER_LIMITS, 0x0D3A).ok(), Some(2));
        assert_eq!(lookup(FLOAT_LIMITS, 0x846E).ok(), Some(2));
        // GL_COMPRESSED_TEXTURE_FORMATS writes a list of any length.
        assert!(lookup(INTEGER_LIMITS, 0x86A3).is_err());
        assert!(INTEGER_LIMITS.iter().all(|&(_, n)| n <= 2));
    }
}
