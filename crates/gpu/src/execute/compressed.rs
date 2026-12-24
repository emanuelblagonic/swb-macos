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
//! unit and the texture of each unit and target) and the compressed
//! levels of each texture; an image that another command replaces
//! (`TexImage`, `TexStorage*`) leaves the record.
//!
//! <https://registry.khronos.org/webgl/extensions/WEBGL_compressed_texture_s3tc/>

use std::collections::HashMap;

use swb_gl_ffi::{Bytes, GlContext, Pixels};
use swb_gpu_ipc::{CompressedFormat, ExtCommand, ImageTarget, TextureTarget};

use super::{CUBE_FACES, DriverLimits, Env, Lost, bytes, check_image_size, refuse};

/// A compressed image of a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Level {
    format: CompressedFormat,
    size: [u32; 3],
}

/// The texture bindings and the compressed images of a context.
#[derive(Debug, Default)]
pub(super) struct Shadow {
    /// The active texture unit.
    unit: u32,
    /// The texture of each unit and target that has one.
    bound: HashMap<(u32, TextureTarget), u32>,
    /// The compressed images of each texture, by image target and level.
    images: HashMap<u32, HashMap<(ImageTarget, u32), Level>>,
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
        self.images.remove(&texture);
        self.bound.retain(|_, id| *id != texture);
    }

    /// The texture bound to the target of `target` on the active unit.
    fn current(&self, target: TextureTarget) -> Option<u32> {
        self.bound.get(&(self.unit, target)).copied()
    }

    /// An image that is not compressed replaced the image `level` of
    /// `target`.
    pub(super) fn replaced(&mut self, target: ImageTarget, level: u32) {
        if let Some(images) = self
            .current(target.texture_target())
            .and_then(|id| self.images.get_mut(&id))
        {
            images.remove(&(target, level));
        }
    }

    /// `texStorage*` gave the texture of `target` images that are not
    /// compressed.
    pub(super) fn stored(&mut self, target: TextureTarget) {
        if let Some(id) = self.current(target) {
            self.images.remove(&id);
        }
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
            | ExtCommand::Feedback(_) => {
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
        let texture = self
            .current(target.texture_target())
            .ok_or_else(|| refuse("a compressed image without a texture"))?;
        gl.compressed_tex_image_from(target.gl(), level as i32, format.gl(), size, data)?;
        // Also an empty image: the browser has it as an image of the
        // format.
        let images = self.images.entry(texture).or_default();
        images.insert((target, level), Level { format, size });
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
            .current(target.texture_target())
            .and_then(|id| self.images.get(&id))
            .and_then(|images| images.get(&(target, level)))
            .ok_or_else(|| refuse("a compressed region of an image that is not one"))?;
        let [block_width, block_height, _] = format.block();
        let layers = offset[2]
            .checked_add(size[2])
            .is_some_and(|end| end <= image.size[2]);
        if image.format != format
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
        // OpenGL ES 3.0.6 §3.8.4: at most the levels of the largest side.
        let largest = if target == TextureTarget::Texture3d {
            size[0].max(size[1]).max(size[2])
        } else {
            size[0].max(size[1])
        };
        if levels == 0 || levels > largest.ilog2() + 1 {
            return Err(refuse("more levels than the texture has"));
        }
        let texture = self
            .current(target)
            .ok_or_else(|| refuse("compressed storage without a texture"))?;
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
        let images = self.images.entry(texture).or_default();
        images.clear();
        for level in 0..levels {
            let size = level_size(target, size, level);
            for &face in faces {
                fill_zero_blocks(gl, (face, level), format, size, env.zeros)?;
                images.insert((face, level), Level { format, size });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Shadow, level_size, span_fits, whole_blocks};
    use swb_gpu_ipc::{ImageTarget, TextureTarget};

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
        // Nothing to forget for a texture without compressed images.
        shadow.replaced(ImageTarget::Texture2d, 0);
        shadow.stored(TextureTarget::CubeMap);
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
