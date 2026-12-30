//! Scroll snapping (M28 step 9, ADR 0077 section 13): the grammar of
//! `scroll-snap-type`, `scroll-snap-align` and `scroll-snap-stop`, the snap
//! position of `scrollTo`, `scrollBy`, `scrollIntoView`, `focus()` and a
//! fragment link, a new layout (the first one, a resize, a DOM change), the
//! viewport, nested containers, and the wheel and the keys in a window, in
//! virtual time. The reference is Chromium 148 on Linux: the cases of
//! `tools/probes/scroll-snap.json` with the answers of `data/scroll-snap.json`
//! (`uv run --project tools swbtools probe --json tools/probes/scroll-snap.json`;
//! three runs; the first is the data, the others equal it but for the frames).
//!
//! The window cases (`wheel-*`, `key-*`) ran in a headed Chromium on Xvfb
//! (X wheel notches of 120 px, `xkey`); here the same input goes through
//! `Page::wheel` and `Page::key_down` with `set_smooth_user_scroll(true)`. The
//! `head-*` cases ran in the headless shell with Playwright's wheel (a pixel
//! delta) and keys; here the setting is off (the default: the content moves
//! at once, and the snap position follows at once). A window case gives the
//! offsets at the end, the events of the container and the frames in which
//! the offset changed; the offsets and the events are compared, the frames by
//! their number and shape (the place of an input in its frame is not known).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{ClockMode, Key, Modifiers, Page, PageClock, Point, Size, Url};
use swb_net::Fetcher;

mod common;
use common::probe_rows::{CaseSite, load_cases, viewport_of};
use common::{CASE_PAGE, answer, finish_loading, new_page, on_page_threads, value};

const PROBE: &str = "tools/probes/scroll-snap.json";
const ANSWERS: &str = include_str!("data/scroll-snap.json");

/// Where swb answers differently from Chromium 148: (case and query or
/// field, Chromium's answer, swb's answer, why). The test pins both
/// answers: a row whose answers change fails.
const DEPARTURES: &[(&str, &str, &str, &str)] = &[
    (
        "x-rtl #0",
        r"[0,0,0,-210,-210,-420,-1680,-1790,0]",
        r"[0,0,0,0,0,0,0,0,0]",
        "swb has no negative scroll offsets (`direction: rtl`), so the container does not scroll to the left; backlog",
    ),
    (
        "x-rtl #1",
        r"[[0,-210],[0,-630],[-210,0],[-420,-210]]",
        r"[[0,0],[0,0],[0,210],[0,210]]",
        "swb has no negative scroll offsets (`direction: rtl`), so the container does not scroll to the left; backlog",
    ),
    (
        "both-grid #0",
        r"[[0,0],[0,0],[210,0],[210,210],[420,740],[740,740],[0,740],[740,0],[740,740]]",
        r"[[0,0],[0,210],[210,0],[210,210],[420,740],[740,740],[0,740],[740,0],[740,740]]",
        "a target between two rows and two columns of a grid: Chromium takes another area; backlog",
    ),
    (
        "both-grid #1",
        r"[[[0,0],[210,0]],[[0,0],[0,210]],[[210,210],[420,210]],[[420,420],[210,210]],[[210,210],[0,210]],[[210,210],[210,0]]]",
        r"[[[0,0],[210,0]],[[0,0],[0,210]],[[210,210],[420,420]],[[420,420],[210,210]],[[210,210],[0,210]],[[210,210],[210,0]]]",
        "a target between two rows and two columns of a grid: Chromium takes another area; backlog",
    ),
    (
        "viewport-x-both #0",
        r"[[0,0],[0,0],[710,0]]",
        r"[[0,0],[710,0],[710,0]]",
        "a target between two columns of a viewport that snaps on both axes: Chromium takes the first column; backlog",
    ),
    (
        "wheel-4-300 end",
        r"[0,400,0,0]",
        r"[0,1600,0,0]",
        "Chromium ignores the notches that come 300 ms after the one that snapped; swb moves again",
    ),
    (
        "wheel-large-3 end",
        r"[0,480,0,0]",
        r"[0,400,0,0]",
        "Chromium goes one notch (120 px) further than the snap position of an area larger than the port; swb stops at the position",
    ),
    (
        "wheel-large-areas-1 end",
        r"[0,240,0,0]",
        r"[0,120,0,0]",
        "Chromium goes one notch (120 px) further than the snap position of an area larger than the port; swb stops at the position",
    ),
    (
        "wheel-large-areas-1 lag",
        r"animation",
        r"pause",
        "follows from the offset: Chromium goes on after the animation to a position 120 px further, swb stays at the position, so no move follows and the gesture ends 520 ms after the notch",
    ),
    (
        "wheel-large-areas-3 end",
        r"[0,480,0,0]",
        r"[0,360,0,0]",
        "Chromium goes one notch (120 px) further than the snap position of an area larger than the port; swb stops at the position",
    ),
    (
        "wheel-large-areas-3 lag",
        r"animation",
        r"pause",
        "follows from the offset: Chromium goes on after the animation to a position 120 px further, swb stays at the position, so no move follows and the gesture ends 520 ms after the notch",
    ),
    (
        "key-down-3-quick ev",
        r#""s E s E s+ E""#,
        r#""s+ E""#,
        "a key while a key moves restarts the animation in Chromium, with a `scrollend` for the one that it replaced; swb goes on with one",
    ),
    (
        "key-down-3-quick ends",
        r"3",
        r"1",
        "a key while a key moves restarts the animation in Chromium, with a `scrollend` for the one that it replaced; swb goes on with one",
    ),
    (
        "key-down-3-quick lag",
        r"several",
        r"animation",
        "a key while a key moves restarts the animation in Chromium, with a `scrollend` for the one that it replaced; swb goes on with one",
    ),
    (
        "key-right-3-quick ev",
        r#""s E s E s+ E""#,
        r#""s+ E""#,
        "a key while a key moves restarts the animation in Chromium, with a `scrollend` for the one that it replaced; swb goes on with one",
    ),
    (
        "key-right-3-quick ends",
        r"3",
        r"1",
        "a key while a key moves restarts the animation in Chromium, with a `scrollend` for the one that it replaced; swb goes on with one",
    ),
    (
        "key-right-3-quick lag",
        r"several",
        r"animation",
        "a key while a key moves restarts the animation in Chromium, with a `scrollend` for the one that it replaced; swb goes on with one",
    ),
    (
        "head-key-down-3 end",
        r"[0,210,0,0]",
        r"[0,630,0,0]",
        "without animation each key goes to the next position; Chromium moves by one item for the three keys that come in one frame",
    ),
];

/// A page in virtual time that shows the case page in the viewport `size`.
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

fn run(page: &mut Page, ms: u64) {
    page.run_event_loop(Duration::from_millis(ms), Duration::from_secs(30));
}

fn departure(
    key: &str,
) -> Option<&'static (&'static str, &'static str, &'static str, &'static str)> {
    DEPARTURES.iter().find(|row| row.0 == key)
}

/// The failure of one answer: swb's `got` against Chromium's `want`, with
/// the departure row of `key` if there is one.
fn check(key: &str, got: &str, want: &str) -> Option<String> {
    match departure(key) {
        Some((_, chromium, swb, _)) => {
            if want != *chromium {
                Some(format!("{key}: the data changed: {want}"))
            } else if got != *swb {
                Some(format!("{key}: swb {got}, the table says {swb}"))
            } else {
                None
            }
        }
        None if got == want => None,
        None => Some(format!("{key}: swb {got} against Chromium {want}")),
    }
}

/// The text of a value as JSON.
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

// ----- The script cases -----

/// Runs the queries of a case without steps and returns the failures. A
/// query that is an async function is awaited by the evaluation.
fn run_script_case(case: &'static Value, result: &'static Value) -> Vec<String> {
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
        let got = text(&answer(&mut page, query["js"].as_str().unwrap()));
        failures.extend(check(&format!("{name} #{i}"), &got, &text(&want["value"])));
    }
    failures
}

#[test]
fn script_cases_match_chromium() {
    let runs: Vec<_> = load_cases(PROBE, ANSWERS)
        .into_iter()
        .filter(|(case, _)| case.get("steps").is_none())
        .map(|(case, result)| move || run_script_case(case, result))
        .collect();
    assert!(runs.len() >= 60, "{} cases", runs.len());
    let failures: Vec<String> = on_page_threads(runs).into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ----- The cases with input -----

/// The key of an X key symbol or a Playwright key name.
fn key_named(name: &str) -> Key {
    match name {
        "Down" | "ArrowDown" => Key::ArrowDown,
        "Up" | "ArrowUp" => Key::ArrowUp,
        "Left" | "ArrowLeft" => Key::ArrowLeft,
        "Right" | "ArrowRight" => Key::ArrowRight,
        "Next" | "PageDown" => Key::PageDown,
        "Prior" | "PageUp" => Key::PageUp,
        "Home" => Key::Home,
        "End" => Key::End,
        "space" => Key::Character(" ".to_owned()),
        other => panic!("key {other}"),
    }
}

/// The center of the first element that `selector` names, in CSS px.
fn center(page: &mut Page, selector: &str) -> (f32, f32) {
    let rect = value(
        page,
        &format!(
            "(() => {{ const r = document.querySelector('{selector}').getBoundingClientRect(); \
             return [r.left + r.width / 2, r.top + r.height / 2]; }})()"
        ),
    );
    let v: Vec<f64> = serde_json::from_str(&rect).unwrap();
    (v[0] as f32, v[1] as f32)
}

/// Runs the steps of a case on `page` (the form that the probe tool gives
/// them in Chromium: `eval`, `click`, `hover`, `xwheel`, `wheel`, `xkey`,
/// `key`, `wait`; the input of the window goes through the page's wheel and
/// key). A wheel notch of the window is 120 px.
fn run_steps(page: &mut Page, steps: &[Value]) {
    let mut pointer = (0.0, 0.0);
    for step in steps {
        let o = step.as_object().unwrap();
        let settle = o.get("settle").and_then(Value::as_u64).unwrap_or(0);
        if let Some(js) = o.get("eval") {
            value(page, js.as_str().unwrap());
        } else if let Some(selector) = o.get("click") {
            pointer = center(page, selector.as_str().unwrap());
            page.click(pointer.0, pointer.1);
        } else if let Some(selector) = o.get("hover") {
            pointer = center(page, selector.as_str().unwrap());
            page.mouse_move(pointer.0, pointer.1);
        } else if let Some(notches) = o.get("xwheel") {
            let notches = notches.as_i64().unwrap();
            let at = o["at"].as_array().unwrap();
            pointer = (
                at[0].as_f64().unwrap() as f32,
                at[1].as_f64().unwrap() as f32,
            );
            let interval = o.get("interval_ms").and_then(Value::as_u64).unwrap_or(30);
            let shift = o.get("modifiers").is_some();
            let delta = if notches < 0 { -120.0 } else { 120.0 };
            for i in 0..notches.abs() {
                let (dx, dy) = if shift { (delta, 0.0) } else { (0.0, delta) };
                page.wheel(pointer.0, pointer.1, dx, dy);
                if i + 1 < notches.abs() {
                    run(page, interval);
                }
            }
        } else if let Some(delta) = o.get("wheel") {
            let delta = delta.as_array().unwrap();
            let (dx, dy) = (
                delta[0].as_f64().unwrap() as f32,
                delta[1].as_f64().unwrap() as f32,
            );
            page.wheel(pointer.0, pointer.1, dx, dy);
        } else if let Some(name) = o.get("xkey").or_else(|| o.get("key")) {
            page.key_down(&key_named(name.as_str().unwrap()), Modifiers::default());
        } else if let Some(ms) = o.get("wait") {
            run(page, ms.as_u64().unwrap());
        } else {
            panic!("step {step}");
        }
        if settle > 0 {
            run(page, settle);
        }
    }
}

/// A case with input, run in swb: the page of the case after its steps, and
/// the answer of its query.
fn run_input_case(case: &Value, result: &Value) -> Value {
    let smooth = case["window"] == true;
    let mut page = open(
        Arc::new(CaseSite::of_case(case)),
        viewport_of(result),
        smooth,
    );
    run_steps(&mut page, case["steps"].as_array().unwrap());
    run(&mut page, 400);
    let query = case["measure"][0]["js"].as_str().unwrap();
    serde_json::from_str(answer(&mut page, query).as_str().unwrap()).unwrap()
}

/// How a `scrollend` follows the last `scroll`: none, in the frame
/// (0), after an animation (1 to 4 frames), after a pause that ends a wheel
/// gesture, or one per input (a negative number: more than one gesture).
fn lag_class(lag: &Value) -> &'static str {
    match lag.as_i64() {
        None => "none",
        Some(n) if n < 0 => "several",
        Some(0) => "at once",
        Some(1..=4) => "animation",
        Some(_) => "pause",
    }
}

/// The failures of a case with input: the offsets at the end, the events
/// and the class of the lag equal.
fn compare_input(name: &str, got: &Value, want: &Value) -> Vec<String> {
    let mut failures = Vec::new();
    // The headless cases move the content at once in swb: only where it ends is compared.
    let fields: &[&str] = if name.starts_with("head-") {
        &["end"]
    } else {
        &["end", "ev", "ends"]
    };
    for field in fields {
        let key = format!("{name} {field}");
        failures.extend(check(
            &key,
            &got[field].to_string(),
            &want[field].to_string(),
        ));
    }
    if !name.starts_with("head-") {
        let key = format!("{name} lag");
        failures.extend(check(&key, lag_class(&got["lag"]), lag_class(&want["lag"])));
    }
    failures
}

#[test]
fn the_wheel_and_the_keys_end_where_chromium_does() {
    let runs: Vec<_> = load_cases(PROBE, ANSWERS)
        .into_iter()
        .filter(|(case, _)| case.get("steps").is_some())
        .map(|(case, result)| {
            move || {
                let name = case["name"].as_str().unwrap();
                let want: Value =
                    serde_json::from_str(result["results"][0]["value"].as_str().unwrap()).unwrap();
                compare_input(name, &run_input_case(case, result), &want)
            }
        })
        .collect();
    assert!(runs.len() >= 50, "{} cases", runs.len());
    let failures: Vec<String> = on_page_threads(runs).into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The offsets of the container (vertical) in the frames in which a position changed, from the
/// `thin` string of a case: `time:x:y:viewport x:viewport y` for each frame.
fn series(thin: &Value) -> Vec<f64> {
    thin.as_str()
        .unwrap()
        .split(' ')
        .map(|frame| {
            let n: Vec<f64> = frame.split(':').map(|v| v.parse().unwrap()).collect();
            n[2]
        })
        .collect()
}

/// A key and a wheel notch of a snap container move as Chromium's do: the same end, about the same
/// number of frames, and each frame within a share of the distance of Chromium's (the place of an
/// input in its frame is not known, so the curves are shifted by up to a frame; the notch of the
/// window has two parts, its animation and the move to the snap position).
#[test]
fn the_frames_of_a_move_to_a_snap_position_follow_chromiums() {
    // (case, share of the distance that a frame may differ, frames that the count may differ)
    let cases = [
        ("key-down", 0.12, 2),
        ("key-pagedown", 0.12, 2),
        ("key-end", 0.12, 3),
        ("key-up", 0.12, 2),
        ("wheel-1", 0.2, 3),
        ("wheel-4", 0.2, 3),
        // Two notches 30 ms apart: the fit of step 8 (170 ms for the second) is 2 frames short.
        ("wheel-up-2", 0.2, 5),
        ("wheel-210-1", 0.2, 3),
        ("wheel-css-smooth", 0.2, 3),
    ];
    let runs: Vec<_> = load_cases(PROBE, ANSWERS)
        .into_iter()
        .filter_map(|(case, result)| {
            let (_, share, count) = *cases.iter().find(|c| case["name"] == c.0)?;
            Some(move || {
                let name = case["name"].as_str().unwrap().to_owned();
                let want: Value =
                    serde_json::from_str(result["results"][0]["value"].as_str().unwrap()).unwrap();
                let got = run_input_case(case, result);
                let (got, want) = (series(&got["thin"]), series(&want["thin"]));
                // The first frame is the position before the input.
                let (got, want) = (&got[1..], &want[1..]);
                let mut failures = Vec::new();
                if got.last() != want.last() {
                    failures.push(format!("{name}: the end {got:?} against {want:?}"));
                }
                if got.len().abs_diff(want.len()) > count {
                    failures.push(format!(
                        "{name}: {} frames against {}: {got:?} against {want:?}",
                        got.len(),
                        want.len()
                    ));
                }
                let distance = want.last().copied().unwrap_or_default().abs().max(1.0);
                let start = want.first().copied().unwrap_or_default();
                for (a, b) in got.iter().zip(want) {
                    // A frame fails only when both bounds are passed: the share of the
                    // distance, and (for the shift of up to a frame in the place of the
                    // input) the first frame's offset plus 4 px.
                    if (a - b).abs() > distance * share && (a - b).abs() > start.abs() + 4.0 {
                        failures.push(format!("{name}: {got:?} against {want:?}"));
                        break;
                    }
                }
                failures
            })
        })
        .collect();
    assert_eq!(runs.len(), cases.len());
    let failures: Vec<String> = on_page_threads(runs).into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ----- The scrolls that do not come from a script call -----

/// The page of the review case: a viewport that snaps (`y mandatory`) on 10 items of 200 px
/// (port 200), or a container of 200 px that snaps on them.
fn snap_page(container: bool) -> Page {
    let (style, open_tag, close_tag) = if container {
        (
            "#c{width:200px;height:200px;overflow:auto;scroll-snap-type:y mandatory}",
            "<div id=c>",
            "</div>",
        )
    } else {
        ("html{scroll-snap-type:y mandatory}", "", "")
    };
    let items: String = (0..10)
        .map(|_| "<div style='height:200px;scroll-snap-align:start'></div>")
        .collect();
    let html = format!(
        "<!DOCTYPE html><style>body{{margin:0}}{style}</style><body>{open_tag}{items}{close_tag}"
    );
    let case = serde_json::json!({ "html": html });
    open(
        Arc::new(CaseSite::of_case(&case)),
        Size::new(200.0, 200.0),
        false,
    )
}

/// After a scroll, a new layout (here: padding on the body) keeps the
/// container where the scroll put it, not at the element of an earlier
/// scroll (the nearest position, as for `scrollTo` of a script).
#[test]
fn a_scroll_by_the_api_snaps_and_the_next_layout_keeps_it() {
    // The viewport: a script scroll to 800, then each path to 100 (nearest 0 or 200: tie to the lower).
    for path in ["scroll_to", "scroll_by", "element_scroll_to"] {
        let mut page = snap_page(false);
        value(&mut page, "scrollTo(0, 800)");
        assert_eq!(page.scroll_position().y, 800.0, "{path}");
        match path {
            "scroll_to" => page.scroll_to(Point::new(0.0, 100.0)),
            "scroll_by" => page.scroll_by(0.0, -700.0),
            _ => {
                let root = page.query_selector_all("html").unwrap()[0];
                page.scroll_element_to(root, Point::new(0.0, 100.0));
            }
        }
        assert_eq!(page.scroll_position().y, 0.0, "{path}");
        value(&mut page, "document.body.style.paddingBottom = '1px'");
        value(&mut page, "document.body.style.paddingBottom = '0'");
        assert_eq!(page.scroll_position().y, 0.0, "{path} after a layout");
    }
    // The same for a container, and a target that is not near a position.
    let mut page = snap_page(true);
    let c = page.query_selector_all("#c").unwrap()[0];
    value(&mut page, "document.getElementById('c').scrollTo(0, 800)");
    assert_eq!(
        page.scroll_element_to(c, Point::new(0.0, 330.0)).unwrap().y,
        400.0
    );
    value(&mut page, "document.body.style.paddingBottom = '1px'");
    assert_eq!(
        value(&mut page, "document.getElementById('c').scrollTop"),
        "400"
    );
}

/// The history restore and the zoom scroll the viewport through the same call: they take the
/// nearest snap position and the next layout keeps it.
#[test]
fn the_zoom_keeps_a_snapped_viewport_at_its_position() {
    let mut page = snap_page(false);
    value(&mut page, "scrollTo(0, 800)");
    page.zoom_step(swb_engine::ZoomStep::In);
    value(&mut page, "document.body.style.paddingBottom = '1px'");
    assert_eq!(page.scroll_position().y, 800.0);
    // A scroll by the API after the zoom, then a layout: the new place stays.
    page.scroll_to(Point::new(0.0, 1000.0));
    let far = page.scroll_position().y;
    assert!(far > 900.0, "{far}");
    page.scroll_to(Point::new(0.0, 0.0));
    assert_eq!(page.scroll_position().y, 0.0);
    value(&mut page, "document.body.style.paddingBottom = '0'");
    assert_eq!(page.scroll_position().y, 0.0);
}

/// Wheel notches without animation in a container that snaps: the notches of a gesture add up
/// (three notches of 120 px on items 400 px apart end at 400, as in the headless Chromium), and
/// a notch after a pause starts again from where the container is.
#[test]
fn instant_wheel_notches_add_up_in_a_gesture() {
    let html = "<!DOCTYPE html><style>body{margin:0}#c{width:200px;height:300px;overflow:auto;\
        scroll-snap-type:y mandatory}.i{height:250px;margin-bottom:150px;scroll-snap-align:start}\
        </style><div id=c>"
        .to_owned()
        + &"<div class=i></div>".repeat(10)
        + "</div>";
    let case = serde_json::json!({ "html": html });
    let mut page = open(
        Arc::new(CaseSite::of_case(&case)),
        Size::new(300.0, 400.0),
        false,
    );
    let top = || "document.getElementById('c').scrollTop";
    let notch = |page: &mut Page, dy: f32, ms: u64| {
        page.wheel(100.0, 100.0, 0.0, dy);
        run(page, ms);
        value(page, top())
    };
    // The sums 120, 240, 360, 480: the nearest positions 0, 400, 400, 400.
    let ends: Vec<String> = (0..4).map(|_| notch(&mut page, 120.0, 30)).collect();
    assert_eq!(ends, ["0", "400", "400", "400"]);
    // After a pause the gesture starts again at 400: 520 is nearest to 400.
    run(&mut page, 600);
    assert_eq!(notch(&mut page, 120.0, 30), "400");
    // One notch up from 400: 280 is nearest to 400.
    run(&mut page, 600);
    assert_eq!(notch(&mut page, -120.0, 30), "400");
}

/// Every case of the probe file has Chromium's answer, and every row of the
/// departure table names a case.
#[test]
fn the_data_has_every_case_and_the_departures_name_cases() {
    let all = load_cases(PROBE, ANSWERS);
    let probe: Value =
        serde_json::from_str(&std::fs::read_to_string(common::repo_root().join(PROBE)).unwrap())
            .unwrap();
    assert_eq!(all.len(), probe["cases"].as_array().unwrap().len());
    for (key, ..) in DEPARTURES {
        let case = key.split(' ').next().unwrap();
        assert!(all.iter().any(|(c, _)| c["name"] == case), "{key}");
    }
}
