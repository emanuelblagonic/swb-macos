//! The uniform buffer members against a [`Recorder`](super::sink::Recorder):
//! the rules of `uniform_buffers.rs` with Chrome 159's answers (probe cases
//! `uniform-buffer-calls`, `uniform-block-program-calls` and
//! `uniform-block-draws` of `tools/probes/webgl-shaders.json`), and the
//! records that the GPU process gets.

#![allow(clippy::unwrap_used, reason = "tests")]

use super::context::{BufferInput, Context, ObjectKind, ObjectRef, Param};
use super::tests::{context, error, own};
use super::tests_objects::program;

const INVALID_ENUM: u32 = 0x0500;
const INVALID_VALUE: u32 = 0x0501;
const INVALID_OPERATION: u32 = 0x0502;
const ARRAY_BUFFER: u32 = 0x8892;
const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
const UNIFORM_BUFFER: u32 = 0x8A11;
const TRANSFORM_FEEDBACK_BUFFER: u32 = 0x8C8E;
const BINDING: u32 = 0x8A28;
const START: u32 = 0x8A29;
const SIZE: u32 = 0x8A2A;
const STATIC_DRAW: u32 = 0x88E4;
const TRIANGLES: u32 = 4;
const INVALID_INDEX: u32 = u32::MAX;

const VS: &str = "#version 300 es\nin vec4 a;\nvoid main() { gl_Position = a; }\n";

fn fs(declarations: &str, value: &str) -> String {
    format!(
        "#version 300 es\nprecision mediump float;\nout vec4 o;\n{declarations}\nvoid main() {{ o = {value}; }}\n"
    )
}

fn object(gl: &Context, id: u32) -> ObjectRef {
    own(gl, id).unwrap()
}

fn buffer(id: u32) -> Param {
    Param::Object(ObjectKind::Buffer, id)
}

/// The buffer, the start and the size of the binding point `index`.
fn point(gl: &mut Context, index: u32) -> [Param; 3] {
    [BINDING, START, SIZE].map(|name| gl.indexed_parameter(name, index))
}

fn sized(gl: &mut Context, bytes: i64) {
    gl.buffer_data(UNIFORM_BUFFER, BufferInput::Size(bytes), STATIC_DRAW);
}

/// The data size of the first block of `p`.
fn data_size(gl: &mut Context, p: u32) -> i64 {
    match gl.active_uniform_block_parameter(object(gl, p), 0, 0x8A40) {
        Param::Int(v) => v,
        other => panic!("not a size: {other:?}"),
    }
}

#[test]
fn indexed_bindings() {
    let (mut gl, recorder) = context();
    let points = match gl.parameter(0x8A2F) {
        Param::Int(v) => u32::try_from(v).unwrap(),
        other => panic!("{other:?}"),
    };
    let alignment = match gl.parameter(0x8A34) {
        Param::Int(v) => v,
        other => panic!("{other:?}"),
    };
    assert!(points >= 24 && alignment >= 1);
    let none = [Param::Null, Param::Int(0), Param::Int(0)];
    assert_eq!(point(&mut gl, 0), none);
    assert_eq!(point(&mut gl, points - 1), none);
    assert_eq!(error(&mut gl), 0);
    // An index past the binding points, a name of another kind.
    assert_eq!(
        point(&mut gl, points),
        [Param::Null, Param::Int(-1), Param::Int(-1)]
    );
    assert_eq!(error(&mut gl), INVALID_VALUE);
    assert_eq!(gl.indexed_parameter(0x8894, 0), Param::Null);
    assert_eq!(error(&mut gl), INVALID_ENUM);

    // bindBufferBase: the point and the generic binding, a buffer without
    // data too.
    let b = gl.create_buffer().unwrap();
    let from = recorder.borrow().commands.len();
    gl.bind_buffer_base(UNIFORM_BUFFER, 1, own(&gl, b));
    assert_eq!(error(&mut gl), 0);
    assert_eq!(point(&mut gl, 1), [buffer(b), Param::Int(0), Param::Int(0)]);
    assert_eq!(gl.parameter(BINDING), buffer(b));
    assert_eq!(
        recorder.borrow().commands[from].1,
        format!("BindUniformBuffer {{ index: 1, buffer: Some({b}), range: None }}")
    );
    // bindBuffer changes the generic binding only.
    gl.bind_buffer(UNIFORM_BUFFER, None);
    assert_eq!(gl.parameter(BINDING), Param::Null);
    assert_eq!(point(&mut gl, 1)[0], buffer(b));

    // bindBufferRange: the values are kept as given; a range may end after
    // the buffer.
    gl.bind_buffer_range(UNIFORM_BUFFER, 2, own(&gl, b), alignment, 4096);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(
        point(&mut gl, 2),
        [buffer(b), Param::Int(alignment), Param::Int(4096)]
    );
    assert_eq!(gl.parameter(BINDING), buffer(b));
    let bad: [(i64, i64, u32); 6] = [
        (0, 0, INVALID_VALUE),
        (0, -1, INVALID_VALUE),
        (-1, 16, INVALID_VALUE),
        (
            alignment + 1,
            16,
            if alignment > 1 { INVALID_VALUE } else { 0 },
        ),
        (0, (1 << 32) + 16, INVALID_OPERATION),
        (alignment << 32, 16, INVALID_OPERATION),
    ];
    for (offset, size, code) in bad {
        if code == 0 {
            continue;
        }
        gl.bind_buffer_range(UNIFORM_BUFFER, 2, own(&gl, b), offset, size);
        assert_eq!(error(&mut gl), code, "range {offset} {size}");
        assert_eq!(point(&mut gl, 2)[1], Param::Int(alignment), "state kept");
    }
    // Without a buffer only the numbers that no range has are errors.
    gl.bind_buffer_range(UNIFORM_BUFFER, 2, None, 3, -5);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    assert_eq!(point(&mut gl, 2)[1], Param::Int(alignment), "state kept");
    gl.bind_buffer_range(UNIFORM_BUFFER, 2, None, 3, 0);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(point(&mut gl, 2), none);
    assert_eq!(gl.parameter(BINDING), Param::Null);
    assert_eq!(
        recorder.borrow().commands.last().unwrap().1,
        "BindUniformBuffer { index: 2, buffer: None, range: None }"
    );

    // The numbers come before the target and the index (Chrome 159).
    for (target, index) in [(ARRAY_BUFFER, 0), (0x1234, 0), (UNIFORM_BUFFER, points)] {
        gl.bind_buffer_range(target, index, None, -4, 4);
        assert_eq!(error(&mut gl), INVALID_VALUE, "{target:#x}");
        gl.bind_buffer_range(target, index, None, 1 << 32, 4);
        assert_eq!(error(&mut gl), INVALID_OPERATION, "{target:#x}");
    }

    // The index and the target.
    gl.bind_buffer_base(UNIFORM_BUFFER, points, own(&gl, b));
    assert_eq!(error(&mut gl), INVALID_VALUE);
    gl.bind_buffer_range(UNIFORM_BUFFER, points, own(&gl, b), 0, 16);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    gl.bind_buffer_base(ARRAY_BUFFER, 0, own(&gl, b));
    assert_eq!(error(&mut gl), INVALID_ENUM);
    gl.bind_buffer_range(0x1234, 0, own(&gl, b), 0, 16);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    // The transform feedback target goes to `feedback_bind_buffer`
    // (`transform_feedback.rs`): it is no target of this function.
    gl.bind_buffer_base(TRANSFORM_FEEDBACK_BUFFER, 0, own(&gl, b));
    assert_eq!(error(&mut gl), INVALID_ENUM);
}

#[test]
fn buffer_kinds_and_deleted_buffers() {
    let (mut gl, _) = context();
    // An element array buffer is never a uniform buffer, and a uniform
    // buffer never an element array buffer (WebGL 2 §6.1).
    let e = gl.create_buffer().unwrap();
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, e));
    gl.bind_buffer_base(UNIFORM_BUFFER, 0, own(&gl, e));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.bind_buffer(UNIFORM_BUFFER, own(&gl, e));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    let u = gl.create_buffer().unwrap();
    gl.bind_buffer_base(UNIFORM_BUFFER, 0, own(&gl, u));
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, u));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, u));
    assert_eq!(error(&mut gl), 0);
    // The buffer calls work at the target.
    sized(&mut gl, 32);
    assert_eq!(gl.buffer_parameter(UNIFORM_BUFFER, 0x8764), Param::Int(32));
    assert_eq!(error(&mut gl), 0);

    // Another context's buffer.
    let foreign = Some(ObjectRef {
        context: gl.key() + 1,
        id: u,
    });
    gl.bind_buffer_base(UNIFORM_BUFFER, 3, foreign);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // deleteBuffer clears the generic binding and every point of the
    // buffer; a deleted buffer does not bind.
    gl.bind_buffer_range(UNIFORM_BUFFER, 5, own(&gl, u), 0, 16);
    gl.delete_buffer(own(&gl, u));
    assert_eq!(error(&mut gl), 0);
    let none = [Param::Null, Param::Int(0), Param::Int(0)];
    assert_eq!(point(&mut gl, 0), none);
    assert_eq!(point(&mut gl, 5), none);
    assert_eq!(gl.parameter(BINDING), Param::Null);
    gl.bind_buffer_base(UNIFORM_BUFFER, 0, own(&gl, u));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    sized(&mut gl, 8);
    assert_eq!(error(&mut gl), INVALID_OPERATION, "no buffer at the target");
}

/// Probe case `uniform-block-program-calls`.
#[test]
#[allow(clippy::too_many_lines, reason = "one line per case")]
fn block_queries() {
    let (mut gl, recorder) = context();
    let source = fs(
        "uniform float u;\nuniform B { vec4 c; float f[2]; };\nuniform C { mat2 m; } inst[2];",
        "c * f[1] * u + vec4(inst[0].m[0], inst[1].m[1])",
    );
    let p = program(&mut gl, VS, &source);
    let po = object(&gl, p);
    assert_eq!(gl.program_parameter(po, 0x8B82), Param::Bool(true));
    assert_eq!(gl.program_parameter(po, 0x8A36), Param::Int(3));
    assert_eq!(gl.program_parameter(po, 0x8B86), Param::Int(4));
    let cases = [
        ("B", 0),
        ("C[0]", 1),
        ("C[1]", 2),
        ("C", INVALID_INDEX),
        ("C[2]", INVALID_INDEX),
        ("inst", INVALID_INDEX),
        ("", INVALID_INDEX),
        ("B[0]", INVALID_INDEX),
        ("B ", INVALID_INDEX),
        ("C[01]", INVALID_INDEX),
    ];
    for (name, index) in cases {
        assert_eq!(gl.uniform_block_index(po, name), index, "{name:?}");
        assert_eq!(error(&mut gl), 0, "{name:?}");
    }
    assert_eq!(gl.uniform_block_index(po, &"x".repeat(2000)), INVALID_INDEX);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.uniform_block_index(po, "B$"), 0);
    assert_eq!(error(&mut gl), INVALID_VALUE);

    assert_eq!(gl.active_uniform_block_name(po, 1).as_deref(), Some("C[0]"));
    assert_eq!(gl.active_uniform_block_name(po, 3), None);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    assert_eq!(gl.active_uniform_block_name(po, u32::MAX), None);
    assert_eq!(error(&mut gl), INVALID_VALUE);

    let param = |gl: &mut Context, index, name| gl.active_uniform_block_parameter(po, index, name);
    assert_eq!(param(&mut gl, 0, 0x8A3F), Param::Int(0));
    assert_eq!(param(&mut gl, 0, 0x8A40), Param::Int(48));
    assert_eq!(param(&mut gl, 0, 0x8A42), Param::Int(2));
    assert_eq!(param(&mut gl, 0, 0x8A43), Param::Uint32Array(vec![1, 2]));
    assert_eq!(param(&mut gl, 0, 0x8A44), Param::Bool(false));
    assert_eq!(param(&mut gl, 0, 0x8A46), Param::Bool(true));
    assert_eq!(error(&mut gl), 0);
    assert_eq!(param(&mut gl, 0, 0x8A41), Param::Null);
    assert_eq!(error(&mut gl), INVALID_ENUM, "UNIFORM_BLOCK_NAME_LENGTH");
    assert_eq!(param(&mut gl, 3, 0x1234), Param::Null);
    assert_eq!(error(&mut gl), INVALID_VALUE, "the index before the name");

    // getActiveUniforms: what a uniform has in its block.
    let all = [0, 1, 2, 3];
    let uniforms = |gl: &mut Context, name| gl.active_uniforms(po, &all, name);
    assert_eq!(uniforms(&mut gl, 0x8A3A), Param::Ints(vec![-1, 0, 0, 1]));
    assert_eq!(uniforms(&mut gl, 0x8A3B), Param::Ints(vec![-1, 0, 16, 0]));
    assert_eq!(uniforms(&mut gl, 0x8A3C), Param::Ints(vec![-1, 0, 16, 0]));
    assert_eq!(uniforms(&mut gl, 0x8A3D), Param::Ints(vec![-1, 0, 0, 16]));
    assert_eq!(uniforms(&mut gl, 0x8A3E), Param::Bools(vec![false; 4]));
    assert_eq!(error(&mut gl), 0);
    // A uniform of a block has no location.
    assert!(gl.uniform_location(po, "c").is_none());
    assert!(gl.uniform_location(po, "C.m").is_none());
    assert!(gl.uniform_location(po, "u").is_some());
    assert_eq!(error(&mut gl), 0);

    // uniformBlockBinding, with the emitted name of the block in the record.
    let points = match gl.parameter(0x8A2F) {
        Param::Int(v) => u32::try_from(v).unwrap(),
        other => panic!("{other:?}"),
    };
    gl.uniform_block_binding(po, 2, points - 1);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(
        recorder.borrow().commands.last().unwrap().1,
        format!(
            "UniformBlockBinding {{ program: {p}, block: \"_bC[1]\", binding: {} }}",
            points - 1
        )
    );
    assert_eq!(param(&mut gl, 2, 0x8A3F), Param::Int(i64::from(points - 1)));
    gl.uniform_block_binding(po, 2, points);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    assert_eq!(param(&mut gl, 2, 0x8A3F), Param::Int(i64::from(points - 1)));
    gl.uniform_block_binding(po, 3, 0);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    // A link sets every binding to 0 again.
    gl.link_program(po);
    assert_eq!(param(&mut gl, 2, 0x8A3F), Param::Int(0));
}

#[test]
fn block_queries_of_programs_without_a_link() {
    let (mut gl, _) = context();
    let q = gl.create_program().unwrap();
    let qo = object(&gl, q);
    assert_eq!(gl.uniform_block_index(qo, "B"), INVALID_INDEX);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.program_parameter(qo, 0x8A36), Param::Int(0));
    assert_eq!(gl.active_uniform_block_name(qo, 0), None);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    assert_eq!(
        gl.active_uniform_block_parameter(qo, 0, 0x8A40),
        Param::Null
    );
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.uniform_block_binding(qo, 0, 0);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // A failed link has no blocks.
    let bad = program(&mut gl, VS, &fs("uniform B { vec4 c; };", "c + 1"));
    let bo = object(&gl, bad);
    assert_eq!(gl.program_parameter(bo, 0x8B82), Param::Bool(false));
    assert_eq!(gl.program_parameter(bo, 0x8A36), Param::Int(0));
    assert_eq!(gl.uniform_block_index(bo, "B"), INVALID_INDEX);
    assert_eq!(error(&mut gl), 0);
    // A deleted program.
    gl.delete_program(Some(qo));
    assert_eq!(gl.uniform_block_index(qo, "B"), 0);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    gl.uniform_block_binding(qo, 0, 0);
    assert_eq!(error(&mut gl), INVALID_VALUE);
}

/// Probe case `uniform-block-draws`: a draw needs a buffer with the bytes
/// of each active block at the block's binding point.
#[test]
fn draws_need_the_bytes_of_every_block() {
    let (mut gl, recorder) = context();
    let p = program(&mut gl, VS, &fs("uniform B { vec4 c; };", "c"));
    gl.use_program(own(&gl, p));
    let draw = |gl: &mut Context| {
        gl.draw_arrays(TRIANGLES, 0, 3);
        error(gl)
    };
    assert_eq!(draw(&mut gl), INVALID_OPERATION, "no buffer");
    gl.draw_arrays(TRIANGLES, 0, 0);
    assert_eq!(error(&mut gl), INVALID_OPERATION, "no vertices");
    let b = gl.create_buffer().unwrap();
    gl.bind_buffer_base(UNIFORM_BUFFER, 0, own(&gl, b));
    assert_eq!(draw(&mut gl), INVALID_OPERATION, "a buffer without data");
    for (bytes, code) in [(8, INVALID_OPERATION), (15, INVALID_OPERATION), (16, 0)] {
        sized(&mut gl, bytes);
        assert_eq!(draw(&mut gl), code, "{bytes} bytes");
    }
    // A bufferData after the bind counts.
    sized(&mut gl, 8);
    assert_eq!(draw(&mut gl), INVALID_OPERATION, "shrunk");
    sized(&mut gl, 64);
    assert_eq!(draw(&mut gl), 0);
    // A range gives its bytes inside the buffer. The alignment of the
    // recorder's limits divides 256.
    let ranges = [
        (0, 8, INVALID_OPERATION),
        (0, 16, 0),
        (0, 4096, 0),
        (256, 16, INVALID_OPERATION),
    ];
    for (offset, size, code) in ranges {
        gl.bind_buffer_range(UNIFORM_BUFFER, 0, own(&gl, b), offset, size);
        assert_eq!(error(&mut gl), 0);
        assert_eq!(draw(&mut gl), code, "range {offset} {size}");
    }
    sized(&mut gl, 272);
    assert_eq!(draw(&mut gl), 0, "the range lies inside the buffer now");
    sized(&mut gl, 271);
    assert_eq!(draw(&mut gl), INVALID_OPERATION, "one byte short");
    // Only the indexed binding counts, at the block's binding point.
    gl.bind_buffer_base(UNIFORM_BUFFER, 0, None);
    gl.bind_buffer(UNIFORM_BUFFER, own(&gl, b));
    assert_eq!(draw(&mut gl), INVALID_OPERATION, "the generic binding");
    gl.bind_buffer_base(UNIFORM_BUFFER, 3, own(&gl, b));
    assert_eq!(draw(&mut gl), INVALID_OPERATION, "another binding point");
    gl.uniform_block_binding(object(&gl, p), 0, 3);
    assert_eq!(draw(&mut gl), 0);
    let from = recorder.borrow().commands.len();
    gl.delete_buffer(own(&gl, b));
    assert_eq!(draw(&mut gl), INVALID_OPERATION, "the buffer is deleted");
    assert!(
        recorder.borrow().commands[from..]
            .iter()
            .all(|(_, text)| !text.starts_with("Draw")),
        "a refused draw is not recorded"
    );
}

#[test]
fn unused_blocks_and_arrays_of_blocks_need_buffers() {
    let (mut gl, _) = context();
    let b = gl.create_buffer().unwrap();
    gl.bind_buffer_base(UNIFORM_BUFFER, 1, own(&gl, b));
    sized(&mut gl, 16);
    let unused = program(
        &mut gl,
        VS,
        &fs("uniform B { vec4 c; };\nuniform Unused { vec4 d; };", "c"),
    );
    let uo = object(&gl, unused);
    gl.use_program(Some(uo));
    assert_eq!(gl.program_parameter(uo, 0x8A36), Param::Int(2));
    let (first, second) = (
        gl.uniform_block_index(uo, "B"),
        gl.uniform_block_index(uo, "Unused"),
    );
    gl.uniform_block_binding(uo, first, 1);
    gl.uniform_block_binding(uo, second, 9);
    gl.draw_arrays(TRIANGLES, 0, 3);
    assert_eq!(error(&mut gl), INVALID_OPERATION, "the unused block");
    gl.uniform_block_binding(uo, second, 1);
    gl.draw_arrays(TRIANGLES, 0, 3);
    assert_eq!(error(&mut gl), 0);

    let array = program(
        &mut gl,
        VS,
        &fs("uniform B { vec4 c; } b[3];", "b[0].c + b[2].c"),
    );
    let ao = object(&gl, array);
    gl.use_program(Some(ao));
    for (block, binding) in [(0, 1), (1, 20), (2, 1)] {
        gl.uniform_block_binding(ao, block, binding);
    }
    gl.draw_arrays(TRIANGLES, 0, 3);
    assert_eq!(error(&mut gl), INVALID_OPERATION, "element 1 has no buffer");
    gl.uniform_block_binding(ao, 1, 1);
    gl.draw_arrays(TRIANGLES, 0, 3);
    assert_eq!(error(&mut gl), 0);

    // The size of a block with padding inside and none at its end (Chrome:
    // the end of the last member, not a multiple of 16).
    let big = program(
        &mut gl,
        VS,
        &fs(
            "uniform B { float f; vec3 v; mat3 m; float arr[3]; float last; };",
            "vec4(f, v.y, m[2].z, arr[2] + last)",
        ),
    );
    gl.use_program(own(&gl, big));
    let size = data_size(&mut gl, big);
    assert_eq!(size, 132);
    gl.bind_buffer_base(UNIFORM_BUFFER, 0, own(&gl, b));
    sized(&mut gl, size - 1);
    gl.draw_arrays(TRIANGLES, 0, 3);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    sized(&mut gl, size);
    gl.draw_arrays(TRIANGLES, 0, 3);
    assert_eq!(error(&mut gl), 0);
    // A program without blocks needs no buffer.
    let plain = program(&mut gl, VS, &fs("uniform vec4 c;", "c"));
    gl.use_program(own(&gl, plain));
    gl.bind_buffer_base(UNIFORM_BUFFER, 0, None);
    gl.draw_arrays(TRIANGLES, 0, 3);
    assert_eq!(error(&mut gl), 0);
}
