//! CSS Nesting 1 (M28 step 1, ADR 0074): nested style rules, `&`, conditional rules and
//! layers inside style rules, declarations after nested rules, and their CSSOM. Every case
//! of the Chromium probe `tools/probes/css-nesting.json` (the trees of rules of 56 sheets
//! and 36 more serializations with `selectorText` and `cssText`, the changes of rules by
//! scripts, the cascade of nested rules, error recovery, top-level `&`, `querySelector` and
//! `CSS.supports` with `&`),
//! with the answers of Chromium 148 in `tests/data/css-nesting.json` (three equal runs of
//! `swbtools probe --json --compact`), and the case `css-nesting` of `github-css.json`
//! (`data/css-nesting-site.json`).
//!
//! - `js` rows: the expression's value (`dump()` of a page lists the rule tree and the
//!   `cssText` of the rules).
//! - `style` rows: `getComputedStyle` values.
//! - `boxes` rows: the border box of an element, within 0.5 px.
//!
//! [`DEPARTURES`] lists the rows where swb differs on purpose. The fork's tests of states,
//! parents and the growth of selectors follow the probe test.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Size, Url};

use common::probe_rows::{box_row, load_cases, style_row_at_once, viewport_of};
use common::{CASE_PAGE, OnePage, answer, differences, new_page, on_page_thread, on_page_threads};

/// Rows where swb differs on purpose: (case, rows, why).
const DEPARTURES: &[(&str, &[usize], &str)] = &[
    (
        "style-extra-first-line",
        &[1],
        "`getComputedStyle(e, '::first-line')` and `'::selection'` give the element's style in swb (the controls without nesting show it: not a nesting departure)",
    ),
    (
        "style-extra-first-line-control",
        &[1],
        "the same, without nesting",
    ),
    (
        "style-extra-marker-selection",
        &[1],
        "the same for `::selection`",
    ),
    (
        "style-extra-selection-control",
        &[1],
        "the same for `::selection`, without nesting",
    ),
    (
        "script-insert-delete",
        &[33, 34],
        "`insertRule` of a style rule: Chromium takes the first rule of a text that has a stray `}` after it (`a{top:0}}`) and ignores the rest, swb refuses the text (SyntaxError)",
    ),
];

/// A page that shows `html`, loaded.
fn open(html: &str, size: Size) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(html)), 4, size);
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page
}

fn check_js(case: &str, row: usize, page: &mut Page, result: &Value) -> Option<String> {
    let query = result["label"].as_str().unwrap();
    let want = &result["value"];
    let got = answer(page, query);
    (&got != want).then(|| {
        format!(
            "{case} #{row} {}:\n{}",
            &query[..query.len().min(160)],
            differences(want, &got)
        )
    })
}

fn listed(case: &str, row: usize) -> bool {
    DEPARTURES
        .iter()
        .any(|(name, rows, _)| *name == case && rows.contains(&row))
}

fn run_case(case: &'static Value, results: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let mut page = open(case["html"].as_str().unwrap(), viewport_of(results));
    let mut failures = Vec::new();
    for (row, result) in results["results"].as_array().unwrap().iter().enumerate() {
        let failure = match result["kind"].as_str().unwrap() {
            "js" => check_js(name, row, &mut page, result),
            "style" => style_row_at_once(name, row, &mut page, result),
            "boxes" => box_row(name, row, &mut page, result, 0.5),
            other => Some(format!("{name} #{row}: unknown kind {other}")),
        };
        match (failure, listed(name, row)) {
            (Some(f), false) => failures.push(f),
            (None, true) => failures.push(format!(
                "{name} #{row} matches Chromium now: remove it from DEPARTURES"
            )),
            _ => {}
        }
    }
    failures
}

#[test]
fn the_probe_cases_match_chromium() {
    let mut cases = load_cases(
        "tools/probes/css-nesting.json",
        include_str!("data/css-nesting.json"),
    );
    // The case of the GitHub probe that used to differ (boxes of nested rules).
    cases.extend(load_cases(
        "tools/probes/github-css.json",
        include_str!("data/css-nesting-site.json"),
    ));
    let runs = on_page_threads(
        cases
            .into_iter()
            .map(|(case, answer)| move || run_case(case, answer)),
    );
    let failures: Vec<String> = runs.into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn departures_have_a_reason_and_name_a_case() {
    let cases = load_cases(
        "tools/probes/css-nesting.json",
        include_str!("data/css-nesting.json"),
    );
    for (name, rows, why) in DEPARTURES {
        assert!(!why.is_empty() && !rows.is_empty(), "{name}");
        assert!(
            cases.iter().any(|(case, _)| case["name"] == *name),
            "{name}"
        );
    }
}

#[test]
fn styles_follow_changes_of_states_parents_and_rules() {
    on_page_thread(|| {
        let mut page = open(
            "<!doctype html><style id=s>\
             .card { color: rgb(1, 1, 1); & .t { color: rgb(2, 2, 2); }\
               &.on { .t { color: rgb(3, 3, 3); } }\
               @media (min-width: 1px) { &.wide { color: rgb(4, 4, 4); } } }\
             </style><div id=c class=card><p id=t class=t>x</p></div>",
            Size::new(800.0, 600.0),
        );
        let color = |id: &str| format!("getComputedStyle({id}).color");
        for (change, id, expected) in [
            ("0", "t", "rgb(2, 2, 2)"),
            ("c.classList.add('on')", "t", "rgb(3, 3, 3)"),
            ("c.classList.add('wide')", "c", "rgb(4, 4, 4)"),
            // The rules inside follow the selectors of the parent rule.
            (
                "s.sheet.cssRules[0].selectorText = '.none'",
                "t",
                "rgb(0, 0, 0)",
            ),
            (
                "s.sheet.cssRules[0].selectorText = '#c'",
                "t",
                "rgb(3, 3, 3)",
            ),
            (
                "s.sheet.cssRules[0].insertRule('color: rgb(5, 5, 5) !important', 3)",
                "c",
                "rgb(5, 5, 5)",
            ),
            (
                "s.sheet.cssRules[0].cssRules[3].style.setProperty('color', 'rgb(6, 6, 6)', 'important')",
                "c",
                "rgb(6, 6, 6)",
            ),
            ("s.sheet.cssRules[0].deleteRule(3)", "c", "rgb(4, 4, 4)"),
        ] {
            answer(&mut page, &format!("{{ {change}; 0 }}"));
            assert_eq!(answer(&mut page, &color(id)), expected, "{change}");
        }
    });
}

/// Many nested rules in a rule with many selectors: the stylist stops at a bound.
#[test]
fn many_nested_rules_in_a_long_list_are_bounded() {
    on_page_thread(|| {
        let parent = "u,".repeat(20_000);
        for inside in ["b{top:0}", "top:0;b{}", "@media all{top:0}"] {
            let rules = inside.repeat(10_000);
            let mut page = open(
                &format!(
                    "<!doctype html><style>{parent}u{{{rules}}} p {{ color: rgb(1, 1, 1); }}</style><p id=p>x"
                ),
                Size::new(800.0, 600.0),
            );
            let color = answer(&mut page, "getComputedStyle(p).color");
            assert_eq!(color, "rgb(1, 1, 1)", "{inside}");
        }
    });
}

/// Selectors that double with each level are cut off, and the page keeps working.
#[test]
fn growing_selectors_are_bounded() {
    on_page_thread(|| {
        let mut css = String::from("p { color: rgb(1, 1, 1); } p, b {");
        css.push_str(&"& &, & {".repeat(60));
        css.push_str("top: 0;");
        css.push_str(&"}".repeat(61));
        let mut page = open(
            &format!("<!doctype html><style>{css}</style><p id=p>x"),
            Size::new(800.0, 600.0),
        );
        assert_eq!(
            answer(&mut page, "getComputedStyle(p).color"),
            "rgb(1, 1, 1)"
        );
        let depth = "{ let n = 0; let r = document.styleSheets[0].cssRules[1]; \
                     while (r) { n++; r = r.cssRules?.[0]; } n }";
        assert_eq!(answer(&mut page, depth), 61);
    });
}
