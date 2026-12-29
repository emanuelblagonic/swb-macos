//! Canvas 2D text and `document.fonts` beyond the probe cases of
//! `canvas_2d.rs` (M18 step 4, ADR 0051 section 13): a face whose file is
//! missing rejects `load()` and ends in `error`, the status and `ready`,
//! text that needs a face starts its load, the faces of a frame document,
//! `toDataURL` (the PNG, `data:,`, the taint check), and `strokeText` and
//! `stroke`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use swb_net::{Headers, Request, Response};

use common::{LoggedSite, answer, on_page_thread, png_response, pump_for};

/// `http://a.test/page.html` is the page; `/gone.woff2` is a 404;
/// `/real.ttf` is a font (the test font `DejaVuSans.ttf`); `http://b.test/x.png`
/// is a picture of another origin.
fn serve(request: &Request) -> Option<Response> {
    match request.url.as_str() {
        "http://a.test/real.ttf" => {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/fonts/DejaVuSans.ttf");
            let headers: Headers = [("content-type", "font/ttf")].into_iter().collect();
            Some(Response {
                url: request.url.clone(),
                status: 200,
                headers,
                body: std::fs::read(path).unwrap(),
                redirected: false,
            })
        }
        "http://b.test/x.png" => Some(png_response(&request.url, false)),
        _ => None,
    }
}

fn open(page_html: &str) -> (swb_engine::Page, Arc<LoggedSite>) {
    common::open_site(page_html, serve)
}

const FONTS: &str = "<!DOCTYPE html><style>\
    @font-face { font-family: Gone; src: url(gone.woff2); }\
    @font-face { font-family: Real; src: url(real.ttf); font-weight: 400; }\
    @font-face { font-family: Real; src: url(real.ttf); font-weight: 700; }\
    </style><canvas id=c width=64 height=24></canvas><script>\
    const ctx = document.getElementById('c').getContext('2d'); window.log = [];\
    window.note = (...a) => window.log.push(a.join(' '));\
    </script>";

#[test]
fn a_missing_font_file_rejects_load_and_the_status_follows() {
    on_page_thread(|| {
        let (mut page, site) = open(FONTS);
        assert_eq!(
            answer(
                &mut page,
                "[document.fonts.size, document.fonts.status, \
                 Array.from(document.fonts, f => f.family + ':' + f.status)]"
            ),
            serde_json::json!([
                3,
                "loaded",
                ["Gone:unloaded", "Real:unloaded", "Real:unloaded"]
            ])
        );
        assert_eq!(
            answer(
                &mut page,
                "document.fonts.load('12px Gone').then(r => note('ok', r.length), \
                 e => note('error', e.name)), document.fonts.status"
            ),
            "loading"
        );
        pump_for(&mut page, Duration::from_millis(400));
        assert_eq!(
            answer(
                &mut page,
                "[window.log.join('|'), document.fonts.status, document.fonts.check('12px Gone'), \
                 document.fonts.check('12px Gone', ''), \
                 Array.from(document.fonts).map(f => f.status)]"
            ),
            serde_json::json!([
                "error NetworkError",
                "loaded",
                false,
                true,
                ["error", "unloaded", "unloaded"]
            ])
        );
        let requests = site.requests.lock().unwrap().clone();
        assert!(requests.contains(&"http://a.test/gone.woff2".to_owned()));
    });
}

#[test]
fn ready_resolves_when_the_loading_ends_and_text_starts_a_load() {
    on_page_thread(|| {
        let (mut page, site) = open(FONTS);
        // Text that needs a face starts its load: the status is `loading`
        // at once, and `ready` is pending until the faces are done.
        assert_eq!(
            answer(
                &mut page,
                "ctx.font = '16px Real'; ctx.fillText('A', 0, 16); \
                 document.fonts.ready.then(f => note('ready', f === document.fonts, \
                 document.fonts.status)); document.fonts.status"
            ),
            "loading"
        );
        // Only the face for 400 loads (one request: both faces use the file).
        pump_for(&mut page, Duration::from_millis(400));
        assert_eq!(
            answer(
                &mut page,
                "[window.log.join('|'), document.fonts.status, \
                 Array.from(document.fonts).map(f => f.status), \
                 document.fonts.check('16px Real'), document.fonts.check('bold 16px Real')]"
            ),
            serde_json::json!([
                "ready true loaded",
                "loaded",
                ["unloaded", "loaded", "unloaded"],
                true,
                false
            ])
        );
        let own = site
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|u| u.ends_with("real.ttf"))
            .count();
        assert_eq!(own, 1);
        // `load` of the other weight finds the second face; it is loaded
        // from the file that is loaded already.
        assert_eq!(
            answer(
                &mut page,
                "document.fonts.load('bold 16px Real').then(r => note('bold', r.length, \
                 r[0].weight)), 1"
            ),
            1
        );
        pump_for(&mut page, Duration::from_millis(300));
        assert_eq!(
            answer(&mut page, "window.log[window.log.length - 1]"),
            "bold 1 700"
        );
    });
}

#[test]
fn ready_is_one_promise_per_load_cycle() {
    on_page_thread(|| {
        let (mut page, _site) = open(FONTS);
        // Idle: the same promise on each read.
        assert_eq!(
            answer(
                &mut page,
                "window.first = document.fonts.ready; \
                 [document.fonts.ready === window.first, document.fonts.ready === document.fonts.ready]"
            ),
            serde_json::json!([true, true])
        );
        // A load starts a new cycle: a new pending promise, the same one on
        // each read while it is pending.
        assert_eq!(
            answer(
                &mut page,
                "ctx.font = '16px Real'; ctx.fillText('A', 0, 16); \
                 window.second = document.fonts.ready; \
                 [window.second !== window.first, document.fonts.ready === window.second]"
            ),
            serde_json::json!([true, true])
        );
        pump_for(&mut page, Duration::from_millis(400));
        // Idle again: the promise of the finished cycle stays.
        assert_eq!(
            answer(
                &mut page,
                "[document.fonts.status, document.fonts.ready === window.second]"
            ),
            serde_json::json!(["loaded", true])
        );
    });
}

#[test]
fn to_data_url_of_a_canvas_without_a_context_is_charged_to_the_budget() {
    on_page_thread(|| {
        let (mut page, _site) = open("<!DOCTYPE html><canvas id=c></canvas>");
        // 8,192 x 8,192 costs 3 units per pixel of the 2^28 of the task: the
        // first call encodes, the others in the task give `data:,`.
        assert_eq!(
            answer(
                &mut page,
                "(() => { const c = document.createElement('canvas'); \
                 c.width = c.height = 8192; const r = []; \
                 for (let i = 0; i < 1000; i++) r.push(c.toDataURL().slice(0, 15)); \
                 return [r[0], r[1], r[999], r.filter(s => s === 'data:,').length]; })()"
            ),
            serde_json::json!(["data:image/png;", "data:,", "data:,", 999])
        );
    });
}

#[test]
fn the_set_is_a_set_of_faces_without_length_and_item() {
    on_page_thread(|| {
        let (mut page, _site) = open(FONTS);
        assert_eq!(
            answer(
                &mut page,
                "(() => { const rule = Array.from(document.fonts)[0]; \
                 return [typeof FontFace, document.fonts === document.fonts, \
                 document.fonts[0], document.fonts.length, typeof document.fonts.item, \
                 Object.prototype.toString.call(document.fonts), \
                 (() => { try { document.fonts.add({}); } catch (e) { return e.name; } })(), \
                 document.fonts.add(rule) === document.fonts, document.fonts.has(rule), \
                 document.fonts.delete(rule), document.fonts.size]; })()"
            ),
            serde_json::json!([
                "function",
                true,
                null,
                null,
                "undefined",
                "[object FontFaceSet]",
                "TypeError",
                true,
                true,
                false,
                3
            ])
        );
    });
}

#[test]
fn to_data_url_gives_a_png_and_data_comma_for_an_empty_canvas() {
    on_page_thread(|| {
        let (mut page, _site) = open(
            "<!DOCTYPE html><canvas id=c width=4 height=3></canvas>\
             <canvas id=e width=0 height=5></canvas>",
        );
        assert_eq!(
            answer(
                &mut page,
                "(() => { const c = document.getElementById('c'); \
                 const blank = c.toDataURL(); const x = c.getContext('2d'); \
                 x.fillStyle = '#f00'; x.fillRect(0, 0, 4, 3); \
                 const red = c.toDataURL('image/jpeg', 0.5); \
                 return [blank.slice(0, 30), red.slice(0, 23), blank === red, \
                 document.getElementById('e').toDataURL(), \
                 document.createElement('canvas').toDataURL().slice(0, 22)]; })()"
            ),
            serde_json::json!([
                "data:image/png;base64,iVBORw0K",
                "data:image/jpeg;base64,",
                false,
                "data:,",
                "data:image/png;base64,"
            ])
        );
        // The data URL loads as an image with the canvas's pixels.
        assert_eq!(
            answer(
                &mut page,
                "(() => { const i = new Image(); i.src = document.getElementById('c')\
                 .toDataURL(); window.img = i; return 1; })()"
            ),
            1
        );
        // The first `data:` fetch of the test's site loads the system's root
        // certificates, which takes about 200 ms on macOS.
        common::until(
            &mut page,
            "window.img.complete",
            Duration::from_secs(10),
            |page| pump_for(page, Duration::from_millis(5)),
        );
        assert_eq!(
            answer(
                &mut page,
                "(() => { const c = document.createElement('canvas'); c.width = 4; \
                 c.height = 3; const x = c.getContext('2d'); x.drawImage(window.img, 0, 0); \
                 return [window.img.naturalWidth, window.img.naturalHeight, \
                 Array.from(x.getImageData(2, 1, 1, 1).data)]; })()"
            ),
            serde_json::json!([4, 3, [255, 0, 0, 255]])
        );
    });
}

#[test]
fn a_tainted_canvas_cannot_be_exported() {
    on_page_thread(|| {
        let (mut page, _site) =
            open("<!DOCTYPE html><img id=i src='http://b.test/x.png'><canvas id=c></canvas>");
        pump_for(&mut page, Duration::from_millis(200));
        assert_eq!(
            answer(
                &mut page,
                "(() => { const c = document.getElementById('c'); const x = c.getContext('2d'); \
                 x.drawImage(document.getElementById('i'), 0, 0); \
                 try { c.toDataURL(); return 'exported'; } catch (e) { return e.name; } })()"
            ),
            "SecurityError"
        );
    });
}

/// `strokeText` draws since M26 step 7 (ADR 0071; its pixels are checked in
/// `canvas_text_paths.rs`) and leaves the current path alone; `stroke()`
/// draws since M19 step 2 (ADR 0052; `canvas_strokes.rs`).
#[test]
fn stroke_text_and_stroke_draw() {
    on_page_thread(|| {
        let (mut page, _site) = open("<!DOCTYPE html><canvas id=c width=32 height=16></canvas>");
        assert_eq!(
            answer(
                &mut page,
                "(() => { const x = document.getElementById('c').getContext('2d'); \
                 x.font = '12px monospace'; x.strokeText('A', 2, 12); \
                 const drawn = x.getImageData(0, 0, 32, 16).data.some(v => v > 0); \
                 x.clearRect(0, 0, 32, 16); \
                 x.beginPath(); x.rect(2.5, 2.5, 10, 10); x.stroke(); \
                 return [drawn, x.getImageData(5, 2, 1, 1).data[3]]; })()"
            ),
            serde_json::json!([true, 255])
        );
    });
}

#[test]
fn the_font_attribute_follows_the_element_and_keeps_its_value_when_invalid() {
    on_page_thread(|| {
        let (mut page, _site) =
            open("<!DOCTYPE html><canvas id=c style='font: 30px Georgia'></canvas>");
        assert_eq!(
            answer(
                &mut page,
                "(() => { const x = document.getElementById('c').getContext('2d'); \
                 const r = [x.font]; x.font = '2em serif'; r.push(x.font); \
                 x.font = 'bolder 1em Arial'; r.push(x.font); x.font = 'nonsense'; \
                 r.push(x.font); x.save(); x.font = '9px cursive'; x.restore(); r.push(x.font); \
                 x.textAlign = 'RIGHT'; r.push(x.textAlign); x.direction = 'rtl'; \
                 r.push(x.direction); return r; })()"
            ),
            serde_json::json!([
                "10px sans-serif",
                "60px serif",
                "bold 30px Arial",
                "bold 30px Arial",
                "bold 30px Arial",
                "start",
                "rtl"
            ])
        );
    });
}
