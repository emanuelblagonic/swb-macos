//! The GPU process tests of WebGL 1 (ADR 0180 section 6), on the software
//! renderer as `gpu_process.rs`. A WebGL 1 context is a context of the
//! same driver with other rules in the browser; three of them need the
//! GPU process:
//!
//! - no primitive restart: the largest index of a type is a vertex, and
//!   the check of the draw (macOS) counts it;
//! - a texture that WebGL 1 samples as opaque black is not on its unit for
//!   the draw: a unit without a texture samples opaque black;
//! - a renderbuffer is attached before it has storage.
//!
//! Run with `just check-webgl` (Linux) or `tools/macos/check.sh swb`.

use std::path::Path;

use swb_gpu_ipc::{
    Attachment, AttribType, BufferSource, BufferTarget, BufferUsage, Channel, Command,
    ContextAttributes, Data, DrawMode, Event, FramebufferTarget, GpuHost, ImageTarget, IndexType,
    InternalFormat, PixelFormat, PixelStore, PixelType, ReadRequest, RenderbufferFormat,
    ShaderKind, TEST_DEADLINE, TextureParameter, TextureTarget, UniformName, UniformValues,
    UnsizedFormat, encode_uniform_names,
};

const SIZE: u32 = 16;
const COLOR_BUFFER_BIT: u32 = 0x4000;
const NEAREST: i32 = 0x2600;
const CLAMP_TO_EDGE: i32 = 0x812F;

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

const CLEAR: [u8; 4] = [0, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

fn host() -> GpuHost {
    GpuHost::for_tests(Some(Path::new(env!("CARGO_BIN_EXE_swb"))), TEST_DEADLINE)
}

fn record(channel: &mut Channel, context: u32, commands: &[Command<'_>]) {
    for command in commands {
        channel.record(context, command).expect("a record");
    }
}

/// A context whose program draws the color of the texture of unit 1, with
/// a blue clear color. Attribute 0 is an array of buffer 1 without data.
fn setup(channel: &mut Channel) -> u32 {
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
                values: vec![1],
            },
        },
        Command::CreateBuffer { buffer: 1 },
        Command::BindBuffer {
            target: BufferTarget::Array,
            buffer: Some(1),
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
        Command::ClearColor {
            color: [0.0, 0.0, 1.0, 1.0],
        },
    ]);
    record(channel, context, &commands);
    context
}

/// `bufferData` of `floats` to the array buffer.
fn vertices(floats: &[f32]) -> Vec<u8> {
    floats.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn array_data(bytes: &[u8]) -> Command<'_> {
    Command::BufferData {
        target: BufferTarget::Array,
        source: BufferSource::Data(Data::Inline(bytes)),
        usage: BufferUsage::StaticDraw,
    }
}

/// Texture `texture` of `size` x `size` red pixels on the active unit,
/// with the parameters with which WebGL 1 samples every size.
fn red_texture(texture: u32, size: u32, pixels: &[u8]) -> Vec<Command<'_>> {
    let parameter = |parameter: TextureParameter, value: i32| Command::TexParameter {
        target: TextureTarget::Texture2d,
        parameter,
        value,
    };
    vec![
        Command::CreateTexture { texture },
        Command::BindTexture {
            target: TextureTarget::Texture2d,
            texture: Some(texture),
        },
        Command::TexImage {
            target: ImageTarget::Texture2d,
            level: 0,
            internal: InternalFormat::Unsized(UnsizedFormat::Rgba),
            size: [size, size, 1],
            format: PixelFormat::Rgba,
            kind: PixelType::UnsignedByte,
            store: PixelStore::TIGHT,
            pixels: Some(Data::Inline(pixels)),
        },
        parameter(TextureParameter::MinFilter, NEAREST),
        parameter(TextureParameter::MagFilter, NEAREST),
        parameter(TextureParameter::WrapS, CLAMP_TO_EDGE),
        parameter(TextureParameter::WrapT, CLAMP_TO_EDGE),
    ]
}

/// The events of a flush; panics if the context is lost.
fn flushed(channel: &mut Channel) -> Vec<Event> {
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
    events
}

/// The RGBA in the middle of the read framebuffer after `commands`, with
/// the events of the flush.
fn middle(channel: &mut Channel, context: u32, commands: &[Command<'_>]) -> ([u8; 4], Vec<Event>) {
    record(channel, context, commands);
    let events = flushed(channel);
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
    ([pixel[0], pixel[1], pixel[2], pixel[3]], events)
}

fn clear() -> Command<'static> {
    Command::Clear {
        mask: COLOR_BUFFER_BIT,
    }
}

/// A clear and a triangle whose third index is the largest of `kind`
/// (the element array buffer of the test), with the vertices of
/// [`corners`].
fn draw_with_the_largest_index(kind: IndexType) -> [Command<'static>; 2] {
    [
        clear(),
        Command::DrawElements {
            mode: DrawMode::Triangles,
            count: 3,
            kind,
            offset: 0,
        },
    ]
}

/// The array buffer with `count` vertices of two floats: the first two and
/// vertex `last` are the corners of a triangle that covers the canvas, the
/// others are zero. (Inline data has a limit: the corners go in parts.)
fn corners<'a>(count: u64, last: u64, corner: &'a [Vec<u8>; 2]) -> Vec<Command<'a>> {
    let part = |offset: u64, data: &'a [u8]| Command::BufferSubData {
        target: BufferTarget::Array,
        offset,
        data: Data::Inline(data),
    };
    let mut commands = vec![Command::BufferData {
        target: BufferTarget::Array,
        source: BufferSource::Zeroed(count * 8),
        usage: BufferUsage::StaticDraw,
    }];
    commands.push(part(0, &corner[0]));
    if last < count {
        commands.push(part(last * 8, &corner[1]));
    }
    commands
}

/// WebGL 1 has no primitive restart (OpenGL ES 2.0.25): index 255 of
/// `UNSIGNED_BYTE` and index 65,535 of `UNSIGNED_SHORT` are vertices. With
/// primitive restart (a WebGL 2 context) the same indices end the
/// primitive and nothing is drawn. A buffer without the vertex of the
/// largest index: the layer of macOS does not do the draw (on Linux the
/// driver's robust buffer access keeps the read inside the buffer).
#[test]
fn the_largest_index_is_a_vertex_without_primitive_restart() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel);
    let pixels = [255, 0, 0, 255].repeat(4);
    let mut commands = vec![Command::ActiveTexture { unit: 1 }];
    commands.extend(red_texture(1, 2, &pixels));
    commands.extend([
        Command::CreateBuffer { buffer: 2 },
        Command::BindBuffer {
            target: BufferTarget::ElementArray,
            buffer: Some(2),
        },
    ]);
    record(&mut channel, context, &commands);
    let bytes: [u8; 3] = [0, 1, 255];
    let shorts: Vec<u8> = [0u16, 1, 65535]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let corner = [vertices(&[-1.0, -1.0, 3.0, -1.0]), vertices(&[-1.0, 3.0])];
    for (kind, indices, count) in [
        (IndexType::UnsignedByte, &bytes[..], 256u64),
        (IndexType::UnsignedShort, &shorts[..], 65536),
    ] {
        let elements = Command::BufferData {
            target: BufferTarget::ElementArray,
            source: BufferSource::Data(Data::Inline(indices)),
            usage: BufferUsage::StaticDraw,
        };
        let mut commands = corners(count, count - 1, &corner);
        commands.extend([elements, Command::PrimitiveRestart { on: false }]);
        commands.extend(draw_with_the_largest_index(kind));
        let (pixel, events) = middle(&mut channel, context, &commands);
        assert_eq!(pixel, RED, "{kind:?} without restart: {events:?}");
        // With primitive restart the index is no vertex.
        let mut commands = vec![Command::PrimitiveRestart { on: true }];
        commands.extend(draw_with_the_largest_index(kind));
        let (pixel, events) = middle(&mut channel, context, &commands);
        assert_eq!(pixel, CLEAR, "{kind:?} with restart: {events:?}");
        // One vertex less: the largest index is outside the buffer.
        let mut commands = corners(count - 1, count - 1, &corner);
        commands.push(Command::PrimitiveRestart { on: false });
        commands.extend(draw_with_the_largest_index(kind));
        let (pixel, events) = middle(&mut channel, context, &commands);
        if cfg!(target_os = "macos") {
            assert_eq!(pixel, CLEAR, "{kind:?}, a short buffer: {events:?}");
        }
        // The same buffer with primitive restart is enough: the largest
        // vertex that the draw reads is vertex 1.
        let mut commands = vec![Command::PrimitiveRestart { on: true }];
        commands.extend(draw_with_the_largest_index(kind));
        let (pixel, events) = middle(&mut channel, context, &commands);
        assert_eq!(pixel, CLEAR, "{kind:?}, a short buffer with restart");
        assert!(
            events.iter().all(|e| matches!(e, Event::Completed { .. })),
            "{events:?}"
        );
    }
}

/// The records of a draw of WebGL 1 whose texture has sides that are no
/// powers of two and repeats (`crates/web/src/webgl/webgl1_textures.rs`):
/// the unit has no texture for the draw, and the driver samples opaque
/// black (WebGL 1 §6.10). The driver itself samples the texture.
#[test]
fn a_unit_without_a_texture_samples_opaque_black() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel);
    let triangle = vertices(&[-1.0, -1.0, 3.0, -1.0, -1.0, 3.0]);
    let draw = [
        clear(),
        Command::DrawArrays {
            mode: DrawMode::Triangles,
            first: 0,
            count: 3,
        },
    ];
    // No texture on unit 1 yet.
    let mut commands = vec![array_data(&triangle)];
    commands.extend(draw.clone());
    let (pixel, events) = middle(&mut channel, context, &commands);
    assert_eq!(pixel, BLACK, "no texture: {events:?}");
    // A texture of 3 x 3: the driver samples it.
    let pixels = [255, 0, 0, 255].repeat(9);
    let mut commands = vec![Command::ActiveTexture { unit: 1 }];
    commands.extend(red_texture(1, 3, &pixels));
    commands.extend(draw.clone());
    let (pixel, events) = middle(&mut channel, context, &commands);
    assert_eq!(pixel, RED, "the texture: {events:?}");
    // The records of the browser for a texture that WebGL 1 does not
    // sample, with another unit active.
    let bind = |texture: Option<u32>| {
        [
            Command::ActiveTexture { unit: 1 },
            Command::BindTexture {
                target: TextureTarget::Texture2d,
                texture,
            },
        ]
    };
    let mut commands = vec![Command::ActiveTexture { unit: 3 }, clear()];
    commands.extend(bind(None));
    commands.push(draw[1].clone());
    commands.extend(bind(Some(1)));
    commands.push(Command::ActiveTexture { unit: 3 });
    let (pixel, events) = middle(&mut channel, context, &commands);
    assert_eq!(pixel, BLACK, "the texture off its unit: {events:?}");
    // The texture is on its unit again.
    let (pixel, events) = middle(&mut channel, context, &draw);
    assert_eq!(pixel, RED, "the texture again: {events:?}");
    assert!(
        events.iter().all(|e| matches!(e, Event::Completed { .. })),
        "{events:?}"
    );
}

/// A renderbuffer is attached before `renderbufferStorage` gives it
/// storage (the Khronos pages of renderbuffer initialization do this): the
/// framebuffer is complete after the storage, and a clear reaches it.
#[test]
fn a_renderbuffer_is_attached_before_its_storage() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel);
    let storage = |renderbuffer: u32, format: RenderbufferFormat| Command::RenderbufferStorage {
        renderbuffer,
        samples: 0,
        format,
        width: SIZE,
        height: SIZE,
    };
    let attach = |attachment: Attachment, renderbuffer: u32| Command::FramebufferRenderbuffer {
        target: FramebufferTarget::Framebuffer,
        attachment,
        renderbuffer: Some(renderbuffer),
    };
    let commands = [
        Command::CreateFramebuffer { framebuffer: 1 },
        Command::BindFramebuffer {
            target: FramebufferTarget::Framebuffer,
            framebuffer: Some(1),
        },
        Command::CreateRenderbuffer { renderbuffer: 1 },
        Command::CreateRenderbuffer { renderbuffer: 2 },
        attach(Attachment::Color0, 1),
        attach(Attachment::Depth, 2),
        storage(1, RenderbufferFormat::Rgba4),
        storage(2, RenderbufferFormat::DepthComponent16),
        clear(),
    ];
    let (pixel, events) = middle(&mut channel, context, &commands);
    assert_eq!(pixel, CLEAR, "{events:?}");
    assert!(
        events.iter().all(|e| matches!(e, Event::Completed { .. })),
        "{events:?}"
    );
}
