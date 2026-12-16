//! M20 steps 2 and 3a for the `YouTube` watch page with JavaScript on: the local fixture
//! `fixtures/js/youtube-watch` (git-ignored; set `SWB_JS_FIXTURES` to the directory
//! `fixtures/js` of another checkout), with the page clock fixed at the `captured` time
//! of the fixture. The test skips when the fixture is missing.
//!
//! Before step 2 the page's `ShadyDOM` polyfill (`webcomponents-sd.js`) threw at the
//! missing `CDATASection` ("Cannot read properties of undefined (reading
//! 'prototype')"), and `YouTube`'s app did not start: the page kept its server-rendered
//! skeleton. The test checks that the app starts (the DOM has what its templates make)
//! and that no script error is about the polyfill.
//!
//! Until step 3a the page's script heap passed the limit of 256 MiB during the load: the
//! runtime was dropped ("terminated: the heap limit was exceeded"), after two
//! `RangeError: Array buffer allocation failed` of `new Uint8Array(4096)` that the limit
//! caused (the 90 % rule of ADR 0028: the page allocates a 4 KiB buffer with the heap
//! full). With one key index per key list and a limit of 512 MiB the heap stays below
//! the limit, so the page logs no error or warning at all.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::console::console_problems;
use common::{
    Recording, fixture, load_at_capture, load_at_capture_with, on_page_thread, repo_root, value,
};
use serde_json::Value;
use swb_automation::run_steps;
use swb_engine::Page;
use swb_net::ReplayFetcher;

/// The bound of the script heap in these tests: 460 MiB. The limit is 512 MiB, and the
/// page's allocations fail at 90 % of it (460.8 MiB, ADR 0028 section 16); the bound is the
/// whole MiB below that mark.
const HEAP_BOUND: usize = 460 << 20;

/// The peak of the page's script heap over the samples of a test.
#[derive(Default)]
struct HeapPeak(usize);

impl HeapPeak {
    /// Samples the heap and returns its size.
    fn sample(&mut self, page: &Page) -> usize {
        let size = page.script_heap_size().unwrap();
        self.0 = self.0.max(size);
        size
    }

    /// Runs `slices` slices of page time of `slice` each, sampling the heap after each.
    fn run(&mut self, page: &mut Page, slices: u32, slice: Duration) {
        for _ in 0..slices {
            page.run_event_loop(slice, Duration::from_secs(60));
            self.sample(page);
        }
    }

    /// The settle of `compare --js` (1.5 s of page time), in slices to sample the heap.
    fn settle(&mut self, page: &mut Page) {
        self.run(page, 30, Duration::from_millis(50));
    }

    /// Asserts that the runtime is alive and the peak is below [`HEAP_BOUND`].
    fn assert_within_bound(&self, page: &Page) {
        assert!(page.has_script_runtime(), "the page's runtime was dropped");
        assert!(
            self.0 < HEAP_BOUND,
            "the heap peaked at {} MiB",
            self.0 >> 20
        );
    }
}

/// The JSON record of the comments (numbers only): the page's scroll and height, the counts
/// of the elements that the comments and the related list make, the boxes of `ytd-comments`,
/// of its header and of the first three comment threads with their parts. The same text ran
/// in Chromium (`swbtools replay youtube-watch --steps ... --record`).
const RECORD: &str = r"(() => {
  const r = (e) => {
    if (!e) return null;
    const b = e.getBoundingClientRect();
    return [Math.round(b.x * 100) / 100, Math.round(b.y * 100) / 100, Math.round(b.width * 100) / 100, Math.round(b.height * 100) / 100];
  };
  const q = (s) => document.querySelectorAll(s).length;
  const threads = [...document.querySelectorAll('ytd-comments ytd-comment-thread-renderer')];
  const first = threads.slice(0, 3);
  const sel = ['#author-thumbnail', '#header-author', '#content-text', '#expander', '#action-buttons', '#replies'];
  return {
    scrollY: Math.round(window.scrollY),
    docHeight: document.documentElement.scrollHeight,
    counts: {
      threads: threads.length,
      comments: q('ytd-comments ytd-comment-view-model'),
      headers: q('ytd-comments-header-renderer'),
      sortMenus: q('ytd-comments yt-sort-filter-sub-menu-renderer'),
      relatedLockups: q('ytd-watch-next-secondary-results-renderer yt-lockup-view-model'),
      elements: q('*'),
    },
    comments: r(document.querySelector('ytd-comments')),
    header: r(document.querySelector('ytd-comments-header-renderer')),
    threadBoxes: first.map(r),
    parts: first.map((t) => sel.map((s) => r(t.querySelector(s)))),
  };
})()";

/// The JSON record of the consent dialog (`ytd-consent-bump-v2-lightbox`, works item 1 of
/// M20): whether the element is in the DOM, whether its dialog and its "Reject all" button
/// show (a box with an area, not `visibility: hidden`), the dialog's box and `display`, and
/// the number of open overlay backdrops.
const CONSENT: &str = r#"(() => {
  const l = document.querySelector('ytd-consent-bump-v2-lightbox');
  const d = l && l.querySelector('tp-yt-paper-dialog');
  const b = l && l.querySelector('button[aria-label^="Reject the use"]');
  const shown = (e) => {
    if (!e || !e.isConnected) return false;
    const r = e.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden';
  };
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height].map((v) => Math.round(v * 100) / 100); };
  return { lightbox: !!l, connected: !!(l && l.isConnected), dialog: shown(d), button: shown(b), dialogBox: box(d), display: d ? getComputedStyle(d).display : null, backdrop: document.querySelectorAll('tp-yt-iron-overlay-backdrop[opened]').length };
})()"#;

/// Chromium's [`CONSENT`] records after the load and after the group "reject consent"
/// (`swbtools replay youtube-watch --steps <that group> --record <CONSENT>`; three equal
/// runs, 2026-12-15, M20 step 8): the dialog shows at the load over a backdrop, and "Reject
/// all" hides it (`display: none`); the page keeps the element in its DOM.
const CONSENT_CHROMIUM: &str = r#"[
  {"lightbox": true, "connected": true, "dialog": true, "button": true,
   "dialogBox": [290, 0, 700, 800], "display": "flex", "backdrop": 1},
  {"lightbox": true, "connected": true, "dialog": false, "button": false,
   "dialogBox": [0, 0, 0, 0], "display": "none", "backdrop": 0}
]"#;

/// Asserts that the [`CONSENT`] record `got` equals Chromium's `want` (numbers within 0.05
/// px).
fn assert_consent(label: &str, got: &Value, want: &Value) {
    let mut diffs = Vec::new();
    diff_records(&format!("consent, {label}"), "", got, want, &mut diffs);
    assert!(diffs.is_empty(), "{diffs:#?}");
}

/// The step groups of `tools/probes/youtube-capture-steps.json` with these names, in the
/// order of `names`.
fn capture_groups(names: &[&str]) -> Vec<Vec<Value>> {
    let text = std::fs::read_to_string(repo_root().join("tools/probes/youtube-capture-steps.json"))
        .unwrap();
    let all: Vec<Value> = serde_json::from_str(&text).unwrap();
    names
        .iter()
        .map(|name| {
            let group = all.iter().find(|g| g["name"] == *name).unwrap();
            group["steps"].as_array().unwrap().clone()
        })
        .collect()
}

/// The numbers in `value`, in order (arrays and objects are walked; objects by key).
fn flatten(value: &Value, out: &mut Vec<f64>) {
    match value {
        Value::Number(n) => out.push(n.as_f64().unwrap()),
        Value::Array(items) => items.iter().for_each(|item| flatten(item, out)),
        Value::Object(map) => map.values().for_each(|item| flatten(item, out)),
        _ => {}
    }
}

/// Checks a record of swb against Chromium's: the counts (the number of elements within 100:
/// the player's elements that swb lacks, 36 at the load, and the consent dialog's, which
/// Chromium's page keeps in its DOM for a while after "Reject all"), and every box within
/// 0.05 px. A key that Chromium's record lacks is not checked.
fn assert_record(label: &str, got: &Value, want: &Value) {
    for (key, expected) in want.as_object().unwrap() {
        if key == "counts" {
            for (name, count) in expected.as_object().unwrap() {
                let (g, w) = (got[key][name].as_i64().unwrap(), count.as_i64().unwrap());
                if name == "elements" {
                    assert!((g - w).abs() <= 100, "{label}: {name} {g}, Chromium {w}");
                } else {
                    assert_eq!(g, w, "{label}: {name}");
                }
            }
            continue;
        }
        let (mut g, mut w) = (Vec::new(), Vec::new());
        flatten(&got[key], &mut g);
        flatten(expected, &mut w);
        assert_eq!(g.len(), w.len(), "{label}: {key}: {got}");
        for (g, w) in g.iter().zip(&w) {
            assert!(
                (g - w).abs() <= 0.05,
                "{label}: {key}: swb {}, Chromium {expected}",
                got[key]
            );
        }
    }
}

/// M20 step 6a. The comments (`ytd-comments`) load with the page, as in Chromium (the `POST
/// youtubei/v1/next` whose body has a time stamp is found in the fixture by its body without
/// `adSignalsInfo`), and after the steps of the capture (consent, the description open and
/// closed, the wheel to the comments, back to the top) the boxes are Chromium's: 20 comments
/// at the load, 32 and the longer related list after the scroll to the bottom. The numbers
/// are Chromium's, from `swbtools replay youtube-watch` with the same steps and `RECORD`
/// (`tests/data/youtube-watch-comments.json`: numbers only). The consent dialog shows at the
/// load and "Reject all" hides it, as in Chromium ([`CONSENT_CHROMIUM`], M20 step 8). Also
/// the heap of the page's scripts with the comments, at its peak and at the end, against the
/// limit and its 90 % mark (ADR 0028).
#[test]
fn the_comments_load_and_match_chromium_through_the_scroll() {
    let Some(dir) = fixture("youtube-watch") else {
        eprintln!("skipped: fixtures/js/youtube-watch is missing");
        return;
    };
    on_page_thread(move || {
        let expected: Value =
            serde_json::from_str(include_str!("data/youtube-watch-comments.json")).unwrap();
        let fetcher = Arc::new(Recording::new(ReplayFetcher::load(&dir).unwrap()));
        let mut page = load_at_capture_with(&dir, Duration::ZERO, fetcher.clone());
        let mut peak = HeapPeak::default();
        peak.settle(&mut page);
        assert_record("load", &value(&mut page, RECORD), &expected["load"]);
        let consent: Value = serde_json::from_str(CONSENT_CHROMIUM).unwrap();
        assert_consent("load", &value(&mut page, CONSENT), &consent[0]);
        let names = [
            "reject consent",
            "description open",
            "description close",
            "scroll to the comments",
            "scroll to the top",
        ];
        for (name, steps) in names.iter().zip(capture_groups(&names)) {
            run_steps(&mut page, &steps).unwrap();
            peak.sample(&page);
            assert_record(name, &value(&mut page, RECORD), &expected[*name]);
            if *name == "reject consent" {
                assert_consent(name, &value(&mut page, CONSENT), &consent[1]);
            }
        }
        let heap = page.script_heap_size().unwrap();
        eprintln!(
            "script heap at the end {} MiB, peak {} MiB",
            heap >> 20,
            peak.0 >> 20
        );
        peak.assert_within_bound(&page);
        // Both `next` requests (the comments, the related list) found their entries.
        assert_eq!(
            fetcher
                .missing()
                .iter()
                .filter(|u| u.contains("/v1/next"))
                .count(),
            0
        );
        let next = fetcher
            .urls()
            .iter()
            .filter(|u| u.contains("/youtubei/v1/next"))
            .count();
        assert!(next >= 2, "{next} requests to next");
        assert_eq!(console_problems(&page), Vec::<String>::new());
    });
}

/// The parts of the records that are known to differ (the departures of this test): the
/// group, and the paths that start with one of the prefixes.
///
/// - "description close": the click on `#collapse` scrolls the page to 1504 px in Chromium
///   and centers the button (2044 px) in swb. There the related list's continuation is in
///   view, and swb loads it (the page is 5403 px high; Chromium's 3370 px until the wheel).
const DEPARTURES: &[(&str, &[&str])] = &[(
    "description close",
    &[
        ".docHeight",
        ".page.flexy",
        ".page.primary",
        ".page.secondary",
    ],
)];

/// Whether `path` of the record `label` is one of the [`DEPARTURES`].
fn skipped(label: &str, path: &str) -> bool {
    DEPARTURES
        .iter()
        .any(|(l, prefixes)| *l == label && prefixes.iter().any(|p| path.starts_with(p)))
}

/// Compares `got` with `want` (the record of `data/youtube-watch-interactions.js`): arrays
/// of equal length, numbers within 0.05 px, everything else equal. The differences go to
/// `diffs` as `label: path: swb X, Chromium Y`.
fn diff_records(label: &str, path: &str, got: &Value, want: &Value, diffs: &mut Vec<String>) {
    if skipped(label, path) {
        return;
    }
    match (got, want) {
        (Value::Object(g), Value::Object(w)) => {
            for (key, expected) in w {
                let sub = format!("{path}.{key}");
                diff_records(
                    label,
                    &sub,
                    g.get(key).unwrap_or(&Value::Null),
                    expected,
                    diffs,
                );
            }
        }
        (Value::Array(g), Value::Array(w)) if g.len() == w.len() => {
            for (i, (a, b)) in g.iter().zip(w).enumerate() {
                diff_records(label, &format!("{path}[{i}]"), a, b, diffs);
            }
        }
        (Value::Number(g), Value::Number(w)) => {
            let (g, w) = (g.as_f64().unwrap(), w.as_f64().unwrap());
            if (g - w).abs() > 0.05 {
                diffs.push(format!("{label}: {path}: swb {g}, Chromium {w}"));
            }
        }
        _ if got == want => {}
        _ => diffs.push(format!("{label}: {path}: swb {got}, Chromium {want}")),
    }
}

/// M20 step 6b. The interactions of the page against Chromium: the "More actions" menu, the
/// share dialog, the search suggestions, the guide drawer and the hover preview of a related
/// thumbnail, each as an open state and a close state (`data/youtube-watch-interactions-steps.json`:
/// the groups of `tools/probes/youtube-capture-steps.json`, with the five that open and close
/// split in two). After the load and after each group the record of
/// `data/youtube-watch-interactions.js` (the boxes of the popup, the dialog, the suggestion
/// list, the drawer and the preview, their counts, the focus, the page's boxes) equals
/// Chromium's (`data/youtube-watch-interactions.json`, made with
/// `swbtools replay youtube-watch --steps data/youtube-watch-interactions-steps.json
/// --record "$(cat data/youtube-watch-interactions.js)" --out ...`; three equal runs). Also the
/// script heap through the load, the groups and a minute without input, and the console.
#[test]
fn the_interactions_match_chromium_and_the_heap_stays_below_its_mark() {
    let Some(dir) = fixture("youtube-watch") else {
        eprintln!("skipped: fixtures/js/youtube-watch is missing");
        return;
    };
    on_page_thread(move || {
        let want: Vec<Value> =
            serde_json::from_str(include_str!("data/youtube-watch-interactions.json")).unwrap();
        let groups: Vec<Value> =
            serde_json::from_str(include_str!("data/youtube-watch-interactions-steps.json"))
                .unwrap();
        let record = include_str!("data/youtube-watch-interactions.js");
        assert_eq!(want.len(), groups.len() + 1);
        let fetcher = Arc::new(Recording::new(ReplayFetcher::load(&dir).unwrap()));
        let mut page = load_at_capture_with(&dir, Duration::ZERO, fetcher.clone());
        let mut peak = HeapPeak::default();
        peak.settle(&mut page);
        let mut diffs = Vec::new();
        let mut heaps = vec![HeapRow::new("load", peak.0, None)];
        let mut check = |page: &mut Page, name: &str, want: &Value| {
            let mut got = value(page, record);
            got["search"]["completeRequests"] = suggestion_requests(&fetcher).into();
            diff_records(name, "", &got, want, &mut diffs);
        };
        check(&mut page, "load", &want[0]);
        for (group, want) in groups.iter().zip(&want[1..]) {
            let name = group["name"].as_str().unwrap();
            run_steps(&mut page, group["steps"].as_array().unwrap()).unwrap();
            let size = peak.sample(&page);
            heaps.push(HeapRow::new(name, peak.0, Some(size)));
            check(&mut page, name, want);
        }
        // One minute of page time without input (the next test runs ten).
        peak.run(&mut page, 60, Duration::from_secs(1));
        let heap = page.script_heap_size().unwrap();
        heaps.push(HeapRow::new("1 minute", peak.0, Some(heap)));
        eprintln!(
            "script heap at the end {} MiB, peak {} MiB; (group, peak, size after) {heaps:?}",
            heap >> 20,
            peak.0 >> 20
        );
        assert_requests_have_entries(&fetcher);
        peak.assert_within_bound(&page);
        assert_eq!(diffs, Vec::<String>::new());
        assert_eq!(console_problems(&page), Vec::<String>::new());
    });
}

/// A row of the heap list that the interactions test prints: the group, the peak so far and
/// the heap size after the group (none for the load: the peak is its size), in MiB.
#[derive(Debug)]
#[allow(dead_code)] // Read through `Debug` only.
struct HeapRow(String, usize, Option<usize>);

impl HeapRow {
    fn new(group: &str, peak: usize, size_after: Option<usize>) -> Self {
        Self(group.to_owned(), peak >> 20, size_after.map(|s| s >> 20))
    }
}

/// The number of requests to `/complete/search` that the page sent. swb has no resource
/// timing entries for `fetch` and `XMLHttpRequest`, which Chromium's record counts for the
/// suggestions; the test counts the requests of its fetcher.
fn suggestion_requests(fetcher: &Recording) -> usize {
    fetcher
        .urls()
        .iter()
        .filter(|u| u.contains("/complete/search"))
        .count()
}

/// Asserts that the requests that the interactions send are all in the fixture (the menu's
/// items and the guide's entries, the share panel, the suggestions of the typed prefixes).
/// The ones that it lacks are the page's telemetry (`log_event`, `att/log`, `qoe`), the
/// consent save and the images of the suggestions, the avatar and one icon.
fn assert_requests_have_entries(fetcher: &Recording) {
    for url in fetcher.missing() {
        assert!(
            [
                "/youtubei/v1/guide",
                "get_share_panel",
                "/complete/search",
                "/v1/next"
            ]
            .iter()
            .all(|part| !url.contains(part)),
            "no entry for {url}"
        );
    }
}

/// M20 step 6b, works item 2: the page runs 10 minutes of page time without input (after the
/// load and its settle) and its script heap stays below 90 % of the limit (460.8 MiB of
/// 512 MiB, ADR 0028 section 16), with the runtime alive and no error in the console. The
/// same ten minutes after the interactions of the test above (measured once by hand): the
/// sampled peak was 439 MiB, 418 MiB at the end.
#[test]
fn the_heap_stays_below_its_mark_in_ten_minutes_without_input() {
    let Some(dir) = fixture("youtube-watch") else {
        eprintln!("skipped: fixtures/js/youtube-watch is missing");
        return;
    };
    on_page_thread(move || {
        let mut page = load_at_capture(&dir, Duration::ZERO);
        let mut peak = HeapPeak::default();
        peak.settle(&mut page);
        peak.run(&mut page, 600, Duration::from_secs(1));
        let heap = page.script_heap_size().unwrap();
        eprintln!(
            "script heap after 10 minutes {} MiB, peak {} MiB",
            heap >> 20,
            peak.0 >> 20
        );
        peak.assert_within_bound(&page);
        assert_eq!(console_problems(&page), Vec::<String>::new());
    });
}

#[test]
fn the_app_starts_after_the_load_and_the_console_has_no_error() {
    let Some(dir) = fixture("youtube-watch") else {
        eprintln!("skipped: fixtures/js/youtube-watch is missing");
        return;
    };
    on_page_thread(move || {
        let page = load_at_capture(&dir, Duration::from_millis(300));
        assert_eq!(console_problems(&page), Vec::<String>::new());
        assert!(page.has_script_runtime(), "the page's runtime was dropped");
        // The DOM has what only the app's templates make (the server-rendered skeleton
        // has none of these): the `css-build:shady` comments that the ShadyCSS templates
        // leave, the snippet of the description and the `is-empty` attribute of
        // `yt-formatted-string`.
        let dump = swb_dom::dump_tree(page.document().unwrap());
        for marker in ["css-build:shady", "id=\"snippet-text\"", "is-empty"] {
            assert!(dump.contains(marker), "the app did not render {marker}");
        }
    });
}

/// The player's fullscreen button (M21 step 1). `YouTube` requests fullscreen for the root
/// element (`document.documentElement`, so the page's own `fullscreen` attribute styles the
/// player to the whole viewport). Until M21 swb made the root an absolute box of width 0 with
/// `overflow: hidden` (the top-layer fix-up of `position` and the root's `overflow` rule for
/// fullscreen), and the page was empty. Chromium 148 (`swbtools replay youtube-watch` with
/// the steps below; the same case in small is `root-fullscreen` of
/// `tools/probes/fullscreen-api.json`): the fullscreen element is `HTML`, the root stays
/// `position: static` with `overflow: visible`, and `#movie_player` is 1280 x 800 at the
/// origin, as is every box of the chain from `ytd-app` to `#container`.
#[test]
fn the_player_goes_fullscreen_with_the_root_and_the_page_is_not_empty() {
    let Some(dir) = fixture("youtube-watch") else {
        eprintln!("skipped: fixtures/js/youtube-watch is missing");
        return;
    };
    on_page_thread(move || {
        let mut page = load_at_capture(&dir, Duration::from_millis(300));
        let consent = capture_groups(&["reject consent"]);
        run_steps(&mut page, &consent[0]).unwrap();
        let fullscreen = [
            serde_json::json!({"click": ".ytp-fullscreen-button"}),
            serde_json::json!({"wait": 1500}),
        ];
        run_steps(&mut page, &fullscreen).unwrap();
        let got = value(
            &mut page,
            r"(() => {
                const rect = (s) => { const r = document.querySelector(s).getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; };
                const root = getComputedStyle(document.documentElement);
                return {
                    element: document.fullscreenElement && document.fullscreenElement.tagName,
                    root: [root.position, root.overflow, root.width],
                    player: rect('#movie_player'),
                    app: rect('ytd-app'),
                    container: rect('ytd-player #container'),
                };
            })()",
        );
        let want = serde_json::json!({
            "element": "HTML",
            "root": ["static", "visible", "1280px"],
            "player": [0, 0, 1280, 800],
            "app": [0, 0, 1280, 800],
            "container": [0, 0, 1280, 800],
        });
        assert_eq!(got, want);
        // The viewport shows the player: its dark background, not the white canvas.
        let shot = page.screenshot(false).unwrap();
        let px = shot.pixel(640, 100).unwrap();
        assert!(
            px.red() < 100 && px.green() < 100 && px.blue() < 100,
            "the page is empty: ({}, {}, {})",
            px.red(),
            px.green(),
            px.blue()
        );
    });
}
