//! `structuredClone()` and the serialization behind `history.state` (M8
//! feature 8a1, ADR 0028 section 13): the cases of the Chromium probe
//! `tools/probes/web-structured-clone.json` (primitives, wrapper objects,
//! objects, arrays with holes, `Date`, `RegExp`, `Map`, `Set`, buffers,
//! typed arrays, `DataView`, errors, `DOMException`, transfer, the errors
//! and their messages, deep and wide graphs), each with and without the GC
//! stress mode; and checks that need more than one page.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

#[path = "structured_clone/cases.rs"]
mod cases;

mod common;

use common::{Departure, answer, expected, load, on_big_stack, probe_failures};

/// The values where swb departs from Chromium on purpose: (case, query
/// index, swb's value, why). None yet.
const SWB_VALUES: &[Departure] = &[];

/// Runs every probe case with and without the GC stress mode.
#[test]
fn probe_cases() {
    let failures = probe_failures(cases::CASES, SWB_VALUES);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A long array clones, and a graph deeper than the limit (1,000,000 levels)
/// fails with the `RangeError` without a stack overflow; the walks are
/// iterative. (The probe's `limits` case is not in `cases.rs`: the GC stress
/// mode takes minutes on graphs of 100,000 objects.)
#[test]
fn deep_and_wide_graphs_clone_iteratively() {
    on_big_stack(|| {
        let mut rt = load("<!DOCTYPE html><body>", false);
        let wide = "{ const a = []; for (let i = 0; i < 300000; i++) a.push({i, s: 'x' + i, d: [i]}); const c = structuredClone(a); [c.length, c[299999].s, c[5].d[0], c !== a]; }";
        assert_eq!(
            answer(&mut rt, wide),
            expected(r#"[300000, "x299999", 5, true]"#)
        );
        let deep = "{ let o = {}; const root = o; for (let i = 0; i < 1500; i++) { o.n = [{}]; o = o.n[0]; } const c = structuredClone(root); let d = 0, p = c; while (p.n) { p = p.n[0]; d++; } d; }";
        assert_eq!(answer(&mut rt, deep), expected("1500"));
        let too_deep = "{ let o = {}; const root = o; for (let i = 0; i < 1000000; i++) { o.n = {}; o = o.n; } try { structuredClone(root); 'cloned'; } catch (e) { e.name + ':' + e.message; } }";
        assert_eq!(
            answer(&mut rt, too_deep),
            expected(
                r#""RangeError:Failed to execute 'structuredClone' on 'Window': Maximum call stack size exceeded""#
            )
        );
    });
}

/// A graph of many shared references and cycles keeps its shape, and the
/// clone does not refer to the original.
#[test]
fn shared_references_and_cycles_keep_their_shape() {
    on_big_stack(|| {
        let mut rt = load("<!DOCTYPE html><body>", true);
        let source = "{ const shared = {k: 1}; const ring = []; for (let i = 0; i < 50; i++) ring.push({shared, next: null, i}); for (let i = 0; i < 50; i++) ring[i].next = ring[(i + 1) % 50]; const m = new Map([[shared, ring]]); const c = structuredClone({ring, m, shared}); const k = [...c.m.keys()][0]; [c.ring[49].next === c.ring[0], c.ring.every((r) => r.shared === c.shared), k === c.shared, c.m.get(k) === c.ring, c.shared !== shared, c.ring[7].next.i]; }";
        assert_eq!(
            answer(&mut rt, source),
            expected("[true, true, true, true, true, 8]")
        );
    });
}

/// A runtime of an empty page with a canvas budget (an `ImageBitmap` needs
/// one).
fn runtime_with_canvases() -> swb_web::ScriptRuntime {
    let mut doc = common::TestDocument::parsing("<!DOCTYPE html><body>");
    doc.canvases = Some(swb_canvas::DocumentCanvasState::default());
    common::load_with(doc, false, swb_web::ClockMode::Virtual)
}

/// What the tests of bitmaps share: a bitmap of one color, the first pixel
/// of an image source, and the name and message of an error.
const BITMAPS: &str = "const bmp = (css) => { const c = new OffscreenCanvas(2, 2); const x = c.getContext('2d'); \
     x.fillStyle = css; x.fillRect(0, 0, 2, 2); return c.transferToImageBitmap(); }; \
     const look = (s) => { const c = new OffscreenCanvas(2, 2); const x = c.getContext('2d'); x.drawImage(s, 0, 0); \
     return Array.from(x.getImageData(0, 0, 1, 1).data); }; \
     const msg = (f) => { try { f(); return 'no error'; } catch (e) { return e.name + ': ' + e.message; } };";

/// HTML "`ImageBitmap`", serialization and transfer steps (ADR 0183 section
/// 3): a clone is a new bitmap with the same pixels; a transfer closes the
/// source, also when the message does not hold it; the clone keeps shared
/// references. Chrome 159 measured (`bitmap-messages`).
#[test]
fn an_image_bitmap_clones_and_moves() {
    let mut rt = runtime_with_canvases();
    let got = answer(
        &mut rt,
        &format!(
            "(() => {{ {BITMAPS} const b = bmp('rgb(255, 0, 0)'); const c = structuredClone(b); \
             const first = [c !== b, String(c), c.width, c.height, look(c), b.width]; \
             const m = structuredClone({{x: b, y: [b]}}, {{transfer: [b]}}); \
             const moved = [m.x === m.y[0], m.x.width, look(m.x), b.width, b.height]; \
             const d = bmp('rgb(0, 0, 255)'); structuredClone(1, {{transfer: [d]}}); \
             return [first, moved, [d.width, d.height]]; }})()"
        ),
    );
    assert_eq!(
        got,
        expected(
            r#"[[true, "[object ImageBitmap]", 2, 2, [255, 0, 0, 255], 2],
                [true, 2, [255, 0, 0, 255], 0, 0], [0, 0]]"#
        )
    );
}

/// The errors of a bitmap in a message, with Chrome's words: a closed
/// bitmap in the message comes before a closed one in the transfer list,
/// and a failed call moves nothing.
#[test]
fn a_closed_image_bitmap_does_not_clone() {
    let mut rt = runtime_with_canvases();
    let got = answer(
        &mut rt,
        &format!(
            "(() => {{ {BITMAPS} const b = bmp('red'); b.close(); const live = bmp('red'); \
             return [msg(() => structuredClone(b)), msg(() => structuredClone(1, {{transfer: [b]}})), \
               msg(() => structuredClone({{b}}, {{transfer: [b]}})), \
               msg(() => structuredClone(1, {{transfer: [live, live]}})), live.width, \
               msg(() => structuredClone(live, {{transfer: [live, b]}})), live.width]; }})()"
        ),
    );
    let prefix = "DataCloneError: Failed to execute 'structuredClone' on 'Window': ";
    assert_eq!(
        got,
        serde_json::json!([
            format!("{prefix}An ImageBitmap is detached and could not be cloned."),
            format!("{prefix}ImageBitmap at index 0 is already detached."),
            format!("{prefix}An ImageBitmap is detached and could not be cloned."),
            format!("{prefix}ImageBitmap at index 1 is a duplicate of an earlier ImageBitmap."),
            2,
            format!("{prefix}ImageBitmap at index 1 is already detached."),
            2,
        ])
    );
}

/// The state of a history entry takes a bitmap: the session history is in
/// memory (Chrome 159, measured).
#[test]
fn the_state_of_a_history_entry_takes_an_image_bitmap() {
    let mut rt = runtime_with_canvases();
    let got = answer(
        &mut rt,
        &format!(
            "(() => {{ {BITMAPS} return msg(() => history.replaceState({{b: bmp('rgb(0, 255, 0)')}}, '')); }})()"
        ),
    );
    assert_eq!(got, expected(r#""no error""#));
}

/// HTML "the `OffscreenCanvas` interface", transfer steps (ADR 0183 section
/// 3): a canvas without a context moves and does not clone; the source is
/// detached (a size of 0, no context, no pixels), also when the message
/// does not hold it. The words are Chrome's (case `offscreen-transfer`).
#[test]
fn an_offscreen_canvas_moves_and_does_not_clone() {
    let mut rt = runtime_with_canvases();
    let got = answer(
        &mut rt,
        &format!(
            "(() => {{ {BITMAPS} const o = new OffscreenCanvas(3, 2); \
             const r = structuredClone({{a: o, b: o}}, {{transfer: [o]}}); \
             const moved = [String(r.a), r.a === r.b, r.a !== o, r.a.width, r.a.height, o.width, o.height]; \
             const dead = [msg(() => o.getContext('2d')), msg(() => o.transferToImageBitmap()), \
               msg(() => look(o)).replace(/^.*: /, ''), msg(() => {{ o.width = 5; }}), o.width, o.height, \
               msg(() => structuredClone(o, {{transfer: [o]}})), msg(() => structuredClone(1, {{transfer: [o]}}))]; \
             const p = new OffscreenCanvas(1, 1); structuredClone(1, {{transfer: [p]}}); \
             r.a.getContext('2d').fillRect(0, 0, 3, 2); \
             return [moved, dead, p.width, look(r.a)]; }})()"
        ),
    );
    let invalid = "InvalidStateError: Failed to execute";
    let clone = "DataCloneError: Failed to execute 'structuredClone' on 'Window': ";
    assert_eq!(
        got,
        serde_json::json!([
            ["[object OffscreenCanvas]", true, true, 3, 2, 0, 0],
            [
                format!(
                    "{invalid} 'getContext' on 'OffscreenCanvas': OffscreenCanvas object is detached"
                ),
                format!(
                    "{invalid} 'transferToImageBitmap' on 'OffscreenCanvas': Cannot transfer an ImageBitmap from a detached OffscreenCanvas"
                ),
                "The image source is detached".to_owned(),
                "no error",
                5,
                0,
                format!(
                    "{clone}An OffscreenCanvas could not be transferred because it was detached."
                ),
                format!("{clone}OffscreenCanvas at index 0 is already detached."),
            ],
            0,
            [0, 0, 0, 255],
        ])
    );
}

/// The errors of a canvas that cannot move, with Chrome's words: not in the
/// transfer list, with a context, twice in the list. A failed call
/// detaches nothing.
#[test]
fn an_offscreen_canvas_with_a_context_does_not_move() {
    let mut rt = runtime_with_canvases();
    let got = answer(
        &mut rt,
        &format!(
            "(() => {{ {BITMAPS} const o = new OffscreenCanvas(2, 2); o.getContext('2d'); \
             const free = new OffscreenCanvas(4, 4); \
             return [msg(() => structuredClone(new OffscreenCanvas(1, 1))), \
               msg(() => structuredClone(o, {{transfer: [o]}})), msg(() => structuredClone(1, {{transfer: [o]}})), \
               msg(() => structuredClone(1, {{transfer: [free, free]}})), \
               msg(() => structuredClone(free, {{transfer: [free, o]}})), o.width, free.width]; }})()"
        ),
    );
    let on = "Failed to execute 'structuredClone' on 'Window': ";
    assert_eq!(
        got,
        serde_json::json!([
            format!(
                "DataCloneError: {on}An OffscreenCanvas could not be cloned because it was not transferred."
            ),
            format!(
                "InvalidStateError: {on}An OffscreenCanvas could not be transferred because it had a rendering context."
            ),
            format!("InvalidStateError: {on}OffscreenCanvas at index 0 has an associated context."),
            format!(
                "DataCloneError: {on}OffscreenCanvas at index 1 is a duplicate of an earlier OffscreenCanvas."
            ),
            format!("InvalidStateError: {on}OffscreenCanvas at index 1 has an associated context."),
            2,
            4,
        ])
    );
}

/// `transferControlToOffscreen()` (HTML; ADR 0183 section 3): the element
/// gets no context and no new size from its IDL attributes; the frames of
/// its `OffscreenCanvas` reach it at a rendering update, not at the draw,
/// and its `width` attribute follows the size of a frame. The link moves
/// with the canvas in a transfer.
#[test]
fn a_placeholder_canvas_takes_the_frames_at_a_rendering_update() {
    let mut rt = runtime_with_canvases();
    let got = answer(
        &mut rt,
        &format!(
            "(() => {{ {BITMAPS} globalThis.look = look; globalThis.c = document.createElement('canvas'); \
             c.width = 6; c.height = 4; \
             globalThis.oc = c.transferControlToOffscreen(); \
             const first = [String(oc), oc.width, oc.height, msg(() => c.getContext('2d')), \
               msg(() => c.transferControlToOffscreen()), msg(() => {{ c.width = 9; }}), c.width]; \
             const d = document.createElement('canvas'); d.getContext('2d'); \
             globalThis.x = oc.getContext('2d'); x.fillStyle = 'rgb(255, 0, 0)'; x.fillRect(0, 0, 6, 4); \
             return [first, msg(() => d.transferControlToOffscreen()), look(c), look(oc)]; }})()"
        ),
    );
    let invalid = "InvalidStateError: Failed to";
    assert_eq!(
        got,
        serde_json::json!([
            [
                "[object OffscreenCanvas]",
                6,
                4,
                format!(
                    "{invalid} execute 'getContext' on 'HTMLCanvasElement': Cannot get context from a canvas that has transferred its control to offscreen."
                ),
                format!(
                    "{invalid} execute 'transferControlToOffscreen' on 'HTMLCanvasElement': Cannot transfer control from a canvas for more than one time."
                ),
                format!(
                    "{invalid} set the 'width' property on 'HTMLCanvasElement': Cannot resize canvas after call to transferControlToOffscreen()."
                ),
                6
            ],
            format!(
                "{invalid} execute 'transferControlToOffscreen' on 'HTMLCanvasElement': Cannot transfer control from a canvas that has a rendering context."
            ),
            [0, 0, 0, 0],
            [255, 0, 0, 255],
        ])
    );
    assert!(rt.has_canvas_frames());
    rt.push_canvas_frames();
    assert!(!rt.has_canvas_frames());
    assert_eq!(answer(&mut rt, "look(c)"), expected("[255, 0, 0, 255]"));
    // A new size: the element has it after the update, with a cleared image.
    assert_eq!(
        answer(&mut rt, "(oc.width = 8, [c.width, look(c)])"),
        expected("[6, [255, 0, 0, 255]]")
    );
    rt.push_canvas_frames();
    rt.sync_placeholder_sizes();
    assert_eq!(
        answer(
            &mut rt,
            "[c.width, c.getAttribute('width'), c.height, look(c)]"
        ),
        expected(r#"[8, "8", 4, [0, 0, 0, 0]]"#)
    );
    // The canvas of a placeholder moves with its link to the element.
    let got = answer(
        &mut rt,
        "(() => { globalThis.e = document.createElement('canvas'); e.width = 2; e.height = 2; \
         const o = e.transferControlToOffscreen(); const r = structuredClone(o, {transfer: [o]}); \
         const y = r.getContext('2d'); y.fillStyle = 'rgb(0, 0, 255)'; y.fillRect(0, 0, 2, 2); \
         return [o.width, r.width]; })()",
    );
    assert_eq!(got, expected("[0, 2]"));
    rt.push_canvas_frames();
    assert_eq!(answer(&mut rt, "look(e)"), expected("[0, 0, 255, 255]"));
}
