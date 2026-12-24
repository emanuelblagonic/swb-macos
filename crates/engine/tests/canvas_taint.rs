//! The origin-clean flag of `drawImage` of an `<img>` (ADR 0051 section 9):
//! it follows the document's origin and the response of the image: its URL
//! after the redirects, and whether the fetch made it opaque (a chain of
//! redirects that left the origin). A same-origin URL that redirects to
//! another origin taints the canvas (`getImageData` throws
//! `SecurityError`); a same-origin image that does not redirect leaves it
//! clean; a document with an opaque origin (a sandboxed frame without
//! `allow-same-origin`) is tainted by every image but a `data:` one.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use swb_engine::Url;
use swb_net::{Headers, Request, Response};

use common::{
    LoggedSite, answer, base64, html_response, on_page_thread, png_response, pump_for, tiny_png,
};

/// `http://a.test/` is the document's origin. `/same.png` is served from it;
/// `/hop.png` is a redirect to `http://b.test/x.png` (the response has the
/// final URL and `redirected`); `/back.png` is a redirect inside the
/// document's origin; `/loop.png` is a chain of real redirects that leaves
/// the origin and returns (a.test, b.test, a.test); `http://b.test/direct.png`
/// is another origin. `/frame.html` draws `same.png` and reports the result
/// as a request for `/report-<result>`.
fn serve(request: &Request) -> Option<Response> {
    let url = request.url.as_str();
    let png = |final_url: &str, redirected: bool| {
        png_response(&Url::parse(final_url).unwrap(), redirected)
    };
    let redirect = |to: &str| {
        let headers: Headers = [("location", to)].into_iter().collect();
        Response {
            url: request.url.clone(),
            status: 302,
            headers,
            body: Vec::new(),
            redirected: false,
        }
    };
    Some(match url {
        "http://a.test/frame.html" => html_response(request, 200, FRAME.as_bytes().to_vec()),
        "http://a.test/same.png" | "http://b.test/direct.png" => png(url, false),
        "http://a.test/hop.png" => png("http://b.test/x.png", true),
        "http://a.test/back.png" => png("http://a.test/other.png", true),
        "http://a.test/loop.png" => redirect("http://b.test/mid.png"),
        "http://b.test/mid.png" => redirect("http://a.test/same.png"),
        _ if url.starts_with("http://a.test/report-") => png(url, false),
        _ => return None,
    })
}

const FRAME: &str = "<!DOCTYPE html><script>\
    const i = new Image();\
    i.onload = () => {\
      const c = document.createElement('canvas'); c.width = 8; c.height = 8;\
      const x = c.getContext('2d'); x.drawImage(i, 0, 0);\
      let r = 'clean';\
      try { x.getImageData(0, 0, 1, 1); } catch (e) { r = e.name; }\
      new Image().src = '/report-' + r;\
    };\
    i.src = 'same.png';\
    </script>";

fn open(page_html: &str) -> (swb_engine::Page, Arc<LoggedSite>) {
    common::open_site(page_html, serve)
}

/// Draws the image `id` into a fresh canvas and tells whether
/// `getImageData` throws a `SecurityError`.
fn tainted(page: &mut swb_engine::Page, id: &str) -> serde_json::Value {
    answer(
        page,
        &format!(
            "(() => {{ const c = document.createElement('canvas'); c.width = 8; c.height = 8; \
             const x = c.getContext('2d'); x.drawImage(document.getElementById('{id}'), 0, 0); \
             try {{ x.getImageData(0, 0, 1, 1); return 'clean'; }} \
             catch (e) {{ return e.name; }} }})()"
        ),
    )
}

#[test]
fn a_redirect_to_another_origin_taints_and_a_same_origin_image_does_not() {
    on_page_thread(|| {
        let (mut page, _site) = open(
            "<!DOCTYPE html><canvas id=c width=8 height=8></canvas>\
             <img id=same src=same.png><img id=hop src=hop.png>\
             <img id=back src=back.png><img id=direct src=http://b.test/direct.png>\
             <img id=loop src=loop.png>",
        );
        assert_eq!(tainted(&mut page, "same"), "clean");
        assert_eq!(tainted(&mut page, "back"), "clean");
        assert_eq!(tainted(&mut page, "hop"), "SecurityError");
        assert_eq!(tainted(&mut page, "direct"), "SecurityError");
        // a.test -> b.test -> a.test: the final URL is in the origin, the
        // fetch's tainting is opaque.
        assert_eq!(tainted(&mut page, "loop"), "SecurityError");
    });
}

#[test]
fn a_data_image_is_clean() {
    on_page_thread(|| {
        let data = format!("data:image/png;base64,{}", base64(&tiny_png()));
        let (mut page, _site) = open(&format!("<!DOCTYPE html><img id=d src='{data}'>"));
        assert_eq!(tainted(&mut page, "d"), "clean");
    });
}

#[test]
fn the_flag_follows_the_source_that_the_element_shows() {
    on_page_thread(|| {
        // The `src` changes while the first image loads, in both directions.
        let (mut page, _site) = open(
            "<!DOCTYPE html>\
             <img id=to_same src=http://b.test/direct.png>\
             <img id=to_other src=same.png>\
             <script>document.getElementById('to_same').src = 'same.png';\
             document.getElementById('to_other').src = 'http://b.test/direct.png';</script>",
        );
        assert_eq!(tainted(&mut page, "to_same"), "clean");
        assert_eq!(tainted(&mut page, "to_other"), "SecurityError");
    });
}

#[test]
fn the_flag_follows_the_source_that_srcset_and_picture_select() {
    on_page_thread(|| {
        // At the scale factor 1 the `1x` candidate is chosen; the `<source>`
        // of the `<picture>` matches, so its URL wins over the `src`.
        let (mut page, _site) = open(
            "<!DOCTYPE html>\
             <img id=set srcset='http://b.test/direct.png 2x, same.png 1x'>\
             <img id=set_other srcset='http://b.test/direct.png 1x, same.png 2x'>\
             <picture><source srcset='http://b.test/direct.png' media='(min-width: 1px)'>\
             <img id=pic src=same.png></picture>\
             <picture><source srcset='same.png' media='(min-width: 1px)'>\
             <img id=pic_same src=http://b.test/direct.png></picture>",
        );
        assert_eq!(tainted(&mut page, "set"), "clean");
        assert_eq!(tainted(&mut page, "set_other"), "SecurityError");
        assert_eq!(tainted(&mut page, "pic"), "SecurityError");
        assert_eq!(tainted(&mut page, "pic_same"), "clean");
    });
}

/// What the frame `sandbox` makes of the frame's own image: the frame draws
/// `same.png` (a.test) and reports through a request.
fn frame_result(sandbox: &str) -> String {
    let (mut page, site) = open(&format!(
        "<!DOCTYPE html><iframe src='http://a.test/frame.html' {sandbox}></iframe>"
    ));
    pump_for(&mut page, Duration::from_millis(500));
    let requests = site.requests.lock().unwrap().clone();
    requests
        .iter()
        .find_map(|url| url.strip_prefix("http://a.test/report-"))
        .map_or_else(|| format!("no report in {requests:?}"), str::to_owned)
}

#[test]
fn a_sandboxed_frame_has_an_opaque_origin_and_is_tainted_by_its_own_site() {
    on_page_thread(|| {
        assert_eq!(frame_result(""), "clean");
        assert_eq!(frame_result("sandbox='allow-scripts'"), "SecurityError");
        assert_eq!(
            frame_result("sandbox='allow-scripts allow-same-origin'"),
            "clean"
        );
    });
}

/// ADR 0183 section 3: the frames of an `OffscreenCanvas` carry its
/// origin-clean flag to the placeholder canvas element. A canvas that drew
/// an image of another origin gives frames that the page cannot export, and
/// that taint a canvas they are drawn into; the frames of a clean canvas
/// do neither.
#[test]
fn a_placeholder_canvas_is_as_clean_as_its_frames() {
    on_page_thread(|| {
        let (mut page, _site) = open(
            "<!DOCTYPE html><canvas id=clean width=8 height=8></canvas>\
             <canvas id=far width=8 height=8></canvas>\
             <img id=same src=same.png><img id=direct src=http://b.test/direct.png>\
             <script>const name = f => { try { f(); return 'clean'; } catch (e) { return e.name; } };\
             const read = id => { const p = document.getElementById(id); \
               const c = document.createElement('canvas'); const x = c.getContext('2d'); \
               return [name(() => p.toDataURL()), name(() => { x.drawImage(p, 0, 0); x.getImageData(0, 0, 1, 1); })]; };\
             addEventListener('load', () => { for (const [id, image] of [['clean', 'same'], ['far', 'direct']]) {\
               const o = document.getElementById(id).transferControlToOffscreen();\
               o.getContext('2d').drawImage(document.getElementById(image), 0, 0); }\
               requestAnimationFrame(() => requestAnimationFrame(() => { window.shown = true; })); });\
             </script>",
        );
        // The placeholders have the frames after a rendering update.
        common::until(
            &mut page,
            "window.shown === true",
            Duration::from_secs(20),
            |page| page.run_event_loop(Duration::from_millis(50), Duration::from_secs(5)),
        );
        assert_eq!(
            answer(&mut page, "[read('clean'), read('far')]"),
            serde_json::json!([["clean", "clean"], ["SecurityError", "SecurityError"]])
        );
    });
}
