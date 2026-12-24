//! The drawing buffer of a context (ADR 0060 section 4; WebGL 1 §2.2 and
//! §5.2): a framebuffer object that stands for the page's framebuffer 0.
//!
//! | Attribute | Buffer |
//! |---|---|
//! | `alpha` | color renderbuffer `RGBA8`, else `RGB8` |
//! | `depth` and `stencil` | `DEPTH_COMPONENT24`, `STENCIL_INDEX8` or `DEPTH24_STENCIL8` |
//! | `antialias` | the same with `min(4, MAX_SAMPLES)` samples, and a single-sample resolve target of the color format |
//!
//! A present copies the color buffer into a single-sample `RGBA8` present
//! target, flipped vertically, and reads it with `glReadPixels` straight
//! into the frame image (top row first). OpenGL ES 3.0.6 §4.3.3: a blit
//! from a multisampled buffer must keep the rectangle and the format, so
//! with `antialias` a resolve blit comes first and the flip is a second
//! blit. With `preserveDrawingBuffer: false` the present then clears the
//! buffers to (0, 0, 0, 0), 1 and 0. Every step saves and restores the
//! page's state that it touches ([`PageState`]): the framebuffer bindings,
//! the scissor test and rasterizer discard (both apply to blits and
//! clears), the masks and clear values, and the draw and read buffers of
//! framebuffer 0.

use swb_gl_ffi::{
    BytesMut, Framebuffer, GL_BACK, GL_COLOR, GL_COLOR_ATTACHMENT0, GL_COLOR_BUFFER_BIT,
    GL_DEPTH_ATTACHMENT, GL_DEPTH_BUFFER_BIT, GL_DEPTH_STENCIL_ATTACHMENT, GL_DEPTH24_STENCIL8,
    GL_DRAW_FRAMEBUFFER, GL_FRAMEBUFFER, GL_FRAMEBUFFER_COMPLETE, GL_FRONT, GL_NEAREST,
    GL_READ_FRAMEBUFFER, GL_RGB8, GL_RGBA, GL_RGBA8, GL_SCISSOR_TEST, GL_STENCIL_BUFFER_BIT,
    GL_UNSIGNED_BYTE, GlContext, PixelLayout, Renderbuffer,
};
use swb_gpu_ipc::{Capability, ContextAttributes, RenderbufferFormat, SizedFormat};

/// `STENCIL_INDEX8` (a renderbuffer format only).
const STENCIL_INDEX8: u32 = 0x8D48;
/// `STENCIL_ATTACHMENT`.
const STENCIL_ATTACHMENT: u32 = 0x8D20;
/// `RASTERIZER_DISCARD`.
const RASTERIZER_DISCARD: u32 = Capability::RasterizerDiscard.gl();
/// The most samples of an antialiased drawing buffer.
const SAMPLES: i32 = 4;

/// The page's state that the drawing buffer's own work touches, as the
/// commands set it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PageState {
    /// The page's draw framebuffer (`None`: framebuffer 0, the drawing
    /// buffer).
    pub(crate) draw_framebuffer: Option<u32>,
    /// The page's read framebuffer.
    pub(crate) read_framebuffer: Option<u32>,
    /// The draw buffer of framebuffer 0 (`COLOR_ATTACHMENT0` for `BACK`, or
    /// `NONE`).
    pub(crate) default_draw_buffer: u32,
    /// The read buffer of framebuffer 0.
    pub(crate) default_read_buffer: u32,
    pub(crate) scissor_test: bool,
    pub(crate) rasterizer_discard: bool,
    pub(crate) clear_color: [f32; 4],
    pub(crate) clear_depth: f32,
    pub(crate) clear_stencil: i32,
    pub(crate) color_mask: [bool; 4],
    pub(crate) depth_mask: bool,
    /// The front and back stencil write masks.
    pub(crate) stencil_mask: u32,
    pub(crate) stencil_back_mask: u32,
}

impl Default for PageState {
    /// The initial state of OpenGL ES 3.0.6 (Tables 6.13 to 6.22).
    fn default() -> PageState {
        PageState {
            draw_framebuffer: None,
            read_framebuffer: None,
            default_draw_buffer: GL_COLOR_ATTACHMENT0,
            default_read_buffer: GL_COLOR_ATTACHMENT0,
            scissor_test: false,
            rasterizer_discard: false,
            clear_color: [0.0; 4],
            clear_depth: 1.0,
            clear_stencil: 0,
            color_mask: [true; 4],
            depth_mask: true,
            stencil_mask: u32::MAX,
            stencil_back_mask: u32::MAX,
        }
    }
}

/// A failure of the drawing buffer's own calls: the context is lost.
#[derive(Debug)]
pub(crate) struct Failed(pub(crate) String);

impl From<swb_gl_ffi::Error> for Failed {
    fn from(error: swb_gl_ffi::Error) -> Failed {
        Failed(error.to_string())
    }
}

/// A framebuffer with one renderbuffer.
#[derive(Debug)]
struct Target {
    framebuffer: Framebuffer,
    color: Renderbuffer,
}

/// The drawing buffer of a context; see the module docs.
#[derive(Debug)]
pub(crate) struct DrawingBuffer {
    pub(crate) width: u32,
    pub(crate) height: u32,
    attributes: ContextAttributes,
    samples: i32,
    /// The format of the color buffer of framebuffer 0 and of the resolve
    /// target: `RGBA8` (`RGB8` without alpha) until `drawingBufferStorage`
    /// names another one.
    color: u32,
    /// The page's framebuffer 0.
    main: Target,
    /// The depth or stencil renderbuffer, its attachment and format.
    depth_stencil: Option<(Renderbuffer, u32, u32)>,
    /// The single-sample resolve target (with `antialias`).
    resolve: Option<Target>,
    /// The `RGBA8` present target.
    present: Target,
}

impl DrawingBuffer {
    /// Makes the buffers of `width` x `height` on `gl` and clears them;
    /// framebuffer 0 stays bound to both targets.
    pub(crate) fn create(
        gl: &mut GlContext,
        attributes: ContextAttributes,
        width: u32,
        height: u32,
        max_samples: i64,
    ) -> Result<DrawingBuffer, Failed> {
        let samples = if attributes.antialias {
            SAMPLES.min(max_samples.clamp(0, i64::from(SAMPLES)) as i32)
        } else {
            0
        };
        let depth_stencil = match (attributes.depth, attributes.stencil) {
            (true, true) => Some((GL_DEPTH_STENCIL_ATTACHMENT, GL_DEPTH24_STENCIL8)),
            (true, false) => Some((GL_DEPTH_ATTACHMENT, SizedFormat::DepthComponent24.gl())),
            (false, true) => Some((STENCIL_ATTACHMENT, STENCIL_INDEX8)),
            (false, false) => None,
        };
        let main = target(gl)?;
        let depth_stencil = match depth_stencil {
            Some((attachment, format)) => Some((gl.create_renderbuffer()?, attachment, format)),
            None => None,
        };
        let resolve = if samples > 0 { Some(target(gl)?) } else { None };
        let present = target(gl)?;
        let buffer = DrawingBuffer {
            width,
            height,
            attributes,
            samples,
            color: if attributes.alpha { GL_RGBA8 } else { GL_RGB8 },
            main,
            depth_stencil,
            resolve,
            present,
        };
        buffer.allocate(gl)?;
        for target in [
            Some(&buffer.main),
            buffer.resolve.as_ref(),
            Some(&buffer.present),
        ]
        .into_iter()
        .flatten()
        {
            gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&target.framebuffer))?;
            gl.framebuffer_renderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, Some(&target.color))?;
        }
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&buffer.main.framebuffer))?;
        if let Some((renderbuffer, attachment, _)) = &buffer.depth_stencil {
            gl.framebuffer_renderbuffer(GL_FRAMEBUFFER, *attachment, Some(renderbuffer))?;
        }
        for target in [
            Some(&buffer.main),
            buffer.resolve.as_ref(),
            Some(&buffer.present),
        ]
        .into_iter()
        .flatten()
        {
            gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&target.framebuffer))?;
            let status = gl.check_framebuffer_status(GL_FRAMEBUFFER)?;
            if status != GL_FRAMEBUFFER_COMPLETE {
                return Err(Failed(format!(
                    "the drawing buffer is not complete ({status:#x})"
                )));
            }
        }
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&buffer.main.framebuffer))?;
        buffer.clear(gl, &PageState::default())?;
        // A context made current without a surface starts with a viewport
        // and a scissor box of 0 x 0 (EGL 1.5 §3.7.3); WebGL's start with
        // the drawing buffer's size (WebGL 1 §2.3, §5.14.4).
        let (w, h) = (width as i32, height as i32);
        gl.viewport(0, 0, w, h)?;
        gl.scissor(0, 0, w, h)?;
        Ok(buffer)
    }

    /// Gives every renderbuffer its storage at the current size.
    fn allocate(&self, gl: &GlContext) -> Result<(), Failed> {
        let (width, height) = (self.width as i32, self.height as i32);
        let color = self.color;
        // The present target has the bytes that the page shows. Those of
        // an sRGB buffer are the encoded ones: a blit between two sRGB
        // buffers changes nothing, one into `RGBA8` would decode them in
        // OpenGL ES (3.0.6 §4.3.3). A float buffer is shown clamped.
        let srgb = RenderbufferFormat::Srgb8Alpha8.gl();
        let shown = if color == srgb { srgb } else { GL_RGBA8 };
        gl.bind_renderbuffer(Some(&self.main.color))?;
        gl.renderbuffer_storage(self.samples, color, width, height)?;
        if let Some((renderbuffer, _, format)) = &self.depth_stencil {
            gl.bind_renderbuffer(Some(renderbuffer))?;
            gl.renderbuffer_storage(self.samples, *format, width, height)?;
        }
        if let Some(resolve) = &self.resolve {
            gl.bind_renderbuffer(Some(&resolve.color))?;
            gl.renderbuffer_storage(0, color, width, height)?;
        }
        gl.bind_renderbuffer(Some(&self.present.color))?;
        gl.renderbuffer_storage(0, shown, width, height)?;
        gl.bind_renderbuffer(None)?;
        Ok(())
    }

    /// `drawingBufferStorage`: the color format `format` (one of
    /// `swb_gpu_ipc::DRAWING_FORMATS`) from the next resize on. A context
    /// without alpha keeps `RGB8` (the browser refuses the call there).
    pub(crate) fn set_format(&mut self, format: u32) {
        if self.attributes.alpha {
            self.color = format;
        }
    }

    /// A new size: new storage, cleared to the defaults (WebGL 1 §2.2);
    /// the page's state is kept.
    pub(crate) fn resize(
        &mut self,
        gl: &GlContext,
        width: u32,
        height: u32,
        state: &PageState,
        page: Option<PageBindings<'_>>,
    ) -> Result<(), Failed> {
        self.width = width;
        self.height = height;
        self.allocate(gl)?;
        self.clear(gl, state)?;
        self.rebind(gl, state, page)
    }

    /// The framebuffer that stands for the page's framebuffer 0.
    pub(crate) fn framebuffer(&self) -> &Framebuffer {
        &self.main.framebuffer
    }

    /// Clears color, depth and stencil to (0, 0, 0, 0), 1 and 0 with every
    /// mask open and no scissor or discard, then restores the page's masks,
    /// clear values, toggles and framebuffer 0's draw buffer. Leaves
    /// framebuffer 0 bound to the draw target.
    pub(crate) fn clear(&self, gl: &GlContext, state: &PageState) -> Result<(), Failed> {
        let toggles = Toggles::off(gl, state)?;
        gl.bind_framebuffer(GL_DRAW_FRAMEBUFFER, Some(&self.main.framebuffer))?;
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0])?;
        gl.color_mask([true; 4])?;
        gl.depth_mask(true)?;
        gl.stencil_mask(u32::MAX)?;
        gl.clear_color([0.0; 4])?;
        gl.clear_depth(1.0)?;
        gl.clear_stencil(0)?;
        let mut mask = GL_COLOR_BUFFER_BIT;
        if self.attributes.depth {
            mask |= GL_DEPTH_BUFFER_BIT;
        }
        if self.attributes.stencil {
            mask |= GL_STENCIL_BUFFER_BIT;
        }
        gl.clear(mask)?;
        gl.draw_buffers(&[state.default_draw_buffer])?;
        gl.color_mask(state.color_mask)?;
        gl.depth_mask(state.depth_mask)?;
        gl.stencil_mask_separate(GL_FRONT, state.stencil_mask)?;
        gl.stencil_mask_separate(GL_BACK, state.stencil_back_mask)?;
        gl.clear_color(state.clear_color)?;
        gl.clear_depth(state.clear_depth)?;
        gl.clear_stencil(state.clear_stencil)?;
        toggles.restore(gl)
    }

    /// Copies the color buffer, flipped and resolved, into `out` as RGBA
    /// rows top first (`width * height * 4` bytes): the present and the
    /// canvas reads. With `clear`, clears afterwards
    /// (`preserveDrawingBuffer: false`). Restores the page's state.
    pub(crate) fn copy_out(
        &self,
        gl: &mut GlContext,
        out: BytesMut<'_>,
        state: &PageState,
        page: Option<PageBindings<'_>>,
        clear: bool,
    ) -> Result<(), Failed> {
        let (w, h) = (self.width as i32, self.height as i32);
        let toggles = Toggles::off(gl, state)?;
        let source = self.resolved(gl)?;
        gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(source))?;
        gl.bind_framebuffer(GL_DRAW_FRAMEBUFFER, Some(&self.present.framebuffer))?;
        gl.blit_framebuffer([0, 0, w, h], [0, h, w, 0], GL_COLOR_BUFFER_BIT, GL_NEAREST)?;
        gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(&self.present.framebuffer))?;
        let layout = PixelLayout {
            alignment: 4,
            ..PixelLayout::TIGHT
        };
        gl.read_pixels(
            0,
            0,
            self.width,
            self.height,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            &layout,
            out,
        )?;
        toggles.restore(gl)?;
        if clear {
            self.clear(gl, state)?;
        }
        self.rebind(gl, state, page)
    }

    /// The single-sample framebuffer that holds the color buffer: the
    /// resolve target after a resolve blit (`antialias`), else framebuffer
    /// 0 with `COLOR_ATTACHMENT0` as its read buffer. The scissor test and
    /// rasterizer discard must be off.
    fn resolved(&self, gl: &GlContext) -> Result<&Framebuffer, Failed> {
        gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(&self.main.framebuffer))?;
        gl.read_buffer(GL_COLOR_ATTACHMENT0)?;
        let Some(resolve) = &self.resolve else {
            return Ok(&self.main.framebuffer);
        };
        let (w, h) = (self.width as i32, self.height as i32);
        gl.bind_framebuffer(GL_DRAW_FRAMEBUFFER, Some(&resolve.framebuffer))?;
        gl.blit_framebuffer([0, 0, w, h], [0, 0, w, h], GL_COLOR_BUFFER_BIT, GL_NEAREST)?;
        Ok(&resolve.framebuffer)
    }

    /// Prepares a `readPixels` of the page's framebuffer 0: with
    /// `antialias` it resolves and binds the resolve target for reading
    /// (a multisampled buffer cannot be read). Call [`DrawingBuffer::rebind`]
    /// after the read.
    pub(crate) fn prepare_read(&self, gl: &GlContext, state: &PageState) -> Result<(), Failed> {
        if self.resolve.is_none() {
            return Ok(());
        }
        let toggles = Toggles::off(gl, state)?;
        let source = self.resolved(gl)?;
        gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(source))?;
        toggles.restore(gl)
    }

    /// Restores framebuffer 0's read buffer and the page's framebuffer
    /// bindings.
    pub(crate) fn rebind(
        &self,
        gl: &GlContext,
        state: &PageState,
        page: Option<PageBindings<'_>>,
    ) -> Result<(), Failed> {
        gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(&self.main.framebuffer))?;
        gl.read_buffer(state.default_read_buffer)?;
        let page = page.unwrap_or_default();
        gl.bind_framebuffer(
            GL_READ_FRAMEBUFFER,
            Some(page.read.unwrap_or(&self.main.framebuffer)),
        )?;
        gl.bind_framebuffer(
            GL_DRAW_FRAMEBUFFER,
            Some(page.draw.unwrap_or(&self.main.framebuffer)),
        )?;
        Ok(())
    }
}

/// The page's own framebuffers that are bound (`None`: framebuffer 0).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PageBindings<'a> {
    pub(crate) draw: Option<&'a Framebuffer>,
    pub(crate) read: Option<&'a Framebuffer>,
}

/// Clears the new image of the page's renderbuffer `renderbuffer` of
/// `format` (WebGL 1 §4.1: a new renderbuffer reads as color (0, 0, 0, 0),
/// depth 1 and stencil 0; the driver leaves it undefined) through the
/// framebuffer `scratch`, with every mask open and no scissor or discard.
/// Restores the page's masks, clear values, toggles and draw framebuffer
/// (`page`: the page's bindings and the drawing buffer's framebuffer).
pub(crate) fn clear_renderbuffer(
    gl: &GlContext,
    scratch: &Framebuffer,
    renderbuffer: &Renderbuffer,
    format: RenderbufferFormat,
    state: &PageState,
    page: (PageBindings<'_>, &Framebuffer),
) -> Result<(), Failed> {
    let attachment = match (format.has_depth(), format.has_stencil()) {
        (true, true) => GL_DEPTH_STENCIL_ATTACHMENT,
        (true, false) => GL_DEPTH_ATTACHMENT,
        (false, true) => STENCIL_ATTACHMENT,
        (false, false) => GL_COLOR_ATTACHMENT0,
    };
    let toggles = Toggles::off(gl, state)?;
    gl.bind_framebuffer(GL_DRAW_FRAMEBUFFER, Some(scratch))?;
    gl.framebuffer_renderbuffer(GL_DRAW_FRAMEBUFFER, attachment, Some(renderbuffer))?;
    if gl.check_framebuffer_status(GL_DRAW_FRAMEBUFFER)? == GL_FRAMEBUFFER_COMPLETE {
        gl.color_mask([true; 4])?;
        gl.depth_mask(true)?;
        gl.stencil_mask(u32::MAX)?;
        match format.integer() {
            Some(true) => gl.clear_buffer_uint(0, &[0; 4])?,
            Some(false) => gl.clear_buffer_int(GL_COLOR, 0, &[0; 4])?,
            None if attachment == GL_COLOR_ATTACHMENT0 => {
                gl.clear_color([0.0; 4])?;
                gl.clear(GL_COLOR_BUFFER_BIT)?;
            }
            None => {
                gl.clear_depth(1.0)?;
                gl.clear_stencil(0)?;
                let mut mask = 0;
                if format.has_depth() {
                    mask |= GL_DEPTH_BUFFER_BIT;
                }
                if format.has_stencil() {
                    mask |= GL_STENCIL_BUFFER_BIT;
                }
                gl.clear(mask)?;
            }
        }
        gl.color_mask(state.color_mask)?;
        gl.depth_mask(state.depth_mask)?;
        gl.stencil_mask_separate(GL_FRONT, state.stencil_mask)?;
        gl.stencil_mask_separate(GL_BACK, state.stencil_back_mask)?;
        gl.clear_color(state.clear_color)?;
        gl.clear_depth(state.clear_depth)?;
        gl.clear_stencil(state.clear_stencil)?;
    } else {
        log::warn!("a new renderbuffer image could not be cleared (an incomplete framebuffer)");
    }
    gl.framebuffer_renderbuffer(GL_DRAW_FRAMEBUFFER, attachment, None)?;
    let (bindings, main) = page;
    gl.bind_framebuffer(GL_DRAW_FRAMEBUFFER, Some(bindings.draw.unwrap_or(main)))?;
    toggles.restore(gl)
}

/// A framebuffer with one color renderbuffer (no storage yet).
fn target(gl: &GlContext) -> Result<Target, Failed> {
    Ok(Target {
        framebuffer: gl.create_framebuffer()?,
        color: gl.create_renderbuffer()?,
    })
}

/// The scissor test and rasterizer discard, switched off for the drawing
/// buffer's own blits and clears and switched on again after them.
struct Toggles {
    scissor: bool,
    discard: bool,
}

impl Toggles {
    fn off(gl: &GlContext, state: &PageState) -> Result<Toggles, Failed> {
        if state.scissor_test {
            gl.disable(GL_SCISSOR_TEST)?;
        }
        if state.rasterizer_discard {
            gl.disable(RASTERIZER_DISCARD)?;
        }
        Ok(Toggles {
            scissor: state.scissor_test,
            discard: state.rasterizer_discard,
        })
    }

    fn restore(self, gl: &GlContext) -> Result<(), Failed> {
        if self.scissor {
            gl.enable(GL_SCISSOR_TEST)?;
        }
        if self.discard {
            gl.enable(RASTERIZER_DISCARD)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::PageState;
    use swb_gl_ffi::GL_COLOR_ATTACHMENT0;

    #[test]
    fn the_initial_page_state() {
        let state = PageState::default();
        assert_eq!(state.default_draw_buffer, GL_COLOR_ATTACHMENT0);
        assert_eq!(state.clear_depth, 1.0);
        assert_eq!(state.stencil_mask, u32::MAX);
        assert!(state.depth_mask && !state.scissor_test);
    }
}
