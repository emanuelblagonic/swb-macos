//! M15 step 5 (ADR 0048 section 10): the Fullscreen API. The 17 cases of
//! `tools/probes/fullscreen-api.json` run in the engine in virtual time and
//! every row is compared with Chromium 148's answer
//! (`tests/data/fullscreen-api.json`: `swbtools probe --json`, three equal
//! runs). One `evaluate` is one user activation (`set_evaluation_activation`),
//! as in the probe tool; the `real-*` cases click and press keys through the
//! page's own input.
//!
//! A `pixels` row compares the colors at its points in a screenshot of the
//! viewport, within 2 per channel (the probe tool's tolerance). The
//! departures are in [`departures`], each with its reason.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::media_probe::{
    Cases, Departure, evaluate_strict as evaluate, run_named, run_steps_with, site_of,
    with_departures,
};
use common::media_site::MediaSite;
use common::probe_rows::{number, viewport_of};
use common::{OnePage, new_page};
use serde_json::{Value, json};
use swb_engine::{ClockMode, Page, PageClock, Url};

const PROBE: &str = "tools/probes/fullscreen-api.json";
const ANSWERS: &str = include_str!("data/fullscreen-api.json");

/// The largest difference of a channel that counts as equal.
const TOLERANCE: i32 = 2;

/// What swb answers where it departs from Chromium's row, each with its
/// reason.
fn departures() -> Vec<Departure> {
    vec![
        // Picture-in-picture is not in swb (ADR 0048 section 1: the player
        // sees it unavailable): `pictureInPictureEnabled` is undefined
        // there, `exitPictureInPicture` and `requestPictureInPicture` are
        // missing, and so is `disablePictureInPicture`.
        Departure::new(
            "api-surface",
            0,
            "/names/pip",
            json!([null, "undefined", "undefined", false, null]),
        ),
        // `screen.orientation.lock` is not in swb's `ScreenOrientation`
        // (backlog: no page of the targets calls it).
        Departure::new(
            "api-surface",
            0,
            "/names/orientation",
            json!(["object", "undefined"]),
        ),
        // Headless Chromium's `outerWidth` and `outerHeight` become the
        // default window size 800 x 600 in fullscreen (a quirk of the
        // headless shell: its window is not the viewport). swb keeps its
        // own values: the outer size is the viewport (ADR 0048 section 10).
        Departure::new(
            "viewport-in-fullscreen",
            0,
            "/outerDuring",
            json!([500, 400]),
        ),
    ]
}

/// Runs the case `name` with `departures`; the failures.
fn run_case(
    name: &str,
    case: &'static Value,
    answer: &'static Value,
    departures: &[Departure],
) -> Vec<String> {
    let size = viewport_of(answer);
    let html = case["html"].as_str().unwrap().to_owned();
    let mut page = new_page(Arc::new(OnePage::with_data_urls(html)), 2, size);
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.set_evaluation_activation(true);
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    assert!(
        page.wait_until_loaded(Duration::from_secs(30)),
        "{name}: load"
    );
    page.run_event_loop(Duration::from_millis(1), Duration::from_secs(60));
    page.note_user_activation();
    // swb has no `visualViewport` (backlog: no page of the targets reads
    // it). Chromium's rows read its size, which is the viewport's in
    // these cases (no pinch zoom), so the cases get a stand-in.
    evaluate(
        &mut page,
        "(() => { if (typeof visualViewport === 'undefined') { Object.defineProperty(window, 'visualViewport', {value: {get width() { return innerWidth; }, get height() { return innerHeight; }}}); } return true; })()",
    );
    run_steps(&mut page, case);
    let mut failures = Vec::new();
    let mut measure = case["measure"].as_array().unwrap().iter();
    for (row, result) in answer["results"].as_array().unwrap().iter().enumerate() {
        let query = measure.next().unwrap();
        match result["kind"].as_str().unwrap() {
            "js" => {
                let js = query["js"].as_str().unwrap();
                let want = with_departures(name, row, &result["value"], departures);
                let got = evaluate(&mut page, js);
                if got != want {
                    failures.push(format!("{name} #{row}:\n  swb {got}\n  Chromium {want}"));
                }
            }
            "pixels" => failures.extend(check_pixels(name, row, &mut page, result)),
            other => panic!("{name} #{row}: the row kind {other}"),
        }
    }
    failures
}

/// The input steps of a case (`click` on a selector or a point, `key`, `wait`
/// in ms, `eval`); an `eval` that fails fails the test.
fn run_steps(page: &mut Page, case: &Value) {
    run_steps_with(page, case, (0.0, 0.0), &mut |page, js| {
        evaluate(page, js);
    });
}

/// A `pixels` row: swb's colors at the points, against Chromium's.
fn check_pixels(case: &str, row: usize, page: &mut Page, result: &Value) -> Vec<String> {
    // The page settles first: the layout and the paint of the state.
    page.run_event_loop(Duration::from_millis(50), Duration::from_secs(60));
    let shot = page.screenshot(false).unwrap();
    let area = result["area"].as_array().unwrap();
    let (left, top) = (
        number(&area[0]).round() as i64,
        number(&area[1]).round() as i64,
    );
    let points = result["points"].as_array().unwrap();
    let pixels = result["pixels"].as_array().unwrap();
    let mut wrong = Vec::new();
    for (point, want) in points.iter().zip(pixels) {
        let (x, y) = (
            point[0].as_i64().unwrap() + left,
            point[1].as_i64().unwrap() + top,
        );
        // Outside the screenshot the page is white (as in the probe).
        let got = match (u32::try_from(x), u32::try_from(y)) {
            (Ok(ux), Ok(uy)) => shot.pixel(ux, uy).map_or([255; 3], |p| {
                let p = p.demultiply();
                [p.red(), p.green(), p.blue()]
            }),
            _ => [255; 3],
        };
        let want: Vec<i32> = want
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap() as i32)
            .collect();
        if got
            .iter()
            .zip(&want)
            .any(|(g, w)| (i32::from(*g) - w).abs() > TOLERANCE)
        {
            wrong.push(format!(
                "({}, {}): swb {got:?}, Chromium {want:?}",
                point[0], point[1]
            ));
        }
    }
    if wrong.is_empty() {
        return Vec::new();
    }
    vec![format!(
        "{case} #{row} {}: {} of {} points differ: {}",
        result["label"],
        wrong.len(),
        points.len(),
        wrong.join("; ")
    )]
}

/// A `pixels` row as a mask: a point is lit if its green channel is at least
/// [`LIT`] (the icon's white over the dark controls; the background stays
/// below it in both browsers).
#[cfg(feature = "media")]
fn check_lit_pixels(case: &str, row: usize, page: &mut Page, result: &Value) -> Vec<String> {
    const LIT: u8 = 62;
    page.run_event_loop(Duration::from_millis(50), Duration::from_secs(60));
    let shot = page.screenshot(false).unwrap();
    let points = result["points"].as_array().unwrap();
    let pixels = result["pixels"].as_array().unwrap();
    let mut wrong = Vec::new();
    for (point, want) in points.iter().zip(pixels) {
        let (x, y) = (
            point[0].as_u64().unwrap() as u32,
            point[1].as_u64().unwrap() as u32,
        );
        let got = shot.pixel(x, y).map_or(0, |p| p.demultiply().green());
        let want = want[1].as_u64().unwrap() as u8;
        if (got >= LIT) != (want >= LIT) {
            wrong.push(format!("({x}, {y}): swb green {got}, Chromium {want}"));
        }
    }
    if wrong.is_empty() {
        return Vec::new();
    }
    vec![format!(
        "{case} #{row}: {} of {} points differ in lit or not: {}",
        wrong.len(),
        points.len(),
        wrong.join("; ")
    )]
}

/// The failures of the cases named `only`.
fn run(only: &[&str]) -> Vec<String> {
    run_in(PROBE, ANSWERS, only)
}

/// The failures of the cases named `only` of the probe file `probe`.
fn run_in(probe: &'static str, answer_text: &'static str, only: &[&str]) -> Vec<String> {
    run_named(
        probe,
        answer_text,
        &Cases::Only(only),
        departures(),
        run_case,
    )
}

#[test]
fn the_api_surface_matches_chromium() {
    let failures = run(&["api-surface"]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn enter_replace_exit_and_the_activation_match_chromium() {
    let failures = run(&["enter-replace-exit", "activation"]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn failures_and_targets_match_chromium() {
    let failures = run(&["request-failures-and-targets"]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn style_and_the_viewport_match_chromium() {
    let failures = run(&[
        "fullscreen-style",
        "fullscreen-style-rules",
        "viewport-in-fullscreen",
        "pixels-in-fullscreen",
        "pixels-backdrop-and-video",
    ]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// M21 step 1: the root as the fullscreen element, as `YouTube`'s player does
/// (the page's cases of `root-fullscreen`): the root keeps its style, its box
/// and the page stays visible. swb made the root an absolute box of width 0
/// with `overflow: hidden`, so the page was empty.
#[test]
fn the_root_as_the_fullscreen_element_keeps_its_box_as_in_chromium() {
    let failures = run(&["root-fullscreen"]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn removal_events_and_the_webkit_names_match_chromium() {
    let failures = run(&[
        "remove-or-change-fullscreen-element",
        "event-handlers-and-promise-order",
        "webkit-names",
    ]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn frames_and_the_keys_match_chromium() {
    let failures = run(&[
        "frame-fullscreen",
        "real-click-and-escape",
        "real-click-twice-and-f11",
        "real-keys-in-fullscreen",
    ]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The probe of the focus while an element is fullscreen (written when
/// `real-keys-in-fullscreen` showed that a Space after the click does not
/// click the button again: Chromium blurs the focused element that is
/// outside the fullscreen element and keeps the focus inside it).
const PROBE_FOCUS: &str = "tools/probes/fullscreen-focus.json";
const ANSWERS_FOCUS: &str = include_str!("data/fullscreen-focus.json");

#[test]
fn the_focus_stays_in_the_fullscreen_element_as_in_chromium() {
    let failures = run_in(
        PROBE_FOCUS,
        ANSWERS_FOCUS,
        &[
            "focus-keeps-or-leaves-the-button",
            "focus-after-tab",
            "focus-in-field-then-request",
            "focus-api-while-fullscreen",
        ],
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ----- Frames, navigation, dialogs, levels and the webkit names (review round) -----

/// The cases of `tools/probes/fullscreen-frames.json` (M15 step 5, review
/// fixes; three equal Chromium runs): one activation for the whole frame
/// tree (a request in a frame and one in its parent in one task: the second
/// fails, whichever it is, and `navigator.userActivation` is spent in both
/// windows at once), a navigation or the removal of the fullscreen frame
/// (the parent leaves fullscreen with a `fullscreenchange` at the `iframe`,
/// or at the document for a removal), a modal `dialog` and two fullscreen
/// levels (focus, clicks, Tab, Escape), and the event names for an element
/// that `webkitRequestFullscreen` made fullscreen (only the `webkit` names,
/// also at the removal). The cases run against a simulated server: some
/// have `resources` (the second document of a frame).
const PROBE_FRAMES: &str = "tools/probes/fullscreen-frames.json";
const ANSWERS_FRAMES: &str = include_str!("data/fullscreen-frames.json");

/// What swb answers where it departs from Chromium's row (the same shape as
/// [`departures`]). A dialog that closes takes the focus from its content
/// before its `close` event, as Chrome 159 does (ADR 0211); the recorded
/// Chromium 148 did so after it (the focus fixup rule, M19 step 4a).
fn frames_departures() -> Vec<Departure> {
    vec![
        Departure::new("dialog-in-fullscreen", 0, "/19", json!("blur dbtn")),
        Departure::new("dialog-in-fullscreen", 0, "/20", json!("dialog close")),
    ]
}

/// Runs one case of `tools/probes/fullscreen-frames.json` against a simulated
/// server (some cases have `resources`: the second document of a frame); the
/// failures.
fn run_frames_case(
    name: &str,
    case: &'static Value,
    answer: &'static Value,
    departures: &[Departure],
) -> Vec<String> {
    let site = site_of(PROBE_FRAMES, case);
    let (mut page, _site) = MediaSite::load_virtual(site, viewport_of(answer), 30, true);
    page.run_event_loop(Duration::from_millis(1), Duration::from_secs(60));
    page.note_user_activation();
    run_steps(&mut page, case);
    let mut failures = Vec::new();
    let mut measure = case["measure"].as_array().unwrap().iter();
    for (row, result) in answer["results"].as_array().unwrap().iter().enumerate() {
        let query = measure.next().unwrap();
        let want = with_departures(name, row, &result["value"], departures);
        let got = evaluate(&mut page, query["js"].as_str().unwrap());
        if got != want {
            failures.push(format!("{name} #{row}:\n  swb {got}\n  Chromium {want}"));
        }
    }
    failures
}

/// The failures of the cases `only` of `tools/probes/fullscreen-frames.json`.
fn run_frames(only: &[&str]) -> Vec<String> {
    run_named(
        PROBE_FRAMES,
        ANSWERS_FRAMES,
        &Cases::Only(only),
        frames_departures(),
        run_frames_case,
    )
}

#[test]
fn one_activation_gives_one_request_in_the_frame_tree_as_in_chromium() {
    let failures = run_frames(&["one-activation-frame-first", "one-activation-top-first"]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn navigating_or_removing_the_fullscreen_frame_matches_chromium() {
    let failures = run_frames(&[
        "frame-navigates-srcdoc",
        "frame-navigates-src",
        "frame-removed",
    ]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_dialog_and_two_levels_in_fullscreen_match_chromium() {
    let failures = run_frames(&["dialog-in-fullscreen", "two-levels"]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_removal_events_of_a_webkit_request_match_chromium() {
    let failures = run_frames(&["webkit-element-removed", "standard-element-removed"]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ----- The fullscreen button of the native controls (needs a decoder) -----

/// The cases of `tools/probes/fullscreen-controls.json`: a click on the
/// fullscreen button of `<video controls>` requests fullscreen for the video
/// (no `click` event reaches the page), a click on it in fullscreen leaves,
/// and a click before the metadata does nothing. The pixels are those of the
/// controls over a flat video in a 400 x 300 viewport (the picture, the
/// gradient, the play icon, the fullscreen icon), within 2 per channel.
#[cfg(feature = "media")]
#[test]
fn the_fullscreen_button_of_the_native_controls_matches_chromium() {
    use common::media_probe::answers;
    use common::on_page_thread;
    use common::probe_rows::load_cases;

    const PROBE_CONTROLS: &str = "tools/probes/fullscreen-controls.json";
    const ANSWERS_CONTROLS: &str = include_str!("data/fullscreen-controls.json");
    let cases = load_cases(PROBE_CONTROLS, answers(ANSWERS_CONTROLS));
    let failures = on_page_thread(move || {
        let mut failures = Vec::new();
        for (case, answer) in cases {
            let name = case["name"].as_str().unwrap();
            let site = site_of(PROBE_CONTROLS, case);
            let (mut page, _site) = MediaSite::load_virtual(site, viewport_of(answer), 30, true);
            run_steps(&mut page, case);
            let mut measure = case["measure"].as_array().unwrap().iter();
            for (row, result) in answer["results"].as_array().unwrap().iter().enumerate() {
                let query = measure.next().unwrap();
                match result["kind"].as_str().unwrap() {
                    "js" => {
                        let got = evaluate(&mut page, query["js"].as_str().unwrap());
                        if got != result["value"] {
                            failures.push(format!(
                                "{name} #{row}:\n  swb {got}\n  Chromium {}",
                                result["value"]
                            ));
                        }
                    }
                    // Chromium keeps the round background of the fullscreen
                    // button that was clicked (its focus), also when the
                    // pointer is elsewhere: the pixels around the icon are
                    // a little grayer than swb's, which draws no circle
                    // (backlog). The icon's own shape is what the row
                    // checks: which points are lit.
                    _ if name == "exit-icon-pixels" => {
                        failures.extend(check_lit_pixels(name, row, &mut page, result));
                    }
                    _ => failures.extend(check_pixels(name, row, &mut page, result)),
                }
            }
        }
        failures
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
