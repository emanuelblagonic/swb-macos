//! `new FontFace()` and `document.fonts` with the faces of scripts (M26 step 4, ADR 0051
//! section 13) against Chromium 148.
//!
//! `tools/probes/font-faces.json` has 13 cases; each page runs a scenario at load and writes
//! lines to `L`, and a `js` query reads them after the scenario ended. The fonts are
//! `fixtures/fonts/DejaVuSans.ttf` served by the case server (`dv.ttf`; a buffer is
//! `fetch('dv.ttf')`):
//!
//! - `constructor-errors`, `descriptors`, `sources`: the arguments, the parsing of every
//!   descriptor and its text when it is read, the setters and their errors, the sources.
//! - `load-url`, `load-buffer`, `events`: loads of URLs and buffers, the states, the promises,
//!   the events and their order.
//! - `set-members`, `set-check-load`: `setlike`, rule faces in the set, `check()`, `load()`.
//! - `text-uses-face`, `frames-and-base`, `hostile-small`: what text uses, the base URL and
//!   frames, many faces.
//! - `rule-composite`, `descriptor-rows`: faces of rules with a missing and an initial
//!   descriptor are one composite font; the rows of the unit tests of `swb_style`.
//!
//! The answers are `tests/data/font-faces.json` (`swbtools probe --json --compact`, three
//! equal runs).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::media_probe::{Cases, Departure, fuzzy_runner, run_named};
use serde_json::json;

const PROBE: &str = "tools/probes/font-faces.json";
const ANSWERS: &str = include_str!("data/font-faces.json");

/// Why a row differs, and what swb answers. The pointer is the index of the line of the case.
fn departures() -> Vec<Departure> {
    let mut out = Vec::new();
    let mut line = |case: &'static str, index: usize, swb: &str| {
        out.push(Departure::new(case, 0, &format!("/{index}"), json!(swb)));
    };

    // Two departures that the probe file does not show as a row: `url(` without `)` as a
    // source gives the status `error` in swb (Chromium 148 takes an empty URL: `unloaded`);
    // the parent of the prototype of the set's iterators is `%IteratorPrototype%` in swb (in
    // Chromium 148 it is another object).
    //
    // `FontFaceSet` is a global of swb. Chromium 148 has the interface without an interface
    // object (`typeof FontFaceSet` is `undefined`); the binding generator has no
    // `[LegacyNoInterfaceObject]`.
    line("constructor-errors", 35, "set ctor: function");

    // `calc()` in a descriptor: Chromium reads back the value that it computed
    // (`calc(300)`); swb keeps the text of the page. A sign (`+500`) stays too, and
    // `oblique 1turn`, a `calc()` stretch and a variation setting without a value are
    // not parsed (the parsers of the rules do not take them).
    line(
        "descriptors",
        23,
        "ctor weight \"calc(100 + 200)\": calc(100 + 200)",
    );
    line(
        "descriptors",
        24,
        "ctor weight \"calc(10*50)\": calc(10*50)",
    );
    line("descriptors", 28, "ctor weight \"+500\": +500");
    line("descriptors", 38, "ctor style \"oblique 1turn\": normal");
    line(
        "descriptors",
        51,
        "ctor stretch \"calc(10% + 50%)\": normal",
    );
    line(
        "descriptors",
        102,
        "ctor variationSettings \"\\\"wght\\\"\": normal",
    );
    line(
        "descriptors",
        121,
        "ctor ascentOverride \"calc(10% + 5%)\": calc(10% + 5%)",
    );
    line(
        "descriptors",
        135,
        "ctor sizeAdjust \"calc(10%*5)\": calc(10%*5)",
    );

    // The object of the face of a rule stays the same when the sheets change; Chromium
    // makes new objects.
    line("set-members", 38, "css back true true");

    // The set of a frame takes no face that a script of another document made (swb keeps
    // the faces in the engine of their document), and a face of a frame that went away has
    // lost its state: `error`. Chromium keeps both.
    line("frames-and-base", 4, "add foreign: [true,1,false]");
    line("frames-and-base", 5, "add main to frame: [true,1,false]");
    line("frames-and-base", 6, "removed G error");
    out
}

fn passes(name: &str) {
    let failures = run_named(
        PROBE,
        ANSWERS,
        &Cases::Only(&[name]),
        departures(),
        fuzzy_runner(PROBE),
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn constructor_errors_are_chromiums() {
    passes("constructor-errors");
}

#[test]
fn descriptors_are_chromiums() {
    passes("descriptors");
}

#[test]
fn sources_are_chromiums() {
    passes("sources");
}

#[test]
fn loads_of_urls_are_chromiums() {
    passes("load-url");
}

#[test]
fn loads_of_buffers_are_chromiums() {
    passes("load-buffer");
}

#[test]
fn events_are_chromiums() {
    passes("events");
}

#[test]
fn the_set_is_chromiums() {
    passes("set-members");
}

#[test]
fn check_and_load_of_the_set_are_chromiums() {
    passes("set-check-load");
}

#[test]
fn text_uses_the_faces_as_in_chromium() {
    passes("text-uses-face");
}

#[test]
fn frames_and_the_base_url_are_chromiums() {
    passes("frames-and-base");
}

#[test]
fn many_faces_are_handled_as_in_chromium() {
    passes("hostile-small");
}

#[test]
fn faces_of_rules_with_an_initial_descriptor_are_one_composite_font() {
    passes("rule-composite");
}

#[test]
fn descriptor_rows_are_chromiums() {
    passes("descriptor-rows");
}

/// The departures are complete: `m26_exit.rs` pins this number to the map of its item.
#[test]
fn the_departures_have_the_size_of_the_map() {
    assert_eq!(departures().len(), 13, "the rows of `departures()`");
}
