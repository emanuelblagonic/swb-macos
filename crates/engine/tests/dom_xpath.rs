//! `XPath` 1.0 (M26 step 3, ADR 0070) against Chromium 148: `document.evaluate()`,
//! `XPathEvaluator`, `XPathExpression`, `XPathResult` and the namespace resolvers.
//!
//! `tools/probes/dom-xpath.json` has 14 cases; each one has a page that runs its rows
//! at load (`L`, a list of `label: value` lines, one row of the case) and a `js` query
//! that reads them:
//!
//! - `paths`, `axes`, `document-order`, `node-tests`, `predicates`: the location paths of
//!   the fork's page `dom_members/xpath.html` and more: every axis from an element and an
//!   attribute, the order of unions for each result type, the node tests, the predicates.
//! - `functions`, `syntax`, `result-strings`: the function library with the edge values
//!   (`NaN`, `Infinity`, `-0`, empty node-sets, fractional `substring` arguments,
//!   `round(-0.5)`, `translate`, `normalize-space`, `lang`), numbers as strings, and the
//!   syntax errors with their messages.
//! - `api`: the members of the interfaces, the result types, the errors, the
//!   resolvers, the context nodes.
//! - `mutation`: when an iterator becomes invalid.
//! - `names-html`: the rules for names in an HTML document, `id()`, `lang()`.
//! - `name-contexts`: name tests from the context nodes of HTML, SVG and `MathML` elements,
//!   `namespace-uri()` compared with `""`.
//! - `xml-documents`: documents of `DOMParser` and `createDocument()` (step 2).
//! - `limits`: long and deep expressions; Chromium answers up to its stack.
//!
//! The answers are `tests/data/dom-xpath.json` (`swbtools probe --json --compact`,
//! three equal runs). The values of the fork's page were measured in Chrome 159 on
//! macOS and are equal in Chromium 148 (the fork's `xpath.txt` is not kept).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::media_probe::{Cases, Departure, fuzzy_runner, run_named};
use serde_json::json;

const PROBE: &str = "tools/probes/dom-xpath.json";
const ANSWERS: &str = include_str!("data/dom-xpath.json");

/// Why a row differs, and what swb answers. The row is the list of lines of the case, and
/// the pointer is the index of the line.
#[allow(
    clippy::too_many_lines,
    reason = "one table of rows with a comment each"
)]
fn departures() -> Vec<Departure> {
    let mut out = Vec::new();
    let mut line = |case: &'static str, index: usize, swb: String| {
        out.push(Departure::new(case, 0, &format!("/{index}"), json!(swb)));
    };

    // `namespace-uri()` of a node without a namespace is a null string in Chromium, which is
    // neither equal to "" nor to any other string but a null string (`!= ""` is true, `= ""`
    // false, also after `string()` and `normalize-space()`). swb has the empty string of
    // XPath 1.0 (section 4.1): `namespace-uri() = ""` finds the nodes without a namespace.
    line(
        "name-contexts",
        112,
        r#"nsuri | self::*[namespace-uri()=""]: ["nw"]"#.into(),
    );
    line(
        "name-contexts",
        115,
        r#"nsuri | self::*[namespace-uri()!=""]: []"#.into(),
    );
    line(
        "names-html",
        35,
        r#"//*[namespace-uri()=""]: ["n1","n2","n3"]"#.into(),
    );
    line(
        "names-html",
        50,
        r#"//*[namespace-uri()=""][@id]: ["n1","n2","n3"]"#.into(),
    );
    line(
        "xml-documents",
        15,
        r#"xml1 //*[namespace-uri()=""]: ["4","c"]"#.into(),
    );
    let attributes = r#"xml1 //@*[namespace-uri()=""]: ["@Id=r1","@id=1","@id=2","@y=Y","@id=3","@id=4","@lang=fr","@id=5"]"#;
    line("xml-documents", 42, attributes.into());

    // A Rust string holds no lone surrogate: the string functions that cut the UTF-16 text of
    // a page between the two halves of a pair give U+FFFD (the halves stay together in
    // `translate()`).
    line(
        "functions",
        217,
        "substring(\"žaba😀x\",5,1): [2,\"\u{fffd}\"]".into(),
    );
    line(
        "functions",
        218,
        "substring(\"žaba😀x\",6,1): [2,\"\u{fffd}\"]".into(),
    );
    line(
        "functions",
        259,
        "translate(\"a😀b\",\"a\",\"😀\"): [2,\"😀😀b\"]".into(),
    );

    // An `Attr` without an owner element is no context node of swb: the evaluator holds
    // attributes as (element, index) pairs.
    let wrong = "THROW TypeError: Failed to execute 'evaluate' on 'Document': parameter 2 is not of type 'Node'.";
    for (index, label) in [
        (44, "attr ctx detached"),
        (45, "attr ctx detached 2"),
        (46, "attr ctx detached 3"),
        (185, "detached attr context"),
    ] {
        line("api", index, format!("{label}: {wrong}"));
    }

    // Chromium invalidates an iterator when a node is cloned or imported, when a range clones
    // contents (the copy has attributes, or goes into a fragment) and when the value of a
    // form control is set. swb invalidates it for the changes of the tree of the document
    // (child lists, attributes, character data), which are the changes a script sees.
    for (index, name) in [
        (25, "importNode"),
        (26, "cloneNode"),
        (27, "input value"),
        (44, "range extract"),
        (58, "cloneNode shallow"),
        (61, "clone li deep"),
        (62, "clone li b"),
        (63, "clone p deep"),
        (64, "clone input"),
        (65, "clone svg"),
        (66, "clone a"),
        (68, "importNode li"),
        (70, "importNode input"),
        (75, "createRange cloneContents elem"),
        (79, "input value detached"),
    ] {
        line(
            "mutation",
            index,
            format!("invalid after {name}: [false,false,\"l2\"]"),
        );
    }

    // Chromium answers deep and long expressions up to its stack and crashes above. swb has
    // limits on the depth of nesting (128), on the height of the tree (256: a chain of
    // operators has a level for each one), on the text (1 MiB) and on the work
    // (`swb_dom::xpath`): above them `evaluate()` throws a `NotSupportedError`.
    let complex = "THROW NotSupportedError: Failed to execute 'evaluate' on 'Document': The XPath expression is too complex.";
    for (index, label) in [
        (1, "parens 1000"),
        (2, "parens 10000"),
        (3, "parens 50000"),
        (5, "minus 1000"),
        (6, "minus 10000"),
        (7, "minus 50000"),
        (10, "plus chain 1000"),
        (11, "plus chain 10000"),
        (16, "equals chain 1000"),
        (17, "equals chain 10000"),
        (24, "pred nest 1000"),
        (25, "pred nest 20000"),
        (29, "not nest 1000"),
        (30, "not nest 20000"),
        (35, "long string 2000000"),
        (38, "long name 2000000"),
        (41, "long space 2000000"),
    ] {
        line("limits", index, format!("{label}: {complex}"));
    }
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
fn paths_are_chromiums() {
    passes("paths");
}

#[test]
fn axes_are_chromiums() {
    passes("axes");
}

#[test]
fn the_order_of_results_is_chromiums() {
    passes("document-order");
}

#[test]
fn node_tests_are_chromiums() {
    passes("node-tests");
}

#[test]
fn predicates_are_chromiums() {
    passes("predicates");
}

#[test]
fn functions_and_numbers_are_chromiums() {
    passes("functions");
}

#[test]
fn syntax_and_its_errors_are_chromiums() {
    passes("syntax");
}

#[test]
fn numbers_as_strings_are_chromiums() {
    passes("result-strings");
}

#[test]
fn the_interfaces_are_chromiums() {
    passes("api");
}

#[test]
fn iterators_become_invalid_as_in_chromium() {
    passes("mutation");
}

#[test]
fn names_in_html_documents_are_chromiums() {
    passes("names-html");
}

#[test]
fn names_by_context_node_are_chromiums() {
    passes("name-contexts");
}

#[test]
fn xml_documents_are_chromiums() {
    passes("xml-documents");
}

#[test]
fn limits_are_chromiums_where_chromium_answers() {
    passes("limits");
}

/// The departures are complete: `m26_exit.rs` pins this number to the map of its item.
#[test]
fn the_departures_have_the_size_of_the_map() {
    assert_eq!(departures().len(), 45, "the rows of `departures()`");
}
