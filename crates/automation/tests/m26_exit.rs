//! M26 step 9, the exit test: each of the 10 works items of M26 (`docs/roadmap.md`, "M26: DOM
//! members, XML, the 2D canvas", "M26 plan", and the sections "M26 step N: results") against its
//! tests, one module per item, with the verdict of the item. A module starts with the map: the
//! tests, the probe files and cases with the answer files, the tool runs (with the step that ran
//! them and the numbers), the hostile cases, the departures with their backlog lines, and what no
//! test checks. The pattern is `m25_exit.rs`.
//!
//! This file reads the repository's files only: it needs no Chromium, no network, no local
//! fixture, no GPU and no display, so it runs in every build. The guards check that a named
//! function is a `#[test]` (or a `family!` test, or a Python `def`) in its file (the source), not
//! that it runs in this build.
//!
//! The tool runs are those of the steps that the maps name: steps 1 to 8b (the probes in Chromium
//! 148, three equal runs each, and the hostile cases) and the exit measurements at `76f0820a`
//! (`out/m26/exit/`, local; the base is the M25 exit, `out/m25/exit/`). This step ran no tool run
//! of its own.
//!
//! # Verdicts
//!
//! | Item | Verdict |
//! |------|---------|
//! | 1. Set values of the initial-value table | met with departures: step 1; `computed-set-keywords.json` (13 cases); 46 of 52 measured values that are not one keyword differ from Chromium 148 (`OTHER_VALUES`: 46 rows) and 6 rows of `DEPARTURES`; two hostile cases |
//! | 2. Reflected members | met: step 1; `obsolete-members.json` (122 obsolete members and 44 `ARIAMixin` strings, 166 keys in the answer, no departure row); the element-reference ARIA members and a few members of `marquee`, `frame` and `Document` are in the backlog |
//! | 3. XML documents | met with departures: step 2 (ADR 0069); `dom-xml.json` (38 serializer rows), `dom-xml-documents.json`, `dom-xml-parser.json` (4 cases, 160 rows), `web-xhr-xml.json`, `web-xhr-send-document.json`, and `web-xml.json` (the 10 cases of M12) in tests now; nine hostile cases |
//! | 4. XPath 1.0 | met with departures: step 3 (ADR 0070); `dom-xpath.json`, 14 cases, 2,416 lines of rows; the departures of ADR 0070 section 4 (45 rows); seven hostile cases |
//! | 5. Fonts of scripts | met with departures: step 4 (ADR 0051 section 13); `font-faces.json`, 13 cases; six hostile cases |
//! | 6. Custom elements and forms | met with departures: steps 5a and 5b (ADR 0035, 0013 and 0037 amendments); `dom-custom-built-ins.json` (8 cases), `dom-control-members.json` (10 cases); ten hostile cases |
//! | 7. Declarative shadow roots and the view | met with departures: step 6 (ADR 0036 amendment); `dom-view-members.json`, 8 cases, 364 lines of rows; four hostile cases |
//! | 8. 2D canvas text and paths | met with departures: step 7 (ADR 0071 sections 1 to 4); `canvas-2d-text-paths.json`, 26 cases, with a tolerance file; seven hostile cases |
//! | 9. 2D canvas effects and exports | met with departures: step 8a (`canvas-2d-effects.json`, 11 cases, a tolerance file, five hostile cases) and step 8b (`canvas-2d-bitmaps.json`, 16 cases, seven hostile cases, the `OffscreenCanvas` and `createImageBitmap` rows of `web-osm-gaps.json`); ADR 0071 sections 5 to 10 |
//! | 10. Exit | met: measured at `76f0820a` (`out/m26/exit/`): page fixtures 14 of 14 equal to the M25 exit; JavaScript fixtures 17 equal or higher; hostile set: default build 945 cases, 900 ok, the known failure `nest-div-100000`, 43 skipped, `pointer-lock-motion` failed once under load; media build 42 of 42; WebGL build 10 of 10 |
//!
//! # The tests of this file
//!
//! - [`guards::every_test_of_the_map_exists`]: each test that a map or a probe part names is a
//!   `#[test]` (Rust; also a `family!` test), or a `def` (Python), in its file; each named file
//!   exists.
//! - [`guards::every_probe_case_has_its_answer_and_a_test`]: every case of the 15 probe files
//!   that M26 added (`git diff --name-status e87e0e12 HEAD -- tools/probes`: 128 cases in all) is
//!   claimed by one part of its map, has its answer (Chromium 148) with rows, and has a test that
//!   names the probe file and the answer file; each answer file holds exactly the cases of its
//!   probe file. `web-xml.json` (M12, answers added in M26) is checked the same way.
//! - [`guards::the_departure_tables_have_the_sizes_of_the_maps`]: the rows of the departure
//!   tables and tolerance files of the probe tests, and the number of rows that the tests whose
//!   departures are code build (`assert_eq!(departures().len(), N, ...)` in each of them).
//! - [`guards::the_backlog_lines_of_the_maps_exist`]: each departure that a map gives to the
//!   backlog has its item in the backlog of `docs/roadmap.md`.
//! - [`guards::the_hostile_cases_are_exactly_the_named_ones`]: the 57 cases of the 10 hostile
//!   files of M26.
//! - [`guards::the_answers_have_the_counts_of_the_verdicts`]: the keys of `obsolete-members.json`
//!   and the lines of two answer files.
//! - [`guards::the_scores_of_the_fixtures_are_at_least_the_ones_of_item_10`]: the 14 rows of
//!   `fixtures/scores.json`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
// The module docs name `OffscreenCanvas`, `ElementInternals` and others as the text of the maps.
#![allow(clippy::doc_markdown)]

mod common;

/// A test that a map names: the file and the function.
type Named = (&'static str, &'static str);

/// The cases of a probe file that one cover serves: a name, or `*`
/// for all that no earlier part claims. The first part that fits claims a case.
struct Part {
    cases: &'static str,
    count: usize,
    tests: &'static [Named],
}

/// A probe file that an item owns: Chromium's answer file (`""`: the test holds the values), the
/// number of its distinct cases and its parts.
struct Probe {
    file: &'static str,
    answers: &'static str,
    count: usize,
    parts: &'static [Part],
}

// The test files that many parts name.
const SET_KEYWORDS: &str = "crates/engine/tests/computed_set_keywords.rs";
const OBSOLETE: &str = "crates/engine/tests/obsolete_members.rs";
const XML_DOCUMENTS: &str = "crates/engine/tests/dom_xml_documents.rs";
const XML_PARSER: &str = "crates/engine/tests/dom_xml_parser.rs";
const XHR_DOCUMENTS: &str = "crates/engine/tests/xhr_documents.rs";
const XPATH: &str = "crates/engine/tests/dom_xpath.rs";
const FONT_FACES: &str = "crates/engine/tests/font_faces.rs";
const BUILT_INS: &str = "crates/engine/tests/dom_custom_built_ins.rs";
const CONTROLS: &str = "crates/engine/tests/dom_control_members.rs";
const VIEW: &str = "crates/engine/tests/dom_view_members.rs";
const TEXT_PATHS: &str = "crates/engine/tests/canvas_text_paths.rs";
const EFFECTS: &str = "crates/engine/tests/canvas_effects.rs";
const BITMAPS: &str = "crates/engine/tests/canvas_bitmaps.rs";
const OSM_GAPS: &str = "crates/automation/tests/osm_gaps.rs";

// The hostile files of M26 (each one is checked by `the_hostile_cases_are_exactly_the_named_ones`).
const SET_KEYWORDS_PY: &str = "tools/swbtools/hostile_cases/set_keywords.py";
const XML_PY: &str = "tools/swbtools/hostile_cases/xml_documents.py";
const XPATH_PY: &str = "tools/swbtools/hostile_cases/xpath.py";
const FONT_PY: &str = "tools/swbtools/hostile_cases/font_faces.py";
const INTERNALS_PY: &str = "tools/swbtools/hostile_cases/custom_internals.py";
const CONTROLS_PY: &str = "tools/swbtools/hostile_cases/control_members.py";
const ROOTS_PY: &str = "tools/swbtools/hostile_cases/declarative_roots.py";
const PATHS_PY: &str = "tools/swbtools/hostile_cases/canvas_paths.py";
const EFFECTS_PY: &str = "tools/swbtools/hostile_cases/canvas_effects.py";
const BITMAPS_PY: &str = "tools/swbtools/hostile_cases/canvas_bitmaps.py";

// ----- Item 1: the set values of the initial-value table -----

mod item1_set_keywords {
    //! Works item 1: `getComputedStyle` gives the value that the cascade chose for a property of
    //! the initial-value table when the value is one of the property's keywords (or a CSS-wide
    //! keyword, or comes through `all`), with the inheritance of the property, as Chromium 148
    //! does (ADR 0067 amendment, `style/src/set_keywords.rs`). Other values keep the initial
    //! value. `CSS.supports`, `@supports` and `element.style` still say that swb does not know the
    //! property. Verdict: **met with departures**.
    //!
    //! The probe: `computed-set-keywords.json` (13 cases, answers
    //! `crates/engine/tests/data/computed-set-keywords.json`, three equal runs; step 1).
    //! `computed_set_keywords.rs` runs each case in its own test (style attributes, rules in upper
    //! case, inheritance, the CSS-wide keywords, the cascade, invalid values, shorthands and
    //! prefixed names, `all` also in layers, a color alone in `text-emphasis`, pseudo-elements,
    //! restyle) and the rest in `other_values_read_the_initial_value` (the values that are not
    //! one keyword) and `detection_still_says_that_the_property_is_unknown`. Unit tests:
    //! `style/src/set_keywords.rs` (the tables, the case of keywords, `text-emphasis`,
    //! `font-synthesis`).
    //!
    //! The tool runs: step 1 (the probe in Chromium 148 and in swb, the snapshots byte equal, the
    //! style stage of the Wikipedia fixture unchanged; the hostile cases below).
    //!
    //! Departures, with their backlog line ("Initial values (M25 step 4, ADR 0067)"):
    //! `DEPARTURES` in `computed_set_keywords.rs` has 6 rows (`element.style.cssText` drops the
    //! property that swb does not know, in the `restyle` case; the rules of `::first-line` do not
    //! apply; `-webkit-line-break` is not linked with `line-break`), and `OTHER_VALUES` has 46 rows:
    //! 46 of the 52 values that are not one keyword (lengths, colors, strings, lists, two
    //! keywords) that Chromium keeps and swb reads as the initial value.
    //!
    //! Hostile: `set_keywords.py`, 2 cases: 6,000 rules with combinations of properties and keywords,
    //! and a deep chain of inheritance.
    //!
    //! What no test checks: the cost of the set value of one element (step 1 measured the style
    //! stage of the Wikipedia fixture once; no timing test).

    use super::{Named, SET_KEYWORDS, SET_KEYWORDS_PY};

    pub(super) const TESTS: &[Named] = &[
        (SET_KEYWORDS, "every_keyword_in_a_style_attribute"),
        (SET_KEYWORDS, "every_keyword_in_a_rule_in_upper_case"),
        (SET_KEYWORDS, "inheritance_of_each_property"),
        (SET_KEYWORDS, "css_wide_keywords"),
        (SET_KEYWORDS, "the_cascade"),
        (SET_KEYWORDS, "invalid_values_drop_the_declaration"),
        (SET_KEYWORDS, "shorthands_and_prefixed_names"),
        (SET_KEYWORDS, "the_all_shorthand"),
        (SET_KEYWORDS, "the_all_shorthand_in_layers"),
        (SET_KEYWORDS, "text_emphasis_with_a_color_alone"),
        (SET_KEYWORDS, "pseudo_elements"),
        (SET_KEYWORDS, "restyle_after_changes"),
        (SET_KEYWORDS, "other_values_read_the_initial_value"),
        (
            SET_KEYWORDS,
            "detection_still_says_that_the_property_is_unknown",
        ),
        (
            "crates/style/src/set_keywords.rs",
            "the_tables_are_sorted_and_consistent",
        ),
        (
            "crates/style/src/set_keywords.rs",
            "a_keyword_parses_in_any_case_and_other_values_follow_the_table",
        ),
        (
            "crates/style/src/set_keywords.rs",
            "a_color_alone_in_text_emphasis_resets_the_style",
        ),
        (
            "crates/style/src/set_keywords.rs",
            "the_font_synthesis_shorthand_sets_three_slots",
        ),
    ];

    /// Hostile: `set_keywords.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (SET_KEYWORDS_PY, "set_keywords_6000_rules"),
        (SET_KEYWORDS_PY, "set_keywords_deep_chain"),
    ];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/computed-set-keywords.json",
        "crates/engine/tests/data/computed-set-keywords.json",
        "docs/adr/0067-rule-lookup-exif-conic-gradients-initial-values.md",
    ];
}

// ----- Item 2: reflected members -----

mod item2_reflected_members {
    //! Works item 2: the obsolete members of the element interfaces (HTML Standard, "Obsolete
    //! features", with frames and `marquee`) and `ARIAMixin` (`role` and the `aria*` members that
    //! reflect a string) on `Element` (`crates/web/idl/html-obsolete.idl`, `aria.idl`; fork
    //! 4e721b24, measured again). Verdict: **met**.
    //!
    //! The probe: `obsolete-members.json` (1 case, `reflection`; answers
    //! `crates/engine/tests/data/obsolete-members.json`, three equal runs; step 1): each of the
    //! 122 obsolete members and the 44 string members of `ARIAMixin` gets 8 to 13 values, a content
    //! attribute set, empty and removed, and the answer is what the member and the attribute say
    //! after each step (166 keys). `obsolete_members.rs` compares every key with Chromium 148; its
    //! `DEPARTURES` has no row (a guard of this file pins that).
    //!
    //! The tool run: step 1. No hostile case: a reflected member is a getter and a setter of a
    //! content attribute, with no state of its own.
    //!
    //! Not done, with the backlog lines ("Obsolete members and ARIA (M26 step 1)", "`Document` has
    //! no named properties"): the `behavior`, `direction`, `loop`, `scrollAmount`, `scrollDelay`,
    //! `start()` and `stop()` of `marquee`, `contentDocument` and `contentWindow` of
    //! `HTMLFrameElement`, `clear()`, `captureEvents()` and `releaseEvents()` of `Document`, the
    //! element-reference ARIA members, and the named properties of `Document`. The probe does not
    //! ask for them.
    //!
    //! What no test checks: the reflection of members that no step of the probe sets (it sets
    //! each member to 8 to 13 values).

    use super::{Named, OBSOLETE};

    pub(super) const TESTS: &[Named] = &[(OBSOLETE, "the_members_reflect_as_in_chromium")];

    pub(super) const FILES: &[&str] = &[
        "tools/probes/obsolete-members.json",
        "crates/engine/tests/data/obsolete-members.json",
        "crates/web/idl/html-obsolete.idl",
        "crates/web/idl/aria.idl",
    ];
}

// ----- Item 3: XML documents -----

mod item3_xml {
    //! Works item 3: `createDocument()`, `new Document()`, `XMLDocument`, `CDATASection` nodes,
    //! `XMLSerializer`; `innerHTML` and `outerHTML` read as XML in an XML document; `DOMParser`
    //! parses `text/xml`, `application/xml`, `application/xhtml+xml` and `image/svg+xml` with a
    //! parser in `swb-dom` (two passes, no recursion, a depth bound, entities of plain text only,
    //! nothing loaded from the network, Chromium's error document); `responseXML`,
    //! `responseType = "document"` and `send(document)` of `XMLHttpRequest` (ADR 0069). Verdict:
    //! **met with departures**.
    //!
    //! The probes (Chromium 148, three equal runs; step 2): `dom-xml.json` (`xml-members`, 38
    //! rows: `XMLSerializer` and the documents of scripts) and `dom-xml-documents.json`
    //! (`documents`, 43 rows: the members, the markup and the nodes of XML documents), both in
    //! `dom_xml_documents.rs`; `dom-xml-parser.json` (4 cases, 160 rows: `trees`, `namespaces`,
    //! `errors`, `limits`), `web-xhr-xml.json` (`response-documents`: the MIME types that make a
    //! response document) and `web-xml.json` (the 10 cases of M12, with answers since step 2),
    //! all in `dom_xml_parser.rs`; `web-xhr-send-document.json` (`send-document`), which
    //! `xhr_documents.rs` runs with the script of the case and the values of Chromium in the test
    //! (no answer file: the log of the probe server holds them). Unit tests: `dom/src/xml.rs`
    //! (`CDATASection` nodes), `dom/src/xml/build.rs` and `parse_tests.rs` (the events, the
    //! bounds, no panic on any text), `dom_cdata.rs`.
    //!
    //! The tool runs: step 2 (the probes; the fork's 160 parser rows and 38 serializer rows give
    //! the same values in Chromium 148 as in Chrome 159). Hostile: `xml_documents.py`, 9 cases:
    //! a huge text, the node limit, bounds, entity bombs, a deep tree in the serializer,
    //! namespaces in the serializer, the `innerHTML` setter, an error at the end of a long text,
    //! `CDATASection` nodes.
    //!
    //! Departures, with their backlog line ("XML documents (M26 step 2, ADR 0069) differ from
    //! Chromium 148"): the rows of `departures()` in `dom_xml_parser.rs` (20, from 8 `add` calls, 7
    //! message rows of the report and a loop) and `dom_xml_documents.rs` (1 row): the internal
    //! subset, errors of Namespaces in XML, a start tag that the text cuts, an SVG document
    //! element with an error, a depth of 512, a lone surrogate, the messages of the report
    //! (libxml2's are not swb's).
    //!
    //! What no test checks: the URL of the document of an `XMLHttpRequest` (ADR 0069 section 8: the
    //! window's, as for HTML documents); `XMLSerializer` of a node of another document (a
    //! `TypeError`, no probe row).

    use super::{Named, XHR_DOCUMENTS, XML_DOCUMENTS, XML_PARSER, XML_PY};

    pub(super) const TESTS: &[Named] = &[
        (
            XML_DOCUMENTS,
            "the_serializer_and_the_documents_of_scripts_are_chromiums",
        ),
        (
            XML_DOCUMENTS,
            "the_members_markup_and_nodes_of_xml_documents_are_chromiums",
        ),
        (XML_PARSER, "well_formed_documents_have_chromiums_nodes"),
        (XML_PARSER, "names_have_their_namespaces"),
        (XML_PARSER, "the_first_error_is_reported_in_the_document"),
        (XML_PARSER, "nothing_is_loaded_and_no_script_runs"),
        (
            XML_PARSER,
            "the_xml_of_the_osm_api_and_the_types_of_domparser",
        ),
        (
            XML_PARSER,
            "namespaces_serializer_and_create_document_of_m12",
        ),
        (XML_PARSER, "response_xml_and_fetch_of_m12"),
        (XML_PARSER, "a_response_is_a_document_by_its_mime_type"),
        (XHR_DOCUMENTS, "a_document_is_sent_as_its_serialization"),
        (
            "crates/engine/tests/dom_cdata.rs",
            "the_nodes_of_xml_documents_include_cdata_sections",
        ),
        (
            "crates/dom/src/xml.rs",
            "a_cdata_section_is_a_text_node_of_the_set",
        ),
        (
            "crates/dom/src/xml.rs",
            "clones_equality_splits_and_normalize_keep_the_kind",
        ),
        ("crates/dom/src/xml.rs", "a_moved_cdata_section_stays_one"),
        (
            "crates/dom/src/xml.rs",
            "declarations_default_to_the_kind_of_the_document",
        ),
        (
            "crates/dom/src/xml.rs",
            "a_fragment_is_parsed_in_the_scope_of_its_context",
        ),
        (
            "crates/dom/src/xml/build.rs",
            "a_document_has_the_nodes_of_its_text",
        ),
        (
            "crates/dom/src/xml/build.rs",
            "the_document_is_an_xml_document_of_its_type",
        ),
        (
            "crates/dom/src/xml/build.rs",
            "an_error_is_reported_in_the_document",
        ),
        (
            "crates/dom/src/xml/build.rs",
            "scripts_of_the_document_never_run",
        ),
        (
            "crates/dom/src/xml/build.rs",
            "a_document_over_the_limits_adds_nothing",
        ),
        (
            "crates/dom/src/xml/build.rs",
            "deep_and_wide_documents_are_built_without_recursion",
        ),
        (
            "crates/dom/src/xml/parse_tests.rs",
            "the_events_of_documents",
        ),
        (
            "crates/dom/src/xml/parse_tests.rs",
            "entities_of_plain_text",
        ),
        (
            "crates/dom/src/xml/parse_tests.rs",
            "entities_of_a_document_type",
        ),
        (
            "crates/dom/src/xml/parse_tests.rs",
            "the_bounds_of_a_document",
        ),
        (
            "crates/dom/src/xml/parse_tests.rs",
            "no_text_makes_the_parser_panic",
        ),
    ];

    /// Hostile: `xml_documents.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (XML_PY, "dom_parser_xml_huge_js_on"),
        (XML_PY, "dom_parser_xml_node_limit_js_on"),
        (XML_PY, "dom_parser_xml_bounds_js_on"),
        (XML_PY, "dom_parser_xml_entity_bombs_js_on"),
        (XML_PY, "xml_serializer_deep_tree_js_on"),
        (XML_PY, "xml_serializer_namespaces_js_on"),
        (XML_PY, "xml_inner_html_setter_js_on"),
        (XML_PY, "dom_parser_xml_error_at_the_end_js_on"),
        (XML_PY, "xml_cdata_sections_js_on"),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0069-xml-documents-serializer-and-parser.md",
        "crates/dom/src/xml/serialize.rs",
        "crates/web/src/dom/xml.rs",
    ];
}

// ----- Item 4: XPath -----

mod item4_xpath {
    //! Works item 4: `document.evaluate()`, `XPathEvaluator`, `XPathExpression`, `XPathResult`,
    //! `createExpression()` and `createNSResolver()` (ADR 0070, `swb_dom::xpath`), with limits on
    //! the text, the nesting and the work of one evaluation (1 MiB of text, a nesting of 128, a
    //! tree height of 256, 50,000,000 units of work and 64 MiB held per evaluation). Verdict:
    //! **met with departures**.
    //!
    //! The probe: `dom-xpath.json` (14 cases, 2,416 lines of rows; answers
    //! `crates/engine/tests/data/dom-xpath.json`, three equal runs; step 3). `dom_xpath.rs` has a
    //! test for each case: paths, axes, the order of results, node tests, predicates, functions
    //! and numbers, syntax and its errors, numbers as strings, the interfaces, iterators that
    //! become invalid, names in HTML documents, names by context node, XML documents, the limits
    //! where Chromium answers. Chromium 148's rules where they differ from XPath 1.0 are in
    //! the rows (names in HTML and XML documents, the order of `//name`, `number()` white space,
    //! `round(-0)`, the order of errors and resolver calls, `id()` and `lang()`). Unit tests:
    //! `dom/src/xpath/tests.rs` and `eval.rs` (the same rules, and the limits).
    //!
    //! The tool run: step 3 (the probe). Hostile: `xpath.py`, 7 cases: deep nesting, long
    //! expressions, many evaluations on a big page, a quadratic union, the string value of a huge
    //! document, a resolver that evaluates again, an iterator over a changing document.
    //!
    //! Departures: `dom_xpath.rs` makes them with 45 rows, from 9 `line` calls and 3 loops (ADR 0070 section 4;
    //! no backlog line): `namespace-uri()` of a node without a namespace is the empty string (a
    //! null string in Chromium), strings hold no lone surrogate, an `Attr` without an owner is no
    //! context node, iterators become invalid for changes of the tree only (not for clones,
    //! imports and control writes), and the limits of ADR 0070 section 3, for the rows that
    //! Chromium answers (Chromium has no limit that it reports and crashes at 100,000 operators).
    //!
    //! What no test checks: the limits against Chromium above its stack (Chromium crashes there);
    //! the time of an evaluation (the hostile cases end it at the work limit in about a second).

    use super::{Named, XPATH, XPATH_PY};

    pub(super) const TESTS: &[Named] = &[
        (XPATH, "paths_are_chromiums"),
        (XPATH, "axes_are_chromiums"),
        (XPATH, "the_order_of_results_is_chromiums"),
        (XPATH, "node_tests_are_chromiums"),
        (XPATH, "predicates_are_chromiums"),
        (XPATH, "functions_and_numbers_are_chromiums"),
        (XPATH, "syntax_and_its_errors_are_chromiums"),
        (XPATH, "numbers_as_strings_are_chromiums"),
        (XPATH, "the_interfaces_are_chromiums"),
        (XPATH, "iterators_become_invalid_as_in_chromium"),
        (XPATH, "names_in_html_documents_are_chromiums"),
        (XPATH, "names_by_context_node_are_chromiums"),
        (XPATH, "xml_documents_are_chromiums"),
        (XPATH, "limits_are_chromiums_where_chromium_answers"),
        ("crates/dom/src/xpath/eval.rs", "limits"),
        (
            "crates/dom/src/xpath/eval.rs",
            "chains_and_nesting_share_one_limit",
        ),
        ("crates/dom/src/xpath/eval.rs", "many_nodes"),
        ("crates/dom/src/xpath/eval.rs", "hidden_walks_are_work"),
        ("crates/dom/src/xpath/eval.rs", "held_bytes_are_limited"),
        (
            "crates/dom/src/xpath/tests.rs",
            "the_order_of_tokens_decides_between_names_and_operators",
        ),
        (
            "crates/dom/src/xpath/tests.rs",
            "a_union_over_many_contexts_is_in_document_order",
        ),
        (
            "crates/dom/src/xpath/tests.rs",
            "the_version_of_a_document_grows_with_the_changes_of_its_tree_only",
        ),
    ];

    /// Hostile: `xpath.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (XPATH_PY, "xpath_deep_nesting_js_on"),
        (XPATH_PY, "xpath_long_expressions_js_on"),
        (XPATH_PY, "xpath_big_page_many_evaluations_js_on"),
        (XPATH_PY, "xpath_quadratic_union_js_on"),
        (XPATH_PY, "xpath_string_of_huge_document_js_on"),
        (XPATH_PY, "xpath_resolver_evaluates_again_js_on"),
        (XPATH_PY, "xpath_iterator_over_changing_dom_js_on"),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0070-xpath-1-0.md",
        "crates/web/src/xpath.rs",
        "crates/dom/src/xpath/mod.rs",
    ];
}

// ----- Item 5: fonts of scripts -----

mod item5_fonts {
    //! Works item 5: `new FontFace()` with a URL or a buffer, the descriptors as Chromium 148
    //! reads them back, `loaded`, `load()` and `status`; `FontFaceSet` is an `EventTarget` and a
    //! `setlike` (`add`, `delete`, `clear`, `has`, `forEach`, the events `loading`, `loadingdone`
    //! and `loadingerror`), without `length` and `item`; the faces of scripts take part in text
    //! and canvas matching while they are in the set (ADR 0051 section 13 amendment). Limits:
    //! 4,096 faces and 256 MiB of buffers per document, 32 MiB per buffer, 4,096 waiting `load()`
    //! calls. A missing `font-weight` or `font-style` descriptor matches as `normal`, also for the
    //! faces of rules. Verdict: **met with departures**.
    //!
    //! The probe: `font-faces.json` (13 cases; answers `crates/engine/tests/data/font-faces.json`,
    //! three equal runs; step 4), one test each in `font_faces.rs`: constructor errors,
    //! descriptors, sources, loads of URLs and of buffers, events, the set, `check()` and `load()`
    //! of the set, text that uses the faces, frames and the base URL, many faces (`hostile-small`),
    //! the composite font of a rule face with an initial descriptor, and the rows of the
    //! descriptors. Unit tests: `style/src/font_face/script.rs` (the descriptors read back),
    //! `text/tests/web_fonts.rs` (script faces match while attached), `canvas_text.rs` (the set has
    //! no `length` and `item`) and the `setlike` output of the generator in `webidl`.
    //!
    //! The tool runs: step 4 (the probe; the snapshots byte equal; the fix round measured 4,096
    //! waiting `load()` calls at 1.8 s and 107 MiB). Hostile: `font_faces.py`, 6 cases: 10,000
    //! faces, 300 MiB of buffers in pieces, buffers that are no font, `load()` in a loop, churn
    //! while text lays out, many pending loads on a stalled server.
    //!
    //! Departures, with their backlog line ("Fonts of scripts (M26 step 4, ADR 0051 section 13"):
    //! 13 rows of `departures()` in `font_faces.rs` (`FontFaceSet` is a global; `calc()`
    //! descriptors read back as written, and a sign, `oblique 1turn`, a `calc()` stretch and a
    //! variation setting without a value are not parsed; the parent of the prototype of the set's
    //! iterators; `url(` without `)`; faces of other documents in frames; rule face objects are
    //! not made again after a sheet change).
    //!
    //! What no test checks: `FontFace` in workers (missing, backlog of item 9).

    use super::{FONT_FACES, FONT_PY, Named};

    pub(super) const TESTS: &[Named] = &[
        (FONT_FACES, "constructor_errors_are_chromiums"),
        (FONT_FACES, "descriptors_are_chromiums"),
        (FONT_FACES, "sources_are_chromiums"),
        (FONT_FACES, "loads_of_urls_are_chromiums"),
        (FONT_FACES, "loads_of_buffers_are_chromiums"),
        (FONT_FACES, "events_are_chromiums"),
        (FONT_FACES, "the_set_is_chromiums"),
        (FONT_FACES, "check_and_load_of_the_set_are_chromiums"),
        (FONT_FACES, "text_uses_the_faces_as_in_chromium"),
        (FONT_FACES, "frames_and_the_base_url_are_chromiums"),
        (FONT_FACES, "many_faces_are_handled_as_in_chromium"),
        (
            FONT_FACES,
            "faces_of_rules_with_an_initial_descriptor_are_one_composite_font",
        ),
        (FONT_FACES, "descriptor_rows_are_chromiums"),
        (
            "crates/engine/tests/canvas_text.rs",
            "the_set_is_a_set_of_faces_without_length_and_item",
        ),
        (
            "crates/style/src/font_face/script.rs",
            "descriptors_read_back",
        ),
        (
            "crates/style/src/font_face/script.rs",
            "settings_read_back_as_written",
        ),
        (
            "crates/style/src/font_face/script.rs",
            "a_descriptor_changes_the_face",
        ),
        ("crates/style/src/font_face/script.rs", "sources_of_scripts"),
        (
            "crates/style/src/font_face/script.rs",
            "family_names_read_back",
        ),
        (
            "crates/text/tests/web_fonts.rs",
            "script_faces_match_while_they_are_attached",
        ),
        (
            "crates/text/tests/web_fonts.rs",
            "rule_faces_with_a_missing_and_an_initial_descriptor_are_one_composite_font",
        ),
        ("crates/webidl/src/lib.rs", "output_of_a_setlike"),
    ];

    /// Hostile: `font_faces.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (FONT_PY, "font_faces_10000_faces_js_on"),
        (FONT_PY, "font_faces_300_mib_in_pieces_js_on"),
        (FONT_PY, "font_faces_buffers_that_are_no_font_js_on"),
        (FONT_PY, "font_faces_load_in_a_loop_js_on"),
        (FONT_PY, "font_faces_churn_while_text_lays_out_js_on"),
        (
            FONT_PY,
            "font_faces_many_pending_loads_on_a_stalled_server_js_on",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0051-canvas-2d.md",
        "crates/web/src/font_loading.rs",
    ];
}

// ----- Item 6: custom elements and forms -----

mod item6_custom_elements_forms {
    //! Works item 6: customized built-in elements (`extends`, `is`), `ElementInternals` and
    //! form-associated custom elements (`setFormValue`, validity, labels, `states` with
    //! `:state()`, the ARIA members) (step 5a, ADR 0035 amendment); `valueAsNumber`,
    //! `valueAsDate`, `stepUp()` and `stepDown()` on `input`, `command` and `commandfor` with
    //! `CommandEvent` (step 5b, ADR 0013 and 0037 amendments). Limits: 4,096 states and 1 MiB per
    //! element, 64 MiB per arena, 64 MiB of submission values per document. Verdict:
    //! **met with departures**.
    //!
    //! The probes (Chromium 148, three equal runs): `dom-custom-built-ins.json` (8 cases: built-in
    //! elements, internals, the submit log, the callbacks with forms and fieldsets, `:state()`,
    //! the names that `define()` can extend, `is` values, internals that move between documents;
    //! `dom_custom_built_ins.rs`) and `dom-control-members.json` (10 cases: `valueAsNumber` and
    //! its setter, the `valueAsDate` setter, `stepUp()` and `stepDown()`, misaligned and
    //! out-of-range values, the command members, the type of a button, activation, the order of
    //! events, commands across trees; `dom_control_members.rs`). Unit tests: `dom/src/custom.rs`,
    //! `internals.rs` and `microsyntax.rs`, `engine/src/forms/custom.rs` and `numbers.rs`,
    //! `web/src/custom_elements/forms.rs` (linear time for many controls and detached chains),
    //! the `:state()` selector in `css/src/selector/parse.rs` and the dialog test of step 5b.
    //!
    //! The tool runs: steps 5a and 5b (the probes; GitHub's tests pass without the `command`
    //! polyfill; the fix round measured a DOM change outside the document at 23 ms for a chain of
    //! 30,000, from 3.9 s). Hostile: `custom_internals.py`, 6 cases (100,000 form controls with
    //! changes, 10,000 states, a 100 MiB form value, `define()` with every name, a detached chain
    //! bottom up, a big form data) and `control_members.py`, 4 cases (extreme steps, extreme
    //! dates, 100,000 buttons that command one popover, a handler that removes the button and
    //! its target).
    //!
    //! Departures: `dom_custom_built_ins.rs` makes 2 (`fencedframe` and `geolocation` are no
    //! element in swb); `dom_control_members.rs` makes 11 rows (the type of a button after
    //! a script removes its command: 9 rows; decimal steps of large numbers: 2 rows). Backlog
    //! lines: "The control members (M26 step 5b", "`:state()` restyles the whole document", "Custom
    //! elements, missing (ADR 0035".
    //!
    //! What no test checks: the cost of `:state()` (the backlog item names a restyle of the whole
    //! document at each change); `formStateRestoreCallback` is never called.

    use super::{BUILT_INS, CONTROLS, CONTROLS_PY, INTERNALS_PY, Named};

    pub(super) const TESTS: &[Named] = &[
        (BUILT_INS, "customized_built_in_elements_are_chromiums"),
        (BUILT_INS, "element_internals_are_chromiums"),
        (BUILT_INS, "form_associated_elements_submit_as_in_chromium"),
        (
            BUILT_INS,
            "form_callbacks_follow_forms_and_fieldsets_as_in_chromium",
        ),
        (BUILT_INS, "the_state_pseudo_class_is_chromiums"),
        (
            BUILT_INS,
            "the_elements_that_define_can_extend_are_chromiums",
        ),
        (BUILT_INS, "is_values_are_chromiums"),
        (
            BUILT_INS,
            "internals_move_with_their_element_between_documents",
        ),
        (CONTROLS, "value_as_number_and_value_as_date_are_chromiums"),
        (CONTROLS, "value_as_number_setter_is_chromiums"),
        (CONTROLS, "value_as_date_setter_is_chromiums"),
        (CONTROLS, "step_up_and_step_down_are_chromiums"),
        (
            CONTROLS,
            "step_of_misaligned_and_out_of_range_values_is_chromiums",
        ),
        (CONTROLS, "command_members_are_chromiums"),
        (CONTROLS, "button_type_with_commands_is_chromiums"),
        (CONTROLS, "commands_run_as_in_chromium"),
        (CONTROLS, "command_events_are_ordered_as_in_chromium"),
        (CONTROLS, "commands_across_trees_are_chromiums"),
        ("crates/css/src/selector/parse.rs", "custom_state_selectors"),
        ("crates/dom/src/custom.rs", "is_values"),
        ("crates/dom/src/custom.rs", "definitions_of_built_ins"),
        (
            "crates/dom/src/internals.rs",
            "internals_restyle_and_have_a_limit",
        ),
        ("crates/dom/src/internals.rs", "an_arena_has_a_limit"),
        ("crates/dom/src/microsyntax.rs", "floats"),
        (
            "crates/engine/src/forms/custom.rs",
            "the_entry_list_has_the_values_of_custom_elements",
        ),
        (
            "crates/engine/src/forms/custom.rs",
            "submission_values_have_a_total",
        ),
        (
            "crates/web/src/custom_elements/forms.rs",
            "many_controls_are_linear",
        ),
        (
            "crates/web/src/custom_elements/forms.rs",
            "detached_chains_are_linear",
        ),
        (
            "crates/web/src/custom_elements/forms.rs",
            "a_fieldset_disables_its_controls",
        ),
        ("crates/engine/src/forms/numbers.rs", "extreme_numbers"),
        (
            "crates/engine/src/forms/numbers.rs",
            "steps_stay_in_the_range_of_a_double",
        ),
        (
            "crates/dom/src/top_layer/tests/dialog.rs",
            "close_from_a_button_names_it_as_the_toggle_source",
        ),
    ];

    /// Hostile: `custom_internals.py` and `control_members.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (
            INTERNALS_PY,
            "ce_internals_100000_form_controls_with_changes",
        ),
        (INTERNALS_PY, "ce_internals_10000_states"),
        (INTERNALS_PY, "ce_internals_set_form_value_100_mib"),
        (INTERNALS_PY, "ce_define_extends_every_name"),
        (INTERNALS_PY, "ce_internals_detached_chain_bottom_up"),
        (INTERNALS_PY, "ce_internals_set_form_value_big_form_data"),
        (CONTROLS_PY, "control_step_extreme_loop"),
        (CONTROLS_PY, "control_value_as_date_extreme_dates"),
        (CONTROLS_PY, "control_commands_100000_buttons_one_popover"),
        (
            CONTROLS_PY,
            "control_commands_handler_removes_button_and_target",
        ),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0035-custom-elements.md",
        "docs/adr/0013-forms.md",
        "docs/adr/0037-top-layer.md",
        "crates/web/src/html/command.rs",
        "crates/web/src/html/numbers.rs",
    ];
}

// ----- Item 7: declarative shadow roots and the view -----

mod item7_roots_and_view {
    //! Works item 7: `setHTMLUnsafe()`, `Document.parseHTMLUnsafe()` and `getHTML()` with
    //! declarative shadow roots (ADR 0036 amendment); `checkVisibility()`,
    //! `scrollIntoViewIfNeeded()`, `caretRangeFromPoint()`, `caretPositionFromPoint()`,
    //! `CaretPosition`, `x` and `y` of images; `Document.lastModified`, `dir` and the body colors.
    //! Verdict: **met with departures**.
    //!
    //! The probe: `dom-view-members.json` (8 cases, 364 lines of rows; answers
    //! `crates/engine/tests/data/dom-view-members.json`, three equal runs; step 6), one test each
    //! in `dom_view_members.rs`: declarative roots, unsafe HTML, `checkVisibility()`,
    //! `scrollIntoViewIfNeeded()`, carets, `x` and `y` of images, the members of `Document` and
    //! `lastModified` of a response. Unit tests: `dom/src/shadow/declarative.rs` (depth, the first
    //! template with a mode, flags, `attachShadow()` after a declarative root, `getHTML()`).
    //!
    //! The tool run: step 6 (the probe). Hostile: `declarative_roots.py`, 4 cases: 100,000 nested
    //! templates, `setHTMLUnsafe()` in a loop on a large tree, `getHTML()` of a deep tree with
    //! roots, the view members in a loop on a large page.
    //!
    //! Departures, with their backlog line ("Declarative roots and view members (M26 step 6, ADR
    //! 0036 amendment)", "Shadow DOM, missing APIs"): 13 rows in
    //! `dom_view_members.rs` (7 `line` calls and a loop of 6 rows): `lastModified` ignores the header (6 rows); `setHTMLUnsafe()` in an
    //! XML document parses XML; a link color change restyles existing links; a depth of 511 below
    //! the context element; an `area` in `checkVisibility()`; off-screen `content-visibility:
    //! auto` boxes; a hidden frame still has boxes. The carets work only in the window's document
    //! and cap the children of a level at 4,096.
    //!
    //! What no test checks: declarative roots made by the parser of the page (not in M26, backlog).

    use super::{Named, ROOTS_PY, VIEW};

    pub(super) const TESTS: &[Named] = &[
        (VIEW, "declarative_roots_are_chromiums"),
        (
            VIEW,
            "set_html_unsafe_get_html_and_parse_html_unsafe_are_chromiums",
        ),
        (VIEW, "check_visibility_is_chromiums"),
        (VIEW, "scroll_into_view_if_needed_is_chromiums"),
        (VIEW, "carets_at_a_point_are_chromiums"),
        (VIEW, "x_and_y_of_images_are_chromiums"),
        (VIEW, "document_members_are_chromiums"),
        (VIEW, "last_modified_of_a_response_is_chromiums"),
        ("crates/dom/src/shadow/declarative.rs", "deep"),
        (
            "crates/dom/src/shadow/declarative.rs",
            "the_first_template_with_a_mode_wins",
        ),
        (
            "crates/dom/src/shadow/declarative.rs",
            "flags_are_boolean_attributes_and_slot_assignment_is_ignored",
        ),
        (
            "crates/dom/src/shadow/declarative.rs",
            "a_template_that_cannot_make_a_root_stays",
        ),
        (
            "crates/dom/src/shadow/declarative.rs",
            "attach_shadow_uses_a_declarative_root_of_its_mode_again",
        ),
        (
            "crates/dom/src/shadow/declarative.rs",
            "get_html_writes_the_roots_that_the_options_name",
        ),
    ];

    /// Hostile: `declarative_roots.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (ROOTS_PY, "roots_100000_nested_templates"),
        (ROOTS_PY, "roots_set_html_unsafe_loop_on_large_tree"),
        (ROOTS_PY, "roots_get_html_deep_tree_with_roots"),
        (ROOTS_PY, "roots_view_members_loop_on_large_page"),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0036-shadow-dom.md",
        "crates/web/src/caret.rs",
        "crates/web/src/dom/unsafe_html.rs",
        "crates/web/src/dom/document_members.rs",
        "crates/engine/src/document/script_view.rs",
    ];
}

// ----- Item 8: 2D canvas, text and paths -----

mod item8_canvas_text_paths {
    //! Works item 8: `measureText()` and `TextMetrics`, `strokeText()` draws, the text drawing
    //! styles (`letterSpacing`, `wordSpacing`, `fontKerning`, `fontStretch`, `fontVariantCaps`,
    //! `textRendering`, `lang`), `roundRect()`, `Path2D` (also from SVG path data, `addPath`, at
    //! most 2^20 commands) in the path members, `isPointInStroke()`, `createPattern()` and
    //! `CanvasPattern` with the taint of other origins' images (ADR 0071 sections 1 to 4).
    //! Verdict: **met with departures**.
    //!
    //! The probe: `canvas-2d-text-paths.json` (26 cases; answers
    //! `crates/engine/tests/data/canvas-2d-text-paths.json`, three equal runs; tolerance file
    //! `crates/engine/tests/data/canvas-2d-text-paths-tolerances.tsv`; step 7). One test,
    //! `canvas_text_and_path_probe_cases_match_chromium_within_the_bounds`, runs every case: a
    //! pixel list may differ by the bound of its key in the tolerance file (each bound within
    //! `TOLERANCE_SLACK` of the measurement), other parts that differ are in `tables.rs`
    //! (`CASE_REASONS`, `KEY_REASONS`, `DEPARTURES`, `NUMBER_TOLERANCES`), and a departure that is
    //! equal now fails the test. Unit tests: `canvas/src/text/tests.rs` (lengths, the font text,
    //! metrics, baselines, spacing, small caps, kerning, strokes of text, `maxWidth`, the work of a
    //! huge width), `path2d.rs`, `paths/tests.rs`, `pattern.rs` (tiling, transforms, density,
    //! the taint flag, the charge of the pixels), the SVG path data of `engine/src/document/
    //! canvas_hooks.rs` and `canvas_text.rs` (`strokeText`).
    //!
    //! The tool run: step 7 (the probe; the `top`, `middle` and `bottom` baselines use the OS/2
    //! typographic em box as Chromium's do). Hostile: `canvas_paths.py`, 7 cases: two million path
    //! commands, huge SVG path data, `addPath` to itself, `measureText` of a huge text, huge
    //! patterns, a huge stroke width, `roundRect` with `isPointInStroke`.
    //!
    //! Departures (ADR 0071, "Departures from Chromium 148", step 7; backlog lines "Canvas 2D
    //! text: the system fonts are not hinted", "Canvas 2D not implemented"): the rows of
    //! `tables.rs` (`CASE_REASONS` 6, `KEY_REASONS` 9, `DEPARTURES` 25, `NUMBER_TOLERANCES` 2) and
    //! the 76 rows of the tolerance file: the pixels at the edges of arcs, Béziers and rounded
    //! corners, the coverage of strokes (Chromium rounds the coverage up and combines overlapping
    //! half-covered edges), narrow strokes, hinting of system fonts, the sampling of patterns,
    //! the order of the properties of `Path2D.prototype`, the clamp of the spacing at 1e6 px.
    //!
    //! What no test checks: right-to-left runs in canvas text (not reordered; backlog), units of
    //! `letterSpacing` that need the viewport, `drawFocusIfNeeded`.

    use super::{Named, PATHS_PY, TEXT_PATHS};

    pub(super) const TESTS: &[Named] = &[
        (
            TEXT_PATHS,
            "canvas_text_and_path_probe_cases_match_chromium_within_the_bounds",
        ),
        (
            "crates/engine/tests/canvas_text.rs",
            "stroke_text_and_stroke_draw",
        ),
        (
            "crates/canvas/src/text/tests.rs",
            "measure_text_gives_the_width_the_font_box_and_the_baselines",
        ),
        (
            "crates/canvas/src/text/tests.rs",
            "the_baselines_move_the_boxes_as_the_em_box_says",
        ),
        (
            "crates/canvas/src/text/tests.rs",
            "spacing_widens_each_letter_and_each_space",
        ),
        (
            "crates/canvas/src/text/tests.rs",
            "stroke_text_strokes_the_outlines_with_the_line_styles",
        ),
        (
            "crates/canvas/src/text/tests.rs",
            "the_work_of_stroking_a_huge_width_is_bounded",
        ),
        (
            "crates/canvas/src/path2d.rs",
            "a_deeply_added_path_is_built_without_copying_its_points",
        ),
        (
            "crates/canvas/src/path2d.rs",
            "a_path_that_grows_by_doubling_stops_at_the_limit",
        ),
        (
            "crates/canvas/src/path2d.rs",
            "large_radii_are_scaled_to_the_sides",
        ),
        (
            "crates/canvas/src/paths/tests.rs",
            "a_path_without_area_contains_only_its_vertices",
        ),
        (
            "crates/canvas/src/pattern.rs",
            "a_repeating_pattern_tiles_the_plane",
        ),
        (
            "crates/canvas/src/pattern.rs",
            "a_pattern_of_another_origin_taints_by_the_flag_only",
        ),
        (
            "crates/canvas/src/pattern.rs",
            "the_charge_of_the_pixels_is_shared_by_the_patterns_of_one_image",
        ),
        (
            "crates/engine/src/document/canvas_hooks.rs",
            "path_data_keeps_the_segments_before_the_first_error",
        ),
        (
            "crates/engine/src/document/canvas_hooks.rs",
            "the_commands_stop_at_the_limit",
        ),
    ];

    /// Hostile: `canvas_paths.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (PATHS_PY, "canvas_paths_two_million_commands"),
        (PATHS_PY, "canvas_paths_huge_svg_data"),
        (PATHS_PY, "canvas_paths_add_path_to_itself"),
        (PATHS_PY, "canvas_paths_measure_huge_text"),
        (PATHS_PY, "canvas_paths_huge_patterns"),
        (PATHS_PY, "canvas_paths_huge_stroke_width"),
        (PATHS_PY, "canvas_paths_round_rect_and_stroke_test"),
    ];

    pub(super) const FILES: &[&str] = &[
        "docs/adr/0071-the-rest-of-the-2d-canvas.md",
        "crates/engine/tests/data/canvas-2d-text-paths-tolerances.tsv",
        "crates/engine/tests/canvas_text_paths/tables.rs",
    ];
}

// ----- Item 9: 2D canvas, effects and exports -----

mod item9_canvas_effects_exports {
    //! Works item 9: shadows, `filter` (the CSS filters of `swb-paint`), `toBlob()`, JPEG and WebP
    //! from `toDataURL()` and `toBlob()` (step 8a, ADR 0071 sections 5 to 7); `createImageBitmap()`
    //! and `ImageBitmap`, `OffscreenCanvas` with a 2D context in windows and dedicated workers
    //! (`convertToBlob()`, `transferToImageBitmap()`), SVG images in `drawImage()`,
    //! `createPattern()` and `createImageBitmap()` (step 8b, ADR 0071 sections 8 to 10, ADR 0051
    //! amendment). Verdict: **met with departures**.
    //!
    //! The probes (Chromium 148, three equal runs each): `canvas-2d-effects.json` (11 cases;
    //! answers `crates/engine/tests/data/canvas-2d-effects.json`; tolerance file
    //! `canvas-2d-effects-tolerances.tsv`; `canvas_effects.rs`, one test for all cases, with
    //! three more: the color of `drop-shadow(currentcolor)`, the font of the context for the
    //! lengths of a filter, a detached canvas) and `canvas-2d-bitmaps.json` (16 cases: the
    //! `bm-*` bitmaps, the `oc-*` offscreen canvases, the `svg-*` images; answers
    //! `canvas-2d-bitmaps.json`; `canvas_bitmaps.rs`, one test for all cases, with `BOUNDS` of
    //! pixel levels and `DEPARTURES`). `web-osm-gaps.json` (M12) runs in `osm_gaps.rs`: its
    //! `canvas-2d-context` row names the members of `HTMLCanvasElement` (a departure row with
    //! `captureStream` and `transferControlToOffscreen` missing) and the case
    //! `offscreen-canvas-and-image-bitmap` is equal to Chromium now (its departure row went); a
    //! guard of this file pins the 8 rows of `SWB_VALUES`. Unit tests: `canvas/src/layer/tests.rs`
    //! (shadows and the blur), `paint/src/canvas_export.rs` (JPEG and WebP),
    //! `style/src/cssom/canvas_filter.rs`, `canvas/src/document.rs` (all workers of a page share
    //! one canvas budget of 512 MiB), `web/src/canvas_bitmap.rs`, `engine/tests/workers/limits.rs`.
    //!
    //! The tool runs: step 8a (the probe; the blur is a Gaussian, measured against the fork's box
    //! blurs) and step 8b (the probe; the fix round measured 12 workers at 6.3 GB before the
    //! shared budget and 0.6 GB after). Hostile: `canvas_effects.py`, 5 cases (a huge blur on a
    //! large canvas, filter chains, a `toBlob` loop, the export of the largest canvas, many small
    //! shadows) and `canvas_bitmaps.py`, 7 cases (a `createImageBitmap` loop, huge sizes,
    //! `OffscreenCanvas` in a worker, many workers, a `convertToBlob` loop, many SVG elements,
    //! nested SVG).
    //!
    //! Departures (ADR 0071, "Departures from Chromium 148"): `canvas_effects/tables.rs` (`CASE_REASONS`
    //! 8, `KEY_REASONS` 17, `DEPARTURES` 3, `NUMBER_TOLERANCES` 1) with 85 rows of the tolerance
    //! file: the blur of thin shapes (cause unknown, backlog), a box blur of `blur()` within 3
    //! levels, JPEG without chroma subsampling, lossless WebP, no taint for
    //! `drop-shadow(currentcolor)`; `canvas_bitmaps/tables.rs` (`DEPARTURES` 62 rows and `BOUNDS`
    //! 16 rows for pixel levels; the departures are the unsized SVG images, text in SVG images, no
    //! CORS request for `<img crossorigin>`, bitmaps of SVGs past the limits, no WebGL on an
    //! `OffscreenCanvas`). Backlog
    //! lines: "Canvas 2D effects (M26 step 8a", "Canvas 2D exports (M26 maintenance)", "Canvas 2D
    //! bitmaps and SVG images (M26 step 8b", "Canvas 2D in workers", "Canvas 2D `drawImage`", and
    //! "Exif (M25 step 4, ADR 0067)" for the Exif orientation of a bitmap.
    //!
    //! What no test checks: the memory of the workers' system fonts (each worker that draws text
    //! loads its own, about 6 MiB; backlog), the budget of an SVG render per task, `postMessage`
    //! of bitmaps and canvases (not done).

    use super::{BITMAPS, BITMAPS_PY, EFFECTS, EFFECTS_PY, Named, OSM_GAPS};

    pub(super) const TESTS: &[Named] = &[
        (
            EFFECTS,
            "canvas_text_and_path_probe_cases_match_chromium_within_the_bounds",
        ),
        (
            EFFECTS,
            "drop_shadow_currentcolor_is_the_color_of_the_canvas",
        ),
        (EFFECTS, "filter_lengths_use_the_font_of_the_context"),
        (EFFECTS, "a_detached_canvas_filters_with_the_initial_style"),
        (BITMAPS, "bitmap_and_svg_probe_cases_match_chromium"),
        (OSM_GAPS, "probe_cases"),
        (
            "crates/canvas/src/layer/tests.rs",
            "an_offset_shadow_is_below_the_shape",
        ),
        (
            "crates/canvas/src/layer/tests.rs",
            "the_kernel_adds_up_and_the_blur_keeps_the_total_alpha",
        ),
        (
            "crates/canvas/src/layer/tests.rs",
            "a_huge_blur_and_bad_numbers_are_bounded",
        ),
        (
            "crates/canvas/src/layer/tests.rs",
            "many_small_shadows_leave_work_for_later_draws",
        ),
        (
            "crates/paint/src/canvas_export.rs",
            "a_jpeg_is_black_where_the_pixels_are_transparent",
        ),
        (
            "crates/paint/src/canvas_export.rs",
            "the_quality_of_a_jpeg_changes_its_size_and_defaults_to_92",
        ),
        (
            "crates/paint/src/canvas_export.rs",
            "a_webp_keeps_the_straight_pixels_and_the_alpha",
        ),
        (
            "crates/style/src/cssom/canvas_filter.rs",
            "em_is_the_font_size_of_the_context_and_rem_is_16_px",
        ),
        (
            "crates/style/src/cssom/canvas_filter.rs",
            "strings_that_are_no_filter_list_give_none",
        ),
        (
            "crates/canvas/src/document.rs",
            "states_of_workers_share_one_cap",
        ),
        (
            "crates/canvas/src/document.rs",
            "a_refused_reserve_takes_nothing_from_either_budget",
        ),
        (
            "crates/canvas/src/tests.rs",
            "take_bitmap_gives_the_pixels_and_leaves_a_transparent_bitmap",
        ),
        (
            "crates/canvas/src/tests.rs",
            "a_canvas_past_the_limits_has_no_bitmap_to_take",
        ),
        (
            "crates/engine/src/document/canvas_hooks.rs",
            "a_blob_that_is_no_raster_image_does_not_decode",
        ),
        (
            "crates/engine/tests/workers/limits.rs",
            "the_workers_share_one_canvas_budget",
        ),
        (
            "crates/layout/src/replaced.rs",
            "the_concrete_size_follows_the_default_sizing",
        ),
        (
            "crates/web/src/canvas_bitmap.rs",
            "a_size_that_is_too_large_saturates",
        ),
    ];

    /// Hostile: `canvas_effects.py` and `canvas_bitmaps.py`.
    pub(super) const HOSTILE: &[Named] = &[
        (EFFECTS_PY, "canvas_effects_huge_blur_on_large_canvas"),
        (EFFECTS_PY, "canvas_effects_filter_chains"),
        (EFFECTS_PY, "canvas_effects_to_blob_loop"),
        (EFFECTS_PY, "canvas_effects_export_largest_canvas"),
        (EFFECTS_PY, "canvas_effects_many_small_shadows"),
        (BITMAPS_PY, "canvas_bitmaps_create_loop"),
        (BITMAPS_PY, "canvas_bitmaps_huge_sizes"),
        (BITMAPS_PY, "canvas_bitmaps_offscreen_in_worker"),
        (BITMAPS_PY, "canvas_bitmaps_many_workers"),
        (BITMAPS_PY, "canvas_bitmaps_convert_to_blob_loop"),
        (BITMAPS_PY, "canvas_bitmaps_svg_many_elements"),
        (BITMAPS_PY, "canvas_bitmaps_svg_nested"),
    ];

    pub(super) const FILES: &[&str] = &[
        "crates/engine/tests/data/canvas-2d-effects-tolerances.tsv",
        "crates/engine/tests/canvas_effects/tables.rs",
        "crates/engine/tests/canvas_bitmaps/tables.rs",
        "tools/probes/web-osm-gaps.json",
    ];
}

// ----- Item 10: exit -----

mod item10_exit {
    //! Works item 10: the exit of M26: the scores against the base, the hostile set (also the
    //! media and WebGL builds), this file, the maintenance. It has no code of its own. Verdict:
    //! **met**. The measurements of `76f0820a` (M26 step 8b; `out/m26/exit/`, local; the base is
    //! the M25 exit, `out/m25/exit/`):
    //!
    //! - page fixtures (`just compare`): 14 of 14 equal to the M25 exit (the base);
    //! - JavaScript fixtures (`compare --js --all`): 17 equal or higher (`js-senko-rts` pixels
    //!   0.9981 to 0.9983, `js-super-on-and-off-road` 0.9862 to 0.9864; the others equal);
    //!   `git-kernel-org-challenge` and `sunvale` have no JavaScript reference (as at the base);
    //! - hostile set: default build 945 cases (the 888 of M25 and the 57 of M26), 900 ok, the
    //!   known failure `nest-div-100000`, 43 skipped (33 need media, 10 need WebGL), and
    //!   `pointer-lock-motion`, which failed once under load (3 of 3 alone; the load-sensitive
    //!   item of the backlog); media build 42 of 42; WebGL build 10 of 10;
    //! - the checks of each step's commit; the maintenance commit's checks.
    //!
    //! The guard of this file reads `fixtures/scores.json` (the file did not change in M26): its
    //! 14 rows are at least the values of `SCORES`. What no test checks: any of the numbers above
    //! (tool runs on the local fixtures, Chromium and the machine).

    pub(super) const TESTS: &[super::Named] = &[];

    pub(super) const FILES: &[&str] = &["fixtures/scores.json"];

    /// The 14 page fixtures: the geometry and pixel scores that `fixtures/scores.json` has at
    /// least (the values at the M26 base, unchanged since M25).
    pub(super) const SCORES: &[(&str, f64, f64)] = &[
        ("ars-technica", 1.0, 0.9991),
        ("bbc", 1.0, 0.9987),
        ("craigslist-posting", 1.0, 0.9994),
        ("github-swb", 1.0, 0.9992),
        ("hacker-news", 1.0, 0.9988),
        ("osm-zagreb", 1.0, 0.9993),
        ("senko-clock", 1.0, 0.9998),
        ("senko-net", 1.0, 0.9989),
        ("senko-rts", 1.0, 0.9996),
        ("sunvale", 1.0, 0.9996),
        ("super-on-and-off-road", 1.0, 1.0),
        ("videojs", 1.0, 0.9999),
        ("wikipedia-web-browser", 0.9977, 0.9948),
        ("youtube-watch", 1.0, 0.995),
    ];
}

// ----- The probe files -----

mod probes {
    use super::{
        BITMAPS, BUILT_INS, CONTROLS, EFFECTS, FONT_FACES, OBSOLETE, Part, Probe, SET_KEYWORDS,
        TEXT_PATHS, VIEW, XHR_DOCUMENTS, XML_DOCUMENTS, XML_PARSER, XPATH,
    };

    /// One case of a probe that one test runs.
    macro_rules! case {
        ($case:expr, $file:expr, $test:expr) => {
            Part {
                cases: $case,
                count: 1,
                tests: &[($file, $test)],
            }
        };
    }

    /// The files of M26 (`git diff --name-status e87e0e12 HEAD -- tools/probes`, added files).
    pub(super) const FILES: &[&str] = &[
        "tools/probes/canvas-2d-bitmaps.json",
        "tools/probes/canvas-2d-effects.json",
        "tools/probes/canvas-2d-text-paths.json",
        "tools/probes/computed-set-keywords.json",
        "tools/probes/dom-control-members.json",
        "tools/probes/dom-custom-built-ins.json",
        "tools/probes/dom-view-members.json",
        "tools/probes/dom-xml-documents.json",
        "tools/probes/dom-xml-parser.json",
        "tools/probes/dom-xml.json",
        "tools/probes/dom-xpath.json",
        "tools/probes/font-faces.json",
        "tools/probes/obsolete-members.json",
        "tools/probes/web-xhr-send-document.json",
        "tools/probes/web-xhr-xml.json",
    ];

    /// Item 1: the set values (step 1).
    const COMPUTED_SET_KEYWORDS: Probe = Probe {
        file: "tools/probes/computed-set-keywords.json",
        answers: "crates/engine/tests/data/computed-set-keywords.json",
        count: 13,
        parts: &[
            case!(
                "keywords-style-attribute",
                SET_KEYWORDS,
                "every_keyword_in_a_style_attribute"
            ),
            case!(
                "keywords-rule",
                SET_KEYWORDS,
                "every_keyword_in_a_rule_in_upper_case"
            ),
            case!("inheritance", SET_KEYWORDS, "inheritance_of_each_property"),
            case!("css-wide-keywords", SET_KEYWORDS, "css_wide_keywords"),
            case!("cascade", SET_KEYWORDS, "the_cascade"),
            case!(
                "invalid-values",
                SET_KEYWORDS,
                "invalid_values_drop_the_declaration"
            ),
            case!(
                "shorthands-and-aliases",
                SET_KEYWORDS,
                "shorthands_and_prefixed_names"
            ),
            case!("all-shorthand", SET_KEYWORDS, "the_all_shorthand"),
            case!(
                "other-values",
                SET_KEYWORDS,
                "other_values_read_the_initial_value"
            ),
            case!("pseudo-elements", SET_KEYWORDS, "pseudo_elements"),
            case!("restyle", SET_KEYWORDS, "restyle_after_changes"),
            case!("all-in-layers", SET_KEYWORDS, "the_all_shorthand_in_layers"),
            case!(
                "emphasis-colors",
                SET_KEYWORDS,
                "text_emphasis_with_a_color_alone"
            ),
        ],
    };

    /// Item 2: the obsolete members and `ARIAMixin` (step 1).
    const OBSOLETE_MEMBERS: Probe = Probe {
        file: "tools/probes/obsolete-members.json",
        answers: "crates/engine/tests/data/obsolete-members.json",
        count: 1,
        parts: &[case!(
            "reflection",
            OBSOLETE,
            "the_members_reflect_as_in_chromium"
        )],
    };

    /// Item 3: `XMLSerializer` and the documents of scripts (step 2).
    const DOM_XML: Probe = Probe {
        file: "tools/probes/dom-xml.json",
        answers: "crates/engine/tests/data/dom-xml.json",
        count: 1,
        parts: &[case!(
            "xml-members",
            XML_DOCUMENTS,
            "the_serializer_and_the_documents_of_scripts_are_chromiums"
        )],
    };

    /// Item 3: the members, markup and nodes of XML documents (step 2).
    const DOM_XML_DOCUMENTS: Probe = Probe {
        file: "tools/probes/dom-xml-documents.json",
        answers: "crates/engine/tests/data/dom-xml-documents.json",
        count: 1,
        parts: &[case!(
            "documents",
            XML_DOCUMENTS,
            "the_members_markup_and_nodes_of_xml_documents_are_chromiums"
        )],
    };

    /// Item 3: the XML parser (step 2).
    const DOM_XML_PARSER: Probe = Probe {
        file: "tools/probes/dom-xml-parser.json",
        answers: "crates/engine/tests/data/dom-xml-parser.json",
        count: 4,
        parts: &[
            case!(
                "trees",
                XML_PARSER,
                "well_formed_documents_have_chromiums_nodes"
            ),
            case!("namespaces", XML_PARSER, "names_have_their_namespaces"),
            case!(
                "errors",
                XML_PARSER,
                "the_first_error_is_reported_in_the_document"
            ),
            case!("limits", XML_PARSER, "nothing_is_loaded_and_no_script_runs"),
        ],
    };

    /// Item 3: the MIME types that make a response document (step 2).
    const WEB_XHR_XML: Probe = Probe {
        file: "tools/probes/web-xhr-xml.json",
        answers: "crates/engine/tests/data/web-xhr-xml.json",
        count: 1,
        parts: &[case!(
            "response-documents",
            XML_PARSER,
            "a_response_is_a_document_by_its_mime_type"
        )],
    };

    /// Item 3: `send(document)` (step 2). The test holds Chromium's values (the log of the probe
    /// server), so the probe has no answer file.
    const WEB_XHR_SEND_DOCUMENT: Probe = Probe {
        file: "tools/probes/web-xhr-send-document.json",
        answers: "",
        count: 1,
        parts: &[case!(
            "send-document",
            XHR_DOCUMENTS,
            "a_document_is_sent_as_its_serialization"
        )],
    };

    /// Item 3: the cases of M12 that run in tests since step 2 (not an M26 probe file).
    pub(super) const WEB_XML: Probe = Probe {
        file: "tools/probes/web-xml.json",
        answers: "crates/engine/tests/data/web-xml.json",
        count: 10,
        parts: &[
            case!(
                "domparser-osm-xml",
                XML_PARSER,
                "the_xml_of_the_osm_api_and_the_types_of_domparser"
            ),
            case!(
                "domparser-types",
                XML_PARSER,
                "the_xml_of_the_osm_api_and_the_types_of_domparser"
            ),
            case!(
                "parsererror-document",
                XML_PARSER,
                "the_xml_of_the_osm_api_and_the_types_of_domparser"
            ),
            case!(
                "namespaces",
                XML_PARSER,
                "namespaces_serializer_and_create_document_of_m12"
            ),
            case!(
                "xml-serializer",
                XML_PARSER,
                "namespaces_serializer_and_create_document_of_m12"
            ),
            case!(
                "create-document",
                XML_PARSER,
                "namespaces_serializer_and_create_document_of_m12"
            ),
            case!(
                "entities-cdata-and-limits",
                XML_PARSER,
                "namespaces_serializer_and_create_document_of_m12"
            ),
            case!(
                "xml-document-case-and-api",
                XML_PARSER,
                "namespaces_serializer_and_create_document_of_m12"
            ),
            case!(
                "xhr-response-xml",
                XML_PARSER,
                "response_xml_and_fetch_of_m12"
            ),
            case!(
                "fetch-and-parse-xml",
                XML_PARSER,
                "response_xml_and_fetch_of_m12"
            ),
        ],
    };

    /// Item 4: XPath (step 3).
    const DOM_XPATH: Probe = Probe {
        file: "tools/probes/dom-xpath.json",
        answers: "crates/engine/tests/data/dom-xpath.json",
        count: 14,
        parts: &[
            case!("paths", XPATH, "paths_are_chromiums"),
            case!("axes", XPATH, "axes_are_chromiums"),
            case!("document-order", XPATH, "the_order_of_results_is_chromiums"),
            case!("node-tests", XPATH, "node_tests_are_chromiums"),
            case!("predicates", XPATH, "predicates_are_chromiums"),
            case!("functions", XPATH, "functions_and_numbers_are_chromiums"),
            case!("syntax", XPATH, "syntax_and_its_errors_are_chromiums"),
            case!("result-strings", XPATH, "numbers_as_strings_are_chromiums"),
            case!("api", XPATH, "the_interfaces_are_chromiums"),
            case!("mutation", XPATH, "iterators_become_invalid_as_in_chromium"),
            case!("names-html", XPATH, "names_in_html_documents_are_chromiums"),
            case!(
                "name-contexts",
                XPATH,
                "names_by_context_node_are_chromiums"
            ),
            case!("xml-documents", XPATH, "xml_documents_are_chromiums"),
            case!(
                "limits",
                XPATH,
                "limits_are_chromiums_where_chromium_answers"
            ),
        ],
    };

    /// Item 5: fonts of scripts (step 4).
    const FONT_FACES_PROBE: Probe = Probe {
        file: "tools/probes/font-faces.json",
        answers: "crates/engine/tests/data/font-faces.json",
        count: 13,
        parts: &[
            case!(
                "constructor-errors",
                FONT_FACES,
                "constructor_errors_are_chromiums"
            ),
            case!("descriptors", FONT_FACES, "descriptors_are_chromiums"),
            case!("sources", FONT_FACES, "sources_are_chromiums"),
            case!("load-url", FONT_FACES, "loads_of_urls_are_chromiums"),
            case!("load-buffer", FONT_FACES, "loads_of_buffers_are_chromiums"),
            case!("events", FONT_FACES, "events_are_chromiums"),
            case!("set-members", FONT_FACES, "the_set_is_chromiums"),
            case!(
                "set-check-load",
                FONT_FACES,
                "check_and_load_of_the_set_are_chromiums"
            ),
            case!(
                "text-uses-face",
                FONT_FACES,
                "text_uses_the_faces_as_in_chromium"
            ),
            case!(
                "frames-and-base",
                FONT_FACES,
                "frames_and_the_base_url_are_chromiums"
            ),
            case!(
                "hostile-small",
                FONT_FACES,
                "many_faces_are_handled_as_in_chromium"
            ),
            case!(
                "rule-composite",
                FONT_FACES,
                "faces_of_rules_with_an_initial_descriptor_are_one_composite_font"
            ),
            case!(
                "descriptor-rows",
                FONT_FACES,
                "descriptor_rows_are_chromiums"
            ),
        ],
    };

    /// Item 6: customized built-ins and `ElementInternals` (step 5a).
    const CUSTOM_BUILT_INS: Probe = Probe {
        file: "tools/probes/dom-custom-built-ins.json",
        answers: "crates/engine/tests/data/dom-custom-built-ins.json",
        count: 8,
        parts: &[
            case!(
                "customized-built-ins",
                BUILT_INS,
                "customized_built_in_elements_are_chromiums"
            ),
            case!(
                "element-internals",
                BUILT_INS,
                "element_internals_are_chromiums"
            ),
            case!(
                "submit-log",
                BUILT_INS,
                "form_associated_elements_submit_as_in_chromium"
            ),
            case!(
                "form-callbacks",
                BUILT_INS,
                "form_callbacks_follow_forms_and_fieldsets_as_in_chromium"
            ),
            case!(
                "state-selector",
                BUILT_INS,
                "the_state_pseudo_class_is_chromiums"
            ),
            case!(
                "define-extends",
                BUILT_INS,
                "the_elements_that_define_can_extend_are_chromiums"
            ),
            case!("is-values", BUILT_INS, "is_values_are_chromiums"),
            case!(
                "moved-internals",
                BUILT_INS,
                "internals_move_with_their_element_between_documents"
            ),
        ],
    };

    /// Item 6: the control members and commands (step 5b).
    const CONTROL_MEMBERS: Probe = Probe {
        file: "tools/probes/dom-control-members.json",
        answers: "crates/engine/tests/data/dom-control-members.json",
        count: 10,
        parts: &[
            case!(
                "value-as-number",
                CONTROLS,
                "value_as_number_and_value_as_date_are_chromiums"
            ),
            case!(
                "value-as-number-set",
                CONTROLS,
                "value_as_number_setter_is_chromiums"
            ),
            case!(
                "value-as-date-set",
                CONTROLS,
                "value_as_date_setter_is_chromiums"
            ),
            case!("step", CONTROLS, "step_up_and_step_down_are_chromiums"),
            case!(
                "step-more",
                CONTROLS,
                "step_of_misaligned_and_out_of_range_values_is_chromiums"
            ),
            case!("command-members", CONTROLS, "command_members_are_chromiums"),
            case!(
                "button-type",
                CONTROLS,
                "button_type_with_commands_is_chromiums"
            ),
            case!(
                "command-activation",
                CONTROLS,
                "commands_run_as_in_chromium"
            ),
            case!(
                "command-events",
                CONTROLS,
                "command_events_are_ordered_as_in_chromium"
            ),
            case!(
                "command-trees",
                CONTROLS,
                "commands_across_trees_are_chromiums"
            ),
        ],
    };

    /// Item 7: declarative roots and the view (step 6).
    const VIEW_MEMBERS: Probe = Probe {
        file: "tools/probes/dom-view-members.json",
        answers: "crates/engine/tests/data/dom-view-members.json",
        count: 8,
        parts: &[
            case!("declarative-roots", VIEW, "declarative_roots_are_chromiums"),
            case!(
                "unsafe-html",
                VIEW,
                "set_html_unsafe_get_html_and_parse_html_unsafe_are_chromiums"
            ),
            case!("check-visibility", VIEW, "check_visibility_is_chromiums"),
            case!(
                "scroll-into-view-if-needed",
                VIEW,
                "scroll_into_view_if_needed_is_chromiums"
            ),
            case!("carets", VIEW, "carets_at_a_point_are_chromiums"),
            case!("image-x-y", VIEW, "x_and_y_of_images_are_chromiums"),
            case!("document-members", VIEW, "document_members_are_chromiums"),
            case!(
                "last-modified-header",
                VIEW,
                "last_modified_of_a_response_is_chromiums"
            ),
        ],
    };

    /// Item 8: canvas text and paths (step 7); one test runs every case, with a tolerance file.
    const TEXT_PATHS_PROBE: Probe = Probe {
        file: "tools/probes/canvas-2d-text-paths.json",
        answers: "crates/engine/tests/data/canvas-2d-text-paths.json",
        count: 26,
        parts: &[Part {
            cases: "*",
            count: 26,
            tests: &[(
                TEXT_PATHS,
                "canvas_text_and_path_probe_cases_match_chromium_within_the_bounds",
            )],
        }],
    };

    /// Item 9: canvas effects and exports (step 8a); one test runs every case, with a tolerance
    /// file.
    const EFFECTS_PROBE: Probe = Probe {
        file: "tools/probes/canvas-2d-effects.json",
        answers: "crates/engine/tests/data/canvas-2d-effects.json",
        count: 11,
        parts: &[Part {
            cases: "*",
            count: 11,
            tests: &[(
                EFFECTS,
                "canvas_text_and_path_probe_cases_match_chromium_within_the_bounds",
            )],
        }],
    };

    /// Item 9: bitmaps, offscreen canvases and SVG images (step 8b); one test runs every case.
    const BITMAPS_PROBE: Probe = Probe {
        file: "tools/probes/canvas-2d-bitmaps.json",
        answers: "crates/engine/tests/data/canvas-2d-bitmaps.json",
        count: 16,
        parts: &[Part {
            cases: "*",
            count: 16,
            tests: &[(BITMAPS, "bitmap_and_svg_probe_cases_match_chromium")],
        }],
    };

    /// The probe files of M26 with the item that runs them.
    pub(super) const ALL: &[(&str, &Probe)] = &[
        ("item 1", &COMPUTED_SET_KEYWORDS),
        ("item 2", &OBSOLETE_MEMBERS),
        ("item 3", &DOM_XML),
        ("item 3", &DOM_XML_DOCUMENTS),
        ("item 3", &DOM_XML_PARSER),
        ("item 3", &WEB_XHR_XML),
        ("item 3", &WEB_XHR_SEND_DOCUMENT),
        ("item 4", &DOM_XPATH),
        ("item 5", &FONT_FACES_PROBE),
        ("item 6", &CUSTOM_BUILT_INS),
        ("item 6", &CONTROL_MEMBERS),
        ("item 7", &VIEW_MEMBERS),
        ("item 8", &TEXT_PATHS_PROBE),
        ("item 9", &EFFECTS_PROBE),
        ("item 9", &BITMAPS_PROBE),
    ];

    /// Cases of an earlier milestone's probe file that M26 first ran in a test (checked as the
    /// M26 files, not counted in them).
    pub(super) const EXTENDED: &[(&str, &Probe)] = &[("item 3", &WEB_XML)];
}

/// The backlog items that the maps name: the item, a phrase that its text starts with (the text of
/// `docs/roadmap.md` under "## Backlog", white space collapsed, after `- `) and a phrase that its
/// text contains (`""`: none).
const BACKLOG: &[(&str, &str, &str)] = &[
    (
        "item 1",
        "Initial values (M25 step 4, ADR 0067): since M26 step 1",
        "set_keywords.rs",
    ),
    ("item 2", "Obsolete members and ARIA (M26 step 1)", ""),
    ("item 2", "`Document` has no named properties", "M26 step 1"),
    (
        "item 3",
        "XML documents (M26 step 2, ADR 0069) differ from Chromium 148",
        "",
    ),
    (
        "item 5",
        "Fonts of scripts (M26 step 4, ADR 0051 section 13",
        "font_faces.rs",
    ),
    ("item 6", "The control members (M26 step 5b", ""),
    (
        "item 6",
        "`:state()` restyles the whole document",
        "own invalidation key",
    ),
    ("item 6", "Custom elements, missing (ADR 0035", "M26 step 5"),
    (
        "item 7",
        "Declarative roots and view members (M26 step 6, ADR 0036 amendment)",
        "lastModified",
    ),
    (
        "item 7",
        "Shadow DOM, missing APIs",
        "declarative shadow roots made by the parser of the page",
    ),
    (
        "item 8",
        "Canvas 2D text: the system fonts are not hinted",
        "",
    ),
    (
        "item 8",
        "Canvas 2D not implemented: `captureStream`, `transferControlToOffscreen` (M26 step 8b)",
        "M26 step 7",
    ),
    (
        "item 9",
        "Canvas 2D effects (M26 step 8a, ADR 0071 sections 5 to 7)",
        "",
    ),
    ("item 9", "Canvas 2D exports (M26 maintenance)", ""),
    (
        "item 9",
        "Canvas 2D bitmaps and SVG images (M26 step 8b, ADR 0071 sections 8 to 10)",
        "",
    ),
    (
        "item 9",
        "Canvas 2D in workers: each worker that draws text",
        "",
    ),
    (
        "item 9",
        "Canvas 2D `drawImage`: `globalAlpha` on images",
        "SVG `<img>`, `ImageBitmap` and `OffscreenCanvas` sources: M26 step 8b",
    ),
    (
        "item 9",
        "Exif (M25 step 4, ADR 0067)",
        "`createImageBitmap()` of a Blob",
    ),
];

// ----- The guards -----

mod guards {
    //! The guards of the file (the module docs of the file).

    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::Value;

    use super::{
        BACKLOG, Named, Part, Probe, item1_set_keywords as i1, item2_reflected_members as i2,
        item3_xml as i3, item4_xpath as i4, item5_fonts as i5, item6_custom_elements_forms as i6,
        item7_roots_and_view as i7, item8_canvas_text_paths as i8,
        item9_canvas_effects_exports as i9, item10_exit as i10, probes,
    };
    use crate::common::exit_guards::{
        check_hostile_files, hostile_functions, probe_cases, read, table_entries, test_problem,
    };
    use crate::common::repo_root;

    /// The tests and files of every map.
    fn all() -> Vec<(&'static str, &'static [Named], &'static [&'static str])> {
        vec![
            ("item 1", i1::TESTS, i1::FILES),
            ("item 2", i2::TESTS, i2::FILES),
            ("item 3", i3::TESTS, i3::FILES),
            ("item 4", i4::TESTS, i4::FILES),
            ("item 5", i5::TESTS, i5::FILES),
            ("item 6", i6::TESTS, i6::FILES),
            ("item 7", i7::TESTS, i7::FILES),
            ("item 8", i8::TESTS, i8::FILES),
            ("item 9", i9::TESTS, i9::FILES),
            ("item 10", i10::TESTS, i10::FILES),
        ]
    }

    /// The hostile cases that the maps name, by item.
    fn hostile() -> Vec<(&'static str, &'static [Named])> {
        vec![
            ("item 1", i1::HOSTILE),
            ("item 3", i3::HOSTILE),
            ("item 4", i4::HOSTILE),
            ("item 5", i5::HOSTILE),
            ("item 6", i6::HOSTILE),
            ("item 7", i7::HOSTILE),
            ("item 8", i8::HOSTILE),
            ("item 9", i9::HOSTILE),
        ]
    }

    /// Each test that a map or a probe part names is defined in its file as a test, and each file
    /// exists.
    #[test]
    fn every_test_of_the_map_exists() {
        let mut problems = Vec::new();
        for (item, tests, files) in all() {
            for (file, name) in tests {
                test_problem(item, file, name, false, &mut problems);
            }
            for file in files {
                if !repo_root().join(file).is_file() {
                    problems.push(format!("{item}: the file {file} is missing"));
                }
            }
        }
        for (item, probe) in probes::ALL.iter().chain(probes::EXTENDED) {
            for part in probe.parts {
                for (file, name) in part.tests {
                    test_problem(item, file, name, false, &mut problems);
                }
            }
        }
        for (item, cases) in hostile() {
            for (file, name) in cases {
                test_problem(item, file, name, false, &mut problems);
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The parsed JSON files that the guards read, by path.
    #[derive(Default)]
    struct Files(BTreeMap<&'static str, Value>);

    impl Files {
        fn get(&mut self, file: &'static str) -> &Value {
            self.0.entry(file).or_insert_with(|| {
                // The probe tool writes `NaN` and `Infinity` for values that JSON lacks.
                let text = read(file)
                    .replace("-Infinity", "null")
                    .replace("Infinity", "null")
                    .replace("NaN", "null");
                serde_json::from_str(&text).expect("answers are JSON")
            })
        }
    }

    /// Whether the part `cases` claims the case `name`.
    fn claims(cases: &str, name: &str) -> bool {
        cases == "*" || cases == name
    }

    /// The problems of the cover of the case `name` by `part`.
    fn cover_problems(label: &str, probe: &Probe, name: &str, part: &Part, out: &mut Vec<String>) {
        let short = probe.file.trim_start_matches("tools/probes/");
        let data = format!(
            "data/{}",
            probe.answers.rsplit('/').next().unwrap_or(probe.answers)
        );
        assert!(!part.tests.is_empty(), "{name}");
        for (test, _) in part.tests {
            let source = read(test);
            if !source.contains(probe.file) && !source.contains(short) {
                out.push(format!("{label}: {test} does not name the file"));
            }
            if !probe.answers.is_empty()
                && !source.contains(&data)
                && !source.contains(probe.answers)
            {
                out.push(format!("{label}: {test} does not read {data}"));
            }
        }
    }

    /// Checks one probe: the count, the claim of every case by one part, the counts of the parts,
    /// the answers, the cover, and that the answer file holds exactly the cases of the probe.
    fn check_probe(label: &str, probe: &Probe, problems: &mut Vec<String>, files: &mut Files) {
        let mut names = probe_cases(probe.file);
        names.sort_unstable();
        names.dedup();
        let label = format!("{label} {}", probe.file);
        if names.len() != probe.count {
            problems.push(format!(
                "{label} has {} cases, the exit test expects {}: update it",
                names.len(),
                probe.count
            ));
        }
        let answers = if probe.answers.is_empty() {
            Vec::new()
        } else {
            files.get(probe.answers)["cases"]
                .as_array()
                .expect("answers have cases")
                .clone()
        };
        let mut claimed: BTreeMap<&str, usize> = BTreeMap::new();
        for name in &names {
            let Some(part) = probe.parts.iter().find(|p| claims(p.cases, name)) else {
                problems.push(format!("{label}: {name} belongs to no part"));
                continue;
            };
            *claimed.entry(part.cases).or_default() += 1;
            if !probe.answers.is_empty() {
                match answers.iter().find(|a| a["name"] == name.as_str()) {
                    None => problems.push(format!("{label}: {name} has no answer")),
                    Some(a) if a["results"].as_array().is_none_or(Vec::is_empty) => {
                        problems.push(format!("{label}: {name}: the answer has no rows"));
                    }
                    Some(_) => {}
                }
            }
            cover_problems(&label, probe, name, part, problems);
        }
        for part in probe.parts {
            let got = claimed.get(part.cases).copied().unwrap_or(0);
            if got != part.count {
                problems.push(format!(
                    "{label}: the part {} claims {got} cases, the map says {}",
                    part.cases, part.count
                ));
            }
        }
        if probe.answers.is_empty() {
            return;
        }
        let in_file: BTreeSet<String> = answers
            .iter()
            .map(|a| a["name"].as_str().unwrap_or_default().to_owned())
            .collect();
        let mine: BTreeSet<String> = names.iter().cloned().collect();
        if in_file != mine {
            problems.push(format!(
                "{label}: {} and the probe differ: {:?}",
                probe.answers,
                in_file.symmetric_difference(&mine).collect::<Vec<_>>()
            ));
        }
    }

    /// Every case of the M26 probe files has the count of its map, Chromium's answer, and a test,
    /// and the probe files of the maps are the M26 ones.
    #[test]
    fn every_probe_case_has_its_answer_and_a_test() {
        let mut problems = Vec::new();
        let mut files = Files::default();
        let mut mapped: BTreeSet<&str> = BTreeSet::new();
        let mut total = 0;
        for (item, probe) in probes::ALL {
            mapped.insert(probe.file);
            total += probe.count;
            check_probe(item, probe, &mut problems, &mut files);
        }
        assert_eq!(total, 128, "the cases of the 15 probe files of M26");
        let expected: BTreeSet<&str> = probes::FILES.iter().copied().collect();
        for file in expected.difference(&mapped) {
            problems.push(format!("{file} belongs to no item"));
        }
        for file in mapped.difference(&expected) {
            problems.push(format!("{file} is no M26 probe file"));
        }
        for (item, probe) in probes::EXTENDED {
            assert!(
                !expected.contains(probe.file),
                "{} is an M26 file: move it to the others",
                probe.file
            );
            check_probe(item, probe, &mut problems, &mut files);
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The number of rows of a tolerance file (one line each).
    fn tsv_rows(file: &str) -> usize {
        read(file).lines().filter(|l| !l.trim().is_empty()).count()
    }

    /// Whether the test file asserts that `departures()` has `rows` rows (the test
    /// `the_departures_have_the_size_of_the_map`, which counts the rows that loops make too).
    fn asserts_rows(file: &str, rows: usize) -> bool {
        read(file).contains(&format!("assert_eq!(departures().len(), {rows},"))
    }

    /// The tables of departures have the sizes that the maps give: a new departure needs an entry
    /// in the map (the reason and its backlog line).
    #[test]
    fn the_departure_tables_have_the_sizes_of_the_maps() {
        let tables: &[(&str, &str, usize)] = &[
            (super::SET_KEYWORDS, "DEPARTURES", 6),
            (super::SET_KEYWORDS, "OTHER_VALUES", 46),
            (super::OBSOLETE, "DEPARTURES", 0),
            (
                "crates/engine/tests/canvas_text_paths/tables.rs",
                "CASE_REASONS",
                6,
            ),
            (
                "crates/engine/tests/canvas_text_paths/tables.rs",
                "KEY_REASONS",
                9,
            ),
            (
                "crates/engine/tests/canvas_text_paths/tables.rs",
                "DEPARTURES",
                25,
            ),
            (
                "crates/engine/tests/canvas_text_paths/tables.rs",
                "NUMBER_TOLERANCES",
                2,
            ),
            (
                "crates/engine/tests/canvas_effects/tables.rs",
                "CASE_REASONS",
                8,
            ),
            (
                "crates/engine/tests/canvas_effects/tables.rs",
                "KEY_REASONS",
                17,
            ),
            (
                "crates/engine/tests/canvas_effects/tables.rs",
                "DEPARTURES",
                3,
            ),
            (
                "crates/engine/tests/canvas_effects/tables.rs",
                "NUMBER_TOLERANCES",
                1,
            ),
            (
                "crates/engine/tests/canvas_bitmaps/tables.rs",
                "DEPARTURES",
                62,
            ),
            ("crates/engine/tests/canvas_bitmaps/tables.rs", "BOUNDS", 16),
            // M12's table: M26 step 8b removed the row of the offscreen canvas and changed the
            // one of the canvas context.
            (super::OSM_GAPS, "SWB_VALUES", 8),
        ];
        for (file, name, rows) in tables {
            assert_eq!(table_entries(file, name), *rows, "{file}: {name}");
        }
        for (file, rows) in [
            (
                "crates/engine/tests/data/canvas-2d-text-paths-tolerances.tsv",
                76,
            ),
            (
                "crates/engine/tests/data/canvas-2d-effects-tolerances.tsv",
                85,
            ),
        ] {
            assert_eq!(tsv_rows(file), rows, "{file}");
        }
        // The departures of these tests are code: each test file asserts the number of rows that
        // `departures()` builds, loops included.
        for (file, rows) in [
            (super::XPATH, 45),
            (super::FONT_FACES, 13),
            (super::BUILT_INS, 2),
            (super::CONTROLS, 11),
            (super::VIEW, 13),
            (super::XML_PARSER, 20),
            (super::XML_DOCUMENTS, 1),
        ] {
            assert!(
                asserts_rows(file, rows),
                "{file} does not assert {rows} rows of departures()"
            );
        }
    }

    /// The items of `docs/roadmap.md` under "## Backlog" (a line that starts with `- ` opens one),
    /// each with its white space collapsed to one space.
    fn backlog_items() -> Vec<String> {
        let roadmap = read("docs/roadmap.md");
        let start = roadmap
            .find("\n## Backlog")
            .expect("the roadmap has a backlog");
        let mut items: Vec<String> = Vec::new();
        for line in roadmap[start..].lines() {
            if line.starts_with("- ") {
                items.push(String::new());
            }
            if let Some(item) = items.last_mut() {
                item.push(' ');
                item.push_str(line.trim());
            }
        }
        items
            .iter()
            .map(|i| i.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    }

    /// Each departure that a map gives to the backlog has its item there (an item starts with the
    /// phrase and contains the second one).
    #[test]
    fn the_backlog_lines_of_the_maps_exist() {
        let items = backlog_items();
        let mut problems = Vec::new();
        for (item, phrase, contains) in BACKLOG {
            let head = format!("- {phrase}");
            match items.iter().find(|i| i.starts_with(&head)) {
                None => problems.push(format!("{item}: no backlog item starts with {phrase:?}")),
                Some(text) if !text.contains(contains) => {
                    problems.push(format!("{item}: the item {phrase:?} lacks {contains:?}"));
                }
                Some(_) => {}
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The cases of each Python file of M26 are exactly the named ones, and the files have the
    /// counts of the maps (no helper has a decorator, every case has one).
    #[test]
    fn the_hostile_cases_are_exactly_the_named_ones() {
        let named: Vec<&Named> = hostile().into_iter().flat_map(|(_, c)| c.iter()).collect();
        // Files whose helpers (`script`, `combination`, `_font_script`) do not share the prefix of
        // the cases.
        let files: &[(&str, &str, usize)] = &[
            (super::SET_KEYWORDS_PY, "set_keywords_", 2),
            (super::XPATH_PY, "xpath_", 7),
            (super::FONT_PY, "font_faces_", 6),
            (super::INTERNALS_PY, "ce_", 6),
            (super::CONTROLS_PY, "control_", 4),
            (super::ROOTS_PY, "roots_", 4),
            (super::PATHS_PY, "canvas_paths_", 7),
            (super::EFFECTS_PY, "canvas_effects_", 5),
            (super::BITMAPS_PY, "canvas_bitmaps_", 7),
        ];
        let mut total = check_hostile_files(files, &named);
        // `xml_documents.py` has two prefixes: `dom_parser_xml_` (5) and `xml_` (4).
        let (mut cases, mut decorators) = (Vec::new(), 0);
        for prefix in ["dom_parser_xml_", "xml_"] {
            let (found, count) = hostile_functions(super::XML_PY, prefix);
            cases.extend(found);
            decorators = count;
        }
        cases.sort_unstable();
        assert_eq!(decorators, cases.len(), "xml_documents.py: decorators");
        let mut mine: Vec<String> = named
            .iter()
            .filter(|(f, _)| *f == super::XML_PY)
            .map(|(_, n)| (*n).to_owned())
            .collect();
        mine.sort_unstable();
        assert_eq!(
            cases, mine,
            "the cases of xml_documents.py and the maps differ"
        );
        assert_eq!(cases.len(), 9, "xml_documents.py");
        total += cases.len();
        assert_eq!(total, 57, "the hostile cases of M26");
    }

    /// The counts of the verdicts that come from the answer files: the keys of the obsolete
    /// members (122 and 44 ARIA strings), and the lines of rows of `dom-xpath.json` and
    /// `dom-view-members.json` (the roadmap counts 2,415 and 363 by another rule).
    #[test]
    fn the_answers_have_the_counts_of_the_verdicts() {
        let text = |file: &str| read(file);
        let obsolete: Value =
            serde_json::from_str(&text("crates/engine/tests/data/obsolete-members.json")).unwrap();
        let keys = obsolete["cases"][0]["results"][0]["value"]
            .as_object()
            .expect("the answer is an object of keys");
        let aria = keys.keys().filter(|k| k.starts_with("Element.")).count();
        assert_eq!(aria, 44, "the string members of ARIAMixin");
        assert_eq!(keys.len() - aria, 122, "the obsolete members");
        for (file, lines) in [
            ("crates/engine/tests/data/dom-xpath.json", 2416),
            ("crates/engine/tests/data/dom-view-members.json", 364),
        ] {
            let answers: Value = serde_json::from_str(&text(file)).unwrap();
            let total: usize = answers["cases"]
                .as_array()
                .expect("answers have cases")
                .iter()
                .map(|c| c["results"][0]["value"].as_array().map_or(0, Vec::len))
                .sum();
            assert_eq!(total, lines, "{file}");
        }
    }

    /// The rows of `fixtures/scores.json` are at least the values of item 10.
    #[test]
    fn the_scores_of_the_fixtures_are_at_least_the_ones_of_item_10() {
        let scores: Value = serde_json::from_str(&read("fixtures/scores.json")).unwrap();
        assert_eq!(
            scores.as_object().map(serde_json::Map::len),
            Some(i10::SCORES.len()),
            "fixtures/scores.json has other rows: update item 10"
        );
        let mut problems = Vec::new();
        for (name, geometry, pixels) in i10::SCORES {
            let row = &scores[*name];
            for (key, least) in [("geometry", geometry), ("pixels", pixels)] {
                match row[key].as_f64() {
                    Some(v) if v >= *least => {}
                    other => problems.push(format!("{name} {key}: {other:?}, at least {least}")),
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}
