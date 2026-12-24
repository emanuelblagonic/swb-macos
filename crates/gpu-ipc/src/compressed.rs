//! The compressed texture formats of the protocol (ADR 0181 section 2):
//! the formats of the WebGL compressed texture extensions, with the block
//! of each one. Both sides compute the bytes of an image from this table,
//! and the decoder refuses a record whose data has another length.
//!
//! The blocks: S3TC (`EXT_texture_compression_s3tc`), RGTC and BPTC
//! (OpenGL 4.6 Appendix D), ETC2 and EAC (OpenGL ES 3.0.6 Appendix C),
//! ASTC (`KHR_texture_compression_astc_hdr`): every format has blocks of
//! 8 or 16 bytes that cover `width` by `height` texels.
//!
//! <https://registry.khronos.org/webgl/extensions/WEBGL_compressed_texture_s3tc/>

use crate::extensions::Extension;

/// One row of the table.
struct Row {
    gl: u32,
    extension: Extension,
    /// Texels of a block in x and y, and its bytes.
    block: [u32; 3],
}

const fn row(gl: u32, extension: Extension, block: [u32; 3]) -> Row {
    Row {
        gl,
        extension,
        block,
    }
}

/// The blocks of the 14 ASTC sizes, in the order of their enums.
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

const S3TC: Extension = Extension::CompressedTextureS3tc;
const S3TC_SRGB: Extension = Extension::CompressedTextureS3tcSrgb;
const RGTC: Extension = Extension::TextureCompressionRgtc;
const BPTC: Extension = Extension::TextureCompressionBptc;
const ETC: Extension = Extension::CompressedTextureEtc;

/// The formats without ASTC (whose 28 rows follow from [`ASTC_BLOCKS`]).
const TABLE: [Row; 26] = [
    row(0x83F0, S3TC, [4, 4, 8]),       // COMPRESSED_RGB_S3TC_DXT1_EXT
    row(0x83F1, S3TC, [4, 4, 8]),       // COMPRESSED_RGBA_S3TC_DXT1_EXT
    row(0x83F2, S3TC, [4, 4, 16]),      // COMPRESSED_RGBA_S3TC_DXT3_EXT
    row(0x83F3, S3TC, [4, 4, 16]),      // COMPRESSED_RGBA_S3TC_DXT5_EXT
    row(0x8C4C, S3TC_SRGB, [4, 4, 8]),  // COMPRESSED_SRGB_S3TC_DXT1_EXT
    row(0x8C4D, S3TC_SRGB, [4, 4, 8]),  // COMPRESSED_SRGB_ALPHA_S3TC_DXT1_EXT
    row(0x8C4E, S3TC_SRGB, [4, 4, 16]), // COMPRESSED_SRGB_ALPHA_S3TC_DXT3_EXT
    row(0x8C4F, S3TC_SRGB, [4, 4, 16]), // COMPRESSED_SRGB_ALPHA_S3TC_DXT5_EXT
    row(0x8DBB, RGTC, [4, 4, 8]),       // COMPRESSED_RED_RGTC1_EXT
    row(0x8DBC, RGTC, [4, 4, 8]),       // COMPRESSED_SIGNED_RED_RGTC1_EXT
    row(0x8DBD, RGTC, [4, 4, 16]),      // COMPRESSED_RED_GREEN_RGTC2_EXT
    row(0x8DBE, RGTC, [4, 4, 16]),      // COMPRESSED_SIGNED_RED_GREEN_RGTC2_EXT
    row(0x8E8C, BPTC, [4, 4, 16]),      // COMPRESSED_RGBA_BPTC_UNORM_EXT
    row(0x8E8D, BPTC, [4, 4, 16]),      // COMPRESSED_SRGB_ALPHA_BPTC_UNORM_EXT
    row(0x8E8E, BPTC, [4, 4, 16]),      // COMPRESSED_RGB_BPTC_SIGNED_FLOAT_EXT
    row(0x8E8F, BPTC, [4, 4, 16]),      // COMPRESSED_RGB_BPTC_UNSIGNED_FLOAT_EXT
    row(0x9270, ETC, [4, 4, 8]),        // COMPRESSED_R11_EAC
    row(0x9271, ETC, [4, 4, 8]),        // COMPRESSED_SIGNED_R11_EAC
    row(0x9272, ETC, [4, 4, 16]),       // COMPRESSED_RG11_EAC
    row(0x9273, ETC, [4, 4, 16]),       // COMPRESSED_SIGNED_RG11_EAC
    row(0x9274, ETC, [4, 4, 8]),        // COMPRESSED_RGB8_ETC2
    row(0x9275, ETC, [4, 4, 8]),        // COMPRESSED_SRGB8_ETC2
    row(0x9276, ETC, [4, 4, 8]),        // COMPRESSED_RGB8_PUNCHTHROUGH_ALPHA1_ETC2
    row(0x9277, ETC, [4, 4, 8]),        // COMPRESSED_SRGB8_PUNCHTHROUGH_ALPHA1_ETC2
    row(0x9278, ETC, [4, 4, 16]),       // COMPRESSED_RGBA8_ETC2_EAC
    row(0x9279, ETC, [4, 4, 16]),       // COMPRESSED_SRGB8_ALPHA8_ETC2_EAC
];

/// `COMPRESSED_RGBA_ASTC_4x4_KHR`; the 13 other sizes follow.
const ASTC_RGBA: u32 = 0x93B0;
/// `COMPRESSED_SRGB8_ALPHA8_ASTC_4x4_KHR`; the 13 other sizes follow.
const ASTC_SRGB: u32 = 0x93D0;

/// A compressed internal format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CompressedFormat {
    gl: u32,
    extension: Extension,
    block: [u32; 3],
}

impl CompressedFormat {
    /// The format with the OpenGL ES value `value`.
    pub fn from_gl(value: u32) -> Option<CompressedFormat> {
        let astc = |first: u32| {
            let block = ASTC_BLOCKS.get(value.checked_sub(first)? as usize)?;
            Some(CompressedFormat {
                gl: value,
                extension: Extension::CompressedTextureAstc,
                block: [block[0], block[1], 16],
            })
        };
        TABLE
            .iter()
            .find(|row| row.gl == value)
            .map(|row| CompressedFormat {
                gl: row.gl,
                extension: row.extension,
                block: row.block,
            })
            .or_else(|| astc(ASTC_RGBA))
            .or_else(|| astc(ASTC_SRGB))
    }

    /// The formats of `extension`, in the order of
    /// `COMPRESSED_TEXTURE_FORMATS`.
    pub fn of(extension: Extension) -> Vec<CompressedFormat> {
        let mut values: Vec<u32> = TABLE
            .iter()
            .filter(|row| row.extension == extension)
            .map(|row| row.gl)
            .collect();
        if extension == Extension::CompressedTextureAstc {
            values.extend((0..14).flat_map(|i| [ASTC_RGBA + i, ASTC_SRGB + i]));
        }
        if extension == Extension::CompressedTextureEtc {
            // Chromium's order (measured, probe case `extension-list`): the
            // two RG11 formats after the four RGB8 ones.
            values = vec![
                0x9270, 0x9271, 0x9274, 0x9275, 0x9276, 0x9277, 0x9272, 0x9273, 0x9278, 0x9279,
            ];
        }
        values
            .into_iter()
            .filter_map(CompressedFormat::from_gl)
            .collect()
    }

    /// The OpenGL ES value.
    pub const fn gl(self) -> u32 {
        self.gl
    }

    /// The extension that has the format.
    pub const fn extension(self) -> Extension {
        self.extension
    }

    /// The texels of a block in x and y, and the bytes of a block.
    pub const fn block(self) -> [u32; 3] {
        self.block
    }

    /// True for the formats with sRGB encoded colors.
    pub fn srgb(self) -> bool {
        matches!(
            self.gl,
            0x8C4C..=0x8C4F | 0x8E8D | 0x9275 | 0x9277 | 0x9279 | 0x93D0..=0x93DD
        )
    }

    /// True for the formats whose level 0 has a width and a height of
    /// whole blocks (the WebGL extensions of S3TC, RGTC and BPTC; the ETC
    /// and ASTC extensions take every size).
    pub fn whole_blocks(self) -> bool {
        !matches!(
            self.extension,
            Extension::CompressedTextureEtc | Extension::CompressedTextureAstc
        )
    }

    /// True if a `TEXTURE_3D` takes the format (BPTC and ASTC; the others
    /// are for 2D images and the layers of a 2D array).
    pub fn in_3d(self) -> bool {
        matches!(
            self.extension,
            Extension::TextureCompressionBptc | Extension::CompressedTextureAstc
        )
    }

    /// The bytes of an image of `size` texels (width, height, depth);
    /// `None` on overflow.
    pub fn image_size(self, size: [u32; 3]) -> Option<u64> {
        let [block_width, block_height, bytes] = self.block.map(u64::from);
        let across = u64::from(size[0]).div_ceil(block_width);
        let down = u64::from(size[1]).div_ceil(block_height);
        across
            .checked_mul(down)?
            .checked_mul(bytes)?
            .checked_mul(u64::from(size[2]))
    }
}

#[cfg(test)]
mod tests {
    use super::CompressedFormat;
    use crate::extensions::Extension;

    #[test]
    fn the_table_has_every_format_once() {
        let mut all = Vec::new();
        for &extension in Extension::ALL {
            all.extend(CompressedFormat::of(extension));
        }
        assert_eq!(all.len(), 54);
        for (i, a) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|b| b.gl() != a.gl()));
            assert_eq!(CompressedFormat::from_gl(a.gl()), Some(*a));
        }
        assert_eq!(CompressedFormat::from_gl(0x8058), None, "RGBA8");
        assert_eq!(CompressedFormat::from_gl(0x93BE), None);
        assert_eq!(CompressedFormat::from_gl(0x93DE), None);
    }

    #[test]
    fn image_sizes_count_whole_blocks() {
        let format = |gl: u32| CompressedFormat::from_gl(gl).expect("a format of the table");
        let dxt1 = format(0x83F0);
        assert_eq!(dxt1.image_size([4, 4, 1]), Some(8));
        assert_eq!(dxt1.image_size([5, 5, 1]), Some(32));
        assert_eq!(dxt1.image_size([1, 1, 3]), Some(24));
        assert_eq!(dxt1.image_size([0, 4, 1]), Some(0));
        assert!(dxt1.whole_blocks() && !dxt1.in_3d());
        let astc = format(0x93B5);
        assert_eq!(astc.block(), [8, 5, 16]);
        assert_eq!(astc.image_size([9, 5, 2]), Some(64));
        assert_eq!(format(0x93DD).block(), [12, 12, 16]);
        assert!(!astc.whole_blocks() && astc.in_3d());
        assert_eq!(
            format(0x8E8C).extension(),
            Extension::TextureCompressionBptc
        );
        assert!(format(0x8E8C).in_3d() && format(0x8E8C).whole_blocks());
        assert_eq!(dxt1.image_size([u32::MAX, u32::MAX, u32::MAX]), None);
    }

    #[test]
    fn the_srgb_formats_and_the_order_of_etc() {
        let srgb: Vec<u32> = Extension::ALL
            .iter()
            .flat_map(|&e| CompressedFormat::of(e))
            .filter(|f| f.srgb())
            .map(CompressedFormat::gl)
            .collect();
        // 4 of S3TC, 1 of BPTC, 3 of ETC2, 14 of ASTC.
        assert_eq!(srgb.len(), 22);
        assert!(srgb.contains(&0x8C4C) && srgb.contains(&0x93DD) && !srgb.contains(&0x83F0));
        let etc: Vec<u32> = CompressedFormat::of(Extension::CompressedTextureEtc)
            .iter()
            .map(|f| f.gl())
            .collect();
        assert_eq!(etc.len(), 10);
        assert_eq!(etc[..4], [0x9270, 0x9271, 0x9274, 0x9275]);
    }
}
