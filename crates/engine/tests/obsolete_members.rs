//! The obsolete members of the element interfaces and `ARIAMixin` on `Element` (M26 step 1,
//! fork 4e721b24, measured again, with the members of frames and `marquee`): the case of `tools/probes/obsolete-members.json` against
//! Chromium 148's answers (`tests/data/obsolete-members.json`, three equal runs). Each of the
//! 122 obsolete members and the 44 ARIA members that reflect a string gets 8 to 13 values, a
//! content attribute set, empty and removed; the answer is what the member and the attribute say
//! after each step.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Size, Url};

use common::{CASE_PAGE, OnePage, answer, new_page};

const CASE: &str = include_str!("../../../tools/probes/obsolete-members.json");
const ANSWERS: &str = include_str!("data/obsolete-members.json");

/// Members whose answers differ from Chromium's: (key, why).
const DEPARTURES: &[(&str, &str)] = &[];

#[test]
fn the_members_reflect_as_in_chromium() {
    common::on_page_thread(|| {
        let case: Value = serde_json::from_str(CASE).unwrap();
        let answers: Value = serde_json::from_str(ANSWERS).unwrap();
        let html = case["cases"][0]["html"].as_str().unwrap();
        let result = &answers["cases"][0]["results"][0];
        let expression = result["label"].as_str().unwrap();
        assert_eq!(
            expression,
            case["cases"][0]["measure"][0]["js"].as_str().unwrap()
        );
        let want = result["value"].as_object().unwrap();
        let mut page = new_page(Arc::new(OnePage::new(html)), 2, Size::new(800.0, 600.0));
        page.set_javascript(true);
        page.navigate(Url::parse(CASE_PAGE).unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(30)));
        let got = answer(&mut page, expression);
        let got = got.as_object().unwrap_or_else(|| panic!("{got}"));
        let mut failures = Vec::new();
        for (key, want) in want {
            let got = got.get(key).and_then(Value::as_str).unwrap_or("(missing)");
            let want = want.as_str().unwrap();
            let listed = DEPARTURES.iter().any(|(k, _)| k == key);
            if got != want && !listed {
                failures.push(format!("{key}\n  swb      {got}\n  Chromium {want}"));
            }
            if got == want && listed {
                failures.push(format!("{key} is listed as a departure but equal"));
            }
        }
        assert_eq!(got.len(), want.len(), "the same members");
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}
