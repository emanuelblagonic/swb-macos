//! The GPU process tests of the records of M23 step 5b3 (ADR 0060), on
//! llvmpipe as `gpu_process.rs`: a multisampled renderbuffer drawn,
//! resolved with `blitFramebuffer` and read back; blits from the drawing
//! buffer with and without `antialias` and into it without; a layer of a
//! 2D array texture as a color attachment; the zeros of a new
//! renderbuffer; occlusion query results with the `Completed` of their
//! flush; query records that break the protocol's rules lose the context.
//! (Sync objects have no record: the browser signals them from the
//! `Completed` of their task's flush, `crates/engine/tests/webgl.rs`.)
//! And the record of `drawingBufferStorage` (ADR 0181 section 5): the
//! format of the drawing buffer from its next resize on.
//!
//! Run with `just check-webgl` (it needs EGL and Mesa's llvmpipe).

use std::path::Path;

use swb_gpu_ipc::{
    Attachment, AttribType, BufferSource, BufferTarget, BufferUsage, Channel, ColorBuffer, Command,
    ContextAttributes, Data, DrawMode, Event, ExtCommand, FramebufferTarget, GpuHost, PixelFormat,
    PixelStore, PixelType, QueryTarget, ReadRequest, RenderbufferFormat, ShaderKind, SizedFormat,
    TEST_DEADLINE, TextureTarget, UniformName, UniformValues, encode_uniform_names,
};

const SIZE: u32 = 16;
const COLOR_BUFFER_BIT: u32 = 0x4000;

fn host() -> GpuHost {
    GpuHost::for_tests(Some(Path::new(env!("CARGO_BIN_EXE_swb"))), TEST_DEADLINE)
}

fn attributes(antialias: bool) -> ContextAttributes {
    ContextAttributes {
        alpha: true,
        depth: false,
        stencil: false,
        antialias,
        preserve_drawing_buffer: true,
    }
}

const VERTEX: &str = "#version 300 es
layout(location = 0) in vec2 a_position;
void main() { gl_Position = vec4(a_position, 0.0, 1.0); }
";

const FRAGMENT: &str = "#version 300 es
precision mediump float;
uniform vec4 u_color;
out vec4 color;
void main() { color = u_color; }
";

fn record(channel: &mut Channel, context: u32, commands: &[Command<'_>]) {
    for command in commands {
        channel.record(context, command).expect("a record");
    }
}

/// A context of `SIZE` x `SIZE` with the program of [`VERTEX`] and
/// [`FRAGMENT`] in use (its uniform `u_color` is uniform 0) and the lower
/// left triangle of the clip space as attribute 0.
fn setup(channel: &mut Channel, antialias: bool) -> u32 {
    let context = channel
        .create_context(attributes(antialias), SIZE, SIZE)
        .expect("a context");
    let uniforms = encode_uniform_names(&[UniformName {
        name: "u_color".to_owned(),
        size: 1,
    }]);
    let vertices: Vec<u8> = [-1.0f32, -1.0, 1.0, -1.0, -1.0, 1.0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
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
            Command::Uniform {
                location: 0,
                values: UniformValues::Float {
                    components: 4,
                    values: vec![0.0, 1.0, 0.0, 1.0],
                },
            },
        ],
    );
    context
}

/// Framebuffer `framebuffer` with renderbuffer `renderbuffer` (RGBA8, of
/// `samples`) as its color attachment, bound to both targets.
fn renderbuffer_target(framebuffer: u32, renderbuffer: u32, samples: u32) -> Vec<Command<'static>> {
    vec![
        Command::CreateFramebuffer { framebuffer },
        Command::BindFramebuffer {
            target: FramebufferTarget::Framebuffer,
            framebuffer: Some(framebuffer),
        },
        Command::CreateRenderbuffer { renderbuffer },
        Command::RenderbufferStorage {
            renderbuffer,
            samples,
            format: RenderbufferFormat::Rgba8,
            width: SIZE,
            height: SIZE,
        },
        Command::FramebufferRenderbuffer {
            target: FramebufferTarget::Framebuffer,
            attachment: Attachment::Color0,
            renderbuffer: Some(renderbuffer),
        },
    ]
}

fn clear(rgba: [f32; 4]) -> [Command<'static>; 2] {
    [
        Command::ClearColor { color: rgba },
        Command::Clear {
            mask: COLOR_BUFFER_BIT,
        },
    ]
}

fn bind(target: FramebufferTarget, framebuffer: Option<u32>) -> Command<'static> {
    Command::BindFramebuffer {
        target,
        framebuffer,
    }
}

fn blit(source: [i32; 4], destination: [i32; 4]) -> Command<'static> {
    Command::BlitFramebuffer {
        source,
        destination,
        mask: COLOR_BUFFER_BIT,
        linear: false,
    }
}

const ALL: [i32; 4] = [0, 0, SIZE as i32, SIZE as i32];

/// `readPixels` of the whole read framebuffer (RGBA rows, bottom first).
fn read_pixels(channel: &mut Channel, context: u32) -> Vec<u8> {
    let request = ReadRequest::Pixels {
        x: 0,
        y: 0,
        width: SIZE,
        height: SIZE,
        format: PixelFormat::Rgba,
        kind: PixelType::UnsignedByte,
        pack: PixelStore::TIGHT,
        offset: 0,
    };
    channel
        .read(context, request, u64::from(SIZE * SIZE * 4))
        .expect("readPixels")
}

/// The RGBA at (x, y) of rows whose bottom row is first.
fn pixel(image: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE + x) * 4) as usize;
    [image[i], image[i + 1], image[i + 2], image[i + 3]]
}

/// Flushes and waits; gives the events (panics on a lost context or a
/// driver error).
fn complete(channel: &mut Channel) -> Vec<Event> {
    if let Some(sequence) = channel.flush().expect("a flush") {
        channel.wait_completed(sequence).expect("completed");
    }
    let events = channel.take_events();
    assert!(
        events
            .iter()
            .all(|e| matches!(e, Event::Completed { .. } | Event::QueryResults { .. })),
        "{events:?}"
    );
    events
}

const GREEN: [u8; 4] = [0, 255, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

/// A triangle drawn into a multisampled renderbuffer, resolved into a
/// single-sample one, then blitted into the drawing buffer
/// (`antialias: false`) and read: the corners have the triangle's and the
/// clear's colors, and a pixel on the edge a mix of both samples.
#[test]
fn a_multisample_renderbuffer_is_resolved_with_a_blit() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel, false);
    let mut commands = renderbuffer_target(1, 1, 4);
    commands.extend(clear([1.0, 0.0, 0.0, 1.0]));
    commands.push(Command::DrawArrays {
        mode: DrawMode::Triangles,
        first: 0,
        count: 3,
    });
    commands.extend(renderbuffer_target(2, 2, 0));
    commands.extend([
        bind(FramebufferTarget::ReadFramebuffer, Some(1)),
        blit(ALL, ALL),
        bind(FramebufferTarget::ReadFramebuffer, Some(2)),
        bind(FramebufferTarget::DrawFramebuffer, None),
        blit(ALL, ALL),
        bind(FramebufferTarget::ReadFramebuffer, None),
    ]);
    record(&mut channel, context, &commands);
    let image = read_pixels(&mut channel, context);
    assert_eq!(pixel(&image, 0, 0), GREEN);
    assert_eq!(pixel(&image, SIZE - 1, SIZE - 1), RED);
    let edge = pixel(&image, SIZE - 1, 0);
    assert!(
        edge[0] > 0 && edge[1] > 0 && edge[0] < 255,
        "the samples of an edge pixel are resolved: {edge:?}"
    );
    complete(&mut channel);
}

/// The multisampled drawing buffer (`antialias: true`) blitted with its
/// own rectangle into a framebuffer object, and the same without
/// `antialias` with a flip.
#[test]
fn blits_from_the_drawing_buffer() {
    let host = host();
    let mut channel = Channel::new(&host);
    for antialias in [true, false] {
        let context = setup(&mut channel, antialias);
        let mut commands = Vec::new();
        commands.extend(clear([1.0, 0.0, 0.0, 1.0]));
        commands.push(Command::DrawArrays {
            mode: DrawMode::Triangles,
            first: 0,
            count: 3,
        });
        commands.extend(renderbuffer_target(1, 1, 0));
        commands.extend(clear([0.0, 0.0, 1.0, 1.0]));
        commands.push(bind(FramebufferTarget::ReadFramebuffer, None));
        let destination = if antialias {
            ALL
        } else {
            [0, SIZE as i32, SIZE as i32, 0]
        };
        commands.push(blit(ALL, destination));
        commands.push(bind(FramebufferTarget::ReadFramebuffer, Some(1)));
        record(&mut channel, context, &commands);
        let image = read_pixels(&mut channel, context);
        let (green, red) = if antialias {
            ((0, 0), (SIZE - 1, SIZE - 1))
        } else {
            ((0, SIZE - 1), (SIZE - 1, 0))
        };
        assert_eq!(
            pixel(&image, green.0, green.1),
            GREEN,
            "antialias {antialias}"
        );
        assert_eq!(pixel(&image, red.0, red.1), RED, "antialias {antialias}");
        complete(&mut channel);
    }
}

/// Two layers of a 2D array texture as the color attachment: each clear
/// reaches its own layer.
#[test]
fn a_layer_of_an_array_texture_is_a_color_attachment() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel, false);
    let layer = |layer: u32| Command::FramebufferTextureLayer {
        target: FramebufferTarget::Framebuffer,
        attachment: Attachment::Color0,
        texture: Some(1),
        level: 0,
        layer,
    };
    let mut commands = vec![
        Command::CreateTexture { texture: 1 },
        Command::BindTexture {
            target: TextureTarget::Texture2dArray,
            texture: Some(1),
        },
        Command::TexStorage3d {
            target: TextureTarget::Texture2dArray,
            levels: 1,
            format: SizedFormat::Rgba8,
            size: [SIZE, SIZE, 3],
        },
        Command::CreateFramebuffer { framebuffer: 1 },
        bind(FramebufferTarget::Framebuffer, Some(1)),
        layer(2),
    ];
    commands.extend(clear([0.0, 0.0, 1.0, 1.0]));
    commands.push(layer(0));
    commands.extend(clear([1.0, 0.0, 0.0, 1.0]));
    commands.push(Command::DrawArrays {
        mode: DrawMode::Triangles,
        first: 0,
        count: 3,
    });
    record(&mut channel, context, &commands);
    let first = read_pixels(&mut channel, context);
    assert_eq!(pixel(&first, 0, 0), GREEN);
    assert_eq!(pixel(&first, SIZE - 1, SIZE - 1), RED);
    record(&mut channel, context, &[layer(2)]);
    let third = read_pixels(&mut channel, context);
    assert_eq!(pixel(&third, 0, 0), [0, 0, 255, 255]);
    record(&mut channel, context, &[layer(1)]);
    let second = read_pixels(&mut channel, context);
    assert_eq!(
        pixel(&second, 3, 3),
        [0, 0, 0, 0],
        "texStorage images are zero"
    );
    complete(&mut channel);
}

/// A new renderbuffer reads as zero (WebGL 1 §4.1), also after the page
/// changed its clear color, and the page's clear color stays.
#[test]
fn a_new_renderbuffer_reads_as_zero() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel, false);
    let mut commands = vec![Command::ClearColor {
        color: [1.0, 1.0, 0.0, 1.0],
    }];
    commands.extend(renderbuffer_target(1, 1, 0));
    record(&mut channel, context, &commands);
    let image = read_pixels(&mut channel, context);
    assert!(image.iter().all(|&b| b == 0), "a new renderbuffer is zero");
    record(
        &mut channel,
        context,
        &[Command::Clear {
            mask: COLOR_BUFFER_BIT,
        }],
    );
    let image = read_pixels(&mut channel, context);
    assert_eq!(
        pixel(&image, 5, 5),
        [255, 255, 0, 255],
        "the page's clear color"
    );
    complete(&mut channel);
}

/// Occlusion queries: their results come before the `Completed` of the
/// flush that ended them (a draw passes samples, an empty query none, the
/// transform feedback query 0); a query that began again in a later flush
/// has no result for its old end.
#[test]
fn query_results_come_with_their_flush() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = setup(&mut channel, false);
    let draw = Command::DrawArrays {
        mode: DrawMode::Triangles,
        first: 0,
        count: 3,
    };
    let commands = [
        Command::CreateQuery { query: 1 },
        Command::CreateQuery { query: 2 },
        Command::CreateQuery { query: 3 },
        Command::BeginQuery {
            target: QueryTarget::AnySamplesPassed,
            query: 1,
        },
        draw.clone(),
        Command::EndQuery {
            target: QueryTarget::AnySamplesPassed,
            serial: 1,
        },
        Command::BeginQuery {
            target: QueryTarget::AnySamplesPassedConservative,
            query: 2,
        },
        Command::EndQuery {
            target: QueryTarget::AnySamplesPassedConservative,
            serial: 2,
        },
        Command::BeginQuery {
            target: QueryTarget::TransformFeedbackPrimitivesWritten,
            query: 3,
        },
        draw.clone(),
        Command::EndQuery {
            target: QueryTarget::TransformFeedbackPrimitivesWritten,
            serial: 3,
        },
    ];
    record(&mut channel, context, &commands);
    let events = complete(&mut channel);
    assert_eq!(results_of(&events), [(1, 1, 1), (2, 2, 0), (3, 3, 0)]);
    let last = events.last().expect("events");
    assert!(matches!(last, Event::Completed { .. }), "{events:?}");
    // Query 1 ends again, then begins again in the same flush: no result
    // for either end.
    record(
        &mut channel,
        context,
        &[
            Command::BeginQuery {
                target: QueryTarget::AnySamplesPassed,
                query: 1,
            },
            Command::EndQuery {
                target: QueryTarget::AnySamplesPassed,
                serial: 4,
            },
            Command::BeginQuery {
                target: QueryTarget::AnySamplesPassed,
                query: 1,
            },
        ],
    );
    let events = complete(&mut channel);
    assert_eq!(results_of(&events), [], "{events:?}");
    record(
        &mut channel,
        context,
        &[
            Command::EndQuery {
                target: QueryTarget::AnySamplesPassed,
                serial: 5,
            },
            Command::DeleteQuery { query: 1 },
        ],
    );
    let events = complete(&mut channel);
    assert_eq!(results_of(&events), [], "a deleted query: {events:?}");
}

/// The query results of `events` as (query, serial, value), sorted.
fn results_of(events: &[Event]) -> Vec<(u32, u32, u32)> {
    let mut results: Vec<(u32, u32, u32)> = events
        .iter()
        .flat_map(|e| match e {
            Event::QueryResults { results, .. } => results
                .iter()
                .map(|r| (r.query, r.serial, r.value))
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    results.sort_unstable();
    results
}

/// Records that break the rules of queries (an end without an active
/// query, a begin while one is active, a delete of an active query) lose
/// their context; another context of the channel goes on.
#[test]
fn query_records_against_the_rules_lose_the_context() {
    let host = host();
    let mut channel = Channel::new(&host);
    let cases: [&[Command<'_>]; 3] = [
        &[Command::EndQuery {
            target: QueryTarget::AnySamplesPassed,
            serial: 1,
        }],
        &[
            Command::CreateQuery { query: 1 },
            Command::CreateQuery { query: 2 },
            Command::BeginQuery {
                target: QueryTarget::AnySamplesPassed,
                query: 1,
            },
            Command::BeginQuery {
                target: QueryTarget::AnySamplesPassedConservative,
                query: 2,
            },
        ],
        &[
            Command::CreateQuery { query: 1 },
            Command::BeginQuery {
                target: QueryTarget::TransformFeedbackPrimitivesWritten,
                query: 1,
            },
            Command::DeleteQuery { query: 1 },
        ],
    ];
    let survivor = setup(&mut channel, false);
    for commands in cases {
        let context = channel
            .create_context(attributes(false), SIZE, SIZE)
            .expect("a context");
        record(&mut channel, context, commands);
        let sequence = channel.flush().expect("a flush").expect("a sequence");
        channel.wait_completed(sequence).expect("completed");
        let events = channel.take_events();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ContextLost { context: c, .. } if *c == context)),
            "{events:?}"
        );
    }
    record(
        &mut channel,
        survivor,
        &[Command::ReadBuffer {
            source: ColorBuffer::Back,
        }],
    );
    complete(&mut channel);
}

/// The record of `drawingBufferStorage`.
fn drawing_format(format: RenderbufferFormat) -> [Command<'static>; 1] {
    [Command::Ext(ExtCommand::DrawingFormat { format })]
}

/// Presents and gives the frame image (RGBA).
fn present(channel: &mut Channel, context: u32) -> Vec<u8> {
    let sequence = channel.present(context).expect("a present");
    channel
        .wait_presented(context, sequence)
        .expect("presented");
    let mut frame = vec![0u8; (SIZE * SIZE * 4) as usize];
    channel.read_frame(context, &mut frame).expect("the frame");
    frame
}

/// True if each byte of `pixel` is at most 1 from that of `want`.
fn near(pixel: [u8; 4], want: [u8; 4]) -> bool {
    pixel.iter().zip(want).all(|(&a, b)| a.abs_diff(b) <= 1)
}

/// The format holds from the next resize on, with and without
/// `antialias`: an sRGB buffer encodes what a clear or a draw writes (0.5
/// is 188), a read gives the encoded bytes, and so does the frame that
/// the page shows.
#[test]
fn the_drawing_format_holds_from_the_next_resize() {
    for antialias in [false, true] {
        let host = host();
        let mut channel = Channel::new(&host);
        let context = setup(&mut channel, antialias);
        let gray = clear([0.5, 0.5, 0.5, 1.0]);
        record(
            &mut channel,
            context,
            &drawing_format(RenderbufferFormat::Srgb8Alpha8),
        );
        // The buffers of before the record are `RGBA8`.
        record(&mut channel, context, &gray);
        let image = read_pixels(&mut channel, context);
        assert!(
            near(pixel(&image, 3, 3), [128, 128, 128, 255]),
            "{antialias}"
        );
        channel.resize(context, SIZE, SIZE).expect("a resize");
        let image = read_pixels(&mut channel, context);
        assert!(image.iter().all(|&b| b == 0), "cleared by the resize");
        record(&mut channel, context, &gray);
        let image = read_pixels(&mut channel, context);
        assert!(
            near(pixel(&image, 3, 3), [188, 188, 188, 255]),
            "{antialias} {:?}",
            pixel(&image, 3, 3)
        );
        // A draw of [0, 0.5, 0, 1] into the lower left triangle.
        let draw = [
            Command::Uniform {
                location: 0,
                values: UniformValues::Float {
                    components: 4,
                    values: vec![0.0, 0.5, 0.0, 1.0],
                },
            },
            Command::DrawArrays {
                mode: DrawMode::Triangles,
                first: 0,
                count: 3,
            },
        ];
        record(&mut channel, context, &draw);
        let image = read_pixels(&mut channel, context);
        assert!(
            near(pixel(&image, 1, 1), [0, 188, 0, 255]),
            "{antialias} {:?}",
            pixel(&image, 1, 1)
        );
        let frame = present(&mut channel, context);
        assert!(near(pixel(&frame, SIZE - 2, 1), [188, 188, 188, 255]));
        // The frame has its top row first.
        assert!(near(pixel(&frame, 1, SIZE - 2), [0, 188, 0, 255]));
        complete(&mut channel);
    }
}

/// A float drawing buffer keeps values outside [0, 1]; the frame has them
/// clamped.
#[test]
fn a_float_drawing_buffer_keeps_wide_values() {
    for antialias in [false, true] {
        let host = host();
        let mut channel = Channel::new(&host);
        let context = setup(&mut channel, antialias);
        record(
            &mut channel,
            context,
            &drawing_format(RenderbufferFormat::Rgba16f),
        );
        complete(&mut channel);
        channel.resize(context, SIZE, SIZE).expect("a resize");
        record(&mut channel, context, &clear([2.0, 0.5, -1.0, 1.0]));
        let request = ReadRequest::Pixels {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            format: PixelFormat::Rgba,
            kind: PixelType::Float,
            pack: PixelStore::TIGHT,
            offset: 0,
        };
        let bytes = channel.read(context, request, 16).expect("readPixels");
        let (floats, _) = bytes.as_chunks::<4>();
        let floats: Vec<f32> = floats.iter().map(|c| f32::from_le_bytes(*c)).collect();
        assert_eq!(floats, [2.0, 0.5, -1.0, 1.0], "{antialias}");
        let frame = present(&mut channel, context);
        assert!(near(pixel(&frame, 3, 3), [255, 128, 0, 255]), "{antialias}");
        complete(&mut channel);
    }
}

/// A context without alpha keeps `RGB8`: the browser refuses
/// `drawingBufferStorage` there, and the process does not follow a record
/// that comes all the same.
#[test]
fn a_drawing_buffer_without_alpha_keeps_its_format() {
    let host = host();
    let mut channel = Channel::new(&host);
    let attributes = ContextAttributes {
        alpha: false,
        ..attributes(false)
    };
    let context = channel
        .create_context(attributes, SIZE, SIZE)
        .expect("a context");
    record(
        &mut channel,
        context,
        &drawing_format(RenderbufferFormat::Srgb8Alpha8),
    );
    channel.resize(context, SIZE, SIZE).expect("a resize");
    record(&mut channel, context, &clear([0.5, 0.5, 0.5, 0.0]));
    let image = read_pixels(&mut channel, context);
    assert!(near(pixel(&image, 3, 3), [128, 128, 128, 255]));
    complete(&mut channel);
}
