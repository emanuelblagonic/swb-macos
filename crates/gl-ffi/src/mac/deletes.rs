//! Two faults of Apple's accelerated renderer that a clear of another
//! framebuffer takes away or brings, on macOS (ADR 0181 section 6). The
//! software renderer is right in both.
//!
//! # Images that a framebuffer still has when they are deleted
//!
//! OpenGL keeps a deleted texture or renderbuffer while a framebuffer that
//! is not bound has it, and that framebuffer draws into it as before
//! (OpenGL ES 3.0.6 appendix D.1.2). Apple's accelerated renderer loses
//! such draws in one case (driver tests `tests/macos/deletes.rs`): the
//! framebuffer with the deleted image is the last one that the driver drew
//! into, and it is the next one too. A clear after the delete then changes
//! nothing that a read gives. A draw into another framebuffer between the
//! two draws, before or after the delete, makes the driver right; a flush
//! or a read of another framebuffer does not.
//!
//! So after each delete of a texture or a renderbuffer the layer clears a
//! framebuffer of its own, of one pixel. The state of the page is the same
//! afterwards. The cost is some 12 driver calls for each delete.
//!
//! # Clears of an sRGB framebuffer
//!
//! The driver keeps a clear until something needs the pixels. When a clear,
//! a draw or a blit into another framebuffer with a linear image, or a copy
//! into a linear texture, comes before any draw into the cleared
//! framebuffer, the kept clear of an sRGB image stores the color without the
//! encoding (0.2 gives 51, not 124; OpenGL ES 3.0.6 §4.2.3 encodes it). A
//! clear of another sRGB image in between makes the driver right. So when the
//! page leaves a framebuffer whose sRGB image it cleared (a framebuffer
//! binding or an attachment changes, or it copies into a texture), the layer
//! clears its own framebuffer, whose image is sRGB for this reason.

use std::cell::Cell;

use super::mac_levels::integer;
use super::{delete, generate};
use crate::consts::{
    GL_COLOR_ATTACHMENT0, GL_COLOR_BUFFER_BIT, GL_DRAW_FRAMEBUFFER, GL_RENDERBUFFER,
    GL_SCISSOR_TEST,
};
use crate::context::GlContext;
use crate::loader::GlFunctions;
use crate::mac::consts::{
    GL_COLOR_WRITEMASK, GL_DRAW_FRAMEBUFFER_BINDING, GL_RASTERIZER_DISCARD,
    GL_RENDERBUFFER_BINDING, GL_SRGB8_ALPHA8,
};

/// The layer's own framebuffer for the draws of the module docs.
#[derive(Debug, Default)]
pub(crate) struct Elsewhere {
    /// None before its first use.
    framebuffer: Cell<Option<u32>>,
    /// True after a clear of the page into an sRGB image, until the next
    /// clear of the layer's framebuffer.
    srgb_cleared: Cell<bool>,
}

impl GlContext {
    /// After a clear of color buffers with floating-point values.
    pub(crate) fn note_clear(&self, gl: &GlFunctions) {
        let framebuffer = integer(gl, GL_DRAW_FRAMEBUFFER_BINDING);
        let mut points = self.attachment_points(framebuffer).into_iter();
        if points.any(|point| self.srgb_encoding(point) == Some(true)) {
            self.mac.elsewhere.srgb_cleared.set(true);
        }
    }

    /// Before a framebuffer binding or an attachment changes, and before a
    /// copy into a texture: the second fault of the module docs.
    pub(super) fn leave_cleared(&self, gl: &GlFunctions) {
        if self.mac.elsewhere.srgb_cleared.get() {
            self.draw_elsewhere(gl);
        }
    }

    /// After `glDeleteTextures` or `glDeleteRenderbuffers`: a clear of the
    /// layer's own framebuffer (see the module docs). The clear needs no
    /// scissor test, no rasterizer discard and an open color mask; the
    /// page's values come back. The layer sets one color mask for all draw
    /// buffers (`GlContext::color_mask`), so the mask of buffer 0 is that
    /// of all.
    pub(super) fn draw_elsewhere(&self, gl: &GlFunctions) {
        let Some(framebuffer) = self.own_framebuffer(gl) else {
            return;
        };
        let page = integer(gl, GL_DRAW_FRAMEBUFFER_BINDING);
        let scissor = integer(gl, GL_SCISSOR_TEST) != 0;
        let discard = integer(gl, GL_RASTERIZER_DISCARD) != 0;
        let mask = color_mask(gl);
        bind_draw_framebuffer(gl, framebuffer);
        if scissor {
            set(gl, GL_SCISSOR_TEST, false);
        }
        if discard {
            set(gl, GL_RASTERIZER_DISCARD, false);
        }
        if mask != [1; 4] {
            set_color_mask(gl, [1; 4]);
        }
        // SAFETY: one bit field; the framebuffer is the layer's own.
        unsafe { (gl.clear)(GL_COLOR_BUFFER_BIT) };
        if mask != [1; 4] {
            set_color_mask(gl, mask);
        }
        if discard {
            set(gl, GL_RASTERIZER_DISCARD, true);
        }
        if scissor {
            set(gl, GL_SCISSOR_TEST, true);
        }
        bind_draw_framebuffer(gl, page);
        self.mac.elsewhere.srgb_cleared.set(false);
    }

    /// The layer's own framebuffer with an sRGB renderbuffer of one pixel; made
    /// at the first use (the bindings of the page stay). `None` if the
    /// driver gives no names.
    fn own_framebuffer(&self, gl: &GlFunctions) -> Option<u32> {
        let own = &self.mac.elsewhere.framebuffer;
        if own.get().is_some() {
            return own.get();
        }
        let framebuffer = generate(gl.gen_framebuffers).ok()?;
        let Ok(renderbuffer) = generate(gl.gen_renderbuffers) else {
            delete(gl.delete_framebuffers, framebuffer);
            return None;
        };
        let page_renderbuffer = integer(gl, GL_RENDERBUFFER_BINDING);
        let page_framebuffer = integer(gl, GL_DRAW_FRAMEBUFFER_BINDING);
        bind_renderbuffer(gl, renderbuffer);
        // SAFETY: values only; the bound renderbuffer is the new one.
        unsafe { (gl.renderbuffer_storage_multisample)(GL_RENDERBUFFER, 0, GL_SRGB8_ALPHA8, 1, 1) };
        bind_renderbuffer(gl, page_renderbuffer);
        bind_draw_framebuffer(gl, framebuffer);
        let (target, point) = (GL_DRAW_FRAMEBUFFER, GL_COLOR_ATTACHMENT0);
        // SAFETY: values only; both names are the layer's own.
        unsafe { (gl.framebuffer_renderbuffer)(target, point, GL_RENDERBUFFER, renderbuffer) };
        bind_draw_framebuffer(gl, page_framebuffer);
        own.set(Some(framebuffer));
        own.get()
    }
}

/// The color mask of draw buffer 0: four values 0 or 1.
fn color_mask(gl: &GlFunctions) -> [u8; 4] {
    let mut values = [0i32; 4];
    // SAFETY: the query gives four integers.
    unsafe { (gl.get_integerv)(GL_COLOR_WRITEMASK, values.as_mut_ptr()) };
    values.map(|value| u8::from(value != 0))
}

/// `glColorMask`.
fn set_color_mask(gl: &GlFunctions, [r, g, b, a]: [u8; 4]) {
    // SAFETY: values only.
    unsafe { (gl.color_mask)(r, g, b, a) };
}

/// `glEnable` or `glDisable` of one capability.
fn set(gl: &GlFunctions, capability: u32, on: bool) {
    if on {
        // SAFETY: one enum.
        unsafe { (gl.enable)(capability) };
    } else {
        // SAFETY: one enum.
        unsafe { (gl.disable)(capability) };
    }
}

/// `glBindFramebuffer` of the draw framebuffer.
fn bind_draw_framebuffer(gl: &GlFunctions, name: u32) {
    // SAFETY: a name that the driver gave, or the name that was bound.
    unsafe { (gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, name) };
}

/// `glBindRenderbuffer`.
fn bind_renderbuffer(gl: &GlFunctions, name: u32) {
    // SAFETY: a name that the driver gave, or the name that was bound.
    unsafe { (gl.bind_renderbuffer)(GL_RENDERBUFFER, name) };
}
