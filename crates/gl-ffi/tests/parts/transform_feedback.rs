//! Driver tests of transform feedback (ADR 0181 section 4): a capture
//! writes the outputs of the vertex shader into its buffers and never
//! past the room that the layer computed, and the layer refuses what
//! OpenGL ES refuses and desktop OpenGL does not.

use swb_gl_ffi::{
    BufferData, Bytes, BytesMut, Error, GL_ARRAY_BUFFER, GL_ELEMENT_ARRAY_BUFFER, GL_FLOAT,
    GL_FRAGMENT_SHADER, GL_LINES, GL_NO_ERROR, GL_POINTS, GL_STATIC_DRAW,
    GL_TRANSFORM_FEEDBACK_BUFFER, GL_TRIANGLES, GL_UNIFORM_BUFFER, GL_UNSIGNED_INT,
    GL_VERTEX_SHADER, GlContext, Program,
};

use super::{FRAGMENT, VERTEX, context, floats, positions, program, target};

/// `TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN`.
const WRITTEN: u32 = 0x8C88;

const CAPTURE_VERTEX: &str = "#version 300 es
layout(location = 0) in vec2 a_position;
out vec2 v_twice;
out float v_sum;
flat out int v_id;
void main() {
    v_twice = a_position * 2.0;
    v_sum = a_position.x + a_position.y;
    v_id = gl_VertexID + 1000000;
    gl_Position = vec4(a_position, 0.0, 1.0);
}
";

/// Four vertices for attribute 0.
const POSITIONS: [f32; 8] = [0.5, 0.25, -1.0, 2.0, 3.0, 4.0, 8.0, 16.0];

/// The bytes that a capture of `v_twice` and `v_sum` writes for the
/// vertices `indices`.
fn twice_and_sum(indices: &[usize]) -> Vec<u8> {
    let values: Vec<f32> = indices
        .iter()
        .flat_map(|&i| {
            let (x, y) = (POSITIONS[2 * i], POSITIONS[2 * i + 1]);
            [2.0 * x, 2.0 * y, x + y]
        })
        .collect();
    floats(&values)
}

/// A vertex shader that reads a uniform block: one captured float for
/// each vertex.
const BLOCK_VERTEX: &str = "#version 300 es
layout(location = 0) in vec2 a_position;
layout(std140) uniform B { vec4 k; };
out float v_out;
void main() {
    v_out = a_position.x * 2.0 + k.x;
    gl_Position = vec4(a_position, 0.0, 1.0);
}
";

/// A program of [`CAPTURE_VERTEX`] that captures `names`.
fn capture_program(gl: &GlContext, names: &[&str], separate: bool) -> Program {
    capture_program_of(gl, CAPTURE_VERTEX, names, separate)
}

/// A program of the vertex shader `vertex` that captures `names`.
fn capture_program_of(gl: &GlContext, vertex: &str, names: &[&str], separate: bool) -> Program {
    let program = gl.create_program().expect("program");
    for (kind, source) in [(GL_VERTEX_SHADER, vertex), (GL_FRAGMENT_SHADER, FRAGMENT)] {
        let shader = gl.create_shader(kind).expect("shader");
        gl.shader_source(&shader, source.as_bytes())
            .expect("source");
        gl.compile_shader(&shader).expect("compile");
        gl.attach_shader(&program, &shader).expect("attach");
        gl.delete_shader(shader).expect("delete");
    }
    gl.transform_feedback_varyings(&program, names, separate)
        .expect("varyings");
    gl.link_program(&program).expect("link");
    assert!(
        gl.link_status(&program).expect("status"),
        "{}",
        gl.program_info_log(&program).unwrap_or_default()
    );
    program
}

/// A new buffer of `len` bytes of 7, bound to the generic binding point.
fn store(gl: &mut GlContext, len: usize) -> swb_gl_ffi::Buffer {
    let buffer = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_TRANSFORM_FEEDBACK_BUFFER, Some(&buffer))
        .expect("bind");
    gl.buffer_data(
        GL_TRANSFORM_FEEDBACK_BUFFER,
        BufferData::Bytes(Bytes::Slice(&vec![7u8; len])),
        GL_STATIC_DRAW,
    )
    .expect("data");
    buffer
}

/// The bytes of `buffer`.
fn contents(gl: &mut GlContext, buffer: &swb_gl_ffi::Buffer, len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    assert!(
        gl.read_buffer_range(buffer, 0, BytesMut::Slice(&mut out))
            .expect("read")
    );
    out
}

/// The result of the query after the driver finished.
fn result(gl: &mut GlContext, query: &swb_gl_ffi::Query) -> u32 {
    let fence = gl.fence().expect("fence");
    gl.client_wait(&fence, true, 10_000_000_000).expect("wait");
    gl.delete_fence(fence).expect("delete");
    assert!(gl.query_result_available(query).expect("available"));
    gl.query_result(query).expect("result")
}

fn refused(result: &Result<(), Error>) -> bool {
    matches!(result, Err(Error::Refused(_)))
}

/// A context with a target, the capture program of `v_twice` and `v_sum`
/// (12 bytes for each vertex) in use, and [`POSITIONS`] at attribute 0.
fn scene() -> (GlContext, Program, Vec<Box<dyn std::any::Any>>) {
    let mut gl = context();
    let (framebuffer, color) = target(&gl, 4, 0);
    let program = capture_program(&gl, &["v_twice", "v_sum"], false);
    gl.use_program(Some(&program)).expect("use");
    let vertices = positions(&mut gl, 0, &POSITIONS);
    let keep: Vec<Box<dyn std::any::Any>> =
        vec![Box::new(framebuffer), Box::new(color), Box::new(vertices)];
    (gl, program, keep)
}

#[test]
fn a_capture_writes_the_outputs_and_stays_inside_its_range() {
    let (mut gl, _program, _keep) = scene();
    let out = store(&mut gl, 64);
    // A range of 40 bytes from byte 8: three vertices of 12 bytes.
    gl.bind_feedback_buffer(0, Some(&out), Some([8, 40]))
        .expect("range");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    gl.draw_arrays(GL_POINTS, 0, 2).expect("two vertices");
    gl.draw_arrays(GL_POINTS, 2, 0).expect("no vertex");
    assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 2)), "48 bytes of 40");
    gl.draw_arrays(GL_POINTS, 3, 1).expect("the third vertex");
    assert!(
        refused(&gl.draw_arrays(GL_POINTS, 0, 1)),
        "the range is full"
    );
    assert!(refused(&gl.draw_arrays_instanced(GL_POINTS, 0, 1, Some(1))));
    gl.draw_arrays_instanced(GL_POINTS, 0, 1, Some(0))
        .expect("no instance");
    gl.end_transform_feedback().expect("end");
    let bytes = contents(&mut gl, &out, 64);
    assert_eq!(bytes[..8], [7; 8]);
    assert_eq!(bytes[8..44], twice_and_sum(&[0, 1, 3]));
    assert_eq!(bytes[44..], [7; 20], "nothing after the third vertex");

    // A range that ends after the buffer: only the 8 bytes that exist,
    // which is less than one vertex.
    gl.bind_feedback_buffer(0, Some(&out), Some([56, 1024]))
        .expect("range");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 1)));
    gl.end_transform_feedback().expect("end");
    // A range that begins after the buffer.
    gl.bind_feedback_buffer(0, Some(&out), Some([1 << 40, 16]))
        .expect("range");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 1)));
    gl.end_transform_feedback().expect("end");
    assert_eq!(contents(&mut gl, &out, 64)[44..], [7; 20]);

    // The whole buffer: five vertices of 12 bytes in 64, with instances.
    gl.bind_feedback_buffer(0, Some(&out), None).expect("base");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    assert!(refused(&gl.draw_arrays_instanced(GL_POINTS, 0, 2, Some(3))));
    gl.draw_arrays_instanced(GL_POINTS, 1, 2, Some(2))
        .expect("four vertices");
    gl.draw_arrays(GL_POINTS, 0, 1).expect("the fifth");
    assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 1)), "the sixth");
    gl.end_transform_feedback().expect("end");
    let bytes = contents(&mut gl, &out, 64);
    assert_eq!(bytes[..60], twice_and_sum(&[1, 2, 1, 2, 0]));
    assert_eq!(bytes[60..], [7; 4]);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn whole_primitives_are_captured_and_a_pause_writes_nothing() {
    let (mut gl, _program, _keep) = scene();
    let out = store(&mut gl, 96);
    gl.bind_feedback_buffer(0, Some(&out), None).expect("base");
    let query = gl.create_query().expect("query");
    gl.begin_query(WRITTEN, &query).expect("begin");
    gl.begin_transform_feedback(GL_LINES).expect("begin");
    // Three vertices are one line.
    gl.draw_arrays(GL_LINES, 0, 3).expect("one line");
    gl.pause_transform_feedback().expect("pause");
    // Paused: any mode, and nothing is captured.
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("a triangle");
    gl.draw_arrays(GL_LINES, 0, 4).expect("two lines");
    gl.resume_transform_feedback().expect("resume");
    gl.draw_arrays(GL_LINES, 2, 2).expect("one line");
    gl.end_transform_feedback().expect("end");
    gl.end_query(WRITTEN).expect("end");
    assert_eq!(result(&mut gl, &query), 2, "two lines");
    let bytes = contents(&mut gl, &out, 96);
    assert_eq!(bytes[..48], twice_and_sum(&[0, 1, 2, 3]));
    assert_eq!(bytes[48..], [7; 48]);
    gl.delete_query(query).expect("delete");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn what_a_capture_forbids() {
    let (mut gl, capturing, _keep) = scene();
    let plain = program(&gl, VERTEX, FRAGMENT);
    let out = store(&mut gl, 96);
    let other = gl.create_transform_feedback().expect("object");
    let bound = gl.create_transform_feedback().expect("object");
    gl.bind_transform_feedback(Some(&bound)).expect("bind");
    // No capture yet.
    assert!(refused(&gl.end_transform_feedback()));
    assert!(refused(&gl.pause_transform_feedback()));
    assert!(refused(&gl.resume_transform_feedback()));
    assert!(
        refused(&gl.begin_transform_feedback(GL_POINTS)),
        "no buffer"
    );
    gl.bind_feedback_buffer(0, Some(&out), None).expect("base");
    for bad in [[2, 16], [0, 6], [0, 0]] {
        assert!(refused(&gl.bind_feedback_buffer(0, Some(&out), Some(bad))));
    }
    assert!(refused(&gl.bind_feedback_buffer(4, Some(&out), None)));
    assert!(refused(&gl.begin_transform_feedback(5)), "TRIANGLE_STRIP");
    gl.use_program(Some(&plain)).expect("use");
    assert!(
        refused(&gl.begin_transform_feedback(GL_POINTS)),
        "a program that captures nothing"
    );
    // Without a program the capture runs in the layer only.
    gl.use_program(None).expect("use");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    assert!(refused(&gl.use_program(Some(&capturing))));
    assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 1)));
    gl.pause_transform_feedback().expect("pause");
    gl.use_program(Some(&capturing)).expect("use");
    assert!(refused(&gl.resume_transform_feedback()), "another program");
    gl.end_transform_feedback().expect("end");
    assert_eq!(contents(&mut gl, &out, 96), [7; 96]);

    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    assert!(refused(&gl.begin_transform_feedback(GL_POINTS)));
    assert!(refused(&gl.use_program(Some(&plain))));
    assert!(refused(&gl.use_program(None)));
    assert!(refused(&gl.bind_transform_feedback(Some(&other))));
    assert!(refused(&gl.bind_transform_feedback(None)));
    assert!(refused(&gl.bind_feedback_buffer(0, None, None)));
    assert!(refused(&gl.bind_feedback_buffer(1, Some(&out), None)));
    assert!(refused(&gl.link_program(&capturing)));
    assert!(refused(&gl.resume_transform_feedback()), "not paused");
    assert!(refused(&gl.draw_arrays(GL_TRIANGLES, 0, 3)), "another mode");
    // New storage for the buffer of the capture, through another target.
    gl.bind_buffer(GL_ARRAY_BUFFER, Some(&out)).expect("bind");
    let data = BufferData::Size(8);
    assert!(refused(&gl.buffer_data(
        GL_ARRAY_BUFFER,
        data,
        GL_STATIC_DRAW
    )));
    assert!(refused(&gl.buffer_data(
        GL_TRANSFORM_FEEDBACK_BUFFER,
        data,
        GL_STATIC_DRAW
    )));
    // A draw with indices.
    let indices = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, Some(&indices))
        .expect("bind");
    let zero = [0u8; 4];
    gl.buffer_data(
        GL_ELEMENT_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&zero)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    assert!(refused(&gl.draw_elements(GL_POINTS, 1, GL_UNSIGNED_INT, 0)));

    gl.pause_transform_feedback().expect("pause");
    assert!(refused(&gl.pause_transform_feedback()));
    assert!(refused(&gl.link_program(&capturing)), "also while paused");
    assert!(refused(&gl.bind_feedback_buffer(0, None, None)));
    gl.draw_elements(GL_POINTS, 1, GL_UNSIGNED_INT, 0)
        .expect("indices while paused");
    gl.use_program(Some(&plain)).expect("use while paused");
    assert!(refused(&gl.resume_transform_feedback()), "another program");
    // Another object may be bound while this one is paused; its capture
    // keeps the buffer and the program.
    gl.bind_transform_feedback(Some(&other)).expect("bind");
    assert!(refused(&gl.buffer_data(
        GL_ARRAY_BUFFER,
        data,
        GL_STATIC_DRAW
    )));
    assert!(refused(&gl.link_program(&capturing)));
    gl.bind_transform_feedback(Some(&bound)).expect("bind");
    gl.use_program(Some(&capturing)).expect("use");
    gl.resume_transform_feedback().expect("resume");
    gl.draw_arrays(GL_POINTS, 0, 1).expect("draw");
    gl.end_transform_feedback().expect("end");
    assert!(refused(&gl.end_transform_feedback()));
    assert_eq!(contents(&mut gl, &out, 96)[..12], twice_and_sum(&[0]));
    // After the end everything is allowed again.
    gl.link_program(&capturing).expect("link");
    gl.buffer_data(GL_ARRAY_BUFFER, data, GL_STATIC_DRAW)
        .expect("data");
    gl.delete_transform_feedback(bound).expect("delete");
    gl.delete_transform_feedback(other).expect("delete");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn each_output_has_its_buffer_in_the_separate_mode() {
    let mut gl = context();
    let _target = target(&gl, 4, 0);
    let program = capture_program(&gl, &["v_sum", "v_id"], true);
    gl.use_program(Some(&program)).expect("use");
    let sums = store(&mut gl, 16);
    let ids = store(&mut gl, 16);
    let _vertices = positions(&mut gl, 0, &POSITIONS);
    assert!(
        refused(&gl.begin_transform_feedback(GL_POINTS)),
        "no buffer"
    );
    gl.bind_feedback_buffer(0, Some(&sums), None).expect("base");
    assert!(
        refused(&gl.begin_transform_feedback(GL_POINTS)),
        "one buffer"
    );
    gl.bind_feedback_buffer(1, Some(&sums), None).expect("base");
    assert!(
        refused(&gl.begin_transform_feedback(GL_POINTS)),
        "one buffer at two points"
    );
    gl.bind_feedback_buffer(1, Some(&ids), Some([4, 12]))
        .expect("range");
    // A point that the program does not write may have any buffer.
    gl.bind_feedback_buffer(3, Some(&sums), None).expect("base");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    assert!(
        refused(&gl.draw_arrays(GL_POINTS, 0, 4)),
        "12 bytes for ids"
    );
    gl.draw_arrays(GL_POINTS, 1, 3).expect("three vertices");
    assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 1)));
    gl.end_transform_feedback().expect("end");
    let mut expected = floats(&[1.0, 7.0, 24.0]);
    expected.extend([7; 4]);
    assert_eq!(contents(&mut gl, &sums, 16), expected);
    let mut expected = vec![7u8; 4];
    for id in [1_000_001i32, 1_000_002, 1_000_003] {
        expected.extend(id.to_le_bytes());
    }
    assert_eq!(contents(&mut gl, &ids, 16), expected);

    // A draw does not read a buffer that it writes.
    gl.bind_buffer(GL_ARRAY_BUFFER, Some(&sums)).expect("bind");
    gl.vertex_attrib_pointer(0, 2, GL_FLOAT, false, 0, 0)
        .expect("pointer");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 1)));
    gl.end_transform_feedback().expect("end");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn deletes_during_a_capture() {
    let (mut gl, program, _keep) = scene();
    let out = store(&mut gl, 96);
    gl.bind_feedback_buffer(0, Some(&out), None).expect("base");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    // The program lives until the capture ends.
    gl.delete_program(program).expect("delete");
    gl.draw_arrays(GL_POINTS, 0, 2).expect("draw");
    gl.end_transform_feedback().expect("end");
    assert_eq!(contents(&mut gl, &out, 96)[..24], twice_and_sum(&[0, 1]));

    // A deleted buffer: the capture stays but writes nothing more.
    let program = capture_program(&gl, &["v_twice", "v_sum"], false);
    gl.use_program(Some(&program)).expect("use");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    gl.draw_arrays(GL_POINTS, 0, 1).expect("draw");
    gl.delete_buffer(out).expect("delete");
    assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 1)));
    gl.draw_arrays(GL_POINTS, 0, 0).expect("no vertex");
    gl.pause_transform_feedback().expect("pause");
    gl.resume_transform_feedback().expect("resume");
    gl.end_transform_feedback().expect("end");
    assert!(
        refused(&gl.begin_transform_feedback(GL_POINTS)),
        "the binding point has no buffer"
    );

    // The same for the paused capture of an object that is not bound.
    let out = store(&mut gl, 96);
    let object = gl.create_transform_feedback().expect("object");
    gl.bind_transform_feedback(Some(&object)).expect("bind");
    gl.bind_feedback_buffer(0, Some(&out), None).expect("base");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    gl.pause_transform_feedback().expect("pause");
    gl.bind_transform_feedback(None).expect("bind");
    gl.delete_buffer(out).expect("delete");
    gl.bind_transform_feedback(Some(&object)).expect("bind");
    gl.resume_transform_feedback().expect("resume");
    assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 1)));
    assert!(
        refused(&gl.delete_transform_feedback(object)),
        "an object that captures"
    );
    gl.end_transform_feedback().expect("end");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// A paused capture ends while another program, or none, is in use: the
/// driver ends it too, so the next capture writes from the start of its
/// range. In the second round the delete of its buffer ends it in the driver.
#[test]
fn a_paused_capture_ends_beside_another_program() {
    let (mut gl, program, _keep) = scene();
    let other = capture_program(&gl, &["v_twice"], false);
    for in_use in [Some(&other), None] {
        for delete_buffer in [false, true] {
            let out = store(&mut gl, 96);
            gl.use_program(Some(&program)).expect("use");
            gl.bind_feedback_buffer(0, Some(&out), None).expect("base");
            gl.begin_transform_feedback(GL_POINTS).expect("begin");
            gl.draw_arrays(GL_POINTS, 0, 1).expect("draw");
            gl.pause_transform_feedback().expect("pause");
            gl.use_program(in_use).expect("use another");
            if delete_buffer {
                gl.delete_buffer(out).expect("delete");
            }
            gl.end_transform_feedback().expect("end");
            let next = store(&mut gl, 96);
            gl.use_program(Some(&program)).expect("use");
            gl.bind_feedback_buffer(0, Some(&next), None).expect("base");
            gl.begin_transform_feedback(GL_POINTS).expect("begin");
            gl.draw_arrays(GL_POINTS, 0, 2).expect("draw");
            gl.end_transform_feedback().expect("end");
            let got = contents(&mut gl, &next, 96);
            assert_eq!(got[..24], twice_and_sum(&[0, 1]));
            assert_eq!(got[24..], [7; 72]);
        }
    }
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// Programs that are deleted while they are in use, or in a paused capture,
/// live until neither is true.
#[test]
fn deleted_programs_beside_a_paused_capture() {
    let (mut gl, program, _keep) = scene();
    let out = store(&mut gl, 96);
    gl.bind_feedback_buffer(0, Some(&out), None).expect("base");
    // Made before the capture: Mesa takes no outputs of a program while the
    // bound object captures, also when it is paused.
    let other = capture_program(&gl, &["v_twice"], false);
    // Deleted before the capture that uses it begins.
    gl.delete_program(program).expect("delete");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    gl.draw_arrays(GL_POINTS, 0, 1).expect("draw");
    gl.pause_transform_feedback().expect("pause");
    // Another program, deleted while it is in use at the end.
    gl.use_program(Some(&other)).expect("use");
    gl.delete_program(other).expect("delete");
    gl.end_transform_feedback().expect("end");
    assert_eq!(contents(&mut gl, &out, 96)[..12], twice_and_sum(&[0]));
    // It is still in use: it captures 8 bytes for each vertex.
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    gl.draw_arrays(GL_POINTS, 0, 1).expect("draw");
    gl.end_transform_feedback().expect("end");
    gl.use_program(None).expect("none");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// The paused capture of an object that is not bound ends when the object is
/// bound again after the delete of its buffer, beside another program.
#[test]
fn a_doomed_capture_ends_beside_no_program() {
    let (mut gl, program, _keep) = scene();
    let out = store(&mut gl, 96);
    let object = gl.create_transform_feedback().expect("object");
    gl.bind_transform_feedback(Some(&object)).expect("bind");
    gl.bind_feedback_buffer(0, Some(&out), None).expect("base");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    gl.pause_transform_feedback().expect("pause");
    gl.bind_transform_feedback(None).expect("bind");
    gl.use_program(None).expect("none");
    gl.delete_buffer(out).expect("delete");
    gl.bind_transform_feedback(Some(&object)).expect("bind");
    gl.end_transform_feedback().expect("end");
    let out = store(&mut gl, 96);
    gl.use_program(Some(&program)).expect("use");
    gl.bind_feedback_buffer(0, Some(&out), None).expect("base");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    gl.draw_arrays(GL_POINTS, 0, 2).expect("draw");
    gl.end_transform_feedback().expect("end");
    assert_eq!(contents(&mut gl, &out, 96)[..24], twice_and_sum(&[0, 1]));
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// Captured data in an element array buffer reaches the bounds of draws:
/// the largest index of the buffer is computed again.
#[cfg(target_os = "macos")]
#[test]
fn captured_indices_reach_the_bounds_of_draws() {
    let mut gl = context();
    let _target = target(&gl, 4, 0);
    let program = capture_program(&gl, &["v_id"], false);
    gl.use_program(Some(&program)).expect("use");
    let _vertices = positions(&mut gl, 0, &POSITIONS);
    let indices = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, Some(&indices))
        .expect("bind");
    let bytes: Vec<u8> = [0u32, 1, 2].iter().flat_map(|v| v.to_le_bytes()).collect();
    gl.buffer_data(
        GL_ELEMENT_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&bytes)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    gl.draw_elements(GL_TRIANGLES, 3, GL_UNSIGNED_INT, 0)
        .expect("indices inside the vertices");
    gl.bind_feedback_buffer(0, Some(&indices), None)
        .expect("base");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    gl.draw_arrays(GL_POINTS, 0, 3).expect("capture");
    gl.end_transform_feedback().expect("end");
    assert!(
        matches!(
            gl.draw_elements(GL_TRIANGLES, 3, GL_UNSIGNED_INT, 0),
            Err(Error::OutOfRange)
        ),
        "the indices are 1000000 and more now"
    );
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// A block with `k.x` = `k` as the new storage of the buffer bound to
/// `UNIFORM_BUFFER`.
fn store_block(gl: &GlContext, k: f32) {
    gl.buffer_data(
        GL_UNIFORM_BUFFER,
        BufferData::Bytes(Bytes::Slice(&floats(&[k, 0.0, 0.0, 0.0]))),
        GL_STATIC_DRAW,
    )
    .expect("data");
}

/// Transform feedback meets the uniform buffers (ADR 0180): a capture
/// whose program reads a uniform block. The room of a capture is the size
/// that the caller gave the buffer, not the padded storage of macOS
/// (`mac/uniform_blocks.rs`); a draw that the check of the blocks refuses
/// captures and counts nothing; and on macOS, where the layer keeps the
/// uniform bindings, a draw does not capture into a buffer that is at a
/// uniform binding point.
#[test]
fn a_capture_reads_a_uniform_block() {
    let mut gl = context();
    let (_framebuffer, _color) = target(&gl, 4, 0);
    let program = capture_program_of(&gl, BLOCK_VERTEX, &["v_out"], false);
    gl.use_program(Some(&program)).expect("use");
    let _vertices = positions(&mut gl, 0, &POSITIONS);
    let block = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_UNIFORM_BUFFER, Some(&block))
        .expect("bind");
    store_block(&gl, 10.0);
    gl.bind_uniform_buffer(0, Some(&block), None).expect("base");
    // 20 bytes: five vertices of 4 bytes (the storage on macOS: 32).
    let out = store(&mut gl, 20);
    gl.bind_feedback_buffer(0, Some(&out), None).expect("base");
    gl.begin_transform_feedback(GL_POINTS).expect("begin");
    gl.draw_arrays(GL_POINTS, 0, 4).expect("four vertices");
    assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 2)), "24 bytes of 20");
    // New contents of the block during the capture.
    store_block(&gl, 100.0);
    gl.draw_arrays(GL_POINTS, 0, 1).expect("the fifth");
    assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 1)), "the sixth");
    gl.end_transform_feedback().expect("end");
    assert_eq!(
        contents(&mut gl, &out, 20),
        floats(&[11.0, 8.0, 16.0, 26.0, 101.0])
    );

    #[cfg(target_os = "macos")]
    {
        // The block has no buffer: the draw does not run, and the
        // capture counts nothing.
        gl.bind_uniform_buffer(0, None, None).expect("unbind");
        gl.begin_transform_feedback(GL_POINTS).expect("begin");
        assert!(matches!(
            gl.draw_arrays(GL_POINTS, 0, 5),
            Err(Error::OutOfRange)
        ));
        gl.bind_uniform_buffer(0, Some(&block), None).expect("base");
        gl.draw_arrays(GL_POINTS, 2, 2).expect("two vertices");
        // The buffer of the capture at a uniform binding point: a block
        // could read what the draw writes.
        gl.bind_uniform_buffer(1, Some(&out), None).expect("base");
        assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 1)));
        gl.bind_uniform_buffer(1, None, None).expect("unbind");
        gl.draw_arrays(GL_POINTS, 0, 3).expect("three more");
        assert!(refused(&gl.draw_arrays(GL_POINTS, 0, 1)), "the sixth");
        gl.end_transform_feedback().expect("end");
        assert_eq!(
            contents(&mut gl, &out, 20),
            floats(&[106.0, 116.0, 101.0, 98.0, 106.0])
        );
    }
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}
