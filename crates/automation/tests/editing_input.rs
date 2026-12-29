//! The caret keys, `Selection.modify`, the clipboard and compositions
//! (M27 step 6, ADR 0073 sections 10 to 12): the cases of the Chromium probes
//! `tools/probes/editing-motion.json`, `editing-clipboard.json` and
//! `editing-compose.json` run here with the same steps
//! (`swb_automation::run_steps`) and the queries are compared with the values
//! that Chromium 148 gave (`tests/data/editing-motion.json`, `-clipboard.json`
//! and `-compose.json`: `just probe --json FILE`, three equal runs).
//! `tests/data/editing-input-departures.json` lists the rows where swb differs
//! on purpose: the case, the query, swb's value, the reason. A row that no
//! longer differs fails the test, so that the list stays exact.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;
use common::{on_page_thread, repo_root, value};

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_automation::run_steps;
use swb_engine::{FontContext, Page, PageConfig, Size, Url};
use swb_net::NetworkFetcher;

/// A directory with test pages, removed at the end of the test.
struct Site(PathBuf);

impl Site {
    fn new(name: &str) -> Site {
        let dir =
            std::env::temp_dir().join(format!("swb-editing-input-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Site(dir)
    }

    fn page(&self, name: &str, html: &str) -> Url {
        let path = self.0.join(name);
        std::fs::write(&path, html).unwrap();
        Url::from_file_path(path).unwrap()
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A page with JavaScript on at `url` (800x600, test fonts), loaded.
fn open(url: Url) -> Page {
    let config = PageConfig {
        fetcher: Arc::new(NetworkFetcher::new()),
        notify: Arc::new(|| {}),
        network_threads: 2,
        scripts_allowed: true,
    };
    let mut page = Page::new(
        config,
        FontContext::for_tests(),
        Size::new(800.0, 600.0),
        1.0,
    );
    page.set_javascript(true);
    page.navigate(url);
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The document of a case: its `html`, or the text of its `html_file` (or the
/// file's) with the `html_replace` edits.
fn document(case: &Value) -> String {
    if let Some(html) = case["html"].as_str() {
        return html.to_owned();
    }
    let file = case["html_file"].as_str().unwrap();
    let mut html = std::fs::read_to_string(repo_root().join(file)).unwrap();
    for edit in case["html_replace"].as_array().into_iter().flatten() {
        let (old, new) = (edit[0].as_str().unwrap(), edit[1].as_str().unwrap());
        assert_eq!(html.matches(old).count(), 1, "{}: {old}", case["name"]);
        html = html.replacen(old, new, 1);
    }
    html
}

/// The rows of the departures of the cases that `matches` takes: the case, the
/// query, swb's value, the reason.
fn departures(matches: impl Fn(&str) -> bool) -> Vec<(String, usize, String, String)> {
    let rows = read(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/editing-input-departures.json"),
    );
    rows.as_array()
        .unwrap()
        .iter()
        .filter(|r| matches(r[0].as_str().unwrap()))
        .map(|r| {
            (
                r[0].as_str().unwrap().to_owned(),
                usize::try_from(r[1].as_u64().unwrap()).unwrap(),
                r[2].as_str().unwrap().to_owned(),
                r[3].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// Runs the cases of a probe file that `matches` takes and compares them with
/// the data file. Returns the failures.
fn compare(probe: &str, data: &str, matches: impl Fn(&str) -> bool + Copy) -> Vec<String> {
    let probe = read(&repo_root().join("tools/probes").join(probe));
    let data = read(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data")
            .join(data),
    );
    let cases = probe["cases"].as_array().unwrap();
    assert_eq!(cases.len(), data.as_object().unwrap().len());
    let mac = mac_values();
    let names: BTreeSet<&str> = cases.iter().map(|c| c["name"].as_str().unwrap()).collect();
    let rows = departures(|name| names.contains(name));
    let mut used = BTreeSet::new();
    let mut failures = Vec::new();
    let mut found = Vec::new();
    for case in cases {
        let name = case["name"].as_str().unwrap();
        if !matches(name) {
            continue;
        }
        let site = Site::new(name);
        let mut page = open(site.page("page.html", &document(case)));
        let empty = Vec::new();
        let steps = case["steps"].as_array().unwrap_or(&empty);
        if let Err(error) = run_steps(&mut page, steps) {
            failures.push(format!("{name}: {error}"));
            continue;
        }
        for (index, query) in case["measure"].as_array().unwrap().iter().enumerate() {
            let source = query["js"].as_str().unwrap();
            let mut want = mac
                .get(name)
                .map_or(&data[name][index], |values| &values[index])
                .clone();
            let got = value(&mut page, source);
            if let Some(at) = rows.iter().position(|d| d.0 == name && d.1 == index) {
                used.insert(at);
                want = Value::String(rows[at].2.clone());
            }
            if got != want {
                found.push(serde_json::json!([name, index, got, "REASON"]));
                failures.push(format!(
                    "{name} #{index}\n  expected: {}\n  actual:   {}",
                    show(&want),
                    show(&got)
                ));
            }
        }
    }
    if let Some(path) = std::env::var_os("SWB_EDITING_INPUT_DEPARTURES") {
        std::fs::write(path, serde_json::to_string_pretty(&found).unwrap()).unwrap();
    }
    for (at, row) in rows.iter().enumerate() {
        if !used.contains(&at) {
            failures.push(format!(
                "the departure of {} #{} does not differ",
                row.0, row.1
            ));
        }
    }
    failures
}

/// The values of the cases where Chrome on macOS moves from a selected range in another way
/// (`RANGE_EDGES` in `editing/motion.rs`); none on other systems. The two script cases are
/// Chrome 159's on macOS; `keys-a` follows from them (Home after a selection over two lines).
fn mac_values() -> Value {
    if !cfg!(target_os = "macos") {
        return Value::Null;
    }
    read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/editing-motion-macos.json"))
}

fn show(value: &Value) -> String {
    match value {
        Value::String(s) => format!("{s:?}"),
        other => other.to_string(),
    }
}

fn check(failures: &[String]) {
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// `Selection.modify` in editable and other content, the caret keys, the
/// presses that put the caret.
#[test]
fn motion() {
    on_page_thread(|| {
        check(&compare(
            "editing-motion.json",
            "editing-motion.json",
            |_| true,
        ));
    });
}

/// `copy`, `cut` and `paste`: the events and their data, the targets, the
/// commands, the markup of a paste.
#[test]
fn clipboard() {
    on_page_thread(|| {
        check(&compare(
            "editing-clipboard.json",
            "editing-clipboard.json",
            |_| true,
        ));
    });
}

/// The steps of an input method: the events, the text, the history.
#[test]
fn compositions() {
    on_page_thread(|| {
        check(&compare(
            "editing-compose.json",
            "editing-compose.json",
            |_| true,
        ));
    });
}

/// The step option `repeat` belongs to the step `ime` (swb only, for the
/// hostile cases): another step refuses it, so that it is never ignored.
#[test]
fn repeat_belongs_to_ime() {
    on_page_thread(|| {
        let site = Site::new("repeat");
        let mut page = open(site.page("p.html", "<input id=i>"));
        let bad: Vec<Value> = serde_json::from_str(r#"[{"key": "a", "repeat": 3}]"#).unwrap();
        let error = run_steps(&mut page, &bad).unwrap_err();
        assert!(error.contains("does not take repeat"), "{error}");
        let good: Vec<Value> = serde_json::from_str(r#"[{"ime": "cancel", "repeat": 2}]"#).unwrap();
        run_steps(&mut page, &good).unwrap();
    });
}
