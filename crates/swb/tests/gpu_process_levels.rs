//! The GPU process tests of the level parameters of immutable textures
//! (ADR 0183 section 1), on the software renderer as `gpu_process.rs`.
//!
//! OpenGL ES 3.0.6 §3.8.13 clamps `TEXTURE_BASE_LEVEL` and
//! `TEXTURE_MAX_LEVEL` of a texture of `texStorage*` to its levels. The
//! GPU process gives the driver the clamped values
//! (`crates/gpu/src/execute/levels.rs`): Apple's OpenGL 4.1 has no such
//! rule and ends the process in `glGenerateMipmap` with a base level past
//! the levels. The records here are those of a page that the browser side
//! did not clamp for, so the process must be safe alone.
//!
//! Run with `just check-webgl` (Linux) or `tools/macos/check.sh swb`.

use std::path::Path;

use swb_gpu_ipc::{
    AttribType, BufferSource, BufferTarget, BufferUsage, Channel, Command, ContextAttributes, Data,
    DrawMode, Event, GpuHost, ImageTarget, PixelFormat, PixelStore, PixelType, ReadRequest,
    ShaderKind, SizedFormat, TEST_DEADLINE, TextureParameter, TextureTarget, UniformName,
    UniformValues, encode_uniform_names,
};

const SIZE: u32 = 16;
const COLOR_BUFFER_BIT: u32 = 0x4000;
const NEAREST: i32 = 0x2600;
const NEAREST_MIPMAP_NEAREST: i32 = 0x2700;

const VERTEX: &str = "#version 300 es
layout(location = 0) in vec2 a_position;
void main() { gl_Position = vec4(a_position, 0.0, 1.0); }
";

/// The color of the texture of the sampler, which is uniform 0.
const FRAGMENT: &str = "#version 300 es
precision mediump float;
uniform sampler2D u_texture;
out vec4 color;
void main() { color = texture(u_texture, vec2(0.5)); }
";

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

fn host() -> GpuHost {
    GpuHost::for_tests(Some(Path::new(env!("CARGO_BIN_EXE_swb"))), TEST_DEADLINE)
}

fn record(channel: &mut Channel, context: u32, commands: &[Command<'_>]) {
    for command in commands {
        channel.record(context, command).expect("a record");
    }
}

/// A context whose program draws the color of the texture of unit 0 over
/// the canvas (a triangle of buffer 1).
fn setup(channel: &mut Channel, triangle: &[u8]) -> u32 {
    let attributes = ContextAttributes {
        alpha: true,
        depth: false,
        stencil: false,
        antialias: false,
        preserve_drawing_buffer: true,
    };
    let context = channel
        .create_context(attributes, SIZE, SIZE)
        .expect("a context");
    let uniforms = encode_uniform_names(&[UniformName {
        name: "u_texture".to_owned(),
        size: 1,
    }]);
    let shader = |shader: u32, kind: ShaderKind, text: &'static str| {
        [
            Command::CreateShader { shader, kind },
            Command::CompileShader {
                shader,
                source: Data::Inline(text.as_bytes()),
            },
            Command::AttachShader { program: 1, shader },
        ]
    };
    let mut commands = vec![Command::CreateProgram { program: 1 }];
    commands.extend(shader(1, ShaderKind::Vertex, VERTEX));
    commands.extend(shader(2, ShaderKind::Fragment, FRAGMENT));
    commands.extend([
        Command::LinkProgram {
            program: 1,
            uniforms: Data::Inline(&uniforms),
        },
        Command::UseProgram { program: Some(1) },
        Command::Uniform {
            location: 0,
            values: UniformValues::Int {
                components: 1,
                values: vec![0],
            },
        },
        Command::CreateBuffer { buffer: 1 },
        Command::BindBuffer {
            target: BufferTarget::Array,
            buffer: Some(1),
        },
        Command::BufferData {
            target: BufferTarget::Array,
            source: BufferSource::Data(Data::Inline(triangle)),
            usage: BufferUsage::StaticDraw,
        },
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
    record(channel, context, &commands);
    context
}

fn parameter(parameter: TextureParameter, value: i32) -> Command<'static> {
    Command::TexParameter {
        target: TextureTarget::Texture2d,
        parameter,
        value,
    }
}

/// The storage of two levels (2 x 2 and 1 x 1) for the bound texture.
fn storage() -> Command<'static> {
    Command::TexStorage2d {
        target: TextureTarget::Texture2d,
        levels: 2,
        format: SizedFormat::Rgba8,
        width: 2,
        height: 2,
    }
}

/// `pixels` for level `level` (a side of `side`) of the bound texture.
fn level(level: u32, side: u32, pixels: &[u8]) -> Command<'_> {
    Command::TexSubImage2d {
        target: ImageTarget::Texture2d,
        level,
        offset: [0, 0],
        size: [side, side],
        format: PixelFormat::Rgba,
        kind: PixelType::UnsignedByte,
        store: PixelStore::TIGHT,
        pixels: Data::Inline(pixels),
    }
}

/// A new texture `texture` on unit 0 that samples without a filter.
fn texture(texture: u32) -> [Command<'static>; 4] {
    [
        Command::CreateTexture { texture },
        Command::BindTexture {
            target: TextureTarget::Texture2d,
            texture: Some(texture),
        },
        parameter(TextureParameter::MinFilter, NEAREST),
        parameter(TextureParameter::MagFilter, NEAREST),
    ]
}

/// The RGBA in the middle of the drawing buffer after `commands` and a
/// draw of the texture; panics if the context is lost.
fn drawn(channel: &mut Channel, context: u32, commands: &[Command<'_>]) -> [u8; 4] {
    record(channel, context, commands);
    record(
        channel,
        context,
        &[
            Command::Clear {
                mask: COLOR_BUFFER_BIT,
            },
            Command::DrawArrays {
                mode: DrawMode::Triangles,
                first: 0,
                count: 3,
            },
        ],
    );
    if let Some(sequence) = channel.flush().expect("a flush") {
        channel.wait_completed(sequence).expect("completed");
    }
    let events = channel.take_events();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::ContextLost { .. })),
        "{events:?}"
    );
    let request = ReadRequest::Pixels {
        x: (SIZE / 2).cast_signed(),
        y: (SIZE / 2).cast_signed(),
        width: 1,
        height: 1,
        format: PixelFormat::Rgba,
        kind: PixelType::UnsignedByte,
        pack: PixelStore::TIGHT,
        offset: 0,
    };
    let pixel = channel.read(context, request, 4).expect("readPixels");
    [pixel[0], pixel[1], pixel[2], pixel[3]]
}

fn triangle() -> Vec<u8> {
    [-1.0f32, -1.0, 3.0, -1.0, -1.0, 3.0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

/// A base level past the two levels of a storage is its last level: the
/// draw samples the green 1 x 1 image, and `generateMipmap` does not end
/// the process. A maximum level below the base level follows it.
#[test]
fn an_immutable_texture_clamps_its_levels() {
    let host = host();
    let mut channel = Channel::new(&host);
    let triangle = triangle();
    let context = setup(&mut channel, &triangle);
    let red = RED.repeat(4);
    let mut commands = texture(1).to_vec();
    commands.extend([storage(), level(0, 2, &red), level(1, 1, &GREEN)]);
    assert_eq!(drawn(&mut channel, context, &commands), RED);
    let commands = [
        parameter(TextureParameter::BaseLevel, 7),
        Command::GenerateMipmap {
            target: TextureTarget::Texture2d,
        },
    ];
    assert_eq!(drawn(&mut channel, context, &commands), GREEN);
    // The maximum level cannot be below the base level, also with a
    // filter that reads mipmaps.
    let commands = [
        parameter(TextureParameter::MaxLevel, 0),
        parameter(TextureParameter::MinFilter, NEAREST_MIPMAP_NEAREST),
        Command::GenerateMipmap {
            target: TextureTarget::Texture2d,
        },
    ];
    assert_eq!(drawn(&mut channel, context, &commands), GREEN);
    // Back in the levels: the values of the page.
    let commands = [parameter(TextureParameter::BaseLevel, 0)];
    assert_eq!(drawn(&mut channel, context, &commands), RED);
}

/// The levels that a page set before the storage are clamped when the
/// storage comes.
#[test]
fn a_storage_clamps_the_levels_that_were_set_before() {
    let host = host();
    let mut channel = Channel::new(&host);
    let triangle = triangle();
    let context = setup(&mut channel, &triangle);
    let red = RED.repeat(4);
    let mut commands = texture(1).to_vec();
    commands.extend([
        parameter(TextureParameter::BaseLevel, 900),
        parameter(TextureParameter::MaxLevel, 3),
        storage(),
        level(0, 2, &red),
        level(1, 1, &GREEN),
        Command::GenerateMipmap {
            target: TextureTarget::Texture2d,
        },
    ]);
    assert_eq!(drawn(&mut channel, context, &commands), GREEN);
}

/// A mutable texture keeps a base level without an image: the draw
/// samples opaque black, and `generateMipmap` (which the browser side
/// refuses for such a texture) does not end the process.
#[test]
fn a_mutable_texture_without_a_base_image_is_safe() {
    let host = host();
    let mut channel = Channel::new(&host);
    let triangle = triangle();
    let context = setup(&mut channel, &triangle);
    let mut commands = texture(1).to_vec();
    commands.extend([
        parameter(TextureParameter::BaseLevel, 900),
        Command::GenerateMipmap {
            target: TextureTarget::Texture2d,
        },
    ]);
    assert_eq!(drawn(&mut channel, context, &commands), [0, 0, 0, 255]);
}
