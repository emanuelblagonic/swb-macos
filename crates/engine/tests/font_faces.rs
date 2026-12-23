//! `new FontFace()` and `document.fonts` with faces of scripts (CSS Font
//! Loading Module Level 3; ADR 0073). The expected values are measured in
//! Chromium 159 with the same calls.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use swb_net::{Headers, Request, Response};

use common::{LoggedSite, answer, on_page_thread, pump_for};

fn font_bytes() -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/fonts/DejaVuSans.ttf");
    std::fs::read(path).unwrap()
}

/// `http://a.test/real.ttf` (with any query) and `http://a.test/sub/real.ttf`
/// are the test font `DejaVuSans.ttf`; everything else is a 404.
fn serve(request: &Request) -> Option<Response> {
    if !request.url.path().ends_with("/real.ttf") {
        return None;
    }
    let headers: Headers = [("content-type", "font/ttf")].into_iter().collect();
    Some(Response {
        url: request.url.clone(),
        status: 200,
        headers,
        body: font_bytes(),
        redirected: false,
    })
}

/// A page with one face of a rule (`Css`), the paragraph `p` in the default
/// monospace font and `log`, the lines that the scripts wrote.
fn open(script: &str) -> (swb_engine::Page, Arc<LoggedSite>) {
    let page = format!(
        "<!DOCTYPE html><style>@font-face {{ font-family: Css; src: url(real.ttf?css); \
         font-weight: 700; }} p {{ font: 40px monospace; display: inline-block; }}</style>\
         <p id=p>aiiiiib</p><script>\
         window.log = []; window.note = (...a) => window.log.push(a.join(' ')); \
         window.S = document.fonts; \
         window.failure = e => note(e.name + ': ' + e.message); \
         window.width = family => {{ p.style.fontFamily = family + ', monospace'; \
         return p.offsetWidth; }}; \
         for (const n of ['loading', 'loadingdone', 'loadingerror']) \
         S.addEventListener(n, e => note(n, S.status, e.constructor.name, \
         e.fontfaces.map(f => f.family + '/' + f.status))); \
         {script}</script>"
    );
    common::open_site(&page, serve)
}

/// Runs `script` as the body of an asynchronous function and gives the log.
fn log_of(page: &mut swb_engine::Page, script: &str) -> Vec<String> {
    answer(
        page,
        &format!("log.length = 0, (async () => {{ {script} }})().catch(failure), 1"),
    );
    pump_for(page, Duration::from_millis(400));
    let log = answer(page, "log");
    log.as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn a_face_loads_without_being_in_the_set() {
    on_page_thread(|| {
        let (mut page, site) = open("");
        assert_eq!(
            log_of(
                &mut page,
                "const f = new FontFace('My Font', 'url(real.ttf?1)'); \
                 note(f.family, f.status, S.size); \
                 const p = f.load(); note(p === f.loaded, f.status, S.status, S.has(f)); \
                 note(await p === f, f.status, S.status); \
                 note(width('My Font') === width('none')); \
                 note(S.add(f) === S, S.add(f) === S, S.size, S.has(f)); \
                 note(width('My Font') < width('none')); \
                 note([...S].map(f => f.family)); \
                 note(S.delete(f), S.delete(f), S.size, f.status); \
                 note(width('My Font') === width('none'));"
            ),
            [
                "\"My Font\" unloaded 1",
                "true loading loaded false",
                "true loaded loaded",
                "true",
                "true true 2 true",
                "true",
                "Css,\"My Font\"",
                "true false 1 loaded",
                "true"
            ]
        );
        let requests = site.requests.lock().unwrap().clone();
        assert!(requests.contains(&"http://a.test/real.ttf?1".to_owned()));
    });
}

#[test]
fn the_set_fires_its_events_around_a_load() {
    on_page_thread(|| {
        let (mut page, _site) = open("");
        assert_eq!(
            log_of(
                &mut page,
                "const f = new FontFace('W', 'url(real.ttf?2)'); S.add(f); \
                 const ready = S.ready; note(f.status, S.status); \
                 f.load().then(() => note('then', S.status)); \
                 note(f.status, S.status, ready === S.ready); \
                 S.ready.then(set => note('ready', S.status, set === S));"
            ),
            [
                "unloaded loaded",
                "loading loading false",
                "loading loading FontFaceSetLoadEvent ",
                "then loading",
                "loadingdone loaded FontFaceSetLoadEvent W/loaded",
                "ready loaded true"
            ]
        );
        assert_eq!(
            log_of(
                &mut page,
                "const f = new FontFace('Z', 'url(gone.woff2)'); S.add(f); \
                 f.load().catch(failure); \
                 await S.ready; note(f.status); \
                 S.load('16px Z').catch(failure); note(S.check('16px Z'));"
            ),
            [
                "loading loading FontFaceSetLoadEvent ",
                "NetworkError: A network error occurred.",
                "loadingdone loaded FontFaceSetLoadEvent ",
                "loadingerror loaded FontFaceSetLoadEvent Z/error",
                "error",
                "false",
                "NetworkError: A network error occurred."
            ]
        );
    });
}

#[test]
fn text_starts_the_load_of_an_added_face_and_a_canvas_uses_it() {
    on_page_thread(|| {
        let (mut page, _site) = open("");
        assert_eq!(
            log_of(
                &mut page,
                "const f = new FontFace('Q', 'url(real.ttf?3)'); S.add(f); \
                 const before = width('Q'); note(f.status, S.status); \
                 await f.loaded; note(f.status, width('Q') < before); \
                 const c = document.createElement('canvas').getContext('2d'); \
                 c.font = '40px Q, monospace'; const q = c.measureText('iii').width; \
                 c.font = '40px monospace'; note(q < c.measureText('iii').width); \
                 S.load('16px Q').then(a => note(a.length, a[0] === f));"
            )
            .iter()
            .filter(|line| !line.starts_with("loading loading F") && !line.contains("loadingdone"))
            .collect::<Vec<_>>(),
            ["loading loading", "loaded true", "true", "1 true"]
        );
    });
}

#[test]
fn a_buffer_is_a_font_at_once() {
    on_page_thread(|| {
        let (mut page, _site) = open("");
        assert_eq!(
            log_of(
                &mut page,
                "const data = await (await fetch('real.ttf')).arrayBuffer(); \
                 const f = new FontFace('Two Words', data); note(f.family, f.status); \
                 S.add(f); note(width('Two Words') < width('none'), S.status); \
                 const v = new FontFace('V', new Uint8Array(data), {weight: 'bold'}); \
                 note(v.status, v.weight, await v.load() === v); \
                 f.family = 'New'; \
                 note(width('Two Words') === width('none'), width('New') < width('none'), \
                 f.family, f.status); \
                 f.unicodeRange = 'U+7A'; \
                 note(width('New') === width('none'), f.unicodeRange, f.status); \
                 const bad = new FontFace('Bad', new ArrayBuffer(10)); \
                 note(bad.status, bad.family); bad.loaded.catch(failure); \
                 S.add(bad); note(S.size, S.has(bad)); S.clear(); note(S.size, S.has(bad));"
            ),
            [
                "Two Words loaded",
                "true loaded",
                "loaded bold true",
                "true true New loaded",
                "true U+7A loaded",
                "error Bad",
                "3 true",
                "1 false",
                "SyntaxError: Invalid font data in ArrayBuffer."
            ]
        );
    });
}

#[test]
fn invalid_arguments_give_a_failed_face() {
    on_page_thread(|| {
        let (mut page, _site) = open(
            "window.addEventListener('unhandledrejection', \
             e => note('unhandled', e.reason.name))",
        );
        assert_eq!(
            log_of(
                &mut page,
                "for (const [s, d] of [['f.woff2', {}], ['url(a)', {weight: 'xx'}], [5, {}]]) { \
                 const f = new FontFace('A', s, d); note(f.status, f.weight); \
                 f.loaded.catch(failure); } \
                 new FontFace('A', ''); \
                 const f = new FontFace('A', 'url(real.ttf)'); \
                 for (const set of [() => f.weight = 'xx', () => new FontFace('A'), \
                 () => FontFace('A', 'url(a)'), () => new FontFaceSet([]), () => S.add({})]) \
                 try { set(); } catch (e) { failure(e); } \
                 note(f.weight, f.status);"
            ),
            [
                "error normal",
                "error normal",
                "error normal",
                "SyntaxError: Failed to set the 'weight' property on 'FontFace': Failed to set 'xx' as a property value.",
                "TypeError: Failed to construct 'FontFace': 2 arguments required, but only 1 present.",
                "TypeError: Failed to construct 'FontFace': Please use the 'new' operator, this DOM object constructor cannot be called as a function.",
                "TypeError: Failed to construct 'FontFaceSet': Illegal constructor",
                "TypeError: Failed to execute 'add' on 'FontFaceSet': parameter 1 is not of type 'FontFace'.",
                "normal unloaded",
                "SyntaxError: The source provided ('f.woff2') could not be parsed as a value list.",
                "SyntaxError: Failed to set 'xx' as a property value.",
                "SyntaxError: The source provided ('5') could not be parsed as a value list."
            ]
        );
    });
}

#[test]
fn the_set_iterates_like_a_set() {
    on_page_thread(|| {
        let (mut page, _site) = open("");
        assert_eq!(
            log_of(
                &mut page,
                "const f = new FontFace('A', 'url(a)'); S.add(f); const [css, own] = S; \
                 note(css.family, own === f, S.size); \
                 note(S.add(css) === S, S.delete(css), S.has(css), S.size); \
                 const e = S.entries().next().value; note(e.length, e[0] === e[1]); \
                 S.forEach(function (a, b, set) { note(a === b, set === S, this == 7); }, 7); \
                 note(FontFaceSet.prototype[Symbol.iterator] === FontFaceSet.prototype.values, \
                 Object.prototype.toString.call(S.values()), S instanceof EventTarget, S.length); \
                 S.onloading = null; note('onloading' in S);"
            ),
            [
                "Css true 2",
                "true false true 2",
                "2 true",
                "true true true",
                "true true true",
                "true [object FontFaceSet Iterator] true ",
                "true"
            ]
        );
    });
}

/// The relative URL of a face resolves against the document, and a face of a
/// frame's window belongs to the frame.
#[test]
fn faces_of_a_frame_and_a_base() {
    on_page_thread(|| {
        let (mut page, site) = open("");
        assert_eq!(
            log_of(
                &mut page,
                "const base = document.createElement('base'); base.href = '/sub/'; \
                 document.head.append(base); \
                 const f = new FontFace('B', 'url(real.ttf)'); await f.load(); note(f.status); \
                 const frame = document.createElement('iframe'); document.body.append(frame); \
                 const w = frame.contentWindow, d = frame.contentDocument; \
                 const g = new w.FontFace('G', 'url(/real.ttf?frame)'); d.fonts.add(g); \
                 note(d.fonts.size, S.size, d.fonts !== S); await g.load(); note(g.status); \
                 frame.remove(); note(g.family);"
            ),
            ["loaded", "1 1 true", "loaded", "G"]
        );
        let requests = site.requests.lock().unwrap().clone();
        assert!(requests.contains(&"http://a.test/sub/real.ttf".to_owned()));
    });
}

/// Many faces, faces that nothing keeps, and a set that changes while it is
/// iterated: bounded work and no panic.
#[test]
fn hostile_pages_have_limits() {
    on_page_thread(|| {
        let (mut page, _site) = open("");
        let log = log_of(
            &mut page,
            "let failed = 0; const kept = []; \
             for (let i = 0; i < 6000; i++) { const f = new FontFace('F', 'url(x' + i + ')'); \
             kept.push(f); if (f.status === 'error') failed++; } \
             note(failed); \
             for (const f of kept.slice(0, 50)) S.add(f); \
             let n = 0; for (const f of S) { S.delete(f); if (++n > 1000) break; } note(n < 60); \
             n = 0; S.forEach(f => { if (n++ < 100) S.add(kept[100 + n]); }); note(n < 300); \
             new FontFace('x'.repeat(1e6), 'url(' + 'y'.repeat(1e6) + ')', \
             {unicodeRange: Array(20000).fill('U+0-10').join()}); \
             S.clear(); note(S.size);",
        );
        assert_eq!(log, ["1904", "true", "true", "1"]);
    });
}
