//! `Intl` against Chromium 159 (ADR 0066). Each line of the data files is
//! an expression, a tab and what Chromium gives for it: a text or an object
//! as JSON, another value as text, an error as its name and message. The
//! time zone of the expressions is in their options.

mod common;

use common::run;

/// Evaluates the expressions of a file in one run and reports what differs.
fn check_file(text: &str) {
    let cases = text.lines().filter_map(|line| line.split_once('\t'));
    let cases: Vec<(&str, &str)> = cases.collect();
    let mut source = String::from(
        "function show(f) { let v; try { v = f() } catch (e) { return e.name + ': ' + e.message }
         return typeof v == 'string' || typeof v == 'object' ? JSON.stringify(v) : String(v) }\n",
    );
    for (expression, _) in &cases {
        source.push_str("print(show(() => (");
        source.push_str(expression);
        source.push_str(")).split('\\n').join('\\\\n'));\n");
    }
    let output = run(&source, false);
    let mut failures = Vec::new();
    let mut lines = output.lines();
    for (expression, expected) in &cases {
        let actual = lines.next().unwrap_or("(no output)");
        if actual != *expected {
            failures.push(format!(
                "{expression}\n  chromium {expected}\n  swb      {actual}"
            ));
        }
    }
    let (count, all) = (failures.len(), cases.len());
    failures.truncate(20);
    assert!(
        count == 0,
        "{count} of {all} differ:\n{}",
        failures.join("\n")
    );
}

#[test]
fn constructors() {
    check_file(include_str!("data/intl-constructors.tsv"));
}

/// The existing functions have the locales beyond English only on macOS
/// (docs/macos-port.md).
#[cfg(target_os = "macos")]
#[test]
fn locales() {
    check_file(include_str!("data/intl-locales.tsv"));
}

#[cfg(target_os = "macos")]
#[test]
fn methods_of_other_objects_use_the_locales() {
    common::check_cases(&[
        (
            "print((1234567.891).toLocaleString('hr-HR'))",
            "1.234.567,891",
        ),
        (
            "print((1234.5).toLocaleString('de-DE', {style: 'currency', currency: 'EUR'}))",
            "1.234,50\u{a0}€",
        ),
        (
            "print(12345678901234567890n.toLocaleString('de'))",
            "12.345.678.901.234.567.890",
        ),
        ("print([1234.5, 0.25].toLocaleString('hr'))", "1.234,5,0,25"),
        (
            "print(new Date(0).toLocaleDateString('hr-HR', {timeZone: 'UTC', dateStyle: 'full'}))",
            "četvrtak, 1. siječnja 1970.",
        ),
        (
            "print(new Date(0).toLocaleTimeString('ja', {timeZone: 'UTC'}))",
            "0:00:00",
        ),
        (
            "print(['č', 'd', 'c', 'ž', 'z', 'ć'].sort((a, b) => a.localeCompare(b, 'hr')).join(''))",
            "cčćdzž",
        ),
        (
            "print(['z', 'ä', 'a'].sort(new Intl.Collator('sv').compare).join(''), ['z', 'ä', 'a'].sort(new Intl.Collator('de').compare).join(''))",
            "azä aäz",
        ),
    ]);
}
