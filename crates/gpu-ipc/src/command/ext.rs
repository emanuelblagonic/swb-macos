//! The commands of ADR 0181: compressed textures. They are one variant of
//! [`Command`] ([`Command::Ext`]) with operation numbers from
//! [`FIRST_OP`] on, so that the records of other work can take the
//! numbers below.
//!
//! The decoder checks what a record alone can show: the enums, the sizes
//! against the protocol's limits, and that the data of a compressed image
//! has exactly the bytes of its blocks
//! ([`CompressedFormat::image_size`]). The GPU process checks the rest
//! against the texture (ADR 0181 section 2).

use super::{
    Command, Data, MAX_3D_TEXTURE_SIZE, MAX_LEVELS, MAX_TEXTURE_SIZE, image_limits, read_data,
    read_enum, read_side, read_texture_target, write_data,
};
use crate::Error;
use crate::compressed::CompressedFormat;
use crate::enums::{Capability, ImageTarget, InternalFormat, TextureParameter, TextureTarget};
use crate::extensions::Extension;
use crate::wire::{Reader, Writer};

/// The first operation number of an [`ExtCommand`].
pub(super) const FIRST_OP: u32 = 128;

const COMPRESSED_TEX_IMAGE: u32 = 128;
const COMPRESSED_TEX_SUB_IMAGE: u32 = 129;
const COMPRESSED_TEX_STORAGE: u32 = 130;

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
}

impl ExtCommand<'_> {
    /// The operation number.
    pub(super) fn op(&self) -> u32 {
        match self {
            ExtCommand::CompressedTexImage { .. } => COMPRESSED_TEX_IMAGE,
            ExtCommand::CompressedTexSubImage { .. } => COMPRESSED_TEX_SUB_IMAGE,
            ExtCommand::CompressedTexStorage { .. } => COMPRESSED_TEX_STORAGE,
        }
    }

    /// The data of the command, for the encoder's size check.
    pub(super) fn data(&self) -> Option<&Data<'_>> {
        match self {
            ExtCommand::CompressedTexImage { data, .. }
            | ExtCommand::CompressedTexSubImage { data, .. } => Some(data),
            ExtCommand::CompressedTexStorage { .. } => None,
        }
    }

    /// The payload of the record.
    pub(super) fn encode(&self, w: &mut Writer) {
        match self {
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
        }
    }

    /// The extension whose enums the command has.
    fn extension(&self) -> Extension {
        match self {
            ExtCommand::CompressedTexImage { format, .. }
            | ExtCommand::CompressedTexSubImage { format, .. }
            | ExtCommand::CompressedTexStorage { format, .. } => format.extension(),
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
            Command::Ext(command) => one(command.extension()),
            Command::TexStorage2d { format, .. }
            | Command::TexStorage3d { format, .. }
            | Command::TexImage {
                internal: InternalFormat::Sized(format),
                ..
            } => format.extension().map_or(&[], one),
            Command::RenderbufferStorage { format, .. } => format.extensions(),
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
    _ids: &dyn super::Ids,
    transfer_len: u64,
) -> Result<ExtCommand<'a>, Error> {
    Ok(match op {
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
