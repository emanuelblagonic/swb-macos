//! The run-time loader on macOS (ADR 0179): the system's OpenGL framework
//! through `libloading`, with the CGL functions and the OpenGL functions
//! from it by `dlsym`. The framework has no `eglGetProcAddress`: every
//! function of the OpenGL 4.1 core profile is an exported symbol.
//!
//! The OpenGL functions are the table of the shared loader
//! ([`GlFunctions`]): OpenGL 4.1 has each of them with the signature of
//! OpenGL ES 3.0, except `glInvalidateFramebuffer`, which OpenGL 4.1 does
//! not have and which is a function without effect here. [`MacGlFunctions`]
//! are functions of OpenGL 4.1 that OpenGL ES 3.0 does not have or that
//! only this platform's layer needs.
//!
//! The CGL declarations follow the framework's public headers
//! (`OpenGL/OpenGL.h`, `OpenGL/CGLTypes.h`); the declaration test compares
//! them with the extract `tests/data/macos-commands.txt`. One function of
//! the system library is here too ([`ProcessFunctions`]).

use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;

#[cfg(test)]
use super::Signature;
use super::{EglHandle, GlFunctions, ProcAddress};
use crate::Error;

// `CGLPixelFormatObj` and `CGLContextObj` are pointers to opaque structs
// (`EglHandle` is `*mut c_void`); `CGLError`, `CGLPixelFormatAttribute` and
// `CGLContextParameter` are C enums of 32 bits.
function_table!(CglFunctions {
    choose_pixel_format: c"CGLChoosePixelFormat" => fn(*const u32, *mut EglHandle, *mut i32) -> i32;
    release_pixel_format: c"CGLReleasePixelFormat" => fn(EglHandle);
    create_context: c"CGLCreateContext" => fn(EglHandle, EglHandle, *mut EglHandle) -> i32;
    release_context: c"CGLReleaseContext" => fn(EglHandle);
    set_current_context: c"CGLSetCurrentContext" => fn(EglHandle) -> i32;
    get_parameter: c"CGLGetParameter" => fn(EglHandle, u32, *mut i32) -> i32;
});

function_table!(MacGlFunctions {
    primitive_restart_index: c"glPrimitiveRestartIndex" => fn(u32);
    get_buffer_parameteri64v: c"glGetBufferParameteri64v" => fn(u32, u32, *mut i64);
    get_vertex_attrib_pointerv: c"glGetVertexAttribPointerv" => fn(u32, u32, *mut *mut c_void);
    get_active_attrib: c"glGetActiveAttrib" => fn(u32, u32, i32, *mut i32, *mut i32, *mut u32, *mut c_char);
    get_attrib_location: c"glGetAttribLocation" => fn(u32, *const c_char) -> i32;
    get_tex_parameteriv: c"glGetTexParameteriv" => fn(u32, u32, *mut i32);
    get_tex_level_parameteriv: c"glGetTexLevelParameteriv" => fn(u32, i32, u32, *mut i32);
    get_framebuffer_attachment_parameteriv: c"glGetFramebufferAttachmentParameteriv" => fn(u32, u32, u32, *mut i32);
    get_renderbuffer_parameteriv: c"glGetRenderbufferParameteriv" => fn(u32, u32, *mut i32);
    get_integeri_v: c"glGetIntegeri_v" => fn(u32, u32, *mut i32);
    get_integer64i_v: c"glGetInteger64i_v" => fn(u32, u32, *mut i64);
});

// A function of the system library (`libproc.h`), for `mac/memory.rs`.
// `rusage_info_t` is `void *`.
function_table!(ProcessFunctions {
    pid_rusage: c"proc_pid_rusage" => fn(i32, i32, *mut c_void) -> i32;
});

/// The functions of the system library, looked up once in the images that
/// the process has loaded (the system library is part of every process).
/// `None` if a function is missing.
pub(crate) fn process_functions() -> Option<&'static ProcessFunctions> {
    static FUNCTIONS: OnceLock<Option<ProcessFunctions>> = OnceLock::new();
    FUNCTIONS
        .get_or_init(|| {
            let library = libloading::os::unix::Library::this();
            let symbol = |name: &CStr| -> ProcAddress {
                // SAFETY: as in `load`: the symbol is read as a function
                // pointer without arguments, and the table's loader turns
                // it into the function's own signature before any call.
                let found =
                    unsafe { library.get::<unsafe extern "C" fn()>(name.to_bytes_with_nul()) };
                found.ok().map(|symbol| *symbol)
            };
            ProcessFunctions::load(&symbol).ok()
        })
        .as_ref()
}

/// The loaded framework and its tables.
pub(crate) struct Api {
    pub(crate) cgl: CglFunctions,
    pub(crate) gl: GlFunctions,
    pub(crate) mac: MacGlFunctions,
    /// Keeps the framework open for the life of the process.
    _library: libloading::Library,
}

/// The OpenGL framework of macOS (a system path; the file is in the
/// system's shared cache).
const OPENGL_FRAMEWORK: &str = "/System/Library/Frameworks/OpenGL.framework/OpenGL";

/// `glInvalidateFramebuffer` for OpenGL 4.1, which does not have it: the
/// call is a hint (OpenGL ES 3.0.6 §4.5: the contents become undefined), so
/// doing nothing is a correct implementation.
unsafe extern "C" fn invalidate_framebuffer(_target: u32, _count: i32, _attachments: *const u32) {}

pub(crate) fn load() -> Result<Api, Error> {
    // SAFETY: opening the system's OpenGL framework runs its initializers,
    // as any OpenGL program does; the path is the system's own.
    let library = unsafe { libloading::Library::new(OPENGL_FRAMEWORK) }
        .map_err(|e| Error::Library(e.to_string()))?;
    let symbol = |name: &CStr| -> ProcAddress {
        // SAFETY: the symbol is read as a function pointer without
        // arguments; the table's loader turns it into the function's own
        // signature before any call.
        let found = unsafe { library.get::<unsafe extern "C" fn()>(name.to_bytes_with_nul()) };
        found.ok().map(|symbol| *symbol)
    };
    let gl_symbol = |name: &CStr| -> ProcAddress {
        if name == c"glInvalidateFramebuffer" {
            let function: unsafe extern "C" fn(u32, i32, *const u32) = invalidate_framebuffer;
            // SAFETY: a function pointer as the pointer type of the lookup;
            // the table's loader turns it back into this exact signature
            // (the field `invalidate_framebuffer` of `GlFunctions`) before
            // any call.
            let address = unsafe {
                std::mem::transmute::<
                    unsafe extern "C" fn(u32, i32, *const u32),
                    unsafe extern "C" fn(),
                >(function)
            };
            return Some(address);
        }
        symbol(name)
    };
    Ok(Api {
        cgl: CglFunctions::load(&symbol)?,
        gl: GlFunctions::load(&gl_symbol)?,
        mac: MacGlFunctions::load(&symbol)?,
        _library: library,
    })
}

/// The signatures that the Khronos extract covers (the shared table), for
/// the declaration test.
#[cfg(test)]
pub(crate) fn all_signatures() -> Vec<Signature> {
    GlFunctions::signatures()
}

/// The signatures of this platform's own tables, for the declaration test
/// against `tests/data/macos-commands.txt`.
#[cfg(test)]
pub(crate) fn mac_signatures() -> Vec<Signature> {
    let mut all = CglFunctions::signatures();
    all.extend(MacGlFunctions::signatures());
    all.extend(ProcessFunctions::signatures());
    all
}
