//! M20 step 2: `CDATASection` against Chromium 148. The three cases of
//! `tools/probes/dom-cdata.json` run in the engine in virtual time and each
//! `js` row is compared with Chromium's answer (`tests/data/dom-cdata.json`:
//! `swbtools probe --json --compact`, two equal runs).
//!
//! `interface`: the interface object, its prototype chain, `Node.CDATA_SECTION_NODE`,
//! the constructor errors and `createCDATASection` in HTML documents (it throws
//! `NotSupportedError`). `html-parser`: the CDATA sections of the HTML parser, which
//! make `Text` nodes in SVG and `MathML` content and comments elsewhere, never a
//! `CDATASection`. `xml-documents`: the nodes that an XML document has; swb has no XML
//! parser and no `CDATASection` nodes (ADR 0073 section 5), so every row
//! of the case departs ([`departures`]): the page's scripts (`ShadyDOM`) only need the
//! interface object.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::media_probe::{Cases, Departure, fuzzy_runner, run_named};
use serde_json::json;

const PROBE: &str = "tools/probes/dom-cdata.json";
const ANSWERS: &str = include_str!("data/dom-cdata.json");

/// The rows of `xml-documents` that call `parseFromString` with an XML type: swb
/// refuses it with a `NotSupportedError` (`crates/web/src/dom/implementation.rs`).
const XML_REFUSED: &str = "DOMException NotSupportedError: Failed to execute 'parseFromString' on 'DOMParser': swb does not parse XML documents.";

/// The answer of `createCDATASection` in an XML document.
const NO_CDATA: &str = "DOMException NotSupportedError: Failed to execute 'createCDATASection' on 'Document': swb has no CDATASection nodes.";

/// What swb answers where it departs from Chromium's row, each with its reason.
fn departures() -> Vec<Departure> {
    let mut out = Vec::new();
    // A CDATA section directly in `foreignObject` (an HTML integration point): the HTML
    // Standard switches to the CDATA section state when the adjusted current node is not
    // in the HTML namespace, and `foreignObject` is in the SVG namespace, so swb's parser
    // makes text. Chromium 148 makes a bogus comment there, as in HTML content (probe row
    // 3). Backlog: a rare case, no page of the targets has it; the standard's text is
    // followed here.
    out.push(Departure::new(
        "html-parser",
        3,
        "",
        json!("3:#text:Text:\"fo\""),
    ));
    out.push(Departure::new(
        "html-parser",
        6,
        "",
        json!("<svg id=\"s\">a&lt;bt<text>in text</text><foreignObject>fo</foreignObject></svg>"),
    ));
    out.push(Departure::new(
        "html-parser",
        8,
        "",
        json!("a<btin textfo|a<btin textfo"),
    ));
    // `DOMParser` refuses the XML types, so the nodes of an XML document cannot be
    // made by parsing.
    for row in 0..6 {
        out.push(Departure::new("xml-documents", row, "", json!(XML_REFUSED)));
    }
    // `createDocument` exists (ADR 0073), but the arena has no `CDATASection` nodes.
    for row in 6..14 {
        out.push(Departure::new("xml-documents", row, "", json!(NO_CDATA)));
    }
    out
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
fn xml_documents_are_not_supported_so_no_cdata_section_node_exists() {
    let failures = failures("xml-documents");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
