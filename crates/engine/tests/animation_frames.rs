//! The time of CSS animations in the page (ADR 0044 sections 2 and 8, M13
//! feature 3b): the rendering updates that animations need, with and
//! without scripts, in virtual time; the catch-up of a screenshot; idle
//! pages with running animations; `--animations off`. Pages come from an
//! in-memory fetcher; scripts run on a thread with a 16 MiB stack.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{ClockMode, Page, PageClock, Size, Url};
use swb_net::Fetcher;

mod common;
use common::{TestSite, finish_loading, new_page, on_page_thread, value};

const URL: &str = "https://site.test/page.html";

/// A page in virtual time that shows `html`.
fn load(html: &str, javascript: bool, animations: bool) -> Page {
    let mut site = TestSite::default();
    site.pages.insert(URL.to_owned(), html.to_owned());
    let mut page = new_page(
        Arc::new(site) as Arc<dyn Fetcher>,
        2,
        Size::new(400.0, 300.0),
    );
    page.set_javascript(javascript);
    page.set_animations(animations);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.navigate(Url::parse(URL).unwrap());
    finish_loading(&mut page, Duration::from_secs(20));
    page
}

/// An infinite animation of 1 s: `left` from 0 to 100px.
const INFINITE: &str = "<!DOCTYPE html><style>body { margin: 0 } \
    #a { position: absolute; width: 10px; height: 10px; background: red; \
    animation: k 1s linear infinite } \
    @keyframes k { from { left: 0 } to { left: 100px } }</style><div id=a></div>";

/// The left edge of `#a` in the layout of `page`.
fn left(page: &mut Page) -> f32 {
    let node = common::node(page, "a");
    page.element_box(node).map_or(f32::NAN, |r| r.x)
}

#[test]
fn settling_costs_the_iterations_not_the_frames() {
    on_page_thread(|| {
        for javascript in [false, true] {
            let mut page = load(INFINITE, javascript, true);
            let before = page.animation_updates();
            page.run_event_loop(Duration::from_secs(10), Duration::from_secs(30));
            let updates = page.animation_updates() - before;
            // One update per iteration (plus the first, which resolves the
            // pending play), not 60 per second.
            assert!(
                (9..=13).contains(&updates),
                "javascript {javascript}: {updates} updates in 10 s"
            );
        }
    });
}

/// `INFINITE` with a chain of 500 timers of 10 ms; each task also reads the
/// computed style if `read` is true.
fn with_timer_chain(read: bool) -> String {
    let body = if read {
        "getComputedStyle(document.getElementById('a')).left;"
    } else {
        ""
    };
    format!(
        "{INFINITE}<script>let n = 0; function f() {{ {body} if (++n < 500) setTimeout(f, 10); }} \
         f();</script>"
    )
}

#[test]
fn tasks_that_read_no_style_cost_no_catch_up() {
    on_page_thread(|| {
        let mut page = load(&with_timer_chain(false), true, true);
        let before = page.animation_updates();
        page.run_event_loop(Duration::from_secs(5), Duration::from_secs(30));
        let updates = page.animation_updates() - before;
        // The updates of the iteration ends only, as without the timers;
        // 500 tasks in 5 s add none.
        assert!((4..=8).contains(&updates), "{updates} updates in 5 s");
        // Reading the style catches up to the grid.
        let before = page.animation_updates();
        let l = left(&mut page);
        assert!(page.animation_updates() <= before + 1);
        assert!(l.is_finite());
    });
}

#[test]
fn tasks_that_read_the_style_catch_up_at_the_grid() {
    on_page_thread(|| {
        let mut page = load(&with_timer_chain(true), true, true);
        let before = page.animation_updates();
        page.run_event_loop(Duration::from_secs(5), Duration::from_secs(30));
        let updates = page.animation_updates() - before;
        // One catch-up per grid frame that a task reads: far more than the
        // iteration ends, at most one per 10 ms task.
        assert!((100..=500).contains(&updates), "{updates} updates in 5 s");
    });
}

#[test]
fn a_screenshot_catches_up_to_the_frame_grid() {
    on_page_thread(|| {
        let mut page = load(INFINITE, false, true);
        page.run_event_loop(Duration::from_millis(1250), Duration::from_secs(30));
        // 1250 ms is on the grid (75 frames): a quarter of the second
        // iteration.
        assert!((left(&mut page) - 25.0).abs() < 0.01, "{}", left(&mut page));
        page.screenshot(false).unwrap();
    });
}

#[test]
fn running_animations_leave_the_page_idle() {
    on_page_thread(|| {
        let mut page = load(INFINITE, true, true);
        assert!(page.wait_until_idle(Duration::from_millis(500), Duration::from_secs(10)));
    });
}

#[test]
fn animations_off_resets_the_properties() {
    on_page_thread(|| {
        let mut page = load(INFINITE, true, false);
        page.run_event_loop(Duration::from_millis(500), Duration::from_secs(30));
        assert_eq!(left(&mut page), 0.0);
        assert_eq!(
            value(
                &mut page,
                "getComputedStyle(document.getElementById('a')).animationName + ' ' \
                 + document.getAnimations().length"
            ),
            "\"none 0\""
        );
        assert_eq!(page.animation_updates(), 0);
    });
}

/// A page in virtual time with painted frames (as the GUI), rendered once
/// (the visibility test runs after a display list).
fn load_painted(html: &str, javascript: bool) -> Page {
    let mut page = load(html, javascript, true);
    page.set_paints_frames(true);
    common::render_viewport(&mut page);
    page
}

/// An infinite 1 s marquee (`transform` in an `overflow: hidden` strip)
/// and a fading box (`opacity`) at `top`, and a spinner (`steps(8)`) under
/// `display: none`.
fn offscreen(top: u32) -> String {
    format!(
        "<!DOCTYPE html><style>body {{ margin: 0; height: 5000px }} \
         .strip {{ position: absolute; top: {top}px; width: 300px; height: 15px; overflow: hidden }} \
         .track {{ width: 600px; height: 15px; background: red; animation: m 1s linear infinite }} \
         .fade {{ position: absolute; top: {top}px; left: 320px; width: 20px; height: 20px; \
           background: blue; animation: f 1s linear infinite }} \
         .hidden {{ display: none }} .seg {{ width: 5px; height: 5px; animation: f 1s steps(8) infinite }} \
         @keyframes m {{ to {{ transform: translateX(-50%) }} }} \
         @keyframes f {{ to {{ opacity: 0 }} }}</style>\
         <div class=strip><div class=track></div></div><div class=fade></div>\
         <div class=hidden><div class=seg></div></div>"
    )
}

#[test]
fn offscreen_animations_cost_only_their_event_times() {
    on_page_thread(|| {
        let mut page = load_painted(&offscreen(2000), true);
        let before = page.animation_updates();
        page.run_event_loop(Duration::from_secs(10), Duration::from_secs(30));
        let updates = page.animation_updates() - before;
        // The iteration ends of the two animations (in step), not 60 frames
        // per second.
        assert!((9..=13).contains(&updates), "{updates} updates in 10 s");
    });
}

#[test]
fn visible_animations_need_each_frame_and_scrolling_shows_them() {
    on_page_thread(|| {
        let mut page = load_painted(&offscreen(100), true);
        let before = page.animation_updates();
        page.run_event_loop(Duration::from_secs(1), Duration::from_secs(30));
        let updates = page.animation_updates() - before;
        assert!((55..=65).contains(&updates), "{updates} updates in 1 s");
        // Offscreen, then scrolled into view: the next display list shows
        // them, and the frames follow.
        let mut page = load_painted(&offscreen(2000), true);
        page.scroll_to(swb_engine::Point::new(0.0, 1900.0));
        common::render_viewport(&mut page);
        let before = page.animation_updates();
        page.run_event_loop(Duration::from_secs(1), Duration::from_secs(30));
        let updates = page.animation_updates() - before;
        assert!((55..=65).contains(&updates), "{updates} updates in 1 s");
        // Scrolled away again.
        page.scroll_to(swb_engine::Point::new(0.0, 0.0));
        common::render_viewport(&mut page);
        let before = page.animation_updates();
        page.run_event_loop(Duration::from_secs(1), Duration::from_secs(30));
        let updates = page.animation_updates() - before;
        assert!(updates <= 3, "{updates} updates in 1 s");
    });
}

/// A spinner of my own in the structure of a material spinner (M20 step
/// 7c, ADR 0044): a rotating container, layers (absolute; a rotation of
/// several turns and a fade) and halves (relative, `overflow: hidden`) with
/// an absolute circle that swings, at `top`; `extra` is more CSS (rules
/// that make the bounds unknown).
fn spinner(top: u32, extra: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body {{ margin: 0; height: 5000px }} \
         .sp {{ position: relative; margin: {top}px 0 0 100px; width: 28px; height: 28px }} \
         .rot {{ width: 100%; height: 100%; animation: rot 1.5s linear infinite }} \
         .layer {{ position: absolute; top: 0; width: 100%; height: 100%; opacity: 0; \
           animation: spin 5s linear infinite, fade 5s linear infinite }} \
         .half {{ position: relative; display: inline-block; width: 50%; height: 100%; \
           overflow: hidden }} \
         .circle {{ position: absolute; top: 0; bottom: 0; left: 0; width: 200%; \
           box-sizing: border-box; border: 3px solid blue; border-radius: 50%; \
           animation: swing 1.3s ease-in-out infinite }} \
         @keyframes rot {{ to {{ transform: rotate(1turn) }} }} \
         @keyframes spin {{ 50% {{ transform: rotate(540deg) }} to {{ transform: rotate(3turn) }} }} \
         @keyframes fade {{ to {{ opacity: 1 }} }} \
         @keyframes swing {{ 0% {{ transform: rotate(130deg) }} 50% {{ transform: rotate(-5deg) }} \
           to {{ transform: rotate(130deg) }} }} {extra}</style>\
         <div class=sp><div class=rot>\
         <div class=layer><div class=half><div class=circle></div></div>\
         <div class=half><div class=circle></div></div></div>\
         <div class=layer><div class=half><div class=circle></div></div>\
         <div class=half><div class=circle></div></div></div></div></div>"
    )
}

/// The animation updates in 1 s of virtual time of a page that is rendered
/// once (the visibility test runs after a display list), with and without
/// scripts: they must be about equal.
fn updates_in_a_second(html: &str, scroll: f32) -> u64 {
    let mut counts = Vec::new();
    for javascript in [false, true] {
        let mut page = load_painted(html, javascript);
        if scroll > 0.0 {
            page.scroll_to(swb_engine::Point::new(0.0, scroll));
            common::render_viewport(&mut page);
        }
        let before = page.animation_updates();
        page.run_event_loop(Duration::from_secs(1), Duration::from_secs(30));
        counts.push(page.animation_updates() - before);
    }
    // A script's timers can add a frame at the edge of the second.
    assert!(
        counts[0].abs_diff(counts[1]) <= 2,
        "with and without scripts: {counts:?}"
    );
    counts[0].max(counts[1])
}

#[test]
fn a_spinner_costs_frames_only_while_it_can_show() {
    on_page_thread(|| {
        // Below the fold (the viewport is 400 x 300): the event times only.
        let updates = updates_in_a_second(&spinner(2000, ""), 0.0);
        assert!(updates <= 3, "{updates} updates in 1 s");
        // In view, and at the edge (the viewport's last row).
        for top in [100, 299] {
            let updates = updates_in_a_second(&spinner(top, ""), 0.0);
            assert!((55..=65).contains(&updates), "top {top}: {updates} updates");
        }
        // Scrolled into view.
        let updates = updates_in_a_second(&spinner(2000, ""), 1950.0);
        assert!((55..=65).contains(&updates), "scrolled: {updates} updates");
    });
}

#[test]
fn a_spinner_whose_bounds_are_unknown_stays_visible() {
    on_page_thread(|| {
        // Each case makes the bound of the container unknown: a `rotate`
        // property next to the animated `transform`; a non-uniform scale
        // of the ancestors (a circle becomes an ellipse); a `translate`
        // animation (not a rotation); a skew.
        for (what, extra) in [
            ("a rotate property", ".rot { rotate: 10deg }"),
            ("a scaled ancestor", ".sp { transform: scaleX(2) }"),
            (
                "a translate animation",
                ".rot { animation: tr 1.5s linear infinite } \
                 @keyframes tr { to { transform: translateX(5px) } }",
            ),
            ("a skewed ancestor", ".sp { transform: skewX(20deg) }"),
        ] {
            let updates = updates_in_a_second(&spinner(2000, extra), 0.0);
            // The layers and circles keep their bounds, the container does
            // not: it needs every frame.
            assert!(
                (55..=65).contains(&updates),
                "{what}: {updates} updates in 1 s"
            );
        }
    });
}

#[test]
fn an_absolute_owner_is_clipped_by_its_containing_block_chain_only() {
    on_page_thread(|| {
        // The clip (`overflow: hidden`) is static and far below the fold,
        // the absolute child's containing block is the initial one: the
        // clip does not clip it, so its animation shows in the viewport.
        for animation in ["transform: translateX(50px)", "transform: rotate(1turn)"] {
            let html = format!(
                "<!DOCTYPE html><style>body {{ margin: 0; height: 5000px }} \
                 .clip {{ margin-top: 2000px; width: 50px; height: 50px; overflow: hidden }} \
                 .c {{ position: absolute; top: 100px; left: 100px; width: 30px; height: 30px; \
                   background: red; animation: k 1s linear infinite }} \
                 @keyframes k {{ to {{ {animation} }} }}</style>\
                 <div class=clip><div class=c></div></div>"
            );
            let updates = updates_in_a_second(&html, 0.0);
            assert!(
                (55..=65).contains(&updates),
                "{animation}: {updates} updates"
            );
            // The same with a positioned clip: it is the containing block,
            // so it clips the child, and it is out of view.
            let html = html.replace(".clip {", ".clip { position: relative;");
            let updates = updates_in_a_second(&html, 0.0);
            assert!(
                updates <= 3,
                "{animation}, positioned clip: {updates} updates"
            );
        }
    });
}

#[test]
fn an_element_without_a_box_is_no_clip_and_no_containing_block() {
    on_page_thread(|| {
        // `display: contents` with `overflow` and `position`: the element
        // has no box, so it neither clips nor contains the animated child,
        // which shows in the viewport.
        for (what, child) in [
            ("absolute", "position: absolute; top: 100px; left: 100px;"),
            ("static", "margin: 100px 0 0 100px;"),
        ] {
            let html = format!(
                "<!DOCTYPE html><style>body {{ margin: 0; height: 5000px }} \
                 .c {{ display: contents; position: relative; overflow: hidden }} \
                 .a {{ {child} width: 30px; height: 30px; background: red; \
                   animation: k 1s linear infinite }} \
                 @keyframes k {{ to {{ transform: translateX(50px) }} }}</style>\
                 <div class=c><div class=a></div></div>"
            );
            let updates = updates_in_a_second(&html, 0.0);
            assert!((55..=65).contains(&updates), "{what}: {updates} updates");
        }
    });
}

/// A 20 px box at `top` that turns about its center (absolutely positioned,
/// or static with `static_outer`), with a 300 px bar whose origin is 100 px
/// below that center and that turns back about it: the bar keeps pointing
/// up while its origin circles, so it reaches 400 px from the center of the
/// box (the review of M20 step 7c).
fn nested_turning(top: u32, static_outer: bool) -> String {
    let place = if static_outer {
        format!("margin: {top}px 0 0 100px;")
    } else {
        format!("position: absolute; top: {top}px; left: 100px;")
    };
    format!(
        "<!DOCTYPE html><style>body {{ margin: 0; height: 5000px }} \
         .o {{ {place} width: 20px; height: 20px; background: red; \
           animation: k 1s linear infinite }} \
         .i {{ position: absolute; left: 10px; top: -190px; width: 10px; height: 300px; \
           background: blue; transform-origin: 0 100%; animation: b 1s linear infinite }} \
         @keyframes k {{ to {{ transform: rotate(1turn) }} }} \
         @keyframes b {{ to {{ transform: rotate(-1turn) }} }}</style>\
         <div class=o><div class=i></div></div>"
    )
}

#[test]
fn a_rotation_inside_a_rotation_counts_with_its_whole_disc() {
    on_page_thread(|| {
        // At top 640 the bar spans y 450 to 750 now and y 250 to 550 after
        // half a turn: the outer disc must hold the inner disc, not the
        // inner box now. At top 900 neither can reach the viewport.
        for static_outer in [false, true] {
            let updates = updates_in_a_second(&nested_turning(640, static_outer), 0.0);
            assert!(
                (55..=65).contains(&updates),
                "static {static_outer}: {updates} updates"
            );
            let updates = updates_in_a_second(&nested_turning(900, static_outer), 0.0);
            assert!(
                updates <= 3,
                "static {static_outer}, far: {updates} updates"
            );
        }
    });
}

/// A 100 px box that turns about its center, at `top` (the viewport is 300
/// px high): its disc has the radius 72 px.
fn turning_box(top: u32, origin: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body {{ margin: 0; height: 5000px }} \
         .b {{ position: absolute; left: 100px; top: {top}px; width: 100px; height: 100px; \
           background: blue; transform-origin: {origin}; animation: t 10s linear infinite }} \
         @keyframes t {{ to {{ transform: rotate(1turn) }} }}</style><div class=b></div>"
    )
}

#[test]
fn the_disc_of_a_rotation_is_tight() {
    on_page_thread(|| {
        // About the center: the farthest corner is 70.7 px away (the bound
        // adds 1 % and 1 px: 72.4).
        for (top, frames) in [(310, true), (320, true), (330, false), (400, false)] {
            let updates = updates_in_a_second(&turning_box(top, "50% 50%"), 0.0);
            assert_eq!(updates > 20, frames, "top {top}: {updates} updates");
        }
        // About the top left corner: the disc has the radius 141 px around
        // (100, top): at top 430 it ends at y 289; at 450 (y 309) it does not
        // reach the viewport.
        for (top, frames) in [(430, true), (450, false)] {
            let updates = updates_in_a_second(&turning_box(top, "0 0"), 0.0);
            assert_eq!(updates > 20, frames, "corner, top {top}: {updates} updates");
        }
    });
}

#[test]
fn many_turning_elements_below_the_fold_cost_no_frames_and_little_time() {
    on_page_thread(|| {
        // 3,000 turning boxes, some nested: a bound per owner in one walk,
        // the nesting folded in one pass.
        let mut html = String::from(
            "<!DOCTYPE html><style>body { margin: 0; height: 9000px } \
             .b { position: absolute; left: 10px; top: 4000px; width: 10px; height: 10px; \
               animation: t 2s linear infinite } \
             .n { width: 8px; height: 8px; animation: t 2s linear infinite } \
             @keyframes t { to { transform: rotate(1turn) } }</style>",
        );
        for _ in 0..1000 {
            html.push_str("<div class=b><div class=n><div class=n></div></div></div>");
        }
        let started = std::time::Instant::now();
        let updates = updates_in_a_second(&html, 0.0);
        assert!(updates <= 3, "{updates} updates in 1 s");
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "took {:?}",
            started.elapsed()
        );
    });
}

/// A page with two keyframes rules and a log of the animation events.
const EVENTS: &str = "<!DOCTYPE html><style>body { margin: 0 } #e { width: 10px; height: 10px } \
    @keyframes a { from { opacity: 1 } to { opacity: 0.5 } } \
    @keyframes b { from { width: 10px } to { width: 20px } }</style><div id=e></div><script> \
    window.LOG = []; \
    for (const t of ['animationstart', 'animationiteration', 'animationend', 'animationcancel']) \
      document.addEventListener(t, (e) => LOG.push(e.type + ' ' + e.animationName + ' ' \
        + (e.type === 'animationcancel' ? '~' : e.elapsedTime))); \
    </script>";

/// The case `events-restart-and-pause` of `css-animations.json` in one
/// script, in virtual time: an animation created paused starts (its event
/// comes at once), runs after `animation-play-state: running` and ends; a
/// finished animation whose name goes gets no `animationcancel`.
#[test]
fn events_of_a_paused_start_and_a_restart() {
    on_page_thread(|| {
        let mut page = load(EVENTS, true, true);
        let js = "(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)); \
            const e = document.getElementById('e'); e.style.animation = 'a 200ms linear paused'; \
            await wait(100); e.style.animationPlayState = 'running'; await wait(300); \
            const one = LOG.join(', '); LOG.length = 0; e.style.animation = 'none'; \
            await wait(20); e.style.animation = 'a 50ms linear'; await wait(20); \
            e.style.animation = 'b 50ms linear'; await wait(200); \
            return one + ' | ' + LOG.join(', '); })()";
        assert_eq!(
            value(&mut page, js),
            "\"animationstart a 0, animationend a 0.2 | animationstart a 0, \
             animationcancel a ~, animationstart b 0, animationend b 0.05\""
        );
    });
}

#[test]
fn events_of_a_style_change_without_a_read() {
    on_page_thread(|| {
        let mut page = load(EVENTS, true, true);
        value(
            &mut page,
            "document.getElementById('e').style.animation = 'a 50ms linear'",
        );
        page.run_event_loop(Duration::from_millis(20), Duration::from_secs(30));
        value(
            &mut page,
            "document.getElementById('e').style.animation = 'b 50ms linear'",
        );
        page.run_event_loop(Duration::from_millis(200), Duration::from_secs(30));
        assert_eq!(
            value(&mut page, "LOG.join(', ')"),
            "\"animationstart a 0, animationcancel a ~, animationstart b 0, animationend b 0.05\""
        );
    });
}

/// An infinite 1 s fill animation of a `circle` in an `<svg>` at `top`. The
/// fragment tree has a box for the `<svg>` and none for the `<circle>`.
fn svg_owner(top: u32) -> String {
    format!(
        "<!DOCTYPE html><style>body {{ margin: 0; height: 5000px }} \
         svg {{ position: absolute; top: {top}px }} \
         @keyframes k {{ from {{ fill: red }} to {{ fill: blue }} }} \
         circle {{ animation: k 1s linear infinite }}</style>\
         <svg width=100 height=100><circle cx=50 cy=50 r=40></circle></svg>"
    )
}

#[test]
fn an_owner_inside_an_svg_paints_through_the_svg_box() {
    on_page_thread(|| {
        for javascript in [false, true] {
            let mut page = load_painted(&svg_owner(100), javascript);
            let before = page.animation_updates();
            page.run_event_loop(Duration::from_secs(1), Duration::from_secs(30));
            let updates = page.animation_updates() - before;
            assert!(
                (55..=65).contains(&updates),
                "js {javascript}: {updates} updates in 1 s"
            );
            // The svg box out of the viewport: the owner costs no frames.
            let mut page = load_painted(&svg_owner(2000), javascript);
            let before = page.animation_updates();
            page.run_event_loop(Duration::from_secs(1), Duration::from_secs(30));
            let updates = page.animation_updates() - before;
            assert!(updates <= 3, "js {javascript}: {updates} updates in 1 s");
        }
    });
}

/// A frame document without scripts (`sandbox` without `allow-scripts`)
/// whose animation ends: its events have no task to take them, and are
/// dropped, so that no update stays due.
#[test]
fn a_frame_document_without_scripts_leaves_no_events() {
    on_page_thread(|| {
        let inner = "<style>@keyframes k { to { opacity: 0.5 } } \
            div { width: 20px; height: 20px; background: red; animation: k 100ms linear }\
            </style><div></div>";
        let html = format!(
            "<!DOCTYPE html><style>body {{ margin: 0 }} iframe {{ border: 0; width: 100px; \
             height: 100px }}</style><iframe sandbox srcdoc=\"{inner}\"></iframe>\
             <script>var a = 1</script>"
        );
        let mut page = load(&html, true, true);
        page.set_paints_frames(true);
        common::render_viewport(&mut page);
        page.run_event_loop(Duration::from_millis(600), Duration::from_secs(30));
        assert!(!page.animations_running(), "an update is still due");
        let before = page.animation_updates();
        page.run_event_loop(Duration::from_secs(1), Duration::from_secs(30));
        assert_eq!(page.animation_updates(), before);
    });
}

/// Four infinite animations whose `ready` and `finished` promises a script
/// watches, and a change after 300 ms that cancels three of them in one
/// update (`display: none`, a removed name, a removed element).
const PROMISE_ORDER: &str = "<!DOCTYPE html><style>@keyframes a { to { opacity: 0.5 } } \
    .x { width: 50px; height: 50px; background: red; animation: a 10s infinite }</style>\
    <div class=x id=d1></div><div class=x id=d2></div><div class=x id=d3></div>\
    <div class=x id=d4></div><script>\
    window.out = []; \
    window.addEventListener('unhandledrejection', (e) => out.push('UNHANDLED ' + e.reason)); \
    const as = document.getAnimations(); \
    as.forEach((a, i) => { a.ready.then(() => out.push('ready' + i)); \
      a.finished.then(() => out.push('fin' + i), (e) => out.push('rej' + i + ' ' + e.name)); }); \
    setTimeout(() => { d1.style.display = 'none'; d2.style.animationName = 'none'; \
      d3.remove(); }, 300);</script>";

/// Promises settle in the order of the animations' creation, in every run
/// (the waiting list is not a hash map; with virtual time a run repeats).
#[test]
fn promises_settle_in_the_order_of_creation() {
    on_page_thread(|| {
        let expected = "\"ready0 ready1 ready2 ready3 rej0 AbortError rej1 AbortError \
                        rej2 AbortError\"";
        for run in 0..8 {
            let mut page = load(PROMISE_ORDER, true, true);
            page.run_event_loop(Duration::from_millis(600), Duration::from_secs(30));
            assert_eq!(value(&mut page, "out.join(' ')"), expected, "run {run}");
        }
    });
}
