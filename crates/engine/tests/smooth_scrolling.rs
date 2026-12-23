//! `scroll-behavior`, `behavior: 'smooth'`, `scrollend` and scroll snapping
//! (ADR 0075), in virtual time. The numbers are Chrome 159's (headless, 60
//! frames per second).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{ClockMode, Key, Modifiers, Page, PageClock, Size, Url};
use swb_net::Fetcher;

mod common;
use common::{OnePage, finish_loading, new_page, on_page_thread, value};

/// A page in virtual time that shows `html` in 800 x 600 px.
fn load(html: &str) -> Page {
    let fetcher = Arc::new(OnePage::new(format!("<!DOCTYPE html>{html}"))) as Arc<dyn Fetcher>;
    let mut page = new_page(fetcher, 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.set_animations(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    finish_loading(&mut page, Duration::from_secs(20));
    page
}

fn run(page: &mut Page, ms: u64) {
    page.run_event_loop(Duration::from_millis(ms), Duration::from_secs(30));
}

fn check(page: &mut Page, js: &str, want: &str) {
    assert_eq!(value(page, js), want, "{js}");
}

/// A container of 100 x 100 px with 5000 px of content, a tall page, and a
/// log of the scroll events.
const TALL: &str = "<style>body { margin: 0; height: 9000px }\
    #s { width: 100px; height: 100px; overflow: auto } #s div { height: 5000px }\
    #far { position: absolute; top: 4000px }</style>\
    <div id=s><div></div></div><a id=far></a><script>var log = [];\
    for (const t of ['scroll', 'scrollend']) document.addEventListener(t, e => \
    log.push(t + ' ' + (e.target.id || 'doc')), true);\
    function ends() { return log.filter(l => l.startsWith('scrollend')).join() }</script>";

#[test]
fn a_smooth_scroll_takes_frames_and_ends_once() {
    on_page_thread(|| {
        let mut page = load(TALL);
        check(
            &mut page,
            "s.scrollTo({top: 1000, behavior: 'smooth'}), s.scrollTop",
            "0",
        );
        run(&mut page, 130);
        let half: f64 = value(&mut page, "s.scrollTop").parse().unwrap();
        assert!((250.0..700.0).contains(&half), "{half} after 130 ms");
        check(&mut page, "ends()", "\"\"");
        run(&mut page, 600);
        check(
            &mut page,
            "[s.scrollTop, ends(), log.length > 25]",
            "[1000,\"scrollend s\",true]",
        );
        // At once: one event of each kind; no change: none.
        check(
            &mut page,
            "log = [], s.scrollTo({top: 10, behavior: 'instant'}), s.scrollTop",
            "10",
        );
        run(&mut page, 100);
        check(&mut page, "log", "[\"scroll s\",\"scrollend s\"]");
        check(&mut page, "log = [], s.scrollTop = 10, s.scrollTop", "10");
        run(&mut page, 100);
        check(&mut page, "log", "[]");
    });
}

#[test]
fn the_property_makes_scrolls_smooth() {
    on_page_thread(|| {
        let mut page = load(&format!(
            "<style>html, #s {{ scroll-behavior: smooth }}</style>{TALL}"
        ));
        check(
            &mut page,
            "s.scrollTop = 100, scrollTo(0, 500), [s.scrollTop, scrollY]",
            "[0,0]",
        );
        run(&mut page, 1000);
        check(&mut page, "[s.scrollTop, scrollY]", "[100,500]");
        // `instant` jumps; a later scroll replaces the running one, and a
        // delta counts from where the content is.
        check(
            &mut page,
            "scrollTo({top: 0, behavior: 'instant'}), scrollY",
            "0",
        );
        check(
            &mut page,
            "for (let i = 0; i < 3; i++) scrollBy(0, 100); scrollY",
            "0",
        );
        run(&mut page, 1000);
        check(&mut page, "scrollY", "100");
        check(&mut page, "location.hash = 'far', scrollY", "100");
        run(&mut page, 2000);
        check(&mut page, "scrollY", "4000");
        check(&mut page, "s.scrollIntoView(), scrollY", "4000");
        run(&mut page, 100);
        check(
            &mut page,
            "scrollTo({top: 0, behavior: 'instant'}), scrollY",
            "0",
        );
        run(&mut page, 2000);
        check(&mut page, "scrollY", "0");
    });
}

#[test]
fn the_user_stops_a_smooth_scroll() {
    on_page_thread(|| {
        let mut page = load(TALL);
        check(
            &mut page,
            "scrollTo({top: 5000, behavior: 'smooth'}), scrollY",
            "0",
        );
        run(&mut page, 200);
        let before: f64 = value(&mut page, "scrollY").parse().unwrap();
        assert!(before > 0.0 && before < 5000.0);
        assert!(page.wheel(400.0, 300.0, 0.0, -20.0));
        run(&mut page, 2000);
        check(&mut page, "scrollY", &format!("{}", before - 20.0));
    });
}

/// Ten items of 200 px, 10 px apart, in a container of 300 px.
fn carousel(style: &str) -> String {
    format!(
        "<style>body {{ margin: 0; height: 2000px }} #c {{ width: 300px; height: 100px; \
         overflow: auto; display: flex; gap: 10px; {style} }} \
         #c i {{ flex: none; width: 200px; height: 80px; scroll-snap-align: start }}</style>\
         <div id=c tabindex=0>{}</div><script>var log = [];\
         c.onscrollend = () => log.push(c.scrollLeft)</script>",
        "<i></i>".repeat(10)
    )
}

#[test]
fn scripts_snap_at_once() {
    on_page_thread(|| {
        let mut page = load(&carousel("scroll-snap-type: x mandatory"));
        check(
            &mut page,
            "[50, 104, 106, 316, 1700, 1790].map(x => (c.scrollTo(x, 0), c.scrollLeft))",
            "[0,0,210,420,1680,1790]",
        );
        check(
            &mut page,
            "c.scrollTo(0, 0), [30, 700].map(x => (c.scrollTo(0, 0), c.scrollBy(x, 0), c.scrollLeft))",
            "[210,630]",
        );
        check(
            &mut page,
            "c.children[3].scrollIntoView({inline: 'end'}), c.scrollLeft",
            "630",
        );
        // A smooth scroll goes to the snap position.
        check(
            &mut page,
            "c.scrollTo({left: 0, behavior: 'instant'}), \
             c.scrollTo({left: 500, behavior: 'smooth'}), c.scrollLeft",
            "0",
        );
        run(&mut page, 1000);
        check(&mut page, "c.scrollLeft", "420");
        // A new layout keeps the element.
        check(
            &mut page,
            "c.children[0].style.width = '300px', c.scrollLeft",
            "520",
        );
        check(&mut page, "c.children[0].remove(), c.scrollLeft", "210");
        // The first layout snaps too.
        let mut page = load(&carousel(
            "scroll-snap-type: x mandatory; scroll-padding-left: 20px",
        ));
        check(&mut page, "c.scrollTo(104, 0), c.scrollLeft", "190");
    });
}

#[test]
fn the_wheel_and_the_keys_snap() {
    on_page_thread(|| {
        let mut page = load(&carousel("scroll-snap-type: x mandatory"));
        for (delta, result) in [(10.0, "0"), (110.0, "210"), (300.0, "420")] {
            page.wheel(50.0, 50.0, delta, 0.0);
            check(&mut page, "log = [], c.scrollLeft != 0", "true");
            run(&mut page, 1000);
            check(
                &mut page,
                "[c.scrollLeft, log.length, log[0]]",
                &format!("[{result},1,{result}]"),
            );
        }
        // Events in every frame are one gesture.
        for _ in 0..12 {
            page.wheel(50.0, 50.0, -25.0, 0.0);
            run(&mut page, 16);
        }
        check(&mut page, "c.scrollLeft", "120");
        run(&mut page, 1000);
        check(&mut page, "c.scrollLeft", "210");
        value(&mut page, "c.focus()");
        let key = |page: &mut Page, key: Key| {
            page.key_down(&key, Modifiers::default());
        };
        // Two presses at once go to the next item only.
        key(&mut page, Key::ArrowRight);
        key(&mut page, Key::ArrowRight);
        check(&mut page, "log = [], c.scrollLeft", "210");
        run(&mut page, 1000);
        check(&mut page, "[c.scrollLeft, ...log]", "[420,420]");
        // The other way during the movement: back.
        key(&mut page, Key::ArrowRight);
        run(&mut page, 50);
        key(&mut page, Key::ArrowLeft);
        run(&mut page, 1000);
        check(&mut page, "c.scrollLeft", "420");
        key(&mut page, Key::ArrowLeft);
        run(&mut page, 1000);
        check(&mut page, "c.scrollLeft", "210");
    });
}

#[test]
fn the_viewport_snaps() {
    on_page_thread(|| {
        let mut page = load(
            "<style>html { scroll-snap-type: y mandatory } body { margin: 0 }\
             section { height: 600px; scroll-snap-align: start }</style>\
             <section></section><section></section><section></section>",
        );
        check(&mut page, "scrollTo(0, 350), scrollY", "600");
        page.wheel(400.0, 300.0, 0.0, 400.0);
        run(&mut page, 1000);
        check(&mut page, "scrollY", "1200");
    });
}

/// A container with 20,000 snap areas scrolls and lays out in a moment.
#[test]
fn many_snap_areas() {
    on_page_thread(|| {
        let mut page = load(
            "<style>#c { width: 300px; height: 100px; overflow: auto; \
             scroll-snap-type: both mandatory } \
             #c i { display: block; height: 7px; scroll-snap-align: center }</style>\
             <div id=c></div><script>c.innerHTML = '<i></i>'.repeat(20000)</script>",
        );
        let started = std::time::Instant::now();
        check(
            &mut page,
            "for (let i = 0; i < 100; i++) c.scrollTo(0, i * 1000); c.scrollTop > 98000",
            "true",
        );
        assert!(started.elapsed() < Duration::from_secs(20));
    });
}

/// The styles of the containers of [`wheel_cases`]: items 210 px apart, and
/// items as wide as the scrollport.
const FULL: &str = "gap: 0; --w: 300px; scroll-snap-type: x";

/// Wheel events of `delta` px, `pause` ms apart, from the offset `start`:
/// the offset at the end and the number of `scrollend` events. Chrome 159
/// takes the nearest position, whatever the direction was: single notches
/// of 40 to 100 px go back, and `scroll-snap-stop: always` stops nothing.
#[test]
fn the_wheel_snaps_to_the_nearest_position() {
    // Style, start, delta, events, pause, the end.
    let always = "scroll-snap-type: x mandatory; --stop: always";
    let items = "scroll-snap-type: x mandatory";
    let near = "scroll-snap-type: x proximity";
    let full = format!("{FULL} mandatory");
    let full_near = format!("{FULL} proximity");
    let cases = [
        (items, 0, 40, 1, 0, 0),
        (items, 0, 48, 1, 0, 0),
        (items, 0, 100, 1, 0, 0),
        (items, 0, 120, 1, 0, 210),
        (items, 0, 160, 1, 0, 210),
        (items, 0, 250, 1, 0, 210),
        (items, 0, 500, 1, 0, 420),
        (items, 420, -48, 1, 0, 420),
        (items, 0, 48, 2, 16, 0),
        (items, 0, 48, 4, 50, 210),
        (items, 0, 100, 3, 50, 210),
        (items, 0, 120, 5, 16, 630),
        (near, 0, 48, 1, 0, 0),
        (near, 0, 120, 1, 0, 210),
        (near, 0, 500, 1, 0, 420),
        (always, 0, 48, 1, 0, 0),
        (always, 0, 500, 1, 0, 420),
        (always, 0, 120, 5, 16, 630),
        (full.as_str(), 0, 120, 1, 0, 0),
        (&full, 0, 160, 1, 0, 300),
        (&full, 0, 500, 1, 0, 600),
        (&full, 0, 48, 4, 50, 300),
        (&full, 0, 100, 3, 50, 300),
        (&full, 0, 120, 5, 16, 600),
        (&full_near, 0, 48, 1, 0, 0),
        (&full_near, 0, 120, 1, 0, 120),
        (&full_near, 0, 250, 1, 0, 300),
    ];
    let cases: Vec<_> = cases
        .into_iter()
        .map(|c| (c.0.to_owned(), c.1, c.2, c.3, c.4, c.5))
        .collect();
    on_page_thread(move || {
        for (style, start, delta, events, pause, end) in cases {
            let mut page = load(&format!(
                "{}<style>#c i {{ width: var(--w, 200px); scroll-snap-stop: var(--stop, normal) }}\
                 </style>",
                carousel(&style)
            ));
            value(&mut page, &format!("c.scrollTo({start}, 0)"));
            run(&mut page, 500);
            value(&mut page, "log = []");
            for _ in 0..events {
                assert!(page.wheel(50.0, 50.0, delta as f32, 0.0));
                run(&mut page, pause);
            }
            run(&mut page, 1000);
            assert_eq!(
                value(&mut page, "[c.scrollLeft, ...log]"),
                format!("[{end},{end}]"),
                "{style}: {events} x {delta} px from {start}, {pause} ms apart"
            );
        }
    });
}

/// The vertical jitter of a trackpad: the page scrolls and the carousel
/// still snaps; a wheel that moves nothing changes nothing.
#[test]
fn a_wheel_on_the_other_axis_leaves_the_snap() {
    on_page_thread(|| {
        for (pause, page_scrolls) in [(8, true), (40, true), (140, true), (40, false)] {
            let mut page = load(&carousel("scroll-snap-type: x mandatory"));
            if !page_scrolls {
                value(&mut page, "document.body.style.height = '100px'");
            }
            assert!(page.wheel(50.0, 50.0, 130.0, 0.0));
            for _ in 0..3 {
                run(&mut page, pause);
                assert_eq!(page.wheel(50.0, 50.0, 0.0, 3.0), page_scrolls);
            }
            run(&mut page, 1000);
            check(&mut page, "[c.scrollLeft, ...log]", "[210,210]");
        }
        // The viewport that snaps on the other axis than the wheel.
        let mut page = load(
            "<style>html { scroll-snap-type: x mandatory } body { margin: 0; width: 3000px;\
             display: flex } section { flex: none; width: 1000px; height: 100px;\
             scroll-snap-align: start }</style><section></section><section></section><section>",
        );
        assert!(page.wheel(400.0, 300.0, 700.0, 0.0));
        run(&mut page, 40);
        assert!(!page.wheel(400.0, 300.0, 0.0, 3.0));
        run(&mut page, 1000);
        check(&mut page, "scrollX", "1000");
    });
}

/// A trackpad that says when the gesture starts and ends: resting fingers
/// do not snap, and any container has one `scrollend` for the gesture.
#[test]
fn a_gesture_with_phases_ends_once() {
    on_page_thread(|| {
        for (style, end) in [("scroll-snap-type: x mandatory", 210), ("", 120)] {
            let mut page = load(&carousel(style));
            page.wheel_gesture(true);
            page.wheel(50.0, 50.0, 60.0, 0.0);
            run(&mut page, 3000);
            check(&mut page, "[c.scrollLeft, ...log]", "[60]");
            page.wheel(50.0, 50.0, 60.0, 0.0);
            run(&mut page, 400);
            // The fingers go up, and the momentum starts within 100 ms.
            page.wheel_gesture(false);
            run(&mut page, 30);
            page.wheel_gesture(true);
            run(&mut page, 1000);
            check(&mut page, "[c.scrollLeft, ...log]", "[120]");
            page.wheel_gesture(false);
            run(&mut page, 1000);
            check(
                &mut page,
                "[c.scrollLeft, ...log]",
                &format!("[{end},{end}]"),
            );
        }
    });
}

/// `scrollTo` in each frame (Chrome 159; it fires no `scrollend` at the end
/// of the first case, swb does).
#[test]
fn a_scroll_to_the_same_target_goes_on() {
    on_page_thread(|| {
        let mut page = load(TALL);
        value(
            &mut page,
            "window.each = (n, to) => { let i = 0; (function f() { if (i < n) { \
             s.scrollTo({top: to(i), behavior: 'smooth'}); i++; requestAnimationFrame(f) } })() }",
        );
        let top = |page: &mut Page| -> f64 { value(page, "s.scrollTop").parse().unwrap() };
        value(&mut page, "each(90, () => 2000)");
        run(&mut page, 400);
        assert!(top(&mut page) > 1000.0, "{}", top(&mut page));
        run(&mut page, 3000);
        check(&mut page, "[s.scrollTop, ends()]", "[2000,\"scrollend s\"]");
        // Another target in each frame: 2 px per frame, 112 after 56.
        value(
            &mut page,
            "s.scrollTo({top: 0, behavior: 'instant'}); each(56, i => 2000 + i)",
        );
        run(&mut page, 56 * 1000 / 60);
        assert!(
            (100.0..150.0).contains(&top(&mut page)),
            "{}",
            top(&mut page)
        );
        run(&mut page, 3000);
        check(&mut page, "s.scrollTop", "2055");
    });
}

/// Fragment links and the history with `scroll-behavior: smooth`. Chrome
/// gives the same offsets with `prefers-reduced-motion: reduce` (measured);
/// swb reads that setting nowhere in scrolling.
#[test]
fn fragments_and_the_history_scroll_smoothly() {
    on_page_thread(|| {
        let mut page = load(
            "<style>html { scroll-behavior: smooth } body { margin: 0; height: 6000px }\
                 a { position: absolute }</style><a id=l1 href='#p1' style='top: 0'>x</a>\
                 <a id=p1 style='top: 1000px'>1</a><a id=p2 style='top: 3000px'>2</a>\
                 <script>var ends = []; document.onscrollend = () => ends.push(scrollY)</script>",
        );
        // The script, the offset after it, the offsets 133 ms later and
        // at the end, and the fragment then.
        let steps = [
            ("l1.click()", 0, (250, 620), 1000, "#p1"),
            ("location.hash = 'p2'", 1000, (1189, 1591), 3000, "#p2"),
            ("history.back()", 3000, (2409, 2811), 1000, "#p1"),
            ("history.back()", 1000, (380, 750), 0, ""),
            ("history.forward()", 0, (250, 620), 1000, "#p1"),
            ("location.replace('#p2')", 1000, (1189, 1591), 3000, "#p2"),
            ("l1.scrollIntoView()", 3000, (2546, 2837), 0, "#p2"),
        ];
        for (script, now, (low, high), end, hash) in steps {
            let js = format!("ends = [], {script}, scrollY");
            check(&mut page, &js, &now.to_string());
            run(&mut page, 133);
            let y: f64 = value(&mut page, "scrollY").parse().unwrap();
            assert!(
                (f64::from(low)..=f64::from(high)).contains(&y),
                "{script}: {y} after 133 ms"
            );
            run(&mut page, 2000);
            check(
                &mut page,
                "[scrollY, location.hash, ...ends]",
                &format!("[{end},\"{hash}\",{end}]"),
            );
        }
        // The same fragment again scrolls too, but not from a script
        // that sets `location.hash` to what it is.
        check(&mut page, "location.hash = 'p2', scrollY", "0");
        run(&mut page, 1000);
        check(&mut page, "scrollY", "0");
    });
}
