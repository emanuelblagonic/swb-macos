//! The initial values of the properties that swb does not support in
//! `getComputedStyle()` (M25 step 4): the values of
//! `tools/probes/computed-initial.json` (the 176 properties that swb does not
//! compute, as Chromium 148 resolves them for a `div`; answers in
//! `tests/data/computed-initial.json`, three equal runs).
//!
//! A script reads such a property without a check (the animation library of
//! miro.com calls `getComputedStyle(e).writingMode.endsWith("rl")`). swb
//! lays out as if each had its initial value, so a computed style has it. The
//! detection stays as it was: `CSS.supports()`, `@supports` and the `style`
//! attribute say that swb does not know the property.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Size, Url};

use common::{CASE_PAGE, OnePage, answer, new_page};

/// The properties that swb gives no computed value, by name prefix: (prefix,
/// why). A property of Chromium's list that swb answers with the empty
/// string must have a prefix here.
const NO_VALUE: &[(&str, &str)] = &[
    (
        "anchor-",
        "new properties that pages detect in a computed style: anchor positioning",
    ),
    ("position-", "anchor positioning"),
    ("scroll-timeline-", "scroll timelines"),
    ("view-timeline-", "view timelines"),
    ("timeline-", "scroll and view timelines"),
    ("trigger-", "scroll-triggered animations"),
    ("animation-trigger", "scroll-triggered animations"),
    ("view-transition-", "view transitions"),
    ("interest-", "interest invokers"),
    ("interactivity", "inert as a property"),
    ("reading-", "reading order"),
    ("scroll-initial-target", "new scroll features"),
    ("scroll-marker-group", "new scroll features"),
    ("scroll-target-group", "new scroll features"),
    ("corner-", "`corner-*-shape`"),
    ("border-shape", "new"),
    ("text-box-", "`text-box-trim`"),
    ("column-height", "new multicolumn properties"),
    ("column-wrap", "new multicolumn properties"),
    ("object-view-box", "new"),
    ("dynamic-range-limit", "new"),
    ("app-region", "Chromium only"),
    ("speak", "obsolete"),
    ("-webkit-locale", "Chromium only"),
    ("-webkit-rtl-ordering", "Chromium only"),
    ("-webkit-text-decorations-in-effect", "Chromium only"),
    ("-webkit-user-modify", "Chromium only"),
    (
        "stop-",
        "SVG: swb reads the properties from the elements when it draws them",
    ),
    ("flood-", "SVG, as `stop-`"),
    ("lighting-color", "SVG, as `stop-`"),
    ("marker-", "SVG, as `stop-`"),
    ("paint-order", "SVG, as `stop-`"),
    ("color-interpolation", "SVG, as `stop-`"),
    ("color-rendering", "SVG, as `stop-`"),
    ("buffered-rendering", "SVG, as `stop-`"),
    ("alignment-baseline", "SVG, as `stop-`"),
    ("baseline-shift", "SVG, as `stop-`"),
    ("cx", "SVG geometry, as `stop-`"),
    ("cy", "SVG geometry, as `stop-`"),
    ("r", "SVG geometry, as `stop-`"),
    ("rx", "SVG geometry, as `stop-`"),
    ("ry", "SVG geometry, as `stop-`"),
    ("x", "SVG geometry, as `stop-`"),
    ("y", "SVG geometry, as `stop-`"),
    ("d", "SVG geometry, as `stop-`"),
];

/// True if `name` is in [`NO_VALUE`]: a prefix, or a whole name for the
/// short ones.
fn has_no_value(name: &str) -> bool {
    NO_VALUE.iter().any(|(prefix, _)| {
        if prefix.len() <= 2 {
            name == *prefix
        } else {
            name.starts_with(prefix)
        }
    })
}

fn open(html: &'static str) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(html)), 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

#[test]
fn unsupported_properties_have_chromiums_initial_values() {
    common::on_page_thread(|| {
        let answers: Value =
            serde_json::from_str(include_str!("data/computed-initial.json")).unwrap();
        let result = &answers["cases"][0]["results"][0];
        let want = result["value"].as_object().unwrap();
        // The probe's expression holds the names; the page asks for the same.
        let expression = result["label"].as_str().unwrap();
        let mut page = open("<!DOCTYPE html><div id=d style='color: rgb(1, 2, 3)'>a</div>");
        let got = answer(&mut page, expression);
        let mut failures = Vec::new();
        let mut with_value = 0;
        for (name, want) in want {
            let got = got[name].as_str().unwrap_or("?");
            let want = want.as_str().unwrap();
            if got.is_empty() {
                if !has_no_value(name) {
                    failures.push(format!("{name}: swb has no value, Chromium `{want}`"));
                }
            } else if got != want {
                failures.push(format!("{name}: swb `{got}`, Chromium `{want}`"));
            } else {
                with_value += 1;
            }
            if has_no_value(name) && !got.is_empty() {
                failures.push(format!("{name} has a value now: remove it from NO_VALUE"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        assert!(with_value >= 100, "{with_value} properties with a value");
    });
}

/// The detection of a property that swb does not support (Chromium: `true`
/// for all of these): the computed style has the property (the keyword that
/// the page set, since M26 step 1), the `style` attribute, `CSS.supports()`
/// and `@supports` do not.
#[test]
fn detection_still_says_that_the_property_is_unknown() {
    common::on_page_thread(|| {
        let mut page = open(
            "<!DOCTYPE html><style>@supports (writing-mode: horizontal-tb) { #d { margin-left: 7px } }\
             @supports not (writing-mode: horizontal-tb) { #d { margin-right: 9px } }</style>\
             <div id=d style='color: rgb(1, 2, 3); writing-mode: vertical-rl'>a</div>",
        );
        let got = answer(
            &mut page,
            "const c = getComputedStyle(d);
             [c.writingMode, c['writing-mode'], c.getPropertyValue('writing-mode'), c.caretColor,
              c.getPropertyValue('Writing-Mode'), 'writingMode' in c, 'writingMode' in d.style,
              d.style.writingMode === undefined, d.style.getPropertyValue('writing-mode'),
              CSS.supports('writing-mode', 'horizontal-tb'), CSS.supports('(writing-mode: x)'),
              c.anchorName === undefined, c.marginLeft, c.marginRight].join('|')",
        );
        let write = answer(
            &mut page,
            "try { getComputedStyle(d).writingMode = 'x'; 'no error' } catch (e) { e.name }",
        );
        assert_eq!(write, "NoModificationAllowedError");
        assert_eq!(
            got,
            "vertical-rl|vertical-rl|vertical-rl|rgb(1, 2, 3)|vertical-rl|true|false|true||\
             false|false|true|0px|9px"
        );
    });
}
