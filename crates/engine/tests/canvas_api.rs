//! The parts of the 2D canvas of ADR 0167: text metrics, `Path2D`,
//! `roundRect`, patterns, shadows, `filter`, `toBlob`, `ImageBitmap` and
//! `OffscreenCanvas`. The values are Chromium's answers (measured with
//! headless Chrome), with a tolerance where a pixel is anti-aliased or blurred.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use swb_net::{Request, Response};

use common::{LoggedSite, answer, on_page_thread, png_response, pump_for, render_viewport, rgb};

fn serve(request: &Request) -> Option<Response> {
    match request.url.as_str() {
        "http://b.test/x.png" => Some(png_response(&request.url, false)),
        _ => None,
    }
}

fn open(page_html: &str) -> (swb_engine::Page, Arc<LoggedSite>) {
    common::open_site(page_html, serve)
}

/// A page with a 40 by 40 canvas `c`, its context `x`, and `px(x, y)`.
const PAGE: &str = "<!DOCTYPE html><canvas id=c width=40 height=40></canvas>\
    <img id=far src='http://b.test/x.png'><script>\
    const c = document.getElementById('c'), x = c.getContext('2d');\
    const px = (a, b, k = x) => Array.from(k.getImageData(a, b, 1, 1).data);\
    const reset = () => { x.reset(); };\
    const error = f => { try { f(); return 'none'; } catch (e) { return e.name; } };\
    window.log = [];</script>";

/// The value of the script `body` (the body of a function).
fn run(page: &mut swb_engine::Page, body: &str) -> Value {
    answer(page, &format!("(() => {{ reset(); {body} }})()"))
}

/// Runs the tasks of 50 ms of page time (a blob comes some ms after its call).
fn run_tasks(page: &mut swb_engine::Page) {
    page.run_event_loop(Duration::from_millis(50), Duration::from_secs(20));
}

/// The values of `got` differ from `want` by at most `tolerance`.
fn near(got: &Value, want: &[i64], tolerance: i64) {
    let got: Vec<i64> = got
        .as_array()
        .unwrap_or_else(|| panic!("not a list: {got}"))
        .iter()
        .map(|v| v.as_f64().unwrap() as i64)
        .collect();
    assert!(
        got.len() == want.len()
            && got
                .iter()
                .zip(want)
                .all(|(a, b)| (a - b).abs() <= tolerance),
        "got {got:?}, want {want:?}"
    );
}

#[test]
fn text_metrics_and_text_styles() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        // The empty string has no ink but the font's box; spacing adds one
        // step for each character; a word space for each space.
        assert_eq!(
            run(
                &mut page,
                "x.font = '20px serif'; const e = x.measureText(''); \
                 const a = x.measureText('Hg').width; x.letterSpacing = '5px'; \
                 const b = x.measureText('Hg').width; x.letterSpacing = '-2px'; \
                 const c2 = x.measureText('Hg').width; x.letterSpacing = 'bogus'; \
                 const d = x.letterSpacing; x.letterSpacing = '0px'; \
                 const s0 = x.measureText('a b c').width; x.wordSpacing = '10px'; \
                 const s1 = x.measureText('a b c').width; \
                 return [e.width, e.actualBoundingBoxAscent, e.fontBoundingBoxAscent > 10, \
                 Math.round(b - a), Math.round(c2 - a), d, Math.round(s1 - s0), \
                 x.measureText('Hg') instanceof TextMetrics]"
            ),
            json!([0, 0, true, 10, -4, "-2px", 20, true])
        );
        // The box: ink to the right of the start, `center` shifts it left.
        assert_eq!(
            run(
                &mut page,
                "x.font = '20px serif'; const m = x.measureText('Hg'); \
                 x.textAlign = 'center'; const n = x.measureText('Hg'); \
                 x.textAlign = 'start'; x.textBaseline = 'alphabetic'; \
                 return [m.actualBoundingBoxAscent > 10, m.actualBoundingBoxDescent > 2, \
                 Math.round(n.actualBoundingBoxLeft - m.actualBoundingBoxLeft - m.width / 2), \
                 Math.abs(m.hangingBaseline - 0.8 * m.fontBoundingBoxAscent) < 0.01, \
                 m.alphabeticBaseline, m.ideographicBaseline < 0]"
            ),
            json!([true, true, 0, true, 0, true])
        );
        // Attributes and their defaults. `lang` builds the font again from `font`, which
        // loses `fontStretch` (Chromium 148).
        assert_eq!(
            run(
                &mut page,
                "const d = [x.letterSpacing, x.wordSpacing, x.fontKerning, x.fontStretch, \
                 x.fontVariantCaps, x.textRendering, x.lang]; x.fontKerning = 'none'; \
                 x.fontStretch = 'condensed'; x.fontVariantCaps = 'small-caps'; \
                 x.textRendering = 'optimizeSpeed'; x.lang = 'de'; \
                 return [d, x.fontKerning, x.fontStretch, x.fontVariantCaps, \
                 x.textRendering, x.lang]"
            ),
            json!([
                ["0px", "0px", "auto", "normal", "normal", "auto", "inherit"],
                "none",
                "normal",
                "small-caps",
                "optimizeSpeed",
                "de"
            ])
        );
        // `strokeText` draws outlines in the stroke style.
        assert_eq!(
            run(
                &mut page,
                "x.font = '30px serif'; x.strokeStyle = '#f00'; x.strokeText('O', 5, 30); \
                 const d = x.getImageData(0, 0, 40, 40).data; let red = 0, other = 0; \
                 for (let i = 0; i < d.length; i += 4) { if (d[i + 3] === 0) continue; \
                 if (d[i] > 200 && d[i + 1] < 40) red++; else other++; } \
                 return [red > 20, other]"
            ),
            json!([true, 0])
        );
    });
}

#[test]
fn path2d_round_rect_and_hit_tests() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        assert_eq!(
            run(
                &mut page,
                "const p = new Path2D(); p.rect(2, 2, 10, 10); \
                 const q = new Path2D('M20 2 h10 v10 h-10 z'); \
                 const both = new Path2D(p); both.addPath(q); \
                 x.fill(both); \
                 return [px(5, 5)[3], px(25, 5)[3], px(16, 5)[3], x.isPointInPath(p, 5, 5), \
                 x.isPointInPath(p, 25, 5), x.isPointInPath(5, 5), \
                 x.isPointInStroke(p, 2, 10), new Path2D('garbage') instanceof Path2D]"
            ),
            json!([255, 255, 0, true, false, false, true, true])
        );
        // The path keeps what precedes the first error; a clip with a path;
        // the current path is not changed by `stroke(path)`.
        assert_eq!(
            run(
                &mut page,
                "x.clip(new Path2D('M0 0 H10 V10 H0 Z X 1 1')); x.fillRect(0, 0, 40, 40); \
                 const a = [px(5, 5)[3], px(15, 5)[3]]; reset(); \
                 x.rect(20, 20, 4, 4); x.stroke(new Path2D('M0 0 L9 9')); x.fill(); \
                 return [a, px(22, 22)[3], error(() => x.fill(null)), \
                 error(() => x.stroke(1)), error(() => x.fill({}))]"
            ),
            json!([[255, 0], 255, "TypeError", "TypeError", "TypeError"])
        );
        // A radius is clamped to a circle; corners stay empty.
        assert_eq!(
            run(
                &mut page,
                "x.beginPath(); x.roundRect(0, 0, 20, 20, 100); x.fill(); \
                 const a = [px(0, 0)[3], px(10, 10)[3], px(10, 0)[3] > 200]; reset(); \
                 x.beginPath(); x.roundRect(0, 0, 20, 20, [10, 0]); x.fill(); \
                 return [a, px(0, 0)[3], px(19, 0)[3], px(0, 19)[3], px(19, 19)[3], \
                 error(() => x.roundRect(0, 0, 9, 9, -1)), \
                 error(() => x.roundRect(0, 0, 9, 9, [1, 2, 3, 4, 5])), \
                 error(() => x.roundRect(0, 0, 9, 9, []))]"
            ),
            json!([
                [0, 255, true],
                0,
                255,
                255,
                0,
                "RangeError",
                "RangeError",
                "RangeError"
            ])
        );
    });
}

#[test]
fn patterns_repeat_transform_and_taint() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        pump_for(&mut page, Duration::from_millis(200));
        // 2 by 2: red at (0, 0), blue at (1, 1).
        let tile = "const t = document.createElement('canvas'); t.width = t.height = 2; \
                    const g = t.getContext('2d'); g.fillStyle = '#f00'; g.fillRect(0, 0, 1, 1); \
                    g.fillStyle = '#00f'; g.fillRect(1, 1, 1, 1);";
        assert_eq!(
            run(
                &mut page,
                &format!(
                    "{tile} const p = x.createPattern(t, 'repeat'); x.fillStyle = p; \
                     x.fillRect(0, 0, 8, 8); \
                     const a = [px(0, 0), px(1, 1), px(1, 0)[3], px(2, 2), x.fillStyle === p, \
                     String(x.fillStyle)]; reset(); \
                     x.fillStyle = x.createPattern(t, 'no-repeat'); x.fillRect(0, 0, 8, 8); \
                     a.push(px(2, 2)[3]); reset(); \
                     x.fillStyle = x.createPattern(t, 'repeat-x'); x.fillRect(0, 0, 8, 8); \
                     a.push(px(2, 0)[0], px(0, 2)[3]); return a;"
                )
            ),
            json!([
                [255, 0, 0, 255],
                [0, 0, 255, 255],
                0,
                [255, 0, 0, 255],
                true,
                "[object CanvasPattern]",
                0,
                255,
                0
            ])
        );
        assert_eq!(
            run(
                &mut page,
                &format!(
                    "{tile} x.imageSmoothingEnabled = false; const p = x.createPattern(t, null); \
                     p.setTransform({{a: 2, d: 2, e: 1}}); x.fillStyle = p; \
                     x.fillRect(0, 0, 8, 8); \
                     return [px(0, 0)[0], px(1, 0)[0], px(2, 0)[0], px(3, 0)[3], \
                     error(() => x.createPattern(t, 'bogus')), \
                     x.createPattern(new Image(), 'repeat'), \
                     error(() => x.createPattern(document.createElement('div'), 'repeat'))];"
                )
            ),
            json!([0, 255, 255, 0, "SyntaxError", null, "TypeError"])
        );
        // A canvas without a context has no pixels: a pattern of it draws nothing and
        // takes no memory, however large it is.
        assert_eq!(
            run(
                &mut page,
                "const e = document.createElement('canvas'); e.width = e.height = 4096; \
                 const kept = []; for (let i = 0; i < 300; i++) \
                 kept.push(x.createPattern(e, 'repeat')); \
                 x.fillStyle = kept[299]; x.fillRect(0, 0, 8, 8); \
                 return [kept.includes(null), px(1, 1)[3]]"
            ),
            json!([false, 0])
        );
        // A shadow that no layer can hold does not use up the work of the task.
        assert_eq!(
            run(
                &mut page,
                "x.filter = 'drop-shadow(1e9px 0 red)'; x.fillRect(0, 0, 10, 10); \
                 x.filter = 'none'; x.fillStyle = '#0f0'; x.fillRect(0, 0, 5, 5); \
                 return px(2, 2)"
            ),
            json!([0, 255, 0, 255])
        );
        // A pattern of another origin's image taints the canvas when set.
        assert_eq!(
            run(
                &mut page,
                "const p = x.createPattern(document.getElementById('far'), 'repeat'); \
                 const before = error(() => px(0, 0)); x.strokeStyle = p; \
                 return [before, error(() => px(0, 0))]"
            ),
            json!(["none", "SecurityError"])
        );
    });
}

#[test]
fn shadows_and_filters_match_chromium() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        assert_eq!(
            run(
                &mut page,
                "const d = [x.shadowColor, x.shadowBlur, x.shadowOffsetX, x.filter]; \
                 x.shadowColor = 'rgba(1,2,3,0.5)'; x.shadowBlur = -1; x.shadowBlur = NaN; \
                 x.shadowOffsetX = 3; x.filter = 'bogus'; x.filter = ''; \
                 x.filter = ' none '; \
                 return [d, x.shadowColor, x.shadowBlur, x.shadowOffsetX, x.filter]"
            ),
            json!([
                ["rgba(0, 0, 0, 0)", 0, 0, "none"],
                "rgba(1, 2, 3, 0.5)",
                0,
                3,
                " none "
            ])
        );
        // A shadow of blur 8 next to a 10 px wide rectangle: Chromium's row.
        let row = run(
            &mut page,
            "x.shadowColor = '#000'; x.shadowBlur = 8; x.shadowOffsetX = 100; \
             x.fillRect(-90, 10, 10, 20); \
             return Array.from({length: 20}, (_, i) => px(i, 20)[3]);",
        );
        near(
            &row,
            &[
                2, 4, 9, 15, 25, 37, 53, 71, 92, 115, 136, 156, 172, 184, 191, 191, 184, 172, 156,
                136,
            ],
            // swb's blur follows the rows of Chromium 148 (`canvas_effects.rs`).
            8,
        );
        // `filter: blur(2px)` of a rectangle from 10 to 20, from x = 2.
        let row = run(
            &mut page,
            "x.filter = 'blur(2px)'; x.fillRect(10, 10, 10, 20); \
             return Array.from({length: 24}, (_, i) => px(i + 2, 20)[3]);",
        );
        near(
            &row,
            &[
                0, 0, 0, 3, 13, 32, 64, 105, 150, 191, 223, 242, 252, 252, 242, 223, 191, 150, 105,
                64, 32, 13, 3, 0,
            ],
            6,
        );
        // Colour filters and `drop-shadow`.
        let got = run(
            &mut page,
            "x.filter = 'brightness(0.5)'; x.fillStyle = 'rgb(200,100,50)'; \
             x.fillRect(0, 0, 4, 4); const a = px(1, 1); reset(); \
             x.filter = 'drop-shadow(10px 0px 0px red)'; x.fillRect(0, 0, 4, 4); \
             return [...a, ...px(11, 1)];",
        );
        near(&got, &[100, 50, 25, 255, 255, 0, 0, 255], 2);
    });
}

#[test]
fn image_bitmaps_offscreen_canvases_and_blobs() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        pump_for(&mut page, Duration::from_millis(200));
        let setup = "const s = document.createElement('canvas'); s.width = s.height = 4; \
             const g = s.getContext('2d'); g.fillStyle = '#f00'; g.fillRect(0, 0, 4, 4); \
             const log = window.log = [];";
        run(
            &mut page,
            &format!(
                "{setup} \
                 createImageBitmap(s, 1, 1, 4, 2).then(b => {{ \
                   x.drawImage(b, 0, 0); log.push(b.width, b.height, px(0, 0)[0], px(3, 0)[3]); \
                   b.close(); log.push(b.width, error(() => x.drawImage(b, 0, 0))); \
                 }}); \
                 createImageBitmap(s, {{resizeWidth: 8}}).then(b => log.push(b.width, b.height)); \
                 createImageBitmap(s, 0, 0, 0, 1).catch(e => log.push(e.name)); \
                 createImageBitmap(s, {{resizeWidth: 0}}).catch(e => log.push(e.name)); \
                 createImageBitmap({{}}).catch(e => log.push(e.name)); \
                 createImageBitmap(new Blob(['x'])).catch(e => log.push(e.name)); \
                 s.toBlob(b => log.push(b.type, b.size > 20), 'image/jpeg'); \
                 s.toBlob(b => log.push(b.type), 'x/y'); \
                 const o = new OffscreenCanvas(10, 20); \
                 log.push(error(() => o.transferToImageBitmap())); \
                 const k = o.getContext('2d'); \
                 log.push(k instanceof OffscreenCanvasRenderingContext2D, k.canvas === o, \
                   o.getContext('2d') === k, o.getContext('webgl')); \
                 k.fillStyle = '#00f'; k.fillRect(0, 0, 10, 20); \
                 x.drawImage(o, 20, 20); log.push(px(25, 25)[2]); \
                 const moved = o.transferToImageBitmap(); \
                 log.push(moved.width, moved.height, px(5, 5, k)[3]); \
                 o.convertToBlob().then(b => log.push(b.type)); \
                 return 1;"
            ),
        );
        run_tasks(&mut page);
        let log = answer(&mut page, "window.log.map(String)");
        let mut got: Vec<&str> = log
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        got.sort_unstable();
        let mut want = vec![
            "InvalidStateError",
            "true",
            "true",
            "true",
            "null",
            "255",
            "10",
            "20",
            "0",
            "4",
            "2",
            "255",
            "0",
            "0",
            "InvalidStateError",
            "8",
            "8",
            "RangeError",
            "InvalidStateError",
            "TypeError",
            "InvalidStateError",
            "image/jpeg",
            "true",
            "image/png",
            "image/png",
        ];
        want.sort_unstable();
        assert_eq!(got, want);
    });
}

#[test]
fn hostile_sizes_and_numbers_do_not_panic() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        assert_eq!(
            run(
                &mut page,
                "x.shadowColor = '#000'; x.shadowBlur = 1e9; x.shadowOffsetX = 1e9; \
                 x.fillRect(0, 0, 40, 40); x.filter = 'blur(1000000000px)'; \
                 x.fillRect(NaN, 0, Infinity, 3); x.fillRect(0, 0, 1e300, 1e300); reset(); \
                 const t = new OffscreenCanvas(1, 1); \
                 x.fillStyle = x.createPattern(t, 'repeat'); x.fillRect(0, 0, 40, 40); \
                 x.roundRect(0, 0, NaN, 5, 3); x.roundRect(1e308, 1e308, -1e308, 5, 1e308); \
                 x.stroke(); const p = new Path2D('M0 0 ' + 'L1 1 '.repeat(200000)); \
                 x.stroke(p); p.addPath(p); p.addPath(p, {a: NaN}); \
                 new OffscreenCanvas(1e9, 1e9).getContext('2d').fillRect(0, 0, 5, 5); \
                 for (let i = 0; i < 2000; i++) new OffscreenCanvas(500, 500); \
                 x.letterSpacing = '1e300px'; x.fillText('a', 0, 10); \
                 x.measureText('x'.repeat(100000)); return 1;"
            ),
            1
        );
    });
}

#[test]
fn large_sources_and_full_budgets_do_not_abort_or_stick() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        // A source without a bitmap that is far past the limits.
        run(
            &mut page,
            "const log = window.log = []; \
             const s = document.createElement('canvas'); s.width = s.height = 20000000; \
             log.push(x.createPattern(s, 'repeat')); \
             createImageBitmap(s).catch(e => log.push(e.name)); \
             const o = new OffscreenCanvas(20000, 20000); o.getContext('2d'); \
             log.push(error(() => o.transferToImageBitmap())); return 1;",
        );
        pump_for(&mut page, Duration::from_millis(200));
        assert_eq!(
            answer(&mut page, "window.log.map(String).sort()"),
            // Chromium has a pattern of it too.
            json!([
                "InvalidStateError",
                "UnknownError",
                "[object CanvasPattern]"
            ])
        );
        // Patterns of one unchanged image share its bytes, and dead ones
        // give theirs back.
        assert_eq!(
            run(
                &mut page,
                "const t = document.createElement('canvas'); t.width = t.height = 1024; \
                 t.getContext('2d').fillRect(0, 0, 1, 1); let nulls = 0; \
                 for (let i = 0; i < 400; i++) { \
                   const p = x.createPattern(t, 'repeat'); \
                   if (p) x.fillStyle = p; else nulls++; } \
                 const e = document.createElement('canvas'); e.width = e.height = 1024; \
                 for (let i = 0; i < 400; i++) { \
                   const p = x.createPattern(e, 'repeat'); \
                   if (p) x.fillStyle = p; else nulls++; } \
                 return nulls;"
            ),
            json!(0)
        );
        // Dead offscreen canvases are collected when a new one does not fit.
        assert_eq!(
            run(
                &mut page,
                "let failed = 0; for (let i = 0; i < 200; i++) { \
                   const c = new OffscreenCanvas(300, 150); c.width = 4096; c.height = 4096; \
                   const k = c.getContext('2d'); k.fillRect(0, 0, 1, 1); \
                   if (k.getImageData(0, 0, 1, 1).data[3] !== 255) failed++; } \
                 return failed;"
            ),
            json!(0)
        );
    });
}

#[test]
fn shadows_blank_blobs_and_empty_text_match_chromium() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        assert_eq!(
            run(
                &mut page,
                "c.width = 800; c.height = 600; x.shadowColor = '#000'; x.shadowBlur = 4; \
                 for (let i = 0; i < 300; i++) x.fillText('label', (i % 10) * 80, 10 + (i / 10 | 0) * 18); \
                 x.shadowColor = 'transparent'; x.fillRect(0, 580, 10, 10); \
                 const a = px(5, 585)[3]; c.width = c.height = 40; return a;"
            ),
            json!(255)
        );
        run(
            &mut page,
            "const log = window.log = []; const e = document.createElement('canvas'); \
             log.push(e.toDataURL('image/jpeg').slice(0, 22)); \
             log.push(e.toDataURL().slice(0, 21)); \
             e.toBlob(b => log.push(b.type), 'image/jpeg'); return 1;",
        );
        run_tasks(&mut page);
        assert_eq!(
            answer(&mut page, "window.log"),
            json!([
                "data:image/jpeg;base64",
                "data:image/png;base64",
                "image/jpeg"
            ])
        );
        // The font box of the empty text is that of any text.
        assert_eq!(
            run(
                &mut page,
                "const a = x.measureText(''), b = x.measureText('Hg'); \
                 return [a.fontBoundingBoxAscent === b.fontBoundingBoxAscent, \
                 a.fontBoundingBoxAscent, a.fontBoundingBoxDescent];"
            ),
            json!([true, 9, 2])
        );
        // A path made from another one is its own.
        assert_eq!(
            run(
                &mut page,
                "const p = new Path2D(); p.rect(0, 0, 5, 5); const q = new Path2D(p); \
                 q.rect(10, 10, 5, 5); p.rect(20, 20, 5, 5); \
                 return [x.isPointInPath(q, 12, 12), x.isPointInPath(p, 12, 12), \
                 x.isPointInPath(q, 22, 22), x.isPointInPath(q, 2, 2)];"
            ),
            json!([true, false, false, true])
        );
    });
}

/// A page whose canvas `p` (at the top left of the viewport) gave its
/// control to a worker. The worker fills the canvas green in the task of
/// the message that brings it, and with `color` in an animation frame
/// callback for each later message.
const WORKER_PAGE: &str = "<!DOCTYPE html><body style='margin:0'>\
    <canvas id=p width=40 height=40 style='display:block'></canvas><script>\
    const p = document.getElementById('p');\
    const source = `let x; onmessage = (e) => {\
      if (e.data.canvas) { x = e.data.canvas.getContext('2d'); x.fillStyle = 'rgb(0, 255, 0)';\
        x.fillRect(0, 0, 40, 40); return; }\
      requestAnimationFrame(() => { x.fillStyle = e.data.color; x.fillRect(0, 0, 40, 40); });\
    };`;\
    const w = new Worker(URL.createObjectURL(new Blob([source])));\
    const oc = p.transferControlToOffscreen();\
    w.postMessage({canvas: oc}, [oc]);\
    const error = f => { try { f(); return 'none'; } catch (e) { return e.name; } };\
    </script>";

/// Runs the page, 50 ms of its time at a step, until the pixel (10, 10) of
/// its render is `color`.
fn until_painted(page: &mut swb_engine::Page, color: (u8, u8, u8)) {
    let end = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        page.run_event_loop(Duration::from_millis(50), Duration::from_secs(5));
        let seen = rgb(&render_viewport(page), 10, 10);
        if seen == color {
            return;
        }
        assert!(
            std::time::Instant::now() < end,
            "the canvas shows {seen:?}, not {color:?}: {:?}",
            page.console_messages()
        );
    }
}

/// ADR 0183 section 3: the frames of a canvas in a worker reach the
/// placeholder element at the worker's rendering updates, after a draw in a
/// task and after one in an animation frame callback, and the page paints
/// them. The page's script reads the element as an image source, and gets
/// no context of it.
#[test]
fn a_placeholder_canvas_paints_the_frames_of_a_worker() {
    on_page_thread(|| {
        let (mut page, _site) = open(WORKER_PAGE);
        until_painted(&mut page, (0, 255, 0));
        answer(&mut page, "(w.postMessage({color: 'rgb(0, 0, 255)'}), 1)");
        until_painted(&mut page, (0, 0, 255));
        let got = answer(
            &mut page,
            "(() => { const c = document.createElement('canvas'); const x = c.getContext('2d'); \
             x.drawImage(p, 0, 0); \
             return [Array.from(x.getImageData(5, 5, 1, 1).data), error(() => p.getContext('2d')), \
               error(() => { p.width = 9; }), oc.width, p.width, p.toDataURL().length > 30]; })()",
        );
        assert_eq!(
            got,
            json!([
                [0, 0, 255, 255],
                "InvalidStateError",
                "InvalidStateError",
                0,
                40,
                true
            ])
        );
        // The last frame stays when the worker ends.
        answer(&mut page, "(w.terminate(), 1)");
        page.run_event_loop(Duration::from_millis(100), Duration::from_secs(5));
        assert_eq!(rgb(&render_viewport(&mut page), 10, 10), (0, 0, 255));
    });
}

/// Canvases that a script made and dropped give their bitmaps back, also
/// within one script; those that it can still reach keep their pixels
/// (`crates/web/src/reach.rs`). Without that the budget of 512 MiB is full
/// after 32 canvases of this size, and the rest has no bitmap.
#[test]
fn dropped_canvases_make_room() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        let got = run(
            &mut page,
            "const make = late => { const k = document.createElement('canvas'); \
               if (late) k.getContext('2d'); k.width = 2048; k.height = 2048; \
               const g = k.getContext('2d'); g.fillStyle = '#f00'; g.fillRect(5, 5, 1, 1); \
               return g; }; \
             window.byContext = make(); \
             window.box = document.createElement('div'); box.append(make().canvas); \
             document.body.append(make().canvas); \
             let drawn = 0; \
             for (let i = 0; i < 120; i++) drawn += px(5, 5, make(i % 2))[0] === 255; \
             return [drawn, px(5, 5, byContext)[0], \
               px(5, 5, box.firstChild.getContext('2d'))[0], \
               px(5, 5, document.body.lastChild.getContext('2d'))[0]];",
        );
        assert_eq!(got, json!([120, 255, 255, 255]));
    });
}

/// A canvas that only a `WeakRef` or a `FinalizationRegistry` still names is
/// gone for them when its bitmap goes: `deref()` never gives a canvas that
/// lost its pixels.
#[test]
fn weak_references_forget_dropped_canvases() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        let got = run(
            &mut page,
            "return (async () => { const make = () => { const k = document.createElement('canvas'); \
               k.width = 2048; k.height = 2048; \
               const g = k.getContext('2d'); g.fillStyle = '#f00'; g.fillRect(5, 5, 1, 1); \
               return g; }; \
             const weak = [], gone = []; \
             window.registry = new FinalizationRegistry(name => gone.push(name)); \
             const note = (name, c) => { weak.push(new WeakRef(c)); registry.register(c, name); return c; }; \
             (() => { note(0, make().canvas); note(1, make().canvas); })(); \
             window.held = note(2, make().canvas); \
             const later = () => new Promise(r => setTimeout(r, 0)); \
             await later(); \
             for (let i = 0; i < 40; i++) make(); \
             const back = weak.map(w => w.deref()) \
               .map(c => c ? px(5, 5, c.getContext('2d'))[0] : 'gone'); \
             await later(); await later(); \
             return [back, gone.sort()]; })();",
        );
        assert_eq!(got, json!([["gone", "gone", 255], [0, 1]]));
    });
}

/// The last frame of an element that transferred its control goes when the
/// page dropped the element: a page that makes such canvases again and
/// again never fills the budget.
#[test]
fn dropped_placeholders_make_room() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        let got = run(
            &mut page,
            "const frame = () => new Promise(r => requestAnimationFrame(() => setTimeout(r, 0))); \
             const make = async () => { const c = document.createElement('canvas'); \
               c.width = c.height = 2048; document.body.append(c); \
               const o = c.transferControlToOffscreen(); \
               const g = o.getContext('2d'); g.fillStyle = '#f00'; g.fillRect(5, 5, 1, 1); \
               for (let i = 0; i < 4; i++) await frame(); \
               const k = document.createElement('canvas'); k.width = k.height = 9; \
               const h = k.getContext('2d'); h.drawImage(c, 0, 0); \
               return [c, px(5, 5, h)[0]]; }; \
             return (async () => { const [held] = await make(); const seen = []; \
               for (let i = 0; i < 40; i++) { const [c, red] = await make(); seen.push(red); c.remove(); } \
               held.remove(); await make(); \
               const k = document.createElement('canvas'); k.width = k.height = 9; \
               const h = k.getContext('2d'); h.drawImage(held, 0, 0); \
               return [seen.filter(red => red === 255).length, px(5, 5, h)[0]]; })();",
        );
        assert_eq!(got, json!([40, 255]));
    });
}

/// The `width` and `height` attributes of a placeholder follow each frame,
/// also one of the same size.
#[test]
fn the_size_attributes_of_a_placeholder_follow_each_frame() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        let got = run(
            &mut page,
            "const frame = () => new Promise(r => requestAnimationFrame(() => setTimeout(r, 0))); \
             return (async () => { const c = document.createElement('canvas'); \
               document.body.append(c); const o = c.transferControlToOffscreen(); \
               const g = o.getContext('2d'), seen = []; \
               const draw = async () => { g.fillRect(0, 0, 1, 1); for (let i = 0; i < 4; i++) await frame(); \
                 seen.push(c.getAttribute('width') + 'x' + c.getAttribute('height')); }; \
               await draw(); c.setAttribute('width', '7'); await frame(); \
               seen.push(c.getAttribute('width')); await draw(); \
               o.height = 20; await draw(); return seen; })();",
        );
        assert_eq!(got, json!(["nullxnull", "7", "300x150", "300x20"]));
    });
}

/// A getter of the options of `getContext` that makes a context or
/// transfers the canvas: the call answers as if that came before it.
#[test]
fn getters_of_the_context_options() {
    on_page_thread(|| {
        let (mut page, _site) = open(PAGE);
        let got = run(
            &mut page,
            "const canvas = () => document.createElement('canvas'); \
             const get = (c, id, getter) => { try { return c.getContext(id, { get alpha() { getter(c); return true; } }); } \
               catch (e) { return e.name; } }; \
             let inner; const port = new MessageChannel().port1; \
             return [get(canvas(), '2d', c => { c.transferControlToOffscreen(); }), \
               get(canvas(), '2d', c => { inner = c.getContext('2d'); }) === inner, \
               get(new OffscreenCanvas(4, 4), '2d', c => { port.postMessage(c, [c]); })];",
        );
        assert_eq!(got, json!(["InvalidStateError", true, "InvalidStateError"]));
    });
}
