//! The DOM members of ADR 0173 against Chromium: each page of
//! `dom_members/` writes what it reads into `<pre id="out">`, one line per
//! case; the `.txt` file next to it is the text that Chromium 159 gives for
//! the same page (macOS, a window of 1280 x 720, `file:`). `DEPARTURES`
//! lists the lines where swb differs on purpose.
//!
//! To add a case: change the page, load it in Chromium, store the text of
//! `out`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use common::{answer, on_page_thread, pump_for};

/// Where swb differs: the page, the start of Chromium's line and swb's
/// line.
const DEPARTURES: &[(&str, &str, &str)] = &[
    // `shadowrootslotassignment` is ignored, as in Chromium 148 (ADR 0036): `o000na`.
    (
        "declarative_roots",
        "decl: ",
        r#"decl: ["<template shadowrootmode=\"open\">a</template> -","<p><template shadowrootmode=\"open\" shadowrootdelegatesfocus=\"\" shadowrootserializable=\"\" shadowrootclonable=\"\">a<div></div></template><b>q</b><template shadowrootmode=\"open\">b</template></p> o111na<div></div>,-,-","<b><template shadowrootmode=\"open\">a</template></b> -,-","<p><template shadowrootmode=\"x\">a</template></p> -,-","<p></p> -","<p></p> o000na","<x-a>12</x-a> o000na","<div><template><p></p></template></div> -,-"]"#,
    ),
    // `ap`: swb lays out `content-visibility: auto` also when it is off
    // screen.
    (
        "declarative_roots",
        "cv auto: ",
        r#"cv auto: ["au111","ap111","oc000","op110","ci111","cib111","de111","dp000","vc110","tr110","ar000","opt000","te000","br111","g111","df111"]"#,
    ),
];

/// The flags of a `CommandEvent` in Chromium 159.
const COMPOSED_COMMAND: &str = "canc=true comp=true";

/// Loads the page `name` and compares its text with Chromium's.
fn compare(name: &'static str) {
    on_page_thread(move || {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/dom_members");
        let html = std::fs::read_to_string(dir.join(format!("{name}.html"))).unwrap();
        let chromium = std::fs::read_to_string(dir.join(format!("{name}.txt"))).unwrap();
        let (mut page, _site) = common::open_site(&html, |_| None);
        let mut text = String::new();
        for _ in 0..100 {
            pump_for(&mut page, Duration::from_millis(50));
            let out = answer(&mut page, "document.getElementById('out').textContent");
            out.as_str().unwrap_or_default().clone_into(&mut text);
            if !text.is_empty() {
                break;
            }
        }
        let expected: Vec<String> = chromium
            .trim_end()
            .lines()
            .map(|line| {
                DEPARTURES
                    .iter()
                    .find(|(page, start, _)| *page == name && line.starts_with(start))
                    .map_or(line, |(_, _, own)| own)
                    // The event of a command button is not composed, as in Chromium 148.
                    .replace(COMPOSED_COMMAND, "canc=true comp=false")
            })
            .collect();
        let actual: Vec<&str> = text.trim_end().lines().collect();
        let mut wrong = String::new();
        for i in 0..expected.len().max(actual.len()) {
            let (want, got) = (expected.get(i).map(String::as_str), actual.get(i).copied());
            if want != got {
                let _ = writeln!(
                    wrong,
                    "line {}\n  Chromium: {want:?}\n  swb:      {got:?}",
                    i + 1
                );
            }
        }
        assert!(wrong.is_empty(), "{name}\n{wrong}");
    });
}

#[test]
fn customized_built_in_elements() {
    compare("customized_built_ins");
}

#[test]
fn numbers_of_controls() {
    compare("control_numbers");
}

#[test]
fn commands_of_buttons() {
    compare("commands");
}

#[test]
fn element_internals() {
    compare("element_internals");
}

/// `getHTML()`, `part`, `checkVisibility()`, the carets at a point, `x` and
/// `y` of images, processing instructions and the small members of
/// `Document`.
#[test]
fn members_of_documents() {
    compare("document_members");
}

#[test]
fn declarative_shadow_roots_and_visibility() {
    compare("declarative_roots");
}

#[test]
fn xml_documents_and_their_serialization() {
    compare("xml");
}

#[test]
fn xpath_expressions() {
    compare("xpath");
}

#[test]
fn xpath_results() {
    compare("xpath_results");
}

/// What names a node follows it into another document and back: the
/// internals, states, validity, labels and submission value of a custom
/// element, `XPathResult`, `XPathExpression` and `CaretPosition`.
#[test]
fn objects_of_moved_nodes() {
    compare("moved_objects");
}

/// A resolver that evaluates again, with nested parentheses in each level, ends
/// with an exception of the script: the parser is not on the stack while the page's
/// function runs.
#[test]
fn an_xpath_resolver_that_evaluates_again() {
    on_page_thread(|| {
        let (mut page, _site) = common::open_site("<!DOCTYPE html><p>", |_| None);
        let depth = answer(
            &mut page,
            "(()=>{let d=0,first='';const e='('.repeat(100)+'p:a'+')'.repeat(100);\
             const r=()=>{d++;try{document.evaluate(e,document,r,0,null)}\
             catch(x){first=first||x.name}return 'u'};r();return first+' '+(d>50)})()",
        );
        // The error at the limit of the stack is reported, and the prefix has no namespace.
        assert_eq!(depth, "NamespaceError true");
        // The namespaces come in the order of the text, one call for each use.
        let calls = answer(
            &mut page,
            "(()=>{const c=[];document.evaluate('a:x/b:y | a:z',document,\
             p=>{c.push(p);return 'u'},7,null);return c.join()})()",
        );
        assert_eq!(calls, "a,b,a");
    });
}
