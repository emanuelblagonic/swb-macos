//! The shadow roots that the parser of a page makes from `template` elements with
//! `shadowrootmode` (ADR 0205): which elements can have one, nested ones, ones of custom
//! elements, scripts in them, frames, `document.write()`, and the parsers that make none.

mod common;

/// What swb does otherwise: the name of a line, a part of it, and what swb has there.
const DEPARTURES: &[(&str, &str, &str)] = &[
    // html5ever compares the value of `shadowrootmode` with case.
    (
        "m1",
        "open upper | ",
        "none | <template shadowrootmode=\"OPEN\">upper</template>",
    ),
    // Newer than the Chromium 148 of the probes (ADR 0036 section 10).
    (
        "slot",
        "manual registry true target x",
        "named registry false target undefined",
    ),
    // `document.open()` does not replace a document (ADR 0028 section 8).
    ("frame write", "open frame write | ", "missing"),
    (
        "created write",
        "none | <template shadowrootmode=\"open\">created write</template>",
        "missing",
    ),
];

/// `::slotted()` matches what is assigned to a slot in the end, not a slot between.
#[test]
fn slots_that_pass_on_are_not_slotted() {
    common::script_lines::compare(
        include_str!("data/slotted-slots.html"),
        include_str!("data/slotted-slots.js"),
        include_str!("data/slotted-slots.txt"),
        &[],
    );
}

/// A `slotchange` of the first shadow root of a page comes in time, also when `document.write()`
/// made the root.
#[test]
fn a_written_root_reports_its_slots() {
    common::script_lines::compare(
        include_str!("data/written-root.html"),
        include_str!("data/written-root.js"),
        include_str!("data/written-root.txt"),
        &[],
    );
}

#[test]
fn roots_match_chrome() {
    common::script_lines::compare(
        include_str!("data/declarative-roots.html"),
        include_str!("data/declarative-roots.js"),
        include_str!("data/declarative-roots.txt"),
        DEPARTURES,
    );
}
