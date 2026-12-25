//! The context on macOS (ADR 0179): an OpenGL 4.1 core profile context of
//! CGL without a drawable, set up so that it behaves as an OpenGL ES 3.0
//! context where the two differ and the layer can hide the difference:
//!
//! - Primitive restart with the index type's maximum is on, unless
//!   `GlContext::primitive_restart` turned it off for a WebGL 1 context
//!   (OpenGL ES 3.0 has `PRIMITIVE_RESTART_FIXED_INDEX`; WebGL 2 §5.18 has
//!   it always on). The layer enables `PRIMITIVE_RESTART` and sets
//!   `glPrimitiveRestartIndex` before each indexed draw (`mac/draws.rs`).
//! - `PROGRAM_POINT_SIZE`, `TEXTURE_CUBE_MAP_SEAMLESS` and
//!   `FRAMEBUFFER_SRGB` are enabled: OpenGL ES 3.0 always behaves so.
//! - The limits that OpenGL 4.1 does not have are derived
//!   ([`GlContext::mac_integer_limit`]).
//! - The reset status comes from CGL ([`GlContext::reset_status`]).
//! - There is no robust buffer access. The layer keeps every read of a
//!   draw inside the buffers (`mac/bounds.rs`), which
//!   [`ContextInfo::robust_access`] reports.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use super::{CURRENT, ContextInfo, GlContext, NEXT_ID};
use crate::Error;
use crate::consts::{
    GL_ALIASED_POINT_SIZE_RANGE, GL_GUILTY_CONTEXT_RESET, GL_MAX_ELEMENT_INDEX,
    GL_MAX_FRAGMENT_INPUT_COMPONENTS, GL_MAX_SERVER_WAIT_TIMEOUT, GL_MAX_VARYING_COMPONENTS,
    GL_MAX_VARYING_VECTORS, GL_MAX_VERTEX_OUTPUT_COMPONENTS, GL_NO_ERROR, GL_RENDERER,
    GL_SHADING_LANGUAGE_VERSION, GL_UNKNOWN_CONTEXT_RESET, GL_VENDOR, GL_VERSION,
};
use crate::display::{Display, cgl_error, create_context};
use crate::loader::GlFunctions;
use crate::mac::bounds::Bounds;
use crate::mac::consts::{
    GL_FRAMEBUFFER_SRGB, GL_POINT_SIZE_RANGE, GL_PRIMITIVE_RESTART, GL_PROGRAM_POINT_SIZE,
    GL_TEXTURE_CUBE_MAP_SEAMLESS,
};
use crate::pixels::PixelLayout;
use crate::vertex::VertexShadow;

/// `kCGLCPGPURestartStatus` (`OpenGL/CGLTypes.h`): reads the mark of the
/// context and clears it.
const CGL_CP_GPU_RESTART_STATUS: u32 = 317;
/// `kCGLCPGPURestartStatusDenied`.
const CGL_GPU_RESTART_DENIED: i32 = 2;

/// The state that only the macOS layer keeps for a context.
#[derive(Debug, Default)]
pub(crate) struct MacState {
    /// The buffer sizes and the copies of the element arrays.
    pub(crate) bounds: RefCell<Bounds>,
    /// The value of the last `glPrimitiveRestartIndex` (0 before the
    /// first, which is the driver's initial value).
    pub(crate) restart_index: Cell<u32>,
    /// True after `GlContext::primitive_restart` turned primitive restart
    /// off (a WebGL 1 context): the maximum of the index type is a vertex,
    /// and the index check of the draws counts it.
    pub(crate) no_restart: Cell<bool>,
    /// The target of each texture that was bound (its first target, which
    /// the driver keeps), by the driver's name: a blit of the layer finds
    /// the size of an attached image with it (`mac/blits.rs`).
    pub(crate) texture_targets: RefCell<HashMap<u32, u32>>,
    /// The layer's own framebuffer for the draw after the delete of an
    /// image (`mac/deletes.rs`).
    pub(crate) elsewhere: crate::images::mac_deletes::Elsewhere,
    /// The images at the color attachment points of the framebuffers
    /// (`mac/attachments.rs`).
    pub(crate) attachments: crate::images::mac_attachments::Attachments,
}

impl GlContext {
    /// A new context on `display`, with its private vertex array object
    /// bound (`vertex.rs`) and the state of the module docs.
    pub fn new(display: &Rc<Display>) -> Result<GlContext, Error> {
        let raw = create_context(display.api, display.raw)?;
        let mut context = GlContext {
            display: Rc::clone(display),
            raw,
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            vertex: VertexShadow::default(),
            pack: PixelLayout::INITIAL,
            unpack: PixelLayout::INITIAL,
            feedback: RefCell::default(),
            mac: MacState::default(),
        };
        let gl = context.gl()?;
        context.vertex = VertexShadow::create(gl);
        for capability in [
            GL_PRIMITIVE_RESTART,
            GL_PROGRAM_POINT_SIZE,
            GL_TEXTURE_CUBE_MAP_SEAMLESS,
            GL_FRAMEBUFFER_SRGB,
        ] {
            // SAFETY: one enum of OpenGL 4.1.
            unsafe { (gl.enable)(capability) };
        }
        Ok(context)
    }

    /// Makes the context current on this thread if it is not, and gives
    /// the functions.
    pub(crate) fn gl(&self) -> Result<&'static GlFunctions, Error> {
        let api = self.display.api;
        if CURRENT.get() != self.id {
            // SAFETY: the context is valid (made in `new`, released in
            // `drop`); CGL needs no drawable.
            let code = unsafe { (api.cgl.set_current_context)(self.raw) };
            if code != 0 {
                CURRENT.set(0);
                return Err(cgl_error("CGLSetCurrentContext", code));
            }
            CURRENT.set(self.id);
        }
        Ok(&api.gl)
    }

    /// What the driver reports. `robust_access` is true: the layer bounds
    /// the reads itself (module docs). There are no extensions for a page;
    /// a reset does not lose the context, but CGL reports it
    /// ([`GlContext::reset_status`]).
    pub fn info(&self) -> Result<ContextInfo, Error> {
        Ok(ContextInfo {
            vendor: self.string(GL_VENDOR)?,
            renderer: self.string(GL_RENDERER)?,
            version: self.string(GL_VERSION)?,
            glsl: self.string(GL_SHADING_LANGUAGE_VERSION)?,
            extensions: self.extensions()?,
            robust_access: true,
            lose_context_on_reset: false,
            reset_status: true,
        })
    }

    /// Whether the system ended work of this context on the GPU since the
    /// last call (the call clears the mark). OpenGL 4.1 has no
    /// `glGetGraphicsResetStatus`; CGL has the same in its restart status.
    /// `GL_UNKNOWN_CONTEXT_RESET`: the context has the mark "caused a
    /// restart", which the system gives also to a context whose work was
    /// only in the way of a restart that another context or another program
    /// caused (measured, ADR 0179 section 11). `GL_GUILTY_CONTEXT_RESET`:
    /// the system ignores the context after too many restarts.
    pub fn reset_status(&self) -> Result<Option<u32>, Error> {
        let mut status = 0;
        // SAFETY: the context is valid (made in `new`, released in `drop`);
        // the parameter has one value. It need not be current.
        let code = unsafe {
            (self.display.api.cgl.get_parameter)(
                self.raw,
                CGL_CP_GPU_RESTART_STATUS,
                &raw mut status,
            )
        };
        if code != 0 {
            return Err(cgl_error("CGLGetParameter", code));
        }
        Ok(Some(match status {
            0 => GL_NO_ERROR,
            CGL_GPU_RESTART_DENIED => GL_GUILTY_CONTEXT_RESET,
            _ => GL_UNKNOWN_CONTEXT_RESET,
        }))
    }

    /// One integer of `glGetInteger64v`.
    fn integer(&self, pname: u32) -> Result<i64, Error> {
        let gl = self.gl()?;
        let mut value = 0i64;
        // SAFETY: a query of one integer.
        unsafe { (gl.get_integer64v)(pname, &raw mut value) };
        Ok(value)
    }

    /// The integer limits that differ from OpenGL ES 3.0; `None` for the
    /// queries that OpenGL 4.1 answers in the same way.
    pub(crate) fn mac_integer_limit(&self, pname: u32) -> Result<Option<Vec<i64>>, Error> {
        Ok(match pname {
            // Every index below the restart index of `UNSIGNED_INT`.
            GL_MAX_ELEMENT_INDEX => Some(vec![i64::from(u32::MAX) - 1]),
            // Not a query of OpenGL 4.1: what the stages can pass on.
            GL_MAX_VARYING_COMPONENTS => {
                let vectors = self.integer(GL_MAX_VARYING_VECTORS)?;
                let outputs = self.integer(GL_MAX_VERTEX_OUTPUT_COMPONENTS)?;
                let inputs = self.integer(GL_MAX_FRAGMENT_INPUT_COMPONENTS)?;
                Some(vec![vectors.saturating_mul(4).min(outputs).min(inputs)])
            }
            // Apple's drivers give 2^64 - 1 (as a signed value: -1).
            GL_MAX_SERVER_WAIT_TIMEOUT => {
                let value = self.integer(pname)?;
                Some(vec![if value < 0 { i64::MAX } else { value }])
            }
            _ => None,
        })
    }

    /// The query that answers the floating-point limit `pname` on OpenGL
    /// 4.1.
    pub(crate) fn mac_float_query(pname: u32) -> u32 {
        if pname == GL_ALIASED_POINT_SIZE_RANGE {
            GL_POINT_SIZE_RANGE
        } else {
            pname
        }
    }
}

/// The width that `glLineWidth` gets: the core profile refuses a width
/// above 1 (`INVALID_VALUE`), where OpenGL ES clamps it to the supported
/// range, which is 1 to 1 here.
pub(crate) fn line_width(width: f32) -> f32 {
    if width > 1.0 { 1.0 } else { width }
}

impl Drop for GlContext {
    fn drop(&mut self) {
        let cgl = &self.display.api.cgl;
        if CURRENT.get() == self.id {
            // SAFETY: releases this context from the thread (null is
            // "none").
            unsafe { (cgl.set_current_context)(std::ptr::null_mut()) };
            CURRENT.set(0);
        }
        // SAFETY: the context of `new`, released once and not current on
        // this thread; no other thread uses it (the type is not `Send`).
        unsafe { (cgl.release_context)(self.raw) };
    }
}

#[cfg(test)]
mod tests {
    use super::line_width;

    #[test]
    fn wide_lines_are_one_pixel() {
        assert_eq!(line_width(0.5), 0.5);
        assert_eq!(line_width(1.0), 1.0);
        assert_eq!(line_width(7.0), 1.0);
        assert_eq!(line_width(-1.0), -1.0);
        assert!(line_width(f32::NAN).is_nan());
    }
}
