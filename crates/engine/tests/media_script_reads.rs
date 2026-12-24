//! How long a script that reads the frame of a video (`drawImage`, a
//! texture upload; ADR 0181 section 1) can hold the page's thread, with the
//! feature `media`. The first read of a video that converted no frame
//! waits for the frame; the wait has a bound and a budget
//! (`Media::script_frame`), because the frame of a download that stalls
//! does not come. Run by `just test-media`.

#![cfg(feature = "media")]
// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use serde_json::json;
use swb_engine::ClockMode;

use common::media_probe::evaluate;
use common::media_site::{Detour, FOLDER, JS_HELPERS, MediaSite, VIEW, open_page};
use common::on_page_thread;

/// 320 x 240, 10 s, H.264 and AAC, 302,913 bytes.
const LONG: &str = "fixtures/media/mp4-h264-aac-long.mp4";

/// The first body of each video ends here: the header and the frames of
/// the first second.
const CUT: usize = 65_536;

/// The names of the videos of the page.
const NAMES: [&str; 2] = ["a.mp4", "b.mp4"];

/// Reads every video once: the alpha of the pixel that `drawImage` gave
/// for each (0: the video has no frame). The first read makes the canvas: once
/// a page has one, a video without a box converts its frames in advance.
const READ_ALL: &str = "window.c = window.c || document.createElement('canvas').getContext('2d'); vs.map(v => { c.clearRect(0, 0, 8, 8); c.drawImage(v, 0, 0); \
    return c.getImageData(0, 0, 1, 1).data[3]; })";

/// Two videos that are not in the document, so they convert no frame
/// (the page was painted without them). The server holds every byte after
/// the first block, and each video seeks to a time that needs them: it has
/// metadata, no frame with pixels, and a pipeline that waits. Before the
/// bound each read waited 500 ms, for as long as the download stalled.
/// (The test takes 20 s: each pipeline waits 10 s for the held bytes
/// before it opens.)
#[test]
fn reads_of_videos_whose_downloads_stall_wait_once_and_share_a_budget() {
    on_page_thread(|| {
        let mut site = MediaSite::new(FOLDER, &format!("<!DOCTYPE html>{JS_HELPERS}"));
        site.add_file("rest.mp4", LONG);
        for name in NAMES {
            site.add_file(name, LONG);
        }
        site.detours = NAMES
            .into_iter()
            .map(|name| {
                let to = "http://main.test/case-1/rest.mp4";
                Detour::new(("main.test", name), 1, CUT, to).held()
            })
            .collect();
        let (mut page, site) = open_page(site, VIEW, ClockMode::Virtual, |page| {
            page.set_javascript(true);
        });
        let started = evaluate(
            &mut page,
            "(() => { \
             window.vs = ['a.mp4', 'b.mp4'].map(name => { const v = document.createElement('video'); \
               v.muted = true; v.preload = 'auto'; v.meta = once(v, 'loadedmetadata', 30000); v.src = name; return v; }); \
             document.body.append('painted'); return vs.length; })()",
        );
        assert_eq!(started, json!(2));
        // A paint: the videos have no box, so their frames are not converted.
        let _ = page.screenshot(true).unwrap();
        // The pipelines give up waiting for the held bytes (10 s) and open
        // with the first block; then each video seeks into the held part.
        let stalled = evaluate(
            &mut page,
            "Promise.all(vs.map(v => v.meta)).then(events => vs.map((v, i) => { v.currentTime = 9; \
             return [events[i], v.videoWidth, v.seeking]; }))",
        );
        let one = json!(["loadedmetadata", 320, true]);
        assert_eq!(stalled, json!([one, one]));

        // The first reads, in one task: no video has a frame, and the two
        // waits take the budget of one (500 ms), not 1000 ms.
        let start = Instant::now();
        assert_eq!(evaluate(&mut page, READ_ALL), json!([0, 0]));
        let first = start.elapsed();
        assert!(first < Duration::from_millis(800), "{first:?}");
        // Later reads do not wait (before: 6 waits, 3000 ms).
        let start = Instant::now();
        for _ in 0..3 {
            assert_eq!(evaluate(&mut page, READ_ALL), json!([0, 0]));
        }
        let later = start.elapsed();
        assert!(later < Duration::from_millis(500), "{later:?}");
        for detour in &site.detours {
            detour.release();
        }
    });
}

/// A video without a box whose bytes are there has its frame at the first
/// read: the wait that the bound limits still does its work.
#[test]
fn the_first_read_of_a_video_without_a_box_has_its_frame() {
    on_page_thread(|| {
        let mut site = MediaSite::new(FOLDER, &format!("<!DOCTYPE html>{JS_HELPERS}"));
        site.add_file("a.mp4", LONG);
        let (mut page, _site) = open_page(site, VIEW, ClockMode::Virtual, |page| {
            page.set_javascript(true);
        });
        let started = evaluate(
            &mut page,
            "(() => { \
             const v = document.createElement('video'); v.muted = true; v.preload = 'auto'; \
             v.data = once(v, 'loadeddata', 30000); v.src = 'a.mp4'; window.vs = [v]; \
             document.body.append('painted'); return 1; })()",
        );
        assert_eq!(started, json!(1));
        let _ = page.screenshot(true).unwrap();
        let loaded = evaluate(&mut page, "vs[0].data");
        assert_eq!(loaded, json!("loadeddata"));
        let _ = page.screenshot(true).unwrap();
        assert_eq!(evaluate(&mut page, READ_ALL), json!([255]));
    });
}

/// A page with a canvas uploads the frames of videos without a box: such a
/// video has its frame when it says that it plays (Chrome 159: at `loadeddata`
/// and at every event after it), although paints without the video came
/// before. A playing pipeline cannot decode its frame again for the read.
#[test]
fn a_video_without_a_box_has_a_frame_when_it_plays_if_the_page_has_a_canvas() {
    on_page_thread(|| {
        let mut site = MediaSite::new(FOLDER, &format!("<!DOCTYPE html>{JS_HELPERS}<p>text"));
        site.add_file("a.mp4", LONG);
        let (mut page, _site) = open_page(site, VIEW, ClockMode::Virtual, |page| {
            page.set_javascript(true);
        });
        let loaded = evaluate(
            &mut page,
            "(() => { window.c = document.createElement('canvas').getContext('2d'); \
             const v = document.createElement('video'); v.muted = true; v.loop = true; v.preload = 'auto'; \
             v.meta = once(v, 'loadedmetadata', 30000); v.src = 'a.mp4'; window.vs = [v]; \
             document.body.append('painted'); return 1; })()",
        );
        assert_eq!(loaded, json!(1));
        let _ = page.screenshot(true).unwrap();
        assert_eq!(evaluate(&mut page, "vs[0].meta"), json!("loadedmetadata"));
        let _ = page.screenshot(true).unwrap();
        let read = evaluate(
            &mut page,
            &format!("vs[0].play().then(() => {{ {READ_ALL}; return {} }})", {
                "vs[0].paused ? 'paused' : c.getImageData(0, 0, 1, 1).data[3]"
            }),
        );
        assert_eq!(read, json!(255));
    });
}

/// The first canvas of a page made while the video plays (a page that makes
/// a thumbnail): the first read decodes the frame at the position again, and
/// the video plays on without an event of a seek (it can tell `waiting` once,
/// when it runs out of the data that it decoded again).
#[test]
fn the_first_canvas_of_a_page_has_the_frame_of_a_playing_video() {
    on_page_thread(|| {
        let mut site = MediaSite::new(FOLDER, &format!("<!DOCTYPE html>{JS_HELPERS}<p>text"));
        site.add_file("a.mp4", LONG);
        let (mut page, _site) = open_page(site, VIEW, ClockMode::Real, |page| {
            page.set_javascript(true);
        });
        let _ = page.screenshot(true).unwrap();
        let read = evaluate(
            &mut page,
            &format!(
                "(async () => {{ const v = document.createElement('video'); v.muted = true; \
                 window.vs = [v]; window.log = []; \
                 for (const t of ['seeking', 'seeked', 'pause', 'ended']) \
                   v.addEventListener(t, () => log.push(t)); \
                 v.src = 'a.mp4'; await v.play(); document.body.append('painted'); \
                 const at = t => new Promise(done => {{ const i = setInterval(() => {{ \
                   if (v.currentTime >= t) {{ clearInterval(i); done(); }} }}, 5); }}); \
                 await at(0.3); const before = v.currentTime; const first = eval({READ_ALL:?}); \
                 const after = v.currentTime; await at(before + 0.3); \
                 return [first, after >= before && after < before + 0.2, vs.map(v => v.paused), log]; }})()"
            ),
        );
        assert_eq!(read, json!([[255], true, [false], []]));
    });
}
