//! The racing game (target 12, `fixtures/js/super-on-and-off-road`) against Chromium (M18 step 5,
//! ADR 0051): the cases of `tools/probes/race-game.json` with the answers of Chromium 148
//! (`crates/engine/tests/data/race-game.json`; three equal runs).
//!
//! Each case page is built from the case's `html` and `files` (the game's 17 scripts, the pixel
//! font and the init script `tools/probes/race-init.js`, which makes the frames, `performance.now`
//! and `Math.random` depend only on the number of frames) over `file:`, runs in virtual time with
//! the case's `now` and time zone, and takes the case's steps through
//! `swb_automation::run_steps_within`: the `wait`, `eval`, `key`, `keydown` and `keyup` steps of the
//! probe tool, the keys through swb's own input path (`menu-real-keys-to-race` and the
//! `real-keys-*` cases). The test lives in `swb-automation` for that reason: the step runner is
//! there.
//!
//! The rows run in order. A `js` row that returns the probe's `__look` object is compared in
//! parts: the `state` (screen, selection, time, every car's position and speed, ...) exactly; the
//! FNV-1a `hash` of the 480 x 300 canvas exactly; for `__lookg` also the `grid` (540 sample points)
//! and the `blocks` (the mean colour of each 20 x 20 block) per channel. The other `js` rows are
//! compared exactly. `pixels` and `boxes` rows are the screenshot under the canvas and the canvas
//! element's box.
//!
//! What differs from Chromium is in [`DEPARTURES`]: a rule for the rows of a case that says what
//! may differ (the hash, the grid and the block means up to a largest difference per channel) and
//! why. The largest differences are the measured maxima: the test fails if a row differs more, and
//! also if no row of the rule reaches the maximum or still differs in the way that the rule lists
//! (the rule is out of date: tighten it or remove it). `SWB_RACE_REPORT=1` prints the measure of
//! every row and does not fail; `SWB_RACE_CASES=a,b` runs only those cases.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::game_probe::{
    CASE_PAGE, CaseSite, Measure, PixelRule, Row, ScriptLimits, add_console_errors, assert_verdict,
    case_files, check_outcomes, color_difference, game_answer, open_site, run_cases,
    state_differences,
};
use common::{iso_utc_ms, repo_root, take_steps};
use serde_json::Value;
use swb_engine::{ClockMode, Page, PageClock, TimeZone};

/// The largest difference of an edge of a `boxes` row.
const BOX_TOLERANCE: f64 = 0.5;

/// A rule for a case whose state is exact and whose pixels differ a little: the hash of the
/// canvas differs in some row, and the 540 grid points and the block means differ by at most
/// `grid` and `blocks` levels (the measured maxima). (The `grid` of a `pixels` row is the largest
/// difference of its points.)
///
/// The canvas pixels of every case differ from Chromium's by a little: the edges of the
/// anti-aliased shapes (the car shadows and the wheels are ellipses and arcs: about 440 pixels of
/// a frame, up to 9 levels; swb's coverage is not Chromium's, ADR 0051 section 10). The game's
/// state is exact in every case, and so are the gradients (ADR 0051 section 14).
const fn pixels(case: &'static str, hash: bool, grid: i32, blocks: i32) -> PixelRule {
    PixelRule {
        case,
        hash,
        grid,
        blocks,
        page: 0,
    }
}

/// The rules for the rows that differ from Chromium.
const DEPARTURES: &[PixelRule] = &[
    pixels("loading-default-step", true, 0, 1),
    pixels("loading-slow-step-5ms", true, 2, 1),
    pixels("loading-slow-step-2ms", true, 1, 0),
    pixels("title-frames", true, 1, 1),
    pixels("title-frames-page-pixels", true, 1, 1),
    pixels("menu-down-up", true, 4, 1),
    pixels("menu-wasd", true, 1, 1),
    pixels("menu-race-row-kind", true, 2, 1),
    pixels("menu-track-row-switch", true, 1, 1),
    pixels("menu-driver-rename", true, 2, 1),
    pixels("menu-high-scores", true, 3, 1),
    pixels("menu-almanac-profile-rows", true, 4, 1),
    pixels("menu-present-view", true, 3, 1),
    pixels("menu-keys-m-n-l", true, 4, 1),
    pixels("menu-real-keys-to-race", true, 0, 1),
    pixels("race-start-countdown", true, 2, 1),
    pixels("race-after-go-idle", true, 1, 1),
    pixels("race-page-pixels", true, 3, 1),
    pixels("demo-frames", true, 2, 1),
    pixels("demo-t1", true, 0, 1),
    pixels("demo-t2", true, 0, 1),
    pixels("demo-t5", true, 3, 1),
    pixels("demo-t10", true, 2, 1),
    pixels("demo-t20", true, 2, 1),
    pixels("demo-t40", true, 1, 1),
    pixels("demo-track-2", true, 1, 1),
    pixels("demo-track-3", true, 2, 1),
    pixels("demo-nocache-frames", true, 2, 1),
    pixels("title-t10", true, 0, 0),
    pixels("fps-overlay", true, 0, 1),
    pixels("drive-up-arrow", true, 3, 1),
    pixels("drive-wasd-up", true, 3, 1),
    pixels("drive-steer-left", true, 3, 1),
    pixels("drive-steer-right", true, 3, 1),
    pixels("drive-wasd-steer", true, 3, 1),
    pixels("drive-brake", true, 2, 1),
    pixels("drive-reverse", true, 1, 1),
    pixels("drive-coast", true, 1, 1),
    pixels("drive-false-start", true, 1, 1),
    pixels("drive-before-go", true, 0, 1),
    pixels("drive-a-lap-sequence", true, 2, 1),
    pixels("race-pause-escape", true, 1, 1),
    pixels("race-pause-menu", true, 1, 1),
    pixels("race-fire-keys", true, 1, 1),
    pixels("real-keys-menu-letters", true, 1, 1),
    pixels("real-keys-drive-up", true, 3, 1),
    pixels("real-keys-drive-steer", true, 4, 1),
    pixels("real-keys-drive-wasd-brake", true, 4, 0),
    pixels("real-keys-pause-and-quit", true, 1, 1),
    pixels("demo-t75-finish", true, 3, 1),
    pixels("demo-track-4", true, 2, 1),
];

/// The cases that the test does not run, with the reason: each has a task of the game that takes
/// 3.9 s or more in the release build (1.25 times that in the test profile), close to the 5 s that
/// the browser gives a task. The ignored test runs them in the release build with the browser's
/// limits, where they pass; `SWB_RACE_CASES=name` runs a case anyway. ADR 0051 section 14.
const EXCLUDED: &[(&str, &str)] = &[
    (
        "demo-t75-finish",
        "the boot with `t=75` is one task of 3.9 s (4.8 s in the test profile)",
    ),
    (
        "demo-track-4",
        "the first frame builds the sprites of the vehicle class in one task of 4.0 s",
    ),
];

/// The page of `case`, loaded in virtual time with the case's clock and zone, with `limits` for
/// its scripts.
fn open(case: &Value, results: &Value, limits: ScriptLimits) -> Page {
    let site = CaseSite {
        html: case["html"].as_str().unwrap().to_owned(),
        files: case_files(case),
    };
    let now = case["now"].as_str().and_then(iso_utc_ms);
    let clock = PageClock::new(ClockMode::Virtual, now);
    if let Some(zone) = case["time_zone"].as_str() {
        clock.set_time_zone(TimeZone::from_spec(zone).unwrap());
    }
    let query = case["query"].as_str().unwrap_or("");
    let url = format!("{CASE_PAGE}{query}");
    open_site(site, results, clock, &url, limits)
}

/// The largest difference of a list of colours of `key` (`grid` or `blocks`) of a `__lookg`
/// answer, or 0 if Chromium's answer has none; -1 (and a note) if swb's is missing.
fn colors(key: &str, got: &Value, want: &Value, notes: &mut Vec<String>) -> i32 {
    let Some(want) = want.get(key) else {
        return 0;
    };
    color_difference(&got[key], want).unwrap_or_else(|| {
        notes.push(format!("{key} is missing or not of the same size"));
        -1
    })
}

/// What a `js` row's value is, as measured against Chromium's.
fn measure_js(got: &Value, want: &Value, notes: &mut Vec<String>) -> Measure {
    if want.get("state").is_none() {
        let equal = got == want;
        if !equal {
            notes.push(format!("swb {got}, Chromium {want}"));
        }
        return Measure {
            state: !equal,
            ..Measure::default()
        };
    }
    if got.get("state").is_none() {
        // An error (`error: MESSAGE`) or another value that is no `__look`.
        notes.push(format!("swb answered {got}"));
        return Measure {
            state: true,
            hash: true,
            grid: -1,
            blocks: -1,
            page: 0,
        };
    }
    let mut differences = Vec::new();
    state_differences("state", &got["state"], &want["state"], &mut differences);
    let hash = got["hash"] != want["hash"];
    if hash {
        notes.push(format!(
            "hash swb {}, Chromium {}",
            got["hash"], want["hash"]
        ));
    }
    let grid = colors("grid", got, want, notes);
    let blocks = colors("blocks", got, want, notes);
    notes.extend(differences.iter().take(8).cloned());
    Measure {
        state: !differences.is_empty(),
        hash,
        grid,
        blocks,
        page: 0,
    }
}

/// The largest difference of a channel of a `pixels` row (the screenshot's pixels under the area).
fn measure_pixels(page: &mut Page, result: &Value, notes: &mut Vec<String>) -> Measure {
    let pixmap = page.screenshot(true).unwrap();
    // The probe tool rounds the corner of the area half to even (Python's `round`).
    let area: Vec<f64> = result["area"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap().round_ties_even())
        .collect();
    let mut largest = 0;
    let mut bad = 0;
    for (point, want) in result["points"]
        .as_array()
        .unwrap()
        .iter()
        .zip(result["pixels"].as_array().unwrap())
    {
        let x = area[0] as i64 + point[0].as_i64().unwrap();
        let y = area[1] as i64 + point[1].as_i64().unwrap();
        let got = match (u32::try_from(x), u32::try_from(y)) {
            (Ok(x), Ok(y)) => {
                let p = pixmap.pixel(x, y).unwrap().demultiply();
                [
                    i32::from(p.red()),
                    i32::from(p.green()),
                    i32::from(p.blue()),
                ]
            }
            _ => [255, 255, 255],
        };
        let want: Vec<i32> = want
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap() as i32)
            .collect();
        let difference = got
            .iter()
            .zip(&want)
            .map(|(a, b)| (a - b).abs())
            .max()
            .unwrap_or(0);
        if difference > 0 {
            bad += 1;
            if bad <= 4 {
                notes.push(format!("pixel {point} swb {got:?}, Chromium {want:?}"));
            }
        }
        largest = largest.max(difference);
    }
    Measure {
        grid: largest,
        ..Measure::default()
    }
}

/// The measure of a `boxes` row: the canvas element's border box.
fn measure_boxes(page: &mut Page, result: &Value, notes: &mut Vec<String>) -> Measure {
    let index = result["index"].as_u64().unwrap();
    let expression = format!(
        "(() => {{ const e = document.querySelectorAll('*')[{index}]; const r = e.getBoundingClientRect(); return [e.localName, r.x + scrollX, r.y + scrollY, r.width, r.height]; }})()"
    );
    let got = game_answer(page, &expression);
    let want = result["rect"].as_array().unwrap();
    let ok = got.as_array().is_some_and(|g| {
        g.first() == Some(&result["tag"])
            && g.iter().skip(1).zip(want).all(|(a, b)| {
                (a.as_f64().unwrap_or(f64::NAN) - b.as_f64().unwrap()).abs() <= BOX_TOLERANCE
            })
    });
    if !ok {
        notes.push(format!("box swb {got}, Chromium {want:?}"));
    }
    Measure {
        state: !ok,
        ..Measure::default()
    }
}

/// The rows of one case: the steps, then each row of Chromium's answer in order.
fn run_case(case: &Value, results: &Value, limits: ScriptLimits) -> Result<Vec<Row>, String> {
    let mut page = open(case, results, limits);
    let steps = case["steps"].as_array().cloned().unwrap_or_default();
    take_steps(&mut page, &steps)?;
    let mut rows = Vec::new();
    for (index, result) in results["results"].as_array().unwrap().iter().enumerate() {
        let mut notes = Vec::new();
        let label = result["label"].as_str().unwrap().to_owned();
        let measure = match result["kind"].as_str().unwrap() {
            "js" => {
                let got = game_answer(&mut page, &label);
                measure_js(&got, &result["value"], &mut notes)
            }
            "pixels" => measure_pixels(&mut page, result, &mut notes),
            "boxes" => measure_boxes(&mut page, result, &mut notes),
            other => return Err(format!("unknown row kind {other}")),
        };
        rows.push(Row {
            index,
            label,
            measure,
            notes,
        });
    }
    add_console_errors(&page, &mut rows);
    Ok(rows)
}

#[test]
fn the_race_game_matches_chromium_but_the_departures() {
    check_cases(false);
}

/// The cases of [`EXCLUDED`], which need the release build to stay within the 5 s of a task:
/// `cargo test --release -p swb-automation --test race_game -- --ignored`.
#[test]
#[ignore = "needs the release build: tasks of 3.6 s and more"]
fn the_slow_cases_of_the_race_game_match_chromium_but_the_departures() {
    check_cases(true);
}

/// Runs the cases of the file that are not in [`EXCLUDED`] (or only those) and checks them.
#[allow(clippy::too_many_lines)]
fn check_cases(excluded: bool) {
    let probe: Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("tools/probes/race-game.json")).unwrap(),
    )
    .unwrap();
    let answers: Value =
        serde_json::from_str(include_str!("../../engine/tests/data/race-game.json")).unwrap();
    let only: Option<Vec<String>> = std::env::var("SWB_RACE_CASES")
        .ok()
        .map(|list| list.split(',').map(str::to_owned).collect());
    let report = std::env::var_os("SWB_RACE_REPORT").is_some();
    let cases: Vec<(&Value, &Value)> = answers["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| match &only {
            Some(only) => only.iter().any(|n| a["name"] == *n),
            None => EXCLUDED.iter().any(|(name, _)| a["name"] == *name) == excluded,
        })
        .map(|answer| {
            let case = probe["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["name"] == answer["name"])
                .unwrap_or_else(|| panic!("no case {}", answer["name"]));
            (case, answer)
        })
        .collect();
    // Each case boots the game (3 to 4 s of one core in this profile) and runs on one thread: at
    // most 6 at once. `SWB_RACE_WORKERS=n` changes it.
    let workers = std::env::var("SWB_RACE_WORKERS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(2, |n| n.get().min(6)));
    // The excluded cases run to see that the game stays within the browser's limits.
    let limits = if excluded {
        ScriptLimits::Browser
    } else {
        ScriptLimits::Long
    };
    let outcomes = run_cases(&cases, workers, |case, results| {
        run_case(case, results, limits)
    });
    let verdict = check_outcomes(&outcomes, DEPARTURES, report);
    eprintln!(
        "race-game.json: {} of {} cases equal to Chromium",
        verdict.equal,
        outcomes.len()
    );
    if !report {
        assert_verdict(&verdict);
    }
}
