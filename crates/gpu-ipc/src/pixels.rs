//! The bytes of a pixel transfer in client memory, by OpenGL ES 3.0.6
//! §3.7.2 (unpacking, equations 3.12 and 3.13, the `UNPACK_IMAGE_HEIGHT` and
//! `UNPACK_SKIP_IMAGES` rules of `TexImage3D`; `ReadPixels` packs by the
//! same rules, §4.3.2). The browser's validation uses these functions to
//! check that a view has enough bytes. `swb-gl-ffi` keeps its own copy of
//! the rule for the sizes of its `unsafe` calls (ADR 0060 section 8), and a
//! test of `swb-gpu` compares the two.

use crate::command::PixelStore;
use crate::enums::{PixelFormat, PixelType};

const RED: u32 = PixelFormat::Red.gl();
const RG: u32 = PixelFormat::Rg.gl();
const RGB: u32 = PixelFormat::Rgb.gl();
const RGBA: u32 = PixelFormat::Rgba.gl();
const ALPHA: u32 = PixelFormat::Alpha.gl();
const LUMINANCE: u32 = PixelFormat::Luminance.gl();
const LUMINANCE_ALPHA: u32 = PixelFormat::LuminanceAlpha.gl();
const RED_INTEGER: u32 = PixelFormat::RedInteger.gl();
const RG_INTEGER: u32 = PixelFormat::RgInteger.gl();
const RGB_INTEGER: u32 = PixelFormat::RgbInteger.gl();
const RGBA_INTEGER: u32 = PixelFormat::RgbaInteger.gl();
const DEPTH_COMPONENT: u32 = PixelFormat::DepthComponent.gl();
const DEPTH_STENCIL: u32 = PixelFormat::DepthStencil.gl();
const BYTE: u32 = PixelType::Byte.gl();
const UNSIGNED_BYTE: u32 = PixelType::UnsignedByte.gl();
const SHORT: u32 = PixelType::Short.gl();
const UNSIGNED_SHORT: u32 = PixelType::UnsignedShort.gl();
const INT: u32 = PixelType::Int.gl();
const UNSIGNED_INT: u32 = PixelType::UnsignedInt.gl();
const FLOAT: u32 = PixelType::Float.gl();
const HALF_FLOAT: u32 = PixelType::HalfFloat.gl();
const UNSIGNED_SHORT_4_4_4_4: u32 = PixelType::UnsignedShort4444.gl();
const UNSIGNED_SHORT_5_5_5_1: u32 = PixelType::UnsignedShort5551.gl();
const UNSIGNED_SHORT_5_6_5: u32 = PixelType::UnsignedShort565.gl();
const UNSIGNED_INT_2_10_10_10_REV: u32 = PixelType::UnsignedInt2101010Rev.gl();
const UNSIGNED_INT_24_8: u32 = PixelType::UnsignedInt248.gl();
const UNSIGNED_INT_10F_11F_11F_REV: u32 = PixelType::UnsignedInt10f11f11fRev.gl();
const UNSIGNED_INT_5_9_9_9_REV: u32 = PixelType::UnsignedInt5999Rev.gl();
const FLOAT_32_UNSIGNED_INT_24_8_REV: u32 = PixelType::Float32UnsignedInt248Rev.gl();

/// The bytes of one pixel group of `format` and `kind` (OpenGL ES 3.0.6
/// Tables 3.4 to 3.6): the components times the bytes of the type, or the
/// size of a packed type. `None` for a format or type outside OpenGL ES
/// 3.0.
pub fn group_size(format: u32, kind: u32) -> Option<u64> {
    let packed = match kind {
        UNSIGNED_SHORT_5_6_5 | UNSIGNED_SHORT_4_4_4_4 | UNSIGNED_SHORT_5_5_5_1 => Some(2),
        UNSIGNED_INT_2_10_10_10_REV
        | UNSIGNED_INT_10F_11F_11F_REV
        | UNSIGNED_INT_5_9_9_9_REV
        | UNSIGNED_INT_24_8 => Some(4),
        FLOAT_32_UNSIGNED_INT_24_8_REV => Some(8),
        _ => None,
    };
    let components = match format {
        RED | RED_INTEGER | DEPTH_COMPONENT | LUMINANCE | ALPHA => 1,
        RG | RG_INTEGER | DEPTH_STENCIL | LUMINANCE_ALPHA => 2,
        RGB | RGB_INTEGER => 3,
        RGBA | RGBA_INTEGER => 4,
        _ => return None,
    };
    if packed.is_some() {
        return packed;
    }
    let element = match kind {
        UNSIGNED_BYTE | BYTE => 1,
        UNSIGNED_SHORT | SHORT | HALF_FLOAT => 2,
        UNSIGNED_INT | INT | FLOAT => 4,
        _ => return None,
    };
    Some(components * element)
}

/// The row stride and image stride of a transfer of `size` with the pixel
/// store `store` (OpenGL ES 3.0.6 §3.7.2: rows padded to the alignment,
/// `*_ROW_LENGTH` and `UNPACK_IMAGE_HEIGHT` for 0 the width and height).
pub fn strides(group: u64, size: [u32; 3], store: &PixelStore) -> Option<(u64, u64)> {
    let row = if store.row_length > 0 {
        u64::from(store.row_length)
    } else {
        u64::from(size[0])
    };
    let stride = row
        .checked_mul(group)?
        .checked_next_multiple_of(u64::from(store.alignment))?;
    let rows = if store.image_height > 0 {
        u64::from(store.image_height)
    } else {
        u64::from(size[1])
    };
    Some((stride, stride.checked_mul(rows)?))
}

/// The bytes that a transfer of `size` groups of `group` bytes reads or
/// writes with the pixel store `store`, from the start of the data to the
/// end of the last group (OpenGL ES 3.0.6 §3.7.2). 0 when a side is 0;
/// `None` when the size does not fit in a `u64`.
pub fn transfer_size(group: u64, size: [u32; 3], store: &PixelStore) -> Option<u64> {
    let [width, height, depth] = size.map(u64::from);
    if width == 0 || height == 0 || depth == 0 {
        return Some(0);
    }
    let (stride, image) = strides(group, size, store)?;
    let terms = [
        u64::from(store.skip_pixels).checked_mul(group)?,
        u64::from(store.skip_rows).checked_mul(stride)?,
        u64::from(store.skip_images).checked_mul(image)?,
        (depth - 1).checked_mul(image)?,
        (height - 1).checked_mul(stride)?,
        width.checked_mul(group)?,
    ];
    terms
        .iter()
        .try_fold(0u64, |total, &t| total.checked_add(t))
}
