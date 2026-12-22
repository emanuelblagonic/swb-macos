//! The validation of step 5a3b against a [`Recorder`](super::sink::Recorder):
//! the records of shaders, programs, uniforms, textures, framebuffers and
//! draws, the memory accounting, the path of a program that the driver
//! rejected, and the rules that the probe cases do not reach (the error
//! codes of the probe cases are compared with Chromium's in
//! `tests/webgl.rs`).

#![allow(clippy::unwrap_used, reason = "tests")]

use super::context::{BufferInput, Context, ObjectKind, Param};
use super::page::PAGE_LIMIT;
use super::programs::REJECTED_LOG;
use super::tests::{context, error, errors, own};
use super::uniforms::{Form, UniformData};
use super::uploads::{PixelSource, Region};

const INVALID_OPERATION: u32 = 0x0502;
const OUT_OF_MEMORY: u32 = 0x0505;
const INVALID_FRAMEBUFFER_OPERATION: u32 = 0x0506;

const VERTEX_SHADER: u32 = 0x8B31;
const FRAGMENT_SHADER: u32 = 0x8B30;
const LINK_STATUS: u32 = 0x8B82;
const TRIANGLES: u32 = 4;
const UNSIGNED_SHORT: u32 = 0x1403;
const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
const STATIC_DRAW: u32 = 0x88E4;
const TEXTURE_2D: u32 = 0x0DE1;
const TEXTURE_2D_ARRAY: u32 = 0x8C1A;
const RGBA8: u32 = 0x8058;
const RGBA: u32 = 0x1908;
const UNSIGNED_BYTE: u32 = 0x1401;
const DEPTH_COMPONENT24: u32 = 0x81A6;
const FRAMEBUFFER: u32 = 0x8D40;
const DEPTH_ATTACHMENT: u32 = 0x8D00;

pub(super) const VS: &str = "#version 300 es\nin vec4 a;\nuniform float list[3];\nuniform vec2 pair;\nvoid main() { gl_Position = a * list[2] + vec4(pair, 0.0, 0.0); }\n";
pub(super) const FS: &str =
    "#version 300 es\nprecision mediump float;\nout vec4 o;\nvoid main() { o = vec4(1.0); }\n";

/// A compiled shader of `kind`.
fn shader(gl: &mut Context, kind: u32, source: &str) -> u32 {
    let id = gl.create_shader(kind).unwrap().unwrap();
    gl.shader_source(own(gl, id).unwrap(), source.to_owned());
    gl.compile_shader(own(gl, id).unwrap());
    id
}

/// A program of `vs` and `fs`, linked.
pub(super) fn program(gl: &mut Context, vs: &str, fs: &str) -> u32 {
    let v = shader(gl, VERTEX_SHADER, vs);
    let f = shader(gl, FRAGMENT_SHADER, fs);
    let p = gl.create_program().unwrap();
    gl.attach_shader(own(gl, p).unwrap(), own(gl, v).unwrap());
    gl.attach_shader(own(gl, p).unwrap(), own(gl, f).unwrap());
    gl.link_program(own(gl, p).unwrap());
    p
}

fn records(recorder: &std::cell::RefCell<super::sink::Recorder>, from: usize) -> Vec<String> {
    recorder.borrow().commands[from..]
        .iter()
        .map(|(_, text)| text.clone())
        .collect()
}

/// The records of a link: the emitted text of both shaders (not the
/// page's), then the link with the uniform list; a failed link records
/// nothing.
#[test]
fn a_link_records_the_emitted_shaders() {
    let (mut gl, recorder) = context();
    let p = program(&mut gl, VS, FS);
    assert_eq!(error(&mut gl), 0);
    let all = records(&recorder, 0);
    let compiles: Vec<&String> = all
        .iter()
        .filter(|r| r.starts_with("CompileShader"))
        .collect();
    assert_eq!(compiles.len(), 2, "{all:?}");
    assert!(all.last().unwrap().starts_with("LinkProgram"));
    // The records carry the emitted text, with the page's uniform names
    // renamed (`_upair`), not the page's source (ADR 0061 section 5).
    let bytes = |b: &[u8]| {
        let list = format!("{b:?}");
        list[1..list.len() - 1].to_owned()
    };
    assert!(compiles[0].contains(&bytes(b"_upair")), "{}", compiles[0]);
    assert!(!compiles[0].contains(&bytes(VS.as_bytes())));
    assert_eq!(
        gl.program_parameter(own(&gl, p).unwrap(), LINK_STATUS),
        Param::Bool(true)
    );
    let before = recorder.borrow().commands.len();
    let bad = program(&mut gl, VS, "#version 300 es\nvoid main() { x; }\n");
    assert_eq!(
        gl.program_parameter(own(&gl, bad).unwrap(), LINK_STATUS),
        Param::Bool(false)
    );
    let after: Vec<String> = records(&recorder, before);
    assert!(
        !after
            .iter()
            .any(|r| r.starts_with("LinkProgram") || r.starts_with("CompileShader")),
        "{after:?}"
    );
}

/// A shader deleted while attached ends (with its record) when it is
/// detached; a program deleted while in use ends when another is used.
#[test]
fn deletes_wait_for_their_users() {
    let (mut gl, recorder) = context();
    let p = program(&mut gl, VS, FS);
    let v = 1; // the first shader
    gl.use_program(own(&gl, p));
    let before = recorder.borrow().commands.len();
    gl.delete_shader(own(&gl, v));
    gl.delete_program(own(&gl, p));
    assert!(gl.is_shader(own(&gl, v)));
    assert!(gl.is_program(own(&gl, p)));
    assert_eq!(records(&recorder, before), Vec::<String>::new());
    gl.use_program(None);
    let after = records(&recorder, before);
    assert_eq!(after[0], "UseProgram { program: None }");
    assert!(after.contains(&format!("DeleteProgram {{ program: {p} }}")));
    assert!(after.contains(&format!("DeleteShader {{ shader: {v} }}")));
    assert!(!gl.is_shader(own(&gl, v)));
    assert!(!gl.is_program(own(&gl, p)));
    assert_eq!(error(&mut gl), 0);
}

/// The location of a `Uniform` record is the element's place in the list
/// of the link: `list` has 3 elements, so `pair` is 3; values past the end
/// of an array are dropped.
#[test]
fn uniform_records_use_the_element_places() {
    let (mut gl, recorder) = context();
    let p = program(&mut gl, VS, FS);
    gl.use_program(own(&gl, p));
    let pair = gl.uniform_location(own(&gl, p).unwrap(), "pair");
    let list1 = gl.uniform_location(own(&gl, p).unwrap(), "list[1]");
    let before = recorder.borrow().commands.len();
    gl.uniform(
        pair,
        Form::Vector(2),
        Some(UniformData::Float(vec![1.0, 2.0])),
    );
    gl.uniform(
        list1,
        Form::Vector(1),
        Some(UniformData::Float(vec![5.0, 6.0, 7.0])),
    );
    assert_eq!(error(&mut gl), 0);
    assert_eq!(
        records(&recorder, before),
        [
            "Uniform { location: 3, values: Float { components: 2, values: [1.0, 2.0] } }",
            "Uniform { location: 1, values: Float { components: 1, values: [5.0, 6.0] } }",
        ]
    );
    assert_eq!(
        gl.get_uniform(own(&gl, p).unwrap(), list1.unwrap()),
        Param::Float(5.0)
    );
}

/// ADR 0060 section 3: a program that the driver rejected counts as not
/// linked, with swb's log, and draws with it fail.
#[test]
fn a_program_that_the_driver_rejected() {
    let (mut gl, _) = context();
    let p = program(&mut gl, VS, FS);
    gl.use_program(own(&gl, p));
    gl.draw_arrays(TRIANGLES, 0, 3);
    assert_eq!(error(&mut gl), 0);
    gl.program_failed(p, "vertex shader: bad", "link: bad");
    assert_eq!(
        gl.program_parameter(own(&gl, p).unwrap(), LINK_STATUS),
        Param::Bool(false)
    );
    assert_eq!(
        gl.program_info_log(own(&gl, p).unwrap()).as_deref(),
        Some(REJECTED_LOG)
    );
    gl.draw_arrays(TRIANGLES, 0, 3);
    gl.use_program(own(&gl, p));
    assert_eq!(errors(&mut gl), [INVALID_OPERATION]);
    assert_eq!(gl.uniform_location(own(&gl, p).unwrap(), "pair"), None);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
}

/// Texture memory (ADR 0060 section 6): the storage's bytes are charged and
/// given back at the delete; past the page's limit, `OUT_OF_MEMORY`.
#[test]
fn texture_memory_is_counted() {
    let (mut gl, _) = context();
    let start = gl.page.bytes();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    gl.tex_storage_2d(TEXTURE_2D, 1, DEPTH_COMPONENT24, 2048, 2048);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.page.bytes() - start, 2048 * 2048 * 4);
    let a = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D_ARRAY, own(&gl, a));
    // Levels of 16 x 16 x 23: 256 + 64 + 16 + 4 + 1 texels a layer.
    gl.tex_storage_3d(TEXTURE_2D_ARRAY, 5, RGBA8, [16, 16, 23]);
    assert_eq!(gl.page.bytes() - start, 2048 * 2048 * 4 + 341 * 23 * 4);
    gl.delete_texture(own(&gl, t));
    gl.delete_texture(own(&gl, a));
    assert_eq!(gl.page.bytes(), start);
    let big = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D_ARRAY, own(&gl, big));
    let layers = i32::try_from(PAGE_LIMIT / (2048 * 2048 * 16) + 1).unwrap();
    gl.tex_storage_3d(TEXTURE_2D_ARRAY, 1, 0x8814, [2048, 2048, layers]); // RGBA32F
    assert_eq!(error(&mut gl), OUT_OF_MEMORY);
}

/// The pixels of a canvas go to the GPU process packed tightly, whatever
/// the unpack parameters were for views.
#[test]
fn an_image_upload_is_packed_tightly() {
    let (mut gl, recorder) = context();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D_ARRAY, own(&gl, t));
    gl.tex_storage_3d(TEXTURE_2D_ARRAY, 1, RGBA8, [2, 2, 2]);
    gl.pixel_store(0x0CF5, 8); // UNPACK_ALIGNMENT
    let before = recorder.borrow().commands.len();
    let region = Region {
        level: 0,
        offset: [0, 0, 1],
        size: [2, 1, 1],
    };
    let image = PixelSource::Image {
        width: 2,
        height: 2,
        window: [0, 0, 2, 2],
        rgba: (0..16).collect(),
    };
    gl.tex_sub_image(TEXTURE_2D_ARRAY, region, (RGBA, UNSIGNED_BYTE), true, image);
    assert_eq!(error(&mut gl), 0);
    let record = records(&recorder, before).pop().unwrap();
    assert!(record.contains("alignment: 1"), "{record}");
    assert!(
        record.contains("Inline([0, 1, 2, 3, 4, 5, 6, 7])"),
        "{record}"
    );
    // A view is too short for the alignment of 8: rows of 8 bytes, the
    // last row not padded, 8 + 8 bytes for two rows.
    let view = PixelSource::View {
        bytes: &[0; 15],
        element: Some("Uint8"),
    };
    let rows = Region {
        level: 0,
        offset: [0, 0, 0],
        size: [2, 2, 1],
    };
    gl.tex_sub_image(TEXTURE_2D_ARRAY, rows, (RGBA, UNSIGNED_BYTE), true, view);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
}

/// The index range check reads the copy of the element array buffer, and
/// a new `bufferData` clears its cache.
#[test]
fn index_checks_follow_the_buffer_data() {
    let (mut gl, _) = context();
    let p = program(&mut gl, VS, FS);
    gl.use_program(own(&gl, p));
    let b = gl.create_buffer().unwrap();
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, b));
    let data: Vec<u8> = [0u16, 1, 2].iter().flat_map(|v| v.to_le_bytes()).collect();
    gl.buffer_data(ELEMENT_ARRAY_BUFFER, BufferInput::Bytes(&data), STATIC_DRAW);
    gl.draw_elements(TRIANGLES, 3, UNSIGNED_SHORT, 0);
    assert_eq!(error(&mut gl), 0);
    // An index above MAX_ELEMENT_INDEX (2^30 - 1) in the same range.
    let data: Vec<u8> = [0u32, 1, 1 << 30]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    gl.buffer_data(ELEMENT_ARRAY_BUFFER, BufferInput::Bytes(&data), STATIC_DRAW);
    gl.draw_elements(TRIANGLES, 3, 0x1405, 0); // UNSIGNED_INT
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.draw_elements(TRIANGLES, 2, 0x1405, 0);
    gl.draw_elements(TRIANGLES, 3, UNSIGNED_SHORT, 0);
    assert_eq!(error(&mut gl), 0);
}

/// The shadow pass of the voxel page: a depth texture in a framebuffer with
/// no color buffers is complete; a framebuffer without an attachment makes
/// the draws and `clear` fail.
#[test]
fn a_depth_only_framebuffer_is_complete() {
    let (mut gl, _) = context();
    let p = program(&mut gl, VS, FS);
    gl.use_program(own(&gl, p));
    let empty = gl.create_framebuffer().unwrap();
    gl.bind_framebuffer(FRAMEBUFFER, own(&gl, empty));
    gl.clear(0x0100);
    gl.draw_arrays(TRIANGLES, 0, 3);
    assert_eq!(errors(&mut gl), [INVALID_FRAMEBUFFER_OPERATION]);
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    gl.tex_storage_2d(TEXTURE_2D, 1, DEPTH_COMPONENT24, 64, 64);
    gl.framebuffer_texture_2d(FRAMEBUFFER, DEPTH_ATTACHMENT, TEXTURE_2D, own(&gl, t), 0);
    gl.draw_buffers(&[0]);
    gl.read_buffer(0);
    assert_eq!(gl.check_framebuffer_status(FRAMEBUFFER), 0x8CD5);
    gl.clear(0x0100);
    gl.draw_arrays(TRIANGLES, 0, 3);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(
        gl.parameter(0x8CA6), // FRAMEBUFFER_BINDING
        Param::Object(ObjectKind::Framebuffer, empty)
    );
    assert_eq!(gl.parameter(0x8825), Param::Int(0)); // DRAW_BUFFER0: NONE
    // The texture that the framebuffer samples is a feedback loop only
    // when a sampler of the program uses it: this program has none.
    gl.delete_framebuffer(own(&gl, empty));
    assert_eq!(gl.parameter(0x8CA6), Param::Null);
}

/// The byte cap of retained shader sources (ADR 0060 section 6).
#[test]
fn shader_sources_have_a_byte_cap() {
    let (mut gl, _) = context();
    let s = gl.create_shader(VERTEX_SHADER).unwrap().unwrap();
    gl.shader_source(own(&gl, s).unwrap(), "x".repeat(40 << 20));
    let t = gl.create_shader(VERTEX_SHADER).unwrap().unwrap();
    gl.shader_source(own(&gl, t).unwrap(), "y".repeat(30 << 20));
    assert_eq!(error(&mut gl), OUT_OF_MEMORY);
    assert_eq!(
        gl.shader_source_text(own(&gl, t).unwrap()).as_deref(),
        Some("")
    );
    // Replacing a source gives the old bytes back.
    gl.shader_source(own(&gl, s).unwrap(), String::new());
    gl.shader_source(own(&gl, t).unwrap(), "y".repeat(30 << 20));
    assert_eq!(error(&mut gl), 0);
}

/// A lost context: the calls do nothing, `create*` give invalidated
/// objects, the queries their defaults.
#[test]
fn calls_on_a_lost_context() {
    let (mut gl, recorder) = context();
    let p = program(&mut gl, VS, FS);
    gl.page.lose(&gl.shared);
    let before = recorder.borrow().commands.len();
    assert_eq!(gl.create_shader(VERTEX_SHADER), Ok(None));
    assert_eq!(gl.create_program(), None);
    assert_eq!(gl.create_texture(), None);
    assert_eq!(gl.attrib_location(own(&gl, p).unwrap(), "a"), -1);
    assert_eq!(gl.check_framebuffer_status(FRAMEBUFFER), 0x8CDD);
    gl.draw_arrays(TRIANGLES, 0, 3);
    gl.uniform(None, Form::Vector(1), Some(UniformData::Int(vec![1])));
    assert_eq!(gl.get_error(), super::errors::CONTEXT_LOST_WEBGL);
    assert_eq!(gl.get_error(), 0);
    assert_eq!(recorder.borrow().commands.len(), before);
}

/// The feedback loop reads only the base level with a min filter that has
/// no mipmaps (OpenGL ES 3.0.6 §3.8.13; Chromium, measured: probe case
/// `feedback-filter`).
#[test]
fn a_feedback_loop_follows_the_min_filter() {
    const FS_SAMPLER: &str = "#version 300 es\nprecision mediump float;\nuniform sampler2D s;\nout vec4 o;\nvoid main() { o = texture(s, vec2(0.0)); }\n";
    const MIN_FILTER: u32 = 0x2801;
    const COLOR_ATTACHMENT0: u32 = 0x8CE0;
    let (mut gl, _) = context();
    let p = program(&mut gl, VS, FS_SAMPLER);
    gl.use_program(own(&gl, p));
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    gl.tex_storage_2d(TEXTURE_2D, 4, RGBA8, 64, 64);
    let f = gl.create_framebuffer().unwrap();
    gl.bind_framebuffer(FRAMEBUFFER, own(&gl, f));
    gl.framebuffer_texture_2d(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, own(&gl, t), 1);
    assert_eq!(gl.check_framebuffer_status(FRAMEBUFFER), 0x8CD5);
    assert_eq!(error(&mut gl), 0);
    for (filter, loops) in [
        (0x2601, false), // LINEAR
        (0x2600, false), // NEAREST
        (0x2700, true),  // NEAREST_MIPMAP_NEAREST
        (0x2703, true),  // LINEAR_MIPMAP_LINEAR
    ] {
        gl.tex_parameter(TEXTURE_2D, MIN_FILTER, f64::from(filter), false);
        gl.draw_arrays(TRIANGLES, 0, 3);
        let want = if loops { INVALID_OPERATION } else { 0 };
        assert_eq!(error(&mut gl), want, "filter {filter:#x}");
    }
}

/// `texParameterf` with a NaN LOD answers NaN (Chromium, measured: probe
/// case `sampler-calls`) and records 0, a finite value.
#[test]
fn a_nan_lod_is_kept_and_recorded_as_zero() {
    const MIN_LOD: u32 = 0x813A;
    let (mut gl, recorder) = context();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    gl.tex_parameter(TEXTURE_2D, MIN_LOD, f64::NAN, true);
    assert!(matches!(gl.tex_parameter_value(TEXTURE_2D, MIN_LOD), Param::Float(v) if v.is_nan()));
    let last = recorder.borrow().commands.last().cloned().unwrap().1;
    assert!(
        last.contains("TexParameterFloat") && last.contains("value: 0.0"),
        "{last}"
    );
    gl.tex_parameter(TEXTURE_2D, MIN_LOD, 2.5, true);
    assert_eq!(
        gl.tex_parameter_value(TEXTURE_2D, MIN_LOD),
        Param::Float(2.5)
    );
}

/// A link whose uniform list the GPU process would refuse fails with a
/// log (4096 names at most; the uniform vector limits let scalars pack
/// past it).
#[test]
fn a_link_with_too_many_uniforms_fails() {
    let declare = |prefix: &str, n: usize| {
        (0..n)
            .map(|i| format!("uniform float {prefix}{i};\n"))
            .collect::<Vec<_>>()
            .concat()
    };
    let sum = |prefix: &str, n: usize| {
        (0..n)
            .map(|i| format!("{prefix}{i}"))
            .collect::<Vec<_>>()
            .join(" + ")
    };
    let link = |gl: &mut Context, n: usize| {
        let vs = format!(
            "#version 300 es\nin vec4 a;\n{}void main() {{ gl_Position = a * ({}); }}\n",
            declare("v", n),
            sum("v", n)
        );
        let fs = format!(
            "#version 300 es\nprecision mediump float;\n{}out vec4 o;\nvoid main() {{ o = vec4({}); }}\n",
            declare("f", n),
            sum("f", n)
        );
        program(gl, &vs, &fs)
    };
    let (mut gl, _) = context();
    let ok = link(&mut gl, 2048);
    let status = gl.program_parameter(own(&gl, ok).unwrap(), LINK_STATUS);
    assert_eq!(status, Param::Bool(true));
    let many = link(&mut gl, 2049);
    let status = gl.program_parameter(own(&gl, many).unwrap(), LINK_STATUS);
    assert_eq!(status, Param::Bool(false));
    let log = gl.program_info_log(own(&gl, many).unwrap()).unwrap();
    assert!(log.contains("too many uniforms"), "{log}");
}
