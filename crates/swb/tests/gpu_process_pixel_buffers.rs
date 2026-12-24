//! Pixel buffer objects in the real GPU process (ADR 0181 section 3): a
//! pack into the buffer of `PIXEL_PACK_BUFFER` and uploads from the
//! buffer of `PIXEL_UNPACK_BUFFER`, and the checks of each transfer
//! against the size that the driver has for the buffer. A transfer that
//! does not end inside its buffer loses its context and nothing else, and
//! the driver does not see it. Bytes that a pack wrote are indices like
//! any others for the bounds of a draw.
//!
//! The process is `swb --gpu-process` of this test build on the software
//! renderer of the tests. Run with `just check-webgl` (on macOS:
//! `tools/macos/check.sh`).

use std::path::Path;

use swb_gpu_ipc::{
    Attachment, AttribType, BufferSource, BufferTarget, BufferUsage, Channel, Command,
    CompressedFormat, ContextAttributes, Data, DrawMode, ErrorCode, Event, ExtCommand,
    FramebufferTarget, GpuHost, ImageTarget, IndexType, InternalFormat, Loss, LossReason,
    PixelFormat, PixelStore, PixelType, ReadRequest, ShaderKind, SizedFormat, TEST_DEADLINE,
    TextureImageTarget, TextureTarget, encode_uniform_names,
};

const SIZE: u32 = 16;
const COLOR_BUFFER_BIT: u32 = 0x4000;
const GREEN: [u8; 4] = [0, 255, 0, 255];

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

/// A new buffer `id` with `source`, bound to `target`.
fn buffer(id: u32, target: BufferTarget, source: BufferSource<'_>) -> [Command<'_>; 3] {
    [
        Command::CreateBuffer { buffer: id },
        Command::BindBuffer {
            target,
            buffer: Some(id),
        },
        Command::BufferData {
            target,
            source,
            usage: BufferUsage::StaticDraw,
        },
    ]
}

/// A buffer of `size` zero bytes at `PIXEL_PACK_BUFFER`.
fn pack_buffer(size: u64) -> Vec<Command<'static>> {
    buffer(1, BufferTarget::PixelPack, BufferSource::Zeroed(size)).to_vec()
}

/// A buffer of `size` zero bytes at `PIXEL_UNPACK_BUFFER`, and a texture
/// bound to `target`.
fn unpack_buffer(size: u64, target: TextureTarget) -> Vec<Command<'static>> {
    let mut all = buffer(1, BufferTarget::PixelUnpack, BufferSource::Zeroed(size)).to_vec();
    all.push(Command::CreateTexture { texture: 1 });
    all.push(Command::BindTexture {
        target,
        texture: Some(1),
    });
    all
}

fn pack(size: [u32; 2], kind: PixelType, pack: PixelStore, offset: u64) -> Command<'static> {
    Command::Ext(ExtCommand::PackPixels {
        x: 0,
        y: 0,
        width: size[0],
        height: size[1],
        format: PixelFormat::Rgba,
        kind,
        pack,
        offset,
    })
}

fn bytes(size: [u32; 2], offset: u64) -> Command<'static> {
    pack(size, PixelType::UnsignedByte, PixelStore::TIGHT, offset)
}

fn image(target: ImageTarget, size: [u32; 3], store: PixelStore, source: u64) -> Command<'static> {
    Command::Ext(ExtCommand::UnpackImage {
        target,
        level: 0,
        internal: InternalFormat::Sized(SizedFormat::Rgba8),
        size,
        format: PixelFormat::Rgba,
        kind: PixelType::UnsignedByte,
        store,
        source,
    })
}

fn flat(size: [u32; 2], source: u64) -> Command<'static> {
    let size = [size[0], size[1], 1];
    image(ImageTarget::Texture2d, size, PixelStore::TIGHT, source)
}

fn region(size: [u32; 2], kind: PixelType, source: u64) -> Command<'static> {
    Command::Ext(ExtCommand::UnpackSubImage {
        target: ImageTarget::Texture2d,
        level: 0,
        offset: [0, 0, 0],
        size: [size[0], size[1], 1],
        format: PixelFormat::Rgba,
        kind,
        store: PixelStore::TIGHT,
        source,
    })
}

fn dxt1() -> CompressedFormat {
    CompressedFormat::from_gl(0x83F0).expect("a format of the table")
}

fn blocks(size: [u32; 2], source: u64) -> Command<'static> {
    Command::Ext(ExtCommand::UnpackCompressedImage {
        target: ImageTarget::Texture2d,
        level: 0,
        format: dxt1(),
        size: [size[0], size[1], 1],
        source,
    })
}

fn block_region(source: u64) -> Command<'static> {
    Command::Ext(ExtCommand::UnpackCompressedSubImage {
        target: ImageTarget::Texture2d,
        level: 0,
        offset: [0, 0, 0],
        size: [4, 4, 1],
        format: dxt1(),
        source,
    })
}

/// `commands` after `first`.
fn after<'a>(mut first: Vec<Command<'a>>, commands: Vec<Command<'a>>) -> Vec<Command<'a>> {
    first.extend(commands);
    first
}

/// True if the context is lost for a bad command after `commands`.
fn loses(channel: &mut Channel, commands: &[Command<'_>]) -> bool {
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
    // No driver error: the process let nothing bad through.
    let errors = events.iter().any(|e| matches!(e, Event::Errors { .. }));
    assert!(!errors, "a driver error: {events:?}");
    lost
}

fn read_buffer(channel: &mut Channel, context: u32, buffer: u32, len: u64) -> Vec<u8> {
    let request = ReadRequest::Buffer {
        buffer,
        source_offset: 0,
        len,
        offset: 0,
    };
    channel.read(context, request, len).expect("the buffer")
}

fn read_pixels(channel: &mut Channel, context: u32, size: u32) -> Vec<u8> {
    let request = ReadRequest::Pixels {
        x: 0,
        y: 0,
        width: size,
        height: size,
        format: PixelFormat::Rgba,
        kind: PixelType::UnsignedByte,
        pack: PixelStore::TIGHT,
        offset: 0,
    };
    channel
        .read(context, request, u64::from(size * size * 4))
        .expect("readPixels")
}

#[test]
fn a_pack_and_uploads_go_through_their_buffers() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = context(&mut channel);
    let pattern: Vec<u8> = (0..64u8).map(|i| i * 3).collect();
    // Rows of 16 bytes, one row and one pixel skipped.
    let store = PixelStore {
        alignment: 8,
        row_length: 3,
        skip_pixels: 1,
        skip_rows: 1,
        ..PixelStore::TIGHT
    };
    let mut commands = vec![
        Command::ClearColor {
            color: [0.0, 1.0, 0.0, 1.0],
        },
        Command::Clear {
            mask: COLOR_BUFFER_BIT,
        },
    ];
    commands.extend(pack_buffer(64));
    commands.push(bytes([2, 2], 4));
    commands.push(pack([2, 1], PixelType::UnsignedByte, store, 20));
    // The texture: 4 x 4 from the buffer, then a region of it.
    let data = BufferSource::Data(Data::Inline(&pattern));
    commands.extend(buffer(2, BufferTarget::PixelUnpack, data));
    commands.extend([
        Command::CreateTexture { texture: 1 },
        Command::BindTexture {
            target: TextureTarget::Texture2d,
            texture: Some(1),
        },
        flat([4, 4], 0),
        region([1, 1], PixelType::UnsignedByte, 60),
        Command::CreateFramebuffer { framebuffer: 1 },
        Command::BindFramebuffer {
            target: FramebufferTarget::Framebuffer,
            framebuffer: Some(1),
        },
        Command::FramebufferTexture2d {
            target: FramebufferTarget::Framebuffer,
            attachment: Attachment::Color0,
            texture_target: TextureImageTarget::Texture2d,
            texture: Some(1),
            level: 0,
        },
    ]);
    for command in &commands {
        channel.record(context, command).expect("a record");
    }
    let events = complete(&mut channel);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::Errors { .. } | Event::ContextLost { .. })),
        "{events:?}"
    );
    let packed = read_buffer(&mut channel, context, 1, 64);
    assert_eq!(packed[..4], [0; 4]);
    assert_eq!(packed[4..20], GREEN.repeat(4));
    // 20 + the skipped row (16) + the skipped pixel (4): two pixels at 40.
    assert_eq!(packed[20..40], [0; 20]);
    assert_eq!(packed[40..48], GREEN.repeat(2));
    assert_eq!(packed[48..], [0; 16]);
    let pixels = read_pixels(&mut channel, context, 4);
    assert_eq!(pixels[..4], pattern[60..]);
    assert_eq!(pixels[4..], pattern[4..]);
}

#[test]
fn a_pack_past_its_buffer_loses_its_context_only() {
    let host = host();
    let mut channel = Channel::new(&host);
    let store = PixelStore {
        alignment: 8,
        row_length: 3,
        skip_pixels: 1,
        skip_rows: 1,
        ..PixelStore::TIGHT
    };
    let rgba = PixelType::UnsignedByte;
    let smaller = Command::BufferData {
        target: BufferTarget::PixelPack,
        source: BufferSource::Zeroed(8),
        usage: BufferUsage::StaticDraw,
    };
    let unbind = Command::BindBuffer {
        target: BufferTarget::PixelPack,
        buffer: None,
    };
    let cases = [
        ("no buffer", vec![bytes([1, 1], 0)]),
        (
            "a byte too far",
            after(pack_buffer(64), vec![bytes([4, 4], 1)]),
        ),
        (
            "the last pixel too far",
            after(pack_buffer(64), vec![bytes([1, 1], 61)]),
        ),
        (
            "past the end without pixels",
            after(pack_buffer(64), vec![bytes([0, 0], 65)]),
        ),
        (
            "the largest offset",
            after(pack_buffer(64), vec![bytes([1, 1], 1 << 53)]),
        ),
        (
            "skipped rows and pixels",
            after(pack_buffer(64), vec![pack([2, 2], rgba, store, 21)]),
        ),
        (
            "an offset between two floats",
            after(
                pack_buffer(64),
                vec![pack([1, 1], PixelType::Float, PixelStore::TIGHT, 2)],
            ),
        ),
        (
            "a buffer that got smaller",
            after(pack_buffer(64), vec![smaller, bytes([2, 2], 0)]),
        ),
        (
            "an unbound buffer",
            after(pack_buffer(64), vec![unbind, bytes([1, 1], 0)]),
        ),
        (
            "a deleted buffer",
            after(
                pack_buffer(64),
                vec![Command::DeleteBuffer { buffer: 1 }, bytes([1, 1], 0)],
            ),
        ),
    ];
    for (name, commands) in &cases {
        assert!(loses(&mut channel, commands), "{name}");
    }
    let good = vec![
        bytes([4, 4], 0),
        bytes([1, 1], 60),
        bytes([0, 0], 64),
        pack([2, 2], rgba, store, 20),
    ];
    assert!(!loses(&mut channel, &after(pack_buffer(64), good)));
}

#[test]
fn an_upload_past_its_buffer_loses_its_context_only() {
    let host = host();
    let mut channel = Channel::new(&host);
    let d2 = TextureTarget::Texture2d;
    let deep = PixelStore {
        image_height: 3,
        skip_images: 1,
        ..PixelStore::TIGHT
    };
    let layers = |source| image(ImageTarget::Texture2dArray, [2, 2, 2], deep, source);
    let short = PixelType::UnsignedShort4444;
    let unbind = Command::BindBuffer {
        target: BufferTarget::PixelUnpack,
        buffer: None,
    };
    let cases = [
        ("no buffer", vec![flat([1, 1], 0)]),
        (
            "a byte too far",
            after(unpack_buffer(64, d2), vec![flat([4, 4], 1)]),
        ),
        (
            "the last pixel too far",
            after(unpack_buffer(64, d2), vec![flat([2, 2], 49)]),
        ),
        (
            "past the end without pixels",
            after(unpack_buffer(64, d2), vec![flat([0, 0], 65)]),
        ),
        (
            "a skipped image",
            after(
                unpack_buffer(64, TextureTarget::Texture2dArray),
                vec![layers(8)],
            ),
        ),
        (
            "a region",
            after(
                unpack_buffer(64, d2),
                vec![flat([4, 4], 0), region([1, 1], PixelType::UnsignedByte, 61)],
            ),
        ),
        (
            "an offset inside a group of 16 bits",
            after(
                unpack_buffer(64, d2),
                vec![flat([4, 4], 0), region([1, 1], short, 1)],
            ),
        ),
        (
            "compressed blocks",
            after(unpack_buffer(40, d2), vec![blocks([4, 4], 33)]),
        ),
        (
            "a compressed region",
            after(
                unpack_buffer(40, d2),
                vec![blocks([8, 8], 8), block_region(33)],
            ),
        ),
        (
            "a compressed region of an image that is not compressed",
            after(
                unpack_buffer(64, d2),
                vec![flat([4, 4], 0), block_region(0)],
            ),
        ),
        (
            "an unbound buffer",
            after(unpack_buffer(64, d2), vec![unbind, flat([1, 1], 0)]),
        ),
    ];
    for (name, commands) in &cases {
        assert!(loses(&mut channel, commands), "{name}");
    }
    let good = vec![flat([4, 4], 0), flat([2, 2], 48), flat([0, 0], 64)];
    assert!(!loses(&mut channel, &after(unpack_buffer(64, d2), good)));
    let good = vec![layers(0)];
    let array = unpack_buffer(64, TextureTarget::Texture2dArray);
    assert!(!loses(&mut channel, &after(array, good)));
    let good = vec![blocks([8, 8], 8), block_region(32), blocks([4, 4], 0)];
    assert!(!loses(&mut channel, &after(unpack_buffer(40, d2), good)));
}

const VERTEX: &str = "#version 300 es
layout(location = 0) in vec2 a_position;
void main() { gl_Position = vec4(a_position, 0.0, 1.0); gl_PointSize = 1.0; }
";

const FRAGMENT: &str = "#version 300 es
precision mediump float;
out vec4 color;
void main() { color = vec4(1.0); }
";

/// A page cannot bind a buffer of pixels as an element array buffer (the
/// browser refuses it), but the process does not rely on that: the bytes
/// that a pack wrote are the indices that the bounds of the next draw
/// see. On macOS (no robust buffer access) the draw is not done and the
/// page gets `INVALID_OPERATION`.
#[test]
fn packed_bytes_are_the_indices_that_a_draw_is_checked_with() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = context(&mut channel);
    let names = encode_uniform_names(&[]);
    let positions: Vec<u8> = [-1.0f32, -1.0, 3.0, -1.0, -1.0, 3.0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let indices = [0u8, 0, 1, 0, 2, 0, 0, 0];
    let mut commands = vec![
        Command::CreateShader {
            shader: 1,
            kind: ShaderKind::Vertex,
        },
        Command::CompileShader {
            shader: 1,
            source: Data::Inline(VERTEX.as_bytes()),
        },
        Command::CreateShader {
            shader: 2,
            kind: ShaderKind::Fragment,
        },
        Command::CompileShader {
            shader: 2,
            source: Data::Inline(FRAGMENT.as_bytes()),
        },
        Command::CreateProgram { program: 1 },
        Command::AttachShader {
            program: 1,
            shader: 1,
        },
        Command::AttachShader {
            program: 1,
            shader: 2,
        },
        Command::LinkProgram {
            program: 1,
            uniforms: Data::Inline(&names),
        },
        Command::UseProgram { program: Some(1) },
    ];
    let data = BufferSource::Data(Data::Inline(&positions));
    commands.extend(buffer(1, BufferTarget::Array, data));
    commands.extend([
        Command::EnableVertexAttribArray { index: 0 },
        Command::VertexAttribPointer {
            index: 0,
            size: 2,
            kind: AttribType::Float,
            normalized: false,
            stride: 0,
            offset: 0,
        },
    ]);
    let data = BufferSource::Data(Data::Inline(&indices));
    commands.extend(buffer(2, BufferTarget::ElementArray, data));
    let draw = Command::DrawElements {
        mode: DrawMode::Triangles,
        count: 3,
        kind: IndexType::UnsignedShort,
        offset: 0,
    };
    commands.push(draw.clone());
    for command in &commands {
        channel.record(context, command).expect("a record");
    }
    let events = complete(&mut channel);
    assert!(
        !events.iter().any(|e| matches!(e, Event::Errors { .. })),
        "the indices 0, 1, 2: {events:?}"
    );
    // The pixel (9, 0, 0, 0) over the first index: the index 9 of 3
    // vertices.
    let commands = [
        Command::ClearColor {
            color: [9.0 / 255.0, 0.0, 0.0, 0.0],
        },
        Command::Clear {
            mask: COLOR_BUFFER_BIT,
        },
        Command::BindBuffer {
            target: BufferTarget::PixelPack,
            buffer: Some(2),
        },
        bytes([1, 1], 0),
        draw,
    ];
    for command in &commands {
        channel.record(context, command).expect("a record");
    }
    let events = complete(&mut channel);
    assert!(!channel.is_lost(context), "{events:?}");
    assert_eq!(read_buffer(&mut channel, context, 2, 4), [9, 0, 0, 0]);
    let refused = events.contains(&Event::Errors {
        context,
        codes: vec![ErrorCode::InvalidOperation],
    });
    if cfg!(target_os = "macos") {
        assert!(refused, "{events:?}");
    }
}
