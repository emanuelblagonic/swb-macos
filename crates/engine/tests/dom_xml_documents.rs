//! XML documents that scripts make, against Chromium 148 (M26 step 2, ADR 0069):
//!
//! - `tools/probes/dom-xml.json` (`xml-members`, 38 rows): `XMLSerializer` (the namespace
//!   prefixes and declarations, void elements, escapes), `createDocument`, `new
//!   Document()`, the names of an XML document, cloning and the prototypes. Its rows
//!   come from the page `dom_members/xml.html` of the fork that M26 took the feature
//!   from (measured again in Chromium 148: equal to the fork's values of Chrome 159).
//! - `tools/probes/dom-xml-documents.json` (`documents`, 39 rows): the members of
//!   `Document` of a parsed or made XML document, `xmlVersion`, `xmlEncoding` and
//!   `xmlStandalone`, the XML setters of `innerHTML`, `outerHTML`, `insertAdjacentHTML`
//!   and `createContextualFragment`, processing instructions, selectors and names in
//!   XML and XHTML documents, `CDATASection` operations, `adoptNode` and `importNode`.
//!
//! The answers are `tests/data/dom-xml.json` and `dom-xml-documents.json` (`swbtools
//! probe --json --compact`, three equal runs).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::media_probe::{Cases, Departure, fuzzy_runner, run_named};
use serde_json::json;

const MEMBERS: &str = "tools/probes/dom-xml.json";
const MEMBERS_ANSWERS: &str = include_str!("data/dom-xml.json");
const DOCUMENTS: &str = "tools/probes/dom-xml-documents.json";
const DOCUMENTS_ANSWERS: &str = include_str!("data/dom-xml-documents.json");

/// What swb answers where it departs from Chromium's row.
fn departures() -> Vec<Departure> {
    // Elements nest 512 deep at most in an XML text (`swb_dom::parse_xml_fragment`
    // too); Chromium takes 600 here and more.
    vec![Departure::new(
        "documents",
        38,
        "",
        json!("ihtml-nested-depth: \"SyntaxError\""),
    )]
}

fn passes(probe: &'static str, answers: &'static str, name: &str) {
    let failures = run_named(
        probe,
        answers,
        &Cases::Only(&[name]),
        departures(),
        fuzzy_runner(probe),
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_serializer_and_the_documents_of_scripts_are_chromiums() {
    passes(MEMBERS, MEMBERS_ANSWERS, "xml-members");
}

#[test]
fn the_members_markup_and_nodes_of_xml_documents_are_chromiums() {
    passes(DOCUMENTS, DOCUMENTS_ANSWERS, "documents");
}

/// The departures are complete: `m26_exit.rs` pins this number to the map of its item.
#[test]
fn the_departures_have_the_size_of_the_map() {
    assert_eq!(departures().len(), 1, "the rows of `departures()`");
}
