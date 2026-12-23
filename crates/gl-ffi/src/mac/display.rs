//! The "display" on macOS (ADR 0179): a CGL pixel format of one renderer
//! of the system's OpenGL framework, OpenGL 4.1 core profile, without a
//! window or a drawable. The contexts draw into framebuffer objects only,
//! as on Linux.
//!
//! The candidates: the accelerated renderer first, then Apple's software
//! renderer (`kCGLRendererGenericFloatID`). The environment variable
//! [`RENDERER_ENV`] limits them to one: the tests set it to `software`
//! (ADR 0060 section 13, ADR 0179). The first candidate on which a context
//! of OpenGL 4.1 or later can be made current wins.
//!
//! OpenGL 4.1 has no robust buffer access. The layer itself keeps every
//! read of a draw inside the buffers (`mac/bounds.rs`, `mac/draws.rs`).

use std::rc::Rc;

use crate::Error;
use crate::consts::GL_VERSION;
use crate::loader::{Api, EglHandle, api, driver_string};

/// Limits the renderers: `software` (Apple's software renderer only) or
/// `accelerated` (no fallback). Any other value, or none: the accelerated
/// renderer, then the software renderer.
pub const RENDERER_ENV: &str = "SWB_WEBGL_RENDERER";

/// `kCGLPFAOpenGLProfile` (`OpenGL/CGLTypes.h`).
const CGL_PFA_OPENGL_PROFILE: u32 = 99;
/// `kCGLOGLPVersion_GL4_Core`: OpenGL 4.1 or later, core profile.
const CGL_OGLP_VERSION_GL4_CORE: u32 = 0x4100;
/// `kCGLPFAAccelerated`.
const CGL_PFA_ACCELERATED: u32 = 73;
/// `kCGLPFARendererID`.
const CGL_PFA_RENDERER_ID: u32 = 70;
/// `kCGLRendererGenericFloatID` (`OpenGL/CGLRenderers.h`): Apple's
/// software renderer.
const CGL_RENDERER_GENERIC_FLOAT_ID: u32 = 0x0002_0400;
/// `kCGLCPCurrentRendererID`.
const CGL_CP_CURRENT_RENDERER_ID: u32 = 309;
/// `kCGLRendererIDMatchingMask`: the bits of a renderer id that name the
/// renderer.
const CGL_RENDERER_ID_MATCHING_MASK: u32 = 0x00FE_7F00;

/// Which renderer the display uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayKind {
    /// A renderer of the GPU.
    Accelerated,
    /// Apple's software renderer.
    Software,
}

/// What the display reports.
#[derive(Clone, Debug)]
pub struct DisplayInfo {
    /// The renderer.
    pub kind: DisplayKind,
    /// The renderer id of CGL (`kCGLCPCurrentRendererID`).
    pub renderer_id: u32,
    /// The candidates that were tried before this one, each with the
    /// reason why it was not taken.
    pub skipped: Vec<String>,
}

/// A CGL pixel format on which OpenGL 4.1 core profile contexts can be
/// made current without a drawable. Its contexts share it (`Rc`, so
/// neither `Send` nor `Sync`: the GL thread owns it).
pub struct Display {
    /// The pixel format (`CGLPixelFormatObj`); never null.
    pub(crate) raw: EglHandle,
    pub(crate) api: &'static Api,
    info: DisplayInfo,
}

impl std::fmt::Debug for Display {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Display")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

/// The candidates for a value of [`RENDERER_ENV`].
fn candidates(choice: Option<&str>) -> &'static [DisplayKind] {
    match choice {
        Some("software") => &[DisplayKind::Software],
        Some("accelerated") => &[DisplayKind::Accelerated],
        _ => &[DisplayKind::Accelerated, DisplayKind::Software],
    }
}

impl Display {
    /// Opens the first renderer that gives an OpenGL 4.1 core profile
    /// context (module docs). The error lists the candidates and why each
    /// failed.
    pub fn open() -> Result<Rc<Display>, Error> {
        let api = api()?;
        let choice = std::env::var(RENDERER_ENV).ok();
        let mut skipped = Vec::new();
        for &kind in candidates(choice.as_deref()) {
            match try_candidate(api, kind) {
                Ok((raw, renderer_id)) => {
                    let info = DisplayInfo {
                        kind,
                        renderer_id,
                        skipped,
                    };
                    return Ok(Rc::new(Display { raw, api, info }));
                }
                Err(reason) => skipped.push(format!("{kind:?}: {reason}")),
            }
        }
        Err(Error::NoDisplay(skipped.join("; ")))
    }

    /// What the display reports.
    pub fn info(&self) -> &DisplayInfo {
        &self.info
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        // SAFETY: the pixel format of `open`, released once; the contexts
        // made from it keep what they need (CGL counts references).
        unsafe { (self.api.cgl.release_pixel_format)(self.raw) };
    }
}

/// A CGL error as the crate's error.
pub(crate) fn cgl_error(call: &'static str, code: i32) -> Error {
    Error::Cgl { call, code }
}

/// The pixel format of `kind`, checked with a test context: the pixel
/// format and the renderer id.
fn try_candidate(api: &'static Api, kind: DisplayKind) -> Result<(EglHandle, u32), String> {
    let attributes = match kind {
        DisplayKind::Accelerated => [
            CGL_PFA_OPENGL_PROFILE,
            CGL_OGLP_VERSION_GL4_CORE,
            CGL_PFA_ACCELERATED,
            0,
            0,
        ],
        DisplayKind::Software => [
            CGL_PFA_OPENGL_PROFILE,
            CGL_OGLP_VERSION_GL4_CORE,
            CGL_PFA_RENDERER_ID,
            CGL_RENDERER_GENERIC_FLOAT_ID,
            0,
        ],
    };
    let mut format = std::ptr::null_mut();
    let mut count = 0;
    // SAFETY: the attribute list ends with 0; the call writes one pixel
    // format (or null) and one count.
    let code = unsafe {
        (api.cgl.choose_pixel_format)(attributes.as_ptr(), &raw mut format, &raw mut count)
    };
    if code != 0 || format.is_null() {
        return Err(format!("CGLChoosePixelFormat failed (error {code})"));
    }
    let checked = check_format(api, kind, format);
    if checked.is_err() {
        // SAFETY: the pixel format made above, not used after.
        unsafe { (api.cgl.release_pixel_format)(format) };
    }
    checked.map(|renderer_id| (format, renderer_id))
}

/// Makes a context of `format` current, checks its version and renderer,
/// and destroys it; the renderer id.
fn check_format(api: &'static Api, kind: DisplayKind, format: EglHandle) -> Result<u32, String> {
    let context = create_context(api, format).map_err(|e| e.to_string())?;
    // The test context replaces whatever context was current.
    crate::context::forget_current();
    // SAFETY: a context made above; no drawable is needed.
    let code = unsafe { (api.cgl.set_current_context)(context) };
    let result = if code == 0 {
        check_current_context(api, kind, context)
    } else {
        Err(format!("CGLSetCurrentContext failed (error {code})"))
    };
    // SAFETY: releases the thread's context (null is "none").
    unsafe { (api.cgl.set_current_context)(std::ptr::null_mut()) };
    // SAFETY: the context made above, not current and not used after.
    unsafe { (api.cgl.release_context)(context) };
    result
}

/// The checks on the current test context: OpenGL 4.1 or later, and the
/// renderer that was asked for.
fn check_current_context(
    api: &'static Api,
    kind: DisplayKind,
    context: EglHandle,
) -> Result<u32, String> {
    // SAFETY: a static string of the current context, or null.
    let version = driver_string(unsafe { (api.gl.get_string)(GL_VERSION) }.cast());
    if gl_version(&version) < (4, 1) {
        return Err(format!("the context is {version:?}, not OpenGL 4.1"));
    }
    let mut id = 0;
    // SAFETY: the parameter gives one integer.
    let code = unsafe { (api.cgl.get_parameter)(context, CGL_CP_CURRENT_RENDERER_ID, &raw mut id) };
    if code != 0 {
        return Err(format!("CGLGetParameter failed (error {code})"));
    }
    let id = id as u32;
    let software = id & CGL_RENDERER_ID_MATCHING_MASK == CGL_RENDERER_GENERIC_FLOAT_ID;
    if software != (kind == DisplayKind::Software) {
        return Err(format!("the renderer {id:#x} is not the {kind:?} renderer"));
    }
    Ok(id)
}

/// The major and minor version of an OpenGL version string ("4.1 Metal -
/// 90.5"); (0, 0) if it is not one.
pub(crate) fn gl_version(version: &str) -> (u32, u32) {
    let numbers = version.split(' ').next().unwrap_or("");
    let mut parts = numbers.split('.').map(|p| p.parse::<u32>().ok());
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor),
        _ => (0, 0),
    }
}

/// A context of the pixel format `format`, without a share context.
pub(crate) fn create_context(api: &Api, format: EglHandle) -> Result<EglHandle, Error> {
    let mut context = std::ptr::null_mut();
    // SAFETY: `format` is a pixel format of CGLChoosePixelFormat; no share
    // context; the call writes one context (or null).
    let code = unsafe { (api.cgl.create_context)(format, std::ptr::null_mut(), &raw mut context) };
    if code != 0 || context.is_null() {
        return Err(cgl_error("CGLCreateContext", code));
    }
    Ok(context)
}

#[cfg(test)]
mod tests {
    use super::{DisplayKind, candidates, gl_version};

    #[test]
    fn version_strings() {
        assert_eq!(gl_version("4.1 Metal - 90.5"), (4, 1));
        assert_eq!(gl_version("4.1 APPLE-23.1.1"), (4, 1));
        assert_eq!(gl_version("OpenGL ES 3.0"), (0, 0));
        assert_eq!(gl_version(""), (0, 0));
    }

    #[test]
    fn the_environment_limits_the_renderers() {
        assert_eq!(candidates(Some("software")), [DisplayKind::Software]);
        assert_eq!(candidates(Some("accelerated")), [DisplayKind::Accelerated]);
        assert_eq!(candidates(None).len(), 2);
        assert_eq!(candidates(Some("x"))[0], DisplayKind::Accelerated);
    }
}
