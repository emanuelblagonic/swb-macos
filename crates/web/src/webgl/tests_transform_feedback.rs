//! Transform feedback against a [`Recorder`](super::sink::Recorder) (ADR
//! 0181 section 4): the objects, the binding points, the outputs of a
//! link, the captures and their draws, and the records that they send.
//! The error codes and their order are compared with Chrome's in
//! `tests/webgl_chrome_mac.rs` (probe cases `tf`, `tf-2` and `tf-3`).

#![allow(clippy::unwrap_used, reason = "tests")]

use std::cell::RefCell;

use super::buffers::{ReadInto, SubData};
use super::context::{BufferInput, Context, ObjectKind, Param};
use super::draws::Elements;
use super::sink::Recorder;
use super::tests::{context, error, own};
use super::tests_objects::FS;

const TRANSFORM_FEEDBACK: u32 = 0x8E22;
const TFB: u32 = 0x8C8E;
const BUFFER_BINDING: u32 = 0x8C8F;
const BUFFER_START: u32 = 0x8C84;
const BUFFER_SIZE: u32 = 0x8C85;
const BINDING: u32 = 0x8E25;
const ACTIVE: u32 = 0x8E24;
const PAUSED: u32 = 0x8E23;
const VARYINGS: u32 = 0x8C83;
const BUFFER_MODE: u32 = 0x8C7F;
const INTERLEAVED: u32 = 0x8C8C;
const SEPARATE: u32 = 0x8C8D;
const ARRAY_BUFFER: u32 = 0x8892;
const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
const COPY_READ_BUFFER: u32 = 0x8F36;
const COPY_WRITE_BUFFER: u32 = 0x8F37;
const PIXEL_PACK_BUFFER: u32 = 0x88EB;
const STATIC_DRAW: u32 = 0x88E4;
const VERTEX_SHADER: u32 = 0x8B31;
const FRAGMENT_SHADER: u32 = 0x8B30;
const LINK_STATUS: u32 = 0x8B82;
const POINTS: u32 = 0;
const LINES: u32 = 1;
const TRIANGLES: u32 = 4;
const FLOAT: u32 = 0x1406;
const UNSIGNED_SHORT: u32 = 0x1403;
const INVALID_ENUM: u32 = 0x0500;
const INVALID_VALUE: u32 = 0x0501;
const INVALID_OPERATION: u32 = 0x0502;

const VS: &str = "#version 300 es
in float a;
out float v;
out vec2 w;
flat out int n;
out mat3 m;
out float list[2];
void main() {
    v = a; w = vec2(a); n = int(a); m = mat3(1.0); list[0] = a; list[1] = a;
    gl_Position = vec4(a);
}
";

/// A program of [`VS`] that captures `names`; linked.
fn program(gl: &mut Context, names: &[&str], mode: u32) -> u32 {
    let p = gl.create_program().unwrap();
    for (kind, source) in [(VERTEX_SHADER, VS), (FRAGMENT_SHADER, FS)] {
        let s = gl.create_shader(kind).unwrap().unwrap();
        gl.shader_source(own(gl, s).unwrap(), source.to_owned());
        gl.compile_shader(own(gl, s).unwrap());
        gl.attach_shader(own(gl, p).unwrap(), own(gl, s).unwrap());
    }
    varyings(gl, p, names, mode);
    gl.link_program(own(gl, p).unwrap());
    p
}

fn varyings(gl: &mut Context, program: u32, names: &[&str], mode: u32) {
    let names = names.iter().map(|&n| n.to_owned()).collect();
    gl.transform_feedback_varyings(own(gl, program).unwrap(), names, mode);
}

fn linked(gl: &mut Context, program: u32) -> bool {
    gl.program_parameter(own(gl, program).unwrap(), LINK_STATUS) == Param::Bool(true)
}

/// A new buffer of `size` bytes; the target has no buffer after.
fn buffer(gl: &mut Context, target: u32, size: i64) -> u32 {
    let b = gl.create_buffer().unwrap();
    gl.bind_buffer(target, own(gl, b));
    gl.buffer_data(target, BufferInput::Size(size), STATIC_DRAW);
    gl.bind_buffer(target, None);
    assert_eq!(error(gl), 0);
    b
}

fn last(recorder: &RefCell<Recorder>) -> String {
    recorder.borrow().commands.last().unwrap().1.clone()
}

fn count(recorder: &RefCell<Recorder>) -> usize {
    recorder.borrow().commands.len()
}

fn int(gl: &mut Context, target: u32, index: u32) -> Param {
    gl.feedback_indexed_parameter(target, index).unwrap()
}

/// The error of a draw of `count` vertices.
fn draw(gl: &mut Context, mode: u32, count: i32) -> u32 {
    gl.draw_arrays(mode, 0, count);
    error(gl)
}

#[test]
fn objects_and_their_binding() {
    let (mut gl, recorder) = context();
    let t = gl.create_transform_feedback().unwrap();
    assert!(last(&recorder).contains("Feedback(Create"));
    assert!(!gl.is_transform_feedback(own(&gl, t)), "never bound");
    assert_eq!(gl.parameter(BINDING), Param::Null);
    gl.bind_transform_feedback(0x1234, own(&gl, t));
    assert_eq!(error(&mut gl), INVALID_ENUM);
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, own(&gl, t));
    assert_eq!(error(&mut gl), 0);
    assert!(last(&recorder).contains("Feedback(Bind"));
    assert!(gl.is_transform_feedback(own(&gl, t)));
    let bound = Param::Object(ObjectKind::TransformFeedback, t);
    assert_eq!(gl.parameter(BINDING), bound);
    assert_eq!(gl.parameter(ACTIVE), Param::Bool(false));
    assert_eq!(gl.parameter(PAUSED), Param::Bool(false));
    // The bound object is deleted: the context's own one is bound.
    gl.delete_transform_feedback(own(&gl, t));
    assert_eq!(error(&mut gl), 0);
    assert!(last(&recorder).contains("Feedback(Delete"));
    assert_eq!(gl.parameter(BINDING), Param::Null);
    assert!(!gl.is_transform_feedback(own(&gl, t)));
    // A deleted object: before the target.
    gl.bind_transform_feedback(0x1234, own(&gl, t));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.delete_transform_feedback(own(&gl, t));
    gl.delete_transform_feedback(None);
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, None);
    assert_eq!(error(&mut gl), 0);
    assert!(!gl.is_transform_feedback(None));
}

#[test]
fn the_binding_points_of_an_object() {
    let (mut gl, recorder) = context();
    let b = buffer(&mut gl, TFB, 64);
    let object = Param::Object(ObjectKind::Buffer, b);
    assert_eq!(int(&mut gl, BUFFER_BINDING, 0), Param::Null);
    gl.feedback_bind_buffer(1, own(&gl, b), None);
    assert_eq!(error(&mut gl), 0);
    let records = recorder.borrow().commands.clone();
    assert!(records[records.len() - 2].1.contains("Feedback(BindBuffer"));
    assert!(last(&recorder).contains("target: TransformFeedback"));
    assert_eq!(int(&mut gl, BUFFER_BINDING, 1), object);
    assert_eq!(gl.parameter(BUFFER_BINDING), object, "the generic point");
    assert_eq!(int(&mut gl, BUFFER_START, 1), Param::Int(0));
    assert_eq!(int(&mut gl, BUFFER_SIZE, 1), Param::Int(0));
    // A range: whole words, not empty; it may end after the buffer.
    gl.feedback_bind_buffer(2, own(&gl, b), Some((60, 64)));
    assert_eq!(error(&mut gl), 0);
    assert_eq!(int(&mut gl, BUFFER_START, 2), Param::Int(60));
    assert_eq!(int(&mut gl, BUFFER_SIZE, 2), Param::Int(64));
    for bad in [(0, 0), (2, 16), (8, 6), (-4, 16), (8, -4)] {
        gl.feedback_bind_buffer(2, own(&gl, b), Some(bad));
        assert_eq!(error(&mut gl), INVALID_VALUE, "{bad:?}");
    }
    gl.feedback_bind_buffer(4, own(&gl, b), None);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    // `null` takes any range.
    gl.feedback_bind_buffer(2, None, Some((2, 0)));
    assert_eq!(error(&mut gl), 0);
    assert_eq!(int(&mut gl, BUFFER_BINDING, 2), Param::Null);
    assert_eq!(int(&mut gl, BUFFER_START, 2), Param::Int(0));
    assert_eq!(gl.parameter(BUFFER_BINDING), Param::Null);
    // An index outside the points, and another name.
    assert_eq!(int(&mut gl, BUFFER_BINDING, 4), Param::Null);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    assert_eq!(int(&mut gl, BUFFER_SIZE, 4), Param::Int(-1));
    assert_eq!(error(&mut gl), INVALID_VALUE);
    assert!(gl.feedback_indexed_parameter(0x1234, 0).is_none());
    // An element array buffer: before the index.
    let e = gl.create_buffer().unwrap();
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, e));
    gl.feedback_bind_buffer(4, own(&gl, e), None);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.bind_buffer(TFB, own(&gl, e));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // A buffer that was at a binding point is no element array buffer.
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, b));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // The points belong to the object. A deleted buffer leaves those of
    // the bound object; an object that is not bound keeps it, with its
    // range, for the queries.
    gl.feedback_bind_buffer(2, own(&gl, b), Some((16, 32)));
    let t = gl.create_transform_feedback().unwrap();
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, own(&gl, t));
    assert_eq!(int(&mut gl, BUFFER_BINDING, 1), Param::Null);
    gl.feedback_bind_buffer(3, own(&gl, b), None);
    gl.delete_buffer(own(&gl, b));
    assert_eq!(int(&mut gl, BUFFER_BINDING, 3), Param::Null);
    assert_eq!(gl.parameter(BUFFER_BINDING), Param::Null);
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, None);
    let kept = Param::Object(ObjectKind::Buffer, b);
    assert_eq!(int(&mut gl, BUFFER_BINDING, 1), kept);
    assert_eq!(int(&mut gl, BUFFER_BINDING, 2), kept);
    assert_eq!(int(&mut gl, BUFFER_START, 2), Param::Int(16));
    assert_eq!(int(&mut gl, BUFFER_SIZE, 2), Param::Int(32));
    assert_eq!(gl.parameter(BUFFER_BINDING), Param::Null);
    // A second delete changes nothing, and the buffer binds nowhere.
    gl.delete_buffer(own(&gl, b));
    assert_eq!(int(&mut gl, BUFFER_BINDING, 1), kept);
    gl.feedback_bind_buffer(0, own(&gl, b), None);
    assert_eq!(error(&mut gl), INVALID_OPERATION, "a deleted buffer");
    assert_eq!(int(&mut gl, BUFFER_BINDING, 0), Param::Null);
    // `null` takes it from a point. The state of the buffer lives until
    // the last point lets go.
    gl.feedback_bind_buffer(1, None, None);
    assert_eq!(int(&mut gl, BUFFER_BINDING, 1), Param::Null);
    assert_eq!(int(&mut gl, BUFFER_BINDING, 2), kept);
    assert_eq!(error(&mut gl), 0);
    assert!(gl.shadow.buffers.contains_key(&b));
    gl.feedback_bind_buffer(2, None, None);
    assert!(!gl.shadow.buffers.contains_key(&b));
    // An object that is deleted lets go too.
    let c = buffer(&mut gl, TFB, 8);
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, own(&gl, t));
    gl.feedback_bind_buffer(0, own(&gl, c), None);
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, None);
    gl.delete_buffer(own(&gl, c));
    assert!(gl.shadow.buffers.contains_key(&c));
    gl.delete_transform_feedback(own(&gl, t));
    assert!(!gl.shadow.buffers.contains_key(&c));
    assert_eq!(error(&mut gl), 0);
}

/// A buffer that was deleted while its object was not bound stays at the
/// point for the queries only: no capture begins with it, and nothing is
/// sent (`swb-gl-ffi` has forgotten the buffer).
#[test]
fn a_deleted_buffer_at_a_point_takes_no_capture() {
    let (mut gl, recorder, _, b) = capture();
    let t = gl.create_transform_feedback().unwrap();
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, own(&gl, t));
    gl.delete_buffer(own(&gl, b));
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, None);
    assert_eq!(
        int(&mut gl, BUFFER_BINDING, 0),
        Param::Object(ObjectKind::Buffer, b)
    );
    let before = count(&recorder);
    gl.begin_transform_feedback(POINTS);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    assert_eq!(gl.parameter(ACTIVE), Param::Bool(false));
    assert_eq!(count(&recorder), before);
    // A draw is a plain draw.
    assert_eq!(draw(&mut gl, POINTS, 1), 0);
}

#[test]
fn the_outputs_that_a_link_captures() {
    let (mut gl, recorder) = context();
    let p = program(&mut gl, &["v", "n", "gl_Position"], INTERLEAVED);
    assert!(linked(&mut gl, p));
    // The record of the names comes before the link's, with the names of
    // the emitted shader.
    let records = recorder.borrow().commands.clone();
    let names = &records[records.len() - 2].1;
    assert!(names.contains("Feedback(Varyings"), "{names}");
    let emitted = format!("{:?}", b"_uv");
    assert!(names.contains(&emitted[1..emitted.len() - 1]), "{names}");
    assert!(last(&recorder).starts_with("LinkProgram"));
    let parameter =
        |gl: &mut Context, p: u32, name| gl.program_parameter(own(gl, p).unwrap(), name);
    assert_eq!(parameter(&mut gl, p, VARYINGS), Param::Int(3));
    assert_eq!(
        parameter(&mut gl, p, BUFFER_MODE),
        Param::Int(INTERLEAVED.into())
    );
    let entry = |gl: &mut Context, p: u32, index| {
        gl.transform_feedback_varying(own(gl, p).unwrap(), index)
            .map(|e| (e.name, e.size, e.kind))
    };
    assert_eq!(entry(&mut gl, p, 0), Some(("v".to_owned(), 1, FLOAT)));
    assert_eq!(entry(&mut gl, p, 1), Some(("n".to_owned(), 1, 0x1404)));
    assert_eq!(
        entry(&mut gl, p, 2),
        Some(("gl_Position".to_owned(), 1, 0x8B52))
    );
    assert_eq!(entry(&mut gl, p, 3), None);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    // New names count from the next link on.
    varyings(&mut gl, p, &["w"], SEPARATE);
    assert_eq!(parameter(&mut gl, p, VARYINGS), Param::Int(3));
    gl.link_program(own(&gl, p).unwrap());
    assert_eq!(parameter(&mut gl, p, VARYINGS), Param::Int(1));
    assert_eq!(
        parameter(&mut gl, p, BUFFER_MODE),
        Param::Int(SEPARATE.into())
    );
    // A link without names: no mode (Chrome).
    varyings(&mut gl, p, &[], INTERLEAVED);
    gl.link_program(own(&gl, p).unwrap());
    assert!(linked(&mut gl, p));
    assert_eq!(parameter(&mut gl, p, VARYINGS), Param::Int(0));
    assert_eq!(parameter(&mut gl, p, BUFFER_MODE), Param::Int(0));
    // The arguments of the call.
    varyings(&mut gl, p, &["v"], 0x1234);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    varyings(&mut gl, p, &["v", "w", "n", "m", "a"], SEPARATE);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    assert_eq!(error(&mut gl), 0);
    // A program that was never linked.
    let fresh = gl.create_program().unwrap();
    assert_eq!(
        parameter(&mut gl, fresh, BUFFER_MODE),
        Param::Int(INTERLEAVED.into())
    );
    assert_eq!(entry(&mut gl, fresh, 0), None);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
}

#[test]
fn names_that_cannot_be_captured_fail_the_link() {
    let (mut gl, recorder) = context();
    let before = count(&recorder);
    for (names, mode) in [
        (&["nope"][..], INTERLEAVED),
        (&["v", "v"], INTERLEAVED),
        (&["a"], INTERLEAVED),
        (&[""], INTERLEAVED),
        (&["v "], INTERLEAVED),
        (&["w.x"], INTERLEAVED),
        (&["list"], INTERLEAVED),
        (&["list[0]"], INTERLEAVED),
        (&["gl_PointSize"], INTERLEAVED),
        (&["gl_NextBuffer"], INTERLEAVED),
        (&["gl_SkipComponents1"], INTERLEAVED),
        (&["gl_VertexID"], INTERLEAVED),
        (&["m"], SEPARATE),
    ] {
        let p = program(&mut gl, names, mode);
        assert!(!linked(&mut gl, p), "{names:?}");
        let log = gl.program_info_log(own(&gl, p).unwrap()).unwrap();
        assert!(log.contains("transform feedback"), "{names:?}: {log}");
        assert_eq!(
            gl.program_parameter(own(&gl, p).unwrap(), VARYINGS),
            Param::Int(0)
        );
    }
    let sent = recorder.borrow().commands[before..]
        .iter()
        .any(|(_, r)| r.starts_with("LinkProgram") || r.contains("Varyings"));
    assert!(!sent, "a failed link sends nothing");
    // A matrix of 9 components fits when the buffer is shared; a name
    // ends at a NUL.
    let p = program(&mut gl, &["m", "v\0x"], INTERLEAVED);
    assert!(linked(&mut gl, p));
    assert_eq!(error(&mut gl), 0);
}

/// 64 components at most in one buffer (`MAX_FEEDBACK_VARYINGS`): 7
/// matrices of 9 and a float are 64; a `vec2` in place of the float is
/// one too many.
#[test]
fn the_components_of_a_link_have_a_limit() {
    const SOURCE: &str = "#version 300 es
out mat3 m0, m1, m2, m3, m4, m5, m6;
out KIND x;
void main() {
    m0 = m1 = m2 = m3 = m4 = m5 = m6 = mat3(1.0);
    x = KIND(1.0);
    gl_Position = vec4(0.0);
}
";
    let (mut gl, _) = context();
    let source = |kind: &str| SOURCE.replace("KIND", kind);
    let names = ["m0", "m1", "m2", "m3", "m4", "m5", "m6", "x"];
    for (kind, passes) in [("float", true), ("vec2", false)] {
        let p = super::tests_objects::program(&mut gl, &source(kind), FS);
        varyings(&mut gl, p, &names, INTERLEAVED);
        gl.link_program(own(&gl, p).unwrap());
        assert_eq!(linked(&mut gl, p), passes, "{kind}");
    }
    assert_eq!(error(&mut gl), 0);
}

/// A context with a program that captures `v` (4 bytes for each vertex)
/// in use and a buffer of 32 bytes at the binding point 0.
fn capture() -> (Context, std::rc::Rc<RefCell<Recorder>>, u32, u32) {
    let (mut gl, recorder) = context();
    let p = program(&mut gl, &["v"], INTERLEAVED);
    gl.use_program(own(&gl, p));
    let b = buffer(&mut gl, TFB, 32);
    gl.feedback_bind_buffer(0, own(&gl, b), None);
    assert_eq!(error(&mut gl), 0);
    (gl, recorder, p, b)
}

#[test]
fn begin_pause_resume_and_end() {
    let (mut gl, recorder, p, b) = capture();
    let plain = super::tests_objects::program(&mut gl, VS, FS);
    for call in [
        Context::end_transform_feedback as fn(&mut Context),
        |gl| gl.pause_transform_feedback(false),
        |gl| gl.pause_transform_feedback(true),
    ] {
        call(&mut gl);
        assert_eq!(error(&mut gl), INVALID_OPERATION, "no capture");
    }
    for mode in [2, 3, 5, 6] {
        gl.begin_transform_feedback(mode);
        assert_eq!(error(&mut gl), INVALID_ENUM, "{mode}");
    }
    // No program, a program that captures nothing, no buffer.
    gl.use_program(None);
    gl.begin_transform_feedback(POINTS);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.use_program(own(&gl, plain));
    gl.begin_transform_feedback(POINTS);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.use_program(own(&gl, p));
    gl.feedback_bind_buffer(0, None, None);
    gl.begin_transform_feedback(POINTS);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // One buffer at two binding points, also at one that is not written.
    gl.feedback_bind_buffer(0, own(&gl, b), None);
    gl.feedback_bind_buffer(3, own(&gl, b), None);
    gl.begin_transform_feedback(POINTS);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.feedback_bind_buffer(3, None, None);

    gl.begin_transform_feedback(POINTS);
    assert_eq!(error(&mut gl), 0);
    assert!(last(&recorder).contains("Feedback(Begin"));
    assert_eq!(gl.parameter(ACTIVE), Param::Bool(true));
    let sent = count(&recorder);
    gl.begin_transform_feedback(POINTS);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.pause_transform_feedback(true);
    assert_eq!(error(&mut gl), INVALID_OPERATION, "not paused");
    // What a capture forbids.
    gl.use_program(own(&gl, p));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.use_program(None);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.link_program(own(&gl, p).unwrap());
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, None);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // A bind of a binding point: before its other checks.
    gl.feedback_bind_buffer(4, None, None);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.feedback_bind_buffer(0, own(&gl, b), Some((0, 0)));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    assert_eq!(count(&recorder), sent, "nothing was sent");
    // The generic binding point and the names for the next link are free.
    gl.bind_buffer(TFB, None);
    varyings(&mut gl, p, &["w"], INTERLEAVED);
    assert_eq!(error(&mut gl), 0);

    gl.pause_transform_feedback(false);
    assert!(last(&recorder).contains("Feedback(Pause"));
    assert_eq!(gl.parameter(PAUSED), Param::Bool(true));
    gl.pause_transform_feedback(false);
    assert_eq!(error(&mut gl), INVALID_OPERATION, "paused already");
    gl.link_program(own(&gl, p).unwrap());
    assert_eq!(error(&mut gl), INVALID_OPERATION, "also while paused");
    gl.feedback_bind_buffer(0, None, None);
    assert_eq!(error(&mut gl), INVALID_OPERATION, "also while paused");
    // Paused: another program may be used, but not for the resume.
    gl.use_program(own(&gl, plain));
    assert_eq!(error(&mut gl), 0);
    gl.pause_transform_feedback(true);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // Another object may be bound; the paused one keeps its program.
    let t = gl.create_transform_feedback().unwrap();
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, own(&gl, t));
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.parameter(ACTIVE), Param::Bool(false));
    gl.link_program(own(&gl, p).unwrap());
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, None);
    gl.use_program(own(&gl, p));
    gl.pause_transform_feedback(true);
    assert_eq!(error(&mut gl), 0);
    assert!(last(&recorder).contains("Feedback(Resume"));
    gl.end_transform_feedback();
    assert!(last(&recorder).contains("Feedback(End"));
    assert_eq!(gl.parameter(ACTIVE), Param::Bool(false));
    gl.link_program(own(&gl, p).unwrap());
    assert_eq!(error(&mut gl), 0);
}

#[test]
fn an_object_that_captures_is_not_deleted() {
    let (mut gl, _recorder, _p, _b) = capture();
    let t = gl.create_transform_feedback().unwrap();
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, own(&gl, t));
    let b = buffer(&mut gl, TFB, 32);
    gl.feedback_bind_buffer(0, own(&gl, b), None);
    gl.begin_transform_feedback(POINTS);
    gl.delete_transform_feedback(own(&gl, t));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.pause_transform_feedback(false);
    gl.delete_transform_feedback(own(&gl, t));
    assert_eq!(error(&mut gl), INVALID_OPERATION, "also while paused");
    assert!(gl.is_transform_feedback(own(&gl, t)));
    gl.end_transform_feedback();
    gl.delete_transform_feedback(own(&gl, t));
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.parameter(BINDING), Param::Null);
}

#[test]
fn a_draw_must_fit_into_the_buffers() {
    let (mut gl, recorder, _p, b) = capture();
    gl.begin_transform_feedback(POINTS);
    // 32 bytes are 8 vertices of 4 bytes.
    assert_eq!(draw(&mut gl, POINTS, 9), INVALID_OPERATION);
    assert!(!last(&recorder).starts_with("DrawArrays"));
    assert_eq!(draw(&mut gl, POINTS, 5), 0);
    assert!(last(&recorder).starts_with("DrawArrays"));
    assert_eq!(draw(&mut gl, POINTS, 4), INVALID_OPERATION);
    assert_eq!(draw(&mut gl, POINTS, 3), 0);
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION, "full");
    assert_eq!(draw(&mut gl, POINTS, 0), 0);
    // Another mode, also for no vertex and for a mode that is none; a
    // negative count comes first; no instance is no draw.
    assert_eq!(draw(&mut gl, TRIANGLES, 0), INVALID_OPERATION);
    assert_eq!(draw(&mut gl, 0x1234, 1), INVALID_OPERATION);
    assert_eq!(draw(&mut gl, TRIANGLES, -1), INVALID_VALUE);
    assert_eq!(draw(&mut gl, 0x1234, -1), INVALID_VALUE);
    gl.draw_arrays_instanced(LINES, 0, 2, Some(0));
    assert_eq!(error(&mut gl), 0);
    // Paused: every draw, and nothing is counted.
    gl.pause_transform_feedback(false);
    assert_eq!(draw(&mut gl, TRIANGLES, 300), 0);
    assert_eq!(draw(&mut gl, 0x1234, 1), INVALID_ENUM);
    gl.pause_transform_feedback(true);
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION, "still full");
    gl.end_transform_feedback();

    // Whole primitives, and instances.
    gl.begin_transform_feedback(TRIANGLES);
    assert_eq!(draw(&mut gl, TRIANGLES, 9), INVALID_OPERATION);
    assert_eq!(draw(&mut gl, TRIANGLES, 8), 0, "two triangles");
    assert_eq!(draw(&mut gl, TRIANGLES, 3), INVALID_OPERATION);
    assert_eq!(draw(&mut gl, TRIANGLES, 2), 0, "no triangle");
    gl.end_transform_feedback();
    gl.begin_transform_feedback(LINES);
    gl.draw_arrays_instanced(LINES, 0, 3, Some(5));
    assert_eq!(error(&mut gl), INVALID_OPERATION, "10 vertices");
    gl.draw_arrays_instanced(LINES, 0, 3, Some(4));
    assert_eq!(error(&mut gl), 0);
    assert!(last(&recorder).starts_with("DrawArraysInstanced"));
    gl.end_transform_feedback();

    // A range: the bytes that exist of it.
    gl.feedback_bind_buffer(0, own(&gl, b), Some((8, 8)));
    gl.begin_transform_feedback(POINTS);
    assert_eq!(draw(&mut gl, POINTS, 3), INVALID_OPERATION);
    assert_eq!(draw(&mut gl, POINTS, 2), 0);
    gl.end_transform_feedback();
    gl.feedback_bind_buffer(0, own(&gl, b), Some((24, 64)));
    gl.begin_transform_feedback(POINTS);
    assert_eq!(draw(&mut gl, POINTS, 3), INVALID_OPERATION);
    assert_eq!(draw(&mut gl, POINTS, 2), 0);
    gl.end_transform_feedback();
    gl.feedback_bind_buffer(0, own(&gl, b), Some((32, 16)));
    gl.begin_transform_feedback(POINTS);
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION, "outside");
    gl.end_transform_feedback();
    // A buffer without storage.
    let empty = gl.create_buffer().unwrap();
    gl.feedback_bind_buffer(0, own(&gl, empty), None);
    gl.begin_transform_feedback(POINTS);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION);
    // The buffer is deleted: the capture stays and writes nothing.
    gl.delete_buffer(own(&gl, empty));
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.parameter(ACTIVE), Param::Bool(true));
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION);
    gl.end_transform_feedback();
    gl.begin_transform_feedback(POINTS);
    assert_eq!(error(&mut gl), INVALID_OPERATION, "no buffer any more");
}

#[test]
fn a_capture_takes_no_draw_with_indices() {
    let (mut gl, recorder, _p, _b) = capture();
    let e = gl.create_buffer().unwrap();
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, e));
    let indices = [0u8; 8];
    gl.buffer_data(
        ELEMENT_ARRAY_BUFFER,
        BufferInput::Bytes(&indices),
        STATIC_DRAW,
    );
    let elements = |count, instances| Elements {
        mode: POINTS,
        count,
        kind: UNSIGNED_SHORT,
        offset: 0,
        instances,
        range: None,
    };
    gl.begin_transform_feedback(POINTS);
    gl.draw_indexed(elements(1, None));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.draw_indexed(elements(0, None));
    assert_eq!(error(&mut gl), INVALID_OPERATION, "also without an index");
    gl.draw_indexed(elements(1, Some(1)));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.pause_transform_feedback(false);
    gl.draw_indexed(elements(1, None));
    assert_eq!(error(&mut gl), 0);
    assert!(last(&recorder).starts_with("DrawElements"));
    gl.end_transform_feedback();
}

#[test]
fn a_buffer_of_a_capture_is_not_read_or_written() {
    let (mut gl, _recorder, _p, b) = capture();
    let other = buffer(&mut gl, COPY_WRITE_BUFFER, 32);
    let refused = |gl: &mut Context, target: u32| {
        let mut codes = Vec::new();
        gl.buffer_data(target, BufferInput::Size(32), STATIC_DRAW);
        codes.push(error(gl));
        gl.buffer_sub_data(target, 0, SubData::Bytes(&[0; 4]));
        codes.push(error(gl));
        let _ = gl.get_buffer_sub_data(target, 0, ReadInto::Bytes(4));
        codes.push(error(gl));
        codes
    };
    gl.bind_buffer(TFB, own(&gl, b));
    assert_eq!(refused(&mut gl, TFB), [0, 0, 0], "no capture");
    gl.begin_transform_feedback(POINTS);
    assert_eq!(refused(&mut gl, TFB), [INVALID_OPERATION; 3]);
    gl.bind_buffer(COPY_READ_BUFFER, own(&gl, b));
    assert_eq!(refused(&mut gl, COPY_READ_BUFFER), [INVALID_OPERATION; 3]);
    gl.bind_buffer(COPY_WRITE_BUFFER, own(&gl, other));
    gl.copy_buffer_sub_data([COPY_READ_BUFFER, COPY_WRITE_BUFFER], 0, 0, 4);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // Another buffer at the generic point is free.
    gl.bind_buffer(TFB, own(&gl, other));
    assert_eq!(refused(&mut gl, TFB), [0, 0, 0]);
    // Also while paused and while another object is bound.
    gl.pause_transform_feedback(false);
    let t = gl.create_transform_feedback().unwrap();
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, own(&gl, t));
    gl.bind_buffer(COPY_WRITE_BUFFER, None);
    assert_eq!(refused(&mut gl, COPY_READ_BUFFER), [INVALID_OPERATION; 3]);
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, None);
    gl.end_transform_feedback();
    gl.bind_buffer(COPY_READ_BUFFER, None);
    gl.bind_buffer(TFB, own(&gl, b));
    assert_eq!(refused(&mut gl, TFB), [0, 0, 0], "after the end");
}

#[test]
fn a_buffer_at_a_binding_point_and_elsewhere() {
    let (mut gl, _recorder, _p, b) = capture();
    // Without a capture: the buffer of a binding point of the bound
    // object, bound to another kind of point too.
    for target in [
        ARRAY_BUFFER,
        COPY_READ_BUFFER,
        COPY_WRITE_BUFFER,
        PIXEL_PACK_BUFFER,
    ] {
        gl.bind_buffer(target, own(&gl, b));
        assert!(gl.feedback_refuses(b), "{target:#x}");
        gl.buffer_sub_data(target, 0, SubData::Bytes(&[0; 4]));
        assert_eq!(error(&mut gl), INVALID_OPERATION, "{target:#x}");
        gl.bind_buffer(target, None);
        assert!(!gl.feedback_refuses(b));
    }
    // An attribute of the bound vertex array object, enabled or not.
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, b));
    gl.vertex_attrib_pointer(0, 1, FLOAT, false, 0, 0, false);
    gl.bind_buffer(ARRAY_BUFFER, None);
    assert_eq!(error(&mut gl), 0);
    assert!(gl.feedback_refuses(b));
    // A draw: only an enabled attribute stops it without a capture; with
    // one, every such binding does.
    assert_eq!(draw(&mut gl, POINTS, 1), 0);
    gl.begin_transform_feedback(POINTS);
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION);
    gl.end_transform_feedback();
    gl.set_attrib_array(0, true);
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION);
    // Another vertex array object, or another transform feedback object:
    // no rule.
    let array = gl.create_vertex_array().unwrap();
    gl.bind_vertex_array(own(&gl, array));
    assert!(!gl.feedback_refuses(b));
    assert_eq!(draw(&mut gl, POINTS, 1), 0);
    gl.bind_vertex_array(None);
    let t = gl.create_transform_feedback().unwrap();
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, own(&gl, t));
    assert!(!gl.feedback_refuses(b));
    assert_eq!(draw(&mut gl, POINTS, 1), 0);
    assert_eq!(error(&mut gl), 0);
}

/// Transform feedback meets the uniform buffers (ADR 0180; Chrome,
/// measured: probe case `tf-uniform-buffers`): the generic binding and the
/// binding points of `UNIFORM_BUFFER` are bindings outside transform
/// feedback, and a uniform block does not read a buffer of a binding
/// point of the bound transform feedback object.
#[test]
fn a_buffer_at_a_binding_point_and_at_a_uniform_binding() {
    const UNIFORM_BUFFER: u32 = 0x8A11;
    const BLOCK_VS: &str = "#version 300 es
uniform B { vec4 k; };
in float a;
out float v;
void main() { v = a + k.x; gl_Position = vec4(a); }
";
    let (mut gl, recorder) = context();
    let p = gl.create_program().unwrap();
    for (kind, source) in [(VERTEX_SHADER, BLOCK_VS), (FRAGMENT_SHADER, FS)] {
        let s = gl.create_shader(kind).unwrap().unwrap();
        gl.shader_source(own(&gl, s).unwrap(), source.to_owned());
        gl.compile_shader(own(&gl, s).unwrap());
        gl.attach_shader(own(&gl, p).unwrap(), own(&gl, s).unwrap());
    }
    varyings(&mut gl, p, &["v"], INTERLEAVED);
    gl.link_program(own(&gl, p).unwrap());
    assert!(linked(&mut gl, p));
    gl.use_program(own(&gl, p));
    let block = buffer(&mut gl, UNIFORM_BUFFER, 16);
    let out = buffer(&mut gl, TFB, 32);
    gl.bind_buffer_base(UNIFORM_BUFFER, 0, own(&gl, block));
    gl.feedback_bind_buffer(0, own(&gl, out), None);
    gl.bind_buffer(UNIFORM_BUFFER, None);
    assert_eq!(error(&mut gl), 0);

    // Two buffers: draws with and without a capture; a bind of a uniform
    // binding point is no error during a capture.
    assert_eq!(draw(&mut gl, POINTS, 1), 0);
    gl.begin_transform_feedback(POINTS);
    assert_eq!(draw(&mut gl, POINTS, 2), 0);
    assert_eq!(
        last(&recorder),
        "DrawArrays { mode: Points, first: 0, count: 2 }"
    );
    gl.bind_buffer_base(UNIFORM_BUFFER, 1, own(&gl, block));
    gl.bind_buffer(UNIFORM_BUFFER, None);
    assert_eq!(error(&mut gl), 0);
    gl.end_transform_feedback();

    // The buffer of the capture at a uniform binding point that no block
    // reads, by `bindBufferBase` and by `bindBufferRange`: no call may
    // use it, a draw without a capture runs, a draw of a capture does not
    // (the begin is no error).
    for range in [None, Some((0, 16))] {
        match range {
            None => gl.bind_buffer_base(UNIFORM_BUFFER, 3, own(&gl, out)),
            Some((offset, size)) => {
                gl.bind_buffer_range(UNIFORM_BUFFER, 3, own(&gl, out), offset, size);
            }
        }
        gl.bind_buffer(UNIFORM_BUFFER, None);
        assert_eq!(error(&mut gl), 0);
        assert!(gl.feedback_refuses(out));
        gl.bind_buffer(TFB, own(&gl, out));
        gl.buffer_sub_data(TFB, 0, SubData::Bytes(&[0; 4]));
        assert_eq!(error(&mut gl), INVALID_OPERATION);
        assert_eq!(draw(&mut gl, POINTS, 1), 0);
        gl.begin_transform_feedback(POINTS);
        assert_eq!(error(&mut gl), 0);
        let before = count(&recorder);
        assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION);
        assert_eq!(count(&recorder), before, "nothing is recorded");
        gl.end_transform_feedback();
        gl.bind_buffer_base(UNIFORM_BUFFER, 3, None);
        assert!(!gl.feedback_refuses(out));
    }
    // The generic binding alone is such a binding too.
    gl.bind_buffer(UNIFORM_BUFFER, own(&gl, out));
    assert!(gl.feedback_refuses(out));
    assert_eq!(draw(&mut gl, POINTS, 1), 0);
    gl.begin_transform_feedback(POINTS);
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION);
    gl.end_transform_feedback();
    gl.bind_buffer(UNIFORM_BUFFER, None);
    assert_eq!(error(&mut gl), 0);

    // The buffer of the block at a binding point of the bound object: no
    // draw, with or without a capture. With another object bound, or with
    // the buffer at the generic binding of transform feedback only, the
    // draw runs.
    gl.feedback_bind_buffer(1, own(&gl, block), None);
    assert_eq!(error(&mut gl), 0);
    assert!(gl.feedback_refuses(block));
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION);
    gl.begin_transform_feedback(POINTS);
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION);
    gl.end_transform_feedback();
    let other = gl.create_transform_feedback().unwrap();
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, own(&gl, other));
    assert!(!gl.feedback_refuses(block));
    assert_eq!(draw(&mut gl, POINTS, 1), 0);
    gl.bind_buffer(TFB, own(&gl, block));
    assert_eq!(draw(&mut gl, POINTS, 1), 0);
    gl.bind_transform_feedback(TRANSFORM_FEEDBACK, None);
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION);

    // A deleted buffer leaves the binding points of both kinds.
    gl.delete_buffer(own(&gl, block));
    assert_eq!(int(&mut gl, BUFFER_BINDING, 1), Param::Null);
    assert_eq!(gl.indexed_parameter(0x8A28, 0), Param::Null);
    assert_eq!(gl.indexed_parameter(0x8A28, 1), Param::Null);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(draw(&mut gl, POINTS, 1), INVALID_OPERATION, "no buffer");
}
