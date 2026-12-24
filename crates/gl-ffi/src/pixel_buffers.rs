//! Pixel buffer objects (ADR 0181 section 3): the buffers of
//! `PIXEL_PACK_BUFFER` and `PIXEL_UNPACK_BUFFER` and the pixel transfers
//! that write or read them.
//!
//! With a buffer bound to one of these targets, the driver takes the
//! pointer of a pixel transfer as an offset into the buffer (OpenGL ES
//! 3.0.6 §3.7.1, §4.3.2). So that no pointer is ever taken for the other
//! kind, the layer keeps one rule: outside a function of the layer the
//! driver has no buffer bound to either target. A `glBindBuffer` of these
//! targets is recorded only (`VertexShadow`). A function that needs the
//! buffer binds it, calls the driver and unbinds it, and has no way out
//! between the two.
//!
//! A transfer through a buffer is checked before the driver sees it. The
//! layer computes the bytes that the transfer reads or writes (`pixels.rs`,
//! or the blocks of a compressed image), reads the size of the buffer, and
//! refuses a transfer that does not end inside the buffer. The
//! specification makes the driver answer such a transfer with
//! `INVALID_OPERATION`; the layer does not rely on it (Apple's OpenGL has
//! no robust buffer access, ADR 0179 section 5). On macOS a pack into a
//! buffer also tells the bounds of draws that the bytes of the buffer
//! changed (`mac/bounds.rs`): the buffer can be bound as an element array
//! later.
//!
//! The bytes of a transfer end with the last pixel of the last row
//! (OpenGL ES 3.0.6 §3.7.2.1). Apple's driver wants the padding of that
//! row inside the buffer too and answers `INVALID_OPERATION` without it.
//! A transfer that ends inside the buffer while its padding does not goes
//! to the driver in parts: the rows before the last one, then the last
//! row alone with an alignment of 1 ([`Part`]). Every part is a transfer
//! of this module with its own check.
//!
//! On macOS the driver does not read the pixel unpack buffer for an
//! upload at all. Apple's accelerated renderer reads other bytes than the
//! buffer has when it converts the pixels of the upload itself (`RGB`
//! bytes, floats for a half float format) and the store of the buffer was
//! made without data and written with `glBufferSubData` (measured: zeros
//! or old bytes; a read of the buffer through a mapping gives the right
//! bytes). The layer therefore copies the checked bytes of the transfer
//! out of the buffer through a mapping and gives them to the driver as
//! client memory ([`GlContext::unpack_copy`], [`GlContext::buffer_bytes`]).
//! The parts above remain for a pack on macOS and for both directions on
//! other systems.

use std::ffi::c_void;

use crate::Error;
use crate::consts::{
    GL_COPY_READ_BUFFER, GL_PIXEL_PACK_BUFFER, GL_PIXEL_UNPACK_BUFFER, GL_TRANSFORM_FEEDBACK_BUFFER,
};
use crate::context::GlContext;
use crate::data::Bytes;
use crate::images::{PACK, apply_layout, sizei, unpack_source};
use crate::loader::GlFunctions;
use crate::pixels::{Extent, PixelLayout, transfer_extent};

/// `GL_BUFFER_SIZE`.
const GL_BUFFER_SIZE: u32 = 0x8764;

/// The pixels of an upload.
#[derive(Clone, Copy, Debug)]
pub enum Pixels<'a> {
    /// Client memory; `None` gives the driver no data.
    Bytes(Option<Bytes<'a>>),
    /// The buffer bound to `PIXEL_UNPACK_BUFFER`, from this byte on.
    Buffer(u64),
}

/// An upload into an image that exists, for [`GlContext::upload_parts`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Part {
    pub(crate) target: u32,
    pub(crate) level: i32,
    pub(crate) at: [i32; 3],
    pub(crate) size: [u32; 3],
    pub(crate) format: u32,
    pub(crate) kind: u32,
    /// `glTexSubImage3D` (else `glTexSubImage2D`, with a depth of 1).
    pub(crate) three_d: bool,
}

/// `at` moved by `by` texels.
fn moved(at: i32, by: u32) -> Result<i32, Error> {
    i32::try_from(by)
        .ok()
        .and_then(|by| at.checked_add(by))
        .ok_or(Error::Refused("texture region"))
}

/// Refuses a layout whose rows or images are shorter than the transfer's:
/// its rows would overlap. WebGL has the same rule ("Pixel store parameter
/// constraints"), so the browser sends no such transfer.
fn check_rows(size: [u32; 3], layout: &PixelLayout) -> Result<(), Error> {
    let short = |skip: u32, side: u32, length: u32| {
        length != 0 && u64::from(skip) + u64::from(side) > u64::from(length)
    };
    if short(layout.skip_pixels, size[0], layout.row_length)
        || short(layout.skip_rows, size[1], layout.image_height)
    {
        return Err(Error::Refused(
            "a row length or image height under the transfer's",
        ));
    }
    Ok(())
}

/// True for a target whose buffer the driver has bound only inside a
/// function of the layer: the two pixel buffer targets, and the generic
/// binding point of transform feedback (`transform_feedback.rs`: its
/// buffer functions work as those of a pixel buffer target).
fn is_pixel_target(target: u32) -> bool {
    matches!(
        target,
        GL_PIXEL_PACK_BUFFER | GL_PIXEL_UNPACK_BUFFER | GL_TRANSFORM_FEEDBACK_BUFFER
    )
}

/// Takes the buffer of a pixel buffer target from the driver again (the
/// end of [`GlContext::enter_pixel_target`]).
pub(crate) fn leave_pixel_target(gl: &GlFunctions, target: u32) {
    if is_pixel_target(target) {
        // SAFETY: values only: no buffer.
        unsafe { (gl.bind_buffer)(target, 0) };
    }
}

/// The end of [`GlContext::begin_unpack`].
pub(crate) fn end_unpack(gl: &GlFunctions, pixels: Pixels<'_>) {
    if matches!(pixels, Pixels::Buffer(_)) {
        leave_pixel_target(gl, GL_PIXEL_UNPACK_BUFFER);
    }
}

impl GlContext {
    /// A `glBindBuffer` of a pixel buffer target: recorded, not given to
    /// the driver. Other targets are refused.
    pub(crate) fn record_pixel_buffer(&mut self, target: u32, name: u32) -> Result<(), Error> {
        if !is_pixel_target(target) {
            return Err(Error::Refused("a buffer target outside the subset"));
        }
        self.vertex.bind(target, name)
    }

    /// The buffer recorded for a pixel buffer target (0: none, and for
    /// another target).
    fn pixel_buffer(&self, target: u32) -> u32 {
        match target {
            GL_PIXEL_PACK_BUFFER => self.vertex.pixel_pack,
            GL_PIXEL_UNPACK_BUFFER => self.vertex.pixel_unpack,
            GL_TRANSFORM_FEEDBACK_BUFFER => self.vertex.feedback_buffer,
            _ => 0,
        }
    }

    /// Binds the buffer recorded for `target` in the driver, when `target`
    /// is a pixel buffer target. The caller calls
    /// [`leave_pixel_target`] after its driver call, on every
    /// path.
    pub(crate) fn enter_pixel_target(&self, gl: &GlFunctions, target: u32) {
        if is_pixel_target(target) {
            // SAFETY: a name from glGenBuffers that was not deleted (the
            // shadow forgets a deleted buffer), or 0.
            unsafe { (gl.bind_buffer)(target, self.pixel_buffer(target)) };
        }
    }

    /// The size of the live buffer `name` in bytes. On macOS not more than
    /// the size that the bounds of draws have for it.
    pub(crate) fn buffer_size(&self, gl: &GlFunctions, name: u32) -> u64 {
        let mut size = 0i64;
        // SAFETY: a name from glGenBuffers that was not deleted.
        unsafe { (gl.bind_buffer)(GL_COPY_READ_BUFFER, name) };
        // SAFETY: the query writes one integer of 64 bits.
        unsafe {
            (gl.get_buffer_parameteri64v)(GL_COPY_READ_BUFFER, GL_BUFFER_SIZE, &raw mut size);
        }
        // SAFETY: the binding that the shadow has: a live name or 0.
        unsafe { (gl.bind_buffer)(GL_COPY_READ_BUFFER, self.vertex.copy_read) };
        let size = u64::try_from(size).unwrap_or(0);
        #[cfg(target_os = "macos")]
        let size = size.min(self.mac.bounds.borrow().size(self.vertex.serial(name)));
        size
    }

    /// The offset of a transfer of `needed` bytes from the byte `offset`
    /// of the buffer recorded for `target`; refused without a buffer and
    /// when the transfer does not end inside the buffer.
    pub(crate) fn buffer_offset(
        &self,
        gl: &GlFunctions,
        target: u32,
        offset: u64,
        needed: u64,
    ) -> Result<usize, Error> {
        let whole = Extent {
            needed,
            last_row: 0,
            padded: needed,
        };
        let (offset, _) = self.buffer_transfer(gl, target, offset, whole)?;
        Ok(offset)
    }

    /// [`GlContext::buffer_offset`] for a transfer of rows; true if the
    /// driver must get it in parts, because the padding of its last row
    /// does not end inside the buffer.
    fn buffer_transfer(
        &self,
        gl: &GlFunctions,
        target: u32,
        offset: u64,
        extent: Extent,
    ) -> Result<(usize, bool), Error> {
        let name = self.pixel_buffer(target);
        if name == 0 {
            return Err(Error::Refused("no buffer bound to the pixel buffer target"));
        }
        let size = self.buffer_size(gl, name);
        let end = offset
            .checked_add(extent.needed)
            .ok_or(Error::Refused("pixel transfer size"))?;
        if end > size {
            return Err(Error::Refused(
                "a pixel transfer past the end of its buffer",
            ));
        }
        let parts = offset
            .checked_add(extent.padded)
            .is_none_or(|end| end > size);
        let offset = usize::try_from(offset).map_err(|_| Error::Refused("buffer offset"))?;
        Ok((offset, parts))
    }

    /// For an upload from the pixel unpack buffer that the driver must
    /// get in parts: its offset and the bytes before its last row. `None`
    /// for every other upload. An upload from the buffer is checked here.
    pub(crate) fn unpack_parts(
        &self,
        format: u32,
        kind: u32,
        size: [u32; 3],
        layout: &PixelLayout,
        pixels: Pixels<'_>,
    ) -> Result<Option<(u64, u64)>, Error> {
        let Pixels::Buffer(offset) = pixels else {
            return Ok(None);
        };
        check_rows(size, layout)?;
        let extent = transfer_extent(format, kind, size, layout)?;
        let gl = self.gl()?;
        let (_, parts) = self.buffer_transfer(gl, GL_PIXEL_UNPACK_BUFFER, offset, extent)?;
        Ok(parts.then_some((offset, extent.last_row)))
    }

    /// Uploads `part` from the byte `offset` of the pixel unpack buffer in
    /// parts whose padding ends inside the buffer: the images before the
    /// last one, the rows of the last image before its last row, and the
    /// last row (`last_row` bytes after `offset`) with an alignment of 1.
    pub(crate) fn upload_parts(
        &mut self,
        part: &Part,
        layout: &PixelLayout,
        offset: u64,
        last_row: u64,
    ) -> Result<(), Error> {
        let [width, height, depth] = part.size;
        let (Some(rows), Some(images)) = (height.checked_sub(1), depth.checked_sub(1)) else {
            return Ok(());
        };
        let [x, y, z] = part.at;
        let last_image = moved(z, images)?;
        if images > 0 {
            self.upload_part(part, part.at, [width, height, images], layout, offset)?;
        }
        if rows > 0 {
            let skip_images = layout
                .skip_images
                .checked_add(images)
                .ok_or(Error::Refused("pixel transfer size"))?;
            // An image height of 0 is the height of the transfer: the
            // part has fewer rows, so it names the height.
            let image_height = match layout.image_height {
                0 if part.three_d => height,
                given => given,
            };
            let layout = PixelLayout {
                image_height,
                skip_images,
                ..*layout
            };
            self.upload_part(part, [x, y, last_image], [width, rows, 1], &layout, offset)?;
        }
        let offset = offset
            .checked_add(last_row)
            .ok_or(Error::Refused("pixel transfer size"))?;
        let at = [x, moved(y, rows)?, last_image];
        self.upload_part(part, at, [width, 1, 1], &PixelLayout::TIGHT, offset)
    }

    /// One part of [`GlContext::upload_parts`].
    fn upload_part(
        &mut self,
        part: &Part,
        at: [i32; 3],
        size: [u32; 3],
        layout: &PixelLayout,
        offset: u64,
    ) -> Result<(), Error> {
        let (target, level, format, kind) = (part.target, part.level, part.format, part.kind);
        let pixels = Pixels::Buffer(offset);
        if part.three_d {
            self.tex_sub_image_3d_from(target, level, at, size, format, kind, layout, pixels)
        } else {
            let (at, size) = ([at[0], at[1]], [size[0], size[1]]);
            self.tex_sub_image_2d_from(target, level, at, size, format, kind, layout, pixels)
        }
    }

    /// The pointer of an upload of `size` pixels: the address of the
    /// bytes, or the offset into the pixel unpack buffer, each checked
    /// against the bytes that the transfer reads.
    pub(crate) fn unpack_pointer(
        &self,
        gl: &GlFunctions,
        format: u32,
        kind: u32,
        size: [u32; 3],
        layout: &PixelLayout,
        pixels: Pixels<'_>,
    ) -> Result<*const c_void, Error> {
        match pixels {
            Pixels::Bytes(bytes) => unpack_source(format, kind, size, layout, bytes),
            Pixels::Buffer(offset) => {
                check_rows(size, layout)?;
                let needed = transfer_extent(format, kind, size, layout)?.needed;
                let offset = self.buffer_offset(gl, GL_PIXEL_UNPACK_BUFFER, offset, needed)?;
                Ok(std::ptr::without_provenance(offset))
            }
        }
    }

    /// macOS: the bytes that an upload of `size` pixels from the pixel
    /// unpack buffer reads, copied out of the buffer (module docs); `None`
    /// for an upload from memory. The upload is checked here as
    /// [`GlContext::unpack_pointer`] checks it.
    #[cfg(target_os = "macos")]
    pub(crate) fn unpack_copy(
        &self,
        format: u32,
        kind: u32,
        size: [u32; 3],
        layout: &PixelLayout,
        pixels: Pixels<'_>,
    ) -> Result<Option<Vec<u8>>, Error> {
        let Pixels::Buffer(offset) = pixels else {
            return Ok(None);
        };
        check_rows(size, layout)?;
        let needed = transfer_extent(format, kind, size, layout)?.needed;
        self.buffer_bytes(offset, needed).map(Some)
    }

    /// macOS: `needed` bytes from the byte `offset` of the pixel unpack
    /// buffer, read through a mapping. Refused as
    /// [`GlContext::buffer_offset`] refuses, without memory for the
    /// copy, and when the driver does not map the range.
    #[cfg(target_os = "macos")]
    pub(crate) fn buffer_bytes(&self, offset: u64, needed: u64) -> Result<Vec<u8>, Error> {
        use crate::consts::GL_MAP_READ_BIT;
        let gl = self.gl()?;
        let start = self.buffer_offset(gl, GL_PIXEL_UNPACK_BUFFER, offset, needed)?;
        let refused = |_| Error::Refused("pixel transfer size");
        let len = usize::try_from(needed).map_err(refused)?;
        let (start, size) = (
            isize::try_from(start).map_err(refused)?,
            isize::try_from(len).map_err(refused)?,
        );
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(len)
            .map_err(|_| Error::Refused("memory for a pixel transfer"))?;
        if len == 0 {
            return Ok(bytes);
        }
        // SAFETY: a name from glGenBuffers that was not deleted
        // (`buffer_offset` refused the name 0).
        unsafe { (gl.bind_buffer)(GL_COPY_READ_BUFFER, self.vertex.pixel_unpack) };
        // SAFETY: maps `size` bytes of the bound buffer for reading; null
        // if the driver refuses the range (OpenGL ES 3.0.6 §2.10.3).
        let mapped: *mut c_void =
            unsafe { (gl.map_buffer_range)(GL_COPY_READ_BUFFER, start, size, GL_MAP_READ_BIT) };
        if !mapped.is_null() {
            // SAFETY: the mapping has `len` readable bytes (the range that
            // was mapped), and nothing writes them before the unmap.
            bytes
                .extend_from_slice(unsafe { std::slice::from_raw_parts(mapped.cast::<u8>(), len) });
            // SAFETY: unmaps the buffer mapped above; the pointer is not
            // used after.
            unsafe { (gl.unmap_buffer)(GL_COPY_READ_BUFFER) };
        }
        // SAFETY: the binding that the shadow has: a live name or 0.
        unsafe { (gl.bind_buffer)(GL_COPY_READ_BUFFER, self.vertex.copy_read) };
        if bytes.len() == len {
            Ok(bytes)
        } else {
            Err(Error::Refused("a buffer that the driver does not map"))
        }
    }

    /// Binds the pixel unpack buffer for the driver call of an upload from
    /// it; [`end_unpack`] follows the call on every path.
    pub(crate) fn begin_unpack(&self, gl: &GlFunctions, pixels: Pixels<'_>) {
        if matches!(pixels, Pixels::Buffer(_)) {
            self.enter_pixel_target(gl, GL_PIXEL_UNPACK_BUFFER);
        }
    }

    /// `glReadPixels` into the buffer bound to `PIXEL_PACK_BUFFER`, from
    /// its byte `offset` on. Refused without a buffer and when the bytes
    /// that `width`, `height`, `format`, `kind` and `layout` need
    /// (`pixels.rs`) do not end inside the buffer. The layout has no image
    /// height or image skips.
    #[allow(clippy::too_many_arguments, reason = "the arguments of glReadPixels")]
    pub fn read_pixels_into_buffer(
        &mut self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        format: u32,
        kind: u32,
        layout: &PixelLayout,
        offset: u64,
    ) -> Result<(), Error> {
        if layout.image_height != 0 || layout.skip_images != 0 {
            return Err(Error::Refused("image height or skips in a pack"));
        }
        check_rows([width, height, 1], layout)?;
        let extent = transfer_extent(format, kind, [width, height, 1], layout)?;
        let gl = self.gl()?;
        let (start, parts) = self.buffer_transfer(gl, GL_PIXEL_PACK_BUFFER, offset, extent)?;
        if parts {
            // The rows before the last one, then the last row alone.
            let rows = height.saturating_sub(1);
            if rows > 0 {
                self.read_pixels_into_buffer(x, y, width, rows, format, kind, layout, offset)?;
            }
            let (y, tight) = (moved(y, rows)?, PixelLayout::TIGHT);
            let offset = offset
                .checked_add(extent.last_row)
                .ok_or(Error::Refused("pixel transfer size"))?;
            return self.read_pixels_into_buffer(x, y, width, 1, format, kind, &tight, offset);
        }
        let (offset, width, height) = (start, sizei(width)?, sizei(height)?);
        apply_layout(gl, &mut self.pack, layout, PACK);
        self.enter_pixel_target(gl, GL_PIXEL_PACK_BUFFER);
        // SAFETY: the pixel pack buffer is bound, so the driver writes into
        // the buffer and takes the pointer as an offset: with the pack
        // parameters just set, at most `needed` bytes from `offset` on
        // (OpenGL ES 3.0.6 §4.3.2), which end inside the buffer
        // (`buffer_offset`).
        unsafe {
            (gl.read_pixels)(
                x,
                y,
                width,
                height,
                format,
                kind,
                std::ptr::without_provenance_mut(offset),
            );
        };
        leave_pixel_target(gl, GL_PIXEL_PACK_BUFFER);
        #[cfg(target_os = "macos")]
        self.bounds_written(GL_PIXEL_PACK_BUFFER);
        Ok(())
    }
}
