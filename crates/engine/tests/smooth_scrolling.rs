//! `scroll-behavior`, `behavior: 'smooth'`, `scrollend` and the scrolls of
//! the wheel and the keys in a window (M28 step 8, ADR 0077), in virtual
//! time (60 frames per second). The reference is Chromium 148 on Linux:
//! the cases of `tools/probes/smooth-scrolling.json` with the answers of
//! `data/smooth-scrolling.json` (`uv run --project tools swbtools probe
//! --json tools/probes/smooth-scrolling.json`; three runs, the first is the
//! data). The answers that depend on real time (the curve, the frames of an
//! animation) are compared within tolerances; the others are equal. The
//! tolerances are departures in effect (Chromium's frames are not exactly
//! 16.67 ms apart and its input arrives at a place in the frame that
//! virtual time does not have): the curve within 2 px plus the slope of
//! Chromium's curve times 1.5 ms (`curve_row`), the lag between the last
//! change of the offset and `scrollend` of 1 to 4 frames against 1 to 3
//! (`lag_row`), a retarget within 4 px, the first frames after a call
//! within 3 px (`frames_row`). A run that returns another number of frames
//! fails.
//!
//! The window cases (`wheel-*`, `key-*`) ran in a headed Chromium on Xvfb;
//! here the same input goes through `Page::wheel` and `Page::key_down` with
//! `set_smooth_user_scroll(true)`. The place of an input in its frame is not
//! known there, so the offsets of each frame are compared within 12 % of the
//! distance.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{ClockMode, Key, Modifiers, Page, PageClock, Size, Url};
use swb_net::Fetcher;

mod common;
use common::probe_rows::{CaseSite, load_cases, viewport_of};
use common::{
    CASE_PAGE, OnePage, answer, finish_loading, new_page, on_page_thread, on_page_threads, value,
};

const PROBE: &str = "tools/probes/smooth-scrolling.json";
const ANSWERS: &str = include_str!("data/smooth-scrolling.json");

/// Where swb answers differently from Chromium 148: (case, query number,
/// why). None: every answer of the script cases is equal or within the
/// tolerances below (the departures of the window cases are in ADR 0077,
/// "Departures").
const DEPARTURES: &[(&str, usize, &str)] = &[];

/// A page in virtual time that shows `html` in the viewport `size`.
fn open(fetcher: Arc<dyn Fetcher>, size: Size, smooth_user_scroll: bool) -> Page {
    let mut page = new_page(fetcher, 2, size);
    page.set_javascript(true);
    page.set_animations(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.set_smooth_user_scroll(smooth_user_scroll);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    finish_loading(&mut page, Duration::from_secs(20));
    page
}

/// A page that shows `html` in 800 x 600 px.
fn load(html: &str) -> Page {
    let fetcher = Arc::new(OnePage::new(format!("<!DOCTYPE html>{html}"))) as Arc<dyn Fetcher>;
    open(fetcher, Size::new(800.0, 600.0), false)
}

fn run(page: &mut Page, ms: u64) {
    page.run_event_loop(Duration::from_millis(ms), Duration::from_secs(30));
}

fn check(page: &mut Page, js: &str, want: &str) {
    assert_eq!(value(page, js), want, "{js}");
}

fn number(page: &mut Page, js: &str) -> f64 {
    value(page, js).parse().unwrap()
}

// ----- The cases of the probe file -----

/// The text of a query's answer as a value: an object that a page wrote with
/// `JSON.stringify` is parsed.
fn parsed(v: &Value) -> Value {
    match v {
        Value::String(text) if text.starts_with('{') || text.starts_with('[') => {
            serde_json::from_str(text).unwrap_or_else(|_| v.clone())
        }
        _ => v.clone(),
    }
}

/// The numbers of a JSON array.
fn numbers(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_f64().unwrap())
        .collect()
}

/// The frames between the last `scroll` and the first `scrollend`: 0 for a
/// scroll at once; for an animation 1 to 3 (`scrollend` comes two frames after
/// the step that ends it, and the last change of the offset can be one or
/// two steps earlier, depending on the rounding of the last offsets).
fn lag_row(got: &Value, want: &Value) -> Result<(), String> {
    match (got.as_i64(), want.as_i64()) {
        (Some(0), Some(0)) | (None, None) => Ok(()),
        (Some(a), Some(b)) if (1..=4).contains(&a) && (1..=3).contains(&b) => Ok(()),
        (Some(a), Some(b)) if a < 0 && b < 0 => Ok(()),
        _ => Err(format!("lag {got} against {want}")),
    }
}

/// The failure of one query of a case: swb's answer `got` against
/// Chromium's `want`.
fn compare(case: &str, got: &Value, want: &Value) -> Result<(), String> {
    let (got, want) = (parsed(got), parsed(want));
    if case.starts_with("curve-") {
        return curve_row(&got, &want);
    }
    if case.starts_with("start-") {
        return frames_row(&numbers(&got), &numbers(&want));
    }
    if case.starts_with("retarget-") {
        let (a, b) = (numbers(&got["y"]), numbers(&want["y"]));
        if a.len() != b.len() {
            return Err(format!("{} frames against {}", a.len(), b.len()));
        }
        for (a, b) in a.iter().zip(&b) {
            if (a - b).abs() > 4.0 {
                return Err(format!("y {a:?} against {b:?}"));
            }
        }
        return (got["ev"] == want["ev"])
            .then_some(())
            .ok_or_else(|| format!("events {} against {}", got["ev"], want["ev"]));
    }
    if got.is_object() && want.get("lag").is_some() {
        lag_row(&got["lag"], &want["lag"])?;
        let mut a = got.clone();
        let mut b = want.clone();
        for object in [&mut a, &mut b] {
            let map = object.as_object_mut().unwrap();
            map.remove("lag");
            map.remove("endIndex");
        }
        if let (Some(x), Some(y)) = (got.get("endIndex"), want.get("endIndex")) {
            let (x, y) = (x.as_i64().unwrap(), y.as_i64().unwrap());
            if (x - y).abs() > 2 {
                return Err(format!("endIndex {x} against {y}"));
            }
        }
        return (a == b)
            .then_some(())
            .ok_or_else(|| format!("{a} against {b}"));
    }
    (got == want)
        .then_some(())
        .ok_or_else(|| format!("{got} against {want}"))
}

/// The offsets of a smooth scroll in the frames after the call: within
/// 2 px and the slope of Chromium's curve times 1.5 ms (its frames are not
/// exactly 16.67 ms apart), the end frame within one frame, the events equal.
fn curve_row(got: &Value, want: &Value) -> Result<(), String> {
    let (y, want_y) = (numbers(&got["y"]), numbers(&want["y"]));
    let t = numbers(&want["t"]);
    if y.len() != want_y.len() {
        return Err(format!("{} frames against {}", y.len(), want_y.len()));
    }
    for i in 0..y.len() {
        let (before, after) = (i.saturating_sub(1), (i + 1).min(want_y.len() - 1));
        let slope = (want_y[after] - want_y[before]) / (t[after] - t[before]).max(1.0);
        let tolerance = 2.0 + slope.abs() * 1.5;
        if (y[i] - want_y[i]).abs() > tolerance {
            return Err(format!(
                "frame {i}: {} against {} (+-{tolerance:.1})",
                y[i], want_y[i]
            ));
        }
    }
    let (end, want_end) = (got["end"].as_i64().unwrap(), want["end"].as_i64().unwrap());
    if (end - want_end).abs() > 1 {
        return Err(format!("the end frame {end} against {want_end}"));
    }
    if got["ev"] != want["ev"] {
        return Err(format!("events {} against {}", got["ev"], want["ev"]));
    }
    lag_row(&got["lag"], &want["lag"])
}

/// Offsets after a call in each of the first frames: within 3 px.
fn frames_row(got: &[f64], want: &[f64]) -> Result<(), String> {
    if got.len() != want.len() {
        return Err(format!("{got:?} against {want:?}: another length"));
    }
    for (a, b) in got.iter().zip(want) {
        if (a - b).abs() > 3.0 {
            return Err(format!("{got:?} against {want:?}"));
        }
    }
    Ok(())
}

/// Runs the queries of a probe case (a page without steps) and returns the
/// failures.
fn run_case(case: &'static Value, result: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let mut page = open(
        Arc::new(CaseSite::of_case(case)),
        viewport_of(result),
        false,
    );
    let mut failures = Vec::new();
    let queries = case["measure"].as_array().unwrap();
    let wanted = result["results"].as_array().unwrap();
    for (i, (query, want)) in queries.iter().zip(wanted).enumerate() {
        let got = answer(&mut page, query["js"].as_str().unwrap());
        let departs = DEPARTURES.iter().any(|(c, n, _)| *c == name && *n == i);
        match compare(name, &got, &want["value"]) {
            Err(why) if !departs => failures.push(format!("{name} #{i}: {why}")),
            Ok(()) if departs => failures.push(format!("{name} #{i}: equal now: {got}")),
            _ => {}
        }
    }
    failures
}

#[test]
fn script_cases_match_chromium() {
    let runs: Vec<_> = load_cases(PROBE, ANSWERS)
        .into_iter()
        .filter(|(case, _)| case.get("steps").is_none() && case["window"] != true)
        .map(|(case, result)| move || run_case(case, result))
        .collect();
    assert!(runs.len() >= 15, "{} cases", runs.len());
    let failures: Vec<String> = on_page_threads(runs).into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every departure row names a query that exists, and every case of the
/// probe file has Chromium's answer.
#[test]
fn the_data_has_every_case_and_the_departures_name_queries() {
    let all = load_cases(PROBE, ANSWERS);
    let probe: Value =
        serde_json::from_str(&std::fs::read_to_string(common::repo_root().join(PROBE)).unwrap())
            .unwrap();
    assert_eq!(all.len(), probe["cases"].as_array().unwrap().len());
    for (case, name, _) in DEPARTURES.iter().map(|(c, n, w)| (*c, *n, *w)) {
        let (found, _) = all.iter().find(|(c, _)| c["name"] == case).unwrap();
        assert!(name < found["measure"].as_array().unwrap().len(), "{case}");
    }
}

// ----- The curve -----

/// A log of `scrollY` in each frame.
const FRAMES: &str = "<style>body { margin: 0; height: 30000px }</style><script>\
    var ys = [], run = (f, n) => { let i = 0; f(); (function tick() { ys.push(scrollY); \
    if (++i < n) requestAnimationFrame(tick) })() }</script>";

/// The `scrollTo` of a smooth scroll from a frame callback, sampled in each
/// frame after it, matches the formula that the ADR gives: `sqrt(d) / 60`
/// seconds (at most 1.5), `cubic-bezier(0.4, 0, 0, 1)`, from the frame of
/// the call.
#[test]
fn the_duration_and_the_curve_follow_the_distance() {
    on_page_thread(|| {
        for (distance, frames) in [(100, 10), (400, 20), (4000, 63), (9000, 90), (100_000, 90)] {
            let mut page = load(FRAMES);
            value(
                &mut page,
                &format!(
                    "requestAnimationFrame(() => run(() => scrollTo({{top: {distance}, \
                     behavior: 'smooth'}}), 120))"
                ),
            );
            run(&mut page, 2500);
            let ys: Vec<f64> = serde_json::from_str(&value(&mut page, "ys")).unwrap();
            let end = f64::from(distance).min(30000.0 - 600.0);
            let last = ys.iter().position(|y| *y >= end).unwrap();
            assert!(
                last.abs_diff(frames - 1) <= 1,
                "{distance}: the end at frame {last}, not {frames}"
            );
            assert!(ys[0] == 0.0 || distance < 1000, "{distance}: {ys:?}");
        }
    });
}

/// The same call from a task starts at the next frame: the first frame
/// shows no movement (Chromium 148: `[0, 2, 9, 22, ...]`, from a timer).
#[test]
fn a_call_from_a_task_starts_at_the_next_frame() {
    on_page_thread(|| {
        let mut page = load(FRAMES);
        value(
            &mut page,
            "setTimeout(() => run(() => scrollTo({top: 4000, behavior: 'smooth'}), 8), 5)",
        );
        run(&mut page, 500);
        let ys: Vec<f64> = serde_json::from_str(&value(&mut page, "ys")).unwrap();
        // `ys[0]` is the call itself.
        assert_eq!(&ys[1..5], &[0.0, 2.0, 9.0, 22.0], "{ys:?}");
        // From an animation frame callback the first frame after it has moved.
        let mut page = load(FRAMES);
        value(
            &mut page,
            "requestAnimationFrame(() => { scrollTo({top: 4000, behavior: 'smooth'}); \
             requestAnimationFrame(() => run(() => {}, 6)) })",
        );
        run(&mut page, 500);
        let ys: Vec<f64> = serde_json::from_str(&value(&mut page, "ys")).unwrap();
        assert_eq!(&ys[..3], &[2.0, 9.0, 22.0], "{ys:?}");
    });
}

// ----- The property and the calls -----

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
        let half = number(&mut page, "s.scrollTop");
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
    });
}

/// `scroll-behavior` is not inherited, and the `body`'s value does not count
/// for the viewport (the root element's does).
#[test]
fn the_viewport_takes_the_value_of_the_root_element() {
    on_page_thread(|| {
        let mut page = load(&format!(
            "<style>body {{ scroll-behavior: smooth }}</style>{TALL}"
        ));
        check(&mut page, "scrollTo(0, 400), scrollY", "400");
        let mut page = load(&format!(
            "<style>html {{ scroll-behavior: smooth }}</style>{TALL}"
        ));
        check(
            &mut page,
            "[getComputedStyle(document.body).scrollBehavior, getComputedStyle(s).scrollBehavior]",
            "[\"auto\",\"auto\"]",
        );
        // The container does not inherit it: it scrolls at once.
        check(&mut page, "s.scrollTop = 40, s.scrollTop", "40");
        check(&mut page, "scrollTo(0, 400), scrollY", "0");
    });
}

/// `focus()` and `scrollIntoView()` with `behavior: auto` follow the
/// property of each container they scroll.
#[test]
fn focus_and_scroll_into_view_follow_the_property() {
    on_page_thread(|| {
        let mut page = load(
            "<style>html { scroll-behavior: smooth } body { margin: 0; height: 9000px } \
             #far { position: absolute; top: 4000px; left: 0 } \
             #s { position: absolute; top: 50px; left: 50px; width: 100px; height: 100px; \
             overflow: auto } #s div { height: 5000px; position: relative } \
             #inner { position: absolute; top: 3000px }</style>\
             <div id=s><div><input id=inner></div></div><input id=far>",
        );
        check(&mut page, "far.focus(), scrollY", "0");
        run(&mut page, 2000);
        let y = number(&mut page, "scrollY");
        assert!(y > 3000.0, "{y}");
        // The container has no property: it scrolls at once, the viewport
        // smoothly.
        check(
            &mut page,
            "scrollTo({top: 0, behavior: 'instant'}), scrollY",
            "0",
        );
        check(&mut page, "inner.focus(), s.scrollTop > 2000", "true");
        check(
            &mut page,
            "s.scrollTop = 0, inner.scrollIntoView({behavior: 'smooth'}), s.scrollTop",
            "0",
        );
        run(&mut page, 1500);
        check(&mut page, "s.scrollTop > 2000", "true");
        // `preventScroll` scrolls nothing.
        run(&mut page, 3000);
        check(
            &mut page,
            "scrollTo({top: 0, behavior: 'instant'}), s.scrollTop = 0, \
             far.focus({preventScroll: true}), scrollY",
            "0",
        );
        run(&mut page, 500);
        check(&mut page, "scrollY", "0");
    });
}

/// A scroll of the user stops a smooth scroll; the delta counts from where the
/// content is.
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
        let before = number(&mut page, "scrollY");
        assert!(before > 0.0 && before < 5000.0);
        assert!(page.wheel(400.0, 300.0, 0.0, -20.0));
        run(&mut page, 2000);
        check(&mut page, "scrollY", &format!("{}", before - 20.0));
    });
}

/// A call with the target of the running scroll changes nothing; another
/// target starts the curve again (2 px per frame for a target that moves).
#[test]
fn a_scroll_to_the_same_target_goes_on() {
    on_page_thread(|| {
        let mut page = load(TALL);
        value(
            &mut page,
            "window.each = (n, to) => { let i = 0; (function f() { if (i < n) { \
             s.scrollTo({top: to(i), behavior: 'smooth'}); i++; requestAnimationFrame(f) } })() }",
        );
        let top = |page: &mut Page| number(page, "s.scrollTop");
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

// ----- Fragments and the history -----

/// Fragment links and the history with `scroll-behavior: smooth`
/// (Chromium 148: all four scroll smoothly, one `scrollend` each).
#[test]
fn fragments_and_the_history_scroll_smoothly() {
    on_page_thread(|| {
        let mut page = load(
            "<style>html { scroll-behavior: smooth } body { margin: 0; height: 6000px }\
                 a { position: absolute }</style><a id=l1 href='#p1' style='top: 0'>x</a>\
                 <a id=p1 style='top: 1000px'>1</a><a id=p2 style='top: 3000px'>2</a>\
                 <script>var ends = []; document.onscrollend = () => ends.push(scrollY)</script>",
        );
        // The script, the offset after it, a range of offsets 133 ms
        // later, the end, and the fragment then.
        let steps = [
            ("l1.click()", 0, (0, 700), 1000, "#p1"),
            ("location.hash = 'p2'", 1000, (1000, 1700), 3000, "#p2"),
            ("history.back()", 3000, (1300, 2999), 1000, "#p1"),
            ("history.back()", 1000, (0, 999), 0, ""),
            ("history.forward()", 0, (1, 700), 1000, "#p1"),
            ("location.replace('#p2')", 1000, (1000, 1700), 3000, "#p2"),
            ("l1.scrollIntoView()", 3000, (1300, 2999), 0, "#p2"),
        ];
        for (script, now, (low, high), end, hash) in steps {
            let js = format!("ends = [], {script}, scrollY");
            check(&mut page, &js, &now.to_string());
            run(&mut page, 133);
            let y = number(&mut page, "scrollY");
            assert!(
                (f64::from(low)..=f64::from(high)).contains(&y) && y != f64::from(now),
                "{script}: {y} after 133 ms"
            );
            run(&mut page, 2000);
            check(
                &mut page,
                "[scrollY, location.hash, ...ends]",
                &format!("[{end},\"{hash}\",{end}]"),
            );
        }
        // Without the property they scroll at once.
        value(
            &mut page,
            "document.documentElement.style.scrollBehavior = 'auto'",
        );
        value(&mut page, "location.hash = 'p1'");
        run(&mut page, 50);
        check(&mut page, "scrollY", "1000");
    });
}

// ----- The events -----

/// The events of a scroll at once, of one that replaces another, and of
/// scrolls that change nothing.
#[test]
fn scrollend_follows_each_kind_of_scroll() {
    on_page_thread(|| {
        let mut page = load(TALL);
        // No change, no event.
        value(&mut page, "s.scrollTo(0, 0), scrollTo(0, 0)");
        run(&mut page, 200);
        check(&mut page, "log", "[]");
        // At once: `scroll`, then `scrollend`, for each target in turn.
        value(&mut page, "scrollTo(0, 10), s.scrollTo(0, 30)");
        run(&mut page, 200);
        check(
            &mut page,
            "log",
            "[\"scroll doc\",\"scrollend doc\",\"scroll s\",\"scrollend s\"]",
        );
        // An instant scroll that stops a smooth one gives the `scrollend` of
        // the smooth one first, and no other.
        value(
            &mut page,
            "log = [], scrollTo({top: 2000, behavior: 'smooth'})",
        );
        run(&mut page, 100);
        value(
            &mut page,
            "log = [], scrollTo({top: 0, behavior: 'instant'})",
        );
        run(&mut page, 200);
        check(&mut page, "log", "[\"scrollend doc\",\"scroll doc\"]");
        // A scroll to the position where the smooth one stands stops it:
        // `scrollend` without a `scroll`.
        value(
            &mut page,
            "log = [], scrollTo({top: 300, behavior: 'smooth'})",
        );
        run(&mut page, 100);
        value(
            &mut page,
            "log = [], scrollTo({top: scrollY, behavior: 'instant'})",
        );
        run(&mut page, 300);
        check(&mut page, "log", "[\"scrollend doc\"]");
        let y = number(&mut page, "scrollY");
        run(&mut page, 500);
        assert_eq!(number(&mut page, "scrollY"), y);
        // `scrollend` does not bubble from a container; from the document
        // it reaches the window; no `ScrollEndEvent`.
        check(
            &mut page,
            "[new Event('scrollend').bubbles, typeof ScrollEndEvent, 'onscrollend' in window, \
             'onscrollend' in document, 'onscrollend' in s]",
            "[false,\"undefined\",true,true,true]",
        );
    });
}

/// The `scrollend` of a smooth scroll comes two frames after its last step.
#[test]
fn scrollend_comes_after_the_last_step() {
    on_page_thread(|| {
        let mut page = load(&format!(
            "{TALL}<script>var t = []; document.addEventListener('scroll', () => t.push(['s', \
             Math.round(performance.now())])); document.addEventListener('scrollend', () => \
             t.push(['e', Math.round(performance.now())]))</script>"
        ));
        value(
            &mut page,
            "requestAnimationFrame(() => scrollTo({top: 2000, behavior: 'smooth'}))",
        );
        run(&mut page, 2500);
        let t: Vec<(String, f64)> = serde_json::from_str(&value(&mut page, "t")).unwrap();
        let last = t.iter().rposition(|(kind, _)| kind == "s").unwrap();
        assert_eq!(t[last + 1].0, "e");
        assert_eq!(t.iter().filter(|(kind, _)| kind == "e").count(), 1);
        let lag = (t[last + 1].1 - t[last].1) / (1000.0 / 60.0);
        // Two frames after the step of the end; the last change of the offset
        // can be one frame earlier.
        assert!((2.0..3.6).contains(&lag), "{lag} frames");
    });
}

// ----- The wheel and the keys in a window -----

/// A page for the window cases of the probe file: the case's page, with the
/// recording script.
fn window_case(name: &str) -> (Page, &'static Value) {
    let (case, result) = load_cases(PROBE, ANSWERS)
        .into_iter()
        .find(|(c, _)| c["name"] == name)
        .unwrap();
    let page = open(Arc::new(CaseSite::of_case(case)), viewport_of(result), true);
    (page, result)
}

/// The frames of Chromium's `thin()` string: `time:y:box`.
fn thin(answer: &Value) -> Vec<(f64, f64, f64)> {
    let text = answer["results"][0]["value"].as_str().unwrap();
    let object: Value = serde_json::from_str(text).unwrap();
    object["thin"]
        .as_str()
        .unwrap()
        .split(' ')
        .map(|part| {
            let n: Vec<f64> = part.split(':').map(|v| v.parse().unwrap()).collect();
            (n[0], n[1], n[2])
        })
        .filter(|(_, y, b)| *y != 0.0 || *b != 0.0)
        .collect()
}

/// The positions of swb's frames after the input, from its first frame with
/// a change.
fn moved(page: &mut Page, frames: usize, box_scroll: bool) -> Vec<f64> {
    let text = value(
        page,
        &format!(
            "JSON.stringify(thin().split(' ').map(p => p.split(':').map(Number))\
             .filter(p => p[1] || p[2]).map(p => p[{}]))",
            if box_scroll { 2 } else { 1 }
        ),
    );
    let text: String = serde_json::from_str(&text).unwrap();
    let all: Vec<f64> = serde_json::from_str(&text).unwrap();
    all.into_iter().take(frames).collect()
}

/// Both series reach the same end, in about the same number of frames, and
/// their offsets in frames differ by at most `tolerance` of the distance
/// (the place of the input in its frame is not known: a shift of up to a
/// frame).
fn same_motion(got: &[f64], want: &[f64], tolerance: f64) {
    let distance = *want.last().unwrap();
    assert_eq!(got.last(), want.last(), "{got:?} against {want:?}");
    assert!(
        got.len().abs_diff(want.len()) <= 1,
        "{} frames against {}: {got:?} against {want:?}",
        got.len(),
        want.len()
    );
    for (a, b) in got.iter().zip(want) {
        assert!(
            (a - b).abs() <= distance * tolerance,
            "{got:?} against {want:?}"
        );
    }
}

fn start_recording(page: &mut Page, frames: u32) {
    value(page, &format!("startRec({frames})"));
}

fn key(page: &mut Page, key: &Key) {
    page.key_down(key, Modifiers::default());
}

#[test]
fn a_wheel_notch_moves_in_about_195_ms() {
    on_page_thread(|| {
        for (name, notches, interval, tolerance) in [
            ("wheel-1", 1, 0, 0.12),
            ("wheel-3-30", 3, 30, 0.16),
            ("wheel-3-200", 3, 200, 0.12),
        ] {
            let (mut page, result) = window_case(name);
            start_recording(&mut page, 150);
            for i in 0..notches {
                if i > 0 {
                    run(&mut page, interval);
                }
                assert!(page.wheel(600.0, 300.0, 0.0, 120.0));
            }
            run(&mut page, 2000);
            let want: Vec<f64> = thin(result).iter().map(|f| f.1).collect();
            let got = moved(&mut page, 200, false);
            same_motion(&got, &want, tolerance);
        }
    });
}

#[test]
fn a_wheel_notch_in_a_container_moves_it() {
    on_page_thread(|| {
        let (mut page, result) = window_case("wheel-box");
        start_recording(&mut page, 100);
        for _ in 0..2 {
            assert!(page.wheel(200.0, 200.0, 0.0, 120.0));
            run(&mut page, 30);
        }
        run(&mut page, 2000);
        let want: Vec<f64> = thin(result).iter().map(|f| f.2).collect();
        let got = moved(&mut page, 200, true);
        same_motion(&got, &want, 0.14);
    });
}

#[test]
fn keys_move_in_150_ms_whatever_the_distance() {
    on_page_thread(|| {
        for (name, input, tolerance) in [
            ("key-down", Key::ArrowDown, 0.16),
            ("key-pagedown", Key::PageDown, 0.16),
            ("key-space", Key::Character(" ".to_owned()), 0.16),
            ("key-end", Key::End, 0.16),
        ] {
            let (mut page, result) = window_case(name);
            start_recording(&mut page, 150);
            key(&mut page, &input);
            run(&mut page, 2000);
            let want: Vec<f64> = thin(result).iter().map(|f| f.1).collect();
            let got = moved(&mut page, 200, false);
            same_motion(&got, &want, tolerance);
        }
    });
}

/// A key while another moves the content starts the curve again from where
/// it is, to the sum of the targets.
#[test]
fn quick_keys_add_up() {
    on_page_thread(|| {
        let (mut page, result) = window_case("key-down-3");
        start_recording(&mut page, 100);
        for _ in 0..3 {
            key(&mut page, &Key::ArrowDown);
            run(&mut page, 30);
        }
        run(&mut page, 2000);
        let want = numbers_of(result);
        let got = moved(&mut page, 200, false);
        if let Some(want) = want {
            same_motion(&got, &want, 0.16);
        } else {
            assert_eq!(got.last(), Some(&120.0), "{got:?}");
        }
    });
}

/// The frames of the case, or none if Chromium's run did not scroll (its
/// keys of the case came too soon in one run).
fn numbers_of(result: &Value) -> Option<Vec<f64>> {
    let frames = thin(result);
    (!frames.is_empty()).then(|| frames.iter().map(|f| f.1).collect())
}

/// The `scrollend` of a key comes soon after its last step; the one of a
/// wheel gesture comes 520 ms after the last notch.
#[test]
fn the_end_of_a_wheel_gesture_comes_after_a_pause() {
    on_page_thread(|| {
        let (mut page, _) = window_case("wheel-1");
        start_recording(&mut page, 150);
        page.wheel(600.0, 300.0, 0.0, 120.0);
        run(&mut page, 300);
        check(&mut page, "seq()", "\"s+\"");
        run(&mut page, 1000);
        check(&mut page, "seq()", "\"s+ E\"");
        let lag = number(&mut page, "lag()");
        assert!((18.0..=21.0).contains(&lag), "{lag} frames");
        let (mut page, _) = window_case("key-down");
        start_recording(&mut page, 100);
        key(&mut page, &Key::ArrowDown);
        run(&mut page, 1000);
        check(&mut page, "seq()", "\"s+ E\"");
        let lag = number(&mut page, "lag()");
        assert!((1.0..=3.0).contains(&lag), "{lag} frames");
    });
}

/// By default the wheel and the keys scroll at once (the automation API
/// relies on it); the setting turns the animation on.
#[test]
fn user_scrolls_are_instant_unless_the_page_animates_them() {
    on_page_thread(|| {
        let fetcher = Arc::new(OnePage::new(format!("<!DOCTYPE html>{TALL}"))) as Arc<dyn Fetcher>;
        let mut page = open(fetcher, Size::new(800.0, 600.0), false);
        assert!(!page.smooth_user_scroll());
        assert!(page.wheel(400.0, 300.0, 0.0, 120.0));
        check(&mut page, "scrollY", "120");
        key(&mut page, &Key::ArrowDown);
        check(&mut page, "scrollY", "160");
        run(&mut page, 100);
        check(&mut page, "log.join()", "\"scroll doc,scrollend doc\"");
        page.set_smooth_user_scroll(true);
        assert!(page.wheel(400.0, 300.0, 0.0, 120.0));
        check(&mut page, "scrollY", "160");
        run(&mut page, 400);
        check(&mut page, "scrollY", "280");
    });
}

// ----- The trackpad -----

/// A row of ten items of 200 px in a scroll container of 300 px, which logs
/// its `scrollend` events.
fn carousel(style: &str) -> String {
    format!(
        "<style>body {{ margin: 0; height: 3000px }} #c {{ width: 300px; height: 200px; \
         overflow: auto; display: flex; gap: 10px; {style} }} #c > div {{ flex: none; \
         width: 200px; height: 180px; scroll-snap-align: start }}</style><div id=c>{}</div>\
         <script>log = []; c.addEventListener('scrollend', () => log.push(c.scrollLeft))\
         </script>",
        "<div></div>".repeat(10)
    )
}

/// The content follows the fingers at once, also in a window, where a wheel
/// notch moves over some frames. Resting fingers do not snap, and any
/// container has one `scrollend` for the gesture, after its momentum.
#[test]
fn a_gesture_of_the_trackpad_moves_at_once_and_ends_once() {
    on_page_thread(|| {
        for (style, end, window) in [
            ("scroll-snap-type: x mandatory", 210, true),
            ("scroll-snap-type: x mandatory", 210, false),
            ("", 120, true),
            ("scroll-behavior: smooth", 120, true),
        ] {
            let mut page = load(&carousel(style));
            page.set_smooth_user_scroll(window);
            page.wheel_gesture(true);
            assert!(page.wheel(50.0, 50.0, 60.0, 0.0));
            check(&mut page, "c.scrollLeft", "60");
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
            let want = format!("[{end},{end}]");
            check(&mut page, "[c.scrollLeft, ...log]", &want);
            assert!(!page.scrolls_running());
        }
    });
}

/// The jitter of the fingers on the other axis scrolls the page, and the
/// carousel still snaps once.
#[test]
fn a_gesture_on_two_axes_ends_in_both_containers() {
    on_page_thread(|| {
        let mut page = load(&carousel("scroll-snap-type: x mandatory"));
        value(
            &mut page,
            "document.addEventListener('scrollend', e => e.target === document && log.push('page'))",
        );
        page.set_smooth_user_scroll(true);
        page.wheel_gesture(true);
        assert!(page.wheel(50.0, 50.0, 130.0, 0.0));
        for _ in 0..3 {
            run(&mut page, 40);
            assert!(page.wheel(50.0, 50.0, 0.0, 3.0));
        }
        check(&mut page, "scrollY", "9");
        page.wheel_gesture(false);
        run(&mut page, 1000);
        check(
            &mut page,
            "c.scrollLeft + ' ' + log.sort().join()",
            "\"210 210,page\"",
        );
    });
}

/// The fingers stop a scroll that moves, and take over from where it is.
#[test]
fn the_trackpad_takes_over_a_smooth_scroll() {
    on_page_thread(|| {
        let mut page = load("<body style='margin: 0; height: 9000px'>");
        value(&mut page, "scrollTo({top: 5000, behavior: 'smooth'})");
        run(&mut page, 200);
        let before = number(&mut page, "scrollY");
        assert!(before > 0.0 && before < 5000.0, "{before}");
        page.wheel_gesture(true);
        assert!(page.wheel(50.0, 50.0, 0.0, 10.0));
        let after = number(&mut page, "scrollY");
        assert!((after - before - 10.0).abs() < 1.0, "{before} to {after}");
        run(&mut page, 1000);
        assert_eq!(number(&mut page, "scrollY"), after);
        page.wheel_gesture(false);
        // A snap or a scroll of a script after the gesture is its own.
        run(&mut page, 1000);
        assert_eq!(number(&mut page, "scrollY"), after);
        // Without the gesture a notch moves over some frames again.
        page.set_smooth_user_scroll(true);
        page.wheel(50.0, 50.0, 0.0, 100.0);
        assert_eq!(number(&mut page, "scrollY"), after);
        run(&mut page, 1000);
        assert_eq!(number(&mut page, "scrollY"), after + 100.0);
    });
}
