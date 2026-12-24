//! The WebGL 1 context through scripts (ADR 0180 section 6): the cases
//! `webgl1-*` of `tools/probes/webgl-shaders.json` run in swb with a
//! [`Recorder`] as the GPU process, against the answers of Chrome 159
//! (`tests/webgl/chrome159-webgl1.json`). The places where swb departs are
//! listed with their reason; a departure that agrees with Chrome now fails
//! the test (the list is out of date). The rows that need pixels of the
//! GPU process are in `crates/swb/tests/gpu_process_webgl1.rs`.

#![cfg(feature = "webgl")]
#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use serde_json::Value;
use swb_web::{ClockMode, GpuSink, HostBudget, Recorder, ScriptRuntime};

use common::{TestDocument, answer, load_with};

/// The answers of Chrome, by case: one value for each row of the case.
fn chrome(name: &str) -> Vec<Value> {
    let text = include_str!("webgl/chrome159-webgl1.json");
    let all: Value = serde_json::from_str(text).unwrap();
    all["answers"][name].as_array().unwrap().clone()
}

/// The page and the rows (scripts) of a probe case.
fn probe_case(name: &str) -> (String, Vec<String>) {
    let text = include_str!("../../../tools/probes/webgl-shaders.json");
    let probe: Value = serde_json::from_str(text).unwrap();
    let cases = probe["cases"].as_array().unwrap();
    let case = cases.iter().find(|c| c["name"] == name).unwrap();
    let rows = case["measure"].as_array().unwrap();
    (
        case["html"].as_str().unwrap().to_owned(),
        rows.iter()
            .map(|row| row["js"].as_str().unwrap().to_owned())
            .collect(),
    )
}

/// A runtime of `html` whose contexts record into a new recorder.
fn runtime(html: &str) -> ScriptRuntime {
    recorded(html).0
}

/// As [`runtime`], with the recorder.
fn recorded(html: &str) -> (ScriptRuntime, Rc<RefCell<Recorder>>) {
    let mut doc = TestDocument::parsing(html);
    doc.canvases = Some(swb_canvas::DocumentCanvasState::default());
    let mut rt = load_with(doc, false, ClockMode::Virtual);
    let recorder = Rc::new(RefCell::new(Recorder::default()));
    let sink: Rc<RefCell<dyn GpuSink>> = recorder.clone();
    rt.set_webgl_sink(sink, Arc::new(HostBudget::default()));
    (rt, recorder)
}

/// Statements that leave a mark in the records.
const MARK: &str = "gl.depthMask(false); gl.depthMask(true); ";

/// The records that the GPU process gets for `script` (statements that use
/// the context `gl` of the version `version`), in the parts between its
/// marks ([`MARK`]); a part without a record is left out.
fn records_of(version: &str, script: &str) -> Vec<Vec<String>> {
    let (mut rt, recorder) = recorded("<!DOCTYPE html><canvas id=c width=8 height=8></canvas>");
    let js = format!(
        "setTimeout(() => {{ const gl = document.getElementById('c').getContext('{version}'); {script} }}, 0); 1"
    );
    answer(&mut rt, &js);
    rt.run_due_tasks(std::time::Duration::from_secs(5));
    let recorder = recorder.borrow();
    let all: Vec<String> = recorder.commands.iter().map(|(_, t)| t.clone()).collect();
    all.split(|record| record.starts_with("DepthMask"))
        .filter(|part| !part.is_empty())
        .map(<[String]>::to_vec)
        .collect()
}

/// The name of a step row (`[text, value, error]`) for the path, cut.
fn step_name(row: &Value) -> Option<String> {
    let text = row.as_array()?.first()?.as_str()?;
    Some(text.chars().take(60).collect())
}

/// The places of `actual` and `expected` that differ, by path. A row of
/// steps is named by its index and the start of its script.
fn differences(path: &str, actual: &Value, expected: &Value, out: &mut Vec<String>) {
    match (actual, expected) {
        (Value::Object(a), Value::Object(e)) => {
            for (key, value) in e {
                let sub = format!("{path}.{key}");
                match a.get(key) {
                    Some(other) => differences(&sub, other, value, out),
                    None => out.push(format!("{sub}: missing")),
                }
            }
            for key in a.keys().filter(|k| !e.contains_key(*k)) {
                out.push(format!("{path}.{key}: not in Chrome's answer"));
            }
        }
        (Value::Array(a), Value::Array(e)) if a.len() == e.len() => {
            for (i, (a, e)) in a.iter().zip(e).enumerate() {
                differences(&format!("{path}.{i}"), a, e, out);
            }
        }
        (Value::Number(a), Value::Number(e)) if a.as_f64() == e.as_f64() => {}
        _ if actual == expected => {}
        _ => {
            let name = step_name(actual).map_or(String::new(), |n| format!(" ({n})"));
            out.push(format!("{path}{name}: swb {actual}, Chrome {expected}"));
        }
    }
}

/// What a case leaves out or answers in its own way.
#[derive(Default)]
struct Notes {
    /// Places (paths from the case: row, then keys) that need the GPU
    /// process (pixels, the driver's limits): not compared.
    ignored: Vec<String>,
    /// Places where swb differs on purpose: swb's value and the reason.
    departures: Vec<(String, String, &'static str)>,
}

impl Notes {
    fn ignore(mut self, path: &str) -> Notes {
        self.ignored.push(path.to_owned());
        self
    }

    fn depart(mut self, path: &str, swb: &str, why: &'static str) -> Notes {
        self.departures.push((path.to_owned(), swb.to_owned(), why));
        self
    }
}

fn pointer(path: &str) -> String {
    format!("/{}", path.replace('.', "/"))
}

/// Runs the case `name` in swb and compares it with Chrome's answers,
/// which `prepare` changed first (lists where swb has other entries).
fn check_case(name: &str, notes: &Notes, prepare: &dyn Fn(&mut Value)) {
    let (html, rows) = probe_case(name);
    let mut rt = runtime(&html);
    let mut expected = Value::Array(chrome(name));
    assert_eq!(rows.len(), expected.as_array().unwrap().len(), "{name}");
    let mut actual = Value::Array(rows.iter().map(|js| answer(&mut rt, js)).collect());
    for path in &notes.ignored {
        for value in [&mut actual, &mut expected] {
            *value
                .pointer_mut(&pointer(path))
                .unwrap_or_else(|| panic!("{name}: no place {path}")) = Value::Null;
        }
    }
    prepare(&mut expected);
    for (path, swb, why) in &notes.departures {
        let slot = expected
            .pointer_mut(&pointer(path))
            .unwrap_or_else(|| panic!("{name}: no place {path}"));
        let value: Value = serde_json::from_str(swb).unwrap();
        assert_ne!(
            *slot, value,
            "{name}.{path}: the departure ({why}) agrees with Chrome now"
        );
        *slot = value;
    }
    let mut out = Vec::new();
    differences(name, &actual, &expected, &mut out);
    assert!(out.is_empty(), "{}", out.join("\n"));
}

/// The 11 extensions of swb's WebGL 1 context (ADR 0180 section 6), in the
/// order of `getSupportedExtensions`, with the class names of Chrome.
const EXTENSIONS: [(&str, &str); 11] = [
    ("ANGLE_instanced_arrays", "ANGLEInstancedArrays"),
    ("EXT_blend_minmax", "EXTBlendMinMax"),
    ("EXT_frag_depth", "EXTFragDepth"),
    ("EXT_shader_texture_lod", "EXTShaderTextureLOD"),
    ("EXT_sRGB", "EXTsRGB"),
    ("OES_element_index_uint", "OESElementIndexUint"),
    ("OES_fbo_render_mipmap", "OESFboRenderMipmap"),
    ("OES_standard_derivatives", "OESStandardDerivatives"),
    ("OES_vertex_array_object", "OESVertexArrayObject"),
    ("WEBGL_depth_texture", "WebGLDepthTexture"),
    ("WEBGL_draw_buffers", "WebGLDrawBuffers"),
];

const LIMIT: &str = "a limit of swb";

/// The interface: `WebGLRenderingContext` with the members of the
/// specification, one object for `webgl` and `experimental-webgl`.
#[test]
fn the_context_and_its_interface() {
    check_case("webgl1-context", &Notes::default(), &|expected| {
        // A method of Chrome that the specification does not have.
        let methods = expected[0]["methods"].as_array_mut().unwrap();
        let before = methods.len();
        methods.retain(|m| m != "texElementSubImage2D");
        assert_eq!(methods.len() + 1, before);
        // Chrome has 39 extensions; swb has those whose features its
        // WebGL 2 context has.
        let extensions = expected[0]["extensions"].as_array().unwrap();
        for (name, _) in EXTENSIONS {
            assert!(extensions.iter().any(|e| e == name), "{name}");
        }
        expected[0]["extensions"] = EXTENSIONS.iter().map(|(name, _)| *name).collect();
    });
}

/// `getParameter`: the names of WebGL 1 only, its strings, the names of
/// the extensions after `getExtension`.
#[test]
fn parameters() {
    let notes = Notes::default()
        // The precisions and the texture units of the GPU process.
        .ignore("0.precision")
        .ignore("0.valid.40.1")
        .ignore("0.valid.44.1")
        .depart("0.valid.2.1.1", "256", LIMIT)
        .depart("0.valid.36.1", "64", LIMIT)
        .depart("0.valid.42.1", "31", LIMIT)
        .depart("0.moreExt.0.1", "6", LIMIT)
        .depart("0.moreExt.1.1", "6", LIMIT)
        .depart(
            "0.valid.62.1",
            "\"WebGL GLSL ES 1.0 (OpenGL ES GLSL ES 1.0 swb)\"",
            "the name of the browser",
        )
        .depart(
            "0.valid.88.1",
            "\"WebGL 1.0 (OpenGL ES 2.0 swb)\"",
            "the name of the browser",
        );
    check_case("webgl1-parameters", &notes, &|_| {});
}

/// The values that only WebGL 2 has are `INVALID_ENUM` (or
/// `INVALID_VALUE`, `INVALID_OPERATION`) at each member.
#[test]
fn enums_that_only_webgl_2_has() {
    let quirk = "Chrome keeps the size and type of a vertexAttribPointer call that failed";
    let notes = Notes::default()
        .depart("0.96.2", "0", LIMIT)
        .depart("0.124.1", "4", quirk)
        .depart("0.125.1", "5120", quirk);
    check_case("webgl1-enums", &notes, &|_| {});
}

/// `texImage2D`: the unsized formats, with the formats of
/// `WEBGL_depth_texture` and `EXT_sRGB` after `getExtension`.
#[test]
fn tex_image_formats() {
    check_case("webgl1-teximage", &Notes::default(), &|_| {});
}

/// Levels and mipmaps of textures whose sides are no powers of two,
/// `texSubImage2D`, depth textures.
#[test]
fn texture_rules() {
    let notes = Notes::default().depart(
        "0.44.2",
        "1282",
        "the format of a sub-image is the image's (OpenGL ES 2.0.25 §3.7.2), as in Chrome from an ImageData; Chrome converts from a canvas",
    );
    check_case("webgl1-textures", &notes, &|_| {});
}

/// The three depth and stencil attachment points, the completeness rules
/// and the queries.
#[test]
fn framebuffer_rules() {
    check_case("webgl1-framebuffers", &Notes::default(), &|_| {});
}

/// The extension objects and what each one turns on.
#[test]
fn extensions() {
    let mut notes = Notes::default()
        .depart("2.6.1", "6", LIMIT)
        .depart("2.7.1", "6", LIMIT)
        .depart("2.35.2", "1280", LIMIT)
        .depart(
            "3.8.1",
            "\"ERROR: 0:1: '' : unsupported shader version 300\\n\\u0000\"",
            "the log has the first error and ends with NUL (ADR 0061 section 6)",
        );
    if !cfg!(target_os = "macos") {
        notes = notes.depart("1.40.2", "0", ROBUST);
    }
    check_case("webgl1-extensions", &notes, &|expected| {
        // The class string of an extension object is the name of its
        // interface in the specification of the extension (Web IDL §3.7.6);
        // Chrome has names of its own.
        let text = serde_json::to_string(&expected[0]).unwrap();
        let text = EXTENSIONS.iter().fold(text, |text, (name, chrome)| {
            let class = format!("[object {chrome}]");
            assert!(text.contains(&class), "{class}");
            text.replace(&class, &format!("[object {name}]"))
        });
        expected[0] = serde_json::from_str(&text).unwrap();
    });
}

const ROBUST: &str =
    "with robust buffer access the draw is done without an error (ADR 0060 section 7)";

/// Draws: instances, the index types, arrays that are too small; the bits
/// of a framebuffer, the clamp of `blendColor`, the lengths of names;
/// `texSubImage2D` from image sources. Row 1 (the largest index of a type
/// is a vertex) reads pixels and row 4 (info logs) is
/// [`info_logs_start_as_chromes`].
#[test]
fn draws() {
    let mut notes = Notes::default().ignore("1").ignore("4");
    if !cfg!(target_os = "macos") {
        // Each version: draws 1, 2, 3, 5, 7, 8 read past the end.
        for (version, draw) in [0, 1]
            .into_iter()
            .flat_map(|v| [1, 2, 3, 5, 7, 8].map(|d| (v, d)))
        {
            notes = notes.depart(&format!("3.{version}.{draw}"), "0", ROBUST);
        }
    }
    check_case("webgl1-draws", &notes, &|expected| {
        // Row 6: the format and type of a sub-image are those of the
        // image (OpenGL ES 2.0.25 §3.7.2). Chrome has this rule for an
        // `ImageData`; from a canvas with a 2D context it takes other
        // formats and types. swb has the rule for every source.
        let rows = expected[6].as_array_mut().unwrap();
        let mut changed = 0;
        for i in 0..rows.len() {
            let name = rows[i][0].as_str().unwrap().to_owned();
            if !name.contains(" <- canvas ") {
                continue;
            }
            let strict = name.replace(" <- canvas ", " <- imageData ");
            let rule = rows.iter().find(|r| r[0] == strict.as_str()).unwrap()[1].clone();
            changed += usize::from(rows[i][1] != rule);
            rows[i][1] = rule;
        }
        assert_eq!(changed, 144, "the rows where Chrome's canvas path differs");
    });
}

/// The info log of a shader that fails: swb gives the first error of
/// Chrome's log and ends the log with NUL (ADR 0061 section 6), in both
/// versions.
#[test]
fn info_logs_start_as_chromes() {
    let (html, rows) = probe_case("webgl1-draws");
    let mut rt = runtime(&html);
    let actual = answer(&mut rt, &rows[4]);
    let expected = &chrome("webgl1-draws")[4];
    for version in 0..2 {
        let pairs = actual[version].as_array().unwrap();
        assert_eq!(pairs.len(), 8);
        for (i, pair) in pairs.iter().enumerate() {
            let chrome = &expected[version][i];
            assert_eq!(pair[0], chrome[0], "status {version} {i}");
            let (log, chrome) = (pair[1].as_str().unwrap(), chrome[1].as_str().unwrap());
            // The words of the recorded verdicts of ADR 0061 for a version
            // that WebGL 2 does not have.
            if (version, i) == (1, 2) {
                assert_eq!(log, "ERROR: unsupported shader version\n\0");
                continue;
            }
            let first = log.strip_suffix('\0').unwrap_or(log);
            assert!(
                chrome.starts_with(first),
                "{version} {i}: {log:?} {chrome:?}"
            );
            assert_eq!(first.is_empty(), chrome.is_empty(), "{version} {i}");
        }
    }
}

/// `#extension` after the first token of a shader (probe case
/// `webgl1-late-extensions`, 35 shaders in both versions): a WebGL 1
/// context takes it with a warning unless it disables; a WebGL 2 context
/// does not take it. The status is Chrome's, and the log is Chrome's up
/// to its first error (the case has the first two lines of the logs).
#[test]
fn late_extension_directives() {
    let (html, rows) = probe_case("webgl1-late-extensions");
    let mut rt = runtime(&html);
    let actual = answer(&mut rt, &rows[0]);
    let expected = &chrome("webgl1-late-extensions")[0];
    for version in 0..2 {
        let shaders = expected[version].as_object().unwrap();
        assert_eq!(shaders.len(), 35);
        for (name, chrome) in shaders {
            let swb = &actual[version][name];
            assert_eq!(swb[0], chrome[0], "status {version} {name}");
            let (log, chrome) = (swb[1].as_str().unwrap(), chrome[1].as_str().unwrap());
            let lines = |log: &str| -> Vec<String> {
                let mut lines = Vec::new();
                for line in log.split('|').filter(|line| !line.is_empty()) {
                    lines.push(line.to_owned());
                    if line.starts_with("ERROR") {
                        break;
                    }
                }
                lines
            };
            assert_eq!(lines(log), lines(chrome), "{version} {name}");
        }
    }
}

/// A WebGL 1 context has no primitive restart: its first record turns it
/// off in the GPU process. A WebGL 2 context keeps it.
#[test]
fn a_webgl1_context_turns_primitive_restart_off() {
    let script = "gl.clear(gl.COLOR_BUFFER_BIT);";
    let records = records_of("webgl", script);
    assert_eq!(
        records[0][0], "PrimitiveRestart { on: false }",
        "{records:?}"
    );
    let records = records_of("webgl2", script);
    assert!(
        !records[0].iter().any(|r| r.starts_with("PrimitiveRestart")),
        "{records:?}"
    );
}

/// The statements that make a program with a sampler, a texture of
/// `size` on unit 1 and an array of three vertices.
fn sampling(size: u32) -> String {
    format!(
        "const sh = (t, s) => {{ const x = gl.createShader(t); gl.shaderSource(x, s); gl.compileShader(x); return x; }}; \
         const p = gl.createProgram(); \
         gl.attachShader(p, sh(gl.VERTEX_SHADER, 'attribute vec4 a; void main() {{ gl_Position = a; }}')); \
         gl.attachShader(p, sh(gl.FRAGMENT_SHADER, 'precision mediump float; uniform sampler2D s; void main() {{ gl_FragColor = texture2D(s, vec2(0.5)); }}')); \
         gl.linkProgram(p); gl.useProgram(p); gl.uniform1i(gl.getUniformLocation(p, 's'), 1); \
         gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(12), gl.STATIC_DRAW); \
         gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 4, gl.FLOAT, false, 0, 0); \
         gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, gl.createTexture()); \
         gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, {size}, {size}, 0, gl.RGBA, gl.UNSIGNED_BYTE, null); \
         gl.activeTexture(gl.TEXTURE3); "
    )
}

/// WebGL 1 §6.10: a texture whose sides are no powers of two is sampled as
/// opaque black unless it clamps and takes one level. For the draw the
/// unit has no texture (the driver samples opaque black), and the texture
/// and the active unit come back after it.
#[test]
fn a_texture_that_webgl1_does_not_sample_is_off_its_unit_for_the_draw() {
    let draw = "gl.drawArrays(gl.TRIANGLES, 0, 3);";
    let clamp = "gl.activeTexture(gl.TEXTURE1); \
        for (const n of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, n, gl.CLAMP_TO_EDGE); \
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR); gl.activeTexture(gl.TEXTURE3); ";
    let parts = records_of("webgl", &format!("{}{MARK}{draw}", sampling(3)));
    let hidden = parts.last().unwrap();
    let texture = hidden[4]
        .strip_prefix("BindTexture { target: Texture2d, texture: Some(")
        .unwrap_or_else(|| panic!("{hidden:?}"));
    assert_eq!(
        hidden[..4],
        [
            "ActiveTexture { unit: 1 }",
            "BindTexture { target: Texture2d, texture: None }",
            "DrawArrays { mode: Triangles, first: 0, count: 3 }",
            "ActiveTexture { unit: 1 }",
        ],
        "{hidden:?}"
    );
    assert!(texture.ends_with(") }"), "{hidden:?}");
    assert_eq!(hidden[5], "ActiveTexture { unit: 3 }");
    assert_eq!(hidden.len(), 6, "{hidden:?}");
    // The same texture with the parameters that WebGL 1 samples, a texture
    // with sides that are powers of two, and a WebGL 2 context: the draw
    // alone.
    for (version, script) in [
        ("webgl", format!("{}{clamp}{MARK}{draw}", sampling(3))),
        (
            "webgl",
            format!(
                "{}gl.generateMipmap(gl.TEXTURE_2D); {MARK}{draw}",
                sampling(4)
            ),
        ),
        ("webgl2", format!("{}{MARK}{draw}", sampling(3))),
    ] {
        let parts = records_of(version, &script);
        assert_eq!(
            parts.last().unwrap()[..],
            ["DrawArrays { mode: Triangles, first: 0, count: 3 }"],
            "{version} {script}"
        );
    }
}

/// The three depth and stencil points of WebGL 1 keep their own
/// attachments; the driver gets what WebGL 2 has, a depth and a stencil
/// attachment.
#[test]
fn the_depth_and_stencil_points_reach_the_driver_as_two() {
    let script = format!(
        "const F = gl.FRAMEBUFFER, R = gl.RENDERBUFFER; \
         const rb = (f) => {{ const r = gl.createRenderbuffer(); gl.bindRenderbuffer(R, r); gl.renderbufferStorage(R, f, 4, 4); return r; }}; \
         const both = rb(gl.DEPTH_STENCIL), depth = rb(gl.DEPTH_COMPONENT16); \
         gl.bindFramebuffer(F, gl.createFramebuffer()); {MARK}\
         gl.framebufferRenderbuffer(F, gl.DEPTH_STENCIL_ATTACHMENT, R, both); {MARK}\
         gl.framebufferRenderbuffer(F, gl.DEPTH_ATTACHMENT, R, depth); {MARK}\
         gl.framebufferRenderbuffer(F, gl.DEPTH_ATTACHMENT, R, null); {MARK}\
         gl.framebufferRenderbuffer(F, gl.DEPTH_STENCIL_ATTACHMENT, R, null);"
    );
    let records = records_of("webgl", &script);
    let attach = |point: &str, renderbuffer: &str| {
        format!(
            "FramebufferRenderbuffer {{ target: Framebuffer, attachment: {point}, renderbuffer: {renderbuffer} }}"
        )
    };
    // `both` is renderbuffer 1, `depth` is renderbuffer 2.
    let expected = [
        vec![attach("Depth", "Some(1)"), attach("Stencil", "Some(1)")],
        // The depth point wins over the depth of the depth and stencil
        // point (the framebuffer is FRAMEBUFFER_UNSUPPORTED meanwhile).
        vec![attach("Depth", "Some(2)")],
        vec![attach("Depth", "Some(1)")],
        vec![attach("Depth", "None"), attach("Stencil", "None")],
    ];
    assert_eq!(records[1..], expected, "{records:?}");
}
