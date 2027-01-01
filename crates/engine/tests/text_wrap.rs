//! Where `text-wrap: balance` and `text-wrap: pretty` break the lines of a paragraph, beside floats
//! and without them (ADR 0221). The lines come from Chrome 159.

mod common;

use common::script_lines::compare;

/// A paragraph of `pretty` with a float after its first word; the cause is not known.
const DEPARTURES: &[(&str, &str, &str)] = &[("8 middle pretty 150", "1+1+2+2+1", "1+1+1+2+2")];

/// A float that is much longer than the text beside it: the plans look at no more lines than the
/// text has, so the work that a page may spend on floats is left for the float `m`.
#[test]
fn plans_beside_a_long_float_cost_little() {
    compare(
        "<!DOCTYPE html><style>body, p { margin: 0 } i { float: left; width: 300px; height: 1e7px }
         div div { height: 0 } #m { width: 50px; height: 10px }</style>
         <div id=a style='width: 600px'><i></i></div>",
        "// Where the float is.\n(() => {
           const text = 'aa ' + 'w'.repeat(40) + ' bb cc';
           const wrapped = `<div><p style='text-wrap: pretty'>${text}</p></div>`;
           a.insertAdjacentHTML('beforeend', wrapped.repeat(40) + '<i id=m></i>');
           const r = m.getBoundingClientRect();
           return `m = ${r.left} ${r.top}`;
         })()",
        "m = 300 0",
        &[],
    );
}

#[test]
fn planned_breaks_are_as_in_chrome() {
    compare(
        include_str!("data/text-wrap-breaks.html"),
        include_str!("data/text-wrap-breaks.js"),
        include_str!("data/text-wrap-breaks.txt"),
        DEPARTURES,
    );
}
