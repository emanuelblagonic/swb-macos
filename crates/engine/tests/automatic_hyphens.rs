//! Hyphens from the dictionaries of macOS, `hyphens: auto` (ADR 0223). The lines come from Chrome
//! 159 on macOS 26, which uses the same dictionaries.
#![cfg(target_os = "macos")]

mod common;

use common::script_lines::compare;

const DEPARTURES: &[(&str, &str, &str)] = &[];

#[test]
fn lines_with_automatic_hyphens_are_as_in_chrome() {
    compare(
        include_str!("data/automatic-hyphens.html"),
        include_str!("data/automatic-hyphens.js"),
        include_str!("data/automatic-hyphens.txt"),
        DEPARTURES,
    );
}
