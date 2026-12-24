//! The voxel game (target 16, `fixtures/js/sunvale`) with real WebGL against Chromium on the same
//! driver (M23 step 5a4b, ADR 0060 section 11): the 11 cases of `tools/probes/voxel-game.json` with
//! the answers of Chromium 148 on llvmpipe (`--webgl llvmpipe`,
//! `crates/engine/tests/data/voxel-game-llvmpipe.json`; the same bytes in three runs of step 1b and
//! one of this step).
//!
//! Each case page is the game's HTML with the init script `tools/probes/voxel-init.js` (virtual
//! frames, `performance.now`, seeded `Math.random`, the pointer-lock stubs, `preserveDrawingBuffer`
//! and the call counter), served from memory, in virtual time, with a GPU process of its own on
//! llvmpipe (`GpuHost::for_tests`). The steps go through `swb_automation::run_steps_within` (the
//! keys and the mouse through swb's input path; the test lives in `swb-automation` for that, as
//! `rts_game.rs`); the probe tool's `shot` steps (PNGs) are left out.
//!
//! What is compared:
//!
//! - the `__snaps` row of each case, snapshot by snapshot: the game's `state` (the HUD, the menus,
//!   the player, the chunks, the meshes, the aim, ...) and the WebGL `calls` since the last
//!   snapshot (per method, per draw, the bytes) exactly, but the listed [`DEPARTURES`];
//! - the canvases of the snapshots of level 2 (the ten views of the case `views` and the title
//!   frames): the `grid` (RGB at the middle of each square of 32 px) of the WebGL canvas `world`
//!   and of the HUD canvas `fx` against the tolerance of `docs/testing.md` ("Renderers and times of
//!   the voxel game"): the mean difference of the values at most 0.5 and at most 1 % of them more
//!   than 16 away; the views `water` and `under-water` at most 3 and 7 %. The block means (64 px)
//!   and the FNV-1a `hash` are reported, not checked (no view needs the exact hash);
//! - the other `js` rows exactly (the init script's contract, the calls of a mined and a placed
//!   block, the saved world);
//! - `boxes` rows: the border box of each element within [`BOX_TOLERANCE`];
//! - `pixels` rows (points of the page's screenshot: the WebGL canvas under the HUD) within
//!   [`PAGE_LARGEST`].
//!
//! A second test runs the 7 cases of `tools/probes/voxel-lock.json` (M23 step 8a) the same way:
//! the init script keeps the pointer lock (`window.__realLock`), so the lock on a click, the
//! camera's motion, the end of the lock by the page, by Escape and by a menu key, the lock again
//! on Resume and a request from the pause menu run against Chromium's answers
//! (`crates/engine/tests/data/voxel-lock-llvmpipe.json`). Headless swb grants a request at once
//! (`PointerLockHost::Grant`), as headless Chromium does.
//!
//! `SWB_VOXEL_REPORT=1` prints the measure of every view and row and does not fail;
//! `SWB_VOXEL_CASES=a,b` runs only those cases; `SWB_VOXEL_WORKERS=n` sets the number of cases that
//! run at once. Run with `just test-webgl` (it needs EGL and llvmpipe).
//!
//! On macOS (ADR 0179) the GPU process runs on Apple's software renderer, and the answers are
//! still Chromium's on llvmpipe: the same tolerances hold. That renderer is slow (about one frame
//! of the game a second), so the test takes about 10 minutes there.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::game_probe::{CASE_PAGE, CaseSite, case_files, game_answer, state_differences};
use common::{console_errors, repo_root};
use serde_json::{Value, json};
use swb_engine::swb_gpu_ipc::{GpuHost, TEST_DEADLINE};
use swb_engine::{AgentLimits, ClockMode, Page, PageClock, Size, Url, WebGlHost};

/// The probe file of the cases.
const PROBE: &str = "tools/probes/voxel-game.json";

/// Chromium's answers on llvmpipe.
const ANSWERS: &str = include_str!("../../engine/tests/data/voxel-game-llvmpipe.json");

/// The probe file of the cases with the real pointer lock (M23 step 8a).
const LOCK_PROBE: &str = "tools/probes/voxel-lock.json";

/// Chromium's answers to [`LOCK_PROBE`] on llvmpipe.
const LOCK_ANSWERS: &str = include_str!("../../engine/tests/data/voxel-lock-llvmpipe.json");

/// How long the load of a case, one answer and the tasks after one step may take in real time.
const CASE_TIME: Duration = Duration::from_secs(600);

/// The largest difference of an edge of a `boxes` row, in CSS px.
const BOX_TOLERANCE: f64 = 1.0;

/// The tolerance of a view: the largest mean difference of the values of the grid (0 to 255 per
/// channel) and the largest share of the values that differ by more than 16.
#[derive(Clone, Copy, Debug)]
struct Tolerance {
    mean: f64,
    over_16: f64,
}

/// The eight views without water (docs/testing.md, step 1b's proposal).
const VIEW_TOLERANCE: Tolerance = Tolerance {
    mean: 0.5,
    over_16: 0.01,
};

/// The views with water (the sparkle's `sin` of a large argument rounds differently).
const WATER_TOLERANCE: Tolerance = Tolerance {
    mean: 3.0,
    over_16: 0.07,
};

/// The largest difference of a value at the points of a `pixels` row (the page's screenshot).
/// Measured: 6 (the title, the HUD's edges) and 3 (the pause menu's blur).
const PAGE_LARGEST: i32 = 8;

/// The snapshots of the water views.
const WATER_VIEWS: &[&str] = &["water", "under-water"];

/// Where swb departs from Chromium in the state of a snapshot or a `js` row: (case, snapshot label
/// or `#ROW`, the path of the value, the reason). A departure that no longer holds fails the test.
const DEPARTURES: &[(&str, &str, &str, &str)] = &[];

/// The difference of two lists of colours (`rrggbb` per point).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Difference {
    /// The mean difference of the values.
    mean: f64,
    /// The share of the values that differ by more than 2, 8 and 16.
    over: [f64; 3],
    /// The largest difference of a value.
    largest: i32,
}

impl Difference {
    /// The difference of the colour lists `got` and `want`; `None` if they are not hex texts of
    /// one length.
    fn of(got: &str, want: &str) -> Option<Difference> {
        let values = |text: &str| -> Option<Vec<i32>> {
            if !text.len().is_multiple_of(2) {
                return None;
            }
            (0..text.len())
                .step_by(2)
                .map(|i| {
                    let pair = text.get(i..i + 2)?;
                    u8::from_str_radix(pair, 16).ok().map(i32::from)
                })
                .collect()
        };
        let (got, want) = (values(got)?, values(want)?);
        if got.len() != want.len() || got.is_empty() {
            return None;
        }
        let differences: Vec<i32> = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).collect();
        let n = differences.len() as f64;
        let share = |limit: i32| differences.iter().filter(|&&d| d > limit).count() as f64 / n;
        Some(Difference {
            mean: differences.iter().map(|&d| f64::from(d)).sum::<f64>() / n,
            over: [share(2), share(8), share(16)],
            largest: differences.iter().copied().max().unwrap_or(0),
        })
    }

    /// Within `tolerance`.
    fn within(&self, tolerance: Tolerance) -> bool {
        self.mean <= tolerance.mean && self.over[2] <= tolerance.over_16
    }

    fn text(&self) -> String {
        format!(
            "mean {:.3}, > 2 / 8 / 16: {:.2} / {:.2} / {:.2} %, largest {}",
            self.mean,
            self.over[0] * 100.0,
            self.over[1] * 100.0,
            self.over[2] * 100.0,
            self.largest
        )
    }
}

/// What one case found: the failures, and the report lines (the measure of each view and row).
#[derive(Default)]
struct Found {
    failures: Vec<String>,
    report: Vec<String>,
}

/// The page of a case: its own `html`, or the game's file with the edits of the probe file.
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

/// The page of `case` with a page of `host`, loaded in virtual time in the viewport of
/// Chromium's answer.
fn open(probe: &Value, case: &Value, results: &Value, host: &WebGlHost) -> Page {
    let site = CaseSite {
        html: case_html(probe, case),
        files: case_files(case),
    };
    let viewport = results["viewport"].as_array().unwrap();
    let size = Size::new(
        viewport[0].as_f64().unwrap() as f32,
        viewport[1].as_f64().unwrap() as f32,
    );
    let config = swb_engine::PageConfig {
        fetcher: Arc::new(site),
        notify: Arc::new(|| {}),
        network_threads: 2,
        scripts_allowed: true,
    };
    let mut page = Page::new(config, swb_engine::FontContext::for_tests(), size, 1.0);
    page.isolate_media(Duration::ZERO);
    page.set_webgl_host(Some(host.clone()));
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.set_agent_limits(agent_limits());
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(CASE_TIME));
    page
}

/// The limits of a case page: those of the tests that compare values.
#[cfg(not(target_os = "macos"))]
fn agent_limits() -> AgentLimits {
    AgentLimits::for_tests()
}

/// The limits of a case page on macOS: those of the tests that compare values, with one hour for
/// the long tasks. Apple's software renderer draws about one frame of the game a second (ADR
/// 0179), and the task of a frame waits for it, so the long tasks of a case of 300 frames add up
/// to more than the 300 s of the other tests.
#[cfg(target_os = "macos")]
fn agent_limits() -> AgentLimits {
    let long_tasks = Duration::from_secs(3600);
    AgentLimits {
        long_tasks,
        page_long_tasks: 2 * long_tasks,
        ..AgentLimits::for_tests()
    }
}

/// The steps of the case without the probe tool's `shot` steps, with a frame's time after each
/// input (as `rts_game.rs`: Playwright's input call returns after a round trip in which Chromium
/// runs a frame; the game's own frames are the init script's).
fn steps(case: &Value) -> Vec<Value> {
    const INPUTS: [&str; 7] = [
        "click",
        "key",
        "keydown",
        "keyup",
        "wheel",
        "mousedown",
        "mouseup",
    ];
    let mut out = Vec::new();
    for step in case["steps"].as_array().map_or(&[][..], Vec::as_slice) {
        if step.get("shot").is_some() {
            continue;
        }
        out.push(step.clone());
        if INPUTS.iter().any(|input| step.get(*input).is_some()) {
            out.push(json!({ "wait": 17 }));
        }
    }
    out
}

/// True if a departure lists the value at `path` of `place` (a snapshot's label or `#ROW`) in
/// `case`; marks it as seen.
fn departs(case: &str, place: &str, path: &str, seen: &mut Vec<usize>) -> bool {
    let covers = |d: &str| {
        path == d
            || path
                .strip_prefix(d)
                .is_some_and(|rest| rest.starts_with(['[', '.']))
    };
    let mut any = false;
    for (i, d) in DEPARTURES.iter().enumerate() {
        if d.0 == case && d.1 == place && covers(d.2) {
            seen.push(i);
            any = true;
        }
    }
    any
}

/// Compares the state and the calls of a snapshot (or the value of a `js` row) exactly.
fn compare_values(
    case: &str,
    place: &str,
    got: &Value,
    want: &Value,
    seen: &mut Vec<usize>,
    found: &mut Found,
) {
    let mut differences = Vec::new();
    state_differences("", got, want, &mut differences);
    for difference in differences {
        let path = difference.split(':').next().unwrap_or("");
        if !departs(case, place, path, seen) {
            found.failures.push(format!("{case} {place}{difference}"));
        }
    }
}

/// Compares the canvases of a snapshot of level 2 with the tolerance of its view, and reports
/// the grids, the block means and the hashes.
fn compare_canvases(case: &str, got: &Value, want: &Value, found: &mut Found) {
    let label = want["label"].as_str().unwrap_or("?");
    let tolerance = if WATER_VIEWS.contains(&label) {
        WATER_TOLERANCE
    } else {
        VIEW_TOLERANCE
    };
    for (canvas, name) in ["world", "fx"].iter().enumerate() {
        let hash_equal = got["hash"][canvas] == want["hash"][canvas];
        let grid = Difference::of(
            got["grid"][canvas].as_str().unwrap_or(""),
            want["grid"][canvas].as_str().unwrap_or(""),
        );
        let blocks = Difference::of(
            got["blocks"][canvas].as_str().unwrap_or(""),
            want["blocks"][canvas].as_str().unwrap_or(""),
        );
        let Some(grid) = grid else {
            found.failures.push(format!(
                "{case} {label} {name}: the grid is missing or of another size"
            ));
            continue;
        };
        found.report.push(format!(
            "{case} {label} {name}: grid {}; blocks {}; hash {}",
            grid.text(),
            blocks.map_or("missing".to_owned(), |b| format!(
                "mean {:.3}, largest {}",
                b.mean, b.largest
            )),
            if hash_equal { "equal" } else { "differs" }
        ));
        if !grid.within(tolerance) {
            found.failures.push(format!(
                "{case} {label} {name}: grid {} (tolerance: mean {}, {} % over 16)",
                grid.text(),
                tolerance.mean,
                tolerance.over_16 * 100.0
            ));
        }
    }
}

/// Compares the `__snaps` row: the snapshots in order.
fn compare_snaps(case: &str, got: &Value, want: &Value, seen: &mut Vec<usize>, found: &mut Found) {
    let (Some(got), Some(want)) = (got.as_array(), want.as_array()) else {
        found
            .failures
            .push(format!("{case} __snaps: swb answered {got}"));
        return;
    };
    if got.len() != want.len() {
        found.failures.push(format!(
            "{case}: swb has {} snapshots, Chromium {}",
            got.len(),
            want.len()
        ));
    }
    for (got, want) in got.iter().zip(want) {
        let label = want["label"].as_str().unwrap_or("?");
        compare_values(case, label, &got["state"], &want["state"], seen, found);
        if want.get("calls").is_some() {
            let place = format!("{label} calls");
            compare_values(case, &place, &got["calls"], &want["calls"], seen, found);
        }
        if want.get("grid").is_some() {
            compare_canvases(case, got, want, found);
        }
    }
}

/// Compares a `boxes` row: the border box of the element with the index in document order, or no
/// box (Chromium's `rect` is null: a hidden menu).
fn compare_box(case: &str, row: usize, page: &mut Page, result: &Value, found: &mut Found) {
    let index = result["index"].as_u64().unwrap();
    let expression = format!(
        "(() => {{ const e = document.querySelectorAll('*')[{index}]; const r = e.getBoundingClientRect(); return [e.localName, e.getClientRects().length, r.x, r.y, r.width, r.height]; }})()"
    );
    let got = game_answer(page, &expression);
    let has_box = got.get(1).and_then(Value::as_u64).unwrap_or(0) > 0;
    let want = &result["rect"];
    let ok = got.get(0) == Some(&result["tag"])
        && match want.as_array() {
            None => !has_box,
            Some(want) => {
                has_box
                    && want
                        .iter()
                        .zip(got.as_array().unwrap().iter().skip(2))
                        .all(|(w, g)| {
                            (w.as_f64().unwrap() - g.as_f64().unwrap_or(f64::NAN)).abs()
                                <= BOX_TOLERANCE
                        })
            }
        };
    if !ok {
        found.failures.push(format!(
            "{case} #{row} {}: swb {got}, Chromium {} {want}",
            result["label"], result["tag"]
        ));
    }
}

/// Compares a `pixels` row (points of the page's screenshot: the WebGL canvas under the HUD, the
/// pause menu's `backdrop-filter` over it): no value more than [`PAGE_LARGEST`] away.
fn compare_pixels(case: &str, row: usize, page: &mut Page, result: &Value, found: &mut Found) {
    let shot = page.screenshot(true).unwrap();
    // The probe tool rounds the corner of the area half to even (Python's `round`).
    let area: Vec<i64> = result["area"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap().round_ties_even() as i64)
        .collect();
    let (mut got, mut want) = (String::new(), String::new());
    for (point, color) in result["points"]
        .as_array()
        .unwrap()
        .iter()
        .zip(result["pixels"].as_array().unwrap())
    {
        let x = area[0] + point[0].as_i64().unwrap();
        let y = area[1] + point[1].as_i64().unwrap();
        let rgb = match (u32::try_from(x), u32::try_from(y)) {
            (Ok(x), Ok(y)) => shot.pixel(x, y).map_or([255; 3], |p| {
                let p = p.demultiply();
                [p.red(), p.green(), p.blue()]
            }),
            _ => [255; 3],
        };
        for (value, channel) in rgb.iter().zip(color.as_array().unwrap()) {
            write!(got, "{value:02x}").unwrap();
            write!(want, "{:02x}", channel.as_u64().unwrap()).unwrap();
        }
    }
    // An empty or malformed list is a failure, not a difference of 0.
    let Some(difference) = Difference::of(&got, &want) else {
        found.failures.push(format!(
            "{case} #{row} pixels {}: the colour lists are empty or malformed (got {got:?}, want {want:?})",
            result["label"]
        ));
        return;
    };
    found.report.push(format!(
        "{case} #{row} pixels {}: {}",
        result["label"],
        difference.text()
    ));
    if difference.largest > PAGE_LARGEST {
        found.failures.push(format!(
            "{case} #{row} pixels {} (at most {PAGE_LARGEST}): {}",
            result["label"],
            difference.text()
        ));
    }
}

/// Runs one case on a page of `host` and compares its rows with Chromium's answer.
fn run_case(probe: &Value, case: &Value, results: &Value, host: &WebGlHost) -> Found {
    let name = case["name"].as_str().unwrap();
    let mut found = Found::default();
    let mut page = open(probe, case, results, host);
    if let Err(error) = swb_automation::run_steps_within(&mut page, &steps(case), CASE_TIME) {
        found
            .failures
            .push(format!("{name}: a step failed: {error}"));
        return found;
    }
    let mut seen = Vec::new();
    for (row, result) in results["results"].as_array().unwrap().iter().enumerate() {
        let label = result["label"].as_str().unwrap();
        match result["kind"].as_str().unwrap() {
            "js" => {
                let got = game_answer(&mut page, label);
                if label == "__snaps" {
                    compare_snaps(name, &got, &result["value"], &mut seen, &mut found);
                } else {
                    let place = format!("#{row}");
                    compare_values(name, &place, &got, &result["value"], &mut seen, &mut found);
                }
            }
            "boxes" => compare_box(name, row, &mut page, result, &mut found),
            "pixels" => compare_pixels(name, row, &mut page, result, &mut found),
            other => found
                .failures
                .push(format!("{name} #{row}: row kind {other}")),
        }
    }
    for error in console_errors(&page) {
        found
            .failures
            .push(format!("{name}: console error {error}"));
    }
    for (i, departure) in DEPARTURES.iter().enumerate() {
        if departure.0 == name && !seen.contains(&i) {
            found.failures.push(format!(
                "{name} {} {}: equals Chromium now; remove the departure",
                departure.1, departure.2
            ));
        }
    }
    found
}

#[test]
fn the_voxel_game_matches_chromium_on_llvmpipe() {
    compare_file("voxel-game", PROBE, ANSWERS);
}

/// The cases with the real pointer lock (the init script's `__realLock`): the lock on a click, the
/// motion of the camera, the end of the lock by the page and by Escape, the lock again.
#[test]
fn the_voxel_game_with_the_pointer_lock_matches_chromium_on_llvmpipe() {
    compare_file("voxel-lock", LOCK_PROBE, LOCK_ANSWERS);
}

/// Runs the cases of the probe file `file` and compares them with Chromium's `answers`.
fn compare_file(name: &str, file: &str, answers: &str) {
    let probe: Value =
        serde_json::from_str(&std::fs::read_to_string(repo_root().join(file)).unwrap()).unwrap();
    // The probe tool writes Python's `NaN` (the daylight before the first frame); the page's JSON
    // has `null` there.
    let answers = answers
        .replace(":NaN", ":null")
        .replace(",NaN", ",null")
        .replace("[NaN", "[null");
    let answers: Value = serde_json::from_str(&answers).unwrap();
    let only: Option<Vec<String>> = std::env::var("SWB_VOXEL_CASES")
        .ok()
        .map(|list| list.split(',').map(str::to_owned).collect());
    let report = std::env::var_os("SWB_VOXEL_REPORT").is_some();
    let cases: Vec<(&Value, &Value)> = answers["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| {
            only.as_ref()
                .is_none_or(|o| o.iter().any(|n| a["name"] == *n))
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
    assert!(!cases.is_empty(), "no case to run");
    // One GPU process for all pages, as in the browser.
    let host = WebGlHost::new(GpuHost::for_tests(None, TEST_DEADLINE));
    let workers = std::env::var("SWB_VOXEL_WORKERS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(2, |n| n.get().min(4)));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let outcomes = std::sync::Mutex::new(Vec::new());
    let started = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            std::thread::Builder::new()
                .stack_size(16 << 20)
                .spawn_scoped(scope, || {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let Some(&(case, results)) = cases.get(i) else {
                            break;
                        };
                        let begun = Instant::now();
                        let found = run_case(&probe, case, results, &host);
                        eprintln!(
                            "{}: {:.1} s",
                            case["name"].as_str().unwrap(),
                            begun.elapsed().as_secs_f64()
                        );
                        outcomes.lock().unwrap().push((i, found));
                    }
                })
                .unwrap();
        }
    });
    let mut outcomes = outcomes.into_inner().unwrap();
    outcomes.sort_by_key(|(i, _)| *i);
    let mut failures = Vec::new();
    for (_, found) in &outcomes {
        if report {
            for line in &found.report {
                eprintln!("{line}");
            }
        }
        failures.extend(found.failures.iter().cloned());
    }
    eprintln!(
        "{name}: {} cases, {} differences, wall time {:.0} s on {workers} threads",
        outcomes.len(),
        failures.len(),
        started.elapsed().as_secs_f64()
    );
    if report {
        for failure in &failures {
            eprintln!("DIFFERS {failure}");
        }
        return;
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
