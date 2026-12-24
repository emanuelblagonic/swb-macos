//! The extensions in the real GPU process (ADR 0181 section 2): the
//! extensions that `Ready` names, compressed images that a draw samples,
//! and the checks of the compressed commands, which the process makes
//! again on its own record of the images: a command that fails one loses
//! its context and nothing else, and the driver does not see it.
//!
//! The process is `swb --gpu-process` of this test build on the software
//! renderer of the tests. Run with `just check-webgl` (on macOS:
//! `tools/macos/check.sh`).

use std::path::Path;

use swb_gpu_ipc::{
    Channel, Command, CompressedFormat, ContextAttributes, Data, Event, ExtCommand, Extension,
    GpuHost, ImageTarget, InternalFormat, Loss, LossReason, PixelFormat, PixelStore, PixelType,
    ReadRequest, RenderbufferFormat, SizedFormat, TEST_DEADLINE, TextureParameter, TextureTarget,
};

const SIZE: u32 = 16;

fn host() -> GpuHost {
    GpuHost::for_tests(Some(Path::new(env!("CARGO_BIN_EXE_swb"))), TEST_DEADLINE)
}

fn context(channel: &mut Channel) -> u32 {
    let attributes = ContextAttributes {
        alpha: true,
        depth: false,
        stencil: false,
        antialias: false,
        preserve_drawing_buffer: false,
    };
    channel
        .create_context(attributes, SIZE, SIZE)
        .expect("a context")
}

/// Flushes and waits for the flush; gives the events.
fn complete(channel: &mut Channel) -> Vec<Event> {
    if let Some(sequence) = channel.flush().expect("a flush") {
        channel.wait_completed(sequence).expect("completed");
    }
    channel.take_events()
}

fn format(gl: u32) -> CompressedFormat {
    CompressedFormat::from_gl(gl).expect("a format of the table")
}

const DXT1: u32 = 0x83F0;
const DXT5: u32 = 0x83F3;

fn image(level: u32, gl: u32, size: [u32; 2], data: &[u8]) -> Command<'_> {
    Command::Ext(ExtCommand::CompressedTexImage {
        target: ImageTarget::Texture2d,
        level,
        format: format(gl),
        size: [size[0], size[1], 1],
        data: Data::Inline(data),
    })
}

fn region(gl: u32, offset: [u32; 2], size: [u32; 2], data: &[u8]) -> Command<'_> {
    Command::Ext(ExtCommand::CompressedTexSubImage {
        target: ImageTarget::Texture2d,
        level: 0,
        offset: [offset[0], offset[1], 0],
        size: [size[0], size[1], 1],
        format: format(gl),
        data: Data::Inline(data),
    })
}

fn bind(texture: u32) -> [Command<'static>; 2] {
    [
        Command::CreateTexture { texture },
        Command::BindTexture {
            target: TextureTarget::Texture2d,
            texture: Some(texture),
        },
    ]
}

/// Runs `commands` in a new context: whether the context is lost for a
/// bad command, and the events.
fn outcome(channel: &mut Channel, commands: &[Command<'_>]) -> (bool, Vec<Event>) {
    let context = context(channel);
    for command in commands {
        channel.record(context, command).expect("a record");
    }
    let events = complete(channel);
    let lost = events.contains(&Event::ContextLost {
        context,
        loss: Loss::Gpu(LossReason::BadCommand),
    });
    assert_eq!(lost, channel.is_lost(context), "{events:?}");
    (lost, events)
}

/// True if the context is lost for a bad command after `commands`.
fn loses(channel: &mut Channel, commands: &[Command<'_>]) -> bool {
    let (lost, events) = outcome(channel, commands);
    // No driver error: the process let nothing bad through.
    let errors = events.iter().any(|e| matches!(e, Event::Errors { .. }));
    assert!(!errors, "a driver error: {events:?}");
    lost
}

#[test]
fn ready_names_the_extensions_of_the_driver() {
    let host = host();
    let ready = host.ready().expect("the GPU process is ready");
    let has = |extension: Extension| ready.extensions.has(extension);
    // Both renderers of the tests (Apple's software renderer, llvmpipe)
    // render to floats and have S3TC.
    assert!(has(Extension::ColorBufferFloat) && has(Extension::ColorBufferHalfFloat));
    assert!(has(Extension::TextureFloatLinear) && has(Extension::FloatBlend));
    assert!(has(Extension::CompressedTextureS3tc));
    assert!(
        has(Extension::TextureFilterAnisotropic) == (ready.max_anisotropy >= 1.0),
        "{}",
        ready.max_anisotropy
    );
    // Never the browser's own or the names of WebGL 1.
    assert!(!has(Extension::LoseContext) && !has(Extension::TextureFloat));
    // A float format has sample counts only with its extension.
    assert!(
        ready
            .samples
            .iter()
            .any(|s| s.format == RenderbufferFormat::Rgba16f)
    );
    if cfg!(target_os = "macos") {
        assert!(has(Extension::CompressedTextureS3tcSrgb) && has(Extension::DepthClamp));
        assert!(!has(Extension::CompressedTextureAstc) && !has(Extension::CompressedTextureEtc));
    }
}

#[test]
fn compressed_images_and_storage_reach_the_driver() {
    let host = host();
    let mut channel = Channel::new(&host);
    // A block of DXT1 with both colors red (565: 0xF800).
    let red = [0x00, 0xF8, 0x00, 0xF8, 0, 0, 0, 0];
    let four = [red, red, red, red].concat();
    let [create, bind_it] = bind(1);
    let [create_2, bind_2] = bind(2);
    assert!(!loses(
        &mut channel,
        &[
            create,
            bind_it,
            image(0, DXT1, [8, 8], &four),
            image(1, DXT1, [4, 4], &red),
            // An empty image, and a level of 2 x 2 texels (level 1 of 4 x 4).
            image(3, DXT1, [0, 0], &[]),
            image(1, DXT1, [2, 2], &red),
            image(0, DXT1, [8, 8], &four),
            region(DXT1, [4, 4], [4, 4], &red),
            region(DXT1, [0, 0], [8, 8], &four),
            region(DXT1, [0, 0], [0, 0], &[]),
            // Another format replaces the level.
            image(0, DXT5, [4, 4], &[0; 16]),
            region(DXT5, [0, 0], [4, 4], &[0; 16]),
            create_2,
            bind_2,
            Command::Ext(ExtCommand::CompressedTexStorage {
                target: TextureTarget::Texture2d,
                levels: 4,
                format: format(DXT1),
                size: [8, 8, 1],
            }),
            region(DXT1, [0, 0], [8, 8], &four),
            Command::TexParameterFloat {
                target: TextureTarget::Texture2d,
                parameter: TextureParameter::MaxAnisotropy,
                // Over every driver's maximum: the process lowers it.
                value: 1000.0,
            },
        ]
    ));
}

/// `commands` after a texture is made and bound to `TEXTURE_2D`.
fn on_texture(commands: Vec<Command<'_>>) -> Vec<Command<'_>> {
    let mut all = bind(1).to_vec();
    all.extend(commands);
    all
}

/// The bytes of four blocks of zeros of DXT1 (an 8 x 8 image).
const FOUR: [u8; 32] = [0; 32];
/// One block.
const BLOCK: [u8; 8] = [0; 8];

/// `commands` after an 8 x 8 image of DXT1 at level 0 of a bound texture.
fn on_image(commands: Vec<Command<'_>>) -> Vec<Command<'_>> {
    let mut all = on_texture(vec![image(0, DXT1, [8, 8], &FOUR)]);
    all.extend(commands);
    all
}

fn storage(target: TextureTarget, levels: u32, size: [u32; 3]) -> Command<'static> {
    Command::Ext(ExtCommand::CompressedTexStorage {
        target,
        levels,
        format: format(DXT1),
        size,
    })
}

#[test]
fn a_bad_compressed_image_or_storage_loses_its_context_only() {
    let host = host();
    let mut channel = Channel::new(&host);
    let d2 = TextureTarget::Texture2d;
    let d3 = TextureTarget::Texture3d;
    let cases = [
        ("no texture is bound", vec![image(0, DXT1, [4, 4], &BLOCK)]),
        (
            "an image that is not whole blocks",
            on_texture(vec![image(0, DXT1, [5, 5], &FOUR)]),
        ),
        (
            "a level that is not whole blocks at level 0",
            on_texture(vec![image(1, DXT1, [3, 3], &BLOCK)]),
        ),
        (
            "storage that is not whole blocks",
            on_texture(vec![storage(d2, 1, [6, 6, 1])]),
        ),
        (
            "storage with too many levels",
            on_texture(vec![storage(d2, 5, [8, 8, 1])]),
        ),
        (
            "an S3TC format in a 3D texture",
            vec![
                Command::CreateTexture { texture: 1 },
                Command::BindTexture {
                    target: d3,
                    texture: Some(1),
                },
                storage(d3, 1, [4, 4, 4]),
            ],
        ),
    ];
    for (name, commands) in &cases {
        assert!(loses(&mut channel, commands), "{name}");
    }
    // An extension that the driver does not have: its enums are refused.
    let ready = host.ready().expect("ready");
    let missing = [0x93B0, 0x9274, 0x8E8C, 0x8DBB]
        .into_iter()
        .map(format)
        .find(|f| !ready.extensions.has(f.extension()));
    if let Some(missing) = missing {
        let [_, _, bytes] = missing.block();
        let data = vec![0u8; bytes as usize];
        let commands = on_texture(vec![image(0, missing.gl(), [4, 4], &data)]);
        assert!(loses(&mut channel, &commands), "{missing:?}");
    }
    if !ready.extensions.has(Extension::TextureNorm16) {
        let norm16 = Command::TexStorage2d {
            target: d2,
            levels: 1,
            format: SizedFormat::R16,
            width: 4,
            height: 4,
        };
        assert!(loses(&mut channel, &on_texture(vec![norm16])));
    }
}

/// An image of `RGBA8` without data at `level` of `TEXTURE_2D`.
fn pixels(level: u32, size: [u32; 2]) -> Command<'static> {
    Command::TexImage {
        target: ImageTarget::Texture2d,
        level,
        internal: InternalFormat::Sized(SizedFormat::Rgba8),
        size: [size[0], size[1], 1],
        format: PixelFormat::Rgba,
        kind: PixelType::UnsignedByte,
        store: PixelStore::TIGHT,
        pixels: None,
    }
}

/// `texStorage2D` of `RGBA8`.
fn pixel_storage(levels: u32, size: u32) -> Command<'static> {
    Command::TexStorage2d {
        target: TextureTarget::Texture2d,
        levels,
        format: SizedFormat::Rgba8,
        width: size,
        height: size,
    }
}

/// One block of DXT1 at the origin of `level`.
fn block_at(level: u32) -> Command<'static> {
    Command::Ext(ExtCommand::CompressedTexSubImage {
        target: ImageTarget::Texture2d,
        level,
        offset: [0; 3],
        size: [4, 4, 1],
        format: format(DXT1),
        data: Data::Inline(&BLOCK),
    })
}

/// The storage of a texture is immutable: the driver refuses a second
/// storage and a new image, so the record of the process must not change
/// (it took the size of a second storage before, and checked regions with
/// it). The compressed ones lose the context. The driver's error for the
/// others goes to the page, and the record still has the first storage.
#[test]
fn a_texture_with_storage_takes_no_storage_and_no_image() {
    let host = host();
    let mut channel = Channel::new(&host);
    let d2 = TextureTarget::Texture2d;
    let compressed = || storage(d2, 1, [8, 8, 1]);
    let cases = [
        (
            "compressed storage twice",
            vec![compressed(), storage(d2, 1, [16, 16, 1])],
        ),
        (
            "compressed storage after storage of pixels",
            vec![pixel_storage(1, 8), storage(d2, 1, [16, 16, 1])],
        ),
        (
            "a compressed image for compressed storage",
            vec![compressed(), image(0, DXT1, [8, 8], &FOUR)],
        ),
        (
            "a compressed image for a storage of pixels",
            vec![pixel_storage(1, 8), image(0, DXT1, [8, 8], &FOUR)],
        ),
    ];
    for (name, commands) in cases {
        assert!(loses(&mut channel, &on_texture(commands)), "{name}");
    }
    // The storage itself takes regions, also at its last level.
    let commands = on_texture(vec![storage(d2, 2, [8, 8, 1]), block_at(0), block_at(1)]);
    assert!(!loses(&mut channel, &commands));
    let commands = on_texture(vec![storage(d2, 2, [8, 8, 1]), block_at(2)]);
    assert!(loses(&mut channel, &commands), "a level after the storage");

    // Commands of pixels that the driver refuses for the compressed
    // storage: an error for the page, and the 8 x 8 image stays in the
    // record. A region inside it is let through; one that only a 16 x 16
    // image would hold is not.
    let inside = region(DXT1, [4, 4], [4, 4], &BLOCK);
    let outside = region(DXT1, [8, 8], [4, 4], &BLOCK);
    let refused = [
        ("storage of pixels", pixel_storage(1, 16)),
        ("an image of pixels", pixels(0, [16, 16])),
        (
            "storage of pixels with too many levels",
            pixel_storage(5, 8),
        ),
    ];
    for (name, command) in refused {
        let commands = on_texture(vec![compressed(), command.clone(), inside.clone()]);
        let (lost, events) = outcome(&mut channel, &commands);
        assert!(!lost, "{name}: {events:?}");
        let errors = events.iter().any(|e| matches!(e, Event::Errors { .. }));
        assert!(errors, "{name}: the driver refuses it: {events:?}");
        let commands = on_texture(vec![compressed(), command, outside.clone()]);
        assert!(outcome(&mut channel, &commands).0, "{name}");
    }
}

/// `generateMipmap` puts images of pixels at the levels of its chain: a
/// compressed image that was there is gone (its record stayed before, and
/// a region for it reached the driver). The levels outside the chain keep
/// their images.
///
/// The textures of this test have a compressed image above a level 0 of
/// pixels. OpenGL ES takes a region for such an image; Apple's OpenGL
/// answers `INVALID_OPERATION`. So the commands that the process lets
/// through are checked with [`outcome`] (not lost), without the rule of
/// [`loses`] that the driver has no error.
#[test]
fn mipmaps_replace_the_compressed_images_of_their_levels() {
    let host = host();
    let mut channel = Channel::new(&host);
    let mipmaps = Command::GenerateMipmap {
        target: TextureTarget::Texture2d,
    };
    let max_level = |value| Command::TexParameter {
        target: TextureTarget::Texture2d,
        parameter: TextureParameter::MaxLevel,
        value,
    };
    // Level 0 of pixels, level 1 compressed.
    let mixed = || vec![pixels(0, [8, 8]), image(1, DXT1, [4, 4], &BLOCK)];
    let with = |more: Vec<Command<'static>>| {
        let mut all = mixed();
        all.extend(more);
        on_texture(all)
    };
    assert!(!outcome(&mut channel, &with(vec![block_at(1)])).0);
    assert!(
        loses(&mut channel, &with(vec![mipmaps.clone(), block_at(1)])),
        "a region of a level that mipmaps replaced"
    );
    assert!(
        loses(&mut channel, &on_image(vec![mipmaps.clone()])),
        "mipmaps of a compressed image"
    );
    // `TEXTURE_MAX_LEVEL` 0: the chain has no level, the image stays.
    let kept = with(vec![max_level(0), mipmaps.clone(), block_at(1)]);
    assert!(!outcome(&mut channel, &kept).0);
    // The chain of 2 x 2 ends at level 1: level 3 keeps its image.
    let after = on_texture(vec![
        pixels(0, [2, 2]),
        image(3, DXT1, [4, 4], &BLOCK),
        mipmaps,
        block_at(3),
    ]);
    assert!(!outcome(&mut channel, &after).0);
}

#[test]
fn a_bad_compressed_region_loses_its_context_only() {
    let host = host();
    let mut channel = Channel::new(&host);
    let pixels = Command::TexStorage2d {
        target: TextureTarget::Texture2d,
        levels: 1,
        format: SizedFormat::Rgba8,
        width: 8,
        height: 8,
    };
    let good = region(DXT1, [0, 0], [4, 4], &BLOCK);
    let cases = [
        ("a level without an image", on_texture(vec![good.clone()])),
        (
            "another format",
            on_image(vec![region(DXT5, [0, 0], [4, 4], &[0; 16])]),
        ),
        (
            "outside its image",
            on_image(vec![region(DXT1, [8, 0], [4, 4], &BLOCK)]),
        ),
        (
            "inside a block",
            on_image(vec![region(DXT1, [0, 0], [2, 2], &BLOCK)]),
        ),
        (
            "an image that pixels replaced",
            on_image(vec![pixels, good.clone()]),
        ),
        (
            "the texture of another unit",
            on_image(vec![Command::ActiveTexture { unit: 1 }, good.clone()]),
        ),
        (
            "a deleted texture",
            on_image(vec![Command::DeleteTexture { texture: 1 }, good.clone()]),
        ),
    ];
    for (name, commands) in &cases {
        assert!(loses(&mut channel, commands), "{name}");
    }
    assert!(!loses(&mut channel, &on_image(vec![good])));
    // The channel still works: a new context reads its cleared pixels.
    let context = context(&mut channel);
    let request = ReadRequest::Pixels {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
        format: PixelFormat::Rgba,
        kind: PixelType::UnsignedByte,
        pack: PixelStore::TIGHT,
        offset: 0,
    };
    assert_eq!(
        channel.read(context, request, 4).expect("readPixels"),
        [0; 4]
    );
}
