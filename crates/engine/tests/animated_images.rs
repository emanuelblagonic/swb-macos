//! Animated images in the page (ADR 0056): the frame that an `<img>` and a CSS background show at
//! a given page time in virtual time, the rendering updates that an animation needs, and the
//! hostile inputs. The files are those of `crates/paint/tests/data/animated/`: `*-timing.*` are
//! 4 x 2 px with red for 300 ms, green for 200 ms and blue for 100 ms, for ever.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use swb_engine::{ClockMode, Page, PageClock, Pixmap, Point, Size};
use swb_net::NetworkFetcher;

mod common;
use common::{Site, finish_loading, new_page, on_page_thread, render_viewport};

const RED: (u8, u8, u8) = (255, 0, 0);
const GREEN: (u8, u8, u8) = (0, 255, 0);
const BLUE: (u8, u8, u8) = (0, 0, 255);

/// The bytes of a test image of the paint crate.
fn image_file(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../paint/tests/data/animated")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A page in virtual time with `html` and the image `file` next to it (named `image.<ext>`).
fn load(test: &str, file: &str, html: &str, paints_frames: bool) -> (Page, Site) {
    load_bytes(test, file, &image_file(file), html, paints_frames)
}

/// Like [`load`], for an image that is given as bytes (`name` gives the extension).
fn load_bytes(
    test: &str,
    name: &str,
    bytes: &[u8],
    html: &str,
    paints_frames: bool,
) -> (Page, Site) {
    let site = Site::new(test);
    let extension = name.rsplit('.').next().unwrap();
    site.file(&format!("image.{extension}"), bytes);
    let url = site.page(
        "page.html",
        &html.replace("IMAGE", &format!("image.{extension}")),
    );
    let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(400.0, 300.0));
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    // JavaScript runs only in the pages that have a script (the others stay as they were).
    page.set_javascript(html.contains("<script"));
    page.set_paints_frames(paints_frames);
    page.navigate(url);
    finish_loading(&mut page, Duration::from_secs(20));
    (page, site)
}

const IMG: &str =
    "<!DOCTYPE html><body style='margin:0'><img id=a src=IMAGE style='display:block'>";

/// The color at (x, y), with the levels of 255 and 254 joined: the blending of the WebP decoder
/// (libwebp's formula) turns an opaque 255 over a transparent canvas into 254.
fn color(pixmap: &Pixmap, x: u32, y: u32) -> (u8, u8, u8) {
    let p = pixmap.pixel(x, y).unwrap().demultiply();
    let level = |c: u8| if c >= 254 { 255 } else { c };
    (level(p.red()), level(p.green()), level(p.blue()))
}

/// The color of the middle of the 4 x 2 image after `ms` more of virtual time.
fn at(page: &mut Page, ms: u64) -> (u8, u8, u8) {
    page.run_event_loop(Duration::from_millis(ms), Duration::from_secs(30));
    color(&render_viewport(page), 2, 1)
}

#[test]
fn each_format_shows_the_frame_of_the_time() {
    for file in ["gif-timing.gif", "webp-timing.webp", "apng-timing.png"] {
        on_page_thread(move || {
            let (mut page, _site) = load(&format!("anim-{file}"), file, IMG, false);
            // The first view is the first frame.
            assert_eq!(color(&render_viewport(&mut page), 2, 1), RED, "{file}");
            // Frames at 0 (+ the load), 300, 500 and 600 ms of each play: sample in the middle
            // of each. The animation starts when the image is decoded, a few ms after 0.
            assert_eq!(at(&mut page, 150), RED, "{file} at 150");
            assert_eq!(at(&mut page, 250), GREEN, "{file} at 400");
            assert_eq!(at(&mut page, 150), BLUE, "{file} at 550");
            assert_eq!(at(&mut page, 150), RED, "{file} at 700");
            assert_eq!(at(&mut page, 300), GREEN, "{file} at 1000");
            // A time far ahead: 100 plays and 350 ms.
            assert_eq!(at(&mut page, 60_350 - 1000), GREEN, "{file} far");
        });
    }
}

#[test]
fn a_background_and_an_image_of_one_url_show_one_frame() {
    on_page_thread(|| {
        let html = "<!DOCTYPE html><body style='margin:0'>\
            <img id=a src=IMAGE style='display:block'>\
            <div style='width:4px;height:2px;background:url(IMAGE)'></div>";
        let (mut page, _site) = load("anim-background", "gif-timing.gif", html, false);
        for ms in [100, 300, 150, 100] {
            page.run_event_loop(Duration::from_millis(ms), Duration::from_secs(30));
            let pixmap = render_viewport(&mut page);
            assert_eq!(color(&pixmap, 2, 1), color(&pixmap, 2, 3), "after {ms} ms");
        }
    });
}

#[test]
fn a_page_in_the_gui_asks_for_a_frame_at_each_change_only() {
    on_page_thread(|| {
        let (mut page, _site) = load("anim-gui", "gif-timing.gif", IMG, true);
        render_viewport(&mut page);
        // The GUI draws a frame when the page says that its pixels are outdated.
        let mut frames = 0;
        for _ in 0..600 {
            page.run_event_loop(Duration::from_millis(10), Duration::from_secs(30));
            if page.frame_outdated() {
                frames += 1;
                render_viewport(&mut page);
            }
        }
        // Three frames per 600 ms: about 10 per second, not 60.
        assert!((25..=40).contains(&frames), "{frames} frames in 6 s");
    });
}

#[test]
fn an_image_out_of_view_costs_nothing_and_shows_the_current_frame_when_scrolled_to() {
    on_page_thread(|| {
        // The same image twice: at the top, in view all the time, and far below.
        let html = "<!DOCTYPE html><body style='margin:0;height:5000px'>\
            <img id=a src=IMAGE style='position:absolute;top:0'>\
            <img id=b src=IMAGE style='position:absolute;top:3000px'>";
        let (mut page, _site) = load("anim-scroll", "gif-timing.gif", html, true);
        render_viewport(&mut page);
        // They share one animation: the one in view moves it on, the other shows the same frame
        // when it comes into view, at any time.
        for ms in [250, 3333, 150, 700] {
            page.run_event_loop(Duration::from_millis(ms), Duration::from_secs(30));
            let top = color(&render_viewport(&mut page), 2, 1);
            page.scroll_to(Point::new(0.0, 2900.0));
            let below = color(&render_viewport(&mut page), 2, 101);
            assert_eq!(top, below, "after {ms} ms");
            page.scroll_to(Point::new(0.0, 0.0));
        }
    });
    // Out of view only: the page asks for no frames.
    on_page_thread(|| {
        let html = "<!DOCTYPE html><body style='margin:0;height:5000px'>\
            <img id=a src=IMAGE style='position:absolute;top:3000px'>";
        let (mut page, _site) = load("anim-scroll-far", "gif-timing.gif", html, true);
        render_viewport(&mut page);
        let mut frames = 0;
        for _ in 0..300 {
            page.run_event_loop(Duration::from_millis(10), Duration::from_secs(30));
            if page.frame_outdated() {
                frames += 1;
                render_viewport(&mut page);
            }
        }
        assert_eq!(frames, 0, "frames in 3 s");
    });
}

#[test]
fn a_finite_animation_stops_on_its_last_frame() {
    on_page_thread(|| {
        let (mut page, _site) = load("anim-finite", "gif-loop-1.gif", IMG, true);
        assert_eq!(color(&render_viewport(&mut page), 2, 1), RED);
        // Red 200 ms, green 200 ms, twice; then green stays.
        assert_eq!(at(&mut page, 300), GREEN);
        assert_eq!(at(&mut page, 200), RED);
        assert_eq!(at(&mut page, 200), GREEN);
        let before = page.animation_updates();
        assert_eq!(at(&mut page, 5000), GREEN);
        // Nothing wakes the page after the last frame.
        assert!(page.animation_updates() - before <= 2);
    });
}

#[test]
fn a_page_that_only_animates_images_is_idle() {
    on_page_thread(|| {
        let (mut page, _site) = load("anim-idle", "gif-timing.gif", IMG, true);
        assert!(page.wait_until_idle(Duration::from_millis(500), Duration::from_secs(10)));
    });
}

/// Runs `ms` of page time like the GUI: the page draws a frame (`render_viewport`) whenever it
/// says that its pixels are outdated, so the animations advance at the rendering updates.
fn run_painting(page: &mut Page, ms: u64) {
    for _ in 0..ms / 10 {
        page.run_event_loop(Duration::from_millis(10), Duration::from_secs(30));
        if page.frame_outdated() {
            render_viewport(page);
        }
    }
}

/// M20 works item 3, ADR 0056 section 3: `drawImage` of an animated image that is painted
/// draws its current frame, not the first. The script draws at 350 ms (the green frame of
/// `gif-timing.gif`, 300 to 500 ms), and the canvas keeps that frame while the image goes on.
/// The page paints frames as the GUI does. (A headless page that paints nothing before the
/// script draws gives the first frame: the animations advance at a style flush for a paint,
/// ADR 0056 section 4; a departure, in the backlog.)
#[test]
fn draw_image_draws_the_current_frame() {
    on_page_thread(|| {
        let html = "<!DOCTYPE html><body style='margin:0'>\
            <img id=a src=IMAGE style='display:block'>\
            <canvas id=c width=4 height=2 style='display:block'></canvas>\
            <script>setTimeout(() => c.getContext('2d').drawImage(a, 0, 0), 350);</script>";
        let (mut page, _site) = load("anim-draw-image", "gif-timing.gif", html, true);
        render_viewport(&mut page);
        // At 450 ms the image shows green, and the canvas has drawn the frame of 350 ms.
        run_painting(&mut page, 450);
        let pixmap = render_viewport(&mut page);
        assert_eq!(color(&pixmap, 2, 1), GREEN, "the image at 450 ms");
        assert_eq!(color(&pixmap, 2, 3), GREEN, "the canvas");
        // At 700 ms the image has gone on (red again), and the canvas has not.
        run_painting(&mut page, 250);
        let pixmap = render_viewport(&mut page);
        assert_eq!(color(&pixmap, 2, 1), RED, "the image at 700 ms");
        assert_eq!(color(&pixmap, 2, 3), GREEN, "the canvas at 700 ms");
    });
}

/// A GIF of `side` x `side` pixels with `frames` frames of 1 x 1 pixel at the origin, 100 ms
/// each, for ever: frame `i` is red, green or blue by `i % 3`.
fn dots_gif(side: u16, frames: usize) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&side.to_le_bytes());
    out.extend_from_slice(&side.to_le_bytes());
    out.extend_from_slice(&[0x80 | 1, 0, 0]);
    out.extend_from_slice(&[0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
    out.extend_from_slice(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00");
    for i in 0..frames {
        out.extend_from_slice(&[0x21, 0xf9, 4, 0, 10, 0, 0, 0]);
        out.extend_from_slice(&[0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0]);
        // LZW, minimum code size 2: clear (4), the index, end (5), 3 bits each.
        let value = 4u32 | (1 + (i % 3) as u32) << 3 | 5 << 6;
        out.extend_from_slice(&[2, 2, value as u8, (value >> 8) as u8, 0]);
    }
    out.push(0x3b);
    out
}

#[test]
fn a_headless_paint_shows_the_exact_frame_of_a_catch_up_over_one_gui_update() {
    // 150 frames of a 1024 x 1024 canvas: 1 Mi units each, 150 Mi in all, so that the 4 Mi
    // of one rendering update of the GUI would stop at frame 4. A headless paint reaches the
    // frame of the time at once (ADR 0056 section 5): 14,050 ms is in frame 140 (blue),
    // 14,150 ms in frame 141 (red).
    on_page_thread(|| {
        let gif = dots_gif(1024, 150);
        let (mut page, _site) = load_bytes("anim-catch-up", "dots.gif", &gif, IMG, false);
        assert_eq!(color(&render_viewport(&mut page), 0, 0), RED);
        page.run_event_loop(Duration::from_millis(14_050), Duration::from_secs(60));
        assert_eq!(color(&render_viewport(&mut page), 0, 0), BLUE, "frame 140");
        page.run_event_loop(Duration::from_millis(100), Duration::from_secs(60));
        assert_eq!(color(&render_viewport(&mut page), 0, 0), RED, "frame 141");
    });
}

#[test]
fn an_animation_whose_play_is_over_the_work_bound_shows_its_first_frame() {
    // 3,000 frames of a 2048 x 2048 canvas: 12.6 Gi units in one play, over the 1 Gi bound.
    on_page_thread(|| {
        let gif = dots_gif(2048, 3000);
        let (mut page, _site) = load_bytes("anim-over-bound", "dots.gif", &gif, IMG, false);
        page.run_event_loop(Duration::from_millis(290_050), Duration::from_secs(60));
        assert_eq!(color(&render_viewport(&mut page), 0, 0), RED);
        page.run_event_loop(Duration::from_millis(1_000), Duration::from_secs(60));
        assert_eq!(color(&render_viewport(&mut page), 0, 0), RED);
    });
}
