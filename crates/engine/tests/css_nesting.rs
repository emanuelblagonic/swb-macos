//! CSS Nesting 1: nested style rules, `&`, conditional rules and layers inside style rules,
//! declarations after nested rules, and their CSSOM.
//!
//! `css_nesting/page.html` writes what it finds into its `pre`: the rules of 24 sheets (kind,
//! selectors, declarations, `cssText`), changes of the rules by scripts, and computed values.
//! `css_nesting/chrome.txt` is what Chrome 159 wrote (`CSSStyleRule.styleMap`, which swb does
//! not have, is left out by the page).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{Page, Size, Url};

use common::{CASE_PAGE, OnePage, answer, new_page, on_page_thread};

/// A page of `html`, loaded.
fn page(html: &str) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(html)), 4, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page
}

#[test]
fn the_rules_are_those_of_chrome() {
    on_page_thread(|| {
        let mut page = page(include_str!("css_nesting/page.html"));
        let found = answer(&mut page, "document.getElementById('o').textContent");
        let expected = include_str!("css_nesting/chrome.txt");
        for (found, expected) in found.as_str().unwrap().lines().zip(expected.lines()) {
            assert_eq!(found, expected);
        }
        let lines = found.as_str().unwrap().lines().count();
        assert_eq!(lines, expected.lines().count());
    });
}

#[test]
fn styles_follow_changes_of_states_parents_and_rules() {
    on_page_thread(|| {
        let mut page = page(
            "<!doctype html><style id=s>\
             .card { color: rgb(1, 1, 1); & .t { color: rgb(2, 2, 2); }\
               &.on { .t { color: rgb(3, 3, 3); } }\
               @media (min-width: 1px) { &.wide { color: rgb(4, 4, 4); } } }\
             </style><div id=c class=card><p id=t class=t>x</p></div>",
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
            let mut page = page(&format!(
                "<!doctype html><style>{parent}u{{{rules}}} p {{ color: rgb(1, 1, 1); }}</style><p id=p>x"
            ));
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
        let mut page = page(&format!("<!doctype html><style>{css}</style><p id=p>x"));
        assert_eq!(
            answer(&mut page, "getComputedStyle(p).color"),
            "rgb(1, 1, 1)"
        );
        let depth = "{ let n = 0; let r = document.styleSheets[0].cssRules[1]; \
                     while (r) { n++; r = r.cssRules?.[0]; } n }";
        assert_eq!(answer(&mut page, depth), 61);
    });
}
