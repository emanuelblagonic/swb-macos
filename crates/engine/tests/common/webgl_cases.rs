//! Probe cases of WebGL in the engine with a real GPU process, against
//! Chrome's answers (`webgl_chrome_mac.rs`, `webgl_complete.rs`): the
//! page of a case on `http://main.test/`, the rows of the case, the
//! comparison of two JSON values by path, and the departures. A departure
//! is a path of the value with swb's value there; it covers the values
//! inside its path, and one that equals Chrome's answer fails the test.

// Test helpers unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::swb_gpu_ipc::{GpuHost, TEST_DEADLINE};
use swb_engine::{ClockMode, Page, WebGlHost};

use super::media_site::{FOLDER, MediaSite, VIEW, open_page};

/// Departures: the path of a value and swb's value there.
pub(crate) type Departures = Vec<(String, String)>;

/// A page host of its own GPU process.
pub(crate) fn host() -> WebGlHost {
    WebGlHost::new(GpuHost::for_tests(None, TEST_DEADLINE))
}

/// The differences of two JSON values, by path: (path, swb's value,
/// Chrome's value). Numbers that differ by at most `tolerance` are equal.
pub(crate) fn differences(
    path: &str,
    swb: &Value,
    chrome: &Value,
    tolerance: i64,
    out: &mut Vec<(String, String, String)>,
) {
    match (swb, chrome) {
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (index, (x, y)) in a.iter().zip(b).enumerate() {
                differences(&format!("{path}[{index}]"), x, y, tolerance, out);
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            let keys: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for key in keys {
                let (x, y) = (
                    a.get(key).unwrap_or(&Value::Null),
                    b.get(key).unwrap_or(&Value::Null),
                );
                differences(&format!("{path}.{key}"), x, y, tolerance, out);
            }
        }
        (Value::Number(a), Value::Number(b))
            if a.as_i64()
                .zip(b.as_i64())
                .is_some_and(|(x, y)| (x - y).abs() <= tolerance) => {}
        _ if swb == chrome => {}
        _ => out.push((path.to_owned(), swb.to_string(), chrome.to_string())),
    }
}

/// The compact JSON text of the value at `path` (`.key` and `[index]`
/// steps) of `value`.
pub(crate) fn path_value(value: &Value, path: &str) -> String {
    let mut at = value;
    let steps = path.replace('[', ".").replace(']', "");
    for key in steps.split('.').filter(|k| !k.is_empty()) {
        at = match (at, key.parse::<usize>()) {
            (Value::Array(items), Ok(i)) => &items[i],
            _ => &at[key],
        };
    }
    at.to_string()
}

/// The differences of swb's value of `case` from Chrome's that none of
/// `departures` (path, swb's value) lists, and the departures that no
/// longer hold.
pub(crate) fn compare(
    case: &str,
    swb: &Value,
    chrome: &Value,
    tolerance: i64,
    departures: &[(String, String)],
) -> Vec<String> {
    let mut found = Vec::new();
    differences("", swb, chrome, tolerance, &mut found);
    let covers = |departure: &str, path: &str| {
        path == departure
            || path
                .strip_prefix(departure)
                .is_some_and(|rest| rest.starts_with(['[', '.']))
    };
    let mut failures: Vec<String> = found
        .iter()
        .filter(|(path, _, _)| !departures.iter().any(|d| covers(&d.0, path)))
        .map(|(path, swb, chrome)| format!("{case}{path}: swb {swb}, Chrome {chrome}"))
        .collect();
    for (path, value) in departures {
        if !found.iter().any(|(at, _, _)| covers(path, at)) {
            failures.push(format!(
                "{case}{path}: equals Chrome now; remove the departure"
            ));
        } else if path_value(swb, path) != *value {
            failures.push(format!(
                "{case}{path}: swb gives {}, the departure says {value}",
                path_value(swb, path),
            ));
        }
    }
    failures
}

/// The page of `case` on `http://main.test/` with the files
/// `files` (name, path from the repository root) next to it, loaded in
/// virtual time.
pub(crate) fn open(case: &Value, files: &[(&str, &str)], host: &WebGlHost) -> Page {
    open_site(site_of(case, files), host).0
}

/// The server of the page of `case` with `files`.
pub(crate) fn site_of(case: &Value, files: &[(&str, &str)]) -> MediaSite {
    let mut site = MediaSite::new(FOLDER, case["html"].as_str().unwrap());
    site.data_urls = true;
    for (name, path) in files {
        site.add_file(name, path);
    }
    site
}

/// The page of `site`, loaded in virtual time, with WebGL on `host`.
pub(crate) fn open_site(site: MediaSite, host: &WebGlHost) -> (Page, Arc<MediaSite>) {
    let host = host.clone();
    open_page(site, VIEW, ClockMode::Virtual, move |page| {
        page.set_javascript(true);
        page.set_webgl_host(Some(host));
    })
}

/// Runs the `js` rows of `case` (each can be a promise) and compares them
/// with Chrome's answers `chrome`; `departures` gives those of a row from
/// its index and Chrome's value of it.
pub(crate) fn run_case(
    case: &Value,
    chrome: &Value,
    files: &[(&str, &str)],
    tolerance: i64,
    departures: &dyn Fn(usize, &Value) -> Departures,
) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let host = host();
    let mut page = open(case, files, &host);
    let mut failures = Vec::new();
    for (row, (measure, result)) in case["measure"]
        .as_array()
        .unwrap()
        .iter()
        .zip(chrome["results"].as_array().unwrap())
        .enumerate()
    {
        let Some(js) = measure["js"].as_str() else {
            continue;
        };
        let swb = super::media_probe::evaluate(&mut page, js);
        let chrome = &result["value"];
        let found = compare(name, &swb, chrome, tolerance, &departures(row, chrome));
        if !found.is_empty() {
            failures.extend(found);
            failures.push(format!("{name} #{row}: swb {swb}"));
        }
    }
    // The page's GPU work ends before the host goes.
    page.run_event_loop(Duration::from_millis(1), Duration::from_secs(10));
    failures
}
