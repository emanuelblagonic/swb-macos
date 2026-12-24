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
        (Value::Array(a), Value::Array(e)) if a.len() == e.len() => {
            for (i, (a, e)) in a.iter().zip(e).enumerate() {
                differences(&format!("{path}.{i}"), a, e, out);
            }
        }
        // By value: -0 and 0 are equal.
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
            (
                "extensions",
                r#"["EXT_color_buffer_float", "EXT_color_buffer_half_float", "EXT_depth_clamp", "EXT_float_blend", "EXT_texture_compression_bptc", "EXT_texture_compression_rgtc", "EXT_texture_filter_anisotropic", "EXT_texture_norm16", "KHR_parallel_shader_compile", "OES_texture_float_linear", "WEBGL_compressed_texture_astc", "WEBGL_compressed_texture_etc", "WEBGL_compressed_texture_s3tc", "WEBGL_compressed_texture_s3tc_srgb", "WEBGL_debug_renderer_info", "WEBGL_debug_shaders", "WEBGL_lose_context"]"#,
                "the extensions that swb implements (ADR 0181 section 2): a context without a driver offers all of them",
            ),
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
    check_case("errors", &[]);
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
    check_case("buffer-calls", &[]);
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
                "[17, true]",
                "the extensions that swb implements (ADR 0181 section 2); Chromium on SwiftShader has 29",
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
        out.none = [gl.beginTransformFeedback(gl.POINTS), e(), e()]; \
        out.result = [gl.getUniformBlockIndex(gl.createProgram(), 'x'), e(), e()]; \
        const t = gl.createTransformFeedback(); out.create = [Object.prototype.toString.call(t), e(), gl.isTransformFeedback(t), e()]; \
        out.nullable = [gl.getTransformFeedbackVarying(gl.createProgram(), 0), e(), e()]; \
        out.any = [gl.getIndexedParameter(gl.UNIFORM_BUFFER_BINDING, 0), e(), e()]; \
        out.xr = Object.prototype.toString.call(gl.makeXRCompatible()); \
        return out; })()";
    let before = recorder.borrow().commands.len();
    assert_eq!(
        answer(&mut rt, js),
        serde_json::json!({
            "none": [null, 1282, 0],
            "result": [u32::MAX, 1282, 0],
            "create": ["[object WebGLTransformFeedback]", 1282, false, 1282],
            "nullable": [null, 1282, 0],
            "any": [null, 1282, 0],
            "xr": "[object Promise]",
        })
    );
    // The only records are the programs'.
    assert_eq!(recorder.borrow().commands.len(), before + 2);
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
    // The sink gets the new size with the context's next record (M23 step
    // 5a4b: the resizes of a task make one in the GPU process).
    assert_eq!(recorder.borrow().contexts[0].1, 1);
    answer(
        &mut rt,
        "document.getElementById('c').getContext('webgl2').depthMask(false)",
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

/// The page's script of the loss tests: a context, a buffer, and a log of
/// the context events; `cancel` says whether `webglcontextlost` calls
/// `preventDefault`.
fn loss_page(cancel: bool) -> String {
    format!(
        "(() => {{ const c = document.getElementById('c'); window.log = []; window.gl = c.getContext('webgl2'); \
         window.buf = gl.createBuffer(); \
         c.addEventListener('webglcontextlost', e => {{ log.push(['lost', e.statusMessage, e.cancelable, gl.isContextLost()]); if ({cancel}) e.preventDefault(); }}); \
         c.addEventListener('webglcontextrestored', e => log.push(['restored', e.cancelable, gl.isContextLost(), gl.getError(), gl.isBuffer(buf), gl.drawingBufferWidth, gl.getParameter(gl.ARRAY_BUFFER_BINDING)])); \
         gl.bindBuffer(gl.ARRAY_BUFFER, buf); return gl.isContextLost(); }})()"
    )
}

/// ADR 0060 section 5 (WebGL 1 §5.15): a loss sets the flag at once,
/// `webglcontextlost` comes in a task, and a page that cancels it gets a
/// new context in the next task (`webglcontextrestored`; Chromium's answers
/// of the probe case `context-loss`: no errors, the old buffer is no
/// buffer). The recorder ends the lost context and makes a new one.
#[test]
fn a_lost_context_comes_back_after_prevent_default() {
    let (mut rt, recorder) = runtime("<!DOCTYPE html><canvas id=c></canvas>");
    assert_eq!(answer(&mut rt, &loss_page(true)), serde_json::json!(false));
    let first = recorder.borrow().contexts.clone();
    rt.lose_webgl_contexts();
    assert_eq!(
        answer(
            &mut rt,
            "[gl.isContextLost(), gl.getError(), gl.getError(), log.length]"
        ),
        serde_json::json!([true, 37442, 0, 0])
    );
    rt.run_due_tasks(std::time::Duration::from_secs(5));
    assert_eq!(
        answer(&mut rt, "log"),
        serde_json::json!([
            ["lost", "", true, true],
            ["restored", false, false, 0, false, 300, null]
        ])
    );
    let now = recorder.borrow().contexts.clone();
    assert_eq!(first.len(), 1);
    assert_eq!(now.len(), 1);
    assert_ne!(now[0].0, first[0].0, "a new context in the sink");
}

/// Without `preventDefault`, and with a sink that allows no restore, the
/// context stays lost.
#[test]
fn a_lost_context_stays_lost_without_a_restore() {
    for (cancel, refuse) in [(false, false), (true, true)] {
        let (mut rt, recorder) = runtime("<!DOCTYPE html><canvas id=c></canvas>");
        answer(&mut rt, &loss_page(cancel));
        recorder.borrow_mut().refuse_contexts = refuse;
        rt.lose_webgl_contexts();
        rt.run_due_tasks(std::time::Duration::from_secs(5));
        assert_eq!(
            answer(&mut rt, "[log.length, gl.isContextLost()]"),
            serde_json::json!([1, true]),
            "cancel {cancel}, refuse {refuse}"
        );
    }
}

/// The reports of the GPU process come between tasks
/// (`ScriptRuntime::poll_webgl`): a loss fires `webglcontextlost`, a
/// driver error is the next `getError`.
#[test]
fn reports_come_between_tasks() {
    let (mut rt, recorder) = runtime("<!DOCTYPE html><canvas id=c></canvas>");
    answer(&mut rt, &loss_page(false));
    answer(
        &mut rt,
        "window.other = document.createElement('canvas').getContext('webgl2'), 1",
    );
    let ids: Vec<u32> = recorder.borrow().contexts.iter().map(|c| c.0).collect();
    recorder.borrow_mut().events = vec![
        swb_gpu_ipc::Event::Errors {
            context: ids[1],
            codes: vec![swb_gpu_ipc::ErrorCode::OutOfMemory],
        },
        swb_gpu_ipc::Event::ContextLost {
            context: ids[0],
            loss: swb_gpu_ipc::Loss::Gpu(swb_gpu_ipc::LossReason::Guilty),
        },
    ];
    rt.poll_webgl();
    rt.run_due_tasks(std::time::Duration::from_secs(5));
    assert_eq!(
        answer(
            &mut rt,
            "[log.length, gl.isContextLost(), other.isContextLost(), other.getError(), other.getError()]"
        ),
        serde_json::json!([1, true, false, 0x0505, 0])
    );
}

/// `drawImage` of a WebGL canvas reads its drawing buffer now (here the
/// recorder's color). (`toDataURL` needs the engine's canvas for its
/// budget: `crates/engine/tests/webgl.rs` checks it.)
#[test]
fn reads_of_a_webgl_canvas() {
    let (mut rt, recorder) = runtime("<!DOCTYPE html><canvas id=c width=2 height=2></canvas>");
    recorder.borrow_mut().pixel = [0, 0, 255, 255];
    assert_eq!(
        answer(
            &mut rt,
            "(() => { const c = document.getElementById('c'); const gl = c.getContext('webgl2'); \
             const d = document.createElement('canvas'); d.width = 2; d.height = 2; \
             const x = d.getContext('2d'); x.drawImage(c, 0, 0); \
             return Array.from(x.getImageData(1, 1, 1, 1).data); })()"
        ),
        serde_json::json!([0, 0, 255, 255])
    );
}

/// Probe case `state-calls-5b` (step 5b1): the fixed-function state calls,
/// their checks and their `getParameter` answers.
#[test]
fn fixed_function_state_through_scripts() {
    check_case(
        "state-calls-5b",
        &[(
            "clearColor.1",
            r#"["Float32Array", [2, -1, 0.25, "NaN"]]"#,
            "swb keeps a NaN component as given; Chromium reads 1 for a NaN alpha (not measured for the others)",
        )],
    );
    check_case("stencil-consistency", &[]);
}

/// Probe case `clear-buffer-calls`: `clearBuffer*` on the drawing buffer and
/// on a framebuffer of integer and float color buffers, `clear` with an
/// integer color buffer. The recorder gives no pixels (the GPU process
/// tests check them).
#[test]
fn clear_buffer_through_scripts() {
    check_case(
        "clear-buffer-calls",
        &[
            ("fbo.read2", "[0, 0, 0, 0]", "the recorder's pixels"),
            ("colors.0", "[0, 0, 0, 0]", "the recorder's pixels"),
            ("colors.1", "[0, 0, 0, 0]", "the recorder's pixels"),
        ],
    );
}

/// Probe case `buffer-sub-calls`: `bufferSubData`, `copyBufferSubData`,
/// `getBufferSubData` and the copy targets. The recorder keeps no buffer
/// contents, so a read gives zeros (the GPU process tests check the bytes).
#[test]
fn buffer_ranges_through_scripts() {
    let zeros = "[[0, 0, 0, 0, 0, 0, 0, 0], 0]";
    check_case(
        "buffer-sub-calls",
        &[
            ("sub.1", zeros, "the recorder's bytes"),
            ("subArrayBuffer.1", zeros, "the recorder's bytes"),
            ("subDataView.1", zeros, "the recorder's bytes"),
            ("subOffset.1", zeros, "the recorder's bytes"),
            ("subOffsetLen.1", zeros, "the recorder's bytes"),
            ("copy.1", zeros, "the recorder's bytes"),
            ("copySame.3", zeros, "the recorder's bytes"),
            ("copyKinds.3", "[[0, 0, 0, 0], 0]", "the recorder's bytes"),
            ("get.0", "[[0, 0, 0, 0], 0]", "the recorder's bytes"),
            ("getForms.1", "[0, 0, 0, 0, 0, 0]", "the recorder's bytes"),
            ("getForms.3", "[0, 0, 0, 0, 0, 0]", "the recorder's bytes"),
            ("getForms.11", "[0, 0, 0, 0]", "the recorder's bytes"),
            ("getForms.13", "[0, 0, 0, 0]", "the recorder's bytes"),
            (
                "elementSub.1",
                "[[0, 0, 0, 0, 0, 0], 0]",
                "the recorder's bytes",
            ),
        ],
    );
}

/// Probe cases `vertex-attrib-calls`, `attrib-types`, `instanced-calls`
/// and `vertex-array-calls`: the current values, `vertexAttribIPointer`,
/// the divisors, the attribute types of the draws, the instanced and range
/// draws, the vertex array objects.
#[test]
fn vertex_attributes_and_arrays_through_scripts() {
    check_case("vertex-attrib-calls", &[]);
    check_case("attrib-types", &[]);
    check_case("instanced-calls", &[]);
    check_case("vertex-array-calls", &[]);
}

/// Probe cases `tex-image-calls` and `tex-image-3d-calls` (step 5b2):
/// `texImage2D`, `texImage3D` and `texSubImage2D` from views and `null`,
/// their checks and their order, the pixel store constraints, unsized and
/// luminance formats, cube faces, immutable textures, `generateMipmap` by
/// format, `copyTexSubImage3D`.
#[test]
fn tex_image_calls_through_scripts() {
    check_case(
        "tex-image-calls",
        &[(
            "level14",
            r#"["undefined", 0]"#,
            "MAX_TEXTURE_SIZE is 16384 (SwiftShader: 8192), so level 14 exists",
        )],
    );
    check_case("tex-image-3d-calls", &[]);
}

/// Probe case `copy-tex-calls`: `copyTexImage2D` and `copyTexSubImage2D`
/// from the drawing buffer with and without alpha and from framebuffers:
/// the formats, the feedback loop, the read buffer.
#[test]
fn copy_tex_calls_through_scripts() {
    check_case(
        "copy-tex-calls",
        &[
            (
                "alpha.level14",
                r#"["undefined", 0]"#,
                "MAX_TEXTURE_SIZE is 16384 (SwiftShader: 8192)",
            ),
            (
                "noAlpha.level14",
                r#"["undefined", 1282]"#,
                "MAX_TEXTURE_SIZE is 16384: the level is valid, the RGBA copy from an RGB buffer is not",
            ),
        ],
    );
}

/// Probe cases `compressed-calls`, `sampler-calls` and `sampler-draws`:
/// the compressed calls without extensions, sampler objects, the texture
/// parameters, `getShaderPrecisionFormat`, and the sampler checks of the
/// draws (types, shadow samplers, sampler objects, feedback loops).
#[test]
fn compressed_and_sampler_calls_through_scripts() {
    check_case("compressed-calls", &[]);
    check_case("sampler-calls", &[]);
    check_case("sampler-draws", &[]);
}

/// Probe cases `renderbuffer-calls`, `framebuffer-renderbuffer-calls`,
/// `framebuffer-texture-params` and `framebuffer-layer-calls` (M23 step
/// 5b3): renderbuffers and their storage, sample counts and parameters;
/// renderbuffer and layer attachments, completeness with sample counts and
/// layers, every attachment parameter, reads and copies from a
/// multisampled framebuffer, feedback loops with layers.
#[test]
fn renderbuffer_and_layer_calls_through_scripts() {
    check_case("renderbuffer-calls", &[]);
    check_case("framebuffer-renderbuffer-calls", &[]);
    check_case("framebuffer-texture-params", &[]);
    check_case(
        "framebuffer-layer-calls",
        &[(
            "arrayLevelMax",
            r#"["undefined", 0]"#,
            "MAX_TEXTURE_SIZE is 16384: level 14 of a 2D array texture exists (SwiftShader: 8192)",
        )],
    );
}

/// Probe cases `blit-calls`, `invalidate-calls` and `internalformat-calls`
/// (M23 step 5b3): every rule of `blitFramebuffer` and its order, also with
/// the drawing buffer (multisampled with `antialias`); the attachments of
/// the invalidation calls; the sample counts of the formats.
#[test]
fn blit_invalidate_and_format_calls_through_scripts() {
    check_case("blit-calls", &[]);
    check_case("invalidate-calls", &[]);
    check_case("internalformat-calls", &[]);
}

/// Probe cases `query-calls`, `sync-calls`, `output-types` and
/// `uniform-indices` (M23 step 5b3): query and sync objects in one task
/// (results come in later tasks: `crates/engine/tests/webgl.rs`), the
/// fragment output types of the draws, `getUniformIndices` and
/// `getActiveUniforms`.
#[test]
fn query_sync_output_and_uniform_calls_through_scripts() {
    check_case("query-calls", &[]);
    check_case("sync-calls", &[]);
    check_case("output-types", &[]);
    check_case("uniform-indices", &[]);
}
