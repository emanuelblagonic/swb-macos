//! The small DOM gaps of M9 feature 1: `ShadowRoot`, the qualified name of
//! a parsed `xmlns` attribute, `document.domain` and `originAgentCluster`,
//! `navigator.plugins` and `mimeTypes`, `window.postMessage()` to the own
//! window, and `:focus-visible` after a pointer click and a script `focus()`.
//!
//! The cases of the Chromium probe `tools/probes/web-small-gaps.json` run
//! here with the same input steps (`swb_automation::run_steps`), and the
//! values of their queries are the ones that Chromium 148 gave
//! (`tests/data/web-small-gaps.json`: `just probe --json
//! tools/probes/web-small-gaps.json`, three equal runs). A case whose name
//! ends in `-http` loads from `http://127.0.0.1:8000/` (the probe's
//! server), the other cases from a `file:` URL, as the probe does; a fake
//! fetcher serves the page, so no test touches the network.
//! [`SWB_VALUES`] lists the queries where swb departs from Chromium on
//! purpose.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;
use common::{OnePage, on_page_thread, open_script_page, run_probe_file};

use std::sync::Arc;

use serde_json::Value;
use swb_engine::{Page, Size, Url};

/// The values where swb departs from Chromium on purpose: (case, query
/// index, swb's value as JSON, why).
const SWB_VALUES: &[(&str, usize, &str, &str)] = &[
    (
        "shadow-root-interface",
        7,
        r#""activeElement,adoptedStyleSheets,clonable,constructor,delegatesFocus,elementFromPoint,elementsFromPoint,fullscreenElement,getAnimations,getHTML,host,innerHTML,mode,onslotchange,pointerLockElement,serializable,setHTMLUnsafe,slotAssignment,styleSheets""#,
        "`ShadowRoot` lacks the members that ADR 0036 section 9 leaves out of M10 (`fullscreenElement` came with M15 step 5, `pointerLockElement` with M23 step 7a, `getHTML` and `setHTMLUnsafe` with M26 step 6; still missing: `customElementRegistry`, `getSelection`, `pictureInPictureElement`, `setHTML`)",
    ),
    (
        "navigator-plugins",
        11,
        r#""constructor""#,
        "Plugin is the interface object only: the plugin list is always empty, so no instance exists",
    ),
    (
        "navigator-plugins",
        12,
        r#""constructor""#,
        "MimeType is the interface object only: the list is always empty, so no instance exists",
    ),
];

/// The page of a probe case.
fn open(case: &Value) -> Page {
    let url = if case["name"].as_str().unwrap().ends_with("-http") {
        "http://127.0.0.1:8000/case.html"
    } else {
        "file:///case.html"
    };
    let fetcher = OnePage {
        url,
        html: case["html"].as_str().unwrap().to_owned(),
    };
    open_script_page(
        Arc::new(fetcher),
        Url::parse(url).unwrap(),
        Size::new(800.0, 600.0),
    )
}

/// Runs the cases of the probe file against Chromium's values.
#[test]
fn probe_cases() {
    on_page_thread(|| {
        let failures = run_probe_file("web-small-gaps", open, |name, index, chromium| {
            SWB_VALUES
                .iter()
                .find(|v| v.0 == name && v.1 == index)
                .map_or_else(|| chromium.clone(), |v| serde_json::from_str(v.2).unwrap())
        });
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}
