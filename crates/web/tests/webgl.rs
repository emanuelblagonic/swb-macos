//! WebGL 2 through scripts (M23 step 5a3a, ADR 0060): the interfaces of a
//! build with the feature `webgl` against Chromium's (probe case
//! `prototype` of `tools/probes/webgl-design.json`), and the cases
//! `contexts`, `errors`, `state-calls`, `buffer-calls` and `parameters`
//! run in swb with a [`Recorder`] as the GPU process, against Chromium's
//! answers on `SwiftShader` (`tests/webgl/chromium-swiftshader.json`). The
//! keys where swb departs are listed with their reason; a departure that
//! agrees with Chromium now fails the test (the list is out of date).

#![cfg(feature = "webgl")]
#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use serde_json::Value;
use swb_web::{ClockMode, GpuSink, HostBudget, Recorder, ScriptRuntime};

use common::{TestDocument, answer, load_with};

/// The answers of Chromium.
fn chromium() -> Value {
    let text = include_str!("webgl/chromium-swiftshader.json");
    serde_json::from_str::<Value>(text).unwrap()["answers"].clone()
}

/// The page and the script of a probe case.
fn probe_case(name: &str) -> (String, String) {
    let text = include_str!("../../../tools/probes/webgl-design.json");
    let probe: Value = serde_json::from_str(text).unwrap();
    let case = probe["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap();
    (
        case["html"].as_str().unwrap().to_owned(),
        case["measure"][0]["js"].as_str().unwrap().to_owned(),
    )
}

/// A runtime of `html` whose contexts record into a new recorder.
fn runtime(html: &str) -> (ScriptRuntime, Rc<RefCell<Recorder>>) {
    let mut doc = TestDocument::parsing(html);
    doc.canvases = Some(swb_canvas::DocumentCanvasState::default());
    let mut rt = load_with(doc, false, ClockMode::Virtual);
    let recorder = Rc::new(RefCell::new(Recorder::default()));
    let sink: Rc<RefCell<dyn GpuSink>> = recorder.clone();
    rt.set_webgl_sink(sink, Arc::new(HostBudget::default()));
    (rt, recorder)
}

/// The keys of `actual` and `expected` (objects) that differ, by path.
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
                out.push(format!("{path}.{key}: not in Chromium's answer"));
            }
        }
        (Value::Number(a), Value::Number(e)) if a.as_f64() == e.as_f64() => {}
        _ if actual == expected => {}
        _ => out.push(format!("{path}: swb {actual}, Chromium {expected}")),
    }
}

/// Runs the probe case `name` in swb and compares it with Chromium's
/// answer; `departures` are the keys (paths from the case's value) that
/// differ on purpose, with swb's value.
fn check_case(name: &str, departures: &[(&str, &str, &str)]) {
    let (html, js) = probe_case(name);
    let (mut rt, _) = runtime(&html);
    let actual = answer(&mut rt, &js);
    let mut expected = chromium()[name].clone();
    for (path, swb, why) in departures {
        let pointer = format!("/{}", path.replace('.', "/"));
        let slot = expected
            .pointer_mut(&pointer)
            .unwrap_or_else(|| panic!("{name}: no key {path}"));
        let value: Value = serde_json::from_str(swb).unwrap();
        assert_ne!(
            *slot, value,
            "{name}.{path}: the departure ({why}) agrees with Chromium now"
        );
        *slot = value;
    }
    let mut out = Vec::new();
    differences(name, &actual, &expected, &mut out);
    assert!(out.is_empty(), "{}", out.join("\n"));
}

/// The interfaces and the members of `WebGL2RenderingContext`: all of
/// Chromium's, `WebGLRenderingContext` aside (no WebGL 1, ADR 0060
/// section 10).
#[test]
fn the_interfaces_are_chromiums() {
    check_case(
        "prototype",
        &[
            (
                "inWindow",
                r#"["WebGL2RenderingContext", "WebGLObject", "WebGLBuffer", "WebGLFramebuffer", "WebGLProgram", "WebGLRenderbuffer", "WebGLShader", "WebGLTexture", "WebGLUniformLocation", "WebGLActiveInfo", "WebGLShaderPrecisionFormat", "WebGLQuery", "WebGLSampler", "WebGLSync", "WebGLTransformFeedback", "WebGLVertexArrayObject", "WebGLContextEvent"]"#,
                "no WebGL 1",
            ),
            (
                "accessors",
                r#"[["canvas", false], ["drawingBufferWidth", false], ["drawingBufferHeight", false], ["drawingBufferFormat", false], ["drawingBufferColorSpace", true], ["unpackColorSpace", true]]"#,
                "the IDL's order of the attributes (ADR 0028 section 5: swb keeps the specification's order)",
            ),
        ],
    );
}

/// Probe case `contexts`: the attributes, the size, the other context
/// types on the same canvas.
#[test]
fn contexts_and_their_attributes() {
    check_case(
        "contexts",
        &[
            ("extensions", "[]", "no extensions (ADR 0060 section 10)"),
            ("loseContext", "false", "no WEBGL_lose_context"),
            (
                "interfaces",
                r#"["WebGL2RenderingContext", "WebGLContextEvent", "WebGLQuery", "WebGLSync", "WebGLSampler", "WebGLTransformFeedback", "WebGLVertexArrayObject", "WebGLActiveInfo", "WebGLShaderPrecisionFormat"]"#,
                "no WebGL 1",
            ),
        ],
    );
}

/// Probe case `errors`: the error flags and the queries of a new shader
/// and program.
#[test]
fn errors_through_scripts() {
    check_case(
        "errors",
        &[("1", "1282", "lineWidth is not done (5b): INVALID_OPERATION")],
    );
}

#[test]
fn state_calls_through_scripts() {
    check_case(
        "state-calls",
        &[
            (
                "viewportBig.1.1",
                "[-5, -6, 16384, 16384]",
                "MAX_VIEWPORT_DIMS is 16384 (SwiftShader: 8192)",
            ),
            (
                "errorsKept",
                "[1280, 1281, 0]",
                "one flag per code (Chromium's client and GPU process flags)",
            ),
        ],
    );
}

#[test]
fn buffer_calls_through_scripts() {
    check_case(
        "buffer-calls",
        &[(
            "kind",
            "[0, 1282, 1282, 1282, 1282, 1282, 1282, 0, 0, true]",
            "the copy targets are not done in step 5a (5b)",
        )],
    );
}

#[test]
fn parameters_through_scripts() {
    check_case(
        "parameters",
        &[
            (
                "ALIASED_POINT_SIZE_RANGE.0",
                r#"["Float32Array", [1, 256]]"#,
                "swb's cap",
            ),
            ("MAX_FRAGMENT_UNIFORM_VECTORS.0", "1024", "swb's cap"),
            ("MAX_VERTEX_UNIFORM_VECTORS.0", "1024", "swb's cap"),
            ("MAX_RENDERBUFFER_SIZE.0", "16384", "swb's cap"),
            ("MAX_TEXTURE_SIZE.0", "16384", "swb's cap"),
            (
                "MAX_VIEWPORT_DIMS.0",
                r#"["Int32Array", [16384, 16384]]"#,
                "swb's cap",
            ),
            (
                "SHADING_LANGUAGE_VERSION.0",
                r#""WebGL GLSL ES 3.00 (OpenGL ES GLSL ES 3.0 swb)""#,
                "ADR 0060 section 10",
            ),
            (
                "VERSION.0",
                r#""WebGL 2.0 (OpenGL ES 3.0 swb)""#,
                "ADR 0060 section 10",
            ),
            (
                "MAX_COMBINED_FRAGMENT_UNIFORM_COMPONENTS.0",
                "233472",
                "swb's caps",
            ),
            (
                "MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS.0",
                "233472",
                "swb's caps",
            ),
            ("MAX_COMBINED_UNIFORM_BLOCKS.0", "45", "swb's cap"),
            ("MAX_ELEMENTS_INDICES.0", "3000", "swb's cap"),
            ("MAX_ELEMENTS_VERTICES.0", "3000", "swb's cap"),
            ("MAX_FRAGMENT_UNIFORM_COMPONENTS.0", "4096", "swb's cap"),
            ("MAX_VERTEX_UNIFORM_COMPONENTS.0", "4096", "swb's cap"),
            (
                "MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS.0",
                "64",
                "swb's cap",
            ),
            (
                "extensions",
                "[0, false]",
                "no extensions (ADR 0060 section 10)",
            ),
        ],
    );
}

/// The rule for members that are not done (ADR 0060 section 10): a call of
/// each kind of member gives `INVALID_OPERATION` once per call, records
/// nothing, and returns what a lost context returns.
#[test]
fn members_that_are_not_done() {
    let (mut rt, recorder) = runtime("<!DOCTYPE html><canvas id=c></canvas>");
    let js = "(() => { const gl = document.getElementById('c').getContext('webgl2'); const e = () => gl.getError(); \
        const out = {}; \
        out.none = [gl.clearColor(1, 0, 0, 1), e(), e()]; \
        out.result = [gl.getUniformBlockIndex(gl.createProgram(), 'x'), e(), e()]; \
        const q = gl.createQuery(); out.create = [Object.prototype.toString.call(q), e(), gl.isQuery(q), e()]; \
        out.nullable = [gl.getQuery(gl.ANY_SAMPLES_PASSED, gl.CURRENT_QUERY), e(), e()]; \
        out.any = [gl.getRenderbufferParameter(gl.RENDERBUFFER, gl.RENDERBUFFER_WIDTH), e(), e()]; \
        out.xr = Object.prototype.toString.call(gl.makeXRCompatible()); \
        return out; })()";
    let before = recorder.borrow().commands.len();
    assert_eq!(
        answer(&mut rt, js),
        serde_json::json!({
            "none": [null, 1282, 0],
            "result": [u32::MAX, 1282, 0],
            "create": ["[object WebGLQuery]", 1282, false, 1282],
            "nullable": [null, 1282, 0],
            "any": [null, 1282, 0],
            "xr": "[object Promise]",
        })
    );
    // The only record is the program's.
    assert_eq!(recorder.borrow().commands.len(), before + 1);
}

/// Setting `width` or `height` resizes the drawing buffer; a canvas with a
/// 2D context has no WebGL context and the reverse; WebGL 1 is `null`.
#[test]
fn sizes_and_other_context_types() {
    let (mut rt, recorder) =
        runtime("<!DOCTYPE html><canvas id=c width=0 height=0></canvas><canvas id=d></canvas>");
    let js = "(() => { const c = document.getElementById('c'); const gl = c.getContext('webgl2'); \
        const out = [gl.drawingBufferWidth, gl.drawingBufferHeight]; c.width = 20000; c.height = 7; \
        out.push(gl.drawingBufferWidth, gl.drawingBufferHeight, Array.from(gl.getParameter(gl.VIEWPORT))); \
        const d = document.getElementById('d'); const events = []; \
        d.addEventListener('webglcontextcreationerror', e => events.push([e.constructor.name, e.statusMessage])); \
        out.push(!!d.getContext('2d'), d.getContext('webgl2'), d.getContext('webgl'), c.getContext('2d'), c.getContext('experimental-webgl'), events); \
        return out; })()";
    assert_eq!(
        answer(&mut rt, js),
        serde_json::json!([
            1,
            1,
            16384,
            7,
            [0, 0, 1, 1],
            true,
            null,
            null,
            null,
            null,
            []
        ])
    );
    assert_eq!(recorder.borrow().contexts[0].1, 16384);
}

/// The records reach the sink at the end of the task: one flush.
#[test]
fn a_task_flushes_once() {
    let (mut rt, recorder) = runtime("<!DOCTYPE html><canvas id=c></canvas>");
    let js = "setTimeout(() => { const gl = document.getElementById('c').getContext('webgl2'); \
        const b = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, b); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([1, 2]), gl.STATIC_DRAW); \
        gl.enable(gl.DEPTH_TEST); gl.clear(gl.COLOR_BUFFER_BIT); }, 0); 1";
    answer(&mut rt, js);
    rt.run_due_tasks(std::time::Duration::from_secs(5));
    let recorder = recorder.borrow();
    assert_eq!(recorder.flushes, 1);
    assert_eq!(recorder.commands.len(), 5, "{:?}", recorder.commands);
}

/// A worker has no WebGL names (ADR 0060 section 10).
#[test]
fn a_worker_has_no_webgl_names() {
    let (mut rt, _) = runtime("<!DOCTYPE html>");
    assert_eq!(
        answer(&mut rt, "typeof WebGL2RenderingContext"),
        serde_json::json!("function")
    );
    let worker =
        ScriptRuntime::for_worker(swb_web::PageClock::new(ClockMode::Virtual, None), "w").unwrap();
    let mut worker = worker;
    assert_eq!(
        answer(
            &mut worker,
            "[typeof WebGL2RenderingContext, typeof WebGLBuffer]"
        ),
        serde_json::json!(["undefined", "undefined"])
    );
}

/// Probe case `program-calls` (step 5a3b): shaders and programs, attach
/// and detach, delete while attached or in use, the parameters, the
/// location queries and their name rules.
#[test]
fn program_calls_through_scripts() {
    check_case("program-calls", &[]);
}

/// Probe cases `link` and `reflection`: the checker's link status, logs
/// and reflection through the context.
#[test]
fn links_and_reflection_through_scripts() {
    check_case(
        "link",
        &[
            (
                "failed-compile.flog",
                r#""ERROR: 0:4: 'x' : undeclared identifier\n\u0000""#,
                "the first error only (ADR 0061 section 6)",
            ),
            (
                "version-mix.fs",
                "false",
                "no GLSL ES 1.00 (ADR 0061 section 1)",
            ),
            (
                "version-mix.flog",
                r#""ERROR: 0:1: '' : swb supports only GLSL ES 3.00 shaders (#version 300 es)\n\u0000""#,
                "no GLSL ES 1.00",
            ),
            (
                "version-mix.log",
                r#""Fragment shader is not compiled.\n\u0000""#,
                "no GLSL ES 1.00",
            ),
        ],
    );
    check_case(
        "reflection",
        &[(
            "reflect.uniforms",
            r#"[["mvp", 1, 35676], ["arr[0]", 3, 35665], ["partial[0]", 4, 5126], ["st.f", 1, 5126], ["st.g[0]", 2, 35664], ["tex", 1, 35678], ["mode", 1, 5124], ["flag", 1, 35670]]"#,
            "the order of declaration (ADR 0061 section 4)",
        )],
    );
}

/// Probe case `uniform-calls`: the type rules of every form, arrays, the
/// locations of another program and of an older link, `getUniform`.
#[test]
fn uniform_calls_through_scripts() {
    check_case("uniform-calls", &[]);
}

/// Probe case `texture-calls`: units, bindings, immutable storage,
/// `texSubImage3D` from views and from a 2D canvas, parameters,
/// `generateMipmap`, `pixelStorei`.
#[test]
fn texture_calls_through_scripts() {
    check_case("texture-calls", &[]);
}

/// Probe case `framebuffer-calls`: attachments, completeness, draw and read
/// buffers, attachment queries.
#[test]
fn framebuffer_calls_through_scripts() {
    check_case(
        "framebuffer-calls",
        &[(
            "readBuffers.5.1",
            "36065",
            "Chromium's READ_BUFFER keeps the name of a readBuffer call that failed with INVALID_ENUM",
        )],
    );
}

/// Probe cases `draw-calls` and `buffers-and-ranges`: the checks of the
/// draws.
#[test]
fn draw_calls_through_scripts() {
    check_case(
        "draw-calls",
        &[(
            "elementsBigIndex.1",
            r#"["undefined", 1282]"#,
            "an index above MAX_ELEMENT_INDEX is INVALID_OPERATION (WebGL 2 §6.6, ADR 0060 section 7); Chromium draws",
        )],
    );
    check_case("buffers-and-ranges", &[]);
}
