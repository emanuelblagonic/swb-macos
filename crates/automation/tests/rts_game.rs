//! The strategy game (target 13, `fixtures/js/senko-rts`) against Chromium (M19 step 4a): the cases
//! of `tools/probes/rts-game.json` with the answers of Chromium 148
//! (`crates/engine/tests/data/rts-game.json`; four equal runs).
//!
//! Each case page is the game's HTML with the edits of the probe file (the fonts become local
//! files, the init script `tools/probes/rts-init.js` comes first: it makes the frames,
//! `performance.now`, the page timers and `Math.random` depend only on the number of frames) over
//! `file:`, runs in virtual time and takes the case's steps through
//! `swb_automation::run_steps_within`: the `wait`, `eval`, `click`, `hover`, `type`, `key`, ...
//! steps of the probe tool, the keys and the mouse through swb's own input path. The test lives in
//! `swb-automation` for that reason: the step runner is there.
//!
//! The rows run in order. The `__snaps` row, which every case ends with, is compared snapshot by
//! snapshot: the game's `state` (screen, selection, resources, every unit's position, the panels of
//! the interface, the focus, ...) exactly; the FNV-1a `hash` of the two canvases exactly; for the
//! snapshots of level 2 also the `grid` (the points at the middle of each square of 32 px, of 8 px
//! for the minimap) and the `blocks` (the mean colour of each 64 or 16 px block) per channel. The
//! other `js` rows are compared exactly; `pixels` rows are the screenshot's points under an element.
//!
//! What differs from Chromium is in [`DEPARTURES`]: a rule for the rows of a case that says what
//! may differ (the hash, the grid and the block means up to a largest difference per channel) and
//! why. The largest differences are the measured maxima: the test fails if a row differs more, and
//! also if no row of the rule reaches the maximum or still differs in the way that the rule lists
//! (the rule is out of date: tighten it or remove it). `SWB_RTS_REPORT=1` prints the measure of
//! every row and does not fail; `SWB_RTS_CASES=a,b` runs only those cases; `SWB_RTS_WORKERS=n`
//! sets the number of cases that run at once.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use common::game_probe::{
    CASE_PAGE, CaseSite, Measure, PixelRule, Row, ScriptLimits, add_console_errors, assert_verdict,
    case_files, check_outcomes, color_difference, game_answer, open_site, run_cases,
    state_differences,
};
use common::{repo_root, take_steps};
use serde_json::Value;
use swb_engine::{ClockMode, Page, PageClock};

/// A rule for a case whose state is exact and whose pixels differ a little.
const fn rule(case: &'static str, hash: bool, grid: i32, blocks: i32, page: i32) -> PixelRule {
    PixelRule {
        case,
        hash,
        grid,
        blocks,
        page,
    }
}

/// The rules for the rows that differ from Chromium; the state of every case is exact.
///
/// Why the canvases differ (`hash`, `grid` and `blocks`): the hash differs in every case, since a
/// canvas of 800 x 368 px has the strokes, arcs and ellipses of the game (grass blades, outlines,
/// the selection ellipses, health bars) and their anti-aliased coverage is swb's, not Chromium's
/// (ADR 0052 "Departures"; ADR 0051 section 10 for the edges of fills). A grid point on such an
/// edge shows the difference at its full size (up to 11 levels in these frames; in
/// `camera-arrow-keys` and `camera-minimap` no grid point is on an edge, but the hash differs); the
/// mean of a block (64 px; 16 px for the minimap) differs by 1 level. The largest grid
/// differences are in `keys-control-groups` (11: the selection ellipses and health bars of
/// the groups) and `build-farm` (7: the ghost and the site of the farm).
///
/// Why the `pixels` rows differ (`page`): their points are on the edges of glyphs (the text of the
/// interface has swb's coverage of the same web fonts), on the dither of gradients (Chromium
/// dithers the gradients of the console and the bars, swb does not, the M19 backlog "CSS gradients
/// have no dither") and on the edges of the icons (images of the game's canvases,
/// scaled by CSS). The largest are glyph edges of the messages (49) and of the panels (17 to 38).
/// The title card, the top bar and the command card, which have no glyph under a point at rest,
/// differ by 8 or less.
const DEPARTURES: &[PixelRule] = &[
    rule("title-default-96", true, 5, 1, 8),
    rule("title-seed-field", true, 4, 1, 0),
    rule("title-size-wildlife", true, 3, 1, 0),
    rule("title-help-back", true, 5, 1, 17),
    rule("start-first-frames", true, 4, 1, 38),
    rule("select-click-unit-building", true, 4, 1, 17),
    rule("select-shift-add-remove", true, 4, 1, 17),
    rule("select-box-drag", true, 4, 1, 3),
    rule("select-double-click", true, 4, 1, 17),
    rule("select-escape-clears", true, 4, 1, 0),
    rule("gather-gold", true, 4, 1, 19),
    rule("gather-wood", true, 4, 1, 15),
    rule("gather-target-command", true, 4, 1, 49),
    rule("build-place-cancel", true, 4, 1, 49),
    rule("build-requirements", true, 4, 1, 49),
    rule("build-farm", true, 7, 1, 17),
    rule("build-barracks", true, 4, 1, 15),
    rule("train-worker-queue-rally", true, 4, 1, 19),
    rule("train-footman-barracks", true, 4, 1, 17),
    rule("camera-arrow-keys", true, 0, 1, 0),
    rule("camera-middle-drag", true, 6, 1, 0),
    rule("camera-minimap", true, 0, 1, 0),
    rule("camera-minimap-rightclick", true, 4, 1, 0),
    rule("camera-edge-scroll", true, 1, 1, 0),
    rule("keys-control-groups", true, 11, 1, 49),
    rule("keys-idle-and-center", true, 3, 1, 0),
    rule("keys-pause", true, 4, 1, 0),
    rule("keys-menu", true, 4, 1, 0),
    rule("keys-help", true, 4, 1, 17),
    rule("keys-command-hotkeys", true, 4, 1, 17),
    rule("hover-cursor", true, 4, 1, 0),
    rule("hover-tooltip", true, 4, 1, 17),
    rule("ff-frames", true, 4, 1, 0),
    rule("ff-fast", true, 4, 1, 0),
];

/// The page of a case: its own `html`, or the file of the probe file with the edits.
fn case_html(probe: &Value, case: &Value) -> String {
    if let Some(html) = case["html"].as_str() {
        return html.to_owned();
    }
    let path = repo_root().join(probe["html_file"].as_str().unwrap());
    let mut html = std::fs::read_to_string(path).unwrap();
    for edit in probe["html_replace"].as_array().unwrap() {
        let (old, new) = (edit[0].as_str().unwrap(), edit[1].as_str().unwrap());
        assert_eq!(
            html.matches(old).count(),
            1,
            "the edit {old:?} must match once"
        );
        html = html.replace(old, new);
    }
    html
}

/// The page of `case`, loaded in virtual time.
fn open(probe: &Value, case: &Value, results: &Value) -> Page {
    let site = CaseSite {
        html: case_html(probe, case),
        files: case_files(case),
    };
    let clock = PageClock::new(ClockMode::Virtual, None);
    open_site(site, results, clock, CASE_PAGE, ScriptLimits::Long)
}

/// The largest difference of the colour lists of `key` (`grid` or `blocks`: one list for each
/// canvas) of a snapshot; 0 if Chromium's has none, -1 (and a note) if swb's is missing.
fn colors(key: &str, label: &str, got: &Value, want: &Value, notes: &mut Vec<String>) -> i32 {
    let Some(want) = want.get(key).and_then(Value::as_array) else {
        return 0;
    };
    let mut largest = 0;
    for (canvas, want) in want.iter().enumerate() {
        let Some(difference) = color_difference(&got[key][canvas], want) else {
            notes.push(format!(
                "{label}: {key}[{canvas}] is missing or of another size"
            ));
            return -1;
        };
        if difference > 0 {
            notes.push(format!("{label}: {key}[{canvas}] differs by {difference}"));
        }
        largest = largest.max(difference);
    }
    largest
}

/// The measure of the `__snaps` row: the snapshots in order.
fn measure_snaps(got: &Value, want: &Value, notes: &mut Vec<String>) -> Measure {
    let (Some(got_list), Some(want_list)) = (got.as_array(), want.as_array()) else {
        notes.push(format!("swb answered {got}"));
        return Measure {
            state: true,
            hash: true,
            grid: -1,
            blocks: -1,
            page: 0,
        };
    };
    let mut measure = Measure::default();
    if got_list.len() != want_list.len() {
        notes.push(format!(
            "swb has {} snapshots, Chromium {}",
            got_list.len(),
            want_list.len()
        ));
        measure.state = true;
    }
    for (got, want) in got_list.iter().zip(want_list) {
        let label = want["label"].as_str().unwrap_or("?");
        let mut differences = Vec::new();
        state_differences("state", &got["state"], &want["state"], &mut differences);
        if !differences.is_empty() {
            measure.state = true;
            notes.push(format!(
                "{label}: {}",
                differences
                    .iter()
                    .take(6)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
        }
        if want.get("hash").is_some() && got["hash"] != want["hash"] {
            measure.hash = true;
            notes.push(format!(
                "{label}: hash swb {}, Chromium {}",
                got["hash"], want["hash"]
            ));
        }
        let grid = colors("grid", label, got, want, notes);
        let blocks = colors("blocks", label, got, want, notes);
        measure.grid = if grid < 0 || measure.grid < 0 {
            -1
        } else {
            measure.grid.max(grid)
        };
        measure.blocks = if blocks < 0 || measure.blocks < 0 {
            -1
        } else {
            measure.blocks.max(blocks)
        };
    }
    measure
}

/// What a `js` row's value is, as measured against Chromium's.
fn measure_js(label: &str, got: &Value, want: &Value, notes: &mut Vec<String>) -> Measure {
    if label == "__snaps" {
        return measure_snaps(got, want, notes);
    }
    let equal = got == want;
    if !equal {
        notes.push(format!("swb {got}, Chromium {want}"));
    }
    Measure {
        state: !equal,
        ..Measure::default()
    }
}

/// The largest difference of a channel of a `pixels` row (the screenshot's pixels under the area).
fn measure_pixels(page: &mut Page, result: &Value, notes: &mut Vec<String>) -> Measure {
    // The icons are CSS backgrounds of data: URLs, which the loader hands over in a pump of
    // its own: let the page settle before the screenshot.
    page.wait_until_idle(Duration::from_millis(1), Duration::from_secs(5));
    let pixmap = page.screenshot(true).unwrap();
    // The probe tool rounds the corner of the area half to even (Python's `round`).
    let area: Vec<f64> = result["area"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap().round_ties_even())
        .collect();
    let mut largest = 0;
    let mut differing = Vec::new();
    let mut total = 0;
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
        total += 1;
        if difference > 0 {
            differing.push((
                difference,
                format!("pixel {point} swb {got:?}, Chromium {want:?}"),
            ));
        }
        largest = largest.max(difference);
    }
    // The report: how many points differ by how much, and the largest ones.
    let over = |n: i32| differing.iter().filter(|d| d.0 > n).count();
    notes.push(format!(
        "{total} points: {} differ, {} by more than 2, {} by more than 16",
        differing.len(),
        over(2),
        over(16)
    ));
    differing.sort_by_key(|d| std::cmp::Reverse(d.0));
    notes.extend(differing.into_iter().take(5).map(|d| d.1));
    Measure {
        page: largest,
        ..Measure::default()
    }
}

/// The steps of the case with a frame's time after each input: Playwright's input call returns
/// after a round trip to the browser, in which Chromium runs a frame (the rendering update: the
/// hover state after a change under the pointer, the focus fixup rule); in virtual time nothing
/// passes between two steps, so the test lets a frame (17 ms of page time) pass after the
/// input steps. The game's own frames are the init script's, not those of the browser, so its
/// state does not depend on it.
fn with_frames(steps: &[Value]) -> Vec<Value> {
    const INPUTS: [&str; 10] = [
        "click",
        "dblclick",
        "rightclick",
        "middleclick",
        "hover",
        "key",
        "keydown",
        "keyup",
        "type",
        "wheel",
    ];
    let mut out = Vec::new();
    for step in steps {
        out.push(step.clone());
        if INPUTS.iter().any(|input| step.get(*input).is_some()) {
            out.push(serde_json::json!({ "wait": 17 }));
        }
    }
    out
}

/// The rows of one case: the steps, then each row of Chromium's answer in order.
fn run_case(probe: &Value, case: &Value, results: &Value) -> Result<Vec<Row>, String> {
    let mut page = open(probe, case, results);
    let steps = with_frames(case["steps"].as_array().map_or(&[], Vec::as_slice));
    take_steps(&mut page, &steps)?;
    let mut rows = Vec::new();
    for (index, result) in results["results"].as_array().unwrap().iter().enumerate() {
        let mut notes = Vec::new();
        let label = result["label"].as_str().unwrap().to_owned();
        let measure = match result["kind"].as_str().unwrap() {
            "js" => {
                let got = game_answer(&mut page, &label);
                measure_js(&label, &got, &result["value"], &mut notes)
            }
            "pixels" => measure_pixels(&mut page, result, &mut notes),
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

/// The cases that `just check` runs: one for each works item of M19 (title, start, selection,
/// gather, build, train, minimap, keys) and the two that need the focus fixup rule and the F-keys.
/// The other cases run in the ignored test (`SUBSET_ONLY` false there). See docs/testing.md.
const SUBSET: &[&str] = &[
    "init-script-contract",
    "title-default-96",
    "start-first-frames",
    "select-box-drag",
    "gather-gold",
    "build-farm",
    "train-worker-queue-rally",
    "camera-minimap",
    "keys-menu",
    "keys-command-hotkeys",
];

#[test]
fn the_strategy_game_matches_chromium_but_the_departures() {
    check_cases(true);
}

/// Every case of the file: `cargo test -p swb-automation --test rts_game -- --ignored`.
#[test]
#[ignore = "all 35 cases take about 3 minutes; `just check` runs one for each works item"]
fn every_case_of_the_strategy_game_matches_chromium_but_the_departures() {
    check_cases(false);
}

/// Runs the cases of the file (the subset, or all; or those of `SWB_RTS_CASES`) and checks them.
#[allow(clippy::too_many_lines)]
fn check_cases(subset_only: bool) {
    let probe: Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("tools/probes/rts-game.json")).unwrap(),
    )
    .unwrap();
    let answers: Value =
        serde_json::from_str(include_str!("../../engine/tests/data/rts-game.json")).unwrap();
    let only: Option<Vec<String>> = std::env::var("SWB_RTS_CASES")
        .ok()
        .map(|list| list.split(',').map(str::to_owned).collect());
    let report = std::env::var_os("SWB_RTS_REPORT").is_some();
    let cases: Vec<(&Value, &Value)> = answers["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| match &only {
            Some(only) => only.iter().any(|n| a["name"] == *n),
            None => !subset_only || SUBSET.iter().any(|n| a["name"] == *n),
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
    // A case boots the game (0.4 s of one core in release) and then runs frames: the cases are
    // independent, so several run at once. `SWB_RTS_WORKERS=n` changes the number.
    let workers = std::env::var("SWB_RTS_WORKERS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(2, |n| n.get().min(4)));
    let started_all = Instant::now();
    let outcomes = run_cases(&cases, workers, |case, results| {
        run_case(&probe, case, results)
    });
    let verdict = check_outcomes(&outcomes, DEPARTURES, report);
    eprintln!(
        "rts-game.json: {} of {} cases equal to Chromium; wall time {:.0} s on {workers} threads",
        verdict.equal,
        outcomes.len(),
        started_all.elapsed().as_secs_f64()
    );
    if !report {
        assert_verdict(&verdict);
    }
}
