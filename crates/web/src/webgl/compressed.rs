//! The compressed texture calls (ADR 0181 section 2):
//! `compressedTexImage2D`, `compressedTexImage3D`,
//! `compressedTexSubImage2D`, `compressedTexSubImage3D`, and `texStorage2D`
//! and `texStorage3D` with a compressed format.
//!
//! A compressed format exists when the page enabled its extension; before
//! that it is `INVALID_ENUM` as an unknown one. The rules are those of the
//! WebGL extensions (S3TC, RGTC and BPTC want whole blocks at level 0, ETC
//! and ASTC take every size; only BPTC and ASTC go into a `TEXTURE_3D`),
//! and the order of the errors is Chromium's, measured: probe cases
//! `ext-compressed` and `ext-compressed-2` of
//! tools/probes/webgl-design.json. The unpack parameters do not apply. The
//! GPU process checks the same rules again on its own record of the
//! images (`crates/gpu/src/execute/compressed.rs`).
//!
//! <https://registry.khronos.org/webgl/extensions/WEBGL_compressed_texture_s3tc/>,
//! <https://registry.khronos.org/webgl/specs/latest/2.0/#3.7.6>

use swb_gpu_ipc::{
    AREA_MAX, Command, CompressedFormat, ErrorCode, ExtCommand, ImageTarget, TextureTarget,
};

use super::context::Context;
use super::formats::TexFormat;
use super::pixel_buffers::ends_inside;
use super::textures::{Image, level_size, max_levels};
use super::uploads::image_target;

/// The arguments of `compressedTexImage2D` and `compressedTexImage3D`
/// (depth 1 for the 2D call).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CompressedImage {
    pub(crate) target: u32,
    pub(crate) level: i32,
    pub(crate) format: u32,
    pub(crate) size: [i32; 3],
    pub(crate) border: i32,
}

/// The arguments of `compressedTexSubImage2D` and
/// `compressedTexSubImage3D` (z offset 0 and depth 1 for the 2D call).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CompressedRegion {
    pub(crate) target: u32,
    pub(crate) level: i32,
    pub(crate) offset: [i32; 3],
    pub(crate) size: [i32; 3],
    pub(crate) format: u32,
}

/// Where the data of a compressed call comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompressedSource {
    /// A view with this many bytes after `srcOffset`, or
    /// `srcLengthOverride` bytes (both count bytes, for every view type).
    View(usize),
    /// `srcOffset` or `srcLengthOverride` is past the end of the view.
    OutOfRange,
    /// The form with `imageSize` bytes of the pixel unpack buffer from
    /// `offset` on (ADR 0181 section 3).
    Buffer { image_size: i32, offset: i64 },
}

/// A compressed call that passed its checks and waits for its bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CompressedUpload {
    texture: u32,
    target: ImageTarget,
    level: u32,
    format: CompressedFormat,
    size: [u32; 3],
    /// The offset of a sub image; `None` for a whole image.
    offset: Option<[u32; 3]>,
    /// The bytes of the data.
    pub(crate) len: usize,
    /// The offset of the data in the pixel unpack buffer; `None` for the
    /// bytes of a view.
    buffer: Option<u64>,
}

/// True if `side` texels at `level` are whole blocks of `block` texels at
/// level 0 (Chromium, measured: level 1 takes 6 and 2 for a block of 4,
/// not 3 and 5).
fn whole_blocks(side: u32, level: u32, block: u32) -> bool {
    (u64::from(side) << level.min(31)).is_multiple_of(u64::from(block))
}

/// True if the span `offset..offset + size` of a level of `side` texels
/// is at block boundaries: the offset a multiple of `block`, the size too
/// unless the span ends at the level's edge.
fn at_blocks(offset: u32, size: u32, side: u32, block: u32) -> bool {
    offset.is_multiple_of(block)
        && (size.is_multiple_of(block) || u64::from(offset) + u64::from(size) == u64::from(side))
}

impl Context {
    /// The checks of a compressed call up to the format: the form of the
    /// call against the binding of `PIXEL_UNPACK_BUFFER` (the form with an
    /// offset needs a buffer there, the form with a view none:
    /// `INVALID_OPERATION`; Chromium, measured: probe case `pbo`), the
    /// target (`INVALID_ENUM`), the bound texture (`INVALID_OPERATION`),
    /// the format (`INVALID_ENUM`).
    fn compressed_start(
        &mut self,
        target: u32,
        format: u32,
        three_d: bool,
        source: CompressedSource,
    ) -> Option<(ImageTarget, u32, CompressedFormat)> {
        if !self.live() {
            return None;
        }
        let from_buffer = matches!(source, CompressedSource::Buffer { .. });
        if from_buffer != self.shadow.pixel.unpack.is_some() {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        let Some(target) = image_target(target, three_d) else {
            self.error(ErrorCode::InvalidEnum);
            return None;
        };
        let texture = self.bound_of(target.texture_target())?;
        let Some(format) = self.compressed_format(format) else {
            self.error(ErrorCode::InvalidEnum);
            return None;
        };
        Some((target, texture, format))
    }

    /// The check of the data of `source` against the `expected` bytes of
    /// the image: `Err` after an error, else the offset of the data in the
    /// pixel unpack buffer (`None` for a view). A length that is not the
    /// expected one is `INVALID_VALUE`. A view of more than swb sends in
    /// one record is `OUT_OF_MEMORY`. For the buffer: a negative offset
    /// (`INVALID_OPERATION`, not the `INVALID_VALUE` of the other calls:
    /// Chromium, measured) and data that does not end inside the buffer
    /// (`INVALID_OPERATION`).
    fn compressed_data(
        &mut self,
        source: CompressedSource,
        expected: Option<u64>,
    ) -> Result<Option<u64>, ()> {
        let len = match source {
            CompressedSource::View(len) => Some(len as u64),
            CompressedSource::Buffer { image_size, .. } => u64::try_from(image_size).ok(),
            CompressedSource::OutOfRange => None,
        };
        let Some(expected) = expected.filter(|&bytes| Some(bytes) == len) else {
            self.error(ErrorCode::InvalidValue);
            return Err(());
        };
        let CompressedSource::Buffer { offset, .. } = source else {
            if expected > AREA_MAX {
                if self.warned.insert("compressed texture size") {
                    log::warn!("WebGL: a compressed image is over what swb sends: OUT_OF_MEMORY");
                }
                self.error(ErrorCode::OutOfMemory);
                return Err(());
            }
            return Ok(None);
        };
        let offset = self
            .unpack_offset(offset, ErrorCode::InvalidOperation)
            .ok_or(())?;
        // Not a buffer that transform feedback holds
        // (`transform_feedback.rs`).
        let buffer = self.shadow.pixel.unpack;
        let size = buffer
            .filter(|&id| !self.feedback_refuses(id))
            .map(|id| self.buffer_size(id));
        if !size.is_some_and(|size| ends_inside(offset, expected, size)) {
            self.error(ErrorCode::InvalidOperation);
            return Err(());
        }
        Ok(Some(offset))
    }

    /// The checks of `compressedTexImage2D` and `compressedTexImage3D`:
    /// after [`Context::compressed_start`], the level, the sizes and the
    /// border (`INVALID_VALUE`; in WebGL 1 also a level above 0 whose sides
    /// are no powers of two, for every format: Chrome 159, measured), an
    /// immutable texture, a format that a
    /// `TEXTURE_3D` does not take and an image that is not whole blocks at
    /// level 0 (`INVALID_OPERATION`), the length of the data
    /// (`INVALID_VALUE`).
    pub(crate) fn compressed_tex_image(
        &mut self,
        image: CompressedImage,
        three_d: bool,
        source: CompressedSource,
    ) -> Option<CompressedUpload> {
        let (target, texture, format) =
            self.compressed_start(image.target, image.format, three_d, source)?;
        if image.level < 0 || image.size.iter().any(|&s| s < 0) || image.border != 0 {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        let level = image.level.cast_unsigned();
        let size = image.size.map(i32::cast_unsigned);
        let texture_target = target.texture_target();
        let cube = texture_target == TextureTarget::CubeMap;
        if !self.image_fits(texture_target, level, size)
            || (cube && size[0] != size[1])
            || self.webgl1_level_is_wrong(level, size)
        {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        let [block_width, block_height, _] = format.block();
        let immutable = self
            .shadow
            .textures
            .textures
            .get(&texture)
            .is_some_and(|t| t.immutable.is_some());
        let blocks = !format.whole_blocks()
            || (whole_blocks(size[0], level, block_width)
                && whole_blocks(size[1], level, block_height));
        if immutable || !blocks || (texture_target == TextureTarget::Texture3d && !format.in_3d()) {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        let expected = format.image_size(size);
        let buffer = self.compressed_data(source, expected).ok()?;
        Some(CompressedUpload {
            texture,
            target,
            level,
            format,
            size,
            offset: None,
            len: usize::try_from(expected?).ok()?,
            buffer,
        })
    }

    /// The checks of `compressedTexSubImage2D` and
    /// `compressedTexSubImage3D`: after [`Context::compressed_start`], the
    /// negative values (`INVALID_VALUE`), an image of the same compressed
    /// format at the level (`INVALID_OPERATION`), the region inside it
    /// (`INVALID_VALUE`), at block boundaries (`INVALID_OPERATION`), the
    /// length of the data (`INVALID_VALUE`).
    pub(crate) fn compressed_tex_sub_image(
        &mut self,
        region: CompressedRegion,
        three_d: bool,
        source: CompressedSource,
    ) -> Option<CompressedUpload> {
        let (target, texture, format) =
            self.compressed_start(region.target, region.format, three_d, source)?;
        if region.level < 0
            || region.offset.iter().any(|&v| v < 0)
            || region.size.iter().any(|&v| v < 0)
        {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        let level = region.level.cast_unsigned();
        let offset = region.offset.map(i32::cast_unsigned);
        let size = region.size.map(i32::cast_unsigned);
        let image = self
            .shadow
            .textures
            .textures
            .get(&texture)
            .and_then(|t| t.image(target.face(), level))
            .filter(|image| image.format == TexFormat::Compressed(format));
        let Some(image) = image else {
            self.error(ErrorCode::InvalidOperation);
            return None;
        };
        if (0..3).any(|i| u64::from(offset[i]) + u64::from(size[i]) > u64::from(image.size[i])) {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        let [block_width, block_height, _] = format.block();
        if !at_blocks(offset[0], size[0], image.size[0], block_width)
            || !at_blocks(offset[1], size[1], image.size[1], block_height)
        {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        let expected = format.image_size(size);
        let buffer = self.compressed_data(source, expected).ok()?;
        Some(CompressedUpload {
            texture,
            target,
            level,
            format,
            size,
            offset: Some(offset),
            len: usize::try_from(expected?).ok()?,
            buffer,
        })
    }

    /// The image of a checked whole-image call: it replaces the level's
    /// image and is charged to the page. False if the context is lost or
    /// the page has no memory for it; true also for a sub image call.
    fn compressed_image(&mut self, upload: &CompressedUpload) -> bool {
        if !self.live() {
            return false;
        }
        if upload.offset.is_some() {
            return true;
        }
        let image = Image {
            format: TexFormat::Compressed(upload.format),
            size: upload.size,
        };
        self.set_image(
            upload.texture,
            upload.target.face(),
            upload.level,
            Some(image),
        )
    }

    /// Sends the checked call `upload` whose data is in the pixel unpack
    /// buffer.
    pub(crate) fn compressed_upload_from_buffer(&mut self, upload: CompressedUpload) {
        let Some(source) = upload.buffer else { return };
        if !self.compressed_image(&upload) {
            return;
        }
        let CompressedUpload {
            target,
            level,
            format,
            size,
            offset,
            ..
        } = upload;
        self.record(&Command::Ext(match offset {
            None => ExtCommand::UnpackCompressedImage {
                target,
                level,
                format,
                size,
                source,
            },
            Some(offset) => ExtCommand::UnpackCompressedSubImage {
                target,
                level,
                offset,
                size,
                format,
                source,
            },
        }));
    }

    /// Sends the checked call `upload` with its `bytes` (`upload.len` of
    /// them): a whole image replaces the level's image and is charged to
    /// the page.
    pub(crate) fn compressed_upload(&mut self, upload: CompressedUpload, bytes: &[u8]) {
        if bytes.len() != upload.len || upload.buffer.is_some() || !self.compressed_image(&upload) {
            return;
        }
        let CompressedUpload {
            target,
            level,
            format,
            size,
            offset,
            ..
        } = upload;
        let Some(data) = self.inline_or_transfer(bytes) else {
            return;
        };
        self.record(&Command::Ext(match offset {
            None => ExtCommand::CompressedTexImage {
                target,
                level,
                format,
                size,
                data,
            },
            Some(offset) => ExtCommand::CompressedTexSubImage {
                target,
                level,
                offset,
                size,
                format,
                data,
            },
        }));
    }

    /// `texStorage2D` and `texStorage3D` with the compressed format
    /// `format`, after the checks of the texture and the sizes: level 0 in
    /// whole blocks where the format wants it, a format that the target
    /// takes, the levels and an immutable texture (`INVALID_OPERATION`);
    /// then the memory limits. The GPU process fills every image with
    /// zeros.
    pub(super) fn compressed_storage(
        &mut self,
        (target, texture): (TextureTarget, u32),
        levels: u32,
        format: CompressedFormat,
        size: [u32; 3],
    ) {
        let [block_width, block_height, _] = format.block();
        let largest = if target == TextureTarget::Texture3d {
            size[0].max(size[1]).max(size[2])
        } else {
            size[0].max(size[1])
        };
        let blocks = !format.whole_blocks()
            || (size[0].is_multiple_of(block_width) && size[1].is_multiple_of(block_height));
        let immutable = self
            .shadow
            .textures
            .textures
            .get(&texture)
            .is_some_and(|t| t.immutable.is_some());
        if levels > max_levels(largest)
            || !blocks
            || immutable
            || (target == TextureTarget::Texture3d && !format.in_3d())
        {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let faces = if target == TextureTarget::CubeMap {
            6
        } else {
            1
        };
        let images: Vec<((u32, u32), Image)> = (0..levels)
            .flat_map(|level| {
                let image = Image {
                    format: TexFormat::Compressed(format),
                    size: level_size(target, size, level),
                };
                (0..faces).map(move |face| ((face, level), image))
            })
            .collect();
        let bytes: u64 = images.iter().map(|(_, i)| i.bytes()).sum();
        if !self.page.charge(&self.shared, bytes, bytes) {
            self.error(ErrorCode::OutOfMemory);
            return;
        }
        if let Some(state) = self.shadow.textures.textures.get_mut(&texture) {
            let old = std::mem::replace(&mut state.bytes, bytes);
            self.page.refund(&self.shared, old, old);
            state.images = images.into_iter().collect();
            state.immutable = Some(levels);
        }
        self.record(&Command::Ext(ExtCommand::CompressedTexStorage {
            target,
            levels,
            format,
            size,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{at_blocks, whole_blocks};

    #[test]
    fn levels_are_whole_blocks_of_level_0() {
        assert!(whole_blocks(8, 0, 4) && !whole_blocks(6, 0, 4) && whole_blocks(0, 0, 4));
        assert!(whole_blocks(6, 1, 4) && whole_blocks(2, 1, 4) && !whole_blocks(3, 1, 4));
        assert!(whole_blocks(1, 2, 4) && whole_blocks(3, 2, 4));
    }

    #[test]
    fn regions_start_and_end_at_blocks_or_the_edge() {
        assert!(at_blocks(0, 4, 6, 4) && at_blocks(4, 2, 6, 4) && at_blocks(0, 0, 6, 4));
        assert!(!at_blocks(0, 2, 6, 4) && !at_blocks(2, 4, 6, 4) && !at_blocks(4, 1, 6, 4));
        assert!(at_blocks(0, 5, 5, 8), "a block larger than the level");
    }
}
