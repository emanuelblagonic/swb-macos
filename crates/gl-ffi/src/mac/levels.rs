//! The mipmap levels of a texture on Apple's driver (ADR 0181 section 6).
//! Two faults of the driver, measured on its two renderers (the driver
//! tests `levels`):
//!
//! - `glGenerateMipmap` of the accelerated renderer does not follow
//!   `TEXTURE_BASE_LEVEL` and `TEXTURE_MAX_LEVEL`: it derives every level
//!   of the texture from level 0, and writes zeros when level 0 has no
//!   image. OpenGL ES 3.0.6 §3.8.14 replaces the levels from the base
//!   level + 1 to the last level of the range only, from the base level.
//!   The software renderer follows the range, but leaves the texture
//!   incomplete when the levels below the base level have no images.
//!   When the range is not the whole chain of the texture, the layer
//!   generates the levels itself: it copies the base level into level 0
//!   of a texture of its own, has the driver generate the mipmaps of that
//!   texture (which the driver does right), and copies the levels back.
//!   The copies go through a framebuffer of the layer
//!   (`glCopyTexSubImage2D`, `glCopyTexSubImage3D`): the driver copies
//!   between its own images, and no pixel passes through memory.
//! - An image that a texture gets at a level below its base level can
//!   leave the texture incomplete for the samplers until the base level is
//!   set again. After such an image the layer sets the base level again.

use std::ffi::c_void;
use std::ops::RangeInclusive;

use super::mac::texture_target;
use super::{delete, generate};
use crate::consts::{
    GL_COLOR_ATTACHMENT0, GL_FRAMEBUFFER_COMPLETE, GL_READ_FRAMEBUFFER, GL_RGB8, GL_RGBA, GL_RGBA8,
    GL_TEXTURE_2D, GL_TEXTURE_2D_ARRAY, GL_TEXTURE_3D, GL_UNSIGNED_BYTE,
};
use crate::context::GlContext;
use crate::loader::GlFunctions;
use crate::mac::consts::{
    GL_R8, GL_R11F_G11F_B10F, GL_R16F, GL_R32F, GL_READ_FRAMEBUFFER_BINDING, GL_RG8, GL_RG16F,
    GL_RG32F, GL_RGB5_A1, GL_RGB10_A2, GL_RGB565, GL_RGBA4, GL_RGBA16F, GL_RGBA32F,
    GL_SRGB8_ALPHA8, GL_TEXTURE_BASE_LEVEL, GL_TEXTURE_BINDING_2D, GL_TEXTURE_BINDING_2D_ARRAY,
    GL_TEXTURE_BINDING_3D, GL_TEXTURE_BINDING_CUBE_MAP, GL_TEXTURE_CUBE_MAP,
    GL_TEXTURE_CUBE_MAP_NEGATIVE_Z, GL_TEXTURE_CUBE_MAP_POSITIVE_X, GL_TEXTURE_DEPTH,
    GL_TEXTURE_HEIGHT, GL_TEXTURE_IMMUTABLE_FORMAT, GL_TEXTURE_INTERNAL_FORMAT,
    GL_TEXTURE_MAX_LEVEL, GL_TEXTURE_WIDTH,
};

/// The highest level that an image of the driver can have (a side of
/// 16384 pixels, `MAX_TEXTURE_SIZE` of both renderers): the driver
/// answers a query of a higher level with an error.
const LAST_LEVEL: i32 = 14;

/// The levels of the texture bound to a target that
/// `glGenerateMipmap` derives, when the driver cannot do it.
struct Range {
    /// The target of the texture.
    target: u32,
    /// The targets of its images: the six faces of a cube map, else the
    /// target itself.
    faces: RangeInclusive<u32>,
    /// The base level.
    base: i32,
    /// The last level to derive; below `base + 1` if there is none.
    last: i32,
    /// The width, the height and the depth or the layers of the base
    /// level.
    size: [i32; 3],
    /// The internal format of the base level.
    internal: u32,
    /// True if the texture has the storage of `glTexStorage*`: its levels
    /// exist.
    immutable: bool,
}

/// True for the internal formats whose mipmaps the layer generates: the
/// formats of OpenGL ES 3.0.6 Table 3.13 that are color-renderable and
/// texture-filterable, with those of `EXT_color_buffer_float`. The driver
/// takes a framebuffer with each of them and copies it without a change.
fn has_mipmaps(internal: u32) -> bool {
    matches!(
        internal,
        GL_R8
            | GL_RG8
            | GL_RGB8
            | GL_RGB565
            | GL_RGBA8
            | GL_SRGB8_ALPHA8
            | GL_RGB5_A1
            | GL_RGBA4
            | GL_RGB10_A2
            | GL_R16F
            | GL_RG16F
            | GL_RGBA16F
            | GL_R32F
            | GL_RG32F
            | GL_RGBA32F
            | GL_R11F_G11F_B10F
    )
}

/// The size of the level `steps` below a level of `size` (OpenGL ES 3.0.6
/// §3.8.10.4): each side halved and rounded down, at least 1. The layers
/// of an array texture (`layers`) stay.
fn level_size(size: [i32; 3], steps: i32, layers: bool) -> [i32; 3] {
    let half = |side: i32| (side >> steps.clamp(0, 30)).max(1);
    let depth = if layers { size[2] } else { half(size[2]) };
    [half(size[0]), half(size[1]), depth]
}

impl GlContext {
    /// One integer parameter of the texture bound to `target`.
    fn texture_parameter(&self, target: u32, pname: u32) -> i32 {
        let mut value = 0;
        // SAFETY: the query gives one integer; a wrong target is an error
        // flag and leaves the 0.
        unsafe { (self.display.api.mac.get_tex_parameteriv)(target, pname, &raw mut value) };
        value
    }

    /// One integer parameter of the image `level` (at most [`LAST_LEVEL`])
    /// of the image target `target`; 0 for a level without an image.
    pub(super) fn level_parameter(&self, target: u32, level: i32, pname: u32) -> i32 {
        let mut value = 0;
        // SAFETY: the query gives one integer; a wrong target or level is
        // an error flag and leaves the 0.
        unsafe {
            (self.display.api.mac.get_tex_level_parameteriv)(target, level, pname, &raw mut value);
        }
        value
    }

    /// The levels that a `glGenerateMipmap` of the texture bound to
    /// `target` derives, if the layer must derive them: the range is not
    /// the whole chain from level 0. `None` leaves the call to the driver:
    /// also for a target without mipmaps, a base level without an image
    /// and a format that the layer does not copy. The base level in the
    /// range is the one that the texture uses.
    fn mipmap_range(&self, target: u32) -> Option<Range> {
        let faces = match target {
            GL_TEXTURE_2D | GL_TEXTURE_3D | GL_TEXTURE_2D_ARRAY => target..=target,
            GL_TEXTURE_CUBE_MAP => GL_TEXTURE_CUBE_MAP_POSITIVE_X..=GL_TEXTURE_CUBE_MAP_NEGATIVE_Z,
            _ => return None,
        };
        let face = *faces.start();
        let width_of = |level| self.level_parameter(face, level, GL_TEXTURE_WIDTH);
        let immutable = self.texture_parameter(target, GL_TEXTURE_IMMUTABLE_FORMAT) != 0;
        let mut base = self.texture_parameter(target, GL_TEXTURE_BASE_LEVEL);
        let mut max = self.texture_parameter(target, GL_TEXTURE_MAX_LEVEL);
        if immutable {
            // The levels of a texture with storage limit both values
            // (OpenGL ES 3.0.6 §3.8.13).
            base = base.clamp(0, LAST_LEVEL);
            while base > 0 && width_of(base) == 0 {
                base -= 1;
            }
            max = max.max(base);
        }
        if !(0..=LAST_LEVEL).contains(&base) {
            return None;
        }
        let side = |pname| self.level_parameter(face, base, pname);
        let (width, height) = (side(GL_TEXTURE_WIDTH), side(GL_TEXTURE_HEIGHT));
        let depth = match target {
            GL_TEXTURE_3D | GL_TEXTURE_2D_ARRAY => side(GL_TEXTURE_DEPTH),
            _ => 1,
        };
        if width <= 0 || height <= 0 || depth <= 0 {
            return None;
        }
        let largest = match target {
            GL_TEXTURE_3D => width.max(height).max(depth),
            _ => width.max(height),
        };
        // The last level of the chain (OpenGL ES 3.0.6 §3.8.10.4); of a
        // texture with storage, the last level that it has.
        let mut end = (base + largest.ilog2() as i32).min(LAST_LEVEL);
        while immutable && end > base && width_of(end) == 0 {
            end -= 1;
        }
        let last = end.min(max);
        if base == 0 && last == end {
            return None;
        }
        let internal = self.level_parameter(face, base, GL_TEXTURE_INTERNAL_FORMAT) as u32;
        has_mipmaps(internal).then_some(Range {
            target,
            faces,
            base,
            last,
            size: [width, height, depth],
            internal,
            immutable,
        })
    }

    /// `glGenerateMipmap` of the texture bound to `target` by the layer
    /// (the module docs). False if the driver must do it: its call is
    /// right for the texture, or the layer cannot copy the images.
    pub(super) fn generate_range(&self, gl: &GlFunctions, target: u32) -> bool {
        let Some(range) = self.mipmap_range(target) else {
            return false;
        };
        if range.last <= range.base {
            // No level to derive: the driver would replace levels outside
            // the range.
            return true;
        }
        let binding = match target {
            GL_TEXTURE_3D => GL_TEXTURE_BINDING_3D,
            GL_TEXTURE_2D_ARRAY => GL_TEXTURE_BINDING_2D_ARRAY,
            GL_TEXTURE_CUBE_MAP => GL_TEXTURE_BINDING_CUBE_MAP,
            _ => GL_TEXTURE_BINDING_2D,
        };
        self.leave_cleared(gl);
        let texture = integer(gl, binding);
        let read = integer(gl, GL_READ_FRAMEBUFFER_BINDING);
        let Ok(framebuffer) = generate(gl.gen_framebuffers) else {
            return false;
        };
        let Ok(copy) = generate(gl.gen_textures) else {
            delete(gl.delete_framebuffers, framebuffer);
            return false;
        };
        bind_read_framebuffer(gl, framebuffer);
        bind_texture(gl, target, copy);
        // The base level into level 0 of the copy, the mipmaps of the
        // copy, and its levels into the levels of the range.
        let mut done = range.copy_level(gl, texture, range.base, 0, true);
        if done {
            // SAFETY: one enum; the copy is bound.
            unsafe { (gl.generate_mipmap)(target) };
            bind_texture(gl, target, texture);
            done = (1..=range.last - range.base)
                .all(|step| range.copy_level(gl, copy, step, range.base + step, !range.immutable));
        }
        // The bindings as they were; the two names are this function's.
        bind_texture(gl, target, texture);
        bind_read_framebuffer(gl, read);
        delete(gl.delete_textures, copy);
        delete(gl.delete_framebuffers, framebuffer);
        done
    }

    /// After a new image at `level` of the texture of the image target
    /// `target`: sets the base level of the texture again if the level is
    /// below it (the module docs).
    pub(crate) fn image_below_the_base_level(&self, gl: &GlFunctions, target: u32, level: i32) {
        let target = texture_target(target);
        let base = self.texture_parameter(target, GL_TEXTURE_BASE_LEVEL);
        if level < base {
            // The driver does nothing for the value that the parameter
            // has, so another value comes first.
            for value in [0, base] {
                // SAFETY: values only.
                unsafe { (gl.tex_parameteri)(target, GL_TEXTURE_BASE_LEVEL, value) };
            }
        }
    }
}

/// One integer of the context's state.
pub(super) fn integer(gl: &GlFunctions, pname: u32) -> u32 {
    let mut value = 0;
    // SAFETY: the query gives one integer.
    unsafe { (gl.get_integerv)(pname, &raw mut value) };
    value as u32
}

/// `glBindFramebuffer` of the read framebuffer.
pub(super) fn bind_read_framebuffer(gl: &GlFunctions, name: u32) {
    // SAFETY: a name that the driver gave, or the name that was bound.
    unsafe { (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, name) };
}

/// `glBindTexture`.
pub(super) fn bind_texture(gl: &GlFunctions, target: u32, name: u32) {
    // SAFETY: a name that the driver gave, or the name that was bound.
    unsafe { (gl.bind_texture)(target, name) };
}

impl Range {
    /// True for a 3D or an array texture: its images have layers.
    fn layered(&self) -> bool {
        matches!(self.target, GL_TEXTURE_3D | GL_TEXTURE_2D_ARRAY)
    }

    /// Copies the images of level `from_level` of the texture `from` into
    /// level `to_level` of the texture bound to the target, through the
    /// bound read framebuffer; `define` gives the level its images first.
    /// The levels are `to_level - base` steps below the base level (the
    /// copy of the base level into level 0: `to_level` 0, no step). False
    /// if the driver does not take the framebuffer.
    fn copy_level(
        &self,
        gl: &GlFunctions,
        from: u32,
        from_level: i32,
        to_level: i32,
        define: bool,
    ) -> bool {
        let steps = if to_level == 0 {
            0
        } else {
            to_level - self.base
        };
        let size = level_size(self.size, steps, self.target == GL_TEXTURE_2D_ARRAY);
        let layers = if self.layered() { size[2] } else { 1 };
        for face in self.faces.clone() {
            if define {
                self.define(gl, face, to_level, size);
            }
            for layer in 0..layers {
                self.attach(gl, face, from, from_level, layer);
                // SAFETY: one enum.
                let status = unsafe { (gl.check_framebuffer_status)(GL_READ_FRAMEBUFFER) };
                if status != GL_FRAMEBUFFER_COMPLETE {
                    return false;
                }
                self.copy(gl, face, to_level, layer, size);
            }
        }
        true
    }

    /// Gives `level` of the image target `face` an image of `size`
    /// without pixels.
    fn define(&self, gl: &GlFunctions, face: u32, level: i32, size: [i32; 3]) {
        let (internal, [width, height, depth]) = (self.internal as i32, size);
        let (format, kind, none) = (GL_RGBA, GL_UNSIGNED_BYTE, std::ptr::null::<c_void>());
        if self.layered() {
            // SAFETY: values and a null pointer, for which the driver
            // reads nothing: no pixel unpack buffer is bound outside a
            // function of the layer (`pixel_buffers.rs`). OpenGL 4.1
            // takes this format and type of the data for every format of
            // `has_mipmaps`.
            unsafe {
                (gl.tex_image_3d)(
                    face, level, internal, width, height, depth, 0, format, kind, none,
                );
            };
        } else {
            // SAFETY: as above.
            unsafe {
                (gl.tex_image_2d)(face, level, internal, width, height, 0, format, kind, none);
            };
        }
    }

    /// Makes the image of `level` of the texture `from` (its face `face`,
    /// or its layer `layer`) the color buffer of the read framebuffer.
    fn attach(&self, gl: &GlFunctions, face: u32, from: u32, level: i32, layer: i32) {
        let (target, attachment) = (GL_READ_FRAMEBUFFER, GL_COLOR_ATTACHMENT0);
        if self.layered() {
            // SAFETY: values only; the driver refuses an image that the
            // texture does not have.
            unsafe { (gl.framebuffer_texture_layer)(target, attachment, from, level, layer) };
        } else {
            // SAFETY: as above.
            unsafe { (gl.framebuffer_texture_2d)(target, attachment, face, from, level) };
        }
    }

    /// Copies the read framebuffer into the image of `level` of the image
    /// target `face` (its layer `layer`).
    fn copy(&self, gl: &GlFunctions, face: u32, level: i32, layer: i32, size: [i32; 3]) {
        let [width, height, _] = size;
        if self.layered() {
            // SAFETY: values only: the driver copies between its own
            // images, and refuses what is outside them.
            unsafe {
                (gl.copy_tex_sub_image_3d)(face, level, 0, 0, layer, 0, 0, width, height);
            };
        } else {
            // SAFETY: as above.
            unsafe { (gl.copy_tex_sub_image_2d)(face, level, 0, 0, 0, 0, width, height) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_of_the_levels() {
        assert_eq!(level_size([8, 2, 1], 1, false), [4, 1, 1]);
        assert_eq!(level_size([8, 2, 1], 3, false), [1, 1, 1]);
        assert_eq!(level_size([5, 7, 9], 1, false), [2, 3, 4]);
        assert_eq!(level_size([5, 7, 9], 1, true), [2, 3, 9]);
        assert_eq!(level_size([5, 7, 9], 0, false), [5, 7, 9]);
        assert_eq!(level_size([i32::MAX, 1, 1], 64, false), [1, 1, 1]);
    }

    #[test]
    fn the_formats_with_mipmaps() {
        assert!(has_mipmaps(GL_RGBA8));
        assert!(has_mipmaps(GL_R11F_G11F_B10F));
        // RGBA8UI, DEPTH_COMPONENT16 and an unsized format.
        for other in [0x8D7C, 0x81A5, GL_RGBA] {
            assert!(!has_mipmaps(other));
        }
    }
}
