//! The textures of WebGL 1 (§5.14.8 and §6.10, ADR 0180 section 6) where
//! they differ from WebGL 2:
//!
//! - `texImage2D` takes the unsized formats only, the internal format is
//!   the format, and `texSubImage2D` takes the format and type of the
//!   image. `WEBGL_depth_texture` and `EXT_sRGB` add formats, which are
//!   sized formats of WebGL 2 for the shared code.
//! - A texture whose base image has a side that is no power of two has no
//!   mipmaps, and a draw samples it as opaque black unless its minifying
//!   filter takes one level and it clamps to the edge (§6.10). The drivers
//!   (OpenGL ES 3.0, OpenGL 4.1) sample such a texture: for the draw, the
//!   unit gets no texture, which the drivers sample as opaque black.
//!
//! Chromium's answers: probe cases `webgl1-teximage`, `webgl1-textures`,
//! `webgl1-npot` and `webgl1-extensions`.

use swb_gpu_ipc::{Command, InternalFormat, SizedFormat, TextureTarget};

use super::context::Context;
use super::formats::TexFormat;
use super::textures::{Image, TextureState, target_index};
use super::webgl1::{Enabled, Extension, NO_ENUM};

const ALPHA: u32 = 0x1906;
const RGB: u32 = 0x1907;
const RGBA: u32 = 0x1908;
const LUMINANCE_ALPHA: u32 = 0x190A;
const DEPTH_COMPONENT: u32 = 0x1902;
const DEPTH_STENCIL: u32 = 0x84F9;
const SRGB_EXT: u32 = 0x8C40;
const SRGB_ALPHA_EXT: u32 = 0x8C42;
const UNSIGNED_BYTE: u32 = 0x1401;
const UNSIGNED_SHORT: u32 = 0x1403;
const UNSIGNED_INT: u32 = 0x1405;
const UNSIGNED_INT_24_8: u32 = 0x84FA;
const TEXTURE_2D: u32 = 0x0DE1;

/// A format and type that are values of WebGL and that no image takes
/// together: the shared code reports `INVALID_OPERATION` for them.
const NO_PAIR: (u32, u32) = (DEPTH_COMPONENT, UNSIGNED_BYTE);

/// True if `format` is a format of `texImage2D` in WebGL 1 (§5.14.8;
/// `WEBGL_depth_texture`, `EXT_sRGB`).
fn image_format_is_valid(enabled: Enabled, format: u32) -> bool {
    match format {
        ALPHA..=LUMINANCE_ALPHA => true,
        DEPTH_COMPONENT | DEPTH_STENCIL => enabled.has(Extension::DepthTexture),
        SRGB_EXT | SRGB_ALPHA_EXT => enabled.has(Extension::Srgb),
        _ => false,
    }
}

/// True if `kind` is a type of `texImage2D` in WebGL 1.
fn image_type_is_valid(enabled: Enabled, kind: u32) -> bool {
    match kind {
        // UNSIGNED_BYTE, UNSIGNED_SHORT_5_6_5, UNSIGNED_SHORT_4_4_4_4,
        // UNSIGNED_SHORT_5_5_5_1.
        UNSIGNED_BYTE | 0x8363 | 0x8033 | 0x8034 => true,
        UNSIGNED_SHORT | UNSIGNED_INT | UNSIGNED_INT_24_8 => enabled.has(Extension::DepthTexture),
        _ => false,
    }
}

/// The arguments of a `texImage2D` call of WebGL 1.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ImageCall {
    /// The internal format, the format and the type.
    pub(crate) formats: (i32, u32, u32),
    /// The call may make an image of a depth format: the target is
    /// `TEXTURE_2D`, the level is 0 and the call has no pixels
    /// (`WEBGL_depth_texture`).
    pub(crate) depth: bool,
}

impl ImageCall {
    /// The call of the form with a size and a view.
    pub(crate) fn new(formats: (i32, u32, u32), target: u32, level: i32, pixels: bool) -> Self {
        Self {
            formats,
            depth: target == TEXTURE_2D && level == 0 && !pixels,
        }
    }
}

/// The internal format, format and type of a `texImage2D` call of WebGL 1
/// for the shared code, which takes those of WebGL 2 and makes its checks
/// in Chromium's order (measured: probe case `webgl1-teximage`):
///
/// - an internal format that WebGL 1 does not have becomes -1
///   (`INVALID_VALUE`), a format or type that it does not have becomes
///   [`NO_ENUM`] (`INVALID_ENUM`);
/// - a format that is not the internal format, a type that the format does
///   not take, and a depth format where the extension does not allow one,
///   become a pair that no image takes (`INVALID_OPERATION`);
/// - the formats of `WEBGL_depth_texture` and `EXT_sRGB` become the sized
///   formats of WebGL 2 that they stand for.
pub(crate) fn image_format(enabled: Enabled, call: ImageCall) -> (i32, u32, u32) {
    let (internal, format, kind) = call.formats;
    // The shared code looks at the internal format first: where the call
    // fails later, it gets one that both versions have.
    let wrong = (RGBA.cast_signed(), NO_PAIR.0, NO_PAIR.1);
    let valid = u32::try_from(internal).is_ok_and(|f| image_format_is_valid(enabled, f));
    if !valid {
        return (-1, format, kind);
    }
    if !image_format_is_valid(enabled, format) {
        return (wrong.0, NO_ENUM, kind);
    }
    if !image_type_is_valid(enabled, kind) {
        return (wrong.0, RGBA, NO_ENUM);
    }
    if internal.cast_unsigned() != format {
        return wrong;
    }
    match (format, kind) {
        (DEPTH_COMPONENT | DEPTH_STENCIL, _) if !call.depth => wrong,
        // DEPTH_COMPONENT16, DEPTH_COMPONENT24, DEPTH24_STENCIL8.
        (DEPTH_COMPONENT, UNSIGNED_SHORT) => (0x81A5, format, kind),
        (DEPTH_COMPONENT, UNSIGNED_INT) => (0x81A6, format, kind),
        (DEPTH_STENCIL, UNSIGNED_INT_24_8) => (0x88F0, format, kind),
        // SRGB8, SRGB8_ALPHA8.
        (SRGB_EXT, UNSIGNED_BYTE) => (0x8C41, RGB, kind),
        (SRGB_ALPHA_EXT, UNSIGNED_BYTE) => (0x8C43, RGBA, kind),
        (DEPTH_COMPONENT | DEPTH_STENCIL | SRGB_EXT | SRGB_ALPHA_EXT, _) => wrong,
        // The other formats take the same types in both versions.
        _ => (internal, format, kind),
    }
}

/// True if `side` is no power of two (0 counts as one).
fn npot(side: u32) -> bool {
    side & side.wrapping_sub(1) != 0
}

/// The texture target and the face of an image target of WebGL 1.
fn image_slot(target: u32) -> Option<(TextureTarget, u32)> {
    match target {
        TEXTURE_2D => Some((TextureTarget::Texture2d, 0)),
        // TEXTURE_CUBE_MAP_POSITIVE_X to TEXTURE_CUBE_MAP_NEGATIVE_Z.
        0x8515..=0x851A => Some((TextureTarget::CubeMap, target - 0x8515)),
        _ => None,
    }
}

impl Context {
    /// WebGL 1 §6.10: an image of a level above 0 has sides that are
    /// powers of two (`INVALID_VALUE`).
    pub(super) fn webgl1_level_is_wrong(&self, level: u32, size: [u32; 3]) -> bool {
        self.webgl1() && level > 0 && (npot(size[0]) || npot(size[1]))
    }

    /// `generateMipmap` of WebGL 1 makes no mipmaps for a base image whose
    /// sides are no powers of two (§5.14.8) and for one of `EXT_sRGB`
    /// (`INVALID_OPERATION`).
    pub(super) fn webgl1_has_no_mipmaps(&self, base: &Image) -> bool {
        let srgb = matches!(
            base.format.internal(),
            Some(InternalFormat::Sized(
                SizedFormat::Srgb8 | SizedFormat::Srgb8Alpha8
            ))
        );
        self.webgl1() && (npot(base.size[0]) || npot(base.size[1]) || srgb)
    }

    /// The image of `target` and `level` of the texture that is bound to
    /// the active unit.
    fn bound_image(&self, target: u32, level: i32) -> Option<Image> {
        let (texture_target, face) = image_slot(target)?;
        let id = self.shadow.textures.bound(texture_target)?;
        let level = u32::try_from(level).ok()?;
        self.shadow.textures.textures.get(&id)?.image(face, level)
    }

    /// The format and type of a `texSubImage2D` call of WebGL 1 for the
    /// shared code, as [`image_format`]. The format of an image of
    /// `EXT_sRGB` is its own (`SRGB_EXT` is not `RGB`), and no call writes
    /// an image of a depth format (`WEBGL_depth_texture`). The type must
    /// be the type of the image (OpenGL ES 2.0.25 §3.7.2), for pixels of a
    /// view and of an image source. Chromium, measured (probe cases
    /// `webgl1-teximage`, `webgl1-textures`, `webgl1-extensions` and
    /// `webgl1-draws`): so for views and `ImageData`; from a canvas with a
    /// 2D context it takes other formats and types, which swb does not.
    pub(crate) fn webgl1_sub_image_format(
        &self,
        target: u32,
        level: i32,
        (format, kind): (u32, u32),
    ) -> (u32, u32) {
        let enabled = self.enabled;
        if !image_format_is_valid(enabled, format) {
            return (NO_ENUM, kind);
        }
        if !image_type_is_valid(enabled, kind) {
            return (format, NO_ENUM);
        }
        let image = self.bound_image(target, level).map(|image| image.format);
        let srgb = |sized: SizedFormat| image == Some(TexFormat::Sized(sized));
        match format {
            SRGB_EXT if srgb(SizedFormat::Srgb8) => (RGB, kind),
            SRGB_ALPHA_EXT if srgb(SizedFormat::Srgb8Alpha8) => (RGBA, kind),
            DEPTH_COMPONENT | DEPTH_STENCIL | SRGB_EXT | SRGB_ALPHA_EXT => NO_PAIR,
            _ if srgb(SizedFormat::Srgb8) || srgb(SizedFormat::Srgb8Alpha8) => NO_PAIR,
            _ if matches!(image, Some(TexFormat::Unsized(_, of)) if of != kind) => NO_PAIR,
            _ => (format, kind),
        }
    }
}

/// True if a draw of WebGL 1 samples `texture` as opaque black though the
/// driver has what it needs to sample it (WebGL 1 §6.10): a side of the
/// base image is no power of two, and the minifying filter reads mipmaps
/// or a wrap mode is not `CLAMP_TO_EDGE`.
fn unrenderable(texture: &TextureState) -> bool {
    const NEAREST: i32 = 0x2600;
    const LINEAR: i32 = 0x2601;
    const CLAMP_TO_EDGE: i32 = 0x812F;
    let Some(base) = texture.image(0, 0) else {
        return false;
    };
    // TEXTURE_MIN_FILTER, TEXTURE_WRAP_S, TEXTURE_WRAP_T.
    let [_, min, wrap_s, wrap_t, ..] = texture.params.ints;
    (npot(base.size[0]) || npot(base.size[1]))
        && (!matches!(min, NEAREST | LINEAR) || wrap_s != CLAMP_TO_EDGE || wrap_t != CLAMP_TO_EDGE)
}

/// The textures that a draw of WebGL 1 does not sample: unit, target and
/// texture.
#[derive(Debug, Default)]
pub(super) struct Hidden(Vec<(u32, TextureTarget, u32)>);

impl Context {
    /// Before the record of a draw with the program `program`: takes the
    /// textures that WebGL 1 samples as opaque black from their units
    /// (the records bind no texture there). Nothing in a WebGL 2 context.
    pub(super) fn webgl1_hide_textures(&mut self, program: u32) -> Hidden {
        let mut hidden = Hidden::default();
        if !self.webgl1() {
            return hidden;
        }
        for (unit, sampler) in self.sampler_units(program) {
            let textures = &self.shadow.textures;
            let texture = textures
                .units
                .get(unit as usize)
                .and_then(|u| u[target_index(sampler.target)]);
            let Some(id) = texture else { continue };
            let entry = (unit, sampler.target, id);
            if textures.textures.get(&id).is_some_and(unrenderable) && !hidden.0.contains(&entry) {
                hidden.0.push(entry);
            }
        }
        for &(unit, target, _) in &hidden.0 {
            self.record(&Command::ActiveTexture { unit });
            self.record(&Command::BindTexture {
                target,
                texture: None,
            });
        }
        hidden
    }

    /// After the record of the draw: binds the textures of `hidden` again
    /// and makes the active unit active.
    pub(super) fn webgl1_show_textures(&mut self, hidden: &Hidden) {
        for &(unit, target, texture) in &hidden.0 {
            self.record(&Command::ActiveTexture { unit });
            self.record(&Command::BindTexture {
                target,
                texture: Some(texture),
            });
        }
        if !hidden.0.is_empty() {
            let unit = self.shadow.textures.active;
            self.record(&Command::ActiveTexture { unit });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNSIGNED_SHORT_5_6_5: u32 = 0x8363;

    fn call(internal: u32, format: u32, kind: u32) -> ImageCall {
        ImageCall::new((internal.cast_signed(), format, kind), TEXTURE_2D, 0, false)
    }

    fn with(extension: Extension) -> Enabled {
        let mut enabled = Enabled::default();
        enabled.set(extension);
        enabled
    }

    /// `texImage2D` of WebGL 1: the formats pass, and what WebGL 1 does not
    /// take becomes what the shared code refuses with Chromium's error.
    #[test]
    fn image_formats_of_webgl1() {
        let none = Enabled::default();
        let same = (RGB.cast_signed(), RGB, UNSIGNED_SHORT_5_6_5);
        assert_eq!(
            image_format(none, call(RGB, RGB, UNSIGNED_SHORT_5_6_5)),
            same
        );
        // RGBA8 as an internal format: INVALID_VALUE.
        assert_eq!(image_format(none, call(0x8058, RGBA, UNSIGNED_BYTE)).0, -1);
        // RED as a format, FLOAT as a type: INVALID_ENUM.
        assert_eq!(
            image_format(none, call(RGBA, 0x1903, UNSIGNED_BYTE)).1,
            NO_ENUM
        );
        assert_eq!(image_format(none, call(RGBA, RGBA, 0x1406)).2, NO_ENUM);
        // The format is not the internal format: INVALID_OPERATION.
        let wrong = (RGBA.cast_signed(), NO_PAIR.0, NO_PAIR.1);
        assert_eq!(image_format(none, call(RGBA, RGB, UNSIGNED_BYTE)), wrong);
    }

    /// The formats of the two texture extensions are sized formats for the
    /// shared code; without the extension they are no formats.
    #[test]
    fn image_formats_of_the_extensions() {
        let none = Enabled::default();
        let depth = with(Extension::DepthTexture);
        let short = call(DEPTH_COMPONENT, DEPTH_COMPONENT, UNSIGNED_SHORT);
        assert_eq!(image_format(none, short).0, -1);
        assert_eq!(
            image_format(depth, short),
            (0x81A5, DEPTH_COMPONENT, UNSIGNED_SHORT)
        );
        let packed = call(DEPTH_STENCIL, DEPTH_STENCIL, UNSIGNED_INT_24_8);
        assert_eq!(image_format(depth, packed).0, 0x88F0);
        // A depth image takes no pixels, no level above 0 and no cube face.
        let wrong = (RGBA.cast_signed(), NO_PAIR.0, NO_PAIR.1);
        let formats = (
            DEPTH_COMPONENT.cast_signed(),
            DEPTH_COMPONENT,
            UNSIGNED_SHORT,
        );
        for call in [
            ImageCall::new(formats, TEXTURE_2D, 0, true),
            ImageCall::new(formats, TEXTURE_2D, 1, false),
            ImageCall::new(formats, 0x8515, 0, false),
        ] {
            assert_eq!(image_format(depth, call), wrong);
        }
        let srgb = with(Extension::Srgb);
        let color = call(SRGB_ALPHA_EXT, SRGB_ALPHA_EXT, UNSIGNED_BYTE);
        assert_eq!(image_format(none, color).0, -1);
        assert_eq!(image_format(srgb, color), (0x8C43, RGBA, UNSIGNED_BYTE));
        let packed = call(SRGB_EXT, SRGB_EXT, UNSIGNED_SHORT_5_6_5);
        assert_eq!(image_format(srgb, packed), wrong);
    }

    #[test]
    fn sides_that_are_no_powers_of_two() {
        for side in [0, 1, 2, 4, 1024, 1 << 31] {
            assert!(!npot(side), "{side}");
        }
        for side in [3, 5, 6, 1023, 1025, u32::MAX] {
            assert!(npot(side), "{side}");
        }
    }
}
