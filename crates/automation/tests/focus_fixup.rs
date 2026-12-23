//! The focus fixup rule and the function keys (M19 step 4a): the cases of the Chromium probes
//! `tools/probes/focus-fixup.json` (when a focused element that stops being focusable loses the
//! focus, and with which events) and `tools/probes/function-keys.json` (`key`, `code`, `keyCode`
//! and `which` of F1 to F12, Pause and the lock keys, and the events that they make), run here
//! with the same input steps (`swb_automation::run_steps`) in virtual time. The values of the
//! queries are the ones that Chromium 148 gave (`crates/engine/tests/data/focus-fixup.json` and
//! `function-keys.json`: `just probe --json FILE`, three equal runs).
//!
//! Two cases do not run. `ContextMenu` is not a key of swb: Chromium fires `contextmenu` for it
//! (a key that opens a menu, which the engine has none for). `key-f-prevent-default-held` holds F10
//! down twice: Chromium's second `keydown` has `repeat` true, swb's `keydown` step of a key that is
//! held sends none (the roadmap backlog, "Automation API and virtual time").

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use serde_json::Value;
use swb_engine::{ClockMode, Page, PageClock, Size, Url};

use common::{OnePage, answer, on_page_thread, repo_root};

/// The page of a probe case, in virtual time.
fn open(case: &Value) -> Page {
    let url = "file:///case.html";
    let fetcher = OnePage {
        url,
        html: case["html"].as_str().unwrap().to_owned(),
    };
    let config = swb_engine::PageConfig {
        fetcher: Arc::new(fetcher),
        notify: Arc::new(|| {}),
        network_threads: 2,
        scripts_allowed: true,
    };
    let mut page = Page::new(
        config,
        swb_engine::FontContext::for_tests(),
        Size::new(400.0, 300.0),
        1.0,
    );
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.navigate(Url::parse(url).unwrap());
    assert!(page.wait_until_loaded(std::time::Duration::from_secs(30)));
    page
}

/// Runs the cases of the probe file `name` against the answers; the failures.
fn failures(name: &str, answers: &str, skip: &[&str]) -> Vec<String> {
    let probe: Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join(format!("tools/probes/{name}.json"))).unwrap(),
    )
    .unwrap();
    let answers: Value = serde_json::from_str(answers).unwrap();
    let mut failures = Vec::new();
    for case in probe["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        if skip.contains(&name) {
            continue;
        }
        let results = answers["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == name)
            .unwrap_or_else(|| panic!("no answers for {name}"));
        let mut page = open(case);
        let steps = case["steps"].as_array().cloned().unwrap_or_default();
        if let Err(error) = swb_automation::run_steps(&mut page, &steps) {
            failures.push(format!("{name}: {error}"));
            continue;
        }
        for result in results["results"].as_array().unwrap() {
            let label = result["label"].as_str().unwrap();
            let got = answer(&mut page, label);
            if got != result["value"] {
                failures.push(format!(
                    "{name}: {label}\n  Chromium: {}\n  swb:      {got}",
                    result["value"]
                ));
            }
        }
    }
    failures
}

#[test]
fn the_focus_fixup_rule_runs_as_chromium_runs_it() {
    on_page_thread(|| {
        let failures = failures(
            "focus-fixup",
            include_str!("../../engine/tests/data/focus-fixup.json"),
            &[],
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

#[test]
fn the_function_keys_make_the_events_of_chromium() {
    on_page_thread(|| {
        let failures = failures(
            "function-keys",
            include_str!("../../engine/tests/data/function-keys.json"),
            &["key-contextmenu", "key-f-prevent-default-held"],
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// A page whose script moves the focus 100,000 times and hides the element each time stays
/// responsive: the fixup rule runs once per rendering update, not once per change.
#[test]
fn many_focus_changes_end_in_time() {
    on_page_thread(|| {
        let case = serde_json::json!({
            "html": "<!DOCTYPE html><body><div id=host></div><script>\
                var blurs = 0; document.addEventListener('blur', function () { blurs++; }, true);\
                function run() { var host = document.getElementById('host'); \
                for (var i = 0; i < 100000; i++) { \
                host.innerHTML = '<button id=b>b</button>'; \
                var b = document.getElementById('b'); b.focus(); b.style.display = 'none'; \
                if (i % 1000 === 0) void b.offsetWidth; } \
                return document.activeElement.nodeName; }\
                </script>"
        });
        let mut page = open(&case);
        let started = std::time::Instant::now();
        let first = answer(&mut page, "run()");
        // The task limit may end the loop, also before the last button is hidden: either way the
        // page answers and the focus rule holds.
        assert!(first.is_string(), "{first}");
        let after = answer(
            &mut page,
            "(async () => { const b = document.getElementById('b'); \
             if (b) b.style.display = 'none'; \
             await new Promise(r => requestAnimationFrame(() => r())); \
             await new Promise(r => requestAnimationFrame(() => r())); \
             return document.activeElement.nodeName; })()",
        );
        assert_eq!(after, "BODY", "{first}");
        assert!(started.elapsed() < std::time::Duration::from_secs(40));
    });
}
