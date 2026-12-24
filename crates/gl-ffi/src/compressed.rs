//! Compressed texture images (ADR 0181 section 2): `glCompressedTexImage*`
//! and `glCompressedTexSubImage*` with the block table of the formats
//! that the layer passes to a driver, and the query of the largest
//! anisotropy.
//!
//! The driver reads `imageSize` bytes of client memory, or of the pixel
//! unpack buffer for [`Pixels::Buffer`] (`pixel_buffers.rs`; on macOS the
//! layer copies them out of the buffer for the driver). The layer
//! computes that number itself from the format's block and the size of the
//! image, and refuses a call whose data has another length, whose buffer
//! ends before the last block, or whose format is not in its table, so the
//! driver never gets a length that the caller chose.
//! The blocks: `EXT_texture_compression_s3tc`, OpenGL 4.6 Appendix D (RGTC,
//! BPTC), OpenGL ES 3.0.6 Appendix C (ETC2, EAC),
//! `KHR_texture_compression_astc_hdr`.

use crate::Error;
use crate::consts::GL_PIXEL_UNPACK_BUFFER;
use crate::context::GlContext;
use crate::data::Bytes;
use crate::loader::GlFunctions;
use crate::pixel_buffers::{Pixels, end_unpack};

/// `GL_TEXTURE_3D` and `GL_TEXTURE_2D_ARRAY`: the targets of the 3D
/// functions.
const GL_TEXTURE_3D: u32 = 0x806F;
const GL_TEXTURE_2D_ARRAY: u32 = 0x8C1A;
/// `GL_MAX_TEXTURE_MAX_ANISOTROPY_EXT`.
const GL_MAX_TEXTURE_MAX_ANISOTROPY: u32 = 0x84FF;

/// The widths and heights of the 14 ASTC blocks, in the order of their
/// enums from `COMPRESSED_RGBA_ASTC_4x4_KHR` (0x93B0) and from
/// `COMPRESSED_SRGB8_ALPHA8_ASTC_4x4_KHR` (0x93D0).
const ASTC_BLOCKS: [[u32; 2]; 14] = [
    [4, 4],
    [5, 4],
    [5, 5],
    [6, 5],
    [6, 6],
    [8, 5],
    [8, 6],
    [8, 8],
    [10, 5],
    [10, 6],
    [10, 8],
    [10, 10],
    [12, 10],
    [12, 12],
];

/// The block of the compressed format `format`: its texels in x and y and
/// its bytes; `None` for a format that the layer does not pass on.
pub fn compressed_block(format: u32) -> Option<[u32; 3]> {
    let astc = |first: u32| {
        let [width, height] = *ASTC_BLOCKS.get(format.checked_sub(first)? as usize)?;
        Some([width, height, 16])
    };
    match format {
        // DXT1 with and without alpha (also sRGB), RGTC1, EAC R11, ETC2
        // RGB8 and punchthrough alpha: 8 bytes.
        0x83F0 | 0x83F1 | 0x8C4C | 0x8C4D | 0x8DBB | 0x8DBC | 0x9270 | 0x9271 | 0x9274..=0x9277 => {
            Some([4, 4, 8])
        }
        // DXT3, DXT5 (also sRGB), RGTC2, BPTC, EAC RG11, ETC2 RGBA8: 16
        // bytes.
        0x83F2
        | 0x83F3
        | 0x8C4E
        | 0x8C4F
        | 0x8DBD
        | 0x8DBE
        | 0x8E8C..=0x8E8F
        | 0x9272
        | 0x9273
        | 0x9278
        | 0x9279 => Some([4, 4, 16]),
        _ => astc(0x93B0).or_else(|| astc(0x93D0)),
    }
}

/// The bytes of a compressed image of `format` and `size` (width, height,
/// depth).
fn image_size(format: u32, size: [u32; 3]) -> Result<u64, Error> {
    let [block_width, block_height, bytes] =
        compressed_block(format).ok_or(Error::Refused("an unknown compressed format"))?;
    let across = u64::from(size[0]).div_ceil(u64::from(block_width));
    let down = u64::from(size[1]).div_ceil(u64::from(block_height));
    across
        .checked_mul(down)
        .and_then(|n| n.checked_mul(u64::from(bytes)))
        .and_then(|n| n.checked_mul(u64::from(size[2])))
        .ok_or(Error::Refused("a compressed image of too many bytes"))
}

impl GlContext {
    /// The data length and the pointer as the driver takes them, after the
    /// check that `data` is the image: bytes of exactly the image's
    /// blocks, or a pixel unpack buffer that has them from the offset on.
    fn checked_data(
        &self,
        gl: &GlFunctions,
        format: u32,
        size: [u32; 3],
        data: Pixels<'_>,
    ) -> Result<(i32, *const std::ffi::c_void), Error> {
        let needed = image_size(format, size)?;
        let len = i32::try_from(needed)
            .map_err(|_| Error::Refused("a compressed image of too many bytes"))?;
        let pointer = match data {
            Pixels::Bytes(Some(bytes)) if bytes.len() as u64 == needed => bytes.pointer(),
            Pixels::Bytes(_) => {
                return Err(Error::Refused(
                    "compressed data of another length than the image's blocks",
                ));
            }
            Pixels::Buffer(offset) => std::ptr::without_provenance(self.buffer_offset(
                gl,
                GL_PIXEL_UNPACK_BUFFER,
                offset,
                needed,
            )?),
        };
        Ok((len, pointer))
    }
}

fn sizes(size: [u32; 3]) -> Result<[i32; 3], Error> {
    let convert = |v: u32| i32::try_from(v).map_err(|_| Error::Refused("size"));
    Ok([convert(size[0])?, convert(size[1])?, convert(size[2])?])
}

impl GlContext {
    /// `glCompressedTexImage2D`, or `glCompressedTexImage3D` for a
    /// `TEXTURE_3D` or `TEXTURE_2D_ARRAY` target: the image `level` of
    /// `size` (width, height, depth; the depth of a 2D target is 1) from
    /// `data`, which must be exactly the bytes of the image's blocks.
    pub fn compressed_tex_image(
        &mut self,
        target: u32,
        level: i32,
        format: u32,
        size: [u32; 3],
        data: Bytes<'_>,
    ) -> Result<(), Error> {
        self.compressed_tex_image_from(target, level, format, size, Pixels::Bytes(Some(data)))
    }

    /// [`GlContext::compressed_tex_image`] with the data of client memory
    /// or of the pixel unpack buffer.
    pub fn compressed_tex_image_from(
        &mut self,
        target: u32,
        level: i32,
        format: u32,
        size: [u32; 3],
        data: Pixels<'_>,
    ) -> Result<(), Error> {
        let [width, height, depth] = sizes(size)?;
        let three_d = matches!(target, GL_TEXTURE_3D | GL_TEXTURE_2D_ARRAY);
        if !three_d && depth != 1 {
            return Err(Error::Refused("a depth of a 2D compressed image"));
        }
        #[cfg(target_os = "macos")]
        if let Pixels::Buffer(from) = data {
            // macOS: the driver reads the bytes of the buffer from memory
            // (`pixel_buffers.rs`).
            let copy = self.buffer_bytes(from, image_size(format, size)?)?;
            let data = Pixels::Bytes(Some(Bytes::Slice(&copy)));
            return self.compressed_tex_image_from(target, level, format, size, data);
        }
        let gl = self.gl()?;
        let (len, pointer) = self.checked_data(gl, format, size, data)?;
        // macOS: an earlier `LUMINANCE` or `ALPHA` image of the texture
        // left its swizzle (ADR 0179); a compressed image has its own
        // channels.
        #[cfg(target_os = "macos")]
        crate::images::identity_swizzle(gl, target);
        self.begin_unpack(gl, data);
        if three_d {
            // SAFETY: the driver reads `len` bytes (OpenGL ES 3.0.6
            // §3.8.6): of client memory at `pointer` when no pixel unpack
            // buffer is bound (the layer's rule), which is the length of
            // the data; or of the buffer that `begin_unpack` just bound,
            // from the offset `pointer` on, which the buffer has
            // (`checked_data`, with the layer's own block table).
            unsafe {
                (gl.compressed_tex_image_3d)(
                    target, level, format, width, height, depth, 0, len, pointer,
                );
            };
        } else {
            // SAFETY: as above.
            unsafe {
                (gl.compressed_tex_image_2d)(target, level, format, width, height, 0, len, pointer);
            };
        }
        end_unpack(gl, data);
        #[cfg(target_os = "macos")]
        self.image_below_the_base_level(gl, target, level);
        Ok(())
    }

    /// `glCompressedTexSubImage2D` or `glCompressedTexSubImage3D` (by the
    /// target, as [`GlContext::compressed_tex_image`]): the region at
    /// `offset` of `size` from `data`, exactly the bytes of the region's
    /// blocks.
    pub fn compressed_tex_sub_image(
        &mut self,
        target: u32,
        level: i32,
        offset: [u32; 3],
        size: [u32; 3],
        format: u32,
        data: Bytes<'_>,
    ) -> Result<(), Error> {
        let data = Pixels::Bytes(Some(data));
        self.compressed_tex_sub_image_from(target, level, offset, size, format, data)
    }

    /// [`GlContext::compressed_tex_sub_image`] with the data of client
    /// memory or of the pixel unpack buffer.
    pub fn compressed_tex_sub_image_from(
        &mut self,
        target: u32,
        level: i32,
        offset: [u32; 3],
        size: [u32; 3],
        format: u32,
        data: Pixels<'_>,
    ) -> Result<(), Error> {
        let [width, height, depth] = sizes(size)?;
        let [x, y, z] = sizes(offset)?;
        let three_d = matches!(target, GL_TEXTURE_3D | GL_TEXTURE_2D_ARRAY);
        if !three_d && (depth != 1 || z != 0) {
            return Err(Error::Refused("a layer of a 2D compressed image"));
        }
        #[cfg(target_os = "macos")]
        if let Pixels::Buffer(from) = data {
            // macOS: the driver reads the bytes of the buffer from memory
            // (`pixel_buffers.rs`).
            let copy = self.buffer_bytes(from, image_size(format, size)?)?;
            let data = Pixels::Bytes(Some(Bytes::Slice(&copy)));
            return self.compressed_tex_sub_image_from(target, level, offset, size, format, data);
        }
        let gl = self.gl()?;
        let (len, pointer) = self.checked_data(gl, format, size, data)?;
        self.begin_unpack(gl, data);
        if three_d {
            // SAFETY: as in `compressed_tex_image_from`: the driver reads
            // `len` bytes of the data or of the bound buffer. A region
            // outside the image is an error flag.
            unsafe {
                (gl.compressed_tex_sub_image_3d)(
                    target, level, x, y, z, width, height, depth, format, len, pointer,
                );
            };
        } else {
            // SAFETY: as above.
            unsafe {
                (gl.compressed_tex_sub_image_2d)(
                    target, level, x, y, width, height, format, len, pointer,
                );
            };
        }
        end_unpack(gl, data);
        Ok(())
    }

    /// `MAX_TEXTURE_MAX_ANISOTROPY_EXT`. Only for a driver with
    /// `EXT_texture_filter_anisotropic`: another driver sets an error
    /// flag and the value is 0.
    pub fn max_anisotropy(&self) -> Result<f32, Error> {
        let gl = self.gl()?;
        let mut value = 0f32;
        // SAFETY: the query writes one float, or nothing for a driver
        // without the extension.
        unsafe { (gl.get_floatv)(GL_MAX_TEXTURE_MAX_ANISOTROPY, &raw mut value) };
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::{compressed_block, image_size};

    #[test]
    fn blocks_and_image_sizes() {
        assert_eq!(compressed_block(0x83F0), Some([4, 4, 8]));
        assert_eq!(compressed_block(0x83F3), Some([4, 4, 16]));
        assert_eq!(compressed_block(0x8C4D), Some([4, 4, 8]));
        assert_eq!(compressed_block(0x8DBD), Some([4, 4, 16]));
        assert_eq!(compressed_block(0x8E8F), Some([4, 4, 16]));
        assert_eq!(compressed_block(0x9274), Some([4, 4, 8]));
        assert_eq!(compressed_block(0x9278), Some([4, 4, 16]));
        assert_eq!(compressed_block(0x93B5), Some([8, 5, 16]));
        assert_eq!(compressed_block(0x93DD), Some([12, 12, 16]));
        assert_eq!(compressed_block(0x93BE), None);
        assert_eq!(compressed_block(0x8058), None, "RGBA8");
        assert_eq!(image_size(0x83F0, [5, 5, 2]).ok(), Some(64));
        assert_eq!(image_size(0x83F0, [0, 5, 1]).ok(), Some(0));
        assert!(image_size(0x8058, [4, 4, 1]).is_err());
        assert!(image_size(0x83F3, [u32::MAX; 3]).is_err());
    }
}
