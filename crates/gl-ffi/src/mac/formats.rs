//! The texture formats of OpenGL ES 3.0 that the OpenGL 4.1 core profile
//! does not have, or stores in another way (ADR 0179):
//!
//! - `LUMINANCE`, `ALPHA` and `LUMINANCE_ALPHA` do not exist in the core
//!   profile. The layer stores them as `R8` (the luminance, or the alpha)
//!   and `RG8` (luminance, alpha), and sets the texture's swizzle so that
//!   a sampler gets the values of OpenGL ES 3.0.6 Table 3.24 (luminance in
//!   the three color channels, alpha 1 without an alpha channel, color 0
//!   for `ALPHA`).
//! - An unsized internal format (`RGB`, `RGBA`) has the effective sized
//!   format of OpenGL ES 3.0.6 Table 3.3, by the type of the data
//!   (`RGB565`, `RGBA4`, `RGB5_A1`, `RGB8`, `RGBA8`). A desktop driver
//!   chooses on its own otherwise (Apple's two renderers choose
//!   differently).
//!
//! The layer keeps no state per texture: each `glTexImage2D` and
//! `glTexImage3D` sets the swizzle of the bound texture for the format
//! that it gets. So a texture whose levels were given with different
//! formats has the swizzle of the last one; such a texture is not complete
//! in OpenGL ES (§3.8.13), and the browser does not sample it.

use crate::consts::{
    GL_ALPHA, GL_LUMINANCE, GL_LUMINANCE_ALPHA, GL_RED, GL_RG, GL_RGB, GL_RGB8, GL_RGBA, GL_RGBA8,
    GL_UNSIGNED_SHORT_4_4_4_4, GL_UNSIGNED_SHORT_5_5_5_1, GL_UNSIGNED_SHORT_5_6_5,
};
use crate::loader::GlFunctions;
use crate::mac::consts::{
    GL_BLUE, GL_GREEN, GL_ONE, GL_R8, GL_RG8, GL_RGB5_A1, GL_RGB565, GL_RGBA4,
    GL_TEXTURE_SWIZZLE_R, GL_ZERO,
};

/// `GL_TEXTURE_CUBE_MAP` and the first and last of its face targets.
const GL_TEXTURE_CUBE_MAP: u32 = 0x8513;
const GL_TEXTURE_CUBE_MAP_POSITIVE_X: u32 = 0x8515;
const GL_TEXTURE_CUBE_MAP_NEGATIVE_Z: u32 = 0x851A;

/// The internal format that the driver gets for the internal format
/// `internal` of an upload of the type `kind`.
pub(super) fn internal_format(internal: u32, kind: u32) -> u32 {
    match (internal, kind) {
        (GL_LUMINANCE | GL_ALPHA, _) => GL_R8,
        (GL_LUMINANCE_ALPHA, _) => GL_RG8,
        (GL_RGB, GL_UNSIGNED_SHORT_5_6_5) => GL_RGB565,
        (GL_RGB, _) => GL_RGB8,
        (GL_RGBA, GL_UNSIGNED_SHORT_4_4_4_4) => GL_RGBA4,
        (GL_RGBA, GL_UNSIGNED_SHORT_5_5_5_1) => GL_RGB5_A1,
        (GL_RGBA, _) => GL_RGBA8,
        _ => internal,
    }
}

/// The format of the data that the driver gets for the format `format`:
/// the same number of components in the same order.
pub(super) fn data_format(format: u32) -> u32 {
    match format {
        GL_LUMINANCE | GL_ALPHA => GL_RED,
        GL_LUMINANCE_ALPHA => GL_RG,
        _ => format,
    }
}

/// The swizzle (red, green, blue, alpha) of a texture whose image has the
/// internal format `internal` of the page.
fn swizzle(internal: u32) -> [u32; 4] {
    match internal {
        GL_LUMINANCE => [GL_RED, GL_RED, GL_RED, GL_ONE],
        GL_ALPHA => [GL_ZERO, GL_ZERO, GL_ZERO, GL_RED],
        GL_LUMINANCE_ALPHA => [GL_RED, GL_RED, GL_RED, GL_GREEN],
        _ => [GL_RED, GL_GREEN, GL_BLUE, GL_ALPHA],
    }
}

/// Sets the swizzle of the texture bound to the target of the image
/// target `target`, for an image of the page's internal format `internal`.
pub(super) fn set_swizzle(gl: &GlFunctions, target: u32, internal: u32) {
    let target = match target {
        GL_TEXTURE_CUBE_MAP_POSITIVE_X..=GL_TEXTURE_CUBE_MAP_NEGATIVE_Z => GL_TEXTURE_CUBE_MAP,
        other => other,
    };
    for (channel, source) in (GL_TEXTURE_SWIZZLE_R..).zip(swizzle(internal)) {
        // SAFETY: values only (the four swizzle parameters are consecutive
        // enums, OpenGL 4.1 §3.8.15); a wrong target is an error flag.
        unsafe { (gl.tex_parameteri)(target, channel, source as i32) };
    }
}

#[cfg(test)]
mod tests {
    use super::{data_format, internal_format, swizzle};
    use crate::consts::{
        GL_ALPHA, GL_FLOAT, GL_LUMINANCE, GL_LUMINANCE_ALPHA, GL_RED, GL_RG, GL_RGB, GL_RGB8,
        GL_RGBA, GL_RGBA8, GL_UNSIGNED_BYTE, GL_UNSIGNED_SHORT_4_4_4_4, GL_UNSIGNED_SHORT_5_5_5_1,
        GL_UNSIGNED_SHORT_5_6_5,
    };
    use crate::mac::consts::{GL_ONE, GL_R8, GL_RG8, GL_RGB5_A1, GL_RGB565, GL_RGBA4, GL_ZERO};

    #[test]
    fn unsized_formats_get_the_effective_format() {
        assert_eq!(internal_format(GL_RGB, GL_UNSIGNED_BYTE), GL_RGB8);
        assert_eq!(internal_format(GL_RGB, GL_UNSIGNED_SHORT_5_6_5), GL_RGB565);
        assert_eq!(internal_format(GL_RGBA, GL_UNSIGNED_BYTE), GL_RGBA8);
        assert_eq!(
            internal_format(GL_RGBA, GL_UNSIGNED_SHORT_4_4_4_4),
            GL_RGBA4
        );
        assert_eq!(
            internal_format(GL_RGBA, GL_UNSIGNED_SHORT_5_5_5_1),
            GL_RGB5_A1
        );
        // A sized format stays.
        assert_eq!(internal_format(0x881A, GL_FLOAT), 0x881A, "RGBA16F");
        assert_eq!(internal_format(GL_RGB565, GL_UNSIGNED_BYTE), GL_RGB565);
    }

    #[test]
    fn luminance_and_alpha_are_red_and_green() {
        assert_eq!(internal_format(GL_LUMINANCE, GL_UNSIGNED_BYTE), GL_R8);
        assert_eq!(internal_format(GL_ALPHA, GL_UNSIGNED_BYTE), GL_R8);
        assert_eq!(
            internal_format(GL_LUMINANCE_ALPHA, GL_UNSIGNED_BYTE),
            GL_RG8
        );
        assert_eq!(data_format(GL_LUMINANCE), GL_RED);
        assert_eq!(data_format(GL_ALPHA), GL_RED);
        assert_eq!(data_format(GL_LUMINANCE_ALPHA), GL_RG);
        assert_eq!(data_format(GL_RGBA), GL_RGBA);
        assert_eq!(swizzle(GL_LUMINANCE), [GL_RED, GL_RED, GL_RED, GL_ONE]);
        assert_eq!(swizzle(GL_ALPHA), [GL_ZERO, GL_ZERO, GL_ZERO, GL_RED]);
        assert_eq!(swizzle(GL_RGBA)[3], GL_ALPHA);
        assert_eq!(swizzle(GL_RGB8)[0], GL_RED);
    }
}
