//! The commands of ADR 0181: compressed textures, and the pixel transfers
//! that read or write the buffer bound to a pixel buffer target (ADR 0181
//! section 3) in the place of bytes of the record. They are one variant of
//! [`Command`] ([`Command::Ext`]) with operation numbers from
//! [`FIRST_OP`] on, so that the records of other work can take the
//! numbers below.
//!
//! The decoder checks what a record alone can show: the enums, the sizes
//! against the protocol's limits, and that the data of a compressed image
//! has exactly the bytes of its blocks
//! ([`CompressedFormat::image_size`]). The GPU process checks the rest
//! against the texture (ADR 0181 section 2). No record can show whether a
//! transfer fits its buffer: the GPU process checks that against the size
//! of the buffer before the driver runs the transfer.

use super::decode::{
    image_limits, read_data, read_enum, read_side, read_store, read_texture_target,
};
use super::encode::write_data;
use super::feedback::{self, FeedbackCommand};
use super::{Command, Data, MAX_3D_TEXTURE_SIZE, MAX_LEVELS, MAX_TEXTURE_SIZE, PixelStore};
use crate::Error;
use crate::compressed::CompressedFormat;
use crate::enums::{
    Capability, ImageTarget, InternalFormat, PixelFormat, PixelType, RenderbufferFormat,
    TextureParameter, TextureTarget,
};
use crate::extensions::Extension;
use crate::wire::{Reader, Writer};

/// The first operation number of an [`ExtCommand`].
pub(super) const FIRST_OP: u32 = 128;

const COMPRESSED_TEX_IMAGE: u32 = 128;
const COMPRESSED_TEX_SUB_IMAGE: u32 = 129;
const COMPRESSED_TEX_STORAGE: u32 = 130;
const PACK_PIXELS: u32 = 131;
const UNPACK_IMAGE: u32 = 132;
const UNPACK_SUB_IMAGE: u32 = 133;
const UNPACK_COMPRESSED_IMAGE: u32 = 134;
const UNPACK_COMPRESSED_SUB_IMAGE: u32 = 135;
// 136 to 144: `feedback.rs`.
const DRAWING_FORMAT: u32 = 145;

/// The color formats that `drawingBufferStorage` takes (WebGL 1
/// "The Drawing Buffer").
pub const DRAWING_FORMATS: [RenderbufferFormat; 3] = [
    RenderbufferFormat::Rgba8,
    RenderbufferFormat::Srgb8Alpha8,
    RenderbufferFormat::Rgba16f,
];

/// The largest offset into a buffer (`GLintptr` of a page is at most
/// 2^53; a buffer is far smaller).
const MAX_BUFFER_OFFSET: u64 = 1 << 53;

/// A command of ADR 0181.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ExtCommand<'a> {
    /// `compressedTexImage2D` and `compressedTexImage3D`: the image
    /// `level` of `target` with `size` (width, height, depth; depth 1 for
    /// a 2D target). A size with a 0 gives the level no image.
    CompressedTexImage {
        target: ImageTarget,
        level: u32,
        format: CompressedFormat,
        size: [u32; 3],
        data: Data<'a>,
    },
    /// `compressedTexSubImage2D` and `compressedTexSubImage3D`.
    CompressedTexSubImage {
        target: ImageTarget,
        level: u32,
        offset: [u32; 3],
        size: [u32; 3],
        format: CompressedFormat,
        data: Data<'a>,
    },
    /// `texStorage2D` and `texStorage3D` with a compressed format; the
    /// GPU process fills the levels with blocks of zeros.
    CompressedTexStorage {
        target: TextureTarget,
        levels: u32,
        format: CompressedFormat,
        size: [u32; 3],
    },
    /// `readPixels` into the buffer bound to `PIXEL_PACK_BUFFER`, from
    /// the byte `offset` of the buffer (the `pack` parameters have no
    /// image height or image skips). The browser cuts the rectangle to
    /// the read framebuffer.
    PackPixels {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        format: PixelFormat,
        kind: PixelType,
        pack: PixelStore,
        offset: u64,
    },
    /// `texImage2D` and `texImage3D` with the pixels of the buffer bound
    /// to `PIXEL_UNPACK_BUFFER` from the byte `source` on (as
    /// [`Command::TexImage`] with data).
    UnpackImage {
        target: ImageTarget,
        level: u32,
        internal: InternalFormat,
        size: [u32; 3],
        format: PixelFormat,
        kind: PixelType,
        store: PixelStore,
        source: u64,
    },
    /// `texSubImage2D` and `texSubImage3D` from the pixel unpack buffer.
    UnpackSubImage {
        target: ImageTarget,
        level: u32,
        offset: [u32; 3],
        size: [u32; 3],
        format: PixelFormat,
        kind: PixelType,
        store: PixelStore,
        source: u64,
    },
    /// `compressedTexImage2D/3D` from the pixel unpack buffer: the bytes
    /// of the blocks of `size` from `source` on.
    UnpackCompressedImage {
        target: ImageTarget,
        level: u32,
        format: CompressedFormat,
        size: [u32; 3],
        source: u64,
    },
    /// `compressedTexSubImage2D/3D` from the pixel unpack buffer.
    UnpackCompressedSubImage {
        target: ImageTarget,
        level: u32,
        offset: [u32; 3],
        size: [u32; 3],
        format: CompressedFormat,
        source: u64,
    },
    /// A transform feedback command (ADR 0181 section 4).
    Feedback(FeedbackCommand<'a>),
    /// `drawingBufferStorage`: the color format that the drawing buffer
    /// has from its next resize on (one of [`DRAWING_FORMATS`]; the
    /// browser sends the resize with the next record).
    DrawingFormat { format: RenderbufferFormat },
}

impl ExtCommand<'_> {
    /// The operation number.
    pub(super) fn op(&self) -> u32 {
        match self {
            ExtCommand::Feedback(command) => command.op(),
            ExtCommand::DrawingFormat { .. } => DRAWING_FORMAT,
            ExtCommand::CompressedTexImage { .. } => COMPRESSED_TEX_IMAGE,
            ExtCommand::CompressedTexSubImage { .. } => COMPRESSED_TEX_SUB_IMAGE,
            ExtCommand::CompressedTexStorage { .. } => COMPRESSED_TEX_STORAGE,
            ExtCommand::PackPixels { .. } => PACK_PIXELS,
            ExtCommand::UnpackImage { .. } => UNPACK_IMAGE,
            ExtCommand::UnpackSubImage { .. } => UNPACK_SUB_IMAGE,
            ExtCommand::UnpackCompressedImage { .. } => UNPACK_COMPRESSED_IMAGE,
            ExtCommand::UnpackCompressedSubImage { .. } => UNPACK_COMPRESSED_SUB_IMAGE,
        }
    }

    /// The data of the command, for the encoder's size check.
    pub(super) fn data(&self) -> Option<&Data<'_>> {
        match self {
            ExtCommand::CompressedTexImage { data, .. }
            | ExtCommand::CompressedTexSubImage { data, .. } => Some(data),
            _ => None,
        }
    }

    /// The payload of the record.
    pub(super) fn encode(&self, w: &mut Writer) {
        match self {
            ExtCommand::Feedback(command) => command.encode(w),
            ExtCommand::DrawingFormat { format } => w.u32(format.gl()),
            ExtCommand::CompressedTexImage {
                target,
                level,
                format,
                size,
                data,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                w.u32(format.gl());
                for &v in size {
                    w.u32(v);
                }
                write_data(w, data);
            }
            ExtCommand::CompressedTexSubImage {
                target,
                level,
                offset,
                size,
                format,
                data,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                offset.iter().chain(size).for_each(|&v| w.u32(v));
                w.u32(format.gl());
                write_data(w, data);
            }
            ExtCommand::CompressedTexStorage {
                target,
                levels,
                format,
                size,
            } => {
                w.u32(target.gl());
                w.u32(*levels);
                w.u32(format.gl());
                for &v in size {
                    w.u32(v);
                }
            }
            other => other.encode_pixel_buffer(w),
        }
    }

    /// The payload of a record that names a range of a pixel buffer.
    fn encode_pixel_buffer(&self, w: &mut Writer) {
        match self {
            ExtCommand::PackPixels {
                x,
                y,
                width,
                height,
                format,
                kind,
                pack,
                offset,
            } => {
                w.i32(*x);
                w.i32(*y);
                w.u32(*width);
                w.u32(*height);
                w.u32(format.gl());
                w.u32(kind.gl());
                pack.encode(w);
                w.u64(*offset);
            }
            ExtCommand::UnpackImage {
                target,
                level,
                internal,
                size,
                format,
                kind,
                store,
                source,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                w.u32(internal.gl());
                for &v in size {
                    w.u32(v);
                }
                w.u32(format.gl());
                w.u32(kind.gl());
                store.encode(w);
                w.u64(*source);
            }
            ExtCommand::UnpackSubImage {
                target,
                level,
                offset,
                size,
                format,
                kind,
                store,
                source,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                for &v in offset.iter().chain(size) {
                    w.u32(v);
                }
                w.u32(format.gl());
                w.u32(kind.gl());
                store.encode(w);
                w.u64(*source);
            }
            ExtCommand::UnpackCompressedImage {
                target,
                level,
                format,
                size,
                source,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                w.u32(format.gl());
                for &v in size {
                    w.u32(v);
                }
                w.u64(*source);
            }
            ExtCommand::UnpackCompressedSubImage {
                target,
                level,
                offset,
                size,
                format,
                source,
            } => {
                w.u32(target.gl());
                w.u32(*level);
                for &v in offset.iter().chain(size) {
                    w.u32(v);
                }
                w.u32(format.gl());
                w.u64(*source);
            }
            // The records with data and the others: `encode`.
            ExtCommand::CompressedTexImage { .. }
            | ExtCommand::CompressedTexSubImage { .. }
            | ExtCommand::CompressedTexStorage { .. }
            | ExtCommand::Feedback(_)
            | ExtCommand::DrawingFormat { .. } => {}
        }
    }

    /// The extension whose enums the command has, if it has one.
    fn extension(&self) -> Option<Extension> {
        match self {
            ExtCommand::CompressedTexImage { format, .. }
            | ExtCommand::CompressedTexSubImage { format, .. }
            | ExtCommand::CompressedTexStorage { format, .. }
            | ExtCommand::UnpackCompressedImage { format, .. }
            | ExtCommand::UnpackCompressedSubImage { format, .. } => Some(format.extension()),
            ExtCommand::UnpackImage {
                internal: InternalFormat::Sized(format),
                ..
            } => format.extension(),
            _ => None,
        }
    }
}

impl Command<'_> {
    /// The extensions of which the driver must have one for the command:
    /// its format, parameter or capability belongs to them. Empty for a
    /// command of OpenGL ES 3.0. The GPU process refuses a command whose
    /// extensions it did not report in `Ready`.
    pub fn extensions(&self) -> &'static [Extension] {
        const fn one(extension: Extension) -> &'static [Extension] {
            match extension {
                Extension::TextureNorm16 => &[Extension::TextureNorm16],
                Extension::CompressedTextureS3tc => &[Extension::CompressedTextureS3tc],
                Extension::CompressedTextureS3tcSrgb => &[Extension::CompressedTextureS3tcSrgb],
                Extension::TextureCompressionRgtc => &[Extension::TextureCompressionRgtc],
                Extension::TextureCompressionBptc => &[Extension::TextureCompressionBptc],
                Extension::CompressedTextureEtc => &[Extension::CompressedTextureEtc],
                Extension::CompressedTextureAstc => &[Extension::CompressedTextureAstc],
                Extension::TextureFilterAnisotropic => &[Extension::TextureFilterAnisotropic],
                Extension::DepthClamp => &[Extension::DepthClamp],
                // No command has an enum of the other extensions.
                _ => &[],
            }
        }
        match self {
            Command::RenderbufferStorage { format, .. }
            | Command::Ext(ExtCommand::DrawingFormat { format }) => format.extensions(),
            Command::Ext(command) => command.extension().map_or(&[], one),
            Command::TexStorage2d { format, .. }
            | Command::TexStorage3d { format, .. }
            | Command::TexImage {
                internal: InternalFormat::Sized(format),
                ..
            } => format.extension().map_or(&[], one),
            Command::TexParameter { parameter, .. }
            | Command::TexParameterFloat { parameter, .. }
            | Command::SamplerParameter { parameter, .. }
            | Command::SamplerParameterFloat { parameter, .. }
                if *parameter == TextureParameter::MaxAnisotropy =>
            {
                one(Extension::TextureFilterAnisotropic)
            }
            Command::Enable { capability } | Command::Disable { capability }
                if *capability == Capability::DepthClamp =>
            {
                one(Extension::DepthClamp)
            }
            _ => &[],
        }
    }
}

/// An offset into a buffer.
fn read_offset(r: &mut Reader<'_>) -> Result<u64, Error> {
    let value = r.u64()?;
    if value > MAX_BUFFER_OFFSET {
        return Err(Error::OutOfRange {
            what: "buffer offset",
            value,
        });
    }
    Ok(value)
}

fn read_format(r: &mut Reader<'_>) -> Result<CompressedFormat, Error> {
    read_enum(r, "compressed format", CompressedFormat::from_gl)
}

/// A region of an image of `target`: three numbers within the protocol's
/// limits (the third at most 1 for a 2D target when `size` is set).
fn read_region(r: &mut Reader<'_>, target: ImageTarget, size: bool) -> Result<[u32; 3], Error> {
    let (sides, depth) = image_limits(target);
    let depth = if size || target.is_3d() { depth } else { 0 };
    Ok([
        r.u32_max("texture region", sides[0])?,
        r.u32_max("texture region", sides[1])?,
        r.u32_max("texture region", depth)?,
    ])
}

/// The data of an image of `format` and `size`: exactly the bytes of its
/// blocks.
fn read_image_data<'a>(
    r: &mut Reader<'a>,
    transfer_len: u64,
    format: CompressedFormat,
    size: [u32; 3],
) -> Result<Data<'a>, Error> {
    let data = read_data(r, transfer_len)?;
    if format.image_size(size) != Some(data.len()) {
        return Err(Error::OutOfRange {
            what: "compressed image data",
            value: data.len(),
        });
    }
    Ok(data)
}

/// Decodes the payload of a record of operation `op` (at least
/// [`FIRST_OP`]).
pub(super) fn decode<'a>(
    op: u32,
    r: &mut Reader<'a>,
    ids: &dyn super::Ids,
    transfer_len: u64,
) -> Result<ExtCommand<'a>, Error> {
    Ok(match op {
        feedback::FIRST_OP..=feedback::LAST_OP => {
            ExtCommand::Feedback(feedback::decode(op, r, ids)?)
        }
        DRAWING_FORMAT => {
            let what = "drawing buffer format";
            let format = read_enum(r, what, RenderbufferFormat::from_gl)?;
            if !DRAWING_FORMATS.contains(&format) {
                let value = format.gl();
                return Err(Error::BadEnum { what, value });
            }
            ExtCommand::DrawingFormat { format }
        }
        COMPRESSED_TEX_IMAGE => {
            let target = read_enum(r, "image target", ImageTarget::from_gl)?;
            let level = r.u32_max("level", MAX_LEVELS - 1)?;
            let format = read_format(r)?;
            let size = read_region(r, target, true)?;
            ExtCommand::CompressedTexImage {
                target,
                level,
                format,
                size,
                data: read_image_data(r, transfer_len, format, size)?,
            }
        }
        COMPRESSED_TEX_SUB_IMAGE => {
            let target = read_enum(r, "image target", ImageTarget::from_gl)?;
            let level = r.u32_max("level", MAX_LEVELS - 1)?;
            let offset = read_region(r, target, false)?;
            let size = read_region(r, target, true)?;
            let format = read_format(r)?;
            ExtCommand::CompressedTexSubImage {
                target,
                level,
                offset,
                size,
                format,
                data: read_image_data(r, transfer_len, format, size)?,
            }
        }
        COMPRESSED_TEX_STORAGE => {
            let target = read_texture_target(
                r,
                &[
                    TextureTarget::Texture2d,
                    TextureTarget::CubeMap,
                    TextureTarget::Texture3d,
                    TextureTarget::Texture2dArray,
                ],
            )?;
            let levels = read_side(r, MAX_LEVELS)?;
            let format = read_format(r)?;
            let (side, depth) = match target {
                TextureTarget::Texture3d => (MAX_3D_TEXTURE_SIZE, MAX_3D_TEXTURE_SIZE),
                TextureTarget::Texture2dArray => (MAX_TEXTURE_SIZE, MAX_3D_TEXTURE_SIZE),
                _ => (MAX_TEXTURE_SIZE, 1),
            };
            ExtCommand::CompressedTexStorage {
                target,
                levels,
                format,
                size: [
                    read_side(r, side)?,
                    read_side(r, side)?,
                    read_side(r, depth)?,
                ],
            }
        }
        other => return decode_pixel_buffer(other, r),
    })
}

/// Decodes the payload of a record that names a range of a pixel buffer.
fn decode_pixel_buffer<'a>(op: u32, r: &mut Reader<'_>) -> Result<ExtCommand<'a>, Error> {
    Ok(match op {
        PACK_PIXELS => {
            let (x, y) = (r.i32()?, r.i32()?);
            let width = r.u32_max("read width", MAX_TEXTURE_SIZE)?;
            let height = r.u32_max("read height", MAX_TEXTURE_SIZE)?;
            let format = read_enum(r, "pixel format", PixelFormat::from_gl)?;
            let kind = read_enum(r, "pixel type", PixelType::from_gl)?;
            ExtCommand::PackPixels {
                x,
                y,
                width,
                height,
                format,
                kind,
                pack: read_store(r, ImageTarget::Texture2d)?,
                offset: read_offset(r)?,
            }
        }
        UNPACK_IMAGE => {
            let target = read_enum(r, "image target", ImageTarget::from_gl)?;
            let level = r.u32_max("level", MAX_LEVELS - 1)?;
            let internal = read_enum(r, "internal format", InternalFormat::from_gl)?;
            let size = read_region(r, target, true)?;
            if !target.is_3d() && size[2] != 1 {
                return Err(Error::OutOfRange {
                    what: "depth of a 2D image",
                    value: u64::from(size[2]),
                });
            }
            ExtCommand::UnpackImage {
                target,
                level,
                internal,
                size,
                format: read_enum(r, "pixel format", PixelFormat::from_gl)?,
                kind: read_enum(r, "pixel type", PixelType::from_gl)?,
                store: read_store(r, target)?,
                source: read_offset(r)?,
            }
        }
        UNPACK_SUB_IMAGE => {
            let target = read_enum(r, "image target", ImageTarget::from_gl)?;
            let level = r.u32_max("level", MAX_LEVELS - 1)?;
            let offset = read_region(r, target, false)?;
            let size = read_region(r, target, true)?;
            ExtCommand::UnpackSubImage {
                target,
                level,
                offset,
                size,
                format: read_enum(r, "pixel format", PixelFormat::from_gl)?,
                kind: read_enum(r, "pixel type", PixelType::from_gl)?,
                store: read_store(r, target)?,
                source: read_offset(r)?,
            }
        }
        UNPACK_COMPRESSED_IMAGE => {
            let target = read_enum(r, "image target", ImageTarget::from_gl)?;
            let level = r.u32_max("level", MAX_LEVELS - 1)?;
            let format = read_format(r)?;
            ExtCommand::UnpackCompressedImage {
                target,
                level,
                format,
                size: read_region(r, target, true)?,
                source: read_offset(r)?,
            }
        }
        UNPACK_COMPRESSED_SUB_IMAGE => {
            let target = read_enum(r, "image target", ImageTarget::from_gl)?;
            let level = r.u32_max("level", MAX_LEVELS - 1)?;
            let offset = read_region(r, target, false)?;
            let size = read_region(r, target, true)?;
            ExtCommand::UnpackCompressedSubImage {
                target,
                level,
                offset,
                size,
                format: read_format(r)?,
                source: read_offset(r)?,
            }
        }
        other => return Err(Error::UnknownCommand(other)),
    })
}

#[cfg(test)]
mod tests {
    use super::ExtCommand;
    use crate::compressed::CompressedFormat;
    use crate::enums::{
        Capability, ImageTarget, InternalFormat, PixelFormat, PixelType, RenderbufferFormat,
        SizedFormat, TextureParameter, TextureTarget,
    };
    use crate::extensions::Extension;
    use crate::{Command, Data, Decoder, Encoder, IdKind, Ids, PixelStore};

    struct NoIds;

    impl Ids for NoIds {
        fn contains(&self, _kind: IdKind, _id: u32) -> bool {
            true
        }
    }

    fn dxt1() -> CompressedFormat {
        CompressedFormat::from_gl(0x83F0).expect("DXT1 is in the table")
    }

    fn round_trip(command: &Command<'_>) -> Result<(), crate::Error> {
        let mut encoder = Encoder::new(4096);
        encoder.push(command)?;
        let mut decoder = Decoder::new(encoder.bytes(), 64);
        let decoded = decoder.next(&NoIds).expect("one record")?;
        assert_eq!(&decoded, command);
        assert!(decoder.next(&NoIds).is_none());
        Ok(())
    }

    #[test]
    fn the_records_round_trip() {
        let blocks = [7u8; 16];
        for command in [
            ExtCommand::CompressedTexImage {
                target: ImageTarget::Texture2d,
                level: 2,
                format: dxt1(),
                size: [8, 4, 1],
                data: Data::Inline(&blocks),
            },
            ExtCommand::CompressedTexImage {
                target: ImageTarget::CubeMapNegativeY,
                level: 0,
                format: dxt1(),
                size: [0, 0, 1],
                data: Data::Inline(&[]),
            },
            ExtCommand::CompressedTexSubImage {
                target: ImageTarget::Texture2dArray,
                level: 1,
                offset: [4, 8, 3],
                size: [4, 4, 2],
                format: dxt1(),
                data: Data::Transfer { offset: 8, len: 16 },
            },
            ExtCommand::CompressedTexStorage {
                target: TextureTarget::Texture2dArray,
                levels: 3,
                format: dxt1(),
                size: [16, 16, 5],
            },
        ] {
            round_trip(&Command::Ext(command)).expect("a valid record");
        }
    }

    #[test]
    fn pixel_buffer_commands_round_trip_and_are_checked() {
        let store = PixelStore {
            alignment: 8,
            row_length: 3,
            skip_pixels: 1,
            skip_rows: 2,
            ..PixelStore::TIGHT
        };
        let image = |target, size, store, source| ExtCommand::UnpackImage {
            target,
            level: 1,
            internal: InternalFormat::Sized(SizedFormat::Rgba8),
            size,
            format: PixelFormat::Rgba,
            kind: PixelType::UnsignedByte,
            store,
            source,
        };
        let deep = PixelStore {
            image_height: 4,
            skip_images: 1,
            ..store
        };
        let pack = |width, offset| ExtCommand::PackPixels {
            x: -3,
            y: 7,
            width,
            height: 2,
            format: PixelFormat::Rgba,
            kind: PixelType::UnsignedByte,
            pack: store,
            offset,
        };
        for command in [
            pack(4, 1 << 40),
            image(ImageTarget::Texture2d, [4, 2, 1], store, 12),
            image(ImageTarget::Texture3d, [4, 2, 3], deep, 0),
            ExtCommand::UnpackSubImage {
                target: ImageTarget::Texture2dArray,
                level: 0,
                offset: [1, 2, 3],
                size: [4, 5, 6],
                format: PixelFormat::Red,
                kind: PixelType::Float,
                store: deep,
                source: 4,
            },
            ExtCommand::UnpackCompressedImage {
                target: ImageTarget::CubeMapNegativeY,
                level: 2,
                format: dxt1(),
                size: [8, 8, 1],
                source: 9,
            },
            ExtCommand::UnpackCompressedSubImage {
                target: ImageTarget::Texture2d,
                level: 0,
                offset: [4, 0, 0],
                size: [4, 4, 1],
                format: dxt1(),
                source: 0,
            },
        ] {
            round_trip(&Command::Ext(command)).expect("a valid record");
        }
        // An offset no buffer has, a depth and image parameters on a 2D
        // target, a size outside the protocol's limits.
        let bad = [
            pack(4, (1 << 53) + 1),
            pack(1 << 20, 0),
            image(ImageTarget::Texture2d, [4, 2, 2], store, 0),
            image(ImageTarget::Texture2d, [4, 2, 1], deep, 0),
            image(ImageTarget::Texture2d, [4, 2, 1], store, u64::MAX),
        ];
        for command in bad {
            assert!(round_trip(&Command::Ext(command)).is_err(), "{command:?}");
        }
        assert_eq!(Command::Ext(pack(1, 0)).extensions(), []);
        assert_eq!(
            Command::Ext(image(ImageTarget::Texture2d, [1, 1, 1], store, 0)).extensions(),
            []
        );
    }

    #[test]
    fn the_drawing_format_is_one_of_three() {
        let format = |format| Command::Ext(ExtCommand::DrawingFormat { format });
        for wanted in super::DRAWING_FORMATS {
            assert!(round_trip(&format(wanted)).is_ok(), "{wanted:?}");
        }
        for other in [
            RenderbufferFormat::Rgb8,
            RenderbufferFormat::Rgba4,
            RenderbufferFormat::Rgba32f,
            RenderbufferFormat::Rgba8ui,
            RenderbufferFormat::DepthComponent16,
            RenderbufferFormat::Depth24Stencil8,
        ] {
            assert!(round_trip(&format(other)).is_err(), "{other:?}");
        }
        // The driver must have a float color buffer for the float format.
        assert_eq!(format(RenderbufferFormat::Rgba8).extensions(), []);
        assert_eq!(format(RenderbufferFormat::Srgb8Alpha8).extensions(), []);
        assert_eq!(
            format(RenderbufferFormat::Rgba16f).extensions(),
            [Extension::ColorBufferFloat, Extension::ColorBufferHalfFloat]
        );
    }

    #[test]
    fn the_decoder_refuses_data_of_another_length_and_bad_regions() {
        let blocks = [0u8; 16];
        let image = |size: [u32; 3], data: &'static [u8]| {
            Command::Ext(ExtCommand::CompressedTexImage {
                target: ImageTarget::Texture2d,
                level: 0,
                format: dxt1(),
                size,
                data: Data::Inline(data),
            })
        };
        assert!(round_trip(&image([4, 4, 1], &[0; 8])).is_ok());
        // Too few bytes, too many, a depth on a 2D target.
        assert!(round_trip(&image([8, 4, 1], &[0; 8])).is_err());
        assert!(round_trip(&image([2, 2, 1], &[])).is_err());
        assert!(round_trip(&image([4, 4, 2], &[0; 8])).is_err());
        let sub = |offset: [u32; 3]| {
            Command::Ext(ExtCommand::CompressedTexSubImage {
                target: ImageTarget::Texture2d,
                level: 0,
                offset,
                size: [8, 4, 1],
                format: dxt1(),
                data: Data::Inline(&blocks),
            })
        };
        assert!(round_trip(&sub([4, 0, 0])).is_ok());
        assert!(
            round_trip(&sub([4, 0, 1])).is_err(),
            "a layer of a 2D image"
        );
        assert!(round_trip(&sub([1 << 30, 0, 0])).is_err());
        let storage = |levels: u32, size: [u32; 3]| {
            Command::Ext(ExtCommand::CompressedTexStorage {
                target: TextureTarget::Texture2d,
                levels,
                format: dxt1(),
                size,
            })
        };
        assert!(round_trip(&storage(1, [4, 4, 1])).is_ok());
        assert!(round_trip(&storage(0, [4, 4, 1])).is_err());
        assert!(round_trip(&storage(1, [4, 0, 1])).is_err());
        assert!(round_trip(&storage(1, [4, 4, 2])).is_err());
    }

    #[test]
    fn commands_name_the_extensions_of_their_enums() {
        let ext = |c: &Command<'_>| c.extensions().to_vec();
        assert_eq!(
            ext(&Command::TexStorage2d {
                target: TextureTarget::Texture2d,
                levels: 1,
                format: SizedFormat::Rgba16Snorm,
                width: 1,
                height: 1,
            }),
            [Extension::TextureNorm16]
        );
        assert_eq!(
            ext(&Command::TexImage {
                target: ImageTarget::Texture2d,
                level: 0,
                internal: InternalFormat::Sized(SizedFormat::R16),
                size: [1, 1, 1],
                format: PixelFormat::Red,
                kind: PixelType::UnsignedShort,
                store: PixelStore::TIGHT,
                pixels: None,
            }),
            [Extension::TextureNorm16]
        );
        assert_eq!(
            ext(&Command::RenderbufferStorage {
                renderbuffer: 1,
                samples: 0,
                format: RenderbufferFormat::Rgba16f,
                width: 1,
                height: 1,
            }),
            [Extension::ColorBufferFloat, Extension::ColorBufferHalfFloat]
        );
        assert_eq!(
            ext(&Command::TexParameterFloat {
                target: TextureTarget::Texture2d,
                parameter: TextureParameter::MaxAnisotropy,
                value: 4.0,
            }),
            [Extension::TextureFilterAnisotropic]
        );
        assert_eq!(
            ext(&Command::Enable {
                capability: Capability::DepthClamp
            }),
            [Extension::DepthClamp]
        );
        assert_eq!(
            ext(&Command::Enable {
                capability: Capability::Blend
            }),
            []
        );
        assert_eq!(
            ext(&Command::Ext(ExtCommand::CompressedTexStorage {
                target: TextureTarget::Texture2d,
                levels: 1,
                format: dxt1(),
                size: [4, 4, 1],
            })),
            [Extension::CompressedTextureS3tc]
        );
    }
}
