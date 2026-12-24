//! `DOMParser` with the XML types against Chrome 159 (ADR 0182). The cases of
//! `tools/probes/dom-xml-parser.json` run in the engine in virtual time and each
//! `js` row is compared with Chrome's answer (`tests/data/dom-xml-parser.json`).
//!
//! `trees`: the nodes of well-formed documents, the document itself and the element
//! interfaces. `namespaces`: the namespaces of elements and attributes and the errors
//! of Namespaces in XML. `errors`: the `parsererror` element, the line and the column
//! of the first error and the nodes before it. `limits`: entities of another
//! resource, the depth of the elements and scripts, which never run.
//!
//! [`departures`] has what swb answers where it departs from Chrome, each with its
//! reason.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::media_probe::{Cases, Departure, fuzzy_runner, run_named};
use serde_json::json;

const PROBE: &str = "tools/probes/dom-xml-parser.json";
const ANSWERS: &str = include_str!("data/dom-xml-parser.json");

/// The document of an error that has no document element in swb.
const WRAPPED: &str =
    "DOC[<{http://www.w3.org/1999/xhtml}html>[<{http://www.w3.org/1999/xhtml}body>[#\"PE\"]]]";

/// The report of the deepest nesting of swb (512 elements; `swb_dom`'s bound of
/// every parser).
const TOO_DEEP: &str = "error on line 1 at column 1539: the elements are nested too deeply\n";

/// What swb answers where it departs from Chrome's row (ADR 0182, "Differences
/// from Chrome").
fn departures() -> Vec<Departure> {
    let mut out = Vec::new();
    let mut add = |case, row, pointer, value| out.push(Departure::new(case, row, pointer, value));
    // A CDATA section is a text node: the arena has no `CDATASection` nodes.
    add("trees", 13, "", json!("DOC[<a>[T\"x<y&amp;\"]]"));
    add(
        "trees",
        14,
        "",
        json!("DOC[<a>[T\"one\",T\"two\",T\"three\"]]"),
    );
    add("trees", 15, "", json!("DOC[<a>[T\"\"]]"));
    add("trees", 16, "", json!("DOC[<a>[T\"a]]b]]\"]]"));
    // The internal subset is passed over: no default attribute of an `ATTLIST`, and
    // its comments and processing instructions make no nodes.
    add("trees", 27, "", json!("DOC[DT(a,\"\",\"\"),<a>[]]"));
    // A start tag that the end of the text cuts makes no element.
    add("errors", 38, "/1", json!(WRAPPED));
    // No entity of the document type is expanded: a reference to an entity that the
    // internal subset declares is an error (a short text cannot grow).
    let unexpanded = json!([[1, 42], "DOC[DT(a,\"\",\"\"),<a>[#\"PE\"]]"]);
    add("errors", 55, "", unexpanded);
    // An error of Namespaces in XML ends the document; Chrome reports it and goes on
    // with the names as they are written.
    add("errors", 61, "/1", json!(WRAPPED));
    add("errors", 63, "/1", json!("DOC[<a>[#\"PE\"]]"));
    add("errors", 64, "/1", json!(WRAPPED));
    // Chrome puts an SVG document element with an error into an HTML document with a
    // style sheet for its own viewer. swb reports in the document element, as for
    // every other element.
    let svg = "DOC[<{http://www.w3.org/2000/svg}svg @{http://www.w3.org/2000/xmlns/}xmlns=\"http://www.w3.org/2000/svg\">[#\"PE\",<{http://www.w3.org/2000/svg}g>[<{http://www.w3.org/2000/svg}rect>[]]]]";
    add("errors", 66, "/1", json!(svg));
    // A lone surrogate of the string is U+FFFD before the parser sees it (the
    // strings of the bindings are UTF-8), and U+FFFD is a character of XML.
    add("errors", 67, "", json!("no error: DOC[<a>[T\"\u{fffd}\"]]"));
    // `xmlEncoding` and `xmlStandalone` do not take the XML declaration (ADR 0173).
    add("errors", 72, "/1", json!(null));
    add("errors", 72, "/2", json!(false));
    // Elements nest 512 deep at most; Chrome takes 5,000.
    for row in [3, 4] {
        add("limits", row, "/0", json!(TOO_DEEP));
        add("limits", row, "/1", json!(512));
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
fn well_formed_documents_have_chromes_nodes() {
    let failures = failures("trees");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn names_have_their_namespaces() {
    let failures = failures("namespaces");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_first_error_is_reported_in_the_document() {
    let failures = failures("errors");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn nothing_is_loaded_and_no_script_runs() {
    let failures = failures("limits");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
