//! The origin of the frames of a video whose `Range` requests are answered
//! by more than one origin (ADR 0181 section 1, HTML "verify a media
//! response"), with the feature `media`. Each range request has its own
//! redirects, so the URL of one response does not say whose bytes the
//! frames are made of:
//!
//! - the first range comes from the page's origin, the server sends the
//!   next one to another origin: that response is refused, and the video is
//!   not origin-clean from then on;
//! - the reverse (the first response from another origin, a later range
//!   back to the page's origin): not origin-clean from the first response;
//! - a new load of the element starts clean;
//! - a `data:` URL and the buffers of a `MediaSource` are the page's own
//!   bytes.
//!
//! Every way of a script to the pixels is checked: `drawImage` of the
//! video and `getImageData` or `toDataURL`, an `ImageBitmap` of the video,
//! an `OffscreenCanvas` that drew the video (`getImageData`,
//! `convertToBlob`, `transferToImageBitmap`, `drawImage` of it). The WebGL
//! uploads of the same videos are in `webgl_chrome_mac.rs`. Run by
//! `just test-media`.

#![cfg(feature = "media")]
// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use swb_engine::{ClockMode, Page};

use common::media_probe::evaluate;
use common::media_site::{Detour, FOLDER, JS_HELPERS, MediaSite, VIEW, open_page};
use common::{base64, on_page_thread, repo_root};

/// 320 x 240, 2 s, VP8 and Vorbis, 78,263 bytes.
const WEBM: &str = "fixtures/media/webm-vp8-vorbis.webm";

/// The first body of a file with a detour ends here (one block of the
/// byte source): the header and the first frames are in it.
const CUT: usize = 65_536;

/// `load(src)`: a video in the document after `loadeddata` or `error`. (The
/// tests read it before the later range fails the resource, see `Detour`:
/// a frame that was not converted before the failure cannot be decoded
/// again, and such a video has no pixels at all.) `reads(v)`: the name of
/// the exception (or
/// `ok`) of each way to the pixels of `v`.
const SCRIPT: &str = "<script>\
    const name = async f => { try { await f(); return 'ok'; } catch (e) { return e.name; } };\
    const load = src => new Promise(res => { const v = document.createElement('video'); v.muted = true; v.preload = 'auto'; document.body.append(v);\
      v.addEventListener('loadeddata', () => res(v), {once: true}); v.addEventListener('error', () => res(v), {once: true}); v.src = src; });\
    const drawn = src => { const c = document.createElement('canvas'); c.getContext('2d').drawImage(src, 0, 0); return c; };\
    const pixel = c => c.getContext('2d').getImageData(0, 0, 1, 1);\
    const off = v => { const o = new OffscreenCanvas(8, 8); o.getContext('2d').drawImage(v, 0, 0); return o; };\
    const reads = async v => [\
      await name(() => pixel(drawn(v))),\
      await name(() => drawn(v).toDataURL()),\
      await name(async () => pixel(drawn(await createImageBitmap(v)))),\
      await name(() => pixel(off(v))),\
      await name(() => off(v).convertToBlob()),\
      await name(() => pixel(drawn(off(v).transferToImageBitmap()))),\
      await name(() => pixel(drawn(off(v)))),\
    ];\
    </script>";

/// What `reads` gives for a video that scripts may not read, and for one
/// that they may.
fn all(name: &str) -> Value {
    json!([name, name, name, name, name, name, name])
}

/// A page on `http://main.test/` whose server has the file as `video.webm`
/// and `clean.webm` on every host, with `detours`.
fn page_with(detours: Vec<Detour>) -> (Page, Arc<MediaSite>) {
    let mut site = MediaSite::new(FOLDER, &format!("<!DOCTYPE html>{JS_HELPERS}{SCRIPT}"));
    site.add_file("video.webm", WEBM);
    site.add_file("clean.webm", WEBM);
    for name in ["v-init.mp4", "v-0.m4s"] {
        site.add_file(name, &format!("fixtures/media/mse/{name}"));
    }
    site.detours = detours;
    open_page(site, VIEW, ClockMode::Virtual, |page| {
        page.set_javascript(true);
    })
}

/// Waits (real time) until `detour` answered `count` requests: the byte
/// source asked for the range after the cut.
fn wait_for_requests(page: &mut Page, detour: &Detour, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while detour.seen.load(Ordering::Relaxed) < count {
        assert!(Instant::now() < deadline, "the later range was not asked");
        page.run_event_loop(Duration::from_millis(1), Duration::from_secs(1));
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Evaluates `js` until it gives `expected` (the response of the other
/// origin arrives on a network thread), at most 10 s, and returns the last
/// value.
fn eventually(page: &mut Page, js: &str, expected: &Value) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let value = evaluate(page, js);
        if value == *expected || Instant::now() >= deadline {
            return value;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The first range is the page's own; the server answers the next one with
/// a redirect to another origin. Before that the frames are the page's own
/// bytes. After it no script reads the video, although the first response
/// (and the URL of the element) is same-origin; a new load starts clean.
#[test]
fn a_later_range_from_another_origin_makes_the_video_unreadable() {
    on_page_thread(|| {
        // The later range waits at the server until the video was read
        // (see `Detour`).
        let detour = Detour::new(
            ("main.test", "video.webm"),
            1,
            CUT,
            "http://other.test/case-1/video.webm",
        );
        let (mut page, site) = page_with(vec![detour.held()]);
        let loaded = evaluate(
            &mut page,
            "(async () => { window.v = await load('video.webm'); return v.readyState >= 2; })()",
        );
        assert_eq!(loaded, json!(true));
        let readable = all("ok");
        assert_eq!(eventually(&mut page, "reads(v)", &readable), readable);
        site.detours[0].release();
        wait_for_requests(&mut page, &site.detours[0], 2);
        let unreadable = all("SecurityError");
        assert_eq!(eventually(&mut page, "reads(v)", &unreadable), unreadable);
        // It stays so.
        page.run_event_loop(Duration::from_millis(200), Duration::from_secs(10));
        assert_eq!(evaluate(&mut page, "reads(v)"), unreadable);
        // A new load of the same element is a new resource.
        let again = evaluate(
            &mut page,
            "(async () => { const next = once(v, 'loadeddata'); v.src = 'clean.webm'; await next; return reads(v); })()",
        );
        assert_eq!(again, all("ok"));
        // And a video that was never mixed is readable (the calls work).
        let other = evaluate(&mut page, "load('clean.webm').then(reads)");
        assert_eq!(other, all("ok"));
    });
}

/// The reverse: the URL of the element is the page's own and redirects to
/// another origin, which answers the first range; it sends the next range
/// back to the page's origin. The video is unreadable from its first
/// response, and stays so after the range from the page's origin.
#[test]
fn a_video_from_another_origin_stays_unreadable_after_a_range_of_the_pages_origin() {
    on_page_thread(|| {
        let (mut page, site) = page_with(vec![
            Detour::new(
                ("main.test", "hop.webm"),
                0,
                0,
                "http://other.test/case-1/video.webm",
            ),
            Detour::new(
                ("other.test", "video.webm"),
                1,
                CUT,
                "http://main.test/case-1/video.webm",
            )
            .held(),
        ]);
        let unreadable = all("SecurityError");
        let loaded = evaluate(
            &mut page,
            "(async () => { window.v = await load('hop.webm'); return v.readyState >= 2; })()",
        );
        assert_eq!(loaded, json!(true));
        assert_eq!(eventually(&mut page, "reads(v)", &unreadable), unreadable);
        site.detours[1].release();
        wait_for_requests(&mut page, &site.detours[1], 2);
        page.run_event_loop(Duration::from_millis(200), Duration::from_secs(10));
        assert_eq!(evaluate(&mut page, "reads(v)"), unreadable);
    });
}

/// A `data:` URL has no requests and the packets of a `MediaSource` come
/// from the page's own buffers: scripts read both, and the pixels are
/// there (the alpha of the first pixel is 255).
#[test]
fn a_data_url_and_a_media_source_are_the_pages_own_bytes() {
    on_page_thread(|| {
        let (mut page, _site) = page_with(Vec::new());
        let bytes = std::fs::read(std::path::Path::new(&repo_root()).join(WEBM)).unwrap();
        let js = format!(
            "load('data:video/webm;base64,{}').then(async v => [v.readyState >= 2, await reads(v), pixel(drawn(v)).data[3]])",
            base64(&bytes)
        );
        assert_eq!(evaluate(&mut page, &js), json!([true, all("ok"), 255]));
        let js = "(async () => { const ms = new MediaSource(); const v = document.createElement('video'); v.muted = true; \
            document.body.append(v); v.src = URL.createObjectURL(ms); await once(ms, 'sourceopen'); \
            const sb = ms.addSourceBuffer('video/mp4; codecs=\"avc1.64001e\"'); \
            for (const n of ['v-init.mp4', 'v-0.m4s']) { const done = once(sb, 'updateend'); \
              sb.appendBuffer(new Uint8Array(await (await fetch(n)).arrayBuffer())); await done; } \
            if (v.readyState < 2) await once(v, 'loadeddata'); \
            return [v.readyState >= 2, await reads(v), pixel(drawn(v)).data[3]]; })()";
        assert_eq!(evaluate(&mut page, js), json!([true, all("ok"), 255]));
    });
}
