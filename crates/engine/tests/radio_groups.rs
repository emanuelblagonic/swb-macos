//! The groups of radio buttons (`forms/detached.rs`, `document/script_forms.rs`): which buttons
//! are checked after scripts and clicks, in trees outside the document and in it.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

#[test]
fn groups_match_chrome() {
    common::script_lines::compare(
        "<!DOCTYPE html><body></body>",
        include_str!("data/radio-groups.js"),
        include_str!("data/radio-groups.txt"),
        &[
            // The states of these are read only at the end, and the first button has never
            // lost to the other one.
            ("the winner has gone", "01", "11"),
            ("in page: the winner has gone", "01", "11"),
            ("the loser moves", "11 0", "11 1"),
            ("in page: the loser moves", "11 0", "11 1"),
            ("a new one with the attribute", "1001", "0011"),
            ("in page: a new one with the attribute", "1001", "0011"),
        ],
    );
}
