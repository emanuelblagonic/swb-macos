//! Textures, framebuffers, renderbuffers and pixel transfers (ADR 0060
//! section 8).
//!
//! A pixel transfer reads or writes client memory whose size follows from
//! its size, format and type and from the pack or unpack parameters
//! (`pixels.rs`). The layer sets those parameters itself before each
//! transfer, to values that it checked, and gives the driver a pointer
//! only when the memory has at least the bytes that the transfer needs.
//! Outside a function of the layer the driver has no buffer bound to a
//! pixel buffer target (`pixel_buffers.rs`), so the pointer of a transfer
//! from or to client memory is always an address of that memory, never an
//! offset. A transfer from the pixel unpack buffer ([`Pixels::Buffer`])
//! binds the buffer for the one driver call, after the check that the
//! transfer ends inside the buffer; on macOS the layer copies the bytes
//! out of the buffer and the driver reads them from memory
//! (`pixel_buffers.rs`).

use crate::Error;
use crate::consts::{
    GL_NUM_SAMPLE_COUNTS, GL_PACK_ALIGNMENT, GL_PACK_ROW_LENGTH, GL_PACK_SKIP_PIXELS,
    GL_PACK_SKIP_ROWS, GL_RENDERBUFFER, GL_SAMPLES, GL_TEXTURE0, GL_UNPACK_ALIGNMENT,
    GL_UNPACK_IMAGE_HEIGHT, GL_UNPACK_ROW_LENGTH, GL_UNPACK_SKIP_IMAGES, GL_UNPACK_SKIP_PIXELS,
    GL_UNPACK_SKIP_ROWS,
};
use crate::context::GlContext;
use crate::data::{Bytes, BytesMut};
use crate::handles::{Framebuffer, Renderbuffer, Sampler, Texture};
use crate::loader::GlFunctions;
use crate::pixel_buffers::{Part, Pixels, end_unpack};
use crate::pixels::{PixelLayout, transfer_size};

// macOS: the formats that the core profile lacks (ADR 0179).
#[cfg(target_os = "macos")]
#[path = "mac/formats.rs"]
mod mac;

// macOS: the mipmap levels that the driver handles wrongly (ADR 0181
// section 6).
#[cfg(target_os = "macos")]
#[path = "mac/levels.rs"]
mod mac_levels;

// macOS: the blits that the driver does not do as OpenGL ES (ADR 0181
// section 6).
#[cfg(target_os = "macos")]
#[path = "mac/blits.rs"]
mod mac_blits;
#[cfg(target_os = "macos")]
#[path = "mac/deletes.rs"]
pub(crate) mod mac_deletes;
// macOS: the images that the framebuffers have (ADR 0181 section 6).
#[cfg(target_os = "macos")]
#[path = "mac/attachments.rs"]
pub(crate) mod mac_attachments;

/// macOS: gives the texture of the image target `target` the identity
/// swizzle, for a new image whose format the core profile has (a
/// compressed one, `compressed.rs`): the swizzle of an earlier `LUMINANCE`
/// or `ALPHA` image of the texture goes.
#[cfg(target_os = "macos")]
pub(crate) fn identity_swizzle(gl: &GlFunctions, target: u32) {
    mac::set_swizzle(gl, target, crate::consts::GL_RGBA8);
}

/// The most sample counts of a format that
/// [`GlContext::internalformat_samples`] reads.
pub(crate) const MAX_SAMPLE_COUNTS: i32 = 16;

/// A size of a pixel transfer as the `GLsizei` of the call; refused above
/// `i32::MAX`.
pub(crate) fn sizei(value: u32) -> Result<i32, Error> {
    i32::try_from(value).map_err(|_| Error::Refused("size"))
}

/// Gives `gl.pixel_storei(pname, value)` for each parameter whose value
/// differs from `current`, and stores the new values in `current`. The
/// values were checked (`PixelLayout::check`), so the driver takes them.
pub(crate) fn apply_layout(
    gl: &GlFunctions,
    current: &mut PixelLayout,
    wanted: &PixelLayout,
    pnames: &[(u32, LayoutField)],
) {
    for (pname, field) in pnames {
        let value = field(wanted);
        if field(current) != value {
            // SAFETY: a pixel storage parameter of Table 3.1 or 4.4 and a
            // value in its range (checked); no memory.
            unsafe { (gl.pixel_storei)(*pname, value as i32) };
        }
    }
    *current = *wanted;
}

/// A pixel storage parameter: its name and its field of the layout.
pub(crate) type LayoutField = fn(&PixelLayout) -> u32;

const UNPACK: &[(u32, LayoutField)] = &[
    (GL_UNPACK_ALIGNMENT, |l| l.alignment),
    (GL_UNPACK_ROW_LENGTH, |l| l.row_length),
    (GL_UNPACK_IMAGE_HEIGHT, |l| l.image_height),
    (GL_UNPACK_SKIP_PIXELS, |l| l.skip_pixels),
    (GL_UNPACK_SKIP_ROWS, |l| l.skip_rows),
    (GL_UNPACK_SKIP_IMAGES, |l| l.skip_images),
];

pub(crate) const PACK: &[(u32, LayoutField)] = &[
    (GL_PACK_ALIGNMENT, |l| l.alignment),
    (GL_PACK_ROW_LENGTH, |l| l.row_length),
    (GL_PACK_SKIP_PIXELS, |l| l.skip_pixels),
    (GL_PACK_SKIP_ROWS, |l| l.skip_rows),
];

/// The pointer of an upload's data, checked against the bytes that the
/// transfer reads: null for `None`, else the data's address when it has
/// at least `transfer_size` bytes.
pub(crate) fn unpack_source(
    format: u32,
    kind: u32,
    size: [u32; 3],
    layout: &PixelLayout,
    pixels: Option<Bytes<'_>>,
) -> Result<*const std::ffi::c_void, Error> {
    let needed = transfer_size(format, kind, size, layout)?;
    let Some(pixels) = pixels else {
        return Ok(std::ptr::null());
    };
    if (pixels.len() as u64) < needed {
        return Err(Error::Refused("fewer pixel bytes than the transfer needs"));
    }
    Ok(pixels.pointer())
}

/// `glBlitFramebuffer`.
pub(crate) fn driver_blit(
    gl: &GlFunctions,
    source: [i32; 4],
    destination: [i32; 4],
    mask: u32,
    filter: u32,
) {
    let [sx0, sy0, sx1, sy1] = source;
    let [dx0, dy0, dx1, dy1] = destination;
    // SAFETY: values only.
    unsafe { (gl.blit_framebuffer)(sx0, sy0, sx1, sy1, dx0, dy0, dx1, dy1, mask, filter) };
}

/// One `glGen*` name; refused for 0 (the driver failed).
pub(crate) fn generate(gl_gen: unsafe extern "C" fn(i32, *mut u32)) -> Result<u32, Error> {
    let mut name = 0;
    // SAFETY: room for one name.
    unsafe { gl_gen(1, &raw mut name) };
    if name == 0 {
        return Err(Error::Refused("the driver gave no name"));
    }
    Ok(name)
}

/// One `glDelete*` name.
pub(crate) fn delete(gl_delete: unsafe extern "C" fn(i32, *const u32), name: u32) {
    // SAFETY: one name.
    unsafe { gl_delete(1, &raw const name) };
}

impl GlContext {
    // ----- Textures -----

    /// `glGenTextures` of one name.
    pub fn create_texture(&self) -> Result<Texture, Error> {
        let gl = self.gl()?;
        Ok(Texture::new(generate(gl.gen_textures)?, self.id))
    }

    /// `glDeleteTextures` of one texture.
    pub fn delete_texture(&self, texture: Texture) -> Result<(), Error> {
        let name = texture.into_name_in(self.id)?;
        let gl = self.gl()?;
        #[cfg(target_os = "macos")]
        {
            self.note_deleted(gl, mac_attachments::Object::Texture(name));
            self.mac.texture_targets.borrow_mut().remove(&name);
        }
        delete(gl.delete_textures, name);
        #[cfg(target_os = "macos")]
        self.draw_elsewhere(gl);
        Ok(())
    }

    /// `glActiveTexture(TEXTURE0 + unit)`.
    pub fn active_texture(&self, unit: u32) -> Result<(), Error> {
        let unit = GL_TEXTURE0
            .checked_add(unit)
            .ok_or(Error::Refused("texture unit"))?;
        let gl = self.gl()?;
        // SAFETY: one enum.
        unsafe { (gl.active_texture)(unit) };
        Ok(())
    }

    /// `glBindTexture`.
    pub fn bind_texture(&self, target: u32, texture: Option<&Texture>) -> Result<(), Error> {
        let name = texture.map_or(Ok(0), |t| t.name_in(self.id))?;
        let gl = self.gl()?;
        // SAFETY: a target and a name.
        unsafe { (gl.bind_texture)(target, name) };
        // macOS: the first target of a texture is its target for good (the
        // driver refuses another one).
        #[cfg(target_os = "macos")]
        if name != 0 {
            let mut targets = self.mac.texture_targets.borrow_mut();
            targets.entry(name).or_insert(target);
        }
        Ok(())
    }

    /// `glTexParameteri`.
    pub fn tex_parameteri(&self, target: u32, pname: u32, value: i32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only (the integer form takes one value for every
        // parameter).
        unsafe { (gl.tex_parameteri)(target, pname, value) };
        Ok(())
    }

    /// `glTexParameterf`.
    pub fn tex_parameterf(&self, target: u32, pname: u32, value: f32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only (the float form takes one value for every
        // parameter).
        unsafe { (gl.tex_parameterf)(target, pname, value) };
        Ok(())
    }

    /// `glTexStorage2D`.
    pub fn tex_storage_2d(
        &self,
        target: u32,
        levels: i32,
        format: u32,
        width: i32,
        height: i32,
    ) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.tex_storage_2d)(target, levels, format, width, height) };
        #[cfg(target_os = "macos")]
        self.storage_swizzle(gl, target);
        Ok(())
    }

    /// `glTexStorage3D`.
    pub fn tex_storage_3d(
        &self,
        target: u32,
        levels: i32,
        format: u32,
        size: [i32; 3],
    ) -> Result<(), Error> {
        let gl = self.gl()?;
        let [width, height, depth] = size;
        // SAFETY: values only.
        unsafe { (gl.tex_storage_3d)(target, levels, format, width, height, depth) };
        #[cfg(target_os = "macos")]
        self.storage_swizzle(gl, target);
        Ok(())
    }

    /// `glTexSubImage3D` from `pixels`, which must hold at least the bytes
    /// that `size`, `format`, `kind` and `layout` need (`pixels.rs`).
    #[allow(
        clippy::too_many_arguments,
        reason = "the arguments of glTexSubImage3D"
    )]
    pub fn tex_sub_image_3d(
        &mut self,
        target: u32,
        level: i32,
        offset: [i32; 3],
        size: [u32; 3],
        format: u32,
        kind: u32,
        layout: &PixelLayout,
        pixels: Bytes<'_>,
    ) -> Result<(), Error> {
        let pixels = Pixels::Bytes(Some(pixels));
        self.tex_sub_image_3d_from(target, level, offset, size, format, kind, layout, pixels)
    }

    /// [`GlContext::tex_sub_image_3d`] with the pixels of client memory or
    /// of the pixel unpack buffer.
    #[allow(
        clippy::too_many_arguments,
        reason = "the arguments of glTexSubImage3D"
    )]
    pub fn tex_sub_image_3d_from(
        &mut self,
        target: u32,
        level: i32,
        offset: [i32; 3],
        size: [u32; 3],
        format: u32,
        kind: u32,
        layout: &PixelLayout,
        pixels: Pixels<'_>,
    ) -> Result<(), Error> {
        if matches!(pixels, Pixels::Bytes(None)) {
            return Err(Error::Refused("a region without pixels"));
        }
        let [width, height, depth] = [sizei(size[0])?, sizei(size[1])?, sizei(size[2])?];
        #[cfg(target_os = "macos")]
        if let Some(copy) = self.unpack_copy(format, kind, size, layout, pixels)? {
            // macOS: the driver reads the bytes of the buffer from memory
            // (`pixel_buffers.rs`).
            let pixels = Pixels::Bytes(Some(Bytes::Slice(&copy)));
            return self
                .tex_sub_image_3d_from(target, level, offset, size, format, kind, layout, pixels);
        }
        if let Some((from, last_row)) = self.unpack_parts(format, kind, size, layout, pixels)? {
            let part = Part {
                target,
                level,
                at: offset,
                size,
                format,
                kind,
                three_d: true,
            };
            return self.upload_parts(&part, layout, from, last_row);
        }
        let gl = self.gl()?;
        let pointer = self.unpack_pointer(gl, format, kind, size, layout, pixels)?;
        #[cfg(target_os = "macos")]
        let format = mac::data_format(format);
        apply_layout(gl, &mut self.unpack, layout, UNPACK);
        self.begin_unpack(gl, pixels);
        // SAFETY: the driver reads, with the unpack parameters just set,
        // at most the bytes that `unpack_pointer` checked (OpenGL ES 3.0.6
        // §3.7.2): of client memory at `pointer` when no pixel unpack
        // buffer is bound (the layer's rule), or of the buffer that
        // `begin_unpack` just bound, from the offset `pointer` on.
        unsafe {
            (gl.tex_sub_image_3d)(
                target, level, offset[0], offset[1], offset[2], width, height, depth, format, kind,
                pointer,
            );
        };
        end_unpack(gl, pixels);
        Ok(())
    }

    /// `glTexImage2D` of `width` x `height` from `pixels`, which must hold
    /// at least the bytes that the size, `format`, `kind` and `layout` need
    /// (`pixels.rs`); `None` gives the driver no data (an image whose
    /// contents the caller fills). The layout of a 2D image has no image
    /// height or image skips.
    #[allow(clippy::too_many_arguments, reason = "the arguments of glTexImage2D")]
    pub fn tex_image_2d(
        &mut self,
        target: u32,
        level: i32,
        internal: u32,
        size: [u32; 2],
        format: u32,
        kind: u32,
        layout: &PixelLayout,
        pixels: Option<Bytes<'_>>,
    ) -> Result<(), Error> {
        let pixels = Pixels::Bytes(pixels);
        self.tex_image_2d_from(target, level, internal, size, format, kind, layout, pixels)
    }

    /// [`GlContext::tex_image_2d`] with the pixels of client memory or of
    /// the pixel unpack buffer.
    #[allow(clippy::too_many_arguments, reason = "the arguments of glTexImage2D")]
    pub fn tex_image_2d_from(
        &mut self,
        target: u32,
        level: i32,
        internal: u32,
        size: [u32; 2],
        format: u32,
        kind: u32,
        layout: &PixelLayout,
        pixels: Pixels<'_>,
    ) -> Result<(), Error> {
        if layout.image_height != 0 || layout.skip_images != 0 {
            return Err(Error::Refused("image height or skips in a 2D upload"));
        }
        let size_3d = [size[0], size[1], 1];
        #[cfg(target_os = "macos")]
        if let Some(copy) = self.unpack_copy(format, kind, size_3d, layout, pixels)? {
            // macOS: the driver reads the bytes of the buffer from memory
            // (`pixel_buffers.rs`).
            let pixels = Pixels::Bytes(Some(Bytes::Slice(&copy)));
            return self
                .tex_image_2d_from(target, level, internal, size, format, kind, layout, pixels);
        }
        if let Some((from, last_row)) = self.unpack_parts(format, kind, size_3d, layout, pixels)? {
            // The image without pixels, then the pixels in parts
            // (`pixel_buffers.rs`).
            let none = Pixels::Bytes(None);
            self.tex_image_2d_from(target, level, internal, size, format, kind, layout, none)?;
            let part = Part {
                target,
                level,
                at: [0; 3],
                size: size_3d,
                format,
                kind,
                three_d: false,
            };
            return self.upload_parts(&part, layout, from, last_row);
        }
        let gl = self.gl()?;
        let pointer = self.unpack_pointer(gl, format, kind, size_3d, layout, pixels)?;
        #[cfg(target_os = "macos")]
        let (page_internal, internal, format) = (
            internal,
            mac::internal_format(internal, kind),
            mac::data_format(format),
        );
        let internal = i32::try_from(internal).map_err(|_| Error::Refused("internal format"))?;
        let [width, height] = [sizei(size[0])?, sizei(size[1])?];
        apply_layout(gl, &mut self.unpack, layout, UNPACK);
        #[cfg(target_os = "macos")]
        mac::set_swizzle(gl, target, page_internal);
        self.begin_unpack(gl, pixels);
        // SAFETY: the driver reads nothing for a null pointer, else, with
        // the unpack parameters just set, at most the bytes that
        // `unpack_pointer` checked (OpenGL ES 3.0.6 §3.7.2): of client
        // memory at `pointer` when no pixel unpack buffer is bound (the
        // layer's rule), or of the buffer that `begin_unpack` just bound,
        // from the offset `pointer` on.
        unsafe {
            (gl.tex_image_2d)(
                target, level, internal, width, height, 0, format, kind, pointer,
            );
        };
        end_unpack(gl, pixels);
        #[cfg(target_os = "macos")]
        self.image_below_the_base_level(gl, target, level);
        Ok(())
    }

    /// `glTexImage3D`, as [`GlContext::tex_image_2d`] with a depth and the
    /// image parameters of the layout.
    #[allow(clippy::too_many_arguments, reason = "the arguments of glTexImage3D")]
    pub fn tex_image_3d(
        &mut self,
        target: u32,
        level: i32,
        internal: u32,
        size: [u32; 3],
        format: u32,
        kind: u32,
        layout: &PixelLayout,
        pixels: Option<Bytes<'_>>,
    ) -> Result<(), Error> {
        let pixels = Pixels::Bytes(pixels);
        self.tex_image_3d_from(target, level, internal, size, format, kind, layout, pixels)
    }

    /// [`GlContext::tex_image_3d`] with the pixels of client memory or of
    /// the pixel unpack buffer.
    #[allow(clippy::too_many_arguments, reason = "the arguments of glTexImage3D")]
    pub fn tex_image_3d_from(
        &mut self,
        target: u32,
        level: i32,
        internal: u32,
        size: [u32; 3],
        format: u32,
        kind: u32,
        layout: &PixelLayout,
        pixels: Pixels<'_>,
    ) -> Result<(), Error> {
        #[cfg(target_os = "macos")]
        if let Some(copy) = self.unpack_copy(format, kind, size, layout, pixels)? {
            // macOS: the driver reads the bytes of the buffer from memory
            // (`pixel_buffers.rs`).
            let pixels = Pixels::Bytes(Some(Bytes::Slice(&copy)));
            return self
                .tex_image_3d_from(target, level, internal, size, format, kind, layout, pixels);
        }
        if let Some((from, last_row)) = self.unpack_parts(format, kind, size, layout, pixels)? {
            let none = Pixels::Bytes(None);
            self.tex_image_3d_from(target, level, internal, size, format, kind, layout, none)?;
            let part = Part {
                target,
                level,
                at: [0; 3],
                size,
                format,
                kind,
                three_d: true,
            };
            return self.upload_parts(&part, layout, from, last_row);
        }
        let gl = self.gl()?;
        let pointer = self.unpack_pointer(gl, format, kind, size, layout, pixels)?;
        #[cfg(target_os = "macos")]
        let (page_internal, internal, format) = (
            internal,
            mac::internal_format(internal, kind),
            mac::data_format(format),
        );
        let internal = i32::try_from(internal).map_err(|_| Error::Refused("internal format"))?;
        let [width, height, depth] = [sizei(size[0])?, sizei(size[1])?, sizei(size[2])?];
        apply_layout(gl, &mut self.unpack, layout, UNPACK);
        #[cfg(target_os = "macos")]
        mac::set_swizzle(gl, target, page_internal);
        self.begin_unpack(gl, pixels);
        // SAFETY: as in `tex_image_2d_from`; the size includes the depth
        // and the image parameters (OpenGL ES 3.0.6 §3.8.3).
        unsafe {
            (gl.tex_image_3d)(
                target, level, internal, width, height, depth, 0, format, kind, pointer,
            );
        };
        end_unpack(gl, pixels);
        #[cfg(target_os = "macos")]
        self.image_below_the_base_level(gl, target, level);
        Ok(())
    }

    /// `glTexSubImage2D` from `pixels`, which must hold at least the bytes
    /// that `size`, `format`, `kind` and `layout` need; the layout has no
    /// image height or image skips.
    #[allow(
        clippy::too_many_arguments,
        reason = "the arguments of glTexSubImage2D"
    )]
    pub fn tex_sub_image_2d(
        &mut self,
        target: u32,
        level: i32,
        offset: [i32; 2],
        size: [u32; 2],
        format: u32,
        kind: u32,
        layout: &PixelLayout,
        pixels: Bytes<'_>,
    ) -> Result<(), Error> {
        let pixels = Pixels::Bytes(Some(pixels));
        self.tex_sub_image_2d_from(target, level, offset, size, format, kind, layout, pixels)
    }

    /// [`GlContext::tex_sub_image_2d`] with the pixels of client memory or
    /// of the pixel unpack buffer.
    #[allow(
        clippy::too_many_arguments,
        reason = "the arguments of glTexSubImage2D"
    )]
    pub fn tex_sub_image_2d_from(
        &mut self,
        target: u32,
        level: i32,
        offset: [i32; 2],
        size: [u32; 2],
        format: u32,
        kind: u32,
        layout: &PixelLayout,
        pixels: Pixels<'_>,
    ) -> Result<(), Error> {
        if layout.image_height != 0 || layout.skip_images != 0 {
            return Err(Error::Refused("image height or skips in a 2D upload"));
        }
        if matches!(pixels, Pixels::Bytes(None)) {
            return Err(Error::Refused("a region without pixels"));
        }
        let [width, height] = [sizei(size[0])?, sizei(size[1])?];
        let size_3d = [size[0], size[1], 1];
        #[cfg(target_os = "macos")]
        if let Some(copy) = self.unpack_copy(format, kind, size_3d, layout, pixels)? {
            // macOS: the driver reads the bytes of the buffer from memory
            // (`pixel_buffers.rs`).
            let pixels = Pixels::Bytes(Some(Bytes::Slice(&copy)));
            return self
                .tex_sub_image_2d_from(target, level, offset, size, format, kind, layout, pixels);
        }
        if let Some((from, last_row)) = self.unpack_parts(format, kind, size_3d, layout, pixels)? {
            let part = Part {
                target,
                level,
                at: [offset[0], offset[1], 0],
                size: size_3d,
                format,
                kind,
                three_d: false,
            };
            return self.upload_parts(&part, layout, from, last_row);
        }
        let gl = self.gl()?;
        let pointer = self.unpack_pointer(gl, format, kind, size_3d, layout, pixels)?;
        #[cfg(target_os = "macos")]
        let format = mac::data_format(format);
        apply_layout(gl, &mut self.unpack, layout, UNPACK);
        self.begin_unpack(gl, pixels);
        // SAFETY: as in `tex_image_2d_from`; `pointer` is not null.
        unsafe {
            (gl.tex_sub_image_2d)(
                target, level, offset[0], offset[1], width, height, format, kind, pointer,
            );
        };
        end_unpack(gl, pixels);
        Ok(())
    }

    /// `glCopyTexSubImage2D` (`offset` in the image; the rectangle `x`,
    /// `y`, `width`, `height` of the read framebuffer). Values only: the
    /// driver copies between its own images.
    #[allow(
        clippy::too_many_arguments,
        reason = "the arguments of glCopyTexSubImage2D"
    )]
    pub fn copy_tex_sub_image_2d(
        &mut self,
        target: u32,
        level: i32,
        offset: [i32; 2],
        source: [i32; 2],
        size: [u32; 2],
    ) -> Result<(), Error> {
        let [width, height] = [sizei(size[0])?, sizei(size[1])?];
        #[cfg(target_os = "macos")]
        self.leave_cleared(self.gl()?);
        #[cfg(target_os = "macos")]
        if self.copy_with_alpha(target, level, [offset[0], offset[1], 0], source, size)? {
            return Ok(());
        }
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe {
            (gl.copy_tex_sub_image_2d)(
                target, level, offset[0], offset[1], source[0], source[1], width, height,
            );
        };
        Ok(())
    }

    /// `glCopyTexSubImage3D` into layer or slice `offset[2]`.
    pub fn copy_tex_sub_image_3d(
        &mut self,
        target: u32,
        level: i32,
        offset: [i32; 3],
        source: [i32; 2],
        size: [u32; 2],
    ) -> Result<(), Error> {
        let [width, height] = [sizei(size[0])?, sizei(size[1])?];
        #[cfg(target_os = "macos")]
        self.leave_cleared(self.gl()?);
        #[cfg(target_os = "macos")]
        if self.copy_with_alpha(target, level, offset, source, size)? {
            return Ok(());
        }
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe {
            (gl.copy_tex_sub_image_3d)(
                target, level, offset[0], offset[1], offset[2], source[0], source[1], width, height,
            );
        };
        Ok(())
    }

    // ----- Samplers -----

    /// `glGenSamplers` of one name.
    pub fn create_sampler(&self) -> Result<Sampler, Error> {
        let gl = self.gl()?;
        Ok(Sampler::new(generate(gl.gen_samplers)?, self.id))
    }

    /// `glDeleteSamplers` of one sampler (the driver unbinds it from every
    /// unit, OpenGL ES 3.0.6 §3.8.2).
    pub fn delete_sampler(&self, sampler: Sampler) -> Result<(), Error> {
        let name = sampler.into_name_in(self.id)?;
        delete(self.gl()?.delete_samplers, name);
        Ok(())
    }

    /// `glBindSampler` of a texture unit.
    pub fn bind_sampler(&self, unit: u32, sampler: Option<&Sampler>) -> Result<(), Error> {
        let name = sampler.map_or(Ok(0), |s| s.name_in(self.id))?;
        let gl = self.gl()?;
        // SAFETY: a unit and a name.
        unsafe { (gl.bind_sampler)(unit, name) };
        Ok(())
    }

    /// `glSamplerParameteri`.
    pub fn sampler_parameteri(
        &self,
        sampler: &Sampler,
        pname: u32,
        value: i32,
    ) -> Result<(), Error> {
        let name = sampler.name_in(self.id)?;
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.sampler_parameteri)(name, pname, value) };
        Ok(())
    }

    /// `glSamplerParameterf`.
    pub fn sampler_parameterf(
        &self,
        sampler: &Sampler,
        pname: u32,
        value: f32,
    ) -> Result<(), Error> {
        let name = sampler.name_in(self.id)?;
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.sampler_parameterf)(name, pname, value) };
        Ok(())
    }

    /// `glGenerateMipmap`. macOS: the layer derives the levels itself when
    /// the base level and the maximum level of the texture do not give its
    /// whole chain (`mac/levels.rs`).
    pub fn generate_mipmap(&self, target: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        #[cfg(target_os = "macos")]
        if self.generate_range(gl, target) {
            return Ok(());
        }
        // SAFETY: one enum.
        unsafe { (gl.generate_mipmap)(target) };
        Ok(())
    }

    // ----- Framebuffers and renderbuffers -----

    /// `glGenFramebuffers` of one name.
    pub fn create_framebuffer(&self) -> Result<Framebuffer, Error> {
        let gl = self.gl()?;
        Ok(Framebuffer::new(generate(gl.gen_framebuffers)?, self.id))
    }

    /// `glDeleteFramebuffers` of one framebuffer.
    pub fn delete_framebuffer(&self, framebuffer: Framebuffer) -> Result<(), Error> {
        let name = framebuffer.into_name_in(self.id)?;
        delete(self.gl()?.delete_framebuffers, name);
        #[cfg(target_os = "macos")]
        self.forget_framebuffer(name);
        Ok(())
    }

    /// `glBindFramebuffer`; `None` binds 0, which has no buffers in a
    /// context without a surface.
    pub fn bind_framebuffer(
        &self,
        target: u32,
        framebuffer: Option<&Framebuffer>,
    ) -> Result<(), Error> {
        let name = framebuffer.map_or(Ok(0), |f| f.name_in(self.id))?;
        let gl = self.gl()?;
        #[cfg(target_os = "macos")]
        self.leave_cleared(gl);
        // SAFETY: a target and a name.
        unsafe { (gl.bind_framebuffer)(target, name) };
        Ok(())
    }

    /// `glFramebufferTexture2D`.
    pub fn framebuffer_texture_2d(
        &self,
        target: u32,
        attachment: u32,
        texture_target: u32,
        texture: Option<&Texture>,
        level: i32,
    ) -> Result<(), Error> {
        let name = texture.map_or(Ok(0), |t| t.name_in(self.id))?;
        let gl = self.gl()?;
        #[cfg(target_os = "macos")]
        self.leave_cleared(gl);
        // SAFETY: values only.
        unsafe { (gl.framebuffer_texture_2d)(target, attachment, texture_target, name, level) };
        #[cfg(target_os = "macos")]
        {
            let object = (name != 0).then_some(mac_attachments::Object::Texture(name));
            let place = [level.max(0) as u32, texture_target];
            self.note_attachment(gl, target, attachment, object, place);
        }
        Ok(())
    }

    /// `glFramebufferRenderbuffer` with `RENDERBUFFER`.
    pub fn framebuffer_renderbuffer(
        &self,
        target: u32,
        attachment: u32,
        renderbuffer: Option<&Renderbuffer>,
    ) -> Result<(), Error> {
        let name = renderbuffer.map_or(Ok(0), |r| r.name_in(self.id))?;
        let gl = self.gl()?;
        #[cfg(target_os = "macos")]
        self.leave_cleared(gl);
        // SAFETY: values only.
        unsafe { (gl.framebuffer_renderbuffer)(target, attachment, GL_RENDERBUFFER, name) };
        #[cfg(target_os = "macos")]
        {
            let object = (name != 0).then_some(mac_attachments::Object::Renderbuffer(name));
            self.note_attachment(gl, target, attachment, object, [0; 2]);
        }
        Ok(())
    }

    /// `glFramebufferTextureLayer` of a layer of a 3D or 2D array texture
    /// (values only; the driver checks the texture's target).
    pub fn framebuffer_texture_layer(
        &self,
        target: u32,
        attachment: u32,
        texture: Option<&Texture>,
        level: i32,
        layer: i32,
    ) -> Result<(), Error> {
        let name = texture.map_or(Ok(0), |t| t.name_in(self.id))?;
        let gl = self.gl()?;
        #[cfg(target_os = "macos")]
        self.leave_cleared(gl);
        // SAFETY: values only.
        unsafe { (gl.framebuffer_texture_layer)(target, attachment, name, level, layer) };
        #[cfg(target_os = "macos")]
        {
            let object = (name != 0).then_some(mac_attachments::Object::Texture(name));
            let place = [level.max(0) as u32, 0];
            self.note_attachment(gl, target, attachment, object, place);
        }
        Ok(())
    }

    /// The sample counts that the driver supports for the renderbuffer
    /// format `format` (`glGetInternalformativ` of `NUM_SAMPLE_COUNTS`, then
    /// of `SAMPLES`), at most [`MAX_SAMPLE_COUNTS`]; empty for a format
    /// that the driver does not take (it writes nothing then).
    pub fn internalformat_samples(&self, format: u32) -> Result<Vec<i32>, Error> {
        let gl = self.gl()?;
        let mut count = [0i32; 1];
        // SAFETY: `bufSize` 1 and room for 1 value: the driver writes at
        // most `bufSize` values (OpenGL ES 3.0.6 §6.1.15).
        unsafe {
            (gl.get_internalformativ)(
                GL_RENDERBUFFER,
                format,
                GL_NUM_SAMPLE_COUNTS,
                1,
                count.as_mut_ptr(),
            );
        };
        let len = count[0].clamp(0, MAX_SAMPLE_COUNTS);
        let mut counts = vec![0i32; len as usize];
        if len > 0 {
            // SAFETY: `bufSize` is `len`, the length of `counts`.
            unsafe {
                (gl.get_internalformativ)(
                    GL_RENDERBUFFER,
                    format,
                    GL_SAMPLES,
                    len,
                    counts.as_mut_ptr(),
                );
            };
        }
        Ok(counts)
    }

    /// `glCheckFramebufferStatus`.
    pub fn check_framebuffer_status(&self, target: u32) -> Result<u32, Error> {
        let gl = self.gl()?;
        // SAFETY: one enum.
        Ok(unsafe { (gl.check_framebuffer_status)(target) })
    }

    /// `glDrawBuffers` of the list.
    pub fn draw_buffers(&self, buffers: &[u32]) -> Result<(), Error> {
        let count = i32::try_from(buffers.len()).map_err(|_| Error::Refused("count"))?;
        let gl = self.gl()?;
        // SAFETY: the driver reads `count` enums, the slice's length.
        unsafe { (gl.draw_buffers)(count, buffers.as_ptr()) };
        Ok(())
    }

    /// `glReadBuffer`.
    pub fn read_buffer(&self, source: u32) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: one enum.
        unsafe { (gl.read_buffer)(source) };
        Ok(())
    }

    /// `glBlitFramebuffer` from the source to the destination rectangle
    /// (each x0, y0, x1, y1), as the driver does it. On macOS the driver
    /// copies the stored values of sRGB buffers without a conversion, and
    /// with `LINEAR` it writes where the source rectangle leaves the read
    /// buffer: the call is for blits that need neither rule (between
    /// buffers of one encoding, inside the read buffer). A blit of a page
    /// is [`GlContext::blit`].
    pub fn blit_framebuffer(
        &self,
        source: [i32; 4],
        destination: [i32; 4],
        mask: u32,
        filter: u32,
    ) -> Result<(), Error> {
        driver_blit(self.gl()?, source, destination, mask, filter);
        Ok(())
    }

    /// A blit with the rules of OpenGL ES 3.0.6 §4.3.3, from the source to
    /// the destination rectangle (each x0, y0, x1, y1). An OpenGL ES
    /// driver follows them in `glBlitFramebuffer`; on macOS the layer does
    /// what Apple's driver does not (`mac/blits.rs`).
    pub fn blit(
        &mut self,
        source: [i32; 4],
        destination: [i32; 4],
        mask: u32,
        filter: u32,
    ) -> Result<(), Error> {
        #[cfg(target_os = "macos")]
        {
            self.blit_as_opengl_es(source, destination, mask, filter)
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.blit_framebuffer(source, destination, mask, filter)
        }
    }

    /// `glGenRenderbuffers` of one name.
    pub fn create_renderbuffer(&self) -> Result<Renderbuffer, Error> {
        let gl = self.gl()?;
        Ok(Renderbuffer::new(generate(gl.gen_renderbuffers)?, self.id))
    }

    /// `glDeleteRenderbuffers` of one renderbuffer.
    pub fn delete_renderbuffer(&self, renderbuffer: Renderbuffer) -> Result<(), Error> {
        let name = renderbuffer.into_name_in(self.id)?;
        let gl = self.gl()?;
        #[cfg(target_os = "macos")]
        self.note_deleted(gl, mac_attachments::Object::Renderbuffer(name));
        delete(gl.delete_renderbuffers, name);
        #[cfg(target_os = "macos")]
        self.draw_elsewhere(gl);
        Ok(())
    }

    /// `glBindRenderbuffer(RENDERBUFFER, ...)`.
    pub fn bind_renderbuffer(&self, renderbuffer: Option<&Renderbuffer>) -> Result<(), Error> {
        let name = renderbuffer.map_or(Ok(0), |r| r.name_in(self.id))?;
        let gl = self.gl()?;
        // SAFETY: a target and a name.
        unsafe { (gl.bind_renderbuffer)(GL_RENDERBUFFER, name) };
        Ok(())
    }

    /// `glRenderbufferStorageMultisample(RENDERBUFFER, ...)`; 0 samples is
    /// `glRenderbufferStorage`.
    pub fn renderbuffer_storage(
        &self,
        samples: i32,
        format: u32,
        width: i32,
        height: i32,
    ) -> Result<(), Error> {
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe {
            (gl.renderbuffer_storage_multisample)(GL_RENDERBUFFER, samples, format, width, height);
        };
        Ok(())
    }

    /// `glReadPixels` of the read framebuffer into `out`, which must hold
    /// at least the bytes that the size, `format`, `kind` and `layout` need.
    /// The layout of a pack has no image height or image skips.
    #[allow(clippy::too_many_arguments, reason = "the arguments of glReadPixels")]
    pub fn read_pixels(
        &mut self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        format: u32,
        kind: u32,
        layout: &PixelLayout,
        mut out: BytesMut<'_>,
    ) -> Result<(), Error> {
        if layout.image_height != 0 || layout.skip_images != 0 {
            return Err(Error::Refused("image height or skips in a pack"));
        }
        let needed = transfer_size(format, kind, [width, height, 1], layout)?;
        if (out.len() as u64) < needed {
            return Err(Error::Refused("fewer bytes than the read writes"));
        }
        let (width, height) = (sizei(width)?, sizei(height)?);
        let pointer = out.pointer()?;
        let gl = self.gl()?;
        apply_layout(gl, &mut self.pack, layout, PACK);
        // SAFETY: no pixel pack buffer is ever bound, so the driver writes
        // client memory at `pointer`: with the pack parameters just set, at
        // most `needed` bytes (OpenGL ES 3.0.6 §4.3.2), which `out` has.
        unsafe { (gl.read_pixels)(x, y, width, height, format, kind, pointer) };
        Ok(())
    }
}
