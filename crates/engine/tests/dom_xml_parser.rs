//! `DOMParser` and `XMLHttpRequest` with XML against Chromium 148 (M26 step 2, ADR
//! 0069). The cases of the probe files run in the engine in virtual time and each `js`
//! row is compared with Chromium's answer (`tests/data/*.json`: `swbtools probe --json
//! --compact`, three equal runs).
//!
//! - `tools/probes/dom-xml-parser.json` (160 rows): `trees`: the nodes of well-formed
//!   documents, the document itself and the element interfaces. `namespaces`: the
//!   namespaces of elements and attributes and the errors of Namespaces in XML. `errors`:
//!   the `parsererror` element, the line and the column of the first error and the nodes
//!   before it. `limits`: entities of another resource, the depth of the elements and
//!   scripts, which never run.
//! - `tools/probes/web-xml.json` (the 10 cases of M12): the XML of the OSM API, the types
//!   of `DOMParser`, the `parsererror` document, namespaces, `responseXML`, `fetch`,
//!   `XMLSerializer`, `createDocument`, entities and limits, and the names of an XML
//!   document.
//! - `tools/probes/web-xhr-xml.json`: the MIME types that make a response document, with
//!   `responseType` `""` and `"document"`, the encodings and `overrideMimeType`.
//!
//! [`departures`] has what swb answers where it departs from Chromium, each with its
//! reason.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::media_probe::{Cases, Departure, fuzzy_runner, run_named};
use serde_json::json;

const PARSER: &str = "tools/probes/dom-xml-parser.json";
const PARSER_ANSWERS: &str = include_str!("data/dom-xml-parser.json");
const WEB_XML: &str = "tools/probes/web-xml.json";
const WEB_XML_ANSWERS: &str = include_str!("data/web-xml.json");
const XHR_XML: &str = "tools/probes/web-xhr-xml.json";
const XHR_XML_ANSWERS: &str = include_str!("data/web-xhr-xml.json");

/// The document of an error that has no document element in swb.
const WRAPPED: &str =
    "DOC[<{http://www.w3.org/1999/xhtml}html>[<{http://www.w3.org/1999/xhtml}body>[#\"PE\"]]]";

/// The report of the deepest nesting of swb (512 elements; `swb_dom`'s bound of
/// every parser).
const TOO_DEEP: &str = "error on line 1 at column 1539: the elements are nested too deeply\n";

/// A JSON pointer to the key `key` of an object.
fn key(key: &str) -> String {
    format!("/{}", key.replace('~', "~0").replace('/', "~1"))
}

/// The messages of the report are swb's own (Chromium's are those of libxml2); the report
/// has Chromium's form and the same line and column. The row of `parsererror-document`
/// has an array for each text: the name of the document element, the count of
/// `parsererror` elements, their namespace and the first 120 characters of their text.
fn message_departures(out: &mut Vec<Departure>) {
    const XHTML: &str = "http://www.w3.org/1999/xhtml";
    const HEAD: &str = "This page contains the following errors:error on line 1 at column";
    let reports = [
        (
            "<a><b></a>",
            "a",
            "11: the end tag of a does not match the start tag of b",
        ),
        (
            "<a",
            "html",
            "3: the start tag of a is not closed Below is a renderi",
        ),
        (
            "plain text",
            "html",
            "1: a start tag is expected Below is a rendering of the",
        ),
        (
            "<a>&nope;</a>",
            "a",
            "10: the entity nope is not defined Below is a renderin",
        ),
        (
            "<a x=1/>",
            "html",
            "6: an attribute value in quotes is expected Below is a",
        ),
        (
            "<a/><b/>",
            "a",
            "5: there is content after the document element Below i",
        ),
        (
            "",
            "html",
            "1: the document is empty Below is a rendering of the p",
        ),
    ];
    for (text, root, message) in reports {
        let report = json!([root, 1, XHTML, format!("{HEAD} {message}")]);
        out.push(Departure::new(
            "parsererror-document",
            0,
            &key(text),
            report,
        ));
    }
}

/// What swb answers where it departs from Chromium's row (ADR 0069, "Differences from
/// Chromium").
fn departures() -> Vec<Departure> {
    let mut out = Vec::new();
    let mut add = |case, row, pointer: &str, value| {
        out.push(Departure::new(case, row, pointer, value));
    };
    // The internal subset is passed over: no default attribute of an `ATTLIST`, and
    // its comments and processing instructions make no nodes.
    add("trees", 27, "", json!("DOC[DT(a,\"\",\"\"),<a>[]]"));
    // A start tag that the end of the text cuts makes no element.
    add("errors", 38, "/1", json!(WRAPPED));
    // No entity of the document type is expanded when its value has markup: a
    // reference to it is an error (a short text cannot grow).
    let unexpanded = json!([[1, 42], "DOC[DT(a,\"\",\"\"),<a>[#\"PE\"]]"]);
    add("errors", 55, "", unexpanded);
    // An error of Namespaces in XML ends the document; Chromium reports it and goes on
    // with the names as they are written.
    add("errors", 61, "/1", json!(WRAPPED));
    add("errors", 63, "/1", json!("DOC[<a>[#\"PE\"]]"));
    add("errors", 64, "/1", json!(WRAPPED));
    // Chromium puts an SVG document element with an error into an HTML document with a
    // style sheet for its own viewer. swb reports in the document element, as for
    // every other element.
    let svg = "DOC[<{http://www.w3.org/2000/svg}svg @{http://www.w3.org/2000/xmlns/}xmlns=\"http://www.w3.org/2000/svg\">[#\"PE\",<{http://www.w3.org/2000/svg}g>[<{http://www.w3.org/2000/svg}rect>[]]]]";
    add("errors", 66, "/1", json!(svg));
    // A lone surrogate of the string is U+FFFD before the parser sees it (the
    // strings of the bindings are UTF-8), and U+FFFD is a character of XML.
    add("errors", 67, "", json!("no error: DOC[<a>[T\"\u{fffd}\"]]"));
    // Elements nest 512 deep at most; Chromium takes 5,000.
    for row in [3, 4] {
        add("limits", row, "/0", json!(TOO_DEEP));
        add("limits", row, "/1", json!(512));
    }
    message_departures(&mut out);
    // 2,000 nested elements: swb's bound is 512, so the document is an error document.
    out.push(Departure::new(
        "entities-cdata-and-limits",
        0,
        "/deep",
        json!(["a", 1]),
    ));
    // XPath is step 3 of M26 (`document.evaluate`).
    out.push(Departure::new(
        "xml-document-case-and-api",
        0,
        "/evalFn",
        json!("undefined"),
    ));
    out.push(Departure::new(
        "xml-document-case-and-api",
        0,
        "/xp",
        json!("TypeError: d.evaluate is not a function"),
    ));
    out
}

/// The failures of the case `name` of the probe `probe`.
fn failures(probe: &'static str, answers: &'static str, name: &str) -> Vec<String> {
    run_named(
        probe,
        answers,
        &Cases::Only(&[name]),
        departures(),
        fuzzy_runner(probe),
    )
}

/// Asserts that the case `name` of `probe` has no failure.
fn passes(probe: &'static str, answers: &'static str, name: &str) {
    let failures = failures(probe, answers, name);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn well_formed_documents_have_chromiums_nodes() {
    passes(PARSER, PARSER_ANSWERS, "trees");
}

#[test]
fn names_have_their_namespaces() {
    passes(PARSER, PARSER_ANSWERS, "namespaces");
}

#[test]
fn the_first_error_is_reported_in_the_document() {
    passes(PARSER, PARSER_ANSWERS, "errors");
}

#[test]
fn nothing_is_loaded_and_no_script_runs() {
    passes(PARSER, PARSER_ANSWERS, "limits");
}

#[test]
fn the_xml_of_the_osm_api_and_the_types_of_domparser() {
    for case in [
        "domparser-osm-xml",
        "domparser-types",
        "parsererror-document",
    ] {
        passes(WEB_XML, WEB_XML_ANSWERS, case);
    }
}

#[test]
fn namespaces_serializer_and_create_document_of_m12() {
    for case in [
        "namespaces",
        "xml-serializer",
        "create-document",
        "entities-cdata-and-limits",
        "xml-document-case-and-api",
    ] {
        passes(WEB_XML, WEB_XML_ANSWERS, case);
    }
}

#[test]
fn response_xml_and_fetch_of_m12() {
    for case in ["xhr-response-xml", "fetch-and-parse-xml"] {
        passes(WEB_XML, WEB_XML_ANSWERS, case);
    }
}

#[test]
fn a_response_is_a_document_by_its_mime_type() {
    passes(XHR_XML, XHR_XML_ANSWERS, "response-documents");
}
