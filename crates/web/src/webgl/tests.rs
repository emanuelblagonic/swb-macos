//! The validation of the context against a [`Recorder`] (no GPU process):
//! each rule of the calls of step 5a3a with its error code, from the
//! specifications and from Chromium's answers (probe cases `errors`,
//! `state-calls`, `buffer-calls`, `parameters`, `contexts` and
//! `drawing-buffer-*` of `tools/probes/webgl-design.json`, `SwiftShader`),
//! and the records of a short sequence.

#![allow(clippy::unwrap_used, reason = "tests")]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_gpu_ipc::{Limit, LimitValues, Ready};

use super::context::{BufferInput, Context, ObjectKind, ObjectRef, Param};
use super::drawing::Attributes;
use super::errors::CONTEXT_LOST_WEBGL;
use super::page::{HOST_CONTEXTS, Owner, PAGE_CONTEXTS, PAGE_LIMIT, PageGl};
use super::sink::{GpuSink, HostBudget, Recorder};

const INVALID_ENUM: u32 = 0x0500;
const INVALID_VALUE: u32 = 0x0501;
const INVALID_OPERATION: u32 = 0x0502;
const OUT_OF_MEMORY: u32 = 0x0505;

const ARRAY_BUFFER: u32 = 0x8892;
const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
const COPY_READ_BUFFER: u32 = 0x8F36;
const PIXEL_PACK_BUFFER: u32 = 0x88EB;
const UNIFORM_BUFFER: u32 = 0x8A11;
const STATIC_DRAW: u32 = 0x88E4;
const DYNAMIC_DRAW: u32 = 0x88E8;
const STREAM_COPY: u32 = 0x88E2;
const BUFFER_SIZE: u32 = 0x8764;
const BUFFER_USAGE: u32 = 0x8765;
const FLOAT: u32 = 0x1406;
const SHORT: u32 = 0x1402;
const HALF_FLOAT: u32 = 0x140B;
const UNSIGNED_BYTE: u32 = 0x1401;
const INT_2_10_10_10_REV: u32 = 0x8D9F;
const DEPTH_TEST: u32 = 0x0B71;
const DITHER: u32 = 0x0BD0;
const BLEND: u32 = 0x0BE2;

/// A page on a recorder, with its own host budget.
pub(super) fn page() -> (Rc<PageGl>, Rc<RefCell<Recorder>>) {
    page_on(Arc::new(HostBudget::default()))
}

fn page_on(host: Arc<HostBudget>) -> (Rc<PageGl>, Rc<RefCell<Recorder>>) {
    let recorder = Rc::new(RefCell::new(Recorder::default()));
    let sink: Rc<RefCell<dyn GpuSink>> = recorder.clone();
    (Rc::new(PageGl::new(sink, host)), recorder)
}

pub(super) fn context_on(page: &Rc<PageGl>, canvas: (u32, u32), attributes: Attributes) -> Context {
    super::create(
        page,
        Owner::Element(NodeId::DOCUMENT),
        0,
        canvas,
        attributes,
    )
    .unwrap()
}

pub(super) fn context() -> (Context, Rc<RefCell<Recorder>>) {
    let (page, recorder) = page();
    (context_on(&page, (64, 64), Attributes::default()), recorder)
}

/// The errors that `getError` gives until `NO_ERROR`.
pub(super) fn errors(gl: &mut Context) -> Vec<u32> {
    std::iter::from_fn(|| Some(gl.get_error()).filter(|&e| e != 0)).collect()
}

/// The one error of the last calls (0 for none).
pub(super) fn error(gl: &mut Context) -> u32 {
    let all = errors(gl);
    assert!(all.len() <= 1, "{all:?}");
    all.first().copied().unwrap_or(0)
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "the calls take the nullable argument of the IDL"
)]
pub(super) fn own(gl: &Context, id: u32) -> Option<ObjectRef> {
    Some(ObjectRef {
        context: gl.key(),
        id,
    })
}

fn int(param: &Param) -> i64 {
    match param {
        Param::Int(v) => *v,
        other => panic!("not an integer: {other:?}"),
    }
}

// ----- Errors and state -----

/// Probe case `errors`: one flag per code; `lineWidth` is not done in
/// step 5a3a (Chromium: `INVALID_VALUE` for `NaN`).
#[test]
fn errors_keep_one_flag_per_code() {
    let (mut gl, _) = context();
    gl.set_capability(0x1234, true);
    gl.bind_buffer(0x5678, None);
    assert_eq!(errors(&mut gl), [INVALID_ENUM]);
    gl.viewport(0, 0, -1, -1);
    gl.set_capability(0x1234, true);
    assert_eq!(errors(&mut gl), [INVALID_ENUM, INVALID_VALUE]);
    gl.not_done("lineWidth");
    gl.not_done("lineWidth");
    assert_eq!(errors(&mut gl), [INVALID_OPERATION]);
}

/// Probe case `state-calls`.
#[test]
fn enable_disable_and_is_enabled() {
    let (mut gl, _) = context();
    for bad in [
        0x1234, 0x0DE1, /* TEXTURE_2D */
        0x8D69, /* PRIMITIVE_RESTART_FIXED_INDEX */
    ] {
        gl.set_capability(bad, true);
        assert_eq!(error(&mut gl), INVALID_ENUM);
    }
    gl.set_capability(0x1234, false);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    assert!(gl.is_enabled(DITHER));
    assert!(!gl.is_enabled(0x8C89)); // RASTERIZER_DISCARD
    assert!(!gl.is_enabled(0x1234));
    assert_eq!(error(&mut gl), INVALID_ENUM);
    gl.set_capability(DEPTH_TEST, true);
    assert!(gl.is_enabled(DEPTH_TEST));
    assert_eq!(gl.parameter(DEPTH_TEST), Param::Bool(true));
    gl.set_capability(DEPTH_TEST, false);
    assert!(!gl.is_enabled(DEPTH_TEST));
    assert_eq!(error(&mut gl), 0);
}

/// WebGL 1 §6.13 and Table 4.2 of OpenGL ES 3.0.6 (probe case
/// `state-calls`).
#[test]
fn blend_func_rules() {
    let (mut gl, _) = context();
    let cases = [
        (0x8001, 0x8003, INVALID_OPERATION), // CONSTANT_COLOR, CONSTANT_ALPHA
        (0x8004, 0x8002, INVALID_OPERATION), // ONE_MINUS_CONSTANT_ALPHA, ONE_MINUS_CONSTANT_COLOR
        (0x8001, 0x8001, 0),
        (1, 0x0308, 0), // SRC_ALPHA_SATURATE as the destination
        (0x0308, 1, 0),
        (0x1234, 1, INVALID_ENUM),
        (1, 0x1234, INVALID_ENUM),
        (0x0302, 0x0303, 0),
    ];
    for (s, d, expected) in cases {
        gl.blend_func(s, d);
        assert_eq!(error(&mut gl), expected, "{s:#x} {d:#x}");
    }
    let blend: Vec<Param> = [0x80C9, 0x80C8, 0x80CB, 0x80CA]
        .iter()
        .map(|&p| gl.parameter(p))
        .collect();
    assert_eq!(blend, [770, 771, 770, 771].map(Param::Int).to_vec());
}

#[test]
fn depth_mask_viewport_and_clear() {
    let (mut gl, recorder) = context();
    gl.depth_mask(false);
    assert_eq!(gl.parameter(0x0B72), Param::Bool(false));
    gl.viewport(0, 0, -1, 5);
    gl.viewport(0, 0, 5, -1);
    assert_eq!(errors(&mut gl), [INVALID_VALUE]);
    assert_eq!(gl.parameter(0x0BA2), Param::Int32Array(vec![0, 0, 64, 64]));
    // A side over MAX_VIEWPORT_DIMS reads clamped (Chromium: to its 8192).
    gl.viewport(-5, -6, 100_000, 100_000);
    assert_eq!(
        gl.parameter(0x0BA2),
        Param::Int32Array(vec![-5, -6, 16384, 16384])
    );
    gl.viewport(i32::MAX, i32::MIN, 10, 10);
    assert_eq!(
        gl.parameter(0x0BA2),
        Param::Int32Array(vec![i32::MAX, i32::MIN, 10, 10])
    );
    gl.clear(0x10);
    gl.clear(0x8000_0000 | 0x4000);
    assert_eq!(errors(&mut gl), [INVALID_VALUE]);
    let before = recorder.borrow().commands.len();
    gl.clear(0);
    assert_eq!(recorder.borrow().commands.len(), before);
    gl.clear(0x4000 | 0x0100 | 0x0400);
    assert_eq!(error(&mut gl), 0);
    assert!(
        recorder
            .borrow()
            .commands
            .last()
            .unwrap()
            .1
            .starts_with("Clear")
    );
}

// ----- Buffers -----

/// Probe case `buffer-calls`: binding, the WebGL buffer types and the
/// targets that step 5a does not record.
#[test]
fn bind_buffer_rules() {
    let (mut gl, _) = context();
    let b = gl.create_buffer().unwrap();
    assert!(!gl.is_buffer(own(&gl, b)));
    assert!(!gl.is_buffer(None));
    gl.bind_buffer(0x1234, own(&gl, b));
    assert_eq!(error(&mut gl), INVALID_ENUM);
    gl.bind_buffer(PIXEL_PACK_BUFFER, None);
    assert_eq!(error(&mut gl), 0);
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, b));
    assert_eq!(error(&mut gl), 0);
    assert!(gl.is_buffer(own(&gl, b)));
    assert_eq!(gl.parameter(0x8894), Param::Object(ObjectKind::Buffer, b));
    // The types: an element array buffer binds nowhere else (except the
    // copy targets), an other-data buffer never to ELEMENT_ARRAY_BUFFER.
    let e = gl.create_buffer().unwrap();
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, e));
    assert_eq!(error(&mut gl), 0);
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, e));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, b));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    assert_eq!(gl.parameter(0x8895), Param::Object(ObjectKind::Buffer, e));
    gl.bind_buffer(COPY_READ_BUFFER, own(&gl, e));
    assert_eq!(
        error(&mut gl),
        0,
        "an element array buffer at a copy target"
    );
    // A buffer of other data binds to the uniform target
    // (`tests_uniform_buffers.rs`) and to a pixel buffer target
    // (`tests_pixel_buffers.rs`).
    gl.bind_buffer(UNIFORM_BUFFER, own(&gl, b));
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.parameter(0x8A28), Param::Object(ObjectKind::Buffer, b));
    gl.bind_buffer(PIXEL_PACK_BUFFER, own(&gl, b));
    assert_eq!(error(&mut gl), 0);
    // Another context's buffer, an invalidated one.
    let foreign = Some(ObjectRef {
        context: gl.key() + 1,
        id: b,
    });
    gl.bind_buffer(ARRAY_BUFFER, foreign);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    assert!(!gl.is_buffer(foreign));
    assert_eq!(error(&mut gl), 0);
    gl.delete_buffer(foreign);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.bind_buffer(ARRAY_BUFFER, Some(ObjectRef { context: 0, id: 0 }));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
}

#[test]
fn delete_buffer_unbinds_and_a_deleted_buffer_does_not_bind() {
    let (mut gl, _) = context();
    let d = gl.create_buffer().unwrap();
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, d));
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Size(8), STATIC_DRAW);
    gl.vertex_attrib_pointer(1, 4, FLOAT, false, 0, 0, false);
    gl.delete_buffer(own(&gl, d));
    assert_eq!(error(&mut gl), 0);
    assert!(!gl.is_buffer(own(&gl, d)));
    assert_eq!(gl.parameter(0x8894), Param::Null);
    assert_eq!(gl.vertex_attrib(1, 0x889F), Param::Null);
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, d));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.delete_buffer(own(&gl, d));
    gl.delete_buffer(None);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(
        gl.buffer_parameter(ARRAY_BUFFER, BUFFER_SIZE),
        Param::Int(0)
    );
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // A buffer that was never bound.
    let u = gl.create_buffer().unwrap();
    gl.delete_buffer(own(&gl, u));
    assert_eq!(error(&mut gl), 0);
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, u));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
}

/// Probe case `buffer-calls`: the sizes and usages that `bufferData` sets
/// and the order of its checks.
#[test]
fn buffer_data_rules() {
    let (mut gl, _) = context();
    let b = gl.create_buffer().unwrap();
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, b));
    let size = |gl: &mut Context| {
        [
            int(&gl.buffer_parameter(ARRAY_BUFFER, BUFFER_SIZE)),
            int(&gl.buffer_parameter(ARRAY_BUFFER, BUFFER_USAGE)),
        ]
    };
    assert_eq!(size(&mut gl), [0, i64::from(STATIC_DRAW)]);
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Size(16), DYNAMIC_DRAW);
    assert_eq!(size(&mut gl), [16, i64::from(DYNAMIC_DRAW)]);
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Bytes(&[0; 8]), STREAM_COPY);
    assert_eq!(size(&mut gl), [8, i64::from(STREAM_COPY)]);
    assert_eq!(error(&mut gl), 0);
    let failing: [(u32, BufferInput<'_>, u32, u32); 9] = [
        (
            ARRAY_BUFFER,
            BufferInput::Size(-1),
            STATIC_DRAW,
            INVALID_VALUE,
        ),
        (ARRAY_BUFFER, BufferInput::Null, STATIC_DRAW, INVALID_VALUE),
        (
            ARRAY_BUFFER,
            BufferInput::OutOfRange,
            STATIC_DRAW,
            INVALID_VALUE,
        ),
        (
            ARRAY_BUFFER,
            BufferInput::Bytes(&[0; 16]),
            0x1234,
            INVALID_ENUM,
        ),
        (0x1234, BufferInput::Size(8), STATIC_DRAW, INVALID_ENUM),
        (0x1234, BufferInput::Size(8), 0x1234, INVALID_ENUM),
        (
            ELEMENT_ARRAY_BUFFER,
            BufferInput::Size(8),
            STATIC_DRAW,
            INVALID_OPERATION,
        ),
        (
            ELEMENT_ARRAY_BUFFER,
            BufferInput::Size(8),
            0x1234,
            INVALID_OPERATION,
        ),
        (ARRAY_BUFFER, BufferInput::Size(-1), 0x1234, INVALID_ENUM),
    ];
    for (target, input, usage, expected) in failing {
        gl.buffer_data(target, input, usage);
        assert_eq!(error(&mut gl), expected, "{target:#x} {input:?} {usage:#x}");
        // A failed call changes nothing.
        assert_eq!(size(&mut gl), [8, i64::from(STREAM_COPY)]);
    }
    gl.buffer_data(COPY_READ_BUFFER, BufferInput::Size(8), STATIC_DRAW);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    assert_eq!(gl.buffer_parameter(ARRAY_BUFFER, 0x1234), Param::Null);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    assert_eq!(gl.buffer_parameter(0x1234, BUFFER_SIZE), Param::Null);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    assert_eq!(
        gl.buffer_parameter(COPY_READ_BUFFER, BUFFER_SIZE),
        Param::Int(0)
    );
    assert_eq!(error(&mut gl), INVALID_OPERATION);
}

/// ADR 0060 section 7: the browser keeps a copy of each element array
/// buffer's data.
#[test]
fn element_array_buffers_keep_a_copy() {
    let (mut gl, _) = context();
    let e = gl.create_buffer().unwrap();
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, e));
    gl.buffer_data(
        ELEMENT_ARRAY_BUFFER,
        BufferInput::Bytes(&[1, 0, 2, 0, 3, 0]),
        STATIC_DRAW,
    );
    assert_eq!(gl.element_data(e), Some(vec![1, 0, 2, 0, 3, 0]));
    gl.buffer_data(ELEMENT_ARRAY_BUFFER, BufferInput::Size(4), STATIC_DRAW);
    assert_eq!(gl.element_data(e), Some(vec![0, 0, 0, 0]));
    let a = gl.create_buffer().unwrap();
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, a));
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Size(4), STATIC_DRAW);
    assert_eq!(gl.element_data(a), None);
    assert_eq!(error(&mut gl), 0);
}

// ----- Vertex attributes -----

/// Probe case `buffer-calls`, `attribs`: the checks of
/// `vertexAttribPointer` and their order.
#[test]
fn vertex_attrib_pointer_rules() {
    let (mut gl, recorder) = context();
    gl.vertex_attrib_pointer(0, 4, FLOAT, false, 0, 0, false);
    assert_eq!(error(&mut gl), 0);
    gl.vertex_attrib_pointer(0, 4, FLOAT, false, 0, 4, false);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // Without a buffer nothing is recorded.
    assert!(
        !recorder
            .borrow()
            .commands
            .iter()
            .any(|c| c.1.starts_with("VertexAttribPointer"))
    );
    let v = gl.create_buffer().unwrap();
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, v));
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Size(64), STATIC_DRAW);
    let cases: [(u32, i32, u32, i32, i64, u32); 22] = [
        (1, 3, FLOAT, 12, 4, 0),
        (0, 0, FLOAT, 0, 0, INVALID_VALUE),
        (0, 5, FLOAT, 0, 0, INVALID_VALUE),
        (0, 4, 0x140C, 0, 0, INVALID_ENUM), // FIXED
        (0, 4, 0x1234, 0, 0, INVALID_ENUM),
        (0, 4, UNSIGNED_BYTE, 256, 0, INVALID_VALUE),
        (0, 4, UNSIGNED_BYTE, 255, 0, 0),
        (0, 4, FLOAT, -1, 0, INVALID_VALUE),
        (0, 4, FLOAT, 0, -4, INVALID_VALUE),
        (0, 4, FLOAT, 2, 0, INVALID_OPERATION),
        (0, 4, FLOAT, 0, 2, INVALID_OPERATION),
        (0, 2, SHORT, 4, 1, INVALID_OPERATION),
        (0, 2, SHORT, 3, 0, INVALID_OPERATION),
        (0, 2, HALF_FLOAT, 4, 2, 0),
        (0, 3, INT_2_10_10_10_REV, 0, 0, INVALID_OPERATION),
        (0, 4, 0x8368, 0, 0, 0), // UNSIGNED_INT_2_10_10_10_REV
        (0, 4, INT_2_10_10_10_REV, 0, 2, INVALID_OPERATION),
        (16, 4, FLOAT, 0, 0, INVALID_VALUE),
        (16, 5, FLOAT, 0, 0, INVALID_VALUE),
        (0, 5, 0x1234, 0, 0, INVALID_ENUM),
        (0, 4, FLOAT, 257, 2, INVALID_VALUE),
        (0, 4, FLOAT, 0, 2_147_483_648, INVALID_OPERATION),
    ];
    for (index, size, kind, stride, offset, expected) in cases {
        gl.vertex_attrib_pointer(index, size, kind, true, stride, offset, false);
        assert_eq!(
            error(&mut gl),
            expected,
            "{index} {size} {kind:#x} {stride} {offset}"
        );
    }
    gl.set_attrib_array(15, true);
    assert_eq!(error(&mut gl), 0);
    gl.set_attrib_array(16, true);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    gl.set_attrib_array(u32::MAX, false);
    assert_eq!(error(&mut gl), INVALID_VALUE);
}

/// Probe case `buffer-calls`, `attribs`: `getVertexAttrib` and
/// `getVertexAttribOffset`.
#[test]
fn vertex_attrib_queries() {
    let (mut gl, _) = context();
    let v = gl.create_buffer().unwrap();
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, v));
    gl.vertex_attrib_pointer(1, 3, FLOAT, true, 12, 4, false);
    gl.set_attrib_array(15, true);
    let names = [0x8622, 0x8623, 0x8624, 0x8625, 0x886A, 0x88FD, 0x88FE];
    let one: Vec<Param> = names.iter().map(|&p| gl.vertex_attrib(1, p)).collect();
    assert_eq!(
        one,
        [
            Param::Bool(false),
            Param::Int(3),
            Param::Int(12),
            Param::Int(i64::from(FLOAT)),
            Param::Bool(true),
            Param::Bool(false),
            Param::Int(0)
        ]
    );
    assert_eq!(
        gl.vertex_attrib(1, 0x889F),
        Param::Object(ObjectKind::Buffer, v)
    );
    assert_eq!(
        gl.vertex_attrib(1, 0x8626),
        Param::Float32Array(vec![0.0, 0.0, 0.0, 1.0])
    );
    let fifteen: Vec<Param> = names[..5]
        .iter()
        .map(|&p| gl.vertex_attrib(15, p))
        .collect();
    assert_eq!(
        fifteen,
        [
            Param::Bool(true),
            Param::Int(4),
            Param::Int(0),
            Param::Int(i64::from(FLOAT)),
            Param::Bool(false)
        ]
    );
    assert_eq!(gl.vertex_attrib(15, 0x889F), Param::Null);
    assert_eq!(gl.vertex_attrib_offset(1, 0x8645), 4);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.vertex_attrib_offset(1, 0x8623), 0);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    assert_eq!(gl.vertex_attrib_offset(16, 0x8645), 0);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    assert_eq!(gl.vertex_attrib(16, 0x8623), Param::Null);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    assert_eq!(gl.vertex_attrib(0, 0x1234), Param::Null);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    assert_eq!(gl.vertex_attrib(0, 0x8645), Param::Null);
    assert_eq!(error(&mut gl), INVALID_ENUM);
}

// ----- Records -----

/// The records of a short sequence: buffers, attributes, state and a
/// clear, in the order of the calls; failed calls record nothing.
#[test]
fn records_of_a_short_sequence() {
    let (mut gl, recorder) = context();
    let b = gl.create_buffer().unwrap();
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, b));
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Bytes(&[1, 2, 3, 4]), STATIC_DRAW);
    gl.vertex_attrib_pointer(0, 1, FLOAT, false, 4, 0, false);
    gl.vertex_attrib_pointer(0, 5, FLOAT, false, 4, 0, false);
    gl.set_attrib_array(0, true);
    gl.set_capability(DEPTH_TEST, true);
    gl.set_capability(BLEND, false);
    gl.blend_func(0x0302, 0x0303);
    gl.depth_mask(false);
    gl.viewport(0, 0, 32, 16);
    gl.clear(0x4100);
    let e = gl.create_buffer().unwrap();
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, e));
    gl.buffer_data(ELEMENT_ARRAY_BUFFER, BufferInput::Size(6), DYNAMIC_DRAW);
    gl.delete_buffer(own(&gl, b));
    let id = recorder.borrow().contexts[0].0;
    assert_eq!(
        recorder.borrow().commands_of(id),
        [
            "CreateBuffer { buffer: 1 }",
            "BindBuffer { target: Array, buffer: Some(1) }",
            "BufferData { target: Array, source: Data(Inline([1, 2, 3, 4])), usage: StaticDraw }",
            "VertexAttribPointer { index: 0, size: 1, kind: Float, normalized: false, stride: 4, offset: 0 }",
            "EnableVertexAttribArray { index: 0 }",
            "Enable { capability: DepthTest }",
            "Disable { capability: Blend }",
            "BlendFunc { source: SrcAlpha, destination: OneMinusSrcAlpha }",
            "DepthMask { write: false }",
            "Viewport { x: 0, y: 0, width: 32, height: 16 }",
            "Clear { mask: 16640 }",
            "CreateBuffer { buffer: 2 }",
            "BindBuffer { target: ElementArray, buffer: Some(2) }",
            "BufferData { target: ElementArray, source: Zeroed(6), usage: DynamicDraw }",
            "DeleteBuffer { buffer: 1 }",
        ]
    );
    assert_eq!(error(&mut gl), INVALID_VALUE);
}

/// Data over 64 KiB goes through the transfer area; a size over 2^31-1
/// is `OUT_OF_MEMORY`.
#[test]
fn large_data_goes_through_the_transfer_area() {
    let (mut gl, recorder) = context();
    let b = gl.create_buffer().unwrap();
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, b));
    let big = vec![7u8; 100_000];
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Bytes(&big), STATIC_DRAW);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(recorder.borrow().transferred, big);
    assert!(
        recorder
            .borrow()
            .commands
            .last()
            .unwrap()
            .1
            .contains("Transfer { offset: 0, len: 100000 }")
    );
    // Over 2^31-1 bytes: OUT_OF_MEMORY (more than 64 MiB goes in parts,
    // `buffers.rs`).
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Size(1 << 31), STATIC_DRAW);
    assert_eq!(error(&mut gl), OUT_OF_MEMORY);
    assert_eq!(
        int(&gl.buffer_parameter(ARRAY_BUFFER, BUFFER_SIZE)),
        100_000
    );
}

// ----- getParameter -----

/// Probe case `parameters` (`SwiftShader`), with swb's limits where
/// Chromium reports its renderer's.
#[test]
fn get_parameter_answers() {
    let (mut gl, _) = context();
    let cases: [(u32, Param); 24] = [
        (0x84E0, Param::Int(0x84C0)),                           // ACTIVE_TEXTURE
        (0x846E, Param::Float32Array(vec![1.0, 1.0])),          // ALIASED_LINE_WIDTH_RANGE
        (0x846D, Param::Float32Array(vec![1.0, 256.0])),        // ALIASED_POINT_SIZE_RANGE
        (0x0D55, Param::Int(8)),                                // ALPHA_BITS
        (0x0C23, Param::Bools(vec![true; 4])),                  // COLOR_WRITEMASK
        (0x86A3, Param::Uint32Array(Vec::new())),               // COMPRESSED_TEXTURE_FORMATS
        (0x0D56, Param::Int(24)),                               // DEPTH_BITS
        (0x0D57, Param::Int(0)),                                // STENCIL_BITS
        (0x80A8, Param::Int(1)),                                // SAMPLE_BUFFERS
        (0x80A9, Param::Int(4)),                                // SAMPLES
        (0x0C10, Param::Int32Array(vec![0, 0, 64, 64])),        // SCISSOR_BOX
        (0x8CA4, Param::Int(4_294_967_295)),                    // STENCIL_BACK_VALUE_MASK
        (0x9243, Param::Int(0x9244)), // UNPACK_COLORSPACE_CONVERSION_WEBGL
        (0x1F00, Param::Text("WebKit")), // VENDOR
        (0x1F01, Param::Text("WebKit WebGL")), // RENDERER
        (0x1F02, Param::Text("WebGL 2.0 (OpenGL ES 3.0 swb)")), // VERSION
        (0x8825, Param::Int(0x0405)), // DRAW_BUFFER0
        (0x8826, Param::Int(0x0405)), // DRAW_BUFFER1
        (0x8F36, Param::Null),        // COPY_READ_BUFFER_BINDING
        (0x8D6B, Param::Int(1_073_741_823)), // MAX_ELEMENT_INDEX
        (0x9247, Param::Int(0)),      // MAX_CLIENT_WAIT_TIMEOUT_WEBGL
        (0x8A31, Param::Int(14 * 16384 + 4096)), // MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS
        (0x0D3A, Param::Int32Array(vec![16384, 16384])), // MAX_VIEWPORT_DIMS
        (
            0x8B8C,
            Param::Text("WebGL GLSL ES 3.00 (OpenGL ES GLSL ES 3.0 swb)"),
        ),
    ];
    for (pname, expected) in cases {
        assert_eq!(gl.parameter(pname), expected, "{pname:#x}");
        assert_eq!(error(&mut gl), 0, "{pname:#x}");
    }
    // Names that WebGL 2 does not have, and DRAW_BUFFER15 past
    // MAX_DRAW_BUFFERS.
    for pname in [
        0x821B,
        0x821C,
        0x821D,
        0x8DFA,
        0x8DF9,
        0x87FE,
        0x8D69,
        0x8D67,
        0x84E2,
        0x1234,
        0x90F3,
        0x8256,
        0x90DD,
        0x0DE1,
        0x8834,
        0x882B,
        ARRAY_BUFFER,
    ] {
        assert_eq!(gl.parameter(pname), Param::Null, "{pname:#x}");
        assert_eq!(error(&mut gl), INVALID_ENUM, "{pname:#x}");
    }
}

/// `antialias: false`, `stencil: true`: the drawing buffer's parameters
/// follow the attributes.
#[test]
fn parameters_follow_the_attributes() {
    let (page, _) = page();
    let attributes = Attributes {
        antialias: false,
        stencil: true,
        alpha: false,
        ..Attributes::default()
    };
    let mut gl = context_on(&page, (10, 20), attributes);
    assert_eq!(gl.parameter(0x80A8), Param::Int(0));
    assert_eq!(gl.parameter(0x80A9), Param::Int(0));
    assert_eq!(gl.parameter(0x0D57), Param::Int(8));
    assert_eq!(gl.parameter(0x0D55), Param::Int(0));
    assert_eq!(gl.parameter(0x0C10), Param::Int32Array(vec![0, 0, 10, 20]));
}

/// The limits of a driver lower swb's caps (ADR 0060 section 6).
#[test]
fn the_driver_lowers_the_limits() {
    let (page, recorder) = page();
    recorder.borrow_mut().ready = Some(Arc::new(Ready {
        limits: vec![
            Limit {
                pname: 0x0D3A,
                values: LimitValues::Integer([4096, 4096]),
            },
            Limit {
                pname: 0x8869,
                values: LimitValues::Integer([8, 0]),
            },
        ],
        ..Ready::default()
    }));
    let mut gl = context_on(&page, (5000, 100), Attributes::default());
    assert_eq!(gl.size(), (4096, 100));
    assert_eq!(gl.parameter(0x0D3A), Param::Int32Array(vec![4096, 4096]));
    gl.set_attrib_array(8, true);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    gl.set_attrib_array(7, true);
    assert_eq!(error(&mut gl), 0);
}

// ----- The rule for members that are not done -----

#[test]
fn a_member_that_is_not_done_sets_invalid_operation_only() {
    let (mut gl, recorder) = context();
    let before = recorder.borrow().commands.len();
    for member in [
        "clearColor",
        "texImage2D",
        "createQuery",
        "getTransformFeedbackVarying",
    ] {
        gl.not_done(member);
        assert_eq!(error(&mut gl), INVALID_OPERATION, "{member}");
    }
    assert_eq!(recorder.borrow().commands.len(), before);
}

// ----- Contexts, sizes and memory -----

/// Probe cases `drawing-buffer-*`: 0 x 0 gives 1 x 1; sides over
/// `MAX_VIEWPORT_DIMS` are clamped; a resize keeps the viewport.
#[test]
fn drawing_buffer_sizes() {
    let (page, recorder) = page();
    let mut gl = context_on(&page, (0, 0), Attributes::default());
    assert_eq!(gl.size(), (1, 1));
    gl.resize((64, 64));
    assert_eq!(gl.size(), (64, 64));
    assert_eq!(gl.parameter(0x0BA2), Param::Int32Array(vec![0, 0, 1, 1]));
    gl.resize((70_000, 10));
    assert_eq!(gl.size(), (16384, 10));
    // The sink gets the last size with the next record: one resize for
    // the two (M23 step 5a4b).
    let id = recorder.borrow().contexts[0].0;
    assert_eq!(recorder.borrow().contexts[0], (id, 1, 1));
    gl.depth_mask(false);
    assert_eq!(recorder.borrow().contexts[0], (id, 16384, 10));
    let big = context_on(&page, (16384, 16384), Attributes::default());
    let (w, h) = big.size();
    // The area (2^25) and then the page's memory (1 GiB at 44 bytes a
    // pixel) scale both sides.
    assert!(u64::from(w) * u64::from(h) * 44 <= PAGE_LIMIT, "{w} x {h}");
    assert!(w == h && w > 4000, "{w} x {h}");
}

#[test]
fn memory_limits_give_out_of_memory() {
    let (page, _) = page();
    let mut gl = context_on(&page, (1, 1), Attributes::default());
    let held = page.bytes();
    let b = gl.create_buffer().unwrap();
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, b));
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Size(600 << 20), STATIC_DRAW);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(page.bytes(), held + (600 << 20));
    let c = gl.create_buffer().unwrap();
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, c));
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Size(600 << 20), STATIC_DRAW);
    assert_eq!(error(&mut gl), OUT_OF_MEMORY);
    assert_eq!(int(&gl.buffer_parameter(ARRAY_BUFFER, BUFFER_SIZE)), 0);
    // A new size of the same buffer replaces its old bytes.
    gl.bind_buffer(ARRAY_BUFFER, own(&gl, b));
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Size(900 << 20), STATIC_DRAW);
    assert_eq!(error(&mut gl), 0);
    gl.delete_buffer(own(&gl, b));
    assert_eq!(page.bytes(), held);
    // An element array buffer counts twice: its copy in the browser.
    let e = gl.create_buffer().unwrap();
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, e));
    gl.buffer_data(
        ELEMENT_ARRAY_BUFFER,
        BufferInput::Size(600 << 20),
        STATIC_DRAW,
    );
    assert_eq!(error(&mut gl), OUT_OF_MEMORY);
    gl.buffer_data(
        ELEMENT_ARRAY_BUFFER,
        BufferInput::Size(400 << 20),
        STATIC_DRAW,
    );
    assert_eq!(error(&mut gl), 0);
    assert_eq!(page.bytes(), held + (800 << 20));
}

#[test]
fn the_host_limit_covers_all_pages() {
    let host = Arc::new(HostBudget::default());
    let (first, _) = page_on(Arc::clone(&host));
    let (second, _) = page_on(Arc::clone(&host));
    let mut a = context_on(&first, (1, 1), Attributes::default());
    let mut b = context_on(&second, (1, 1), Attributes::default());
    for gl in [&mut a, &mut b] {
        let id = gl.create_buffer().unwrap();
        gl.bind_buffer(ARRAY_BUFFER, own(gl, id));
        gl.buffer_data(ARRAY_BUFFER, BufferInput::Size(1000 << 20), STATIC_DRAW);
        assert_eq!(error(gl), 0);
    }
    let mut c = context_on(&first, (1, 1), Attributes::default());
    let id = c.create_buffer().unwrap();
    gl_bind_and_size(&mut c, id, 100 << 20);
    assert_eq!(error(&mut c), OUT_OF_MEMORY);
}

fn gl_bind_and_size(gl: &mut Context, id: u32, size: i64) {
    gl.bind_buffer(ARRAY_BUFFER, own(gl, id));
    gl.buffer_data(ARRAY_BUFFER, BufferInput::Size(size), STATIC_DRAW);
}

/// ADR 0060 section 6, "Contexts": the 17th context of a page loses the
/// oldest; a lost context answers as WebGL 1 §5.14 says.
#[test]
fn the_seventeenth_context_loses_the_oldest() {
    let (page, recorder) = page();
    let mut contexts: Vec<Context> = (0..PAGE_CONTEXTS)
        .map(|_| context_on(&page, (8, 8), Attributes::default()))
        .collect();
    let id = contexts[0].create_buffer().unwrap();
    gl_bind_and_size(&mut contexts[0], id, 1000);
    let mut newest = context_on(&page, (8, 8), Attributes::default());
    let lost = &mut contexts[0];
    assert!(!lost.live());
    assert_eq!(lost.get_error(), CONTEXT_LOST_WEBGL);
    assert_eq!(lost.get_error(), 0);
    assert_eq!(lost.create_buffer(), None);
    assert_eq!(lost.parameter(0x1F00), Param::Null);
    assert!(!lost.is_enabled(DITHER));
    lost.set_capability(0x1234, true);
    lost.not_done("clearColor");
    assert_eq!(lost.get_error(), 0);
    assert!(contexts[1].live() && newest.live());
    let ended = page.end_of_task();
    assert_eq!(ended.len(), 1);
    assert_eq!(recorder.borrow().contexts.len(), PAGE_CONTEXTS);
    drop(contexts);
    page.end_of_task();
    assert_eq!(recorder.borrow().contexts.len(), 1);
}

/// Review finding 1: a lost context holds no element array copy, although
/// script never calls it again.
#[test]
fn lost_contexts_keep_no_element_copies() {
    let (page, _) = page();
    let data = vec![7u8; 1 << 20];
    let mut contexts = Vec::new();
    for _ in 0..40 {
        // Each new context beyond 16 loses the oldest one.
        let mut gl = context_on(&page, (1, 1), Attributes::default());
        let e = gl.create_buffer().unwrap();
        gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, e));
        gl.buffer_data(ELEMENT_ARRAY_BUFFER, BufferInput::Bytes(&data), STATIC_DRAW);
        contexts.push(gl);
    }
    let held: usize = contexts
        .iter()
        .map(|c| {
            c.shared
                .copies
                .borrow()
                .values()
                .map(Vec::len)
                .sum::<usize>()
        })
        .sum();
    assert_eq!(held, PAGE_CONTEXTS * data.len());
    for lost in &contexts[..contexts.len() - PAGE_CONTEXTS] {
        assert!(lost.shared.lost.get());
        assert!(lost.shared.copies.borrow().is_empty());
    }
}

/// Review finding 4d: a `bufferData` that fails on the limit leaves the
/// accounting as it was.
#[test]
fn a_failed_recharge_keeps_the_accounting() {
    let (mut gl, _) = context();
    let e = gl.create_buffer().unwrap();
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, e));
    gl.buffer_data(ELEMENT_ARRAY_BUFFER, BufferInput::Size(1000), STATIC_DRAW);
    let before = (gl.shared.page_bytes.get(), gl.shared.host_bytes.get());
    gl.buffer_data(
        ELEMENT_ARRAY_BUFFER,
        BufferInput::Size(i64::from(i32::MAX)),
        STATIC_DRAW,
    );
    assert_eq!(error(&mut gl), OUT_OF_MEMORY);
    assert_eq!(
        (gl.shared.page_bytes.get(), gl.shared.host_bytes.get()),
        before
    );
    assert_eq!(gl.element_data(e).map(|d| d.len()), Some(1000));
}

/// A full host: a page with a context loses its own oldest one, a page
/// without one gets none.
#[test]
fn a_full_host() {
    let host = Arc::new(HostBudget::default());
    let pages: Vec<_> = (0..3).map(|_| page_on(Arc::clone(&host)).0).collect();
    let mut kept = Vec::new();
    for i in 0..HOST_CONTEXTS as usize {
        kept.push(context_on(&pages[i % 2], (1, 1), Attributes::default()));
    }
    assert!(
        super::create(
            &pages[2],
            Owner::Element(NodeId::DOCUMENT),
            0,
            (1, 1),
            Attributes::default()
        )
        .is_none()
    );
    let mut more = context_on(&pages[0], (1, 1), Attributes::default());
    assert!(!kept[0].live());
    assert!(kept[1].live() && more.live());
    assert_eq!(host.contexts(), HOST_CONTEXTS);
}

#[test]
fn a_failed_creation_gives_no_context() {
    let (page, recorder) = page();
    recorder.borrow_mut().refuse_contexts = true;
    assert!(
        super::create(
            &page,
            Owner::Element(NodeId::DOCUMENT),
            0,
            (8, 8),
            Attributes::default()
        )
        .is_none()
    );
    recorder.borrow_mut().refuse_contexts = false;
    assert!(
        super::create(
            &page,
            Owner::Element(NodeId::DOCUMENT),
            0,
            (8, 8),
            Attributes::default()
        )
        .is_some()
    );
}

/// A record that the sink refuses loses the context.
#[test]
fn a_failing_sink_loses_the_context() {
    #[derive(Default)]
    struct Failing(Recorder);
    impl GpuSink for Failing {
        fn ready(&mut self) -> Result<Option<Arc<Ready>>, swb_gpu_ipc::HostError> {
            self.0.ready()
        }
        fn create_context(
            &mut self,
            attributes: swb_gpu_ipc::ContextAttributes,
            width: u32,
            height: u32,
        ) -> Result<u32, swb_gpu_ipc::HostError> {
            self.0.create_context(attributes, width, height)
        }
        fn resize(&mut self, c: u32, w: u32, h: u32) -> Result<(), swb_gpu_ipc::HostError> {
            self.0.resize(c, w, h)
        }
        fn destroy_context(&mut self, c: u32) -> Result<(), swb_gpu_ipc::HostError> {
            self.0.destroy_context(c)
        }
        fn record(
            &mut self,
            _context: u32,
            _command: &swb_gpu_ipc::Command<'_>,
        ) -> Result<(), swb_gpu_ipc::HostError> {
            Err(swb_gpu_ipc::HostError::ProcessEnded)
        }
        fn transfer(
            &mut self,
            bytes: &[u8],
        ) -> Result<swb_gpu_ipc::Data<'static>, swb_gpu_ipc::HostError> {
            self.0.transfer(bytes)
        }
        fn flush(&mut self) -> Result<(), swb_gpu_ipc::HostError> {
            self.0.flush()
        }
        fn is_lost(&self, c: u32) -> bool {
            self.0.is_lost(c)
        }
    }
    let sink: Rc<RefCell<dyn GpuSink>> = Rc::new(RefCell::new(Failing::default()));
    let page = Rc::new(PageGl::new(sink, Arc::new(HostBudget::default())));
    let mut gl = context_on(&page, (8, 8), Attributes::default());
    gl.set_capability(DEPTH_TEST, true);
    assert!(!gl.live());
    assert_eq!(gl.get_error(), CONTEXT_LOST_WEBGL);
    assert_eq!(page.end_of_task().len(), 1);
}

/// The object cap (ADR 0060 section 6): past it, `OUT_OF_MEMORY` and an
/// invalidated object.
#[test]
fn the_buffer_cap() {
    let (mut gl, _) = context();
    for _ in 0..super::context::MAX_BUFFERS {
        assert!(gl.create_buffer().is_some());
    }
    assert_eq!(gl.create_buffer(), None);
    assert_eq!(error(&mut gl), OUT_OF_MEMORY);
}
