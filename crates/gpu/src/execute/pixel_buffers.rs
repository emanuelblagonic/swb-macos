//! Pixel buffer objects in the GPU process (ADR 0181 section 3): the
//! commands that read their pixels from the buffer bound to
//! `PIXEL_UNPACK_BUFFER` or write them into the buffer bound to
//! `PIXEL_PACK_BUFFER`.
//!
//! The browser checked each transfer against its record of the buffer's
//! size. The process does not trust that: the layer of `swb-gl-ffi`
//! computes the bytes of the transfer again and compares them with the
//! size that the driver has for the buffer, and refuses a transfer that
//! does not end inside it (`swb_gl_ffi::Error::Refused`, which ends the
//! context as a bad command). The process itself checks what the layer
//! does not: the sizes against the driver's limits, and an offset that is
//! a multiple of the size of the pixel type (OpenGL ES 3.0.6 §3.7.1 and
//! §4.3.2 make the driver refuse another one).
//!
//! The compressed commands of this kind are in `compressed.rs`, with the
//! checks of the other compressed commands.

use swb_gl_ffi::{Pixels, group_size};
use swb_gpu_ipc::{ExtCommand, PixelType};

use super::textures::check_image_size;
use super::{Env, Live, Lost, layout, page_bindings, refuse};

/// Refuses an offset into a pixel buffer that is not a multiple of the
/// size of one element of `kind` (a packed type is one element;
/// `FLOAT_32_UNSIGNED_INT_24_8_REV` is two of 4 bytes).
fn check_offset(kind: PixelType, offset: u64) -> Result<(), Lost> {
    // The group of a format of one component is one element.
    const GL_RED: u32 = 0x1903;
    let element = match group_size(GL_RED, kind.gl()) {
        Some(8) => 4,
        Some(bytes) => bytes,
        None => return Err(refuse("pixel type")),
    };
    if offset.is_multiple_of(element) {
        Ok(())
    } else {
        Err(refuse("an offset that is not a multiple of the pixel type"))
    }
}

impl Live {
    /// Runs a command that packs into or unpacks from a pixel buffer.
    /// False for another command.
    pub(super) fn execute_pixel_buffer(
        &mut self,
        command: &ExtCommand<'_>,
        env: &Env<'_>,
    ) -> Result<bool, Lost> {
        match command {
            ExtCommand::PackPixels {
                x,
                y,
                width,
                height,
                format,
                kind,
                pack,
                offset,
            } => {
                check_offset(*kind, *offset)?;
                // As `Live::read_pixels`: the drawing buffer is read
                // through its resolved image.
                if self.state.read_framebuffer.is_none() {
                    self.drawing.prepare_read(&self.gl, &self.state)?;
                }
                let read = self.gl.read_pixels_into_buffer(
                    *x,
                    *y,
                    *width,
                    *height,
                    format.gl(),
                    kind.gl(),
                    &layout(pack),
                    *offset,
                );
                let page = page_bindings(&self.objects, &self.state);
                self.drawing.rebind(&self.gl, &self.state, Some(page))?;
                read?;
            }
            ExtCommand::UnpackImage {
                target,
                level,
                internal,
                size,
                format,
                kind,
                store,
                source,
            } => {
                check_image_size(*target, *size, env.limits)?;
                check_offset(*kind, *source)?;
                self.objects.compressed.replaced(*target, *level, *size);
                let (pixels, layout) = (Pixels::Buffer(*source), layout(store));
                let (t, l, gl) = (target.gl(), *level as i32, &mut self.gl);
                let (internal, format, kind) = (internal.gl(), format.gl(), kind.gl());
                if target.is_3d() {
                    gl.tex_image_3d_from(t, l, internal, *size, format, kind, &layout, pixels)?;
                } else {
                    let flat = [size[0], size[1]];
                    gl.tex_image_2d_from(t, l, internal, flat, format, kind, &layout, pixels)?;
                }
            }
            ExtCommand::UnpackSubImage {
                target,
                level,
                offset,
                size,
                format,
                kind,
                store,
                source,
            } => {
                check_offset(*kind, *source)?;
                let (pixels, layout) = (Pixels::Buffer(*source), layout(store));
                let (t, l, gl) = (target.gl(), *level as i32, &mut self.gl);
                let at = offset.map(|v| v as i32);
                let (format, kind) = (format.gl(), kind.gl());
                if target.is_3d() {
                    gl.tex_sub_image_3d_from(t, l, at, *size, format, kind, &layout, pixels)?;
                } else {
                    if offset[2] != 0 || size[2] != 1 {
                        return Err(refuse("a layer of a 2D image"));
                    }
                    let (at, flat) = ([at[0], at[1]], [size[0], size[1]]);
                    gl.tex_sub_image_2d_from(t, l, at, flat, format, kind, &layout, pixels)?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::check_offset;
    use swb_gpu_ipc::PixelType;

    #[test]
    fn an_offset_is_a_multiple_of_the_type() {
        let ok = |kind, offset| check_offset(kind, offset).is_ok();
        assert!(ok(PixelType::UnsignedByte, 3));
        assert!(ok(PixelType::UnsignedShort565, 2));
        assert!(!ok(PixelType::UnsignedShort565, 1));
        assert!(ok(PixelType::Float, 4));
        assert!(!ok(PixelType::Float, 2));
        assert!(ok(PixelType::HalfFloat, 2));
        assert!(!ok(PixelType::HalfFloat, 3));
        assert!(ok(PixelType::UnsignedInt248, 8));
        assert!(!ok(PixelType::UnsignedInt248, 6));
        assert!(ok(PixelType::Float32UnsignedInt248Rev, 4));
        assert!(!ok(PixelType::Float32UnsignedInt248Rev, 2));
    }
}
