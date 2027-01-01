//! `@counter-style` rules in the CSSOM, the values of `list-style-type` and `counter()`, and what
//! a change of the rules shows (ADR 0220). The lines come from Chrome 159.

mod common;

use common::script_lines::compare;

#[test]
fn counter_style_rules_are_as_in_chrome() {
    compare(
        include_str!("data/counter-style-rules.html"),
        include_str!("data/counter-style-rules.js"),
        include_str!("data/counter-style-rules.txt"),
        &[],
    );
}
