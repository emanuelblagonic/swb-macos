//! The boundary to the system's EGL and OpenGL ES 3.0 driver (ADR 0060
//! section 8): with `media-ffi`, the only crates with `unsafe` code. Only
//! the GPU process (`swb --gpu-process`) uses it.
//!
//! The crate opens `libEGL.so.1` at run time (`libloading`), takes the EGL
//! functions from it with `dlsym` and the OpenGL ES functions with
//! `eglGetProcAddress` (EGL 1.5 §3.10). Nothing is linked at build time: a
//! build without the libraries works, a missing library is an error, and a
//! process that never opens a [`Display`] never loads them.
//!
//! - [`Display`]: an EGL display without a window, on which OpenGL ES 3.0
//!   contexts with robust buffer access can be made current without a
//!   surface (`display.rs`).
//! - [`GlContext`]: such a context, and safe methods for the calls of the
//!   GPU process: the voxel page's calls after the browser's validation,
//!   the present (blits, `glReadPixels`), fences, limits, shader compile
//!   and link with their logs, `glGetError`.
//! - [`SharedMemory`]: a sealed memfd of the browser, mapped (`shm.rs`).
//!
//! Rules (ADR 0047 section 4): every `unsafe` block has a `SAFETY` comment
//! and one unsafe operation; no raw pointer, handle or driver object name
//! is public (objects are typed handles, `handles.rs`). Memory safety of
//! the GL calls rests on these checks of the layer, not of the caller:
//!
//! - every slice or shared range that the driver reads or writes has at
//!   least the length that the call needs for its size, format and type,
//!   with the pack and unpack parameters that the layer sets itself
//!   (`pixels.rs`, `images.rs`);
//! - no call reads client memory through an offset: a private vertex array
//!   object is always bound, and a shadow of the array and element array
//!   bindings refuses draws that would read through a pointer
//!   (`vertex.rs`); the pixel buffer targets are never bound;
//! - reads outside a buffer's range rely on robust buffer access, which
//!   every context has (the display is not taken without it);
//! - queries that write a driver-defined number of values are refused
//!   (`context.rs`, `INTEGER_LIMITS`);
//! - every pointer into shared memory comes from a range checked against
//!   the mapping, whose size was checked against the sealed file (`shm.rs`).
//!
//! The declarations follow the Khronos API registry; a test compares them
//! with an extract of it (`declarations.rs`).
//!
//! The types that hold a context, a display, a fence or a mapping stay on
//! the thread that made them (the GL thread owns all contexts, ADR 0060
//! section 8): they are neither `Send` nor `Sync`. These tests fail to
//! compile if that changes:
//!
//! ```compile_fail
//! fn send<T: Send>() {}
//! send::<swb_gl_ffi::GlContext>();
//! ```
//! ```compile_fail
//! fn sync<T: Sync>() {}
//! sync::<swb_gl_ffi::GlContext>();
//! ```
//! ```compile_fail
//! fn send<T: Send>() {}
//! send::<swb_gl_ffi::Display>();
//! ```
//! ```compile_fail
//! fn sync<T: Sync>() {}
//! sync::<swb_gl_ffi::Display>();
//! ```
//! ```compile_fail
//! fn send<T: Send>() {}
//! send::<swb_gl_ffi::Fence>();
//! ```
//! ```compile_fail
//! fn sync<T: Sync>() {}
//! sync::<swb_gl_ffi::Fence>();
//! ```
//! ```compile_fail
//! fn send<T: Send>() {}
//! send::<swb_gl_ffi::SharedMemory>();
//! ```
//! ```compile_fail
//! fn sync<T: Sync>() {}
//! sync::<swb_gl_ffi::SharedMemory>();
//! ```
//!
//! The same calls with a type that is `Send` and `Sync` compile, so the
//! failures above come from the trait bounds, not from a wrong path:
//!
//! ```
//! fn send<T: Send>() {}
//! fn sync<T: Sync>() {}
//! send::<swb_gl_ffi::PixelLayout>();
//! sync::<swb_gl_ffi::PixelLayout>();
//! ```

mod compressed;
mod consts;
mod context;
mod data;
#[cfg(not(target_os = "macos"))]
mod display;
#[cfg(target_os = "macos")]
#[path = "mac/display.rs"]
mod display;
mod handles;
mod images;
mod loader;
#[cfg(target_os = "macos")]
mod mac;
mod pixel_buffers;
mod pixels;
mod program;
mod queries;
mod shm;
mod transform_feedback;
mod uniform_blocks;
mod vertex;

#[cfg(test)]
mod declarations;
#[cfg(test)]
mod lint_tables;

pub use compressed::compressed_block;
pub use consts::*;
pub use context::{ContextInfo, FLOAT_LIMITS, GlContext, INTEGER_LIMITS};
pub use data::{Bytes, BytesMut};
#[cfg(target_os = "macos")]
pub use display::RENDERER_ENV;
pub use display::{Display, DisplayInfo, DisplayKind};
pub use handles::{
    Buffer, Fence, Framebuffer, Program, Query, Renderbuffer, Sampler, Shader, Texture,
    TransformFeedback, UniformLocation, VertexArray,
};
#[cfg(target_os = "macos")]
pub use mac::memory::memory_footprint;
pub use pixel_buffers::Pixels;
pub use pixels::{PixelLayout, group_size, transfer_size};
pub use shm::{Access, SharedMemory, SharedRange};
#[cfg(target_os = "macos")]
pub use shm::{SharedMapping, shared_memory_file};
pub use transform_feedback::FEEDBACK_BUFFERS;
pub use vertex::{AttribValue, BufferData};

/// The errors of the crate.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// `libEGL.so.1` could not be opened, or lacks a required function.
    #[error("the EGL library could not be loaded: {0}")]
    Library(String),
    /// The library lacks a function.
    #[error("the EGL or OpenGL ES library has no function {0}")]
    MissingFunction(String),
    /// No device or platform gave an OpenGL ES 3.0 context with robust
    /// buffer access.
    #[error("no EGL display gives an OpenGL ES 3.0 context with robust buffer access: {0}")]
    NoDisplay(String),
    /// An EGL call failed with this error code.
    #[error("{call} failed: EGL error {code:#x}")]
    Egl {
        /// The EGL function.
        call: &'static str,
        /// `eglGetError()`.
        code: i32,
    },
    /// A CGL call failed with this error code (macOS).
    #[error("{call} failed: CGL error {code}")]
    Cgl {
        /// The CGL function.
        call: &'static str,
        /// The `CGLError`.
        code: i32,
    },
    /// A draw that would read past the end of a buffer; the layer did not
    /// pass it to the driver. Only where the driver has no robust buffer
    /// access (macOS, ADR 0179).
    #[error("a draw would read outside a buffer")]
    OutOfRange,
    /// A call that the safe layer refuses: it would make the driver read or
    /// write memory that the caller did not give, or it uses a value
    /// outside the subset.
    #[error("refused: {0}")]
    Refused(&'static str),
}
