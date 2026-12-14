//! `document.all` and `HTMLAllCollection` (M20 step 6c, ADR 0028
//! "`document.all` notes"): the cases of the Chromium probe
//! `tools/probes/document-all.json` (`typeof`, truthiness and `==` of the
//! object with `[[IsHTMLDDA]]`, indexed and named properties, the custom
//! `[[Call]]`, liveness, frames and other documents), each with and without
//! the GC stress mode; and checks of the cost of large documents.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

#[path = "document_all/cases.rs"]
mod cases;

mod common;

use common::{Departure, answer, expected, load, on_big_stack, probe_failures};

/// The values where swb departs from Chromium on purpose: (case, query
/// index, swb's value, why).
const SWB_VALUES: &[Departure] = &[
    (
        "index-01",
        52,
        "42",
        "V8 lists a name that is also an index (the element with id 7: \"7\") twice in [[OwnPropertyKeys]], once as the index and once as the name; the engine's key list has no duplicates (the key stays where the index is)",
    ),
    (
        "index-01",
        53,
        r#""mt,a,lnk,nm,f,fm,in1,in1n,im,sp,dup,div2,btn,both,svg1,svgc,host,fr,frn""#,
        "the same duplicate \"7\" in V8's key list",
    ),
    (
        "index-01",
        55,
        "42",
        "the same duplicate \"7\" in V8's key list",
    ),
    (
        "index-01",
        56,
        "23",
        "the same duplicate \"7\" in V8's key list (Object.entries reads it twice)",
    ),
    (
        "index-01",
        80,
        "false",
        "Chromium keeps the collection that a name returned while the collection lives; swb makes a new one at each call (a cache keyed by the name would hold the lists alive; the same departure as `collections-01` of tests/dom_query.rs)",
    ),
    (
        "names-01",
        39,
        "false",
        "Chromium keeps the collection that namedItem returned for a name; swb makes a new one at each call (see index-01 #80)",
    ),
    (
        "names-01",
        40,
        "false",
        "Chromium keeps the collection that namedItem returned for a name; swb makes a new one at each call (see index-01 #80)",
    ),
    (
        "names-01",
        49,
        "23",
        "V8 lists \"7\" twice in [[OwnPropertyKeys]] (see index-01 #52)",
    ),
];

/// Runs every probe case with and without the GC stress mode.
#[test]
fn probe_cases() {
    let failures = probe_failures(cases::CASES, SWB_VALUES);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A loop over `document.all` of a document of 100,000 elements reads the
/// items, the names and the length without a walk per access: the cache of
/// the collection is built once while the document does not change.
#[test]
fn a_loop_over_a_large_document_is_linear() {
    on_big_stack(|| {
        let mut rt = load("<!DOCTYPE html><body><div id=r></div>", false);
        let build = "{ const r = document.getElementById('r'); for (let i = 0; i < 100000; i++) { const e = r.appendChild(document.createElement('i')); e.id = 'x' + i; } document.all.length; }";
        assert_eq!(answer(&mut rt, build), expected("100004"));
        let read = "{ const all = document.all; let n = 0; for (let i = 0; i < all.length; i++) { if (all[i].id) n++; } n; }";
        assert_eq!(answer(&mut rt, read), expected("100001"));
        let named = "{ const all = document.all; let n = 0; for (let i = 0; i < 100000; i += 7) { if (all['x' + i] === all.namedItem('x' + i) && all('x' + i)) n++; } n; }";
        assert_eq!(answer(&mut rt, named), expected("14286"));
    });
}

/// Duplicates make a collection of the matching elements, which is live
/// and works like any `HTMLCollection`; many lookups of a name that 1,000
/// elements share stay cheap.
#[test]
fn many_lookups_with_duplicates() {
    on_big_stack(|| {
        let mut rt = load("<!DOCTYPE html><body><div id=r></div>", false);
        let build = "{ const r = document.getElementById('r'); for (let i = 0; i < 1000; i++) { r.appendChild(document.createElement('p')).id = 'dup'; } document.all.dup.length; }";
        assert_eq!(answer(&mut rt, build), expected("1000"));
        let lookups = "{ let n = 0; for (let i = 0; i < 2000; i++) { n += document.all.namedItem('dup').length; } n; }";
        assert_eq!(answer(&mut rt, lookups), expected("2000000"));
    });
}

/// The object is the same one, also after the document changes, and a
/// string that no element names finds nothing.
#[test]
fn the_collection_is_the_same_object() {
    on_big_stack(|| {
        let mut rt = load("<!DOCTYPE html><body><p id=a></p>", false);
        let source = "{ const all = document.all; document.body.appendChild(document.createElement('i')); [all === document.all, typeof document.all, document.all.length, all('nothing'), document.all.nothing === undefined]; }";
        assert_eq!(
            answer(&mut rt, source),
            expected(r#"[true, "undefined", 5, null, true]"#)
        );
    });
}
