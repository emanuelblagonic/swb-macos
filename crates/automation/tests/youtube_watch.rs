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

use common::{
    Recording, fixture, load_at_capture, load_at_capture_with, on_page_thread, repo_root, value,
};
use serde_json::Value;
use swb_automation::run_steps;
use swb_engine::{ConsoleLevel, Page};
use swb_net::ReplayFetcher;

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
/// (`tests/data/youtube-watch-comments.json`: numbers only). Also the heap of the page's
/// scripts with the comments, at its peak and at the end, against the limit and its 90 %
/// mark (ADR 0028).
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
        let mut peak = 0;
        let mut sample = |page: &Page| peak = peak.max(page.script_heap_size().unwrap());
        // The settle of `compare --js` (1.5 s of page time), in slices to sample the heap.
        for _ in 0..30 {
            page.run_event_loop(Duration::from_millis(50), Duration::from_secs(60));
            sample(&page);
        }
        assert_record("load", &value(&mut page, RECORD), &expected["load"]);
        let names = [
            "reject consent",
            "description open",
            "description close",
            "scroll to the comments",
            "scroll to the top",
        ];
        for (name, steps) in names.iter().zip(capture_groups(&names)) {
            run_steps(&mut page, &steps).unwrap();
            sample(&page);
            assert_record(name, &value(&mut page, RECORD), &expected[*name]);
        }
        let heap = page.script_heap_size().unwrap();
        eprintln!(
            "script heap at the end {} MiB, peak {} MiB",
            heap >> 20,
            peak >> 20
        );
        assert!(page.has_script_runtime(), "the page's runtime was dropped");
        // The limit is 512 MiB; at 90 % of it (460.8 MiB) the page's allocations fail.
        assert!(peak < 460 << 20, "the heap peaked at {} MiB", peak >> 20);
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
        let problems: Vec<String> = page
            .console_messages()
            .into_iter()
            .filter(|m| matches!(m.level, ConsoleLevel::Error | ConsoleLevel::Warn))
            .map(|m| m.text)
            .collect();
        assert_eq!(problems, Vec::<String>::new());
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
        let problems: Vec<String> = page
            .console_messages()
            .into_iter()
            .filter(|m| matches!(m.level, ConsoleLevel::Error | ConsoleLevel::Warn))
            .map(|m| m.text)
            .collect();
        assert_eq!(problems, Vec::<String>::new());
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
