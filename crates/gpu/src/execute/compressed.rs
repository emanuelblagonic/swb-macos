//! Compressed textures in the GPU process (ADR 0181 section 2): the
//! process's own record of the compressed images of each texture, and the
//! checks of the compressed commands against it.
//!
//! The browser validated each call by the rules of the WebGL extensions,
//! and the decoder checked that the data is the bytes of the image's
//! blocks. Here the process checks again what depends on the texture: an
//! image of whole blocks where the format wants it, a format that the
//! target takes, a region inside the level that the process recorded, at
//! block boundaries. The driver gets no compressed call that fails one of
//! them. For that the process follows the texture bindings (the active
//! unit and the texture of each unit and target) and the images of each
//! texture: the compressed ones, and the sizes of the others, which give
//! the levels that `GenerateMipmap` replaces.
//!
//! The record of a compressed image stands for an image of the driver.
//! So every command that changes an image changes the record: `TexImage`,
//! `TexStorage*` and `GenerateMipmap` put images that are not compressed
//! in its place. A texture with immutable storage takes no new image and
//! no new storage (OpenGL ES 3.0.6 §3.8.4): the driver refuses them, so
//! the record does not change. The browser sends none of these. The
//! process refuses the compressed ones, and mipmaps of a compressed image
//! (§3.8.10), which desktop OpenGL would make; the driver's error for the
//! others goes to the page as every driver error does.
//!
//! <https://registry.khronos.org/webgl/extensions/WEBGL_compressed_texture_s3tc/>

use std::collections::HashMap;

use swb_gl_ffi::{Bytes, GlContext, Pixels};
use swb_gpu_ipc::{CompressedFormat, ExtCommand, ImageTarget, TextureParameter, TextureTarget};

use super::textures::check_image_size;
use super::{CUBE_FACES, DriverLimits, Env, Lost, bytes, refuse};

/// An image of a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Level {
    /// The format of a compressed image; `None` for another image.
    format: Option<CompressedFormat>,
    size: [u32; 3],
}

/// `TEXTURE_MAX_LEVEL` of a new texture (OpenGL ES 3.0.6 Table 6.10).
const DEFAULT_MAX_LEVEL: u32 = 1000;

/// What the process records of a texture.
#[derive(Debug)]
struct Texture {
    /// The images, by image target and level.
    images: HashMap<(ImageTarget, u32), Level>,
    /// The levels of `texStorage*`: the storage is immutable.
    immutable: Option<u32>,
    /// `TEXTURE_BASE_LEVEL` and `TEXTURE_MAX_LEVEL`.
    range: (u32, u32),
}

impl Default for Texture {
    fn default() -> Texture {
        Texture {
            images: HashMap::new(),
            immutable: None,
            range: (0, DEFAULT_MAX_LEVEL),
        }
    }
}

/// The texture bindings and the images of the textures of a context.
#[derive(Debug, Default)]
pub(super) struct Shadow {
    /// The active texture unit.
    unit: u32,
    /// The texture of each unit and target that has one.
    bound: HashMap<(u32, TextureTarget), u32>,
    /// The record of each texture that got an image, storage or a level
    /// range.
    textures: HashMap<u32, Texture>,
}

/// The image targets of a texture target.
fn image_targets(target: TextureTarget) -> &'static [ImageTarget] {
    match target {
        TextureTarget::Texture2d => &[ImageTarget::Texture2d],
        TextureTarget::Texture3d => &[ImageTarget::Texture3d],
        TextureTarget::Texture2dArray => &[ImageTarget::Texture2dArray],
        TextureTarget::CubeMap => &CUBE_FACES,
    }
}

impl Shadow {
    /// `activeTexture`.
    pub(super) fn active(&mut self, unit: u32) {
        self.unit = unit;
    }

    /// `bindTexture`.
    pub(super) fn bind(&mut self, target: TextureTarget, texture: Option<u32>) {
        match texture {
            Some(id) => self.bound.insert((self.unit, target), id),
            None => self.bound.remove(&(self.unit, target)),
        };
    }

    /// `deleteTexture`: the texture leaves every binding.
    pub(super) fn delete(&mut self, texture: u32) {
        self.textures.remove(&texture);
        self.bound.retain(|_, id| *id != texture);
    }

    /// The texture bound to the target of `target` on the active unit.
    fn current(&self, target: TextureTarget) -> Option<u32> {
        self.bound.get(&(self.unit, target)).copied()
    }

    /// The record of the texture bound to `target` on the active unit.
    fn texture(&mut self, target: TextureTarget) -> Option<&mut Texture> {
        let id = self.current(target)?;
        Some(self.textures.entry(id).or_default())
    }

    /// The image `level` of `target` of the bound texture, if the record
    /// has one.
    fn level(&self, target: ImageTarget, level: u32) -> Option<Level> {
        let id = self.current(target.texture_target())?;
        self.textures
            .get(&id)?
            .images
            .get(&(target, level))
            .copied()
    }

    /// `texParameteri`: the level range of the bound texture, which
    /// `generateMipmap` reads.
    pub(super) fn parameter(&mut self, target: TextureTarget, name: TextureParameter, value: i32) {
        if !matches!(
            name,
            TextureParameter::BaseLevel | TextureParameter::MaxLevel
        ) {
            return;
        }
        let Some(texture) = self.texture(target) else {
            return;
        };
        // The decoder refused a negative level.
        let level = u32::try_from(value).unwrap_or(0);
        if name == TextureParameter::BaseLevel {
            texture.range.0 = level;
        } else {
            texture.range.1 = level;
        }
    }

    /// The bound texture of `target` gets the image `level` of `size`
    /// (`format`: of a compressed image). False, and no change, if no
    /// texture is bound or its storage is immutable: the driver refuses
    /// the image.
    fn set_image(
        &mut self,
        (target, level): (ImageTarget, u32),
        format: Option<CompressedFormat>,
        size: [u32; 3],
    ) -> bool {
        let Some(texture) = self.texture(target.texture_target()) else {
            return false;
        };
        if texture.immutable.is_some() {
            return false;
        }
        texture
            .images
            .insert((target, level), Level { format, size });
        true
    }

    /// `TexImage`: an image of `size` that is not compressed replaces the
    /// image `level` of `target`, unless the driver refuses it (its error
    /// goes to the page).
    pub(super) fn replaced(&mut self, target: ImageTarget, level: u32, size: [u32; 3]) {
        let _ = self.set_image((target, level), None, size);
    }

    /// `TexStorage*`: the bound texture of `target` gets its `levels`
    /// images from `size` down, which are not compressed, unless the
    /// driver refuses the storage (its error goes to the page).
    pub(super) fn stored(&mut self, target: TextureTarget, levels: u32, size: [u32; 3]) {
        let _ = self.set_storage(target, levels, None, size);
    }

    /// The storage of the bound texture of `target`. False, and no change,
    /// where the driver refuses it: no texture is bound, the texture has
    /// storage, or the levels are more than those of its largest side
    /// (OpenGL ES 3.0.6 §3.8.4).
    fn set_storage(
        &mut self,
        target: TextureTarget,
        levels: u32,
        format: Option<CompressedFormat>,
        size: [u32; 3],
    ) -> bool {
        let largest = largest_side(target, size);
        if levels == 0 || largest == 0 || levels > largest.ilog2() + 1 {
            return false;
        }
        let Some(texture) = self.texture(target) else {
            return false;
        };
        if texture.immutable.is_some() {
            return false;
        }
        texture.immutable = Some(levels);
        texture.images.clear();
        for level in 0..levels {
            let size = level_size(target, size, level);
            for &face in image_targets(target) {
                texture.images.insert((face, level), Level { format, size });
            }
        }
        true
    }

    /// `generateMipmap` of the bound texture of `target`: the levels after
    /// the base level, up to the last of the chain and `TEXTURE_MAX_LEVEL`,
    /// get images that are not compressed (OpenGL ES 3.0.6 §3.8.10). A
    /// texture with immutable storage has its images already. A base image
    /// that is compressed gives no mipmaps in OpenGL ES; desktop OpenGL
    /// would make them, so the process refuses the command.
    pub(super) fn mipmaps(&mut self, target: TextureTarget) -> Result<(), Lost> {
        let Some(texture) = self.texture(target) else {
            return Ok(());
        };
        let faces = image_targets(target);
        let (base, max) = texture.range;
        // §3.8.10: the base level of immutable storage is one of its levels.
        let base = match texture.immutable {
            Some(levels) => base.min(levels.saturating_sub(1)),
            None => base,
        };
        let Some(image) = faces
            .first()
            .and_then(|&face| texture.images.get(&(face, base)))
        else {
            // No base image: the driver refuses the call.
            return Ok(());
        };
        let image = *image;
        if image.format.is_some() {
            return Err(refuse("mipmaps of a compressed image"));
        }
        let largest = largest_side(target, image.size);
        if texture.immutable.is_some() || largest == 0 {
            return Ok(());
        }
        let last = max.min(base.saturating_add(largest.ilog2()));
        for level in base.saturating_add(1)..=last {
            let size = level_size(target, image.size, level - base);
            for &face in faces {
                let plain = Level { format: None, size };
                texture.images.insert((face, level), plain);
            }
        }
        Ok(())
    }
}

/// The side of a level 0 of `size` that gives the number of its levels:
/// the depth counts only in a 3D texture.
fn largest_side(target: TextureTarget, size: [u32; 3]) -> u32 {
    let flat = size[0].max(size[1]);
    if target == TextureTarget::Texture3d {
        flat.max(size[2])
    } else {
        flat
    }
}

/// True if `side` texels at `level` are whole blocks of `block` texels at
/// level 0 (measured in Chromium, probe case `ext-compressed-2`: level 1
/// takes 6 and 2, not 3 and 5).
fn whole_blocks(side: u32, level: u32, block: u32) -> bool {
    (u64::from(side) << level.min(31)).is_multiple_of(u64::from(block))
}

/// The rules of an image of `format` that do not depend on the texture.
fn check_image(
    target: ImageTarget,
    level: u32,
    format: CompressedFormat,
    size: [u32; 3],
    limits: &DriverLimits,
) -> Result<(), Lost> {
    check_image_size(target, size, limits)?;
    let [block_width, block_height, _] = format.block();
    if format.whole_blocks()
        && !(whole_blocks(size[0], level, block_width)
            && whole_blocks(size[1], level, block_height))
    {
        return Err(refuse("a compressed image that is not whole blocks"));
    }
    if target == ImageTarget::Texture3d && !format.in_3d() {
        return Err(refuse(
            "a compressed format that a 3D texture does not take",
        ));
    }
    if target.texture_target() == TextureTarget::CubeMap && size[0] != size[1] {
        return Err(refuse("a cube map face that is not square"));
    }
    Ok(())
}

/// True if the span `offset..offset + size` of a level of `side` texels is
/// inside it and at block boundaries: the offset a multiple of `block`,
/// the size too unless the span ends at the level's edge.
fn span_fits(offset: u32, size: u32, side: u32, block: u32) -> bool {
    let Some(end) = offset.checked_add(size) else {
        return false;
    };
    end <= side && offset.is_multiple_of(block) && (size.is_multiple_of(block) || end == side)
}

/// The data of a compressed image for the driver, checked again to be the
/// bytes of the image's blocks.
fn image_bytes<'a>(
    data: &swb_gpu_ipc::Data<'a>,
    format: CompressedFormat,
    size: [u32; 3],
    env: &Env<'a>,
) -> Result<Bytes<'a>, Lost> {
    if format.image_size(size) != Some(data.len()) {
        return Err(refuse("compressed data of another length than the image"));
    }
    bytes(data, env.transfer)
}

/// Fills the image `level` of `target` with blocks of zeros, in bands of
/// whole block rows of at most `zeros.len()` bytes.
fn fill_zero_blocks(
    gl: &mut GlContext,
    (target, level): (ImageTarget, u32),
    format: CompressedFormat,
    size: [u32; 3],
    zeros: &[u8],
) -> Result<(), Lost> {
    let [_, block_height, _] = format.block();
    let [width, height, depth] = size;
    let row = format
        .image_size([width, block_height, 1])
        .filter(|&bytes| bytes > 0 && bytes <= zeros.len() as u64)
        .ok_or_else(|| refuse("a compressed row larger than the zero buffer"))?;
    let band_rows = u32::try_from(zeros.len() as u64 / row).unwrap_or(u32::MAX);
    let band = band_rows.saturating_mul(block_height).max(block_height);
    for z in 0..depth {
        let mut y = 0;
        while y < height {
            let rows = band.min(height - y);
            let region = [width, rows, 1];
            let len = format
                .image_size(region)
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&n| n <= zeros.len())
                .ok_or_else(|| refuse("a compressed band larger than the zero buffer"))?;
            gl.compressed_tex_sub_image(
                target.gl(),
                level as i32,
                [0, y, z],
                region,
                format.gl(),
                Bytes::Slice(&zeros[..len]),
            )?;
            y += rows;
        }
    }
    Ok(())
}

/// The size of level `level` of a texture whose level 0 has `size`.
fn level_size(target: TextureTarget, size: [u32; 3], level: u32) -> [u32; 3] {
    let side = |v: u32| (v >> level.min(31)).max(1);
    let depth = if target == TextureTarget::Texture3d {
        side(size[2])
    } else {
        size[2]
    };
    [side(size[0]), side(size[1]), depth]
}

impl Shadow {
    /// Runs a compressed command after its checks.
    pub(super) fn execute(
        &mut self,
        gl: &mut GlContext,
        command: &ExtCommand<'_>,
        env: &Env<'_>,
    ) -> Result<(), Lost> {
        match command {
            ExtCommand::CompressedTexImage {
                target,
                level,
                format,
                size,
                data,
            } => {
                let data = Pixels::Bytes(Some(image_bytes(data, *format, *size, env)?));
                self.image(gl, (*target, *level), *format, *size, data, env.limits)?;
            }
            ExtCommand::UnpackCompressedImage {
                target,
                level,
                format,
                size,
                source,
            } => {
                let data = Pixels::Buffer(*source);
                self.image(gl, (*target, *level), *format, *size, data, env.limits)?;
            }
            ExtCommand::CompressedTexSubImage {
                target,
                level,
                offset,
                size,
                format,
                data,
            } => {
                let data = Pixels::Bytes(Some(image_bytes(data, *format, *size, env)?));
                self.sub_image(gl, (*target, *level), [*offset, *size], *format, data)?;
            }
            ExtCommand::UnpackCompressedSubImage {
                target,
                level,
                offset,
                size,
                format,
                source,
            } => {
                let data = Pixels::Buffer(*source);
                self.sub_image(gl, (*target, *level), [*offset, *size], *format, data)?;
            }
            ExtCommand::CompressedTexStorage {
                target,
                levels,
                format,
                size,
            } => self.storage(gl, *target, *levels, *format, *size, env)?,
            // The other commands of the pixel buffers ran before
            // (`pixel_buffers.rs`).
            ExtCommand::PackPixels { .. }
            | ExtCommand::UnpackImage { .. }
            | ExtCommand::UnpackSubImage { .. }
            | ExtCommand::Feedback(_)
            | ExtCommand::DrawingFormat { .. } => {
                return Err(refuse("a pixel buffer command that was not run"));
            }
        }
        Ok(())
    }

    /// A whole compressed image of the bound texture from `data` (bytes
    /// that were checked to be the image, or the pixel unpack buffer,
    /// which the layer checks).
    fn image(
        &mut self,
        gl: &mut GlContext,
        (target, level): (ImageTarget, u32),
        format: CompressedFormat,
        size: [u32; 3],
        data: Pixels<'_>,
        limits: &DriverLimits,
    ) -> Result<(), Lost> {
        check_image(target, level, format, size, limits)?;
        if self.current(target.texture_target()).is_none() {
            return Err(refuse("a compressed image without a texture"));
        }
        // Also an empty image: the browser has it as an image of the
        // format.
        if !self.set_image((target, level), Some(format), size) {
            return Err(refuse(
                "a compressed image for a texture with immutable storage",
            ));
        }
        gl.compressed_tex_image_from(target.gl(), level as i32, format.gl(), size, data)?;
        Ok(())
    }

    /// A region of a compressed image of the bound texture from `data`.
    fn sub_image(
        &self,
        gl: &mut GlContext,
        (target, level): (ImageTarget, u32),
        [offset, size]: [[u32; 3]; 2],
        format: CompressedFormat,
        data: Pixels<'_>,
    ) -> Result<(), Lost> {
        let image = self
            .level(target, level)
            .filter(|image| image.format.is_some())
            .ok_or_else(|| refuse("a compressed region of an image that is not one"))?;
        let [block_width, block_height, _] = format.block();
        let layers = offset[2]
            .checked_add(size[2])
            .is_some_and(|end| end <= image.size[2]);
        if image.format != Some(format)
            || !span_fits(offset[0], size[0], image.size[0], block_width)
            || !span_fits(offset[1], size[1], image.size[1], block_height)
            || !layers
        {
            return Err(refuse(
                "a compressed region outside its image or its blocks",
            ));
        }
        if size.contains(&0) {
            return Ok(());
        }
        gl.compressed_tex_sub_image_from(
            target.gl(),
            level as i32,
            offset,
            size,
            format.gl(),
            data,
        )?;
        Ok(())
    }

    /// `texStorage2D` or `texStorage3D` with a compressed format: the
    /// storage, then zeros in every image (WebGL 2 §3.7.6).
    fn storage(
        &mut self,
        gl: &mut GlContext,
        target: TextureTarget,
        levels: u32,
        format: CompressedFormat,
        size: [u32; 3],
        env: &Env<'_>,
    ) -> Result<(), Lost> {
        let faces = image_targets(target);
        let first = faces.first().copied().unwrap_or(ImageTarget::Texture2d);
        check_image(first, 0, format, size, env.limits)?;
        if self.current(target).is_none() {
            return Err(refuse("compressed storage without a texture"));
        }
        if !self.set_storage(target, levels, Some(format), size) {
            return Err(refuse(
                "compressed storage of too many levels, or for a texture that has storage",
            ));
        }
        let dimensions = [size[0] as i32, size[1] as i32, size[2] as i32];
        if matches!(
            target,
            TextureTarget::Texture3d | TextureTarget::Texture2dArray
        ) {
            gl.tex_storage_3d(target.gl(), levels as i32, format.gl(), dimensions)?;
        } else {
            gl.tex_storage_2d(
                target.gl(),
                levels as i32,
                format.gl(),
                dimensions[0],
                dimensions[1],
            )?;
        }
        for level in 0..levels {
            let size = level_size(target, size, level);
            for &face in faces {
                fill_zero_blocks(gl, (face, level), format, size, env.zeros)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Level, Shadow, level_size, span_fits, whole_blocks};
    use swb_gpu_ipc::{CompressedFormat, ImageTarget, TextureParameter, TextureTarget};

    #[test]
    fn levels_are_whole_blocks_of_level_0() {
        // Chromium, probe case `ext-compressed-2` (DXT1).
        for (level, side, ok) in [
            (0, 4, true),
            (0, 6, false),
            (0, 0, true),
            (1, 3, false),
            (1, 5, false),
            (1, 6, true),
            (1, 2, true),
            (1, 1, false),
            (2, 3, true),
            (2, 1, true),
            (3, 5, true),
        ] {
            assert_eq!(
                whole_blocks(side, level, 4),
                ok,
                "level {level} side {side}"
            );
        }
    }

    #[test]
    fn regions_stay_inside_at_block_boundaries() {
        // A level of 6 texels and blocks of 4.
        assert!(span_fits(0, 4, 6, 4));
        assert!(span_fits(4, 2, 6, 4), "to the edge");
        assert!(span_fits(0, 6, 6, 4));
        assert!(!span_fits(0, 2, 6, 4));
        assert!(!span_fits(4, 1, 6, 4));
        assert!(!span_fits(2, 4, 6, 4), "the offset is inside a block");
        assert!(!span_fits(4, 4, 6, 4), "past the edge");
        assert!(!span_fits(u32::MAX, 4, 6, 4));
        assert!(span_fits(0, 0, 6, 4));
    }

    #[test]
    fn bindings_follow_the_units_and_deletes() {
        let mut shadow = Shadow::default();
        shadow.bind(TextureTarget::Texture2d, Some(7));
        shadow.active(3);
        assert_eq!(shadow.current(TextureTarget::Texture2d), None);
        shadow.bind(TextureTarget::Texture2d, Some(8));
        shadow.active(0);
        assert_eq!(shadow.current(TextureTarget::Texture2d), Some(7));
        shadow.delete(7);
        assert_eq!(shadow.current(TextureTarget::Texture2d), None);
        shadow.active(3);
        assert_eq!(shadow.current(TextureTarget::Texture2d), Some(8));
        shadow.bind(TextureTarget::Texture2d, None);
        assert_eq!(shadow.current(TextureTarget::Texture2d), None);
        // No texture is bound: nothing is recorded (the driver refuses).
        shadow.replaced(ImageTarget::Texture2d, 0, [4, 4, 1]);
        shadow.stored(TextureTarget::CubeMap, 1, [4, 4, 1]);
        assert!(shadow.mipmaps(TextureTarget::Texture2d).is_ok());
        assert!(shadow.textures.is_empty());
    }

    const D2: TextureTarget = TextureTarget::Texture2d;
    const IMAGE: ImageTarget = ImageTarget::Texture2d;

    fn dxt1() -> Option<CompressedFormat> {
        CompressedFormat::from_gl(0x83F0)
    }

    fn plain(size: [u32; 3]) -> Level {
        Level { format: None, size }
    }

    fn compressed(size: [u32; 3]) -> Level {
        let format = dxt1();
        Level { format, size }
    }

    /// A shadow with the texture 1 bound to `TEXTURE_2D`.
    fn bound() -> Shadow {
        let mut shadow = Shadow::default();
        shadow.bind(D2, Some(1));
        shadow
    }

    #[test]
    fn immutable_storage_takes_no_image_and_no_storage() {
        for format in [None, dxt1()] {
            let stored = |size| Some(Level { format, size });
            let mut shadow = bound();
            assert!(shadow.set_image((IMAGE, 0), dxt1(), [8, 8, 1]));
            assert!(shadow.set_storage(D2, 2, format, [8, 8, 1]));
            assert_eq!(shadow.level(IMAGE, 1), stored([4, 4, 1]));
            assert_eq!(shadow.level(IMAGE, 2), None);
            // The record stays as the driver has it.
            assert!(!shadow.set_storage(D2, 1, dxt1(), [16, 16, 1]));
            shadow.stored(D2, 1, [16, 16, 1]);
            assert!(!shadow.set_image((IMAGE, 0), dxt1(), [4, 4, 1]));
            shadow.replaced(IMAGE, 1, [2, 2, 1]);
            assert_eq!(shadow.level(IMAGE, 0), stored([8, 8, 1]));
            assert_eq!(shadow.level(IMAGE, 1), stored([4, 4, 1]));
            // Mipmaps: none of a compressed image; the others are there.
            assert_eq!(shadow.mipmaps(D2).is_ok(), format.is_none());
            // A deleted texture takes its record with it.
            shadow.delete(1);
            shadow.bind(D2, Some(1));
            assert_eq!(shadow.level(IMAGE, 0), None);
            assert!(shadow.set_storage(D2, 1, None, [16, 16, 1]));
        }
        // More levels than the largest side has (the layers of an array do
        // not count): the driver refuses, the texture stays as it was.
        let mut shadow = bound();
        assert!(!shadow.set_storage(D2, 5, None, [8, 8, 1]));
        assert!(!shadow.set_storage(D2, 2, dxt1(), [1, 1, 8]));
        assert!(shadow.set_image((IMAGE, 0), dxt1(), [4, 4, 1]));
        assert!(shadow.set_storage(D2, 4, None, [8, 2, 1]));
    }

    #[test]
    fn mipmaps_replace_the_levels_of_the_chain() {
        let mut shadow = bound();
        shadow.replaced(IMAGE, 0, [8, 4, 1]);
        for level in [1, 3, 4, 6] {
            assert!(shadow.set_image((IMAGE, level), dxt1(), [4, 4, 1]));
        }
        // Levels 1 to 3 are the chain of 8 x 4; 4 and 6 are after it.
        assert!(shadow.mipmaps(D2).is_ok());
        assert_eq!(shadow.level(IMAGE, 1), Some(plain([4, 2, 1])));
        assert_eq!(shadow.level(IMAGE, 2), Some(plain([2, 1, 1])));
        assert_eq!(shadow.level(IMAGE, 3), Some(plain([1, 1, 1])));
        assert_eq!(shadow.level(IMAGE, 4), Some(compressed([4, 4, 1])));
        assert_eq!(shadow.level(IMAGE, 5), None);
        assert_eq!(shadow.level(IMAGE, 6), Some(compressed([4, 4, 1])));
        // `TEXTURE_MAX_LEVEL` ends the chain; the base level starts it.
        let mut shadow = bound();
        shadow.replaced(IMAGE, 1, [8, 8, 1]);
        for level in [0, 2, 3] {
            assert!(shadow.set_image((IMAGE, level), dxt1(), [4, 4, 1]));
        }
        // The base level 0 is compressed.
        assert!(shadow.mipmaps(D2).is_err());
        shadow.parameter(D2, TextureParameter::BaseLevel, 1);
        shadow.parameter(D2, TextureParameter::MaxLevel, 2);
        shadow.parameter(D2, TextureParameter::MinFilter, 7);
        assert!(shadow.mipmaps(D2).is_ok());
        assert_eq!(shadow.level(IMAGE, 0), Some(compressed([4, 4, 1])));
        assert_eq!(shadow.level(IMAGE, 2), Some(plain([4, 4, 1])));
        assert_eq!(shadow.level(IMAGE, 3), Some(compressed([4, 4, 1])));
        // A base level without an image, and an empty image: nothing.
        shadow.parameter(D2, TextureParameter::BaseLevel, 9);
        assert!(shadow.mipmaps(D2).is_ok());
        shadow.replaced(IMAGE, 9, [0, 0, 1]);
        assert!(shadow.mipmaps(D2).is_ok());
        assert_eq!(shadow.level(IMAGE, 10), None);
        // Every face of a cube map gets the levels.
        let mut shadow = Shadow::default();
        shadow.bind(TextureTarget::CubeMap, Some(2));
        for face in super::CUBE_FACES {
            shadow.replaced(face, 0, [2, 2, 1]);
        }
        assert!(shadow.mipmaps(TextureTarget::CubeMap).is_ok());
        for face in super::CUBE_FACES {
            assert_eq!(shadow.level(face, 1), Some(plain([1, 1, 1])));
        }
    }

    #[test]
    fn level_sizes_halve_but_layers_stay() {
        assert_eq!(
            level_size(TextureTarget::Texture2d, [12, 8, 1], 2),
            [3, 2, 1]
        );
        assert_eq!(
            level_size(TextureTarget::Texture2dArray, [8, 8, 5], 3),
            [1, 1, 5]
        );
        assert_eq!(
            level_size(TextureTarget::Texture3d, [8, 8, 4], 1),
            [4, 4, 2]
        );
    }
}
