//! WebGL on `OffscreenCanvas` in a window (ADR 0183 section 2) with a
//! [`Recorder`] as the GPU process: the context and its canvas, the size,
//! the reads, the loss events, and the end of a canvas that the script
//! dropped. `engine/tests/webgl_complete.rs` compares the same things with
//! Chrome on a real GPU process.

#![cfg(feature = "webgl")]
#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use swb_web::{ClockMode, GpuSink, HostBudget, Recorder, ScriptRuntime};

use common::{TestDocument, answer, load_with};

/// A runtime of an empty page whose contexts record into a new recorder.
fn runtime() -> (ScriptRuntime, Rc<RefCell<Recorder>>) {
    let mut doc = TestDocument::parsing("<!DOCTYPE html><canvas id=c width=4 height=4></canvas>");
    doc.canvases = Some(swb_canvas::DocumentCanvasState::default());
    let mut rt = load_with(doc, false, ClockMode::Virtual);
    let recorder = Rc::new(RefCell::new(Recorder::default()));
    let sink: Rc<RefCell<dyn GpuSink>> = recorder.clone();
    rt.set_webgl_sink(sink, Arc::new(HostBudget::default()));
    (rt, recorder)
}

/// HTML's table of `getContext`: one context per canvas, the same object
/// for the same kind, `null` for another kind; a string outside the
/// enumeration is a `TypeError` (Chrome 159, measured).
#[test]
fn an_offscreen_canvas_gets_one_context() {
    let (mut rt, recorder) = runtime();
    let got = answer(
        &mut rt,
        "(() => { const oc = new OffscreenCanvas(4, 6); const gl = oc.getContext('webgl2'); \
         const o1 = new OffscreenCanvas(4, 4); const g1 = o1.getContext('webgl'); \
         const o2 = new OffscreenCanvas(4, 4); o2.getContext('2d'); \
         const name = (f) => { try { return String(f()); } catch (e) { return e.name; } }; \
         return [String(gl), gl.canvas === oc, oc.getContext('webgl2') === gl, oc.getContext('webgl'), \
           oc.getContext('2d'), oc.getContext('bitmaprenderer'), String(g1), g1.canvas === o1, \
           o1.getContext('webgl2'), o2.getContext('webgl2'), o2.getContext('webgl'), \
           name(() => o1.getContext('experimental-webgl')), name(() => oc.getContext('3d')), \
           [gl.drawingBufferWidth, gl.drawingBufferHeight]]; })()",
    );
    assert_eq!(
        got,
        json!([
            "[object WebGL2RenderingContext]",
            true,
            true,
            null,
            null,
            null,
            "[object WebGLRenderingContext]",
            true,
            null,
            null,
            null,
            "TypeError",
            "TypeError",
            [4, 6]
        ])
    );
    let sizes: Vec<(u32, u32)> = recorder
        .borrow()
        .contexts
        .iter()
        .map(|c| (c.1, c.2))
        .collect();
    assert_eq!(sizes, [(4, 6), (4, 4)]);
}

/// A new `width` or `height` gives the drawing buffer the size (WebGL 1
/// §2.2); the same value changes nothing (Chrome, measured: no clear). The
/// viewport stays.
#[test]
fn the_size_of_the_canvas_is_the_size_of_the_drawing_buffer() {
    let (mut rt, recorder) = runtime();
    let got = answer(
        &mut rt,
        "(() => { window.oc = new OffscreenCanvas(4, 4); window.gl = oc.getContext('webgl2'); \
         gl.clear(gl.COLOR_BUFFER_BIT); oc.width = 4; oc.height = 4; gl.clear(gl.COLOR_BUFFER_BIT); \
         oc.width = 8; gl.clear(gl.COLOR_BUFFER_BIT); \
         return [oc.width, gl.drawingBufferWidth, gl.drawingBufferHeight, Array.from(gl.getParameter(gl.VIEWPORT))]; })()",
    );
    assert_eq!(got, json!([8, 8, 4, [0, 0, 4, 4]]));
    assert_eq!(recorder.borrow().resizes, [(1, 8, 4)]);
    // A size of zero is a drawing buffer of one pixel.
    let got = answer(
        &mut rt,
        "(oc.width = 0, gl.clear(gl.COLOR_BUFFER_BIT), [oc.width, gl.drawingBufferWidth])",
    );
    assert_eq!(got, json!([0, 1]));
}

/// The canvas is an image source with the pixels of the drawing buffer:
/// `drawImage`, `createImageBitmap`, a texture upload of another context
/// and of the context itself, `convertToBlob`.
#[test]
fn the_canvas_reads_as_its_drawing_buffer() {
    let (mut rt, recorder) = runtime();
    recorder.borrow_mut().pixel = [10, 200, 30, 255];
    let got = answer(
        &mut rt,
        "(() => { window.log = []; window.oc = new OffscreenCanvas(4, 4); window.gl = oc.getContext('webgl2'); \
         const c2 = document.getElementById('c').getContext('2d'); c2.drawImage(oc, 0, 0); \
         log.push(Array.from(c2.getImageData(1, 1, 1, 1).data)); \
         const other = new OffscreenCanvas(2, 2).getContext('webgl'); \
         other.bindTexture(other.TEXTURE_2D, other.createTexture()); \
         other.texImage2D(other.TEXTURE_2D, 0, other.RGBA, other.RGBA, other.UNSIGNED_BYTE, oc); \
         gl.bindTexture(gl.TEXTURE_2D, gl.createTexture()); \
         gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, oc); \
         log.push(other.getError(), gl.getError()); \
         createImageBitmap(oc).then((b) => log.push([b.width, b.height])); \
         oc.convertToBlob().then((b) => log.push([b.type, b.size > 60])); \
         new OffscreenCanvas(0, 4).getContext('webgl').canvas.convertToBlob().catch((e) => log.push(e.name)); \
         return 0; })()",
    );
    assert_eq!(got, json!(0));
    // The blob comes some page time after the call.
    rt.run_due_tasks(Duration::from_secs(5));
    let later = rt.clock().now() + 100.0;
    rt.clock().advance_to(later);
    rt.run_due_tasks(Duration::from_secs(5));
    assert_eq!(
        answer(&mut rt, "log"),
        json!([
            [10, 200, 30, 255],
            0,
            0,
            [4, 4],
            "IndexSizeError",
            ["image/png", true]
        ])
    );
}

/// `transferToImageBitmap()`: the bitmap has the pixels of the drawing
/// buffer, and the context gets a new drawing buffer of the same size (the
/// sink makes it as it makes one of a new size, cleared).
#[test]
fn a_transfer_gives_the_drawing_buffer_away() {
    let (mut rt, recorder) = runtime();
    recorder.borrow_mut().pixel = [255, 0, 0, 255];
    let got = answer(
        &mut rt,
        "(() => { window.oc = new OffscreenCanvas(4, 2); window.gl = oc.getContext('webgl'); \
         gl.clear(gl.COLOR_BUFFER_BIT); const bitmap = oc.transferToImageBitmap(); \
         const c2 = document.getElementById('c').getContext('2d'); c2.drawImage(bitmap, 0, 0); \
         gl.clear(gl.COLOR_BUFFER_BIT); \
         return [bitmap.width, bitmap.height, Array.from(c2.getImageData(3, 1, 1, 1).data), gl.getError(), gl.isContextLost()]; })()",
    );
    assert_eq!(got, json!([4, 2, [255, 0, 0, 255], 0, false]));
    assert_eq!(recorder.borrow().resizes, [(1, 4, 2)]);
}

/// The script of a canvas with a context and a log of its context events.
const LOSS: &str = "(() => { window.log = []; window.oc = new OffscreenCanvas(4, 4); \
    window.gl = oc.getContext('webgl2'); \
    oc.addEventListener('webglcontextlost', (e) => { log.push([e.type, e.target === oc, e.constructor.name, e.cancelable, gl.isContextLost()]); if (window.cancel) e.preventDefault(); }); \
    oc.addEventListener('webglcontextrestored', (e) => log.push([e.type, e.target === oc, gl.isContextLost(), gl.drawingBufferWidth])); \
    return gl.isContextLost(); })()";

/// WebGL 1 §5.15 on an `OffscreenCanvas`: `webglcontextlost` fires at the
/// canvas in a task; a page that cancels it gets the context back.
#[test]
fn the_context_events_fire_at_the_offscreen_canvas() {
    let (mut rt, recorder) = runtime();
    assert_eq!(answer(&mut rt, LOSS), json!(false));
    answer(&mut rt, "window.cancel = true");
    rt.lose_webgl_contexts();
    assert_eq!(
        answer(
            &mut rt,
            "[gl.isContextLost(), gl.drawingBufferWidth, log.length]"
        ),
        json!([true, 0, 0])
    );
    rt.run_due_tasks(Duration::from_secs(5));
    assert_eq!(
        answer(&mut rt, "log.splice(0)"),
        json!([
            ["webglcontextlost", true, "WebGLContextEvent", true, true],
            ["webglcontextrestored", true, false, 4]
        ])
    );
    assert_eq!(recorder.borrow().contexts.len(), 1);
}

/// What a canvas with a lost context gives (Chrome 159, measured): no
/// bitmap, no blob, a transparent image, and `INVALID_OPERATION` as a
/// texture source. Its size can still change.
#[test]
fn a_lost_context_has_no_pixels() {
    let (mut rt, _recorder) = runtime();
    assert_eq!(answer(&mut rt, LOSS), json!(false));
    rt.lose_webgl_contexts();
    rt.run_due_tasks(Duration::from_secs(5));
    let got = answer(
        &mut rt,
        "(() => { const name = (f) => { try { return String(f()); } catch (e) { return e.name; } }; \
         const c2 = document.getElementById('c').getContext('2d'); c2.fillRect(0, 0, 4, 4); c2.drawImage(oc, 0, 0); \
         const other = new OffscreenCanvas(2, 2).getContext('webgl'); \
         other.bindTexture(other.TEXTURE_2D, other.createTexture()); \
         other.texImage2D(other.TEXTURE_2D, 0, other.RGBA, other.RGBA, other.UNSIGNED_BYTE, oc); \
         oc.convertToBlob().catch((e) => log.push(e.name)); \
         createImageBitmap(oc).then((b) => log.push([b.width, b.height])); \
         return [log.length, name(() => oc.transferToImageBitmap()), Array.from(c2.getImageData(1, 1, 1, 1).data), \
           other.getError(), (oc.width = 8, oc.width), gl.drawingBufferWidth]; })()",
    );
    assert_eq!(
        got,
        json!([1, "InvalidStateError", [0, 0, 0, 255], 1282, 8, 0])
    );
    rt.run_due_tasks(Duration::from_secs(5));
    assert_eq!(
        answer(&mut rt, "log.slice(1)"),
        json!(["NotReadableError", [4, 4]])
    );
}

/// The contexts of `OffscreenCanvas` objects count with those of the
/// elements (ADR 0060 section 6): the seventeenth context of a page loses
/// the oldest, and the event goes to its canvas.
#[test]
fn the_context_limit_counts_offscreen_canvases() {
    let (mut rt, recorder) = runtime();
    let got = answer(
        &mut rt,
        "(() => { window.list = []; window.lost = []; \
         for (let i = 0; i < 16; i++) { const oc = new OffscreenCanvas(2, 2); const gl = oc.getContext('webgl'); \
           oc.addEventListener('webglcontextlost', () => lost.push(i)); list.push([oc, gl]); } \
         const el = document.createElement('canvas').getContext('webgl'); \
         return [!!el, list.map(([, gl]) => gl.isContextLost()).indexOf(true), list.filter(([, gl]) => gl.isContextLost()).length]; })()",
    );
    assert_eq!(got, json!([true, 0, 1]));
    rt.run_due_tasks(Duration::from_secs(5));
    assert_eq!(answer(&mut rt, "lost"), json!([0]));
    assert_eq!(recorder.borrow().contexts.len(), 16);
}

/// An `OffscreenCanvas` that the script dropped is collected with its
/// context: the context ends in the sink and leaves the page's count, and
/// a loss that was waiting for it fires no event at a dead object.
#[test]
fn a_dropped_offscreen_canvas_frees_its_context() {
    let (mut rt, recorder) = runtime();
    let got = answer(
        &mut rt,
        "(() => { window.kept = new OffscreenCanvas(2, 2); window.keptGl = kept.getContext('webgl2'); \
         for (let i = 0; i < 5; i++) new OffscreenCanvas(64, 64).getContext('webgl2'); \
         (() => { const oc = new OffscreenCanvas(2, 2); const gl = oc.getContext('webgl'); \
           gl.getExtension('WEBGL_lose_context').loseContext(); })(); \
         return 0; })()",
    );
    assert_eq!(got, json!(0));
    assert_eq!(recorder.borrow().contexts.len(), 6);
    rt.collect();
    // The page counts the contexts at once; the sink ends them at the end
    // of the next task.
    assert_eq!(answer(&mut rt, "0"), json!(0));
    assert_eq!(recorder.borrow().contexts.len(), 1);
    // The task of the lost context finds no canvas.
    rt.run_due_tasks(Duration::from_secs(5));
    // A canvas that the script reaches only through its context stays.
    let got = answer(&mut rt, "(() => { window.kept = null; return 0; })()");
    assert_eq!(got, json!(0));
    rt.collect();
    assert_eq!(
        answer(&mut rt, "[keptGl.isContextLost(), keptGl.canvas.width]"),
        json!([false, 2])
    );
    assert_eq!(recorder.borrow().contexts.len(), 1);
}
