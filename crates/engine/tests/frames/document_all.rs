//! `document.all` across the documents of a runtime (M20 step 6c, ADR 0028
//! "`document.all` notes"): every query of the case of
//! `tools/probes/document-all-frames.json` with Chromium's values
//! (`tests/data/document-all-frames.json`: three equal runs of `swbtools probe
//! --json --compact`): the collection of a frame's document, its realm and its
//! `[[IsHTMLDDA]]` behavior, a call with another realm's `this`, an element that
//! moves between documents, and a frame that leaves the tree. A departure has a
//! row with its reason.

use super::open;
use crate::common::{evaluate_json as evaluate, on_page_thread};
use serde_json::Value as Json;

/// A query where swb departs on purpose: (case, query index, swb's value, why).
const DEPARTURES: &[(&str, usize, &str, &str)] = &[];

fn probe() -> Json {
    serde_json::from_str(include_str!(
        "../../../../tools/probes/document-all-frames.json"
    ))
    .unwrap()
}

fn chromium() -> Json {
    serde_json::from_str(include_str!("../data/document-all-frames.json")).unwrap()
}

/// Runs the queries of a case in a page with JavaScript on and returns the differences.
fn run_case(name: &str) -> Vec<String> {
    let probe = probe();
    let case = probe["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no case {name}"));
    let html = case["html"].as_str().unwrap();
    let data = chromium();
    let results = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no Chromium values for {name}"))["results"]
        .as_array()
        .unwrap()
        .clone();
    let (mut page, _sim) = open(html, &[], true);
    let mut failures = Vec::new();
    for (index, result) in results.iter().enumerate() {
        let source = result["label"].as_str().unwrap();
        let got = evaluate(&mut page, source);
        let want = match DEPARTURES.iter().find(|d| d.0 == name && d.1 == index) {
            Some(d) => serde_json::from_str(d.2).unwrap_or_else(|_| Json::String(d.2.to_owned())),
            None => result["value"].clone(),
        };
        if got != want {
            failures.push(format!(
                "{name} #{index}: {source}\n  expected: {want}\n  actual:   {got}"
            ));
        }
    }
    failures
}

#[test]
fn the_collection_of_a_frame_has_the_realm_and_the_slot_chromium_gives() {
    on_page_thread(|| {
        let failures = run_case("frames-01");
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}
