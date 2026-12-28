//! Customized built-in elements, `ElementInternals`, form-associated custom elements and
//! `:state()` (M26 step 5, ADR 0035 amendment) against Chromium 148.
//!
//! `tools/probes/dom-custom-built-ins.json`: each case is a page that runs its rows at load
//! (`L`, a list of `label: value` lines) and a `js` query that reads them. The answers are
//! `tests/data/dom-custom-built-ins.json` (`swbtools probe --json --compact`, three equal
//! runs). The first two pages come from the fork's `dom_members/customized_built_ins.html` and
//! `element_internals.html` (the fork's `.txt` files, Chrome 159 on macOS, are not kept).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::media_probe::{Cases, Departure, fuzzy_runner, run_named};
use serde_json::json;

const PROBE: &str = "tools/probes/dom-custom-built-ins.json";
const ANSWERS: &str = include_str!("data/dom-custom-built-ins.json");

/// Why a row differs, and what swb answers. The row is the list of lines of the case, and
/// the pointer is the index of the line.
fn departures() -> Vec<Departure> {
    let mut out = Vec::new();
    let mut line = |case: &'static str, index: usize, swb: &str| {
        out.push(Departure::new(case, 0, &format!("/{index}"), json!(swb)));
    };

    // swb has no `HTMLFencedFrameElement` and no `HTMLGeolocationElement` (both are
    // experiments of Chromium), so `define()` refuses these names like any unknown name.
    line(
        "define-extends",
        156,
        "fencedframe HTMLUnknownElement NotSupportedError: \"fencedframe\" is an HTMLUnknownElement",
    );
    line(
        "define-extends",
        158,
        "geolocation HTMLUnknownElement NotSupportedError: \"geolocation\" is an HTMLUnknownElement",
    );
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
fn customized_built_in_elements_are_chromiums() {
    passes("customized-built-ins");
}

#[test]
fn element_internals_are_chromiums() {
    passes("element-internals");
}

#[test]
fn form_associated_elements_submit_as_in_chromium() {
    passes("submit-log");
}

#[test]
fn form_callbacks_follow_forms_and_fieldsets_as_in_chromium() {
    passes("form-callbacks");
}

#[test]
fn the_state_pseudo_class_is_chromiums() {
    passes("state-selector");
}

#[test]
fn the_elements_that_define_can_extend_are_chromiums() {
    passes("define-extends");
}

#[test]
fn is_values_are_chromiums() {
    passes("is-values");
}

#[test]
fn internals_move_with_their_element_between_documents() {
    passes("moved-internals");
}

/// The departures are complete: `m26_exit.rs` pins this number to the map of its item.
#[test]
fn the_departures_have_the_size_of_the_map() {
    assert_eq!(departures().len(), 2, "the rows of `departures()`");
}
