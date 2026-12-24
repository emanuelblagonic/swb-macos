//! Transform feedback in the real GPU process (ADR 0181 section 4): a
//! capture into a range of a buffer with a pause, the count of the
//! primitives that it wrote, and the checks of the process. A command
//! that breaks a rule of a capture (a draw that would write past the
//! range, a buffer of the capture that gets new data, a begin without a
//! buffer) loses its context and nothing else, and the driver does not
//! see it. Bytes that a capture wrote are indices like any others for
//! the bounds of a draw.
//!
//! The process is `swb --gpu-process` of this test build on the software
//! renderer of the tests. Run with `just check-webgl` (on macOS:
//! `tools/macos/check.sh`).

use std::path::Path;

use swb_gpu_ipc::{
    AttribType, BufferSource, BufferTarget, BufferUsage, Channel, Command, ContextAttributes, Data,
    DrawMode, ErrorCode, Event, ExtCommand, FeedbackCommand, FeedbackMode, GpuHost, IndexType,
    Loss, LossReason, QueryTarget, ReadRequest, ShaderKind, TEST_DEADLINE, encode_uniform_names,
    encode_varying_names,
};

/// The vertex shader in the form that the browser sends: the outputs
/// have the names of the emitted shader.
const VERTEX: &str = "#version 300 es
layout(location = 0) in float a_value;
out float _utwice;
flat out int _uindex;
void main() {
    _utwice = a_value * 2.0;
    _uindex = gl_VertexID + 7;
    gl_Position = vec4(0.0, 0.0, 0.0, 1.0);
    gl_PointSize = 1.0;
}
";

const FRAGMENT: &str = "#version 300 es
precision mediump float;
out vec4 color;
void main() { color = vec4(1.0); }
";

/// The bytes of one captured vertex: a float and an int.
const STRIDE: u64 = 8;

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
        .create_context(attributes, 16, 16)
        .expect("a context")
}

/// Flushes and waits for the flush; gives the events.
fn complete(channel: &mut Channel) -> Vec<Event> {
    if let Some(sequence) = channel.flush().expect("a flush") {
        channel.wait_completed(sequence).expect("completed");
    }
    channel.take_events()
}

fn feedback(command: FeedbackCommand<'_>) -> Command<'_> {
    Command::Ext(ExtCommand::Feedback(command))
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

/// The program 1 that captures the outputs `names` (the encoded list)
/// into one buffer, in use; the attribute 0 reads the floats `values`
/// from the buffer 1.
fn program<'a>(names: &'a [u8], uniforms: &'a [u8], values: &'a [u8]) -> Vec<Command<'a>> {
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
        feedback(FeedbackCommand::Varyings {
            program: 1,
            separate: false,
            names,
        }),
        Command::LinkProgram {
            program: 1,
            uniforms: Data::Inline(uniforms),
        },
        Command::UseProgram { program: Some(1) },
    ];
    let data = BufferSource::Data(Data::Inline(values));
    commands.extend(buffer(1, BufferTarget::Array, data));
    commands.extend([
        Command::EnableVertexAttribArray { index: 0 },
        Command::VertexAttribPointer {
            index: 0,
            size: 1,
            kind: AttribType::Float,
            normalized: false,
            stride: 0,
            offset: 0,
        },
    ]);
    commands
}

/// The buffer 2 of `size` zero bytes at the binding point 0 of the bound
/// transform feedback object (`range`: a part of it).
fn target(size: u64, range: Option<[u64; 2]>) -> Vec<Command<'static>> {
    let zeroed = BufferSource::Zeroed(size);
    let mut commands = buffer(2, BufferTarget::TransformFeedback, zeroed).to_vec();
    commands.push(feedback(FeedbackCommand::BindBuffer {
        index: 0,
        buffer: Some(2),
        range,
    }));
    commands
}

fn begin() -> Command<'static> {
    feedback(FeedbackCommand::Begin {
        mode: FeedbackMode::Points,
    })
}

fn points(first: u32, count: u32) -> Command<'static> {
    Command::DrawArrays {
        mode: DrawMode::Points,
        first,
        count,
    }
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

/// The floats 1, 2, 3, 4 of the attribute.
fn values() -> Vec<u8> {
    [1.0f32, 2.0, 3.0, 4.0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

/// The bytes that the capture of the vertex `index` writes.
fn vertex(index: u8) -> Vec<u8> {
    let twice = f32::from(index + 1) * 2.0;
    let mut bytes = twice.to_le_bytes().to_vec();
    bytes.extend(i32::from(index + 7).to_le_bytes());
    bytes
}

#[test]
fn a_capture_writes_into_its_range_and_counts() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = context(&mut channel);
    let names = encode_varying_names(&["_utwice", "_uindex"]);
    let uniforms = encode_uniform_names(&[]);
    let values = values();
    let mut commands = program(&names, &uniforms, &values);
    // Room for 4 vertices from the byte 8 on.
    commands.extend(target(64, Some([8, 4 * STRIDE])));
    commands.extend([
        Command::CreateQuery { query: 1 },
        Command::BeginQuery {
            target: QueryTarget::TransformFeedbackPrimitivesWritten,
            query: 1,
        },
        begin(),
        points(0, 3),
        // A pause: the draw writes nothing and is not counted.
        feedback(FeedbackCommand::Pause),
        points(0, 4),
        feedback(FeedbackCommand::Resume),
        points(3, 1),
        feedback(FeedbackCommand::End),
        Command::EndQuery {
            target: QueryTarget::TransformFeedbackPrimitivesWritten,
            serial: 1,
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
    let captured = read_buffer(&mut channel, context, 2, 64);
    assert_eq!(captured[..8], [0; 8]);
    let expected: Vec<u8> = (0..4).flat_map(vertex).collect();
    assert_eq!(captured[8..40], expected);
    assert_eq!(captured[40..], [0; 24], "nothing after the range");
    let results: Vec<(u32, u32, u32)> = events
        .iter()
        .flat_map(|e| match e {
            Event::QueryResults { results, .. } => results
                .iter()
                .map(|r| (r.query, r.serial, r.value))
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(results, [(1, 1, 4)], "{events:?}");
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

/// Each row: commands after a program that captures 8 bytes for each
/// vertex and a buffer with room for 2 vertices.
fn bad_commands() -> Vec<(&'static str, Vec<Command<'static>>)> {
    let end = || feedback(FeedbackCommand::End);
    let pause = || feedback(FeedbackCommand::Pause);
    let resume = || feedback(FeedbackCommand::Resume);
    let point = |index, buffer| {
        feedback(FeedbackCommand::BindBuffer {
            index,
            buffer,
            range: None,
        })
    };
    let data = |target| Command::BufferData {
        target,
        source: BufferSource::Zeroed(64),
        usage: BufferUsage::StaticDraw,
    };
    let object = |feedback_id| {
        vec![
            feedback(FeedbackCommand::Create {
                feedback: feedback_id,
            }),
            feedback(FeedbackCommand::Bind {
                feedback: Some(feedback_id),
            }),
        ]
    };
    let elements = Command::DrawElements {
        mode: DrawMode::Points,
        count: 1,
        kind: IndexType::UnsignedShort,
        offset: 0,
    };
    let mut with_indices = buffer(3, BufferTarget::ElementArray, BufferSource::Zeroed(8)).to_vec();
    with_indices.extend([begin(), elements]);
    let mut other_object = vec![begin(), pause()];
    other_object.extend(object(1));
    other_object.extend([point(0, Some(2)), data(BufferTarget::TransformFeedback)]);
    let mut deleted_object = object(1);
    deleted_object.extend([
        point(0, Some(2)),
        begin(),
        feedback(FeedbackCommand::Delete { feedback: 1 }),
    ]);
    vec![
        ("one vertex too many", vec![begin(), points(0, 3)]),
        (
            "one vertex too many after others",
            vec![begin(), points(0, 1), points(0, 1), points(0, 1)],
        ),
        (
            "a pause does not give room",
            vec![begin(), points(0, 2), pause(), resume(), points(0, 1)],
        ),
        (
            "another mode",
            vec![
                begin(),
                Command::DrawArrays {
                    mode: DrawMode::Triangles,
                    first: 0,
                    count: 3,
                },
            ],
        ),
        ("a draw with indices", with_indices),
        ("a second begin", vec![begin(), begin()]),
        ("an end without a capture", vec![end()]),
        ("a pause without a capture", vec![pause()]),
        ("a resume without a pause", vec![begin(), resume()]),
        ("a second pause", vec![begin(), pause(), pause()]),
        ("no buffer", vec![point(0, None), begin()]),
        ("an unknown buffer", vec![point(1, Some(77))]),
        ("a bind during a capture", vec![begin(), point(0, None)]),
        (
            "a bind during a pause",
            vec![begin(), pause(), point(1, Some(2))],
        ),
        (
            "new data for the buffer",
            vec![begin(), data(BufferTarget::TransformFeedback)],
        ),
        ("new data from another object", other_object),
        (
            "another program",
            vec![begin(), Command::UseProgram { program: None }],
        ),
        (
            "another object",
            vec![begin(), feedback(FeedbackCommand::Bind { feedback: None })],
        ),
        ("an object that captures is deleted", deleted_object),
        (
            "an unknown object",
            vec![feedback(FeedbackCommand::Bind { feedback: Some(9) })],
        ),
    ]
}

#[test]
fn a_command_that_breaks_a_rule_loses_its_context_only() {
    let host = host();
    let mut channel = Channel::new(&host);
    let names = encode_varying_names(&["_utwice", "_uindex"]);
    let uniforms = encode_uniform_names(&[]);
    let values = values();
    let setup = || {
        let mut commands = program(&names, &uniforms, &values);
        commands.extend(target(2 * STRIDE, None));
        commands
    };
    // The control: what the rows build on is good.
    let mut good = setup();
    good.extend([begin(), points(0, 2), feedback(FeedbackCommand::End)]);
    assert!(!loses(&mut channel, &good));
    for (what, bad) in bad_commands() {
        let mut commands = setup();
        commands.extend(bad);
        assert!(loses(&mut channel, &commands), "{what}");
    }
    // No rule of the process: a buffer at a second binding point that
    // the program does not write (the browser refuses the begin), and a
    // capture without a program (the browser refuses it; in the process
    // it is the state after a link that the driver rejected: the capture
    // runs in the safe layer only and the draw is not done).
    let point = feedback(FeedbackCommand::BindBuffer {
        index: 3,
        buffer: Some(2),
        range: None,
    });
    let unused = Command::UseProgram { program: None };
    for extra in [point, unused] {
        let mut commands = setup();
        commands.extend([extra, begin(), points(0, 1)]);
        commands.push(feedback(FeedbackCommand::End));
        assert!(!loses(&mut channel, &commands));
    }
    // The names of the outputs: no program.
    let unknown = [feedback(FeedbackCommand::Varyings {
        program: 5,
        separate: false,
        names: &names,
    })];
    assert!(loses(&mut channel, &unknown), "an unknown program");
    // The other contexts of the page still work.
    assert!(!loses(&mut channel, &good));
}

/// A page cannot bind a buffer of captured outputs as an element array
/// buffer (the browser refuses it), but the process does not rely on
/// that: the bytes that a capture wrote are the indices that the bounds
/// of the next draw see. On macOS (no robust buffer access) the draw is
/// not done and the page gets `INVALID_OPERATION`.
#[test]
fn captured_bytes_are_the_indices_that_a_draw_is_checked_with() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = context(&mut channel);
    // The second output only: the ints 7 and 8, as indices of 4 vertices.
    let names = encode_varying_names(&["_uindex"]);
    let uniforms = encode_uniform_names(&[]);
    let values = values();
    let mut commands = program(&names, &uniforms, &values);
    commands.extend(target(8, None));
    let draw = Command::DrawElements {
        mode: DrawMode::Points,
        count: 2,
        kind: IndexType::UnsignedInt,
        offset: 0,
    };
    commands.extend([
        Command::BindBuffer {
            target: BufferTarget::ElementArray,
            buffer: Some(2),
        },
        // The zeros of the new buffer: good indices.
        draw.clone(),
    ]);
    for command in &commands {
        channel.record(context, command).expect("a record");
    }
    let events = complete(&mut channel);
    assert!(
        !events.iter().any(|e| matches!(e, Event::Errors { .. })),
        "the indices 0, 0: {events:?}"
    );
    let commands = [
        begin(),
        points(0, 2),
        feedback(FeedbackCommand::End),
        feedback(FeedbackCommand::BindBuffer {
            index: 0,
            buffer: None,
            range: None,
        }),
        draw,
    ];
    for command in &commands {
        channel.record(context, command).expect("a record");
    }
    let events = complete(&mut channel);
    assert!(!channel.is_lost(context), "{events:?}");
    let captured = read_buffer(&mut channel, context, 2, 8);
    assert_eq!(captured, [7, 0, 0, 0, 8, 0, 0, 0]);
    let refused = events.contains(&Event::Errors {
        context,
        codes: vec![ErrorCode::InvalidOperation],
    });
    if cfg!(target_os = "macos") {
        assert!(refused, "{events:?}");
    }
}
