//! `valueAsNumber`, `valueAsDate`, `stepUp()` and `stepDown()` of `input`, and `command`,
//! `commandfor`, `commandForElement` and `CommandEvent` of `button` (M26 step 5b, ADR 0013
//! and ADR 0037 amendments) against Chromium 148.
//!
//! `tools/probes/dom-control-members.json`: each case is a page that runs its rows at load
//! (`L`, a list of `label: value` lines; the event cases wait for their tasks) and a `js`
//! query that reads them. The answers are `tests/data/dom-control-members.json`
//! (`swbtools probe --json --compact`, three equal runs). The pages of the number cases and
//! of `command-members` and `command-activation` come from the fork's
//! `dom_members/control_numbers.html` and `commands.html` (Chrome 159 on macOS; the fork's
//! `.txt` files are not kept).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::media_probe::{Cases, Departure, fuzzy_runner, run_named};
use serde_json::json;

const PROBE: &str = "tools/probes/dom-control-members.json";
const ANSWERS: &str = include_str!("data/dom-control-members.json");

/// Why a row differs, and what swb answers. The row is the list of lines of the case, and
/// the pointer is the index of the line.
fn departures() -> Vec<Departure> {
    let mut out = Vec::new();
    let mut line = |case: &'static str, index: usize, swb: &str| {
        out.push(Departure::new(case, 0, &format!("/{index}"), json!(swb)));
    };

    // Chromium stores the type of a button when an attribute changes: after a script removes
    // `command` or `commandfor`, the type stays `button`. swb reads the attributes at each call
    // (`html/command.rs`), so the type goes back to `submit` with the attribute.
    line(
        "button-type",
        14,
        "<button command=close>: [\"submit\",null,\"\"]",
    );
    line(
        "button-type",
        15,
        "<button commandfor=d>: [\"submit\",null,\"\"]",
    );
    line(
        "button-type",
        25,
        "sticky 1: [\"submit\",\"submit\",\"submit\"]",
    );
    line(
        "button-type",
        26,
        "sticky 2: [\"submit\",\"submit\",\"submit\",\"submit\"]",
    );
    line(
        "button-type",
        27,
        "sticky 3: [\"submit\",\"button\",\"submit\"]",
    );
    line("button-type", 33, "sticky 9: [\"submit\"]");
    line("button-type", 34, "sticky 10: [\"submit\"]");
    line(
        "button-type",
        35,
        "sticky 11: [\"button\",\"submit\",\"submit\"]",
    );
    line(
        "command-activation",
        120,
        "type getter: [\"button\",\"submit\",\"reset\",\"<button command=\\\"close\\\" type=\\\"reset\\\"></button>\",\"submit\",\"button\"]",
    );

    // Chromium steps the decimal text of a number (18 digits): `9007199254740993` is a whole
    // number there. swb steps the double, which has no `...993`.
    line(
        "step-more",
        103,
        "<input type=number value=9007199254740993> stepUp(): [\"9007199254740993\",9007199254740992,\"9007199254740993\"]",
    );
    line(
        "step-more",
        209,
        "<input type=number value=9007199254740993> stepDown(): [\"9007199254740993\",9007199254740992,\"9007199254740991\"]",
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
fn value_as_number_and_value_as_date_are_chromiums() {
    passes("value-as-number");
}

#[test]
fn value_as_number_setter_is_chromiums() {
    passes("value-as-number-set");
}

#[test]
fn value_as_date_setter_is_chromiums() {
    passes("value-as-date-set");
}

#[test]
fn step_up_and_step_down_are_chromiums() {
    passes("step");
}

#[test]
fn step_of_misaligned_and_out_of_range_values_is_chromiums() {
    passes("step-more");
}

#[test]
fn command_members_are_chromiums() {
    passes("command-members");
}

#[test]
fn button_type_with_commands_is_chromiums() {
    passes("button-type");
}

#[test]
fn commands_run_as_in_chromium() {
    passes("command-activation");
}

#[test]
fn command_events_are_ordered_as_in_chromium() {
    passes("command-events");
}

#[test]
fn commands_across_trees_are_chromiums() {
    passes("command-trees");
}

/// The departures are complete: `m26_exit.rs` pins this number to the map of its item.
#[test]
fn the_departures_have_the_size_of_the_map() {
    assert_eq!(departures().len(), 11, "the rows of `departures()`");
}
