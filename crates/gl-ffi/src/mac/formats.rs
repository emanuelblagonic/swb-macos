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
//! that it gets, and a `glTexStorage2D` or `glTexStorage3D` that gave the
//! texture its storage sets the swizzle of a sized format (its formats
//! are all sized). So a texture whose levels were given with different
//! formats has the swizzle of the last one; such a texture is not complete
//! in OpenGL ES (§3.8.13), and the browser does not sample it.
//!
//! A copy from the read framebuffer (`glCopyTexSubImage2D`,
//! `glCopyTexSubImage3D`) into an `ALPHA` or `LUMINANCE_ALPHA` texture
//! must store the alpha of the framebuffer (OpenGL ES 3.0.6 Table 3.15),
//! but the driver copies red, or red and green, into the `R8` or `RG8`
//! texture. For those textures (known by the alpha of their swizzle) the
//! layer does the copy itself: it reads the rows as RGBA bytes and uploads
//! the channels that the format keeps. A `LUMINANCE` texture keeps red,
//! which the driver's copy gives.

use crate::Error;
use crate::consts::{
    GL_ALPHA, GL_LUMINANCE, GL_LUMINANCE_ALPHA, GL_RED, GL_RG, GL_RGB, GL_RGB8, GL_RGBA, GL_RGBA8,
    GL_UNSIGNED_SHORT_4_4_4_4, GL_UNSIGNED_SHORT_5_5_5_1, GL_UNSIGNED_SHORT_5_6_5,
};
use crate::consts::{GL_TEXTURE_2D, GL_UNSIGNED_BYTE};
use crate::context::GlContext;
use crate::data::{Bytes, BytesMut};
use crate::loader::GlFunctions;
use crate::mac::consts::{
    GL_BLUE, GL_GREEN, GL_ONE, GL_R8, GL_RG8, GL_RGB5_A1, GL_RGB565, GL_RGBA4,
    GL_TEXTURE_IMMUTABLE_FORMAT, GL_TEXTURE_SWIZZLE_A, GL_TEXTURE_SWIZZLE_R, GL_ZERO,
};
use crate::pixels::PixelLayout;

/// The most bytes that a copy into an `ALPHA` or `LUMINANCE_ALPHA`
/// texture reads at once (whole rows; at least one row).
const COPY_BAND_BYTES: u32 = 4 << 20;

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

/// The target of the texture that the image target `target` belongs to.
fn texture_target(target: u32) -> u32 {
    match target {
        GL_TEXTURE_CUBE_MAP_POSITIVE_X..=GL_TEXTURE_CUBE_MAP_NEGATIVE_Z => GL_TEXTURE_CUBE_MAP,
        other => other,
    }
}

/// The bytes of an `ALPHA` (`green`: false) or `LUMINANCE_ALPHA` image
/// from RGBA bytes: alpha, or red and alpha, of each pixel.
fn alpha_channels(rgba: &[u8], green: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len() / 2);
    for &[red, _, _, alpha] in rgba.as_chunks::<4>().0 {
        if green {
            out.push(red);
        }
        out.push(alpha);
    }
    out
}

/// Sets the swizzle of the texture bound to the target of the image
/// target `target`, for an image of the page's internal format `internal`.
pub(super) fn set_swizzle(gl: &GlFunctions, target: u32, internal: u32) {
    let target = texture_target(target);
    for (channel, source) in (GL_TEXTURE_SWIZZLE_R..).zip(swizzle(internal)) {
        // SAFETY: values only (the four swizzle parameters are consecutive
        // enums, OpenGL 4.1 §3.8.15); a wrong target is an error flag.
        unsafe { (gl.tex_parameteri)(target, channel, source as i32) };
    }
}

impl GlContext {
    /// After a `glTexStorage2D` or `glTexStorage3D` of the texture bound to
    /// `target`: if the texture has the storage (the call can fail, and
    /// then the texture keeps its images), its images have a sized format
    /// now, so the swizzle of an earlier `LUMINANCE` or `ALPHA` image goes.
    pub(super) fn storage_swizzle(&self, gl: &GlFunctions, target: u32) {
        let mut immutable = 0;
        // SAFETY: the query gives one integer; a wrong target is an error
        // flag and leaves the 0.
        unsafe {
            (self.display.api.mac.get_tex_parameteriv)(
                target,
                GL_TEXTURE_IMMUTABLE_FORMAT,
                &raw mut immutable,
            );
        }
        if immutable != 0 {
            set_swizzle(gl, target, GL_RGBA8);
        }
    }

    /// The copy of `glCopyTexSubImage2D` or `glCopyTexSubImage3D` (`offset`
    /// with the layer or slice) into the texture bound to `target`, if it
    /// is an `ALPHA` or a `LUMINANCE_ALPHA` texture; see the module docs.
    /// `false` for every other texture: the driver's copy is right.
    pub(super) fn copy_with_alpha(
        &mut self,
        target: u32,
        level: i32,
        offset: [i32; 3],
        source: [i32; 2],
        size: [u32; 2],
    ) -> Result<bool, Error> {
        let mut alpha = 0;
        // SAFETY: the query gives one integer; a wrong target is an error
        // flag and leaves the 0.
        unsafe {
            (self.display.api.mac.get_tex_parameteriv)(
                texture_target(target),
                GL_TEXTURE_SWIZZLE_A,
                &raw mut alpha,
            );
        }
        let (format, green) = match alpha as u32 {
            GL_RED => (GL_ALPHA, false),
            GL_GREEN => (GL_LUMINANCE_ALPHA, true),
            _ => return Ok(false),
        };
        let [width, height] = size;
        if width == 0 || height == 0 {
            // Nothing to store: the driver's copy only checks the call.
            return Ok(false);
        }
        let row = width.checked_mul(4).ok_or(Error::Refused("a copy size"))?;
        let band = (COPY_BAND_BYTES / row).clamp(1, height);
        let mut rgba = vec![0u8; row as usize * band as usize];
        let layered = !matches!(texture_target(target), GL_TEXTURE_CUBE_MAP | GL_TEXTURE_2D);
        let mut done = 0;
        while done < height {
            let rows = band.min(height - done);
            let bytes = &mut rgba[..row as usize * rows as usize];
            let y = source[1].saturating_add(done as i32);
            self.read_pixels(
                source[0],
                y,
                width,
                rows,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                &PixelLayout::TIGHT,
                BytesMut::Slice(bytes),
            )?;
            let data = alpha_channels(bytes, green);
            let at = [offset[0], offset[1].saturating_add(done as i32)];
            if layered {
                self.tex_sub_image_3d(
                    target,
                    level,
                    [at[0], at[1], offset[2]],
                    [width, rows, 1],
                    format,
                    GL_UNSIGNED_BYTE,
                    &PixelLayout::TIGHT,
                    Bytes::Slice(&data),
                )?;
            } else {
                self.tex_sub_image_2d(
                    target,
                    level,
                    at,
                    [width, rows],
                    format,
                    GL_UNSIGNED_BYTE,
                    &PixelLayout::TIGHT,
                    Bytes::Slice(&data),
                )?;
            }
            done += rows;
        }
        Ok(true)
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
    fn an_alpha_copy_keeps_alpha_and_a_luminance_alpha_copy_red_and_alpha() {
        let rgba = [1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(super::alpha_channels(&rgba, false), [4, 8]);
        assert_eq!(super::alpha_channels(&rgba, true), [1, 4, 5, 8]);
    }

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
