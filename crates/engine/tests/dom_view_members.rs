//! `setHTMLUnsafe()`, `getHTML()` and `Document.parseHTMLUnsafe()` with declarative shadow
//! roots, `checkVisibility()`, `scrollIntoViewIfNeeded()`, `caretRangeFromPoint()`,
//! `caretPositionFromPoint()` with `CaretPosition`, the `x` and `y` of images, and
//! `lastModified`, `dir` and the body colors of `Document` (M26 step 6, ADR 0036 section 10)
//! against Chromium 148.
//!
//! `tools/probes/dom-view-members.json`: each case is a page that runs its rows at load (`L`,
//! a list of `label: value` lines) and a `js` query that reads them. The answers are
//! `tests/data/dom-view-members.json` (`swbtools probe --json --compact`, three equal runs).
//! The pages of `declarative-roots`, `unsafe-html`, `check-visibility`,
//! `scroll-into-view-if-needed`, `carets` and `document-members` come from the fork's
//! `dom_members/declarative_roots.html` and `document_members.html` (Chrome 159 on macOS; the
//! fork's `.txt` files are not kept) with many more rows.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::media_probe::{Cases, Departure, fuzzy_runner, run_named};
use serde_json::json;

const PROBE: &str = "tools/probes/dom-view-members.json";
const ANSWERS: &str = include_str!("data/dom-view-members.json");

/// Why a row differs, and what swb answers. The row is the list of lines of the case, and
/// the pointer is the index of the line.
fn departures() -> Vec<Departure> {
    let mut out = Vec::new();
    let mut line = |case: &'static str, index: usize, swb: &str| {
        out.push(Departure::new(case, 0, &format!("/{index}"), json!(swb)));
    };
    // swb does not read the `Last-Modified` header: `lastModified` is the current time, as
    // Chromium gives it for a response without the header. The rows tell whether the value is
    // the header's time and whether it is near now.
    for (index, label) in [
        (0, "with header"),
        (1, "another time"),
        (4, "future header"),
        (5, "epoch header"),
        (6, "xml with header"),
        (7, "header on a 404"),
    ] {
        line(
            "last-modified-header",
            index,
            &format!("{label}: [false,true]"),
        );
    }

    // Chromium parses the markup of `setHTMLUnsafe()` in an XML document as HTML (the `b` is an
    // XHTML element). swb parses XML there, as for `innerHTML` (ADR 0069).
    line(
        "unsafe-html",
        55,
        "setHTMLUnsafe xml: [\"<b>x</b><template shadowrootmode=\\\"open\\\">q</template>\",2]",
    );

    // Chromium does not restyle the links of the page when `Document.linkColor` changes (the
    // color of an existing link stays); swb applies the new color.
    line(
        "document-members",
        16,
        "colors link effect: [\"rgb(0, 0, 238)\",\"rgb(0, 255, 0)\"]",
    );

    // The fragment parser of swb stops at a depth of 511 elements below the context element;
    // Chromium's at 512 (`MAX_TREE_DEPTH` counts the temporary root; `innerHTML` has the same
    // difference).
    line("declarative-roots", 65, "deep light innerHTML: 511");
    line("declarative-roots", 66, "deep light: [511,false,\"DIV\"]");

    // An `area` has a box in Chromium (`checkVisibility()` is true); swb gives it none.
    line("check-visibility", 29, "cv ar: \"00000000\"");
    // The content of an off-screen `content-visibility: auto` box is skipped in Chromium (not
    // visible with `contentVisibilityAuto`); swb lays it out and paints it (the departure of the
    // `cv-auto-offscreen` case of `css_small_features.rs`).
    line("check-visibility", 44, "cv ap: \"11111111\"");
    // The document of a frame sees its own layout: a frame with `display: none` still has boxes
    // for its content (swb lays out a hidden frame).
    line("check-visibility", 59, "in iframe: [true,true]");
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
fn declarative_roots_are_chromiums() {
    passes("declarative-roots");
}

#[test]
fn set_html_unsafe_get_html_and_parse_html_unsafe_are_chromiums() {
    passes("unsafe-html");
}

#[test]
fn check_visibility_is_chromiums() {
    passes("check-visibility");
}

#[test]
fn scroll_into_view_if_needed_is_chromiums() {
    passes("scroll-into-view-if-needed");
}

#[test]
fn carets_at_a_point_are_chromiums() {
    passes("carets");
}

#[test]
fn x_and_y_of_images_are_chromiums() {
    passes("image-x-y");
}

#[test]
fn document_members_are_chromiums() {
    passes("document-members");
}

#[test]
fn last_modified_of_a_response_is_chromiums() {
    passes("last-modified-header");
}

/// The departures are complete: `m26_exit.rs` pins this number to the map of its item.
#[test]
fn the_departures_have_the_size_of_the_map() {
    assert_eq!(departures().len(), 13, "the rows of `departures()`");
}
