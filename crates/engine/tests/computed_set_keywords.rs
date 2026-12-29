//! The set values of the properties that swb does not support, in
//! `getComputedStyle()` (M26 step 1, ADR 0067 amendment): the cases of
//! `tools/probes/computed-set-keywords.json` against Chromium 148's answers
//! (`tests/data/computed-set-keywords.json`, three equal runs).
//!
//! A page that sets such a property to one keyword (or to a CSS-wide
//! keyword) reads the value that the cascade chose, with the inheritance of
//! the property. A value that is not one keyword reads the initial value
//! (a departure, listed below). `CSS.supports()`, `@supports` and the CSSOM
//! still say that swb does not know the property
//! (`computed_initial.rs`, and the last test here).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Size, Url};

use common::{CASE_PAGE, OnePage, answer, new_page};

/// The cases (documents and expressions) and Chromium's answers.
const CASES: &str = include_str!("../../../tools/probes/computed-set-keywords.json");
const ANSWERS: &str = include_str!("data/computed-set-keywords.json");

/// Where swb answers differently from Chromium 148: (case, key, why). The
/// keys of `other-values` are in [`OTHER_VALUES`].
const DEPARTURES: &[(&str, &str, &str)] = &[
    (
        "restyle",
        "8",
        "`element.style.cssText` is parsed by the CSSOM, which drops a property that swb does not know",
    ),
    ("restyle", "9", "as 8: the earlier `cssText` was lost"),
    ("restyle", "10", "as 8: the earlier `cssText` was lost"),
    (
        "pseudo-elements",
        "e::first-line font-kerning",
        "the rules of `::first-line` do not apply (`PseudoElement::Unstyled`)",
    ),
    (
        "shorthands-and-aliases",
        "w18 line-break",
        "`-webkit-line-break` is not linked with `line-break`: the set value does not reach `line-break`",
    ),
    (
        "shorthands-and-aliases",
        "w19 -webkit-line-break",
        "as w18: `line-break` does not reach `-webkit-line-break`",
    ),
];

/// The properties that swb supports now (M28 step 5, `css_second_set_small.rs`): their values
/// are not departures of this test.
const SUPPORTED: &[&str] = &[
    "background-blend-mode",
    "caret-color",
    "orphans",
    "quotes",
    "scrollbar-color",
    "scrollbar-gutter",
    "widows",
];

/// True if `key` of `other-values` is a value of a property of [`SUPPORTED`].
fn supported(key: &str) -> bool {
    key.split(':')
        .next()
        .is_some_and(|name| SUPPORTED.contains(&name))
}

/// The values of `other-values` that Chromium keeps and swb does not (the
/// property reads its initial value), by key: why.
const OTHER_VALUES: &[(&str, &str)] = &[
    (
        "scroll-snap-type: x mandatory",
        "two or more values, or a list",
    ),
    (
        "scroll-snap-align: start end",
        "two or more values, or a list",
    ),
    ("column-rule-width: 7px", "a number or a length"),
    ("text-emphasis-style: \"x\"", "a string"),
    (
        "text-emphasis-style: open circle",
        "two or more values, or a list",
    ),
    ("text-emphasis: circle red", "a color"),
    ("text-emphasis: transparent", "a color"),
    ("text-emphasis-color: red", "a color"),
    (
        "text-emphasis-position: under left",
        "two or more values, or a list",
    ),
    ("accent-color: red", "a color"),
    ("column-rule-color: red", "a color"),
    (
        "font-size-adjust: from-font",
        "an identifier that is not a keyword of the property (`from-font`, `bottom`, `foo`, `--x`)",
    ),
    ("font-size-adjust: 0.5", "a number or a length"),
    (
        "offset-anchor: bottom",
        "an identifier that is not a keyword of the property (`from-font`, `bottom`, `foo`, `--x`)",
    ),
    ("offset-anchor: 10px 20px", "two or more values, or a list"),
    ("offset-distance: 5px", "a number or a length"),
    ("offset-path: path(\"M 0 0 L 10 10\")", "a string"),
    ("offset-rotate: 45deg", "a number or a length"),
    (
        "offset-position: 10px 10px",
        "two or more values, or a list",
    ),
    ("overflow-clip-margin: 5px", "a number or a length"),
    ("zoom: 2", "a number or a length"),
    ("-webkit-box-flex: 1", "a number or a length"),
    ("-webkit-box-ordinal-group: 3", "a number or a length"),
    (
        "-webkit-box-reflect: below",
        "an identifier that is not a keyword of the property (`from-font`, `bottom`, `foo`, `--x`)",
    ),
    ("math-depth: 2", "a number or a length"),
    ("shape-margin: 5px", "a number or a length"),
    ("shape-outside: circle(40%)", "a function"),
    ("shape-image-threshold: 0.5", "a number or a length"),
    ("hyphenate-character: \"x\"", "a string"),
    (
        "hyphenate-limit-chars: 5 2 2",
        "two or more values, or a list",
    ),
    ("initial-letter: 3", "a number or a length"),
    (
        "page: foo",
        "an identifier that is not a keyword of the property (`from-font`, `bottom`, `foo`, `--x`)",
    ),
    (
        "font-palette: --x",
        "an identifier that is not a keyword of the property (`from-font`, `bottom`, `foo`, `--x`)",
    ),
    ("font-language-override: \"TRK\"", "a string"),
    ("font-variant-alternates: stylistic(x)", "a function"),
    (
        "font-variant-east-asian: jis78 ruby",
        "two or more values, or a list",
    ),
    (
        "-webkit-mask-box-image-repeat: repeat stretch",
        "two or more values, or a list",
    ),
    (
        "-webkit-mask-box-image-slice: 5 fill",
        "two or more values, or a list",
    ),
    (
        "text-justify: var(--x, none)",
        "a `var()` value is valid for any property: not computed",
    ),
];

fn open(html: &str) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(html)), 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page
}

/// The case `name` of the case file and of the answers: (document,
/// expression, Chromium's value).
fn case(name: &str) -> (String, String, Value) {
    let cases: Value = serde_json::from_str(CASES).unwrap();
    let answers: Value = serde_json::from_str(ANSWERS).unwrap();
    let find = |file: &Value| {
        file["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap()
            .clone()
    };
    let (case, answer) = (find(&cases), find(&answers));
    let html = case["html"].as_str().unwrap().to_owned();
    let result = &answer["results"][0];
    let expression = result["label"].as_str().unwrap().to_owned();
    assert_eq!(expression, case["measure"][0]["js"].as_str().unwrap());
    (html, expression, result["value"].clone())
}

/// The keys at which `got` and `want` differ (a key of one only counts).
fn differences(got: &Value, want: &Value) -> Vec<String> {
    match (got, want) {
        (Value::Object(g), Value::Object(w)) => {
            let mut keys: Vec<&String> = g.keys().chain(w.keys()).collect();
            keys.sort();
            keys.dedup();
            keys.into_iter()
                .filter(|k| g.get(*k) != w.get(*k))
                .cloned()
                .collect()
        }
        (Value::Array(g), Value::Array(w)) => (0..g.len().max(w.len()))
            .filter(|&i| g.get(i) != w.get(i))
            .map(|i| i.to_string())
            .collect(),
        _ => vec!["(the whole answer)".to_owned()],
    }
}

/// Runs case `name` and checks that swb differs from Chromium at the listed
/// keys only (and at all of them).
fn check(name: &'static str) {
    common::on_page_thread(move || {
        let (html, expression, want) = case(name);
        let mut page = open(&html);
        let got = answer(&mut page, &expression);
        let mut failures = Vec::new();
        let listed: Vec<&str> = DEPARTURES
            .iter()
            .filter(|(case, _, _)| *case == name)
            .map(|(_, key, _)| *key)
            .collect();
        let differing = differences(&got, &want);
        for key in &differing {
            if !listed.contains(&key.as_str()) {
                failures.push(format!(
                    "{name} {key}: swb {}, Chromium {}",
                    pick(&got, key),
                    pick(&want, key)
                ));
            }
        }
        for key in &listed {
            if !differing.iter().any(|d| d == key) {
                failures.push(format!("{name} {key} is listed as a departure but equal"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

fn pick(value: &Value, key: &str) -> String {
    match value {
        Value::Object(o) => o.get(key).map_or("-".to_owned(), Value::to_string),
        Value::Array(a) => key
            .parse::<usize>()
            .ok()
            .and_then(|i| a.get(i))
            .map_or("-".to_owned(), Value::to_string),
        other => other.to_string(),
    }
}

#[test]
fn every_keyword_in_a_style_attribute() {
    check("keywords-style-attribute");
}

#[test]
fn every_keyword_in_a_rule_in_upper_case() {
    check("keywords-rule");
}

#[test]
fn inheritance_of_each_property() {
    check("inheritance");
}

#[test]
fn css_wide_keywords() {
    check("css-wide-keywords");
}

#[test]
fn the_cascade() {
    check("cascade");
}

#[test]
fn invalid_values_drop_the_declaration() {
    check("invalid-values");
}

#[test]
fn shorthands_and_prefixed_names() {
    check("shorthands-and-aliases");
}

#[test]
fn the_all_shorthand() {
    check("all-shorthand");
}

/// `all` against `revert-layer` and `revert` in layers (M26 step 1 review).
#[test]
fn the_all_shorthand_in_layers() {
    check("all-in-layers");
}

/// `text-emphasis` with a color alone resets the style (M26 step 1 review).
#[test]
fn text_emphasis_with_a_color_alone() {
    check("emphasis-colors");
}

#[test]
fn pseudo_elements() {
    check("pseudo-elements");
}

#[test]
fn restyle_after_changes() {
    check("restyle");
}

/// A value that is not one keyword reads the initial value in swb. The
/// values that Chromium keeps are the departures ([`OTHER_VALUES`]); the
/// others have the initial value in Chromium too.
#[test]
fn other_values_read_the_initial_value() {
    common::on_page_thread(|| {
        let (html, expression, want) = case("other-values");
        let mut page = open(&html);
        let got = answer(&mut page, &expression);
        let (got, want) = (got.as_object().unwrap(), want.as_object().unwrap());
        assert_eq!(got.len(), want.len());
        let mut failures = Vec::new();
        let mut kept = Vec::new();
        for (key, pair) in got.iter().filter(|(key, _)| !supported(key)) {
            let (value, initial) = (&pair[0], &pair[1]);
            if value != initial {
                failures.push(format!("{key}: swb `{value}`, initial `{initial}`"));
            }
            if want[key][0] != want[key][1] {
                kept.push(key.as_str());
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        let mut listed: Vec<&str> = OTHER_VALUES.iter().map(|(key, _)| *key).collect();
        kept.sort_unstable();
        listed.sort_unstable();
        assert_eq!(kept, listed, "the values that Chromium keeps");
    });
}

/// The detection does not change when the page sets a property of the table
/// to a keyword: the computed style has the set value; the `style`
/// attribute, `CSS.supports()` and `@supports` say that swb does not know
/// the property.
#[test]
fn detection_still_says_that_the_property_is_unknown() {
    common::on_page_thread(|| {
        let mut page = open(
            "<!DOCTYPE html><style>@supports (scroll-behavior: smooth) { #d { margin-left: 7px } }\
             @supports not (scroll-behavior: smooth) { #d { margin-right: 9px } }\
             html { scroll-behavior: smooth }</style>\
             <div id=d style='scroll-behavior: smooth; text-justify: inter-word'>a</div>",
        );
        let got = answer(
            &mut page,
            "const c = getComputedStyle(d);
             [c.scrollBehavior, c.getPropertyValue('text-justify'), 'scrollBehavior' in d.style,
              d.style.scrollBehavior === undefined, d.style.getPropertyValue('scroll-behavior'),
              CSS.supports('scroll-behavior', 'smooth'), CSS.supports('(scroll-behavior: x)'),
              d.style.length, c.marginLeft, c.marginRight,
              getComputedStyle(document.documentElement).scrollBehavior].join('|')",
        );
        assert_eq!(
            got,
            "smooth|inter-word|false|true||false|false|0|0px|9px|smooth"
        );
    });
}
