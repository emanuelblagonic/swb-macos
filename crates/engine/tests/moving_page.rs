//! The frame of a page that a window scrolls without the page (ADR 0192): the picture at
//! another scroll offset against a full render of the page at that offset, the places
//! where the page has to see the wheel first, and the page after the window has moved it.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_engine::{ClockMode, MovingPage, Page, PageClock, PageLayers, Pixmap, Point, Size, Url};
use swb_net::Fetcher;
use swb_paint::scene::software::Software;
use swb_paint::scene::{MovedPicture, Picture, Step};

mod common;
use common::damage::wrong_pixels;
use common::{CASE_PAGE, OnePage, finish_loading, new_page_at_scale, on_page_threads, value};

/// The wrong pixels that a moved picture may have (see `common/damage.rs`).
const WRONG: usize = 40;

/// A page of 400 x 300 px with its layers.
struct Window {
    page: Page,
    layers: PageLayers,
    pixels: Software,
    document: u64,
}

impl Window {
    fn open(html: &str, scale: f32) -> Window {
        let html = format!("<!DOCTYPE html><style>body{{margin:0}}</style>{html}");
        let fetcher = Arc::new(OnePage::with_data_urls(html)) as Arc<dyn Fetcher>;
        let mut page = new_page_at_scale(fetcher, 2, Size::new(400.0, 300.0), scale);
        page.set_javascript(true);
        page.set_animations(true);
        page.set_clock(PageClock::new(ClockMode::Virtual, None));
        page.set_scroll_indicators(true);
        page.navigate(Url::parse(CASE_PAGE).unwrap());
        finish_loading(&mut page, Duration::from_secs(20));
        let mut window = Window {
            page,
            layers: PageLayers::default(),
            pixels: Software::default(),
            document: 0,
        };
        window.document = window.frame().document();
        window
    }

    fn size(&self) -> (u32, u32) {
        swb_engine::device_size(self.page.viewport(), self.page.scale()).unwrap()
    }

    /// The next frame of the page, as a picture that can move.
    fn frame(&mut self) -> MovingPage {
        let size = self.size();
        let layers = &mut self.layers;
        let picture = self.page.render_layers(layers, size, &mut self.pixels);
        assert!(picture.is_some(), "one picture");
        self.page.moving_page(&mut self.layers, size).unwrap()
    }

    /// A frame, with everything that the page draws ahead.
    fn frame_ahead(&mut self) -> MovingPage {
        self.frame();
        let size = self.size();
        for _ in 0..200 {
            let layers = &mut self.layers;
            if !self.page.draw_ahead(layers, size, &mut self.pixels) {
                let Some(due) = self.page.ahead_due(&self.layers) else {
                    return self.page.moving_page(&mut self.layers, size).unwrap();
                };
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
            }
        }
        panic!("the page draws ahead for ever");
    }

    fn draw(&self, moved: MovedPicture) -> Pixmap {
        let (size, steps) = (self.size(), moved.steps);
        self.pixels.draw(&Picture { size, steps }).unwrap()
    }

    /// The window has moved the viewport by `moved` for a turn of the wheel at `place`.
    fn moved(&mut self, place: Option<(f32, f32)>, by: (f32, f32), moved: (f32, f32)) {
        self.page.wheel_moved(self.document, place, by, moved);
        self.page
            .run_event_loop(Duration::from_millis(20), Duration::from_secs(30));
    }
}

/// Runs `test` on the thread of a page.
fn with_window(html: impl Into<String>, test: impl FnOnce(&mut Window) + Send + 'static) {
    let html = html.into();
    on_page_threads([move || test(&mut Window::open(&html, 1.0))]);
}

const BARS: &str = "<style>p{margin:0;height:97px;border-top:3px solid #06c}\
    .bar{position:fixed;top:0;left:0;right:0;height:30px;background:#fffa;\
    backdrop-filter:blur(4px)}\
    .side{position:sticky;top:40px;width:120px;height:50px;background:#fc9}\
    .turn{width:90px;height:60px;background:#393;transform:rotate(20deg);will-change:transform}\
    html{background:#eef}</style><div class=bar>Bar</div>\
    <p>one<p>two<div style='height:900px'><div class=side>side</div><p>three</div>\
    <div class=turn>turned</div><p>four<p>five<p>six<div style='height:2500px;\
    background:linear-gradient(#fff,#69c)'></div>";

#[test]
fn a_moved_frame_is_what_the_page_draws_there() {
    let run = |scale: f32| {
        move || {
            let mut window = Window::open(BARS, scale);
            window.page.wheel_page(0.0, 200.0);
            let moving = window.frame_ahead();
            assert_eq!(moving.scroll(), Point::new(0.0, 200.0));
            let offsets = [200.0, 202.0, 260.0, 430.0, 150.0, 50.0];
            let pictures = offsets.map(|y| {
                let at = moving.scrolled(moving.scroll(), (0.0, y - 200.0));
                assert_eq!(at, Point::new(0.0, y));
                let moved = moving.at(at).unwrap();
                assert!(!moved.gaps, "{y}: not drawn ahead");
                window.draw(moved)
            });
            for (y, got) in offsets.into_iter().zip(pictures) {
                let by = y - window.page.scroll_position().y;
                window.moved(None, (0.0, 0.0), (0.0, by));
                assert_eq!(window.page.scroll_position(), Point::new(0.0, y));
                let want = window.page.screenshot(false).unwrap();
                let wrong = wrong_pixels(&got, &want);
                assert!(
                    wrong.len() <= WRONG,
                    "at {y}, scale {scale}: {} pixels, the first ones at {:?}",
                    wrong.len(),
                    wrong.get(..5)
                );
            }
        }
    };
    on_page_threads([run(1.0), run(2.0), run(1.5)]);
}

#[test]
fn a_frame_far_from_the_page_has_gaps_and_ends_where_the_page_does() {
    with_window(BARS, |window| {
        let moving = window.frame_ahead();
        assert_eq!((moving.canvas().r, moving.canvas().b), (0xEE, 0xFF));
        let end = moving.scrolled(moving.scroll(), (50.0, 1e6));
        window.page.wheel_page(50.0, 1e6);
        assert_eq!(end, window.page.scroll_position());
        assert!(end.y > 2000.0, "{end:?}");
        assert!(moving.at(end).unwrap().gaps);
        let top = moving.scrolled(end, (0.0, -1e6));
        assert_eq!(top, Point::default());
        assert_eq!(moving.scrolled(end, (f32::NAN, f32::INFINITY)), end);
    });
}

#[test]
fn a_page_that_cannot_scroll_draws_nothing_ahead() {
    with_window("<p>short</p>", |window| {
        window.frame_ahead();
        let bytes = window.layers.stats().bytes;
        let size = window.size();
        let more = window
            .page
            .draw_ahead(&mut window.layers, size, &mut window.pixels);
        assert!(!more && window.layers.stats().bytes == bytes);
    });
}

#[test]
fn a_page_that_changed_gives_no_picture() {
    with_window(
        "<p id=p>text</p><div style='height:2000px'></div>",
        |window| {
            window.frame();
            value(&mut window.page, "(p.textContent = 'other', 1)");
            window.page.screenshot(false).unwrap();
            let size = window.size();
            let moving = window.page.moving_page(&mut window.layers, size);
            assert!(moving.is_none());
            let quads = |m: MovedPicture| {
                m.steps
                    .iter()
                    .filter(|s| matches!(s, Step::Quad(_)))
                    .count()
            };
            let moving = window.frame();
            assert!(quads(moving.at(Point::new(0.0, 10.0)).unwrap()) > 0);
        },
    );
}

/// The places (x, y) of the wheel that `takes` says are for the viewport.
fn takes(moving: &MovingPage, at: (f32, f32), by: (f32, f32)) -> bool {
    moving.takes_wheel(Some(Point::new(at.0, at.1)), by, moving.scroll())
}

const DOWN: (f32, f32) = (0.0, 20.0);
const RIGHT: (f32, f32) = (20.0, 0.0);

#[test]
fn the_page_gets_the_wheel_over_what_else_scrolls() {
    with_window(
        "<style>div{height:100px;width:200px}</style>\
         <div></div>\
         <div style='overflow:auto'><p style='height:500px'>y</div>\
         <div style='overflow-x:auto'><p style='width:900px;height:20px'>x</div>\
         <div style='overflow:hidden'><p style='height:500px'>hidden</div>\
         <iframe style='border:0;height:100px;width:200px' srcdoc='<p>frame'></iframe>\
         <div style='height:3000px'></div>",
        |window| {
            let moving = window.frame_ahead();
            for (y, down, right) in [
                (50.0, true, true),
                (150.0, false, true),
                (250.0, true, false),
            ] {
                assert_eq!(takes(&moving, (100.0, y), DOWN), down, "down at {y}");
                assert_eq!(takes(&moving, (100.0, y), RIGHT), right, "right at {y}");
                assert!(takes(&moving, (300.0, y), DOWN), "beside {y}");
            }
            assert!(moving.takes_wheel(None, DOWN, moving.scroll()));
            // After 100 px the scroller is where nothing was. The place before counts
            // too: the page may know better.
            let later = Point::new(0.0, 100.0);
            let at = |y| moving.takes_wheel(Some(Point::new(100.0, y)), DOWN, later);
            assert!(!at(50.0) && !at(150.0) && at(250.0) && !at(350.0));
            // A box that the script scrolls only counts for no one.
            window.moved(None, (0.0, 0.0), (0.0, 200.0));
            let moving = window.frame_ahead();
            assert!(takes(&moving, (100.0, 150.0), DOWN), "overflow: hidden");
            assert!(!takes(&moving, (100.0, 250.0), DOWN), "a frame");
        },
    );
}

#[test]
fn the_page_gets_the_wheel_where_a_listener_can_cancel_it() {
    with_window(
        "<style>div{height:100px;width:200px}</style><div id=a></div>\
         <div id=b><p style='position:absolute;left:300px;top:0;width:50px;height:50px'></div>\
         <div id=c></div><div style='height:3000px'></div>",
        |window| {
            value(
                &mut window.page,
                "(b.addEventListener('wheel', f = () => {}, {passive: false}), \
                 c.addEventListener('wheel', () => {}, {passive: true}), \
                 addEventListener('wheel', () => {}), 1)",
            );
            let moving = window.frame_ahead();
            let down = |moving: &MovingPage, x, y| takes(moving, (x, y), DOWN);
            assert!(down(&moving, 100.0, 50.0) && down(&moving, 100.0, 250.0));
            assert!(!down(&moving, 100.0, 150.0), "the element");
            assert!(!down(&moving, 320.0, 20.0), "what is in it");
            // A listener that comes later, without another change.
            value(&mut window.page, "(a.onwheel = () => {}, 1)");
            assert!(!down(&window.frame_ahead(), 100.0, 50.0));
            // One that can cancel everything.
            value(
                &mut window.page,
                "(addEventListener('wheel', () => {}, {passive: false}), 1)",
            );
            let moving = window.frame_ahead();
            assert!(!down(&moving, 100.0, 250.0));
            assert!(moving.takes_wheel(None, DOWN, moving.scroll()));
        },
    );
}

#[test]
fn a_listener_counts_where_its_element_has_no_box() {
    with_window(
        "<div id=a style='display:contents'><span>text text text</span></div>\
         <svg width=200 height=100 style='display:block'><g id=g>\
         <rect width=50 height=50 /></g></svg><div style='height:3000px'></div>",
        |window| {
            let moving = window.frame_ahead();
            assert!(takes(&moving, (20.0, 8.0), DOWN) && takes(&moving, (20.0, 60.0), DOWN));
            value(
                &mut window.page,
                "(a.append('more'), [a, g].map(e => \
                 e.addEventListener('wheel', () => {}, {passive: false})), 1)",
            );
            let moving = window.frame_ahead();
            assert!(!takes(&moving, (20.0, 8.0), DOWN), "the text");
            assert!(!takes(&moving, (20.0, 60.0), DOWN), "the image");
            assert!(takes(&moving, (300.0, 60.0), DOWN));
        },
    );
}

#[test]
fn a_box_counts_before_the_page_comes_to_it() {
    let boxes = |count: usize, height: usize| {
        format!(
            "<style>div{{height:{height}px;overflow:auto;width:200px}}</style>\
             <main style='height:2000px'></main>{}",
            "<div><p style='height:5000px'></div>".repeat(count)
        )
    };
    // The window is far ahead of a page that is busy.
    let later = Point::new(0.0, 2000.0);
    let place = |x| Some(Point::new(x, 50.0));
    with_window(boxes(20, 100), move |window| {
        let moving = window.frame_ahead();
        assert!(!moving.takes_wheel(place(100.0), DOWN, later));
        assert!(moving.takes_wheel(place(300.0), DOWN, later));
    });
    // Too many to know them all: only those near the viewport.
    with_window(boxes(400, 10), move |window| {
        let moving = window.frame_ahead();
        assert!(takes(&moving, (300.0, 50.0), DOWN));
        assert!(!moving.takes_wheel(place(300.0), DOWN, later));
    });
}

#[test]
fn a_frame_knows_a_new_scroll_container_at_once() {
    with_window(
        "<div id=d style='height:100px'><p style='height:500px'></div>\
         <div style='height:3000px'></div>",
        |window| {
            for k in 0..3 {
                window.frame_ahead();
                value(&mut window.page, "(d.style.overflow = 'auto', 1)");
                assert!(!takes(&window.frame(), (100.0, 50.0), DOWN), "open {k}");
                value(&mut window.page, "(d.style.overflow = '', 1)");
                assert!(takes(&window.frame(), (100.0, 50.0), DOWN), "closed {k}");
            }
        },
    );
}

#[test]
fn a_content_attribute_can_cancel_the_wheel() {
    with_window(
        "<div onwheel='event.preventDefault()' style='height:50px'></div>\
         <div style='height:3000px'></div>",
        |window| assert!(!takes(&window.frame_ahead(), (100.0, 20.0), DOWN)),
    );
}

#[test]
fn the_page_follows_the_window() {
    with_window(
        "<div id=d style='height:3000px'></div><script>log = [];\
         d.addEventListener('wheel', e => { e.preventDefault(); \
           log.push(['wheel', e.deltaY, e.clientY, e.cancelable, scrollY]) }, {passive: false});\
         addEventListener('scroll', () => log.push(['scroll', scrollY]));\
         addEventListener('scrollend', () => log.push(['scrollend', scrollY]))</script>",
        |window| {
            window.moved(Some((30.0, 40.0)), (0.0, 24.0), (0.0, 24.0));
            window.moved(Some((30.0, 40.0)), (0.0, 24.0), (0.0, 24.0));
            window
                .page
                .run_event_loop(Duration::from_secs(1), Duration::from_secs(30));
            assert_eq!(
                value(&mut window.page, "log.map(String)"),
                "[\"wheel,24,40,false,24\",\"scroll,24\",\"wheel,24,40,false,48\",\"scroll,48\",\
                 \"scrollend,48\"]"
            );
            // The steps after a notch have no event of their own, and the page ends where
            // it ends.
            value(&mut window.page, "(log = [], 1)");
            window.moved(None, (0.0, 0.0), (0.0, 1e9));
            assert_eq!(window.page.scroll_position().y, 2700.0);
            assert_eq!(
                value(&mut window.page, "log.map(String)"),
                "[\"scroll,2700\"]"
            );
        },
    );
}
