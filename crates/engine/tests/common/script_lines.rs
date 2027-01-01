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

/// Runs `script` and compares its lines with those of Chrome; numbers can differ by
/// `tolerance`. `known`: the names of the lines that swb answers otherwise. A line in it
/// that is right fails the test too.
#[allow(dead_code)] // Not every test program has lengths.
pub(crate) fn compare_within(
    html: &'static str,
    script: &'static str,
    chrome: &'static str,
    tolerance: f64,
    known: &[&'static str],
) {
    let got = lines_of(html, script);
    let mut got = got.lines();
    let mut wrong = Vec::new();
    for want in chrome.lines() {
        let name = want.split(" = ").next().unwrap();
        let got = got.next().unwrap_or("nothing");
        if same_numbers(got, want, tolerance) == known.contains(&name) {
            wrong.push(format!("{got}\n  Chrome: {want}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// True if the texts are the same but for numbers that differ by at most `tolerance`.
fn same_numbers(a: &str, b: &str, tolerance: f64) -> bool {
    let split = |text: &str| -> Vec<String> {
        let mut parts = vec![String::new()];
        let mut in_number = false;
        for c in text.chars() {
            let number = c.is_ascii_digit() || matches!(c, '.' | '-');
            if number != in_number {
                in_number = number;
                parts.push(String::new());
            }
            parts.last_mut().unwrap().push(c);
        }
        parts
    };
    let (a, b) = (split(a), split(b));
    let same = |(a, b): (&String, &String)| {
        a == b
            || matches!((a.parse::<f64>(), b.parse::<f64>()), (Ok(x), Ok(y))
                if (x - y).abs() <= tolerance)
    };
    a.len() == b.len() && a.iter().zip(&b).all(same)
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
    let got = lines_of(html, script);
    let mut got = got.lines();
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
}

/// The lines that `script` gives in a page with `html`.
fn lines_of(html: &'static str, script: &'static str) -> String {
    let (send, receive) = std::sync::mpsc::channel();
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
        let got = got.as_str().expect("the script ends").to_owned();
        send.send(got).unwrap();
    });
    receive.recv().unwrap()
}
