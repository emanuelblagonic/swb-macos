//! Hyphens at the ends of lines behind a soft hyphen (U+00AD), and `hyphenate-character` (ADR
//! 0222). The lines come from Chrome 159.

mod common;

use common::script_lines::compare;

/// The plans of `text-wrap` are a fit: about 2 of 100 paragraphs with soft hyphens break elsewhere.
/// An `ß` in capitals whose two letters are on two lines has one rectangle.
const DEPARTURES: &[(&str, &str, &str)] = &[
    (
        "range of two letters for one 1 2",
        "0.0,23.0,12.0,23.0 0.0,46.0,12.0,23.0",
        "0.0,23.0,12.0,23.0",
    ),
    (
        "pretty inside 2",
        "ist Ge~schwin~dig~keit|Stadt im von Rechts~|schutz~ver~si~che~rung|der|",
        "ist Ge~schwin~dig~keit|Stadt im von|Rechts~schutz~ver~si~che~|rung der|",
    ),
    (
        "balance starts 9",
        "von der Kin~der~gar~ten|Stadt Stadt|Ge~schwin~dig~keit der ist|und Welt~meis~ter~schaft|von Welt~meis~ter~schaft|",
        "von der Kin~der~gar~ten|Stadt Stadt Ge~schwin~|dig~keit der ist und|Welt~meis~ter~schaft|von Welt~meis~ter~schaft|",
    ),
    (
        "pretty inside 32",
        "Stadt ist Kin~der~gar~ten|Rechts~schutz~ver~si~che~|rung Stadt Welt~meis~ter~|schaft Auto~mo~bil Welt~|meis~ter~schaft|Kin~der~gar~ten von a~b~c|im Rechts~schutz~ver~si~|che~rung|",
        "Stadt ist Kin~der~gar~ten|Rechts~schutz~ver~si~che~|rung Stadt Welt~meis~ter~|schaft Auto~mo~bil Welt~|meis~ter~schaft|Kin~der~gar~ten von a~b~c im|Rechts~schutz~ver~si~che~|rung|",
    ),
    (
        "pretty ends 48",
        "Stadt Stadt|Auto~mo~bil|von Rechts~|schutz~ver~|si~che~rung|ist der ist|der der|Stadt und|Rechts~|schutz~ver~si~|che~rung|",
        "Stadt Stadt|Auto~mo~bil|von Rechts~|schutz~ver~|si~che~rung|ist der ist|der der|Stadt und|Rechts~|schutz~ver~|si~che~rung|",
    ),
    (
        "pretty ends 58",
        "der Bun~des~re~gie~rung|Stadt Ge~schwin~dig~|keit a~b~c Stadt|Stadt Rechts~schutz~|ver~si~che~rung und|Welt~meis~ter~schaft|im|",
        "der Bun~des~re~gie~rung|Stadt Ge~schwin~dig~|keit a~b~c Stadt|Stadt Rechts~|schutz~ver~si~che~rung|und Welt~meis~ter~|schaft im|",
    ),
    (
        "balance starts 59",
        "und Welt~meis~|ter~schaft von|Ge~schwin~dig~keit|Stadt|",
        "und Welt~meis~|ter~schaft von|Ge~schwin~dig~|keit Stadt|",
    ),
];

#[test]
fn lines_with_soft_hyphens_are_as_in_chrome() {
    compare(
        include_str!("data/soft-hyphens.html"),
        include_str!("data/soft-hyphens.js"),
        include_str!("data/soft-hyphens.txt"),
        DEPARTURES,
    );
}
