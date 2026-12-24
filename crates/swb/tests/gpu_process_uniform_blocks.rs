//! The GPU process tests of uniform buffers (ADR 0180), on the software
//! renderer as `gpu_process.rs`: a uniform block reads the buffer of its
//! binding point (the whole buffer, a range, after `bufferSubData`), and
//! the draws of a hostile channel whose blocks have no buffer, a buffer
//! that is too small, a range outside the buffer, a deleted buffer or a
//! buffer that became smaller after the bind. The browser side refuses
//! these draws before it records them (`crates/web/src/webgl`); a channel
//! that sends them must not make the driver read outside a buffer, and the
//! context must live on.
//!
//! Run with `just check-webgl` (Linux) or `tools/macos/check.sh swb`.

use std::path::Path;

use swb_gpu_ipc::{
    AttribType, BufferSource, BufferTarget, BufferUsage, Channel, Command, ContextAttributes, Data,
    DrawMode, Event, GpuHost, ReadRequest, ShaderKind, TEST_DEADLINE, encode_uniform_names,
};

const SIZE: u32 = 16;
const COLOR_BUFFER_BIT: u32 = 0x4000;

const VERTEX: &str = "#version 300 es
layout(location = 0) in vec2 a_position;
void main() { gl_Position = vec4(a_position, 0.0, 1.0); }
";

/// Two blocks: the color, and a factor in a block of its own.
const FRAGMENT: &str = "#version 300 es
precision mediump float;
layout(std140) uniform Color { vec4 u_color; };
layout(std140) uniform Factor { float u_pad[3]; float u_factor; };
out vec4 color;
void main() { color = u_color * u_factor; }
";

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
/// The block `Factor` (std140: four floats with a stride of 16) with the
/// factor 1.
const ONE: [f32; 13] = [
    0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];
/// The binding points of `Color` and `Factor`.
const COLOR: u32 = 3;
const FACTOR: u32 = 5;
/// The buffers: the vertices, the color, the factor.
const VERTICES: u32 = 1;
const COLORS: u32 = 2;
const FACTORS: u32 = 3;

fn host() -> GpuHost {
    GpuHost::for_tests(Some(Path::new(env!("CARGO_BIN_EXE_swb"))), TEST_DEADLINE)
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn record(channel: &mut Channel, context: u32, commands: &[Command<'_>]) {
    for command in commands {
        channel.record(context, command).expect("a record");
    }
}

fn base(index: u32, buffer: Option<u32>) -> Command<'static> {
    Command::BindUniformBuffer {
        index,
        buffer,
        range: None,
    }
}

fn range(index: u32, buffer: u32, offset: u64, size: u64) -> Command<'static> {
    Command::BindUniformBuffer {
        index,
        buffer: Some(buffer),
        range: Some((offset, size)),
    }
}

/// `bufferData` of the buffer at the generic `UNIFORM_BUFFER` binding.
fn data(bytes: &[u8]) -> Command<'_> {
    Command::BufferData {
        target: BufferTarget::Uniform,
        source: BufferSource::Data(Data::Inline(bytes)),
        usage: BufferUsage::DynamicDraw,
    }
}

/// A clear to transparent black and a draw of the rectangle.
fn draw() -> [Command<'static>; 2] {
    [
        Command::Clear {
            mask: COLOR_BUFFER_BIT,
        },
        Command::DrawArrays {
            mode: DrawMode::Triangles,
            first: 0,
            count: 6,
        },
    ]
}

/// A context with the program in use, a rectangle over the whole canvas as
/// attribute 0, the blocks at the binding points [`COLOR`] and [`FACTOR`],
/// and the factor 1 in the buffer [`FACTORS`] at its point. The buffer
/// [`COLORS`] exists and has no data.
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
    let vertices = floats(&[
        -1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0,
    ]);
    let one = floats(&ONE);
    // No uniform has a location: both are in blocks.
    let uniforms = encode_uniform_names(&[]);
    record(
        channel,
        context,
        &[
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
                uniforms: Data::Inline(&uniforms),
            },
            Command::UseProgram { program: Some(1) },
            Command::UniformBlockBinding {
                program: 1,
                block: "Color",
                binding: COLOR,
            },
            Command::UniformBlockBinding {
                program: 1,
                block: "Factor",
                binding: FACTOR,
            },
            // A block that the program does not have is ignored.
            Command::UniformBlockBinding {
                program: 1,
                block: "Other",
                binding: 0,
            },
            Command::CreateBuffer { buffer: VERTICES },
            Command::BindBuffer {
                target: BufferTarget::Array,
                buffer: Some(VERTICES),
            },
            Command::BufferData {
                target: BufferTarget::Array,
                source: BufferSource::Data(Data::Inline(&vertices)),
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
            Command::CreateBuffer { buffer: FACTORS },
            base(FACTOR, Some(FACTORS)),
            data(&one),
            Command::CreateBuffer { buffer: COLORS },
        ],
    );
    context
}

/// The RGBA in the middle of the drawing buffer.
fn middle(channel: &mut Channel, context: u32) -> [u8; 4] {
    let image = channel
        .read(
            context,
            ReadRequest::DrawingBuffer { offset: 0 },
            u64::from(SIZE * SIZE * 4),
        )
        .expect("a canvas read");
    let i = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    [image[i], image[i + 1], image[i + 2], image[i + 3]]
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

/// The pixel of the draw after `commands`, with the events.
fn drawn(channel: &mut Channel, context: u32, commands: &[Command<'_>]) -> ([u8; 4], Vec<Event>) {
    record(channel, context, commands);
    record(channel, context, &draw());
    let events = flushed(channel);
    (middle(channel, context), events)
}

/// A draw whose block has fewer bytes than its size. On macOS (no robust
/// buffer access, ADR 0179) the pixel is `mac`: [`CLEAR`] where the layer
/// does not do the draw (the storage of the buffer does not hold the
/// block), or the color with zeros for the bytes after the end of the data
/// (the storage of a buffer is a multiple of 16 bytes, zero after the
/// data: ADR 0180). On Linux the driver keeps the reads inside the buffer;
/// the values that the block gets are not defined. On both the context
/// lives.
fn short(channel: &mut Channel, context: u32, commands: &[Command<'_>], what: &str, mac: [u8; 4]) {
    let (pixel, events) = drawn(channel, context, commands);
    if cfg!(target_os = "macos") {
        assert_eq!(pixel, mac, "{what}: {events:?}");
    }
}

/// The pixel of a draw that was not done.
const CLEAR: [u8; 4] = [0, 0, 0, 0];
/// The first 8 bytes of [`RED`] with zeros after them.
const RED_AND_ZEROS: [u8; 4] = [255, 0, 0, 0];

#[test]
fn blocks_read_the_buffers_of_their_binding_points() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel);
    let red = floats(&RED);
    let (pixel, events) = drawn(
        &mut channel,
        context,
        &[base(COLOR, Some(COLORS)), data(&red)],
    );
    assert!(
        events.iter().all(|e| matches!(e, Event::Completed { .. })),
        "{events:?}"
    );
    assert_eq!(pixel, [255, 0, 0, 255]);
    // bufferSubData at the generic binding that the indexed bind set.
    let green = floats(&GREEN);
    let sub = Command::BufferSubData {
        target: BufferTarget::Uniform,
        offset: 0,
        data: Data::Inline(&green),
    };
    assert_eq!(drawn(&mut channel, context, &[sub]).0, [0, 255, 0, 255]);
    // A range: red at 0, blue at 256 (a multiple of every driver's offset
    // alignment), green at 512.
    let mut colors = vec![0u8; 528];
    colors[..16].copy_from_slice(&red);
    colors[256..272].copy_from_slice(&floats(&BLUE));
    colors[512..].copy_from_slice(&green);
    let (pixel, _) = drawn(
        &mut channel,
        context,
        &[data(&colors), range(COLOR, COLORS, 256, 16)],
    );
    assert_eq!(pixel, [0, 0, 255, 255]);
    // A range that ends after the buffer gives the bytes inside it.
    let (pixel, events) = drawn(&mut channel, context, &[range(COLOR, COLORS, 512, 4096)]);
    assert_eq!(pixel, [0, 255, 0, 255], "{events:?}");
    // The other block's binding point changes with uniformBlockBinding.
    let half: Vec<f32> = ONE.iter().map(|v| v * 0.5).collect();
    let half = floats(&half);
    let (pixel, _) = drawn(
        &mut channel,
        context,
        &[
            Command::CreateBuffer { buffer: 4 },
            base(7, Some(4)),
            data(&half),
            Command::UniformBlockBinding {
                program: 1,
                block: "Factor",
                binding: 7,
            },
        ],
    );
    assert_eq!(pixel, [0, 128, 0, 128]);
}

#[test]
fn blocks_without_their_bytes_are_safe() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel);
    let red = floats(&RED);
    short(&mut channel, context, &[], "no buffer at the point", CLEAR);
    short(
        &mut channel,
        context,
        &[base(COLOR, Some(COLORS))],
        "a buffer without data",
        CLEAR,
    );
    short(
        &mut channel,
        context,
        &[data(&red[..8])],
        "8 of 16 bytes",
        RED_AND_ZEROS,
    );
    // The buffer at the generic binding only.
    short(
        &mut channel,
        context,
        &[
            base(COLOR, None),
            Command::BindBuffer {
                target: BufferTarget::Uniform,
                buffer: Some(COLORS),
            },
            data(&red),
        ],
        "the generic binding",
        CLEAR,
    );
    let (pixel, _) = drawn(&mut channel, context, &[base(COLOR, Some(COLORS))]);
    assert_eq!(pixel, [255, 0, 0, 255]);
    // Smaller after the bind.
    short(
        &mut channel,
        context,
        &[data(&red[..4])],
        "shrunk after the bind",
        RED_AND_ZEROS,
    );
    // Ranges outside the buffer and at its end. The buffer has 264 bytes
    // (a storage of 272 on macOS), all zero from byte 16 on.
    let mut colors = vec![0u8; 264];
    colors[..16].copy_from_slice(&red);
    record(&mut channel, context, &[data(&colors)]);
    for (offset, size) in [(256, 16), (512, 16), (1 << 40, 1 << 20)] {
        short(
            &mut channel,
            context,
            &[range(COLOR, COLORS, offset, size)],
            &format!("the range {offset} {size}"),
            CLEAR,
        );
    }
    // A range that is shorter than the block: macOS gives the driver the
    // bytes up to the next multiple of 16, which are the buffer's own.
    short(
        &mut channel,
        context,
        &[range(COLOR, COLORS, 0, 8)],
        "the range 0 8",
        [255, 0, 0, 255],
    );
    // The other block without its bytes, with the first one in order.
    short(
        &mut channel,
        context,
        &[base(COLOR, Some(COLORS)), base(FACTOR, None)],
        "the second block has no buffer",
        CLEAR,
    );
    let (pixel, _) = drawn(&mut channel, context, &[base(FACTOR, Some(FACTORS))]);
    assert_eq!(pixel, [255, 0, 0, 255]);
    // A deleted buffer leaves its binding point.
    short(
        &mut channel,
        context,
        &[Command::DeleteBuffer { buffer: COLORS }],
        "the buffer is deleted",
        CLEAR,
    );
    // The context still draws.
    let green = floats(&GREEN);
    let (pixel, _) = drawn(
        &mut channel,
        context,
        &[
            Command::CreateBuffer { buffer: 9 },
            base(COLOR, Some(9)),
            data(&green),
        ],
    );
    assert_eq!(pixel, [0, 255, 0, 255]);
}

/// Records that break the protocol's rules end the context (ADR 0060
/// section 11), not the process.
#[test]
fn bad_uniform_buffer_records_end_the_context() {
    let host = host();
    let cases: [(&str, Command<'static>); 4] = [
        ("a buffer that does not exist", base(0, Some(77))),
        ("a range of no bytes", range(0, COLORS, 0, 0)),
        ("an offset that is not aligned", range(0, COLORS, 3, 16)),
        (
            "a binding point past the driver's",
            Command::UniformBlockBinding {
                program: 1,
                block: "Color",
                binding: 255,
            },
        ),
    ];
    for (what, command) in cases {
        let mut channel = Channel::new(&host);
        let context = setup(&mut channel);
        record(&mut channel, context, &[command]);
        if let Some(sequence) = channel.flush().expect("a flush") {
            channel.wait_completed(sequence).expect("completed");
        }
        let events = channel.take_events();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ContextLost { context: c, .. } if *c == context)),
            "{what}: {events:?}"
        );
    }
    // The process still serves a new channel.
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel);
    let red = floats(&RED);
    let (pixel, _) = drawn(
        &mut channel,
        context,
        &[base(COLOR, Some(COLORS)), data(&red)],
    );
    assert_eq!(pixel, [255, 0, 0, 255]);
}
