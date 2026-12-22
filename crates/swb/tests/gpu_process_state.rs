//! The GPU process tests of the records of M23 step 5b1 (ADR 0060), on
//! llvmpipe as `gpu_process.rs`: the pixels of a clear with a clear color
//! and masks, a scissored clear, `clearBuffer*`, blending with
//! `blendFuncSeparate` and `blendColor`, the depth and stencil tests,
//! culling, an instanced draw, a draw through a vertex array object,
//! `bufferSubData` and `copyBufferSubData` before a draw,
//! `getBufferSubData`, an upload over 64 MiB in parts, and the present that
//! keeps the page's clear values and masks.
//!
//! Run with `just check-webgl` (it needs EGL and Mesa's llvmpipe).

use std::path::Path;

use swb_gpu_ipc::{
    AttribType, BlendFactor, BufferSource, BufferTarget, BufferUsage, Capability, Channel,
    ClearValue, Command, CompareFunc, ContextAttributes, Data, DrawMode, Event, Face, FrontFace,
    GpuHost, ReadRequest, ShaderKind, StencilAction, TEST_DEADLINE, UniformName, UniformValues,
    Vec4Value, encode_uniform_names,
};

const SIZE: u32 = 32;
const COLOR_BUFFER_BIT: u32 = 0x4000;

fn host() -> GpuHost {
    GpuHost::for_tests(Some(Path::new(env!("CARGO_BIN_EXE_swb"))), TEST_DEADLINE)
}

fn attributes(preserve: bool) -> ContextAttributes {
    ContextAttributes {
        alpha: true,
        depth: true,
        stencil: true,
        antialias: false,
        preserve_drawing_buffer: preserve,
    }
}

const VERTEX: &str = "#version 300 es
layout(location = 0) in vec2 a_position;
layout(location = 1) in vec2 a_offset;
void main() { gl_Position = vec4(a_position + a_offset, 0.0, 1.0); }
";

const FRAGMENT: &str = "#version 300 es
precision mediump float;
uniform vec4 u_color;
out vec4 color;
void main() { color = u_color; }
";

/// The bytes of floats.
fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// The two triangles of the rectangle from (x0, y0) to (x1, y1) in clip
/// space, counter-clockwise.
fn rectangle(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<u8> {
    floats(&[x0, y0, x1, y0, x1, y1, x0, y0, x1, y1, x0, y1])
}

fn record(channel: &mut Channel, context: u32, commands: &[Command<'_>]) {
    for command in commands {
        channel.record(context, command).expect("a record");
    }
}

/// A context with the program of [`VERTEX`] and [`FRAGMENT`] in use (its
/// uniform `u_color` is uniform 0) and buffer 1 bound to `ARRAY_BUFFER`
/// with `vertices` as attribute 0 (attribute 1, the offset, is its current
/// value 0).
fn setup(channel: &mut Channel, preserve: bool, vertices: &[u8]) -> u32 {
    let context = channel
        .create_context(attributes(preserve), SIZE, SIZE)
        .expect("a context");
    let uniforms = encode_uniform_names(&[UniformName {
        name: "u_color".to_owned(),
        size: 1,
    }]);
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
            Command::CreateBuffer { buffer: 1 },
            Command::BindBuffer {
                target: BufferTarget::Array,
                buffer: Some(1),
            },
            Command::BufferData {
                target: BufferTarget::Array,
                source: BufferSource::Data(Data::Inline(vertices)),
                usage: BufferUsage::StaticDraw,
            },
            Command::EnableVertexAttribArray { index: 0 },
            pointer(0),
        ],
    );
    context
}

/// `vertexAttribPointer(index, 2, FLOAT, false, 0, 0)`.
fn pointer(index: u32) -> Command<'static> {
    Command::VertexAttribPointer {
        index,
        size: 2,
        kind: AttribType::Float,
        normalized: false,
        stride: 0,
        offset: 0,
    }
}

fn color(rgba: [f32; 4]) -> Command<'static> {
    Command::Uniform {
        location: 0,
        values: UniformValues::Float {
            components: 4,
            values: rgba.to_vec(),
        },
    }
}

fn draw(count: u32) -> Command<'static> {
    Command::DrawArrays {
        mode: DrawMode::Triangles,
        first: 0,
        count,
    }
}

/// The drawing buffer as it is now (RGBA rows, top first).
fn read(channel: &mut Channel, context: u32) -> Vec<u8> {
    channel
        .read(
            context,
            ReadRequest::DrawingBuffer { offset: 0 },
            u64::from(SIZE * SIZE * 4),
        )
        .expect("a canvas read")
}

/// Presents and gives the frame image.
fn present(channel: &mut Channel, context: u32) -> Vec<u8> {
    let sequence = channel.present(context).expect("a present");
    channel
        .wait_presented(context, sequence)
        .expect("presented");
    let mut frame = vec![0u8; (SIZE * SIZE * 4) as usize];
    channel.read_frame(context, &mut frame).expect("the frame");
    frame
}

/// The RGBA at (x, y) of an image whose top row is first.
fn pixel(image: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE + x) * 4) as usize;
    [image[i], image[i + 1], image[i + 2], image[i + 3]]
}

/// Flushes and waits; panics on any event other than `Completed` (a lost
/// context, a driver error).
fn complete(channel: &mut Channel) {
    if let Some(sequence) = channel.flush().expect("a flush") {
        channel.wait_completed(sequence).expect("completed");
    }
    let events = channel.take_events();
    assert!(
        events.iter().all(|e| matches!(e, Event::Completed { .. })),
        "{events:?}"
    );
}

const FULL: [f32; 4] = [-1.0, -1.0, 1.0, 1.0];

fn full() -> Vec<u8> {
    rectangle(FULL[0], FULL[1], FULL[2], FULL[3])
}

/// The clear color and the color mask; a scissored clear; the present
/// clears the drawing buffer (`preserveDrawingBuffer: false`) and gives
/// back the page's clear color, masks and scissor test.
#[test]
fn clears_keep_the_page_state_across_a_present() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel, false, &full());
    record(
        &mut channel,
        context,
        &[
            Command::ClearColor {
                color: [0.0, 1.0, 0.0, 1.0],
            },
            Command::Clear {
                mask: COLOR_BUFFER_BIT,
            },
            Command::ColorMask {
                mask: [true, false, true, true],
            },
            Command::ClearColor {
                color: [1.0, 1.0, 1.0, 1.0],
            },
            Command::Enable {
                capability: Capability::ScissorTest,
            },
            Command::Scissor {
                x: 0,
                y: 0,
                width: 8,
                height: 8,
            },
            Command::Clear {
                mask: COLOR_BUFFER_BIT,
            },
        ],
    );
    complete(&mut channel);
    let frame = present(&mut channel, context);
    // The bottom left 8 x 8 (rows 24 to 31 from the top): white with the
    // green masked over green.
    assert_eq!(pixel(&frame, 2, 30), [255, 255, 255, 255]);
    assert_eq!(pixel(&frame, 20, 10), [0, 255, 0, 255]);
    // After the present the buffer is clear; the next clear uses the
    // page's clear color, mask and scissor box again.
    assert_eq!(pixel(&read(&mut channel, context), 2, 30), [0, 0, 0, 0]);
    record(
        &mut channel,
        context,
        &[Command::Clear {
            mask: COLOR_BUFFER_BIT,
        }],
    );
    let after = read(&mut channel, context);
    assert_eq!(pixel(&after, 2, 30), [255, 0, 255, 255], "masked green");
    assert_eq!(pixel(&after, 20, 10), [0, 0, 0, 0], "outside the scissor");
}

/// `clearBuffer*` of the color, and of depth and stencil seen through the
/// depth and stencil tests.
#[test]
fn clear_buffers_depth_and_stencil_tests() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel, true, &full());
    record(
        &mut channel,
        context,
        &[
            Command::ClearBuffer {
                drawbuffer: 0,
                value: ClearValue::Color(Vec4Value::Float([0.0, 0.0, 1.0, 1.0])),
            },
            // Depth 0.25 and stencil 1; the rectangle is at depth 0.5.
            Command::ClearBuffer {
                drawbuffer: 0,
                value: ClearValue::DepthStencil {
                    depth: 0.25,
                    stencil: 1,
                },
            },
            Command::Enable {
                capability: Capability::DepthTest,
            },
            color([1.0, 0.0, 0.0, 1.0]),
            draw(6),
        ],
    );
    let blue = read(&mut channel, context);
    assert_eq!(pixel(&blue, 5, 5), [0, 0, 255, 255], "LESS fails at 0.25");
    record(
        &mut channel,
        context,
        &[
            Command::DepthFunc {
                func: CompareFunc::Greater,
            },
            Command::Enable {
                capability: Capability::StencilTest,
            },
            Command::StencilFunc {
                face: Face::FrontAndBack,
                func: CompareFunc::Equal,
                reference: 0,
                mask: 0xFF,
            },
            draw(6),
        ],
    );
    assert_eq!(
        pixel(&read(&mut channel, context), 5, 5),
        [0, 0, 255, 255],
        "the stencil test fails"
    );
    record(
        &mut channel,
        context,
        &[
            Command::StencilFunc {
                face: Face::FrontAndBack,
                func: CompareFunc::Equal,
                reference: 1,
                mask: 0xFF,
            },
            Command::StencilOp {
                face: Face::FrontAndBack,
                fail: StencilAction::Keep,
                depth_fail: StencilAction::Keep,
                pass: StencilAction::Incr,
            },
            draw(6),
            // The stencil is 2 now: a second draw at reference 1 fails.
            color([0.0, 1.0, 0.0, 1.0]),
            draw(6),
        ],
    );
    assert_eq!(pixel(&read(&mut channel, context), 5, 5), [255, 0, 0, 255]);
    // clearBufferiv of the stencil and clearBufferfv of the depth (the
    // red draw wrote 0.5), then the same draw passes.
    record(
        &mut channel,
        context,
        &[
            Command::ClearBuffer {
                drawbuffer: 0,
                value: ClearValue::Stencil(1),
            },
            Command::ClearBuffer {
                drawbuffer: 0,
                value: ClearValue::Depth(0.25),
            },
            draw(6),
        ],
    );
    assert_eq!(pixel(&read(&mut channel, context), 5, 5), [0, 255, 0, 255]);
    complete(&mut channel);
}

/// Blending with `blendFuncSeparate` and `blendColor`; culling with
/// `cullFace` and `frontFace`.
#[test]
fn blending_and_culling() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel, true, &full());
    record(
        &mut channel,
        context,
        &[
            Command::ClearColor {
                color: [0.0, 0.0, 1.0, 1.0],
            },
            Command::Clear {
                mask: COLOR_BUFFER_BIT,
            },
            Command::Enable {
                capability: Capability::Blend,
            },
            Command::BlendColor {
                color: [0.5, 0.5, 0.5, 0.5],
            },
            Command::BlendFuncSeparate {
                source_rgb: BlendFactor::ConstantColor,
                destination_rgb: BlendFactor::OneMinusConstantColor,
                source_alpha: BlendFactor::One,
                destination_alpha: BlendFactor::Zero,
            },
            color([1.0, 0.0, 0.0, 0.25]),
            draw(6),
        ],
    );
    let [r, g, b, a] = pixel(&read(&mut channel, context), 5, 5);
    assert!(
        r.abs_diff(128) <= 1 && g == 0 && b.abs_diff(128) <= 1,
        "{r} {g} {b}"
    );
    assert_eq!(a, 64, "the alpha factors: 0.25 x 1 + 1 x 0");
    record(
        &mut channel,
        context,
        &[
            Command::Disable {
                capability: Capability::Blend,
            },
            Command::Enable {
                capability: Capability::CullFace,
            },
            Command::CullFace { face: Face::Back },
            Command::FrontFace {
                mode: FrontFace::Cw,
            },
            color([0.0, 1.0, 0.0, 1.0]),
            // Counter-clockwise triangles are back faces now: culled.
            draw(6),
        ],
    );
    assert_eq!(pixel(&read(&mut channel, context), 5, 5)[1], 0, "culled");
    record(
        &mut channel,
        context,
        &[
            Command::FrontFace {
                mode: FrontFace::Ccw,
            },
            draw(6),
        ],
    );
    assert_eq!(pixel(&read(&mut channel, context), 5, 5), [0, 255, 0, 255]);
    complete(&mut channel);
}

/// An instanced draw: attribute 1 (the offset) advances once per instance.
#[test]
fn an_instanced_draw() {
    let host = host();
    let mut channel = Channel::new(&host);
    // A rectangle in the bottom left quarter; instance 1 moves it to the
    // top right.
    let context = setup(&mut channel, true, &rectangle(-1.0, -1.0, 0.0, 0.0));
    let offsets = floats(&[0.0, 0.0, 1.0, 1.0]);
    record(
        &mut channel,
        context,
        &[
            Command::CreateBuffer { buffer: 2 },
            Command::BindBuffer {
                target: BufferTarget::Array,
                buffer: Some(2),
            },
            Command::BufferData {
                target: BufferTarget::Array,
                source: BufferSource::Data(Data::Inline(&offsets)),
                usage: BufferUsage::StaticDraw,
            },
            Command::EnableVertexAttribArray { index: 1 },
            pointer(1),
            Command::VertexAttribDivisor {
                index: 1,
                divisor: 1,
            },
            color([1.0, 0.0, 0.0, 1.0]),
            Command::DrawArraysInstanced {
                mode: DrawMode::Triangles,
                first: 0,
                count: 6,
                instances: 2,
            },
        ],
    );
    let image = read(&mut channel, context);
    assert_eq!(pixel(&image, 4, 28), [255, 0, 0, 255], "instance 0");
    assert_eq!(pixel(&image, 28, 4), [255, 0, 0, 255], "instance 1");
    assert_eq!(pixel(&image, 28, 28), [0, 0, 0, 0], "no instance");
    complete(&mut channel);
}

/// A draw through a vertex array object: its attributes and element
/// array buffer; the default vertex array has neither. Deleting the bound
/// vertex array leaves the default one bound.
#[test]
fn a_draw_through_a_vertex_array_object() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel, true, &full());
    let indices: Vec<u8> = [0u16, 1, 2, 3, 4, 5]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    record(
        &mut channel,
        context,
        &[
            Command::DisableVertexAttribArray { index: 0 },
            Command::CreateVertexArray { vertex_array: 1 },
            Command::BindVertexArray {
                vertex_array: Some(1),
            },
            Command::EnableVertexAttribArray { index: 0 },
            pointer(0),
            Command::CreateBuffer { buffer: 2 },
            Command::BindBuffer {
                target: BufferTarget::ElementArray,
                buffer: Some(2),
            },
            Command::BufferData {
                target: BufferTarget::ElementArray,
                source: BufferSource::Data(Data::Inline(&indices)),
                usage: BufferUsage::StaticDraw,
            },
            Command::BindVertexArray { vertex_array: None },
            Command::BindVertexArray {
                vertex_array: Some(1),
            },
            color([0.0, 0.0, 1.0, 1.0]),
            Command::DrawElementsInstanced {
                mode: DrawMode::Triangles,
                count: 6,
                kind: swb_gpu_ipc::IndexType::UnsignedShort,
                offset: 0,
                instances: 1,
            },
            Command::DeleteVertexArray { vertex_array: 1 },
            // The default vertex array: attribute 0 is disabled there.
            color([1.0, 0.0, 0.0, 1.0]),
            draw(6),
        ],
    );
    complete(&mut channel);
    assert_eq!(pixel(&read(&mut channel, context), 9, 9), [0, 0, 255, 255]);
}

/// `bufferSubData` and `copyBufferSubData` before a draw, and
/// `getBufferSubData` of the result.
#[test]
fn buffer_ranges_then_a_draw() {
    let host = host();
    let mut channel = Channel::new(&host);
    // Buffer 1 starts with a rectangle outside the view.
    let context = setup(&mut channel, true, &rectangle(2.0, 2.0, 3.0, 3.0));
    let left = rectangle(-1.0, -1.0, 0.0, 1.0);
    let right = rectangle(0.0, -1.0, 1.0, 1.0);
    record(
        &mut channel,
        context,
        &[
            Command::BufferSubData {
                target: BufferTarget::Array,
                offset: 0,
                data: Data::Inline(&left),
            },
            color([1.0, 0.0, 0.0, 1.0]),
            draw(6),
            Command::CreateBuffer { buffer: 2 },
            Command::BindBuffer {
                target: BufferTarget::CopyRead,
                buffer: Some(2),
            },
            Command::BufferData {
                target: BufferTarget::CopyRead,
                source: BufferSource::Data(Data::Inline(&right)),
                usage: BufferUsage::StaticDraw,
            },
            Command::BindBuffer {
                target: BufferTarget::CopyWrite,
                buffer: Some(1),
            },
            Command::CopyBufferSubData {
                read: BufferTarget::CopyRead,
                write: BufferTarget::CopyWrite,
                read_offset: 0,
                write_offset: 0,
                size: right.len() as u64,
            },
            color([0.0, 1.0, 0.0, 1.0]),
            draw(6),
        ],
    );
    let image = read(&mut channel, context);
    assert_eq!(pixel(&image, 4, 4), [255, 0, 0, 255]);
    assert_eq!(pixel(&image, 28, 4), [0, 255, 0, 255]);
    let bytes = channel
        .read(
            context,
            ReadRequest::Buffer {
                buffer: 1,
                source_offset: 8,
                len: 16,
                offset: 0,
            },
            16,
        )
        .expect("getBufferSubData");
    assert_eq!(bytes, right[8..24]);
    // A range outside the buffer gives no bytes (the browser checks it
    // first; the GPU process refuses it too).
    assert!(
        channel
            .read(
                context,
                ReadRequest::Buffer {
                    buffer: 1,
                    source_offset: 40,
                    len: 16,
                    offset: 0,
                },
                16,
            )
            .is_err()
    );
    complete(&mut channel);
}

/// Data over 64 MiB: a zero-filled buffer, then parts through the
/// transfer area (the channel waits for the GPU process between them).
#[test]
fn an_upload_over_64_mib_in_parts() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel, true, &full());
    let len = (64usize << 20) + 4096;
    let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
    record(
        &mut channel,
        context,
        &[
            Command::CreateBuffer { buffer: 2 },
            Command::BindBuffer {
                target: BufferTarget::CopyWrite,
                buffer: Some(2),
            },
            Command::BufferData {
                target: BufferTarget::CopyWrite,
                source: BufferSource::Zeroed(len as u64),
                usage: BufferUsage::StaticDraw,
            },
        ],
    );
    for (start, part) in swb_gpu_ipc::upload_parts(len as u64) {
        let (start, part) = (start as usize, part as usize);
        let bytes = &data[start..start + part];
        let data = if part <= swb_gpu_ipc::INLINE_DATA_MAX {
            Data::Inline(bytes)
        } else {
            channel.transfer(bytes).expect("transfer")
        };
        let command = Command::BufferSubData {
            target: BufferTarget::CopyWrite,
            offset: start as u64,
            data,
        };
        channel.record(context, &command).expect("a record");
    }
    complete(&mut channel);
    for at in [0usize, (64 << 20) - 8, len - 16] {
        let bytes = channel
            .read(
                context,
                ReadRequest::Buffer {
                    buffer: 2,
                    source_offset: at as u64,
                    len: 16,
                    offset: 0,
                },
                16,
            )
            .expect("getBufferSubData");
        assert_eq!(bytes, data[at..at + 16], "at {at}");
    }
}
