//! The number of bytes that a pixel transfer reads or writes in client
//! memory, by OpenGL ES 3.0.6 §3.7.2 (unpacking, equations 3.12 and 3.13,
//! the `UNPACK_IMAGE_HEIGHT` and `UNPACK_SKIP_IMAGES` rules of `TexImage3D`)
//! and §4.3.2 (`ReadPixels` packs with the same rules and the `PACK_`
//! parameters). The safe layer gives the driver a slice only when it has at
//! least this many bytes, with the layout that the layer itself sets.

use crate::Error;
use crate::consts::{
    GL_ALPHA, GL_BYTE, GL_DEPTH_COMPONENT, GL_DEPTH_STENCIL, GL_FLOAT,
    GL_FLOAT_32_UNSIGNED_INT_24_8_REV, GL_HALF_FLOAT, GL_INT, GL_LUMINANCE, GL_LUMINANCE_ALPHA,
    GL_RED, GL_RED_INTEGER, GL_RG, GL_RG_INTEGER, GL_RGB, GL_RGB_INTEGER, GL_RGBA, GL_RGBA_INTEGER,
    GL_SHORT, GL_UNSIGNED_BYTE, GL_UNSIGNED_INT, GL_UNSIGNED_INT_2_10_10_10_REV,
    GL_UNSIGNED_INT_5_9_9_9_REV, GL_UNSIGNED_INT_10F_11F_11F_REV, GL_UNSIGNED_INT_24_8,
    GL_UNSIGNED_SHORT, GL_UNSIGNED_SHORT_4_4_4_4, GL_UNSIGNED_SHORT_5_5_5_1,
    GL_UNSIGNED_SHORT_5_6_5,
};

/// The pixel storage parameters of one transfer (OpenGL ES 3.0.6 Table
/// 3.1 for unpacking, Table 4.4 for packing). The layer sets them in the
/// driver before the transfer; packing has no image height or image skips
/// (they must be 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelLayout {
    /// `*_ALIGNMENT`: 1, 2, 4 or 8.
    pub alignment: u32,
    /// `*_ROW_LENGTH`: groups per row; 0 for the width.
    pub row_length: u32,
    /// `UNPACK_IMAGE_HEIGHT`: rows per image; 0 for the height.
    pub image_height: u32,
    /// `*_SKIP_PIXELS`.
    pub skip_pixels: u32,
    /// `*_SKIP_ROWS`.
    pub skip_rows: u32,
    /// `UNPACK_SKIP_IMAGES`.
    pub skip_images: u32,
}

impl PixelLayout {
    /// Rows without padding and no skips (alignment 1).
    pub const TIGHT: PixelLayout = PixelLayout {
        alignment: 1,
        row_length: 0,
        image_height: 0,
        skip_pixels: 0,
        skip_rows: 0,
        skip_images: 0,
    };

    /// The initial state of the driver (alignment 4, the rest 0).
    pub(crate) const INITIAL: PixelLayout = PixelLayout {
        alignment: 4,
        ..PixelLayout::TIGHT
    };

    /// Refuses values that `glPixelStorei` would refuse (Table 3.1: the
    /// alignment 1, 2, 4 or 8; the others at least 0, and at most
    /// `i32::MAX`, the type of `glPixelStorei`), so that the driver always
    /// takes them and its state matches the layer's.
    pub(crate) fn check(&self) -> Result<(), Error> {
        let values = [
            self.row_length,
            self.image_height,
            self.skip_pixels,
            self.skip_rows,
            self.skip_images,
        ];
        if !matches!(self.alignment, 1 | 2 | 4 | 8) || values.iter().any(|&v| v > i32::MAX as u32) {
            return Err(Error::Refused("pixel storage parameter"));
        }
        Ok(())
    }
}

/// The bytes of one group (one pixel) of `format` and `kind` (OpenGL ES
/// 3.0.6 Tables 3.4 to 3.6): the components times the bytes of the type, or
/// the size of a packed type. `None` for a format or type outside OpenGL ES
/// 3.0, which the layer refuses.
pub fn group_size(format: u32, kind: u32) -> Option<u64> {
    let packed = match kind {
        GL_UNSIGNED_SHORT_5_6_5 | GL_UNSIGNED_SHORT_4_4_4_4 | GL_UNSIGNED_SHORT_5_5_5_1 => Some(2),
        GL_UNSIGNED_INT_2_10_10_10_REV
        | GL_UNSIGNED_INT_10F_11F_11F_REV
        | GL_UNSIGNED_INT_5_9_9_9_REV
        | GL_UNSIGNED_INT_24_8 => Some(4),
        GL_FLOAT_32_UNSIGNED_INT_24_8_REV => Some(8),
        _ => None,
    };
    let components = match format {
        GL_RED | GL_RED_INTEGER | GL_DEPTH_COMPONENT | GL_LUMINANCE | GL_ALPHA => 1,
        GL_RG | GL_RG_INTEGER | GL_LUMINANCE_ALPHA | GL_DEPTH_STENCIL => 2,
        GL_RGB | GL_RGB_INTEGER => 3,
        GL_RGBA | GL_RGBA_INTEGER => 4,
        _ => return None,
    };
    if packed.is_some() {
        return packed;
    }
    let element = match kind {
        GL_UNSIGNED_BYTE | GL_BYTE => 1,
        GL_UNSIGNED_SHORT | GL_SHORT | GL_HALF_FLOAT => 2,
        GL_UNSIGNED_INT | GL_INT | GL_FLOAT => 4,
        _ => return None,
    };
    Some(components * element)
}

/// The bytes from the start of the data to the end of the last group that
/// a transfer of `width` x `height` x `depth` groups reads or writes, with
/// the skips. 0 when a side is 0 (nothing is transferred).
///
/// Row stride: equation 3.13, `k = a * ceil(s * n * l / a)` bytes, which is
/// `n * l * s` when `s >= a` (all sizes are powers of two), so the stride is
/// the row's bytes rounded up to the alignment. The last row of the last
/// image is not padded (§3.7.2.1: `width` groups are read, then the pointer
/// advances).
pub fn transfer_size(
    format: u32,
    kind: u32,
    size: [u32; 3],
    layout: &PixelLayout,
) -> Result<u64, Error> {
    Ok(transfer_extent(format, kind, size, layout)?.needed)
}

/// The bytes of a transfer, for one that goes through a pixel buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Extent {
    /// [`transfer_size`].
    pub(crate) needed: u64,
    /// The bytes before the first group of the last row of the last image.
    pub(crate) last_row: u64,
    /// `needed` if the last row were as long as its stride.
    pub(crate) padded: u64,
}

/// [`transfer_size`] with the place of the last row ([`Extent`]).
pub(crate) fn transfer_extent(
    format: u32,
    kind: u32,
    size: [u32; 3],
    layout: &PixelLayout,
) -> Result<Extent, Error> {
    layout.check()?;
    let group = group_size(format, kind).ok_or(Error::Refused("pixel format or type"))?;
    let [width, height, depth] = size.map(u64::from);
    if width == 0 || height == 0 || depth == 0 {
        return Ok(Extent {
            needed: 0,
            last_row: 0,
            padded: 0,
        });
    }
    let row_groups = if layout.row_length > 0 {
        u64::from(layout.row_length)
    } else {
        width
    };
    let alignment = u64::from(layout.alignment);
    let stride = row_groups
        .checked_mul(group)
        .and_then(|bytes| bytes.checked_next_multiple_of(alignment))
        .ok_or(Error::Refused("pixel transfer size"))?;
    let image_rows = if layout.image_height > 0 {
        u64::from(layout.image_height)
    } else {
        height
    };
    let image = stride
        .checked_mul(image_rows)
        .ok_or(Error::Refused("pixel transfer size"))?;
    let terms = [
        u64::from(layout.skip_pixels).checked_mul(group),
        u64::from(layout.skip_rows).checked_mul(stride),
        u64::from(layout.skip_images).checked_mul(image),
        (depth - 1).checked_mul(image),
        (height - 1).checked_mul(stride),
    ];
    let mut last_row: u64 = 0;
    for term in terms {
        last_row = term
            .and_then(|t| last_row.checked_add(t))
            .ok_or(Error::Refused("pixel transfer size"))?;
    }
    let end = |row: Option<u64>| {
        row.and_then(|bytes| last_row.checked_add(bytes))
            .ok_or(Error::Refused("pixel transfer size"))
    };
    Ok(Extent {
        needed: end(width.checked_mul(group))?,
        last_row,
        padded: end(Some(stride))?,
    })
}

#[cfg(test)]
mod tests {
    use super::{PixelLayout, group_size, transfer_size};
    use crate::consts::{
        GL_DEPTH_STENCIL, GL_FLOAT, GL_FLOAT_32_UNSIGNED_INT_24_8_REV, GL_RGB, GL_RGBA,
        GL_UNSIGNED_BYTE, GL_UNSIGNED_SHORT_5_6_5,
    };

    fn layout(alignment: u32) -> PixelLayout {
        PixelLayout {
            alignment,
            ..PixelLayout::TIGHT
        }
    }

    #[test]
    fn groups() {
        assert_eq!(group_size(GL_RGBA, GL_UNSIGNED_BYTE), Some(4));
        assert_eq!(group_size(GL_RGB, GL_FLOAT), Some(12));
        assert_eq!(group_size(GL_RGB, GL_UNSIGNED_SHORT_5_6_5), Some(2));
        assert_eq!(
            group_size(GL_DEPTH_STENCIL, GL_FLOAT_32_UNSIGNED_INT_24_8_REV),
            Some(8)
        );
        assert_eq!(group_size(0x1234, GL_UNSIGNED_BYTE), None);
        assert_eq!(group_size(GL_RGBA, 0x1234), None);
    }

    #[test]
    fn rows_are_padded_to_the_alignment_but_the_last_row_is_not() {
        // 3 RGB bytes a pixel, 5 pixels: 15 bytes a row, 16 with alignment 4.
        let size = |a| transfer_size(GL_RGB, GL_UNSIGNED_BYTE, [5, 3, 1], &layout(a));
        assert_eq!(size(1).ok(), Some(45));
        assert_eq!(size(4).ok(), Some(16 * 2 + 15));
        assert_eq!(size(8).ok(), Some(16 * 2 + 15));
        assert!(size(3).is_err());
    }

    #[test]
    fn skips_row_length_and_images() {
        let layout = PixelLayout {
            alignment: 4,
            row_length: 10,
            image_height: 6,
            skip_pixels: 2,
            skip_rows: 1,
            skip_images: 1,
        };
        // RGBA bytes: stride 40, image 240.
        let size = transfer_size(GL_RGBA, GL_UNSIGNED_BYTE, [4, 3, 2], &layout).ok();
        assert_eq!(size, Some(2 * 4 + 40 + 240 + 240 + 2 * 40 + 4 * 4));
    }

    #[test]
    fn empty_and_huge_transfers() {
        let tight = PixelLayout::TIGHT;
        assert_eq!(
            transfer_size(GL_RGBA, GL_UNSIGNED_BYTE, [0, 9, 9], &tight).ok(),
            Some(0)
        );
        // 2^32 x 2^32 x 2 RGBA float pixels: 2^71 bytes, more than u64.
        let max = u32::MAX;
        assert!(transfer_size(GL_RGBA, GL_FLOAT, [max, max, 2], &tight).is_err());
        assert_eq!(
            transfer_size(GL_RGBA, GL_FLOAT, [max, 1, 1], &tight).ok(),
            Some(u64::from(max) * 16)
        );
        let skips = PixelLayout {
            skip_images: i32::MAX as u32,
            image_height: i32::MAX as u32,
            row_length: i32::MAX as u32,
            ..PixelLayout::TIGHT
        };
        assert!(transfer_size(GL_RGBA, GL_FLOAT, [max, max, max], &skips).is_err());
        let negative = PixelLayout {
            skip_rows: u32::MAX,
            ..PixelLayout::TIGHT
        };
        assert!(transfer_size(GL_RGBA, GL_UNSIGNED_BYTE, [1, 1, 1], &negative).is_err());
    }
}
