//! WebGL 2 in the engine with a real GPU process on llvmpipe (M23 step
//! 5a4a, ADR 0060 sections 4, 5 and 11): pages with a `WebGlHost` of
//! their own (`GpuHost::for_tests`), against Chromium's answers on
//! llvmpipe (`tests/data/webgl-llvmpipe.json`, the probe cases of
//! `tools/probes/webgl-design.json`):
//!
//! - the sizes of the drawing buffer (`drawing-buffer-*`);
//! - the present and the reads of a canvas (`present-reads`: the same
//!   task, after two animation frames with and without
//!   `preserveDrawingBuffer`, a canvas outside the document, the
//!   attributes `premultipliedAlpha` and `alpha`, `toDataURL`);
//! - a resize (`present-resize`);
//! - `readPixels` (`read-pixels`, M23 step 5a4b): the drawing buffer with
//!   its attributes, pixels outside it, the pack parameters, `dstOffset`,
//!   a texture of a framebuffer (normalized and unsigned integer), the
//!   errors and their order;
//! - a screenshot of drawn canvases (`present-screenshot`);
//! - a context loss and its restore (`context-loss`, here with
//!   `Page::lose_webgl_contexts` instead of `WEBGL_lose_context`);
//! - a shader that does not end: the deadline loses the context, the page
//!   goes on and gets its context back on a new GPU process.
//!
//! The GPU process is the `swb` binary next to the test binary's directory
//! (`target/<profile>/swb`), which `just test-webgl` builds with the feature
//! `webgl` first. Run with `just check-webgl` (it needs EGL and llvmpipe).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use swb_engine::swb_gpu_ipc::{GpuHost, TEST_DEADLINE};
use swb_engine::{ClockMode, Page, PageClock, Url, WebGlHost};

use common::probe_rows::{CaseSite, load_cases, pixels_row, viewport_of};
use common::{CASE_PAGE, answer, json_differences, new_page, on_page_thread, until};

/// The probe file of the cases.
const PROBE: &str = "tools/probes/webgl-design.json";

/// Chromium's answers on llvmpipe.
const ANSWERS: &str = include_str!("data/webgl-llvmpipe.json");

/// The largest difference of a channel of a `pixels` row.
const PIXEL_TOLERANCE: i32 = 2;

/// Where swb departs from Chromium: (case, path of the value, swb's value,
/// reason). A departure that equals Chromium's answer fails the test.
const DEPARTURES: &[(&str, &str, &str, &str)] = &[
    (
        "drawing-buffer-5000x5000",
        ".first",
        "[4939,4939,0,false]",
        "the memory rule of ADR 0060 section 4 (Chromium: 5000 x 5000)",
    ),
    (
        "drawing-buffer-5000x5000",
        ".resized",
        "[97,97,0,false]",
        "the memory rule: the first context, still alive, holds most of the page's 1 GiB",
    ),
    (
        "read-pixels",
        ".readNone",
        "1282",
        "a read of the drawing buffer after readBuffer(NONE): INVALID_OPERATION by OpenGL ES 3.0.6 §4.3.2 (Chromium reads)",
    ),
    (
        "query-sync-results",
        ".frames[1]",
        "37145",
        "a sync of a timer task is SIGNALED two animation frames later, after its flush completed (Chromium: still UNSIGNALED then, SIGNALED 50 ms later; WebGL 2 §5.14.13 allows both)",
    ),
    (
        "query-sync-results",
        ".frames[2]",
        "37148",
        "the same sync: CONDITION_SATISFIED (Chromium: TIMEOUT_EXPIRED while it is unsignaled)",
    ),
    (
        "texture-pixels",
        ".canvasFormats.rgba8ui",
        "[[255,128,0,255,10,199,100,128,77,33,250,255,255,255,255,64],0]",
        "a 2D canvas into RGBA8UI keeps each byte; Chromium gives one less for most values below 255 (its conversion on the GPU)",
    ),
    (
        "texture-pixels",
        ".canvasFormats.r11g11b10",
        "[[255,128,0,255,10,197,100,255,77,33,247,255,255,255,255,255],0]",
        "a half transparent canvas pixel: swb converts its straight 8-bit value (100), Chromium the unpremultiplied value as a float (99.6)",
    ),
    (
        "texture-pixels",
        ".canvasFormats.rgb10a2",
        "[[255,128,0,255,10,199,100,170,77,33,250,255,255,255,255,85],0]",
        "a half transparent canvas pixel: swb converts its straight 8-bit value (100), Chromium the unpremultiplied value as a float (99.6)",
    ),
];

/// Where Apple's software renderer, the driver of the tests on macOS (ADR
/// 0179 section 3), gives another value than llvmpipe, the driver of
/// Chromium's answers: (case, path of the value, swb's value on macOS,
/// reason). The rules of [`DEPARTURES`] hold: a departure that equals
/// Chromium's answer fails the test. The values of Linux stay as they are.
#[cfg(target_os = "macos")]
const MAC_DEPARTURES: &[(&str, &str, &str, &str)] = &[
    (
        "blit-pixels",
        ".fromDrawingBuffer[0][1][0][7]",
        "[0,63,191,255]",
        EDGE,
    ),
    (
        "blit-pixels",
        ".fromDrawingBuffer[0][1][1][1]",
        "[0,63,191,255]",
        EDGE,
    ),
    ("blit-pixels", ".resolve[1][7]", "[191,63,0,255]", EDGE),
    ("blit-pixels", ".resolve[2][4]", "[191,63,0,255]", EDGE),
    ("blit-pixels", ".resolve[3][0]", "[191,63,0,255]", EDGE),
    (
        "blit-pixels",
        ".renderbufferFormats.rgb10a2",
        "[76,153,230,128]",
        WIDE,
    ),
    (
        "blit-pixels",
        ".renderbufferFormats.rgb565",
        "[77,153,230,255]",
        WIDE,
    ),
    (
        "blit-pixels",
        ".renderbufferFormats.rgb5a1",
        "[77,153,230,128]",
        WIDE,
    ),
    (
        "blit-pixels",
        ".renderbufferFormats.rgba4",
        "[77,153,230,128]",
        WIDE,
    ),
    (
        "blit-pixels",
        ".renderbufferFormats.rgba8ui",
        "[1,2,300,4]",
        UI,
    ),
    (
        "texture-pixels",
        ".canvasFormats.srgb8a8",
        "[[255,55,0,255,1,146,32,128,19,4,244,255,255,255,255,64],0]",
        SRGB,
    ),
];

/// The reasons of [`MAC_DEPARTURES`].
#[cfg(target_os = "macos")]
const EDGE: &str = "a pixel on the edge of a triangle in a multisampled buffer: Apple's software renderer covers other samples of it than llvmpipe (the sample positions are the driver's, OpenGL ES 3.0.6 section 3.3)";
#[cfg(target_os = "macos")]
const WIDE: &str = "Apple's software renderer keeps more bits of a color than the format has (8 for each channel of RGB565, RGB5_A1, RGBA4 and RGB10_A2), which OpenGL ES 3.0.6 section 4.4.2.1 allows; llvmpipe keeps the bits of the format";
#[cfg(target_os = "macos")]
const UI: &str = "Apple's software renderer keeps a value above 255 in an RGBA8UI renderbuffer (it gives the buffer more bits); llvmpipe clamps to 8 bits";
#[cfg(target_os = "macos")]
const SRGB: &str = "the conversion to sRGB of Apple's software renderer rounds two values the other way than llvmpipe's (one step of 255)";

/// The departures of the case `case` on this system.
fn departures(
    case: &str,
) -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str, &'static str)> + '_ {
    #[cfg(target_os = "macos")]
    let all = DEPARTURES.iter().chain(MAC_DEPARTURES);
    #[cfg(not(target_os = "macos"))]
    let all = DEPARTURES.iter();
    all.filter(move |d| d.0 == case)
}

/// A page host of its own GPU process on llvmpipe.
fn host(deadline: Duration) -> WebGlHost {
    WebGlHost::new(GpuHost::for_tests(None, deadline))
}

/// Opens `html` with scripts in virtual time on a page of `host`.
fn open(html: &str, viewport: swb_engine::Size, host: &WebGlHost) -> Page {
    open_site(CaseSite::new(html, HashMap::new()), viewport, host)
}

/// Opens the case page of `site` as [`open`] does.
fn open_site(site: CaseSite, viewport: swb_engine::Size, host: &WebGlHost) -> Page {
    let mut page = new_page(Arc::new(site), 2, viewport);
    page.set_webgl_host(Some(host.clone()));
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page
}

/// The probe cases with Chromium's answers, by name.
fn cases() -> HashMap<String, (&'static Value, &'static Value)> {
    load_cases(PROBE, ANSWERS)
        .into_iter()
        .map(|(case, answer)| (case["name"].as_str().unwrap().to_owned(), (case, answer)))
        .collect()
}

/// The differences of swb's `js` value of `case` from Chromium's that no
/// departure lists, and the departures that no longer hold.
fn compare(case: &str, swb: &Value, chromium: &Value) -> Vec<String> {
    let mut differences = Vec::new();
    json_differences("", swb, chromium, &mut differences);
    // A departure covers its value and the values inside it.
    let covers = |departure: &str, path: &str| {
        path == departure
            || path
                .strip_prefix(departure)
                .is_some_and(|rest| rest.starts_with(['[', '.']))
    };
    let departures = || departures(case);
    let mut failures: Vec<String> = differences
        .iter()
        .filter(|(path, _)| !departures().any(|d| covers(d.1, path)))
        .map(|(path, text)| format!("{case}{path}: {text}"))
        .collect();
    for departure in departures() {
        if !differences
            .iter()
            .any(|(path, _)| covers(departure.1, path))
        {
            failures.push(format!(
                "{case}{}: equals Chromium now; remove the departure",
                departure.1
            ));
        } else if path_value(swb, departure.1) != departure.2 {
            failures.push(format!(
                "{case}{}: swb gives {}, the departure says {}",
                departure.1,
                path_value(swb, departure.1),
                departure.2
            ));
        }
    }
    failures
}

/// The compact JSON text of the value at `path` (`.key` and `[index]`
/// steps) of `value`.
fn path_value(value: &Value, path: &str) -> String {
    let mut at = value;
    let steps = path.replace('[', ".").replace(']', "");
    for key in steps.split('.').filter(|k| !k.is_empty()) {
        at = match (at, key.parse::<usize>()) {
            (Value::Array(items), Ok(i)) => &items[i],
            _ => &at[key],
        };
    }
    at.to_string()
}

/// Runs the `js` rows of the cases `names` in swb, each case on its own
/// page of `host`, and compares them with Chromium's answers.
fn run_js_cases(names: &[&str], host: &WebGlHost) -> Vec<String> {
    let cases = cases();
    let mut failures = Vec::new();
    for name in names {
        let (case, chromium) = cases[*name];
        let mut page = open(case["html"].as_str().unwrap(), viewport_of(chromium), host);
        for (row, (measure, result)) in case["measure"]
            .as_array()
            .unwrap()
            .iter()
            .zip(chromium["results"].as_array().unwrap())
            .enumerate()
        {
            let Some(js) = measure["js"].as_str() else {
                continue;
            };
            let swb = answer(&mut page, js);
            let found = compare(name, &swb, &result["value"]);
            if !found.is_empty() {
                failures.extend(found);
                failures.push(format!("{name} #{row}: swb {swb}"));
            }
        }
    }
    failures
}

#[test]
fn the_sizes_of_the_drawing_buffer() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let failures = run_js_cases(
            &[
                "drawing-buffer-0x0",
                "drawing-buffer-8193x100",
                "drawing-buffer-20000x20",
                "drawing-buffer-70000x10",
                "drawing-buffer-5000x5000",
            ],
            &host,
        );
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

#[test]
fn the_present_and_the_reads_of_a_canvas() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let failures = run_js_cases(&["present-reads", "present-resize"], &host);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

#[test]
fn read_pixels_reads_the_drawing_buffer_and_framebuffers() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let failures = run_js_cases(&["read-pixels"], &host);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// A 1 x 1 read into a large view at `PACK_SKIP_ROWS` near its end writes
/// its own 4 bytes and leaves the rest of the view as it was.
#[test]
fn a_small_read_into_a_large_view_writes_only_its_pixel() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let mut page = open(
            "<!DOCTYPE html><body>",
            swb_engine::Size::new(200.0, 100.0),
            &host,
        );
        let js = "(() => { const c = document.createElement('canvas'); c.width = 4; c.height = 4; \
            const gl = c.getContext('webgl2'); const v = new Uint8Array(62 << 20).fill(9); \
            gl.pixelStorei(gl.PACK_ROW_LENGTH, 256); gl.pixelStorei(gl.PACK_SKIP_ROWS, 60000); \
            gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, v); \
            const words = new Float64Array(v.buffer), nines = words[0], changed = []; \
            for (let i = 0; i < words.length; i++) { if (words[i] !== nines) changed.push(i * 8); } \
            const at = 60000 * 1024; \
            return [gl.getError(), changed.map(i => i - at), Array.from(v.subarray(at, at + 8))]; })()";
        assert_eq!(
            answer(&mut page, js),
            json!([0, [0], [0, 0, 0, 0, 9, 9, 9, 9]])
        );
    });
}

#[test]
fn a_screenshot_shows_the_drawn_canvases() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let cases = cases();
        let (case, chromium) = cases["present-screenshot"];
        let mut page = open(case["html"].as_str().unwrap(), viewport_of(chromium), &host);
        let mut failures = Vec::new();
        let results = chromium["results"].as_array().unwrap();
        for (row, (measure, result)) in case["measure"]
            .as_array()
            .unwrap()
            .iter()
            .zip(results)
            .enumerate()
        {
            if let Some(js) = measure["js"].as_str() {
                failures.extend(compare(
                    "present-screenshot",
                    &answer(&mut page, js),
                    &result["value"],
                ));
                continue;
            }
            // Two screenshots: the second shows the same frame (no new
            // present: nothing drew).
            for _ in 0..2 {
                let shot = page.screenshot(false).unwrap();
                failures.extend(pixels_row(
                    "present-screenshot",
                    row,
                    &shot,
                    result,
                    |_, _| Some(PIXEL_TOLERANCE),
                ));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// The page's script of the context loss: Chromium's case `context-loss`
/// with `Page::lose_webgl_contexts` in the place of `loseContext()`.
const LOSS_SETUP: &str = "(() => { const c = document.createElement('canvas'); window.log = []; \
    const gl = c.getContext('webgl2'); const buf = gl.createBuffer(); \
    c.addEventListener('webglcontextlost', e => { log.push(['lost', e.statusMessage, gl.isContextLost()]); e.preventDefault(); }); \
    c.addEventListener('webglcontextrestored', e => { log.push(['restored', gl.isContextLost(), gl.getError(), gl.isBuffer(buf)]); }); \
    window.sync = () => log.push(['sync', gl.isContextLost(), gl.getError(), gl.getError(), gl.getParameter(gl.MAX_TEXTURE_SIZE), gl.createBuffer(), gl.getShaderParameter(gl.createShader(gl.VERTEX_SHADER), gl.COMPILE_STATUS), gl.getContextAttributes(), gl.getAttribLocation(gl.createProgram(), 'a'), gl.checkFramebufferStatus(gl.FRAMEBUFFER)]); \
    window.gl = gl; return gl.isContextLost(); })()";

#[test]
fn a_lost_context_is_restored_after_prevent_default() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let cases = cases();
        let chromium = &cases["context-loss"].1["results"][0]["value"];
        let mut page = open(
            "<!DOCTYPE html><body>",
            swb_engine::Size::new(400.0, 300.0),
            &host,
        );
        assert_eq!(answer(&mut page, LOSS_SETUP), json!(false));
        page.lose_webgl_contexts();
        assert_eq!(answer(&mut page, "sync(), log.length"), json!(1));
        until(
            &mut page,
            "log.length >= 3",
            Duration::from_secs(30),
            |page| {
                page.pump();
            },
        );
        // Chromium's log has a row of its own before `restoreContext()`.
        let want: Vec<&Value> = chromium
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row[0] != "before-restore")
            .collect();
        assert_eq!(answer(&mut page, "log"), json!(want));
        // The restored context draws on the same GPU process.
        assert_eq!(
            answer(
                &mut page,
                "[gl.isContextLost(), gl.drawingBufferWidth, gl.getError()]"
            ),
            json!([false, 300, 0])
        );
        assert_eq!(host.gpu().process_ends(), 0);
    });
}

/// A fragment shader that does not end on llvmpipe (`u_stop` is -1): the
/// GPU process tests' endless shader, through the page's checker.
const HANG: &str = "(() => { const c = document.createElement('canvas'); c.width = 64; c.height = 64; \
    document.body.appendChild(c); window.log = []; const gl = c.getContext('webgl2'); window.gl = gl; \
    c.addEventListener('webglcontextlost', e => { log.push(['lost', gl.isContextLost()]); e.preventDefault(); }); \
    c.addEventListener('webglcontextrestored', () => { log.push(['restored', gl.isContextLost()]); __progs.delete(gl); __fill(gl, [1, 0, 0, 1]); }); \
    const sh = (t, src) => { const x = gl.createShader(t); gl.shaderSource(x, src); gl.compileShader(x); return x; }; \
    const p = gl.createProgram(); \
    gl.attachShader(p, sh(gl.VERTEX_SHADER, '#version 300 es\\nin vec2 a_p;\\nvoid main() { gl_Position = vec4(a_p, 0.0, 1.0); }')); \
    gl.attachShader(p, sh(gl.FRAGMENT_SHADER, '#version 300 es\\nprecision highp float;\\nuniform float u_stop;\\nout vec4 color;\\nvoid main() { float x = 0.0; for (;;) { x += 1.0; if (x < u_stop) { break; } } color = vec4(x); }')); \
    gl.bindAttribLocation(p, 0, 'a_p'); gl.linkProgram(p); \
    const b = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, b); \
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, -1, 1, 1, -1, 1, 1]), gl.STATIC_DRAW); \
    gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0); \
    gl.useProgram(p); gl.uniform1f(gl.getUniformLocation(p, 'u_stop'), -1); \
    gl.drawArrays(gl.TRIANGLES, 0, 6); return [gl.getProgramParameter(p, gl.LINK_STATUS), gl.getError()]; })()";

#[test]
fn a_shader_that_does_not_end_loses_the_context_and_the_page_goes_on() {
    on_page_thread(|| {
        // The only endless shader of the engine tests: llvmpipe, 64 x 64,
        // a deadline of 1.5 s.
        let host = host(Duration::from_millis(1500));
        let cases = cases();
        let helpers = cases["present-reads"].0["html"].as_str().unwrap();
        let mut page = open(helpers, swb_engine::Size::new(200.0, 100.0), &host);
        assert_eq!(answer(&mut page, HANG), json!([true, 0]));
        // The render waits for the frame until the deadline: the GPU
        // process is killed, the page is blamed, the context is lost.
        let shot = page.screenshot(false).unwrap();
        assert_eq!(common::rgb(&shot, 30, 30), (255, 255, 255));
        assert_eq!(host.gpu().process_ends(), 1);
        until(
            &mut page,
            "log.length >= 2",
            Duration::from_secs(30),
            |page| {
                page.pump();
            },
        );
        assert_eq!(
            answer(&mut page, "log"),
            json!([["lost", true], ["restored", false]])
        );
        // The restored context drew red on a new process.
        let shot = page.screenshot(false).unwrap();
        assert_eq!(common::rgb(&shot, 30, 30), (255, 0, 0));
        assert_eq!(
            answer(&mut page, "[gl.isContextLost(), gl.getError()]"),
            json!([false, 0])
        );
        assert_eq!(host.gpu().process_ends(), 1);
    });
}

/// Probe case `texture-pixels` (M23 step 5b2): uploads of many formats and
/// types from views with an unusual unpack layout and from a 2D canvas,
/// flipped and premultiplied views, a texture array with image
/// parameters, copies from the drawing buffer (zeros and untouched pixels
/// outside it), a sampler that changes the filter, a shadow sampler, and
/// uploads over 64 MiB, each read back through a draw.
#[test]
fn texture_uploads_and_copies_read_back_through_draws() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let failures = run_js_cases(&["texture-pixels"], &host);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe case `image-sources` (M23 step 5b2, a script that waits for
/// image loads): image elements that are not complete, broken or loaded,
/// with the unpack parameters, by format, as sub uploads, a WebGL canvas,
/// an `ImageData`, a texture array from an image.
#[test]
fn image_sources_upload_their_pixels() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let cases = cases();
        let (case, chromium) = cases["image-sources"];
        let site = CaseSite::new(case["html"].as_str().unwrap(), HashMap::new()).with_data_urls();
        let mut page = open_site(site, viewport_of(chromium), &host);
        let js = case["measure"][0]["js"].as_str().unwrap();
        answer(
            &mut page,
            &format!(
                "{js}.then(v => {{ window.__value = v; }}, e => {{ window.__value = 'error: ' + e; }}), 1"
            ),
        );
        until(
            &mut page,
            "window.__value !== undefined",
            Duration::from_secs(30),
            |page| {
                page.pump();
            },
        );
        let swb = answer(&mut page, "window.__value");
        let failures = compare("image-sources", &swb, &chromium["results"][0]["value"]);
        assert!(failures.is_empty(), "{failures:#?}\nswb {swb}");
    });
}

/// SVG images as textures, with the answers of Chrome 159: the texture has the `width` and the
/// `height` of the element, and an image without a size needs one of the attributes. Each value
/// is the error, the size of the texture, and the pixels at the middles of its quarters.
#[test]
fn svg_images_upload_at_the_size_of_the_element() {
    const JS: &str = r#"(async () => {
        const g = document.createElement('canvas').getContext('webgl2');
        const load = (attributes, src) => new Promise((done, fail) => {
            const i = new Image(); i.onload = () => done(i); i.onerror = fail;
            i.src = src || 'data:image/svg+xml,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" ' + attributes
                + '><rect width="50%" height="50%" fill="red"/><rect x="50%" y="50%" width="50%" height="50%" fill="blue"/></svg>');
        });
        const one = new Uint8Array(4);
        const size = axis => {
            for (let n = 0; ; n++) {
                g.texSubImage2D(g.TEXTURE_2D, 0, axis ? 0 : n, axis ? n : 0, 1, 1, g.RGBA, g.UNSIGNED_BYTE, one);
                if (g.getError()) return n;
            }
        };
        const read = (w, h) => {
            g.bindFramebuffer(g.FRAMEBUFFER, g.createFramebuffer());
            g.framebufferTexture2D(g.FRAMEBUFFER, g.COLOR_ATTACHMENT0, g.TEXTURE_2D, g.getParameter(g.TEXTURE_BINDING_2D), 0);
            const at = (x, y) => { g.readPixels(x, y, 1, 1, g.RGBA, g.UNSIGNED_BYTE, one); return [...one].join(' '); };
            const [x, y] = [w >> 2, h >> 2];
            return [at(x, y), at(w - x, y), at(x, h - y), at(w - x, h - y)].join();
        };
        const out = {};
        const upload = (name, i) => {
            g.bindTexture(g.TEXTURE_2D, g.createTexture());
            g.texImage2D(g.TEXTURE_2D, 0, g.RGBA, g.RGBA, g.UNSIGNED_BYTE, i);
            const error = g.getError();
            const pixels = error ? '' : ' ' + read(i.width, i.height);
            out[name] = error + ' ' + size(0) + 'x' + size(1) + pixels;
        };
        const both = 'width="20" height="40"', box = 'viewBox="0 0 2 4"';
        upload('both', await load(both));
        upload('box', await load(box));
        upload('none', await load(''));
        upload('width', await load('width="20"'));
        upload('width and box', await load('width="20" ' + box));
        const given = async (name, attributes, set) => { const i = await load(attributes); set(i); upload(name, i); };
        await given('both, attributes', both, i => { i.width = 100; i.height = 60; });
        await given('both, one attribute', both, i => { i.width = 100; });
        await given('box, attributes', box, i => { i.width = 50; i.height = 100; });
        await given('box, one attribute', box, i => { i.height = 100; });
        return out;
    })()"#;
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let site = CaseSite::new("<!DOCTYPE html><p>x</p>", HashMap::new()).with_data_urls();
        let mut page = open_site(site, swb_engine::Size::new(400.0, 300.0), &host);
        answer(
            &mut page,
            &format!(
                "{JS}.then(v => {{ window.__value = v; }}, e => {{ window.__value = 'error: ' + e; }}), 1"
            ),
        );
        until(
            &mut page,
            "window.__value !== undefined",
            Duration::from_secs(30),
            |page| {
                page.pump();
            },
        );
        let quarters = "255 0 0 255,0 0 0 0,0 0 0 0,0 0 255 255";
        assert_eq!(
            answer(&mut page, "window.__value"),
            serde_json::json!({
                "both": format!("0 20x40 {quarters}"),
                "box": "1281 0x0",
                "none": "1281 0x0",
                "width": "1281 0x0",
                "width and box": format!("0 20x40 {quarters}"),
                "both, attributes": format!("0 100x60 {quarters}"),
                "both, one attribute": format!("0 100x40 {quarters}"),
                "box, attributes": format!("0 50x100 {quarters}"),
                "box, one attribute": format!("0 75x100 {}", "255 0 0 255,0 0 0 0,0 0 0 0,0 0 255 255"),
            })
        );
    });
}

/// How an SVG image fills a texture of another ratio, with the answers of Chrome 159 (the same page
/// ran there): the box of the pixels of a rectangle of 20 by 10, by the size that the element has.
#[test]
fn svg_images_stretch_to_the_size_of_the_element() {
    const JS: &str = r#"(async () => {
        const g = document.createElement('canvas').getContext('webgl2');
        const load = attributes => new Promise((done, fail) => {
            const i = new Image(); i.onload = () => done(i); i.onerror = fail;
            i.src = 'data:image/svg+xml,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" ' + attributes
                + '><rect width="20" height="10" fill="lime"/></svg>');
        });
        const filled = i => {
            const [w, h] = [i.width, i.height];
            g.bindTexture(g.TEXTURE_2D, g.createTexture());
            g.texImage2D(g.TEXTURE_2D, 0, g.RGBA, g.RGBA, g.UNSIGNED_BYTE, i);
            g.bindFramebuffer(g.FRAMEBUFFER, g.createFramebuffer());
            g.framebufferTexture2D(g.FRAMEBUFFER, g.COLOR_ATTACHMENT0, g.TEXTURE_2D, g.getParameter(g.TEXTURE_BINDING_2D), 0);
            const p = new Uint8Array(w * h * 4);
            g.readPixels(0, 0, w, h, g.RGBA, g.UNSIGNED_BYTE, p);
            let [x0, y0, x1, y1] = [w, h, -1, -1];
            for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) if (p[(y * w + x) * 4 + 3] > 127) {
                x0 = Math.min(x0, x); x1 = Math.max(x1, x); y0 = Math.min(y0, y); y1 = Math.max(y1, y);
            }
            return [g.getError(), w, h, x0, y0, x1, y1].join(' ');
        };
        const box = 'viewBox="0 0 20 10"';
        const out = {};
        for (const [name, attributes] of [['none', ''], ['box', box], ['both', 'width="20" height="10"'],
            ['both and box', 'width="20" height="10" ' + box], ['width', 'width="20"'], ['width and box', 'width="20" ' + box],
            ['another ratio', 'width="40" height="40" ' + box]]) {
            const image = await load(attributes);
            image.width = 60; image.height = 80;
            out[name] = filled(image);
        }
        return out;
    })()"#;
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let site = CaseSite::new("<!DOCTYPE html><p>x</p>", HashMap::new()).with_data_urls();
        let mut page = open_site(site, swb_engine::Size::new(400.0, 300.0), &host);
        answer(
            &mut page,
            &format!(
                "{JS}.then(v => {{ window.__value = v; }}, e => {{ window.__value = 'error: ' + e; }}), 1"
            ),
        );
        until(
            &mut page,
            "window.__value !== undefined",
            Duration::from_secs(30),
            |page| {
                page.pump();
            },
        );
        assert_eq!(
            answer(&mut page, "window.__value"),
            serde_json::json!({
                "none": "0 60 80 0 0 19 9",
                "box": "0 60 80 0 0 59 79",
                "both": "0 60 80 0 0 59 79",
                "both and box": "0 60 80 0 0 59 79",
                "width": "0 60 80 0 0 59 9",
                "width and box": "0 60 80 0 0 59 79",
                "another ratio": "0 60 80 0 20 59 59",
            })
        );
    });
}

/// `unpackColorSpace = 'display-p3'`: the sources give the coordinates of their colors in that
/// space; an image element keeps its pixels with `UNPACK_COLORSPACE_CONVERSION_WEBGL` of `NONE`,
/// and an array has no color space. The expected values are Chrome 159's (a half transparent color
/// of a canvas or a bitmap is one level higher there in one channel).
#[test]
fn image_sources_convert_to_the_unpack_color_space() {
    const JS: &str = r"(async () => {
        const g = document.createElement('canvas').getContext('webgl2');
        const fill = c => {
            c.width = 3; c.height = 1;
            const x = c.getContext('2d');
            ['rgb(0,255,0)', 'rgb(10,200,90)', 'rgba(0,255,0,0.5)'].forEach((color, i) => {
                x.fillStyle = color; x.fillRect(i, 0, 1, 1);
            });
            return c;
        };
        const canvas = fill(document.createElement('canvas'));
        const image = new Image();
        image.src = canvas.toDataURL();
        await image.decode();
        const out = {};
        const read = () => {
            g.bindFramebuffer(g.FRAMEBUFFER, g.createFramebuffer());
            g.framebufferTexture2D(g.FRAMEBUFFER, g.COLOR_ATTACHMENT0, g.TEXTURE_2D, g.getParameter(g.TEXTURE_BINDING_2D), 0);
            const p = new Uint8Array(12);
            g.readPixels(0, 0, 3, 1, g.RGBA, g.UNSIGNED_BYTE, p);
            return g.getError() + ' ' + [...p].join(' ');
        };
        const upload = (name, ...source) => {
            g.bindTexture(g.TEXTURE_2D, g.createTexture());
            g.texImage2D(g.TEXTURE_2D, 0, g.RGBA, ...source);
            out[name] = read();
        };
        const of = (name, source) => upload(name, g.RGBA, g.UNSIGNED_BYTE, source);
        of('canvas in srgb', canvas);
        g.unpackColorSpace = 'display-p3';
        of('canvas', canvas);
        of('offscreen', fill(new OffscreenCanvas(3, 1)));
        of('image', image);
        of('image data', canvas.getContext('2d').getImageData(0, 0, 3, 1));
        of('p3 image data', new ImageData(new Uint8ClampedArray([0, 255, 0, 255, 10, 200, 90, 255, 0, 255, 0, 128]), 3, 1, { colorSpace: 'display-p3' }));
        of('bitmap', await createImageBitmap(canvas));
        of('straight bitmap', await createImageBitmap(canvas, { premultiplyAlpha: 'none' }));
        g.pixelStorei(g.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
        of('premultiplied canvas', canvas);
        of('premultiplied, straight bitmap', await createImageBitmap(canvas, { premultiplyAlpha: 'none' }));
        g.pixelStorei(g.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
        g.pixelStorei(g.UNPACK_COLORSPACE_CONVERSION_WEBGL, g.NONE);
        of('canvas, no conversion', canvas);
        of('image, no conversion', image);
        upload('array', 3, 1, 0, g.RGBA, g.UNSIGNED_BYTE, new Uint8Array([0, 255, 0, 255, 10, 200, 90, 255, 0, 255, 0, 128]));
        return out;
    })()";
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let site = CaseSite::new("<!DOCTYPE html><p>x</p>", HashMap::new()).with_data_urls();
        let mut page = open_site(site, swb_engine::Size::new(400.0, 300.0), &host);
        answer(
            &mut page,
            &format!(
                "{JS}.then(v => {{ window.__value = v; }}, e => {{ window.__value = 'error: ' + e; }}), 1"
            ),
        );
        until(
            &mut page,
            "window.__value !== undefined",
            Duration::from_secs(30),
            |page| {
                page.pump();
            },
        );
        let srgb = "0 0 255 0 255 10 200 90 255 0 255 0 128";
        let p3 = "0 117 251 76 255 91 197 103 255 117 251 76 128";
        let premultiplied = "0 117 251 76 255 91 197 103 255 59 126 38 128";
        assert_eq!(
            answer(&mut page, "window.__value"),
            serde_json::json!({
                "canvas in srgb": srgb,
                "canvas": p3,
                "offscreen": p3,
                "image": p3,
                "image data": p3,
                "p3 image data": srgb,
                "bitmap": premultiplied,
                "straight bitmap": p3,
                "premultiplied canvas": premultiplied,
                "premultiplied, straight bitmap": p3,
                "canvas, no conversion": p3,
                "image, no conversion": srgb,
                "array": srgb,
            })
        );
    });
}

/// A canvas with `premultipliedAlpha: false` keeps the colors under a low alpha in its PNG and in a
/// texture; `convertToBlob()` of an `OffscreenCanvas` loses them. The answers of Chrome 159.
#[test]
fn a_canvas_of_straight_colors_exports_them() {
    const JS: &str = r"(async () => {
        const g = document.createElement('canvas').getContext('webgl2');
        const texture = source => {
            g.bindTexture(g.TEXTURE_2D, g.createTexture());
            g.texImage2D(g.TEXTURE_2D, 0, g.RGBA, g.RGBA, g.UNSIGNED_BYTE, source);
            g.bindFramebuffer(g.FRAMEBUFFER, g.createFramebuffer());
            g.framebufferTexture2D(g.FRAMEBUFFER, g.COLOR_ATTACHMENT0, g.TEXTURE_2D, g.getParameter(g.TEXTURE_BINDING_2D), 0);
            const p = new Uint8Array(4);
            g.readPixels(0, 0, 1, 1, g.RGBA, g.UNSIGNED_BYTE, p);
            return g.getError() + ' ' + p.join(' ');
        };
        const file = async blob => texture(await createImageBitmap(blob, { premultiplyAlpha: 'none' }));
        const draw = canvas => {
            const x = canvas.getContext('webgl2', { premultipliedAlpha: false, preserveDrawingBuffer: true });
            x.clearColor(1, 0.75, 0.5, 1 / 255);
            x.clear(x.COLOR_BUFFER_BIT);
            return canvas;
        };
        const canvas = draw(document.createElement('canvas'));
        return [
            await file(await (await fetch(canvas.toDataURL())).blob()),
            await file(await new Promise(done => canvas.toBlob(done))),
            texture(canvas),
            await file(await draw(new OffscreenCanvas(2, 2)).convertToBlob()),
        ];
    })()";
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let site = CaseSite::new("<!DOCTYPE html><p>x</p>", HashMap::new()).with_data_urls();
        let mut page = open_site(site, swb_engine::Size::new(400.0, 300.0), &host);
        answer(
            &mut page,
            &format!(
                "{JS}.then(v => {{ window.__value = v; }}, e => {{ window.__value = 'error: ' + e; }}), 1"
            ),
        );
        until(
            &mut page,
            "window.__value !== undefined",
            Duration::from_secs(30),
            |page| {
                page.pump();
            },
        );
        let kept = "0 255 191 128 1";
        assert_eq!(
            answer(&mut page, "window.__value"),
            json!([kept, kept, kept, "0 255 255 255 1"])
        );
    });
}

/// An image keeps the colors under its alpha for a texture and for a bitmap of straight pixels; a
/// 2D canvas does not. The answers of Chrome 159 for this file, a PNG of five pixels.
#[test]
fn an_image_keeps_the_colors_under_its_alpha() {
    const FILE: &str = "iVBORw0KGgoAAAANSUhEUgAAAAUAAAABCAYAAAAW/mTzAAAAHElEQVR42mP4z/CfgUtEjvFEihEzEDcwMjH/BwBG3gaAfr5vygAAAABJRU5ErkJggg==";
    let pixels = [
        255, 0, 255, 0, 10, 20, 30, 1, 200, 100, 50, 3, 200, 100, 50, 128, 1, 2, 3, 255,
    ];
    let js = format!(
        r"(async () => {{
        const g = document.createElement('canvas').getContext('webgl2');
        const image = new Image();
        image.src = 'data:image/png;base64,{FILE}';
        await image.decode();
        const out = {{}};
        const upload = (name, source, premultiply) => {{
            g.pixelStorei(g.UNPACK_PREMULTIPLY_ALPHA_WEBGL, !!premultiply);
            g.bindTexture(g.TEXTURE_2D, g.createTexture());
            g.texImage2D(g.TEXTURE_2D, 0, g.RGBA, g.RGBA, g.UNSIGNED_BYTE, source);
            g.bindFramebuffer(g.FRAMEBUFFER, g.createFramebuffer());
            g.framebufferTexture2D(g.FRAMEBUFFER, g.COLOR_ATTACHMENT0, g.TEXTURE_2D, g.getParameter(g.TEXTURE_BINDING_2D), 0);
            const p = new Uint8Array(20);
            g.readPixels(0, 0, 5, 1, g.RGBA, g.UNSIGNED_BYTE, p);
            out[name] = [g.getError(), ...p];
        }};
        upload('image', image);
        upload('again', image);
        upload('premultiplied', image, true);
        upload('straight bitmap', await createImageBitmap(image, {{ premultiplyAlpha: 'none' }}));
        upload('bitmap', await createImageBitmap(image));
        return out;
    }})()"
    );
    on_page_thread(move || {
        let host = host(TEST_DEADLINE);
        let site = CaseSite::new("<!DOCTYPE html><p>x</p>", HashMap::new()).with_data_urls();
        let mut page = open_site(site, swb_engine::Size::new(400.0, 300.0), &host);
        answer(
            &mut page,
            &format!(
                "{js}.then(v => {{ window.__value = v; }}, e => {{ window.__value = 'error: ' + e; }}), 1"
            ),
        );
        until(
            &mut page,
            "window.__value !== undefined",
            Duration::from_secs(30),
            |page| {
                page.pump();
            },
        );
        let mut straight = vec![0];
        straight.extend_from_slice(&pixels);
        let premultiplied = [
            0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 1, 1, 3, 100, 50, 25, 128, 1, 2, 3, 255,
        ];
        assert_eq!(
            answer(&mut page, "window.__value"),
            json!({
                "image": straight,
                "again": straight,
                "premultiplied": premultiplied,
                "straight bitmap": straight,
                "bitmap": premultiplied,
            })
        );
    });
}

/// Probe case `blit-pixels` (M23 step 5b3): a multisampled renderbuffer
/// drawn and resolved with `blitFramebuffer`, blits from and to the
/// drawing buffer with and without `antialias`, a source rectangle partly
/// outside the read framebuffer (the destination pixels of the outside
/// stay), `LINEAR`, the scissor, a stencil blit, the layers of a 2D array
/// and a 3D texture as color attachments, renderbuffer formats and the
/// zeros of a new renderbuffer, each read back with `readPixels`.
#[test]
fn renderbuffers_blits_and_layers_read_back() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let failures = run_js_cases(&["blit-pixels"], &host);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe case `query-sync-results` (M23 step 5b3, a script that waits for
/// a timer and two animation frames): occlusion queries (drawn, nothing
/// drawn, rasterizer discard, the conservative target, a failed depth
/// test), `TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN` and sync objects are not
/// available in their task and are in the next one; a query that begins
/// again loses its result.
#[test]
fn query_results_and_syncs_come_in_a_later_task() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let cases = cases();
        let (case, chromium) = cases["query-sync-results"];
        let mut page = open(case["html"].as_str().unwrap(), viewport_of(chromium), &host);
        let js = case["measure"][0]["js"].as_str().unwrap();
        answer(
            &mut page,
            &format!(
                "{js}.then(v => {{ window.__value = v; }}, e => {{ window.__value = 'error: ' + e; }}), 1"
            ),
        );
        until(
            &mut page,
            "window.__value !== undefined",
            Duration::from_secs(30),
            |page| {
                page.pump();
            },
        );
        let swb = answer(&mut page, "window.__value");
        let failures = compare("query-sync-results", &swb, &chromium["results"][0]["value"]);
        assert!(failures.is_empty(), "{failures:#?}\nswb {swb}");
    });
}
