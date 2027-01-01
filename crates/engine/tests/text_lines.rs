//! Lines of text that are justified (`text-align`, `text-align-last`, `text-justify`) and preserved
//! tabs (`tab-size`) against Chrome 159 (ADR 0219): where each word, and with tabs each character,
//! is, in the fonts of the repository.

mod common;

use common::script_lines::compare_within;

/// The lines that swb gives otherwise, for other reasons than justification and tabs.
const KNOWN: &[&str] = &[
    // The rects of text that an ellipsis hides or cuts.
    "ju clamp",
    "ju ellipsis",
    "jv L ellipsis",
    "tb ellipsis",
    // No `::first-line`.
    "ju first-line",
    "tb fl",
    // No text from right to left.
    "ju rtl",
    "jv rlm",
    // A list marker inside of its item is no place to grow.
    "jv marker",
    // The rect of a collapsed tab in front of a collapsed space.
    "tb pre-line",
    // No `zoom`.
    "tb zoom",
];

#[test]
fn justified_lines_and_tabs_match_chrome() {
    compare_within(
        include_str!("data/text-lines.html"),
        include_str!("data/text-lines.js"),
        include_str!("data/text-lines.txt"),
        0.05,
        KNOWN,
    );
}
