//! Scripts that give lines `name = value`, compared with the lines that Chrome gave.

#![allow(clippy::unwrap_used)] // Test code.

use std::sync::Arc;
use std::time::Duration;

use swb_engine::Size;

use super::{OnePage, new_page, on_page_thread, pump_for, value};

/// Runs `script` in a page with `html` and compares the lines that it gives with those of
/// Chrome. `departures`: the name of a line, a part of it, and what swb has there.
pub(crate) fn compare(
    html: &'static str,
    script: &'static str,
    chrome: &'static str,
    departures: &'static [(&'static str, &'static str, &'static str)],
) {
    on_page_thread(move || {
        let mut page = new_page(Arc::new(OnePage::new(html)), 1, Size::new(800.0, 600.0));
        page.set_javascript(true);
        page.navigate(super::CASE_PAGE.parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        let start = script.find("\n(").unwrap();
        let script = script[start..].trim_end();
        value(
            &mut page,
            &format!("var got; Promise.resolve({script}).then(r => got = r); 0"),
        );
        pump_for(&mut page, Duration::from_millis(400));
        let got = super::answer(&mut page, "got");
        let mut got = got.as_str().expect("the script ends").lines();
        let mut wrong = Vec::new();
        for want in chrome.lines() {
            let name = want.split(" = ").next().unwrap();
            let departure = departures.iter().find(|d| d.0 == name);
            let want = &departure.map_or(want.to_owned(), |d| want.replace(d.1, d.2));
            let got = got.next().unwrap_or("nothing");
            if got != want {
                wrong.push(format!("{got}\n  Chrome: {want}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}
