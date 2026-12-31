//! Scripts that give lines `name = value`, compared with the lines that Chrome gave.

#![allow(clippy::unwrap_used)] // Test code.

use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_engine::Size;

use super::{OnePage, new_page, on_page_thread, pump_for, value};

/// Runs `script` in a page with `html` and compares the lines that it gives with those of
/// Chrome. `departures`: the name of a line, a part of it, and what swb has there.
pub(crate) fn compare(
    html: &'static str,
    script: &'static str,
    chrome: &'static str,
    departures: &[(&'static str, &'static str, &'static str)],
) {
    compare_with(html, script, chrome, departures, |a, b| a == b);
}

/// [`compare`], but numbers can differ by 0.001 of their size (or by 0.0002): coordinates of colors, which
/// Chrome converts with other rounded matrices.
#[allow(dead_code)] // Not every test program has colors.
pub(crate) fn compare_near(
    html: &'static str,
    script: &'static str,
    chrome: &'static str,
    departures: &[(&'static str, &'static str, &'static str)],
) {
    compare_with(html, script, chrome, departures, near);
}

/// True if the texts have the same words and nearly the same numbers.
fn near(a: &str, b: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        text.split_inclusive([' ', ',', '(', ')', '%'])
            .flat_map(|w| {
                let (word, end) = w.split_at(w.len() - usize::from(w.len() > 1));
                [word.to_owned(), end.to_owned()]
            })
            .collect()
    };
    let (a, b) = (words(a), words(b));
    let same = |(a, b): (&String, &String)| {
        a == b
            || matches!((a.parse::<f64>(), b.parse::<f64>()), (Ok(x), Ok(y))
                if (x - y).abs() <= (y.abs() * 0.001).max(0.0002))
    };
    a.len() == b.len() && a.iter().zip(&b).all(same)
}

fn compare_with(
    html: &'static str,
    script: &'static str,
    chrome: &'static str,
    departures: &[(&'static str, &'static str, &'static str)],
    same: fn(&str, &str) -> bool,
) {
    let departures = departures.to_vec();
    on_page_thread(move || {
        let mut page = new_page(
            Arc::new(OnePage::with_data_urls(html)),
            1,
            Size::new(800.0, 600.0),
        );
        page.set_javascript(true);
        page.navigate(super::CASE_PAGE.parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        let start = script.find("\n(").unwrap();
        let script = script[start..].trim_end();
        value(
            &mut page,
            &format!(
                "var got; Promise.resolve({script}).then(r => got = r, e => got = `error: ${{e}}`); 0"
            ),
        );
        let started = Instant::now();
        while super::answer(&mut page, "got === undefined") == true
            && started.elapsed() < Duration::from_secs(40)
        {
            pump_for(&mut page, Duration::from_millis(30));
        }
        let got = super::answer(&mut page, "got");
        let mut got = got.as_str().expect("the script ends").lines();
        let mut wrong = Vec::new();
        for want in chrome.lines() {
            let name = want.split(" = ").next().unwrap();
            let departure = departures.iter().find(|d| d.0 == name);
            let want = &departure.map_or(want.to_owned(), |d| want.replace(d.1, d.2));
            let got = got.next().unwrap_or("nothing");
            if !same(got, want) {
                wrong.push(format!("{got}\n  Chrome: {want}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}
