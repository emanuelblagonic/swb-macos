//! M20 step 2: `CDATASection` against Chromium 148. The three cases of
//! `tools/probes/dom-cdata.json` run in the engine in virtual time and each
//! `js` row is compared with Chromium's answer (`tests/data/dom-cdata.json`:
//! `swbtools probe --json --compact`, two equal runs).
//!
//! `interface`: the interface object, its prototype chain, `Node.CDATA_SECTION_NODE`,
//! the constructor errors and `createCDATASection` in HTML documents (it throws
//! `NotSupportedError`). `html-parser`: the CDATA sections of the HTML parser, which
//! make `Text` nodes in SVG and `MathML` content and comments elsewhere, never a
//! `CDATASection`. `xml-documents`: the nodes that an XML document has, made by `DOMParser`
//! and `createCDATASection` (M26 step 2, ADR 0069): every row is Chromium's.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::media_probe::{Cases, Departure, fuzzy_runner, run_named};
use serde_json::json;

const PROBE: &str = "tools/probes/dom-cdata.json";
const ANSWERS: &str = include_str!("data/dom-cdata.json");

/// What swb answers where it departs from Chromium's row, each with its reason.
fn departures() -> Vec<Departure> {
    // A CDATA section directly in `foreignObject` (an HTML integration point): the HTML
    // Standard switches to the CDATA section state when the adjusted current node is not
    // in the HTML namespace, and `foreignObject` is in the SVG namespace, so swb's parser
    // makes text. Chromium 148 makes a bogus comment there, as in HTML content (probe row
    // 3). Backlog: a rare case, no page of the targets has it; the standard's text is
    // followed here.
    vec![
        Departure::new("html-parser", 3, "", json!("3:#text:Text:\"fo\"")),
        Departure::new(
            "html-parser",
            6,
            "",
            json!(
                "<svg id=\"s\">a&lt;bt<text>in text</text><foreignObject>fo</foreignObject></svg>"
            ),
        ),
        Departure::new("html-parser", 8, "", json!("a<btin textfo|a<btin textfo")),
    ]
}

/// The failures of the case `name`.
fn failures(name: &str) -> Vec<String> {
    run_named(
        PROBE,
        ANSWERS,
        &Cases::Only(&[name]),
        departures(),
        fuzzy_runner(PROBE),
    )
}

#[test]
fn the_interface_has_chromiums_shape_and_create_cdata_section_throws_in_html() {
    let failures = failures("interface");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_html_parser_makes_text_nodes_and_comments_of_cdata_sections() {
    let failures = failures("html-parser");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_nodes_of_xml_documents_include_cdata_sections() {
    let failures = failures("xml-documents");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
