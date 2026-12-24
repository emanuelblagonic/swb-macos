//! The run-time loader (ADR 0060 section 8): `libEGL.so.1` through
//! `libloading`, the EGL functions from it with `dlsym`, the OpenGL ES
//! functions through `eglGetProcAddress` (EGL 1.5 §3.10). The tables are
//! loaded once per process and live until its end.
//!
//! The declarations are own function pointer types with the C signatures
//! of the Khronos API registry. The macro that declares a table also gives
//! its signatures as Rust type names, which the declaration test
//! (`declarations.rs`) compares with the registry extract
//! `tests/data/khronos-commands.txt`.

use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;

use crate::Error;

/// `EGLDisplay`, `EGLConfig`, `EGLContext`, `EGLSurface`, `EGLDeviceEXT`:
/// opaque handles (`void *`).
pub(crate) type EglHandle = *mut c_void;
/// `GLsync`: an opaque pointer (`struct __GLsync *`).
pub(crate) type GlSync = *mut c_void;
/// What `eglGetProcAddress` returns (`__eglMustCastToProperFunctionPointerType`,
/// `void (*)(void)`); null for an unknown name.
pub(crate) type ProcAddress = Option<unsafe extern "C" fn()>;

/// The C name and the Rust types of one declared function, as
/// [`std::any::type_name`] spells them.
#[cfg(test)]
pub(crate) struct Signature {
    pub(crate) name: &'static str,
    pub(crate) result: &'static str,
    pub(crate) parameters: Vec<&'static str>,
}

/// The result type of a declaration: `()` without one.
#[cfg(test)]
macro_rules! result_type {
    () => {
        ()
    };
    ($ret:ty) => {
        $ret
    };
}

/// Declares a table of function pointers, its loader and its signatures.
/// Each entry is `field: c"symbol" => fn(arguments) -> result;`.
macro_rules! function_table {
    ($table:ident { $( $field:ident : $name:literal => fn($($arg:ty),*) $(-> $ret:ty)? ; )* }) => {
        #[allow(clippy::struct_field_names, reason = "the names of the specification")]
        pub(crate) struct $table {
            $( pub(crate) $field: unsafe extern "C" fn($($arg),*) $(-> $ret)?, )*
        }

        impl $table {
            /// Loads every function with `lookup`; an error names the first
            /// missing one.
            fn load(lookup: &dyn Fn(&CStr) -> ProcAddress) -> Result<$table, Error> {
                Ok($table {
                    $( $field: {
                        let name: &'static CStr = $name;
                        let Some(address) = lookup(name) else {
                            return Err(Error::MissingFunction(name.to_string_lossy().into_owned()));
                        };
                        // SAFETY: `address` is the address of the function
                        // `name` of the EGL or OpenGL ES API, whose C
                        // signature the field's type repeats (C ABI, the
                        // same argument and result types; the declaration
                        // test compares them with the Khronos registry).
                        #[allow(clippy::useless_transmute, reason = "a function without arguments needs none")]
                        let function = unsafe {
                            std::mem::transmute::<unsafe extern "C" fn(), unsafe extern "C" fn($($arg),*) $(-> $ret)?>(address)
                        };
                        function
                    }, )*
                })
            }

            /// The signatures of the table, for the declaration test.
            #[cfg(test)]
            pub(crate) fn signatures() -> Vec<Signature> {
                vec![ $( Signature {
                    name: match $name.to_str() {
                        Ok(name) => name,
                        Err(_) => unreachable!("the names are ASCII"),
                    },
                    result: std::any::type_name::<result_type!($($ret)?)>(),
                    parameters: vec![ $( std::any::type_name::<$arg>() ),* ],
                }, )* ]
            }
        }
    };
}

#[cfg(not(target_os = "macos"))]
function_table!(EglFunctions {
    get_error: c"eglGetError" => fn() -> i32;
    query_string: c"eglQueryString" => fn(EglHandle, i32) -> *const c_char;
    get_platform_display: c"eglGetPlatformDisplay" => fn(u32, *mut c_void, *const isize) -> EglHandle;
    initialize: c"eglInitialize" => fn(EglHandle, *mut i32, *mut i32) -> u32;
    bind_api: c"eglBindAPI" => fn(u32) -> u32;
    choose_config: c"eglChooseConfig" => fn(EglHandle, *const i32, *mut EglHandle, i32, *mut i32) -> u32;
    create_context: c"eglCreateContext" => fn(EglHandle, EglHandle, EglHandle, *const i32) -> EglHandle;
    destroy_context: c"eglDestroyContext" => fn(EglHandle, EglHandle) -> u32;
    make_current: c"eglMakeCurrent" => fn(EglHandle, EglHandle, EglHandle, EglHandle) -> u32;
    get_proc_address: c"eglGetProcAddress" => fn(*const c_char) -> ProcAddress;
});

// `EGL_EXT_device_enumeration`; called only when the client extensions
// name it (EGL 1.5 §3.10: an address does not mean support).
#[cfg(not(target_os = "macos"))]
function_table!(EglDeviceFunctions {
    query_devices: c"eglQueryDevicesEXT" => fn(i32, *mut EglHandle, *mut i32) -> u32;
});

function_table!(GlFunctions {
    // State and queries.
    get_error: c"glGetError" => fn() -> u32;
    get_string: c"glGetString" => fn(u32) -> *const u8;
    get_stringi: c"glGetStringi" => fn(u32, u32) -> *const u8;
    get_integerv: c"glGetIntegerv" => fn(u32, *mut i32);
    get_buffer_parameteri64v: c"glGetBufferParameteri64v" => fn(u32, u32, *mut i64);
    get_integer64v: c"glGetInteger64v" => fn(u32, *mut i64);
    get_vertex_attribiv: c"glGetVertexAttribiv" => fn(u32, u32, *mut i32);
    get_floatv: c"glGetFloatv" => fn(u32, *mut f32);
    get_shader_precision_format: c"glGetShaderPrecisionFormat" => fn(u32, u32, *mut i32, *mut i32);
    flush: c"glFlush" => fn();
    pixel_storei: c"glPixelStorei" => fn(u32, i32);
    enable: c"glEnable" => fn(u32);
    disable: c"glDisable" => fn(u32);
    blend_func: c"glBlendFunc" => fn(u32, u32);
    depth_mask: c"glDepthMask" => fn(u8);
    color_mask: c"glColorMask" => fn(u8, u8, u8, u8);
    stencil_mask: c"glStencilMask" => fn(u32);
    viewport: c"glViewport" => fn(i32, i32, i32, i32);
    scissor: c"glScissor" => fn(i32, i32, i32, i32);
    clear: c"glClear" => fn(u32);
    clear_color: c"glClearColor" => fn(f32, f32, f32, f32);
    clear_depthf: c"glClearDepthf" => fn(f32);
    clear_stencil: c"glClearStencil" => fn(i32);
    depth_func: c"glDepthFunc" => fn(u32);
    depth_rangef: c"glDepthRangef" => fn(f32, f32);
    cull_face: c"glCullFace" => fn(u32);
    front_face: c"glFrontFace" => fn(u32);
    blend_equation_separate: c"glBlendEquationSeparate" => fn(u32, u32);
    blend_func_separate: c"glBlendFuncSeparate" => fn(u32, u32, u32, u32);
    blend_color: c"glBlendColor" => fn(f32, f32, f32, f32);
    stencil_func_separate: c"glStencilFuncSeparate" => fn(u32, u32, i32, u32);
    stencil_op_separate: c"glStencilOpSeparate" => fn(u32, u32, u32, u32);
    stencil_mask_separate: c"glStencilMaskSeparate" => fn(u32, u32);
    line_width: c"glLineWidth" => fn(f32);
    polygon_offset: c"glPolygonOffset" => fn(f32, f32);
    sample_coverage: c"glSampleCoverage" => fn(f32, u8);
    hint: c"glHint" => fn(u32, u32);
    clear_bufferfv: c"glClearBufferfv" => fn(u32, i32, *const f32);
    clear_bufferiv: c"glClearBufferiv" => fn(u32, i32, *const i32);
    clear_bufferuiv: c"glClearBufferuiv" => fn(u32, i32, *const u32);
    clear_bufferfi: c"glClearBufferfi" => fn(u32, i32, f32, i32);
    // Buffers, vertex arrays and draws.
    gen_buffers: c"glGenBuffers" => fn(i32, *mut u32);
    delete_buffers: c"glDeleteBuffers" => fn(i32, *const u32);
    bind_buffer: c"glBindBuffer" => fn(u32, u32);
    buffer_data: c"glBufferData" => fn(u32, isize, *const c_void, u32);
    buffer_sub_data: c"glBufferSubData" => fn(u32, isize, isize, *const c_void);
    gen_vertex_arrays: c"glGenVertexArrays" => fn(i32, *mut u32);
    bind_vertex_array: c"glBindVertexArray" => fn(u32);
    delete_vertex_arrays: c"glDeleteVertexArrays" => fn(i32, *const u32);
    copy_buffer_sub_data: c"glCopyBufferSubData" => fn(u32, u32, isize, isize, isize);
    map_buffer_range: c"glMapBufferRange" => fn(u32, isize, isize, u32) -> *mut c_void;
    unmap_buffer: c"glUnmapBuffer" => fn(u32) -> u8;
    vertex_attrib4fv: c"glVertexAttrib4fv" => fn(u32, *const f32);
    vertex_attrib_i4iv: c"glVertexAttribI4iv" => fn(u32, *const i32);
    vertex_attrib_i4uiv: c"glVertexAttribI4uiv" => fn(u32, *const u32);
    vertex_attrib_i_pointer: c"glVertexAttribIPointer" => fn(u32, i32, u32, i32, *const c_void);
    vertex_attrib_divisor: c"glVertexAttribDivisor" => fn(u32, u32);
    draw_arrays_instanced: c"glDrawArraysInstanced" => fn(u32, i32, i32, i32);
    draw_elements_instanced: c"glDrawElementsInstanced" => fn(u32, i32, u32, *const c_void, i32);
    enable_vertex_attrib_array: c"glEnableVertexAttribArray" => fn(u32);
    disable_vertex_attrib_array: c"glDisableVertexAttribArray" => fn(u32);
    vertex_attrib_pointer: c"glVertexAttribPointer" => fn(u32, i32, u32, u8, i32, *const c_void);
    draw_arrays: c"glDrawArrays" => fn(u32, i32, i32);
    draw_elements: c"glDrawElements" => fn(u32, i32, u32, *const c_void);
    // Textures.
    gen_textures: c"glGenTextures" => fn(i32, *mut u32);
    delete_textures: c"glDeleteTextures" => fn(i32, *const u32);
    bind_texture: c"glBindTexture" => fn(u32, u32);
    active_texture: c"glActiveTexture" => fn(u32);
    tex_parameteri: c"glTexParameteri" => fn(u32, u32, i32);
    tex_parameterf: c"glTexParameterf" => fn(u32, u32, f32);
    tex_storage_2d: c"glTexStorage2D" => fn(u32, i32, u32, i32, i32);
    tex_storage_3d: c"glTexStorage3D" => fn(u32, i32, u32, i32, i32, i32);
    tex_sub_image_3d: c"glTexSubImage3D" => fn(u32, i32, i32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    generate_mipmap: c"glGenerateMipmap" => fn(u32);
    tex_image_2d: c"glTexImage2D" => fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    tex_image_3d: c"glTexImage3D" => fn(u32, i32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    tex_sub_image_2d: c"glTexSubImage2D" => fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    copy_tex_sub_image_2d: c"glCopyTexSubImage2D" => fn(u32, i32, i32, i32, i32, i32, i32, i32);
    copy_tex_sub_image_3d: c"glCopyTexSubImage3D" => fn(u32, i32, i32, i32, i32, i32, i32, i32, i32);
    // Compressed images (`compressed.rs`).
    compressed_tex_image_2d: c"glCompressedTexImage2D" => fn(u32, i32, u32, i32, i32, i32, i32, *const c_void);
    compressed_tex_image_3d: c"glCompressedTexImage3D" => fn(u32, i32, u32, i32, i32, i32, i32, i32, *const c_void);
    compressed_tex_sub_image_2d: c"glCompressedTexSubImage2D" => fn(u32, i32, i32, i32, i32, i32, u32, i32, *const c_void);
    compressed_tex_sub_image_3d: c"glCompressedTexSubImage3D" => fn(u32, i32, i32, i32, i32, i32, i32, i32, u32, i32, *const c_void);
    // Samplers.
    gen_samplers: c"glGenSamplers" => fn(i32, *mut u32);
    delete_samplers: c"glDeleteSamplers" => fn(i32, *const u32);
    bind_sampler: c"glBindSampler" => fn(u32, u32);
    sampler_parameteri: c"glSamplerParameteri" => fn(u32, u32, i32);
    sampler_parameterf: c"glSamplerParameterf" => fn(u32, u32, f32);
    // Framebuffers, renderbuffers and pixel reads.
    gen_framebuffers: c"glGenFramebuffers" => fn(i32, *mut u32);
    delete_framebuffers: c"glDeleteFramebuffers" => fn(i32, *const u32);
    bind_framebuffer: c"glBindFramebuffer" => fn(u32, u32);
    framebuffer_texture_2d: c"glFramebufferTexture2D" => fn(u32, u32, u32, u32, i32);
    framebuffer_renderbuffer: c"glFramebufferRenderbuffer" => fn(u32, u32, u32, u32);
    check_framebuffer_status: c"glCheckFramebufferStatus" => fn(u32) -> u32;
    draw_buffers: c"glDrawBuffers" => fn(i32, *const u32);
    read_buffer: c"glReadBuffer" => fn(u32);
    blit_framebuffer: c"glBlitFramebuffer" => fn(i32, i32, i32, i32, i32, i32, i32, i32, u32, u32);
    gen_renderbuffers: c"glGenRenderbuffers" => fn(i32, *mut u32);
    delete_renderbuffers: c"glDeleteRenderbuffers" => fn(i32, *const u32);
    bind_renderbuffer: c"glBindRenderbuffer" => fn(u32, u32);
    renderbuffer_storage_multisample: c"glRenderbufferStorageMultisample" => fn(u32, i32, u32, i32, i32);
    framebuffer_texture_layer: c"glFramebufferTextureLayer" => fn(u32, u32, u32, i32, i32);
    get_internalformativ: c"glGetInternalformativ" => fn(u32, u32, u32, i32, *mut i32);
    // Queries.
    gen_transform_feedbacks: c"glGenTransformFeedbacks" => fn(i32, *mut u32);
    delete_transform_feedbacks: c"glDeleteTransformFeedbacks" => fn(i32, *const u32);
    bind_transform_feedback: c"glBindTransformFeedback" => fn(u32, u32);
    begin_transform_feedback: c"glBeginTransformFeedback" => fn(u32);
    end_transform_feedback: c"glEndTransformFeedback" => fn();
    pause_transform_feedback: c"glPauseTransformFeedback" => fn();
    resume_transform_feedback: c"glResumeTransformFeedback" => fn();
    transform_feedback_varyings: c"glTransformFeedbackVaryings" => fn(u32, i32, *const *const c_char, u32);
    get_transform_feedback_varying: c"glGetTransformFeedbackVarying" => fn(u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut c_char);
    gen_queries: c"glGenQueries" => fn(i32, *mut u32);
    delete_queries: c"glDeleteQueries" => fn(i32, *const u32);
    begin_query: c"glBeginQuery" => fn(u32, u32);
    end_query: c"glEndQuery" => fn(u32);
    get_query_objectuiv: c"glGetQueryObjectuiv" => fn(u32, u32, *mut u32);
    read_pixels: c"glReadPixels" => fn(i32, i32, i32, i32, u32, u32, *mut c_void);
    // Shaders, programs and uniforms.
    create_shader: c"glCreateShader" => fn(u32) -> u32;
    delete_shader: c"glDeleteShader" => fn(u32);
    shader_source: c"glShaderSource" => fn(u32, i32, *const *const c_char, *const i32);
    compile_shader: c"glCompileShader" => fn(u32);
    get_shaderiv: c"glGetShaderiv" => fn(u32, u32, *mut i32);
    get_shader_info_log: c"glGetShaderInfoLog" => fn(u32, i32, *mut i32, *mut c_char);
    create_program: c"glCreateProgram" => fn() -> u32;
    delete_program: c"glDeleteProgram" => fn(u32);
    attach_shader: c"glAttachShader" => fn(u32, u32);
    detach_shader: c"glDetachShader" => fn(u32, u32);
    link_program: c"glLinkProgram" => fn(u32);
    get_programiv: c"glGetProgramiv" => fn(u32, u32, *mut i32);
    get_program_info_log: c"glGetProgramInfoLog" => fn(u32, i32, *mut i32, *mut c_char);
    use_program: c"glUseProgram" => fn(u32);
    get_uniform_location: c"glGetUniformLocation" => fn(u32, *const c_char) -> i32;
    uniform1fv: c"glUniform1fv" => fn(i32, i32, *const f32);
    uniform2fv: c"glUniform2fv" => fn(i32, i32, *const f32);
    uniform3fv: c"glUniform3fv" => fn(i32, i32, *const f32);
    uniform4fv: c"glUniform4fv" => fn(i32, i32, *const f32);
    uniform1iv: c"glUniform1iv" => fn(i32, i32, *const i32);
    uniform2iv: c"glUniform2iv" => fn(i32, i32, *const i32);
    uniform3iv: c"glUniform3iv" => fn(i32, i32, *const i32);
    uniform4iv: c"glUniform4iv" => fn(i32, i32, *const i32);
    uniform1uiv: c"glUniform1uiv" => fn(i32, i32, *const u32);
    uniform2uiv: c"glUniform2uiv" => fn(i32, i32, *const u32);
    uniform3uiv: c"glUniform3uiv" => fn(i32, i32, *const u32);
    uniform4uiv: c"glUniform4uiv" => fn(i32, i32, *const u32);
    uniform_matrix2fv: c"glUniformMatrix2fv" => fn(i32, i32, u8, *const f32);
    uniform_matrix3fv: c"glUniformMatrix3fv" => fn(i32, i32, u8, *const f32);
    uniform_matrix4fv: c"glUniformMatrix4fv" => fn(i32, i32, u8, *const f32);
    uniform_matrix2x3fv: c"glUniformMatrix2x3fv" => fn(i32, i32, u8, *const f32);
    uniform_matrix3x2fv: c"glUniformMatrix3x2fv" => fn(i32, i32, u8, *const f32);
    uniform_matrix2x4fv: c"glUniformMatrix2x4fv" => fn(i32, i32, u8, *const f32);
    uniform_matrix4x2fv: c"glUniformMatrix4x2fv" => fn(i32, i32, u8, *const f32);
    uniform_matrix3x4fv: c"glUniformMatrix3x4fv" => fn(i32, i32, u8, *const f32);
    uniform_matrix4x3fv: c"glUniformMatrix4x3fv" => fn(i32, i32, u8, *const f32);
    // Uniform buffers and uniform blocks (`uniform_blocks.rs`). The two
    // indexed binds are those of transform feedback too.
    bind_buffer_base: c"glBindBufferBase" => fn(u32, u32, u32);
    bind_buffer_range: c"glBindBufferRange" => fn(u32, u32, u32, isize, isize);
    get_uniform_block_index: c"glGetUniformBlockIndex" => fn(u32, *const c_char) -> u32;
    uniform_block_binding: c"glUniformBlockBinding" => fn(u32, u32, u32);
    get_active_uniform_blockiv: c"glGetActiveUniformBlockiv" => fn(u32, u32, u32, *mut i32);
    // Fences.
    fence_sync: c"glFenceSync" => fn(u32, u32) -> GlSync;
    client_wait_sync: c"glClientWaitSync" => fn(GlSync, u32, u64) -> u32;
    delete_sync: c"glDeleteSync" => fn(GlSync);
});

// `glGetGraphicsResetStatus` of OpenGL ES 3.2, `KHR_robustness` and
// `EXT_robustness` (the same signature). A context uses the one that its
// version or extensions name (`context.rs`).
#[cfg(not(target_os = "macos"))]
function_table!(ResetStatusCore {
    get_graphics_reset_status: c"glGetGraphicsResetStatus" => fn() -> u32;
});
#[cfg(not(target_os = "macos"))]
function_table!(ResetStatusKhr {
    get_graphics_reset_status: c"glGetGraphicsResetStatusKHR" => fn() -> u32;
});
#[cfg(not(target_os = "macos"))]
function_table!(ResetStatusExt {
    get_graphics_reset_status: c"glGetGraphicsResetStatusEXT" => fn() -> u32;
});

// macOS: CGL and the OpenGL framework instead of EGL (ADR 0179).
#[cfg(target_os = "macos")]
#[path = "mac/loader.rs"]
mod mac;
#[cfg(all(target_os = "macos", test))]
pub(crate) use mac::all_signatures;
#[cfg(all(target_os = "macos", test))]
pub(crate) use mac::mac_signatures;
#[cfg(target_os = "macos")]
pub(crate) use mac::{Api, load, process_functions};

/// The loaded library and its tables.
#[cfg(not(target_os = "macos"))]
pub(crate) struct Api {
    pub(crate) egl: EglFunctions,
    /// `None` when the library has no `eglQueryDevicesEXT`.
    pub(crate) devices: Option<EglDeviceFunctions>,
    pub(crate) gl: GlFunctions,
    pub(crate) reset_core: Option<ResetStatusCore>,
    pub(crate) reset_khr: Option<ResetStatusKhr>,
    pub(crate) reset_ext: Option<ResetStatusExt>,
    /// Keeps the library open for the life of the process.
    _library: libloading::Library,
}

/// The process's API, loaded at the first call. A failed load is kept: the
/// next call gives the same error.
pub(crate) fn api() -> Result<&'static Api, Error> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(|| load().map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| Error::Library(e.clone()))
}

/// The library name of EGL under glvnd and Mesa (the Linux OpenGL ABI:
/// `libEGL.so.1`).
#[cfg(not(target_os = "macos"))]
const EGL_LIBRARY: &str = "libEGL.so.1";

#[cfg(not(target_os = "macos"))]
fn load() -> Result<Api, Error> {
    // SAFETY: opening the system's EGL library runs its initializers, as
    // any EGL program does; the name is the ABI's library name.
    let library = unsafe { libloading::Library::new(EGL_LIBRARY) }
        .map_err(|e| Error::Library(e.to_string()))?;
    let symbol = |name: &CStr| -> ProcAddress {
        // SAFETY: the symbol is read as a function pointer without
        // arguments; the table's loader turns it into the function's own
        // signature before any call.
        let found = unsafe { library.get::<unsafe extern "C" fn()>(name.to_bytes_with_nul()) };
        found.ok().map(|symbol| *symbol)
    };
    let egl = EglFunctions::load(&symbol)?;
    let get_proc_address = egl.get_proc_address;
    let proc_address = |name: &CStr| -> ProcAddress {
        // SAFETY: `name` is NUL-terminated and outlives the call; the
        // function only reads it (EGL 1.5 §3.10).
        unsafe { get_proc_address(name.as_ptr()) }
    };
    let devices = EglDeviceFunctions::load(&proc_address).ok();
    let gl = GlFunctions::load(&proc_address)?;
    Ok(Api {
        egl,
        devices,
        gl,
        reset_core: ResetStatusCore::load(&proc_address).ok(),
        reset_khr: ResetStatusKhr::load(&proc_address).ok(),
        reset_ext: ResetStatusExt::load(&proc_address).ok(),
        _library: library,
    })
}

/// A NUL-terminated string from the driver, copied; empty for null.
pub(crate) fn driver_string(pointer: *const c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }
    // SAFETY: the driver returns NUL-terminated strings (EGL 1.5 §3.3,
    // OpenGL ES 3.0.6 §6.1.6) that live as long as the display or the
    // context; this copies the string at once.
    let text = unsafe { CStr::from_ptr(pointer) };
    text.to_string_lossy().into_owned()
}

/// Every declared signature, for the declaration test.
#[cfg(test)]
#[cfg(not(target_os = "macos"))]
pub(crate) fn all_signatures() -> Vec<Signature> {
    let mut all = EglFunctions::signatures();
    all.extend(EglDeviceFunctions::signatures());
    all.extend(GlFunctions::signatures());
    all.extend(ResetStatusCore::signatures());
    all.extend(ResetStatusKhr::signatures());
    all.extend(ResetStatusExt::signatures());
    all
}
