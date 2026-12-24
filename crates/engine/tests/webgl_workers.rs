//! WebGL in dedicated workers with a real GPU process (ADR 0183 section 3):
//! what does not depend on the driver, so it runs on every system.
//!
//! - A worker that ends (`terminate()`, the end of the page) gives its
//!   contexts and its channel back.
//! - A page thread and a worker thread that both draw and wait for the GPU
//!   process (`readPixels`, frames) go on, in real and in virtual time: each
//!   has its own channel, and neither waits for the other.
//! - A worker has the context limit of a worker, and its contexts count in
//!   the host's limit.
//! - A GPU process that hangs on the work of a worker is blamed on the
//!   worker's page (ADR 0060 section 5): after three ends neither the page
//!   nor its workers get a context.
//! - A worker of a page without a GPU host gets `null` and the event
//!   `webglcontextcreationerror`.
//!
//! `webgl_complete.rs` has the answers of Chrome (probe case
//! `offscreen-worker-webgl`, macOS). The GPU process is the `swb` binary
//! next to the test binary's directory, as in `webgl.rs`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use swb_engine::swb_gpu_ipc::{GpuHost, TEST_DEADLINE};
use swb_engine::{ClockMode, Page, WebGlHost};

use common::media_probe::evaluate;
use common::media_site::{FOLDER, MediaSite, VIEW, open_page};
use common::on_page_thread;

/// The page of the tests: `mk(source)` starts a worker of `source` with the
/// helpers `fill` and `px`; `got` has the messages of the workers.
const PAGE: &str = "<!DOCTYPE html><body><script>\
    const LIB = \"const fill = (g, r, gg, b) => { g.clearColor(r, gg, b, 1); g.clear(g.COLOR_BUFFER_BIT); };\" + \
        \"const px = (g) => { const p = new Uint8Array(4); g.readPixels(0, 0, 1, 1, g.RGBA, g.UNSIGNED_BYTE, p); return Array.from(p); };\";\
    const got = [];\
    const mk = (source) => { const w = new Worker(URL.createObjectURL(new Blob([LIB + source]))); \
        w.onmessage = (e) => got.push(e.data); return w; };\
    const placeholder = () => { const c = document.createElement('canvas'); c.width = 8; c.height = 8; \
        document.body.append(c); return c; };\
    </script>";

/// A page host of its own GPU process with `deadline`.
fn host(deadline: Duration) -> WebGlHost {
    WebGlHost::new(GpuHost::for_tests(None, deadline))
}

/// [`PAGE`] with WebGL on `host` and the clock `mode`.
fn open(host: &WebGlHost, mode: ClockMode) -> Page {
    open_with(Some(host.clone()), mode)
}

/// [`PAGE`] with WebGL on `host` (`None`: the page has no GPU host).
fn open_with(host: Option<WebGlHost>, mode: ClockMode) -> Page {
    let mut site = MediaSite::new(FOLDER, PAGE);
    site.data_urls = true;
    let (page, _) = open_page(site, VIEW, mode, move |page| {
        page.set_javascript(true);
        page.set_webgl_host(host);
    });
    page
}

/// Runs the page's loop until `done` or for `limit` of real time; true if
/// `done`.
fn run_until(page: &mut Page, limit: Duration, mut done: impl FnMut(&mut Page) -> bool) -> bool {
    let end = Instant::now() + limit;
    loop {
        if done(page) {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        page.run_event_loop(Duration::from_millis(20), Duration::from_secs(5));
    }
}

/// Runs the page's loop until the expression `js` is true.
fn until_true(page: &mut Page, js: &str, limit: Duration) {
    let done = run_until(page, limit, |page| evaluate(page, js) == json!(true));
    assert!(
        done,
        "{js}: got {} {:?}",
        evaluate(page, "got"),
        page.console_messages()
    );
}

/// A worker of a page without a GPU host: no context of either version,
/// on a canvas of its own and on one of a placeholder element, and the
/// event at the canvas.
#[test]
fn a_worker_of_a_page_without_a_gpu_host_gets_no_context() {
    on_page_thread(|| {
        let mut page = open_with(None, ClockMode::Virtual);
        let worker = "const seen = []; const o = new OffscreenCanvas(4, 4); \
            o.addEventListener('webglcontextcreationerror', (e) => seen.push(e.type)); \
            const first = [o.getContext('webgl'), o.getContext('webgl2')]; \
            onmessage = (e) => postMessage([first, e.data.getContext('webgl'), seen, typeof WebGLRenderingContext]);";
        evaluate(
            &mut page,
            &format!(
                "(() => {{ const w = mk({worker:?}); const o = placeholder().transferControlToOffscreen(); \
                 w.postMessage(o, [o]); return 1; }})()"
            ),
        );
        until_true(&mut page, "got.length === 1", Duration::from_secs(60));
        let events = json!(["webglcontextcreationerror", "webglcontextcreationerror"]);
        assert_eq!(
            evaluate(&mut page, "got[0]"),
            json!([[null, null], null, events, "function"])
        );
    });
}

/// A worker that makes three contexts and keeps them.
const THREE: &str = "const all = []; for (let i = 0; i < 3; i++) { const g = new OffscreenCanvas(4, 4).getContext(i ? 'webgl2' : 'webgl'); \
    fill(g, 1, 0, 0); all.push(px(g)); self['g' + i] = g; } postMessage(all);";

#[test]
fn a_worker_that_ends_gives_its_contexts_back() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let mut page = open(&host, ClockMode::Real);
        let red = json!([255, 0, 0, 255]);
        let made = json!([[red, red, red]]);
        evaluate(&mut page, &format!("window.w = mk({THREE:?}), 1"));
        until_true(&mut page, "got.length === 1", Duration::from_secs(60));
        assert_eq!(evaluate(&mut page, "got.splice(0)"), made);
        // The page made no context: the channel is the worker's.
        assert_eq!(host.budget().contexts(), 3);
        assert!(host.budget().bytes() > 0);
        assert_eq!(host.gpu().connected_channels(), 1);

        // `terminate()`.
        evaluate(&mut page, "(w.terminate(), 1)");
        let free = |host: &WebGlHost| {
            host.budget().contexts() == 0
                && host.budget().bytes() == 0
                && host.gpu().connected_channels() == 0
        };
        assert!(run_until(&mut page, Duration::from_secs(30), |_| free(
            &host
        )));

        // The end of the page.
        evaluate(&mut page, &format!("window.w = mk({THREE:?}), 1"));
        until_true(&mut page, "got.length === 1", Duration::from_secs(60));
        assert_eq!(host.budget().contexts(), 3);
        drop(page);
        let end = Instant::now() + Duration::from_secs(30);
        while !free(&host) {
            assert!(Instant::now() < end, "the contexts of an ended page stay");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(host.gpu().process_ends(), 0);
    });
}

/// The worker of the wait tests: it draws on a canvas of a placeholder
/// element and on one of its own in every animation frame and in a timer,
/// reads both back, and counts.
const DRAWS: &str = "let n = 0, bad = 0, linked, own = new OffscreenCanvas(8, 8).getContext('webgl2'); \
    const turn = () => { n++; const v = n % 2; fill(linked, v, 0, 1 - v); fill(own, 0, v, 0); \
        const a = px(linked), b = px(own); \
        if (a[0] !== 255 * v || a[2] !== 255 * (1 - v) || b[1] !== 255 * v) bad++; \
        if (n % 10 === 0) postMessage([n, bad]); }; \
    const frame = () => { turn(); requestAnimationFrame(frame); }; \
    onmessage = (e) => { linked = e.data.getContext('webgl'); requestAnimationFrame(frame); setInterval(turn, 3); };";

/// The page's side of the wait tests: it draws on its own canvas and reads
/// it back, reads the placeholder of the worker's canvas, and counts.
const PAGE_DRAWS: &str = "(() => { const c = placeholder(); const o = c.transferControlToOffscreen(); \
    window.w = mk(DRAWS); w.postMessage(o, [o]); \
    const mine = placeholder(); const gl = mine.getContext('webgl'); \
    const fill = (g, r, gg, b) => { g.clearColor(r, gg, b, 1); g.clear(g.COLOR_BUFFER_BIT); }; \
    const px = (g) => { const p = new Uint8Array(4); g.readPixels(0, 0, 1, 1, g.RGBA, g.UNSIGNED_BYTE, p); return Array.from(p); }; \
    const flat = document.createElement('canvas').getContext('2d'); \
    window.page = {n: 0, bad: 0, seen: new Set()}; \
    const turn = () => { page.n++; const v = page.n % 2; fill(gl, v, 1 - v, 0); const a = px(gl); \
        if (a[0] !== 255 * v || a[1] !== 255 * (1 - v)) page.bad++; \
        flat.drawImage(c, 0, 0); page.seen.add(Array.from(flat.getImageData(0, 0, 1, 1).data).join()); }; \
    const frame = () => { turn(); requestAnimationFrame(frame); }; \
    requestAnimationFrame(frame); setInterval(turn, 3); return 1; })()";

/// The page and a worker draw, read back and present at the same time for
/// 100 turns each, with renders of the page in between.
fn both_wait_for_the_gpu_process(mode: ClockMode) {
    let host = host(TEST_DEADLINE);
    let mut page = open(&host, mode);
    let script = PAGE_DRAWS.replace("mk(DRAWS)", &format!("mk({DRAWS:?})"));
    assert_eq!(evaluate(&mut page, &script), json!(1));
    let start = Instant::now();
    let done = run_until(&mut page, Duration::from_secs(120), |page| {
        // A render waits for the frame of the page's own canvas.
        let _ = page.screenshot(false);
        evaluate(
            page,
            "page.n >= 100 && got.length > 0 && got[got.length - 1][0] >= 100",
        ) == json!(true)
    });
    let state = evaluate(
        &mut page,
        "[page.n, page.bad, got[got.length - 1], Array.from(page.seen).sort()]",
    );
    assert!(done, "{mode:?}: {state} after {:?}", start.elapsed());
    assert_eq!(state[1], json!(0), "{state}");
    assert_eq!(state[2][1], json!(0), "{state}");
    // The placeholder showed frames of the worker: red or blue.
    let seen: Vec<&str> = state[3]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        seen.contains(&"255,0,0,255") || seen.contains(&"0,0,255,255"),
        "{state}"
    );
    assert_eq!(host.gpu().process_ends(), 0);
    assert_eq!(host.gpu().connected_channels(), 2);
    evaluate(&mut page, "(w.terminate(), 1)");
    page.run_event_loop(Duration::from_millis(1), Duration::from_secs(10));
}

#[test]
fn a_page_and_a_worker_both_wait_for_the_gpu_process_in_real_time() {
    on_page_thread(|| both_wait_for_the_gpu_process(ClockMode::Real));
}

#[test]
fn a_page_and_a_worker_both_wait_for_the_gpu_process_in_virtual_time() {
    on_page_thread(|| both_wait_for_the_gpu_process(ClockMode::Virtual));
}

/// A worker that makes 6 contexts (a worker may have 4), and then one for
/// each message, until the host has none left.
const MANY: &str = "const all = []; const make = () => { const g = new OffscreenCanvas(1, 1).getContext('webgl'); all.push(g); return g; }; \
    const state = () => all.map((g) => g ? (g.isContextLost() ? 'L' : 'o') : 'n').join(''); \
    for (let i = 0; i < 6; i++) make(); postMessage(state()); \
    onmessage = () => { make(); postMessage(state()); };";

#[test]
fn the_contexts_of_workers_count_in_the_limits() {
    on_page_thread(|| {
        let host = host(TEST_DEADLINE);
        let mut page = open(&host, ClockMode::Real);
        // Chrome 159: the oldest contexts of a worker are lost above 4.
        evaluate(&mut page, &format!("window.w = mk({MANY:?}), 1"));
        until_true(&mut page, "got.length === 1", Duration::from_secs(60));
        assert_eq!(evaluate(&mut page, "got.splice(0)"), json!(["LLoooo"]));
        assert_eq!(host.budget().contexts(), 4);

        // The page fills the host: 16 of its own, and 3 workers with 4.
        let fill = format!(
            "window.mine = []; for (let i = 0; i < 16; i++) mine.push(document.createElement('canvas').getContext('webgl')); \
             window.more = [1, 2, 3].map(() => mk({MANY:?})); mine.filter((g) => g && !g.isContextLost()).length"
        );
        assert_eq!(evaluate(&mut page, &fill), json!(16));
        until_true(&mut page, "got.length === 3", Duration::from_secs(60));
        assert_eq!(host.budget().contexts(), 32);
        // A further context of a worker takes the place of its own oldest
        // one; the contexts of the others stay.
        evaluate(&mut page, "(got.splice(0), w.postMessage(0), 1)");
        until_true(&mut page, "got.length === 1", Duration::from_secs(60));
        assert_eq!(evaluate(&mut page, "got"), json!(["LLLoooo"]));
        assert_eq!(host.budget().contexts(), 32);
        assert_eq!(
            evaluate(
                &mut page,
                "mine.filter((g) => g && !g.isContextLost()).length"
            ),
            json!(16)
        );
        evaluate(
            &mut page,
            "(w.terminate(), more.forEach((m) => m.terminate()), 1)",
        );
        assert!(run_until(&mut page, Duration::from_secs(30), |_| {
            host.budget().contexts() == 16
        }));
    });
}

/// A worker whose fragment shader does not end (`u_stop` is -1, as in
/// `webgl.rs`): at each message it makes a context, draws and returns, so
/// the loss comes while the worker waits. It reports each loss and each
/// context that it did not get.
const HANGS: &str = "const hang = () => { const c = new OffscreenCanvas(64, 64); const gl = c.getContext('webgl2'); \
    if (!gl) { postMessage('none'); return; } \
    c.addEventListener('webglcontextlost', () => postMessage('lost')); \
    const sh = (t, src) => { const x = gl.createShader(t); gl.shaderSource(x, src); gl.compileShader(x); return x; }; \
    const p = gl.createProgram(); \
    gl.attachShader(p, sh(gl.VERTEX_SHADER, '#version 300 es\\nin vec2 a_p;\\nvoid main() { gl_Position = vec4(a_p, 0.0, 1.0); }')); \
    gl.attachShader(p, sh(gl.FRAGMENT_SHADER, '#version 300 es\\nprecision highp float;\\nuniform float u_stop;\\nout vec4 color;\\nvoid main() { float x = 0.0; for (;;) { x += 1.0; if (x < u_stop) { break; } } color = vec4(x); }')); \
    gl.bindAttribLocation(p, 0, 'a_p'); gl.linkProgram(p); \
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer()); \
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, -1, 1, 1, -1, 1, 1]), gl.STATIC_DRAW); \
    gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0); \
    gl.useProgram(p); gl.uniform1f(gl.getUniformLocation(p, 'u_stop'), -1); \
    gl.drawArrays(gl.TRIANGLES, 0, 6); self.keep = gl; }; \
    onmessage = hang;";

#[test]
fn a_hang_by_a_worker_is_blamed_on_its_page() {
    on_page_thread(|| {
        // Endless shaders: a deadline of 1.5 s, as in `webgl.rs`.
        let host = host(Duration::from_millis(1500));
        let mut page = open(&host, ClockMode::Real);
        evaluate(&mut page, &format!("window.w = mk({HANGS:?}), 1"));
        for end in 1..=3 {
            evaluate(&mut page, "(got.splice(0), w.postMessage(0), 1)");
            // The worker waits in its loop: it wakes at the deadline.
            until_true(&mut page, "got.length === 1", Duration::from_secs(60));
            assert_eq!(evaluate(&mut page, "got"), json!(["lost"]));
            assert_eq!(host.gpu().process_ends(), end);
        }
        // The page is blamed three times: no context for the worker, for a
        // new worker of the page, or for the page.
        evaluate(&mut page, "(got.splice(0), w.postMessage(0), 1)");
        until_true(&mut page, "got.length === 1", Duration::from_secs(60));
        assert_eq!(evaluate(&mut page, "got.splice(0)"), json!(["none"]));
        evaluate(
            &mut page,
            &format!("window.w2 = mk({HANGS:?}), w2.postMessage(0), 1"),
        );
        until_true(&mut page, "got.length === 1", Duration::from_secs(60));
        assert_eq!(evaluate(&mut page, "got.splice(0)"), json!(["none"]));
        assert_eq!(
            evaluate(
                &mut page,
                "document.createElement('canvas').getContext('webgl2')"
            ),
            Value::Null
        );
        assert_eq!(host.gpu().process_ends(), 3);
        assert_eq!(host.budget().contexts(), 0);
    });
}
