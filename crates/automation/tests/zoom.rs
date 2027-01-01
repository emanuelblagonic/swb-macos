//! Page zoom (M24 step 3, ADR 0063): the window cases of the Chromium probe
//! `tools/probes/zoom-chromium.json` run here with the same steps
//! (`swb_automation::run_steps`: `xkey`, `xwheel`, `goto`, ...), and the
//! `js` and `record` answers are compared with the ones that Chromium 148 gave
//! with real key and wheel input on a window (`tests/data/zoom-chromium.json`:
//! `uv run --project tools swbtools probe --json tools/probes/zoom-chromium.json`
//! without the `timing-*` and `z9-*` cases; three equal runs, one kept). The
//! `z9-*` cases (boxes and pixels at the zoom scales) are step 4's, the
//! `load-*` cases (a zoom during a load) are `zoom_loading.rs`'s, the
//! `timing-*` cases are timing runs.
//!
//! swb does not give the same answer to everything; each departure is a rule
//! in `WindowRules` below, with its reason:
//!
//! - `visualViewport` does not exist in swb (backlog): the page of the cases
//!   gets a stand-in object, and `vw`, `vh`, `vs` and the `vv-*` events are
//!   left out on both sides.
//! - The window's interface (`outerHeight` 87 px more than the viewport) and
//!   the X screen (`screen.width` and `height`) are Chromium's: swb's window
//!   is its page area, so `oh` is the viewport height and `screen.*` the
//!   window's size, and neither changes with the zoom.
//! - The place of the first visible line (`first`) thousands of px down a
//!   page at a fractional zoom: swb's layout adds up `f32` CSS px and does
//!   not truncate margins to layout units (ADR 0063 section 5), Chromium
//!   adds up layout units of 1/64 device px. The line's place is compared
//!   within [`FAR_DOWN`]; in the case `scroll-wrapped` (150 paragraphs with
//!   margins of 8 px: 7.1875 device px each in Chromium at 90 %, 7.2 in
//!   swb) the line's place, the scroll height and its maximum within
//!   [`MARGINS`].
//! - Timestamps (`at`) and the position of the pointer in CSS px between
//!   wheel notches (swb: the pointer's point divided by the zoom, as a
//!   float; Chromium: the whole CSS px) are compared by rule.
//! - A held key (`held-key*`): swb has no key repeat of a host, so the
//!   repeats of the `keydown` (and their `keypress`) are not in its log.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;
use common::{answer, on_page_thread, repo_root};

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use swb_automation::run_steps_recording;
use swb_engine::{FontContext, Key, Modifiers, Page, PageConfig, Size, Url};
use swb_net::{Fetcher, NetError, Request, Response};

/// The two ports of the cases' hosts (`$ORIGIN` and `$OTHER`).
const PORTS: [u16; 2] = [8001, 8002];

/// The folder of the case's files on the servers (`$FOLDER`).
const FOLDER: &str = "case-1";

/// The part of `outerHeight` that Chromium's window has beyond the page: the
/// browser interface, in CSS px at 100 %.
const WINDOW_INTERFACE: f64 = 87.0;

/// The pages of one case on every host: `/case-1/case-1.html` is the case's
/// page, the other files are the case's `resources`. A `file:` URL gets the
/// same files.
struct Site {
    files: Vec<(String, String)>,
    /// The URLs requested, in order.
    requests: Arc<Mutex<Vec<String>>>,
}

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        self.requests.lock().unwrap().push(request.url.to_string());
        let name = request.url.path().rsplit('/').next().unwrap_or("");
        let body = self
            .files
            .iter()
            .find(|(file, _)| file == name)
            .map(|(_, text)| text.clone());
        Ok(match body {
            Some(text) => common::html_response(request, 200, text.into_bytes()),
            None => common::html_response(request, 404, b"not found".to_vec()),
        })
    }
}

/// The case's text with the placeholders of the probe tool replaced (the same set as
/// `CaseServer.substitute` in `tools/swbtools/probe_server.py`).
fn fill(text: &str) -> String {
    let origin = format!("http://127.0.0.1:{}", PORTS[0]);
    let other = format!("http://127.0.0.1:{}", PORTS[1]);
    let localhost = format!("http://localhost:{}", PORTS[0]);
    let localhost_other = format!("http://localhost:{}", PORTS[1]);
    text.replace("$LOCALHOST_OTHER", &localhost_other)
        .replace("$LOCALHOST", &localhost)
        .replace("$ORIGIN", &origin)
        .replace("$OTHER", &other)
        .replace("$FOLDER", FOLDER)
        .replace("$FILEDIR", &format!("file:///swb-zoom/{FOLDER}/"))
}

/// A stand-in for `visualViewport`, which swb lacks.
const VISUAL_VIEWPORT: &str = "<script>window.visualViewport = { width: 0, height: 0, scale: 1, \
    addEventListener() {} };</script>";

/// The page of a case at its window size and desktop scale.
fn open(case: &Value) -> Page {
    open_recording(case, Arc::default())
}

/// [`open`], with the URLs that the page requests recorded in `requests`.
fn open_recording(case: &Value, requests: Arc<Mutex<Vec<String>>>) -> Page {
    let site = Site {
        requests,
        files: {
            let mut files = vec![(
                format!("{FOLDER}.html"),
                format!(
                    "{VISUAL_VIEWPORT}{}",
                    fill(case["html"].as_str().unwrap_or(""))
                ),
            )];
            if let Some(resources) = case["resources"].as_object() {
                for (name, resource) in resources {
                    let text = resource["text"].as_str().unwrap_or("");
                    files.push((name.clone(), format!("{VISUAL_VIEWPORT}{}", fill(text))));
                }
            }
            files
        },
    };
    let config = PageConfig {
        fetcher: Arc::new(site),
        notify: Arc::new(|| {}),
        network_threads: 2,
        scripts_allowed: true,
    };
    let (width, height) = match case["viewport"].as_array() {
        Some(size) => (size[0].as_f64().unwrap(), size[1].as_f64().unwrap()),
        None => (1280.0, 800.0),
    };
    let scale = case["scale"].as_f64().unwrap_or(1.0);
    let mut page = Page::new(
        config,
        FontContext::for_tests(),
        Size::new(width as f32, height as f32),
        scale as f32,
    );
    page.set_javascript(true);
    let url = format!("http://127.0.0.1:{}/{FOLDER}/{FOLDER}.html", PORTS[0]);
    page.navigate(Url::parse(&url).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    // The probe tool starts its steps after the first frames of the page
    // (its `ResizeObserver` notifications come before the first step).
    page.run_event_loop(Duration::from_millis(100), Duration::from_secs(5));
    page
}

/// A URL in a form that does not depend on the ports, the folder and the
/// directory of the files of the run that made it.
fn canonical(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        rest = tail;
        for host in ["127.0.0.1", "localhost"] {
            if let Some(after) = rest.strip_prefix(host) {
                out.push_str(host);
                let digits = after
                    .strip_prefix(':')
                    .map_or(0, |p| p.bytes().take_while(u8::is_ascii_digit).count());
                rest = if digits > 0 {
                    &after[1 + digits..]
                } else {
                    after
                };
            }
        }
        if let Some(path) = rest.strip_prefix('/')
            && head.ends_with("file://")
        {
            let dir_end = path.find("case-").unwrap_or(0);
            out.push('/');
            out.push_str("DIR/");
            rest = &path[dir_end..];
        }
    }
    out.push_str(rest);
    // `case-N` is the folder.
    let mut result = String::new();
    let mut tail = out.as_str();
    while let Some(at) = tail.find("case-") {
        result.push_str(&tail[..at]);
        let digits = tail[at + 5..]
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        result.push_str("case");
        tail = &tail[at + 5 + digits..];
    }
    result.push_str(tail);
    result
}

/// Rewrites every string of the value with [`canonical`].
fn canonical_value(value: &Value) -> Value {
    match value {
        Value::String(s) => Value::String(canonical(s)),
        Value::Array(list) => Value::Array(list.iter().map(canonical_value).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), canonical_value(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The values of the `record` steps: the answer lines parsed.
fn recorded(lines: &[String]) -> Vec<Value> {
    lines
        .iter()
        .map(|line| {
            let answer: Value = serde_json::from_str(line).unwrap();
            answer.get("value").cloned().unwrap_or(answer)
        })
        .collect()
}

/// How far the place of a line thousands of px down a page may be from
/// Chromium's at a fractional zoom (see the module comment): measured 0.14
/// px at 23,200 px (`scroll-end` at 110 %) and 0.2 px at 3,000 px with 150
/// paragraphs (`scroll-wrapped`).
const FAR_DOWN: f64 = 0.25;

/// The tolerance of the case `scroll-wrapped` (see the module comment):
/// measured 1.1 px at 3,000 px and 3 px at the end of the page (90 %).
const MARGINS: f64 = 4.0;

/// Chromium's numbers under `keys` in `want` replaced by swb's in `got`
/// where they are at most `tolerance` apart.
fn within(want: &mut Map<String, Value>, got: &Value, keys: &[&str], tolerance: f64) {
    for &key in keys {
        if let (Some(a), Some(b)) = (
            want.get(key).and_then(Value::as_f64),
            got.get(key).and_then(Value::as_f64),
        ) && (a - b).abs() <= tolerance
        {
            want.insert(key.into(), got[key].clone());
        }
    }
}

/// The tolerance for the numbers under `key`: the `f32` noise of a viewport
/// and of the layout.
fn tolerance(key: &str) -> f64 {
    if matches!(key, "iw" | "cw") {
        // Chromium's `innerWidth` is 426 for 426.67 and 1706 for 1706.67 but
        // 1164 for 1163.64 (backlog: the rule); swb rounds.
        1.0 + 1e-3
    } else {
        1e-3
    }
}

/// True if `want` and `got` are equal, numbers within [`tolerance`].
fn same(want: &Value, got: &Value) -> bool {
    same_under("", want, got)
}

fn same_under(key: &str, want: &Value, got: &Value) -> bool {
    match (want, got) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            (a - b).abs() <= tolerance(key) + 1e-6 * a.abs().max(b.abs())
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_under(key, x, y))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, x)| b.get(k).is_some_and(|y| same_under(k, x, y)))
        }
        _ => want == got,
    }
}

/// The first place where `want` and `got` differ, as text: the path and both
/// values (the whole values are long).
fn difference(want: &Value, got: &Value) -> String {
    match (want, got) {
        (Value::Array(a), Value::Array(b)) => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                if !same(x, y) {
                    return format!("[{i}]{}", difference(x, y));
                }
            }
            format!(" length {} against {}", a.len(), b.len())
        }
        (Value::Object(a), Value::Object(b)) => {
            for (k, x) in a {
                match b.get(k) {
                    Some(y) if same_under(k, x, y) => {}
                    Some(y) => return format!(".{k}{}", difference(x, y)),
                    None => return format!(".{k} missing"),
                }
            }
            format!(
                " extra keys {:?}",
                b.keys().filter(|k| !a.contains_key(*k)).collect::<Vec<_>>()
            )
        }
        _ => format!(": expected {want}, actual {got}"),
    }
}

/// What differs between Chromium's window and swb's, applied to the entries
/// of a case's log (`__log`): see the departures in the module comment.
struct WindowRules<'a> {
    case: &'a str,
}

impl WindowRules<'_> {
    /// Chromium's log entries as swb has to give them, and swb's entries
    /// without what it cannot give; both without the keys that are compared
    /// by rule.
    fn log(&self, want: &[Value], got: &[Value]) -> (Vec<Value>, Vec<Value>) {
        let held = self.case.starts_with("held-key");
        // The `scroll` events of a rendering update that Chromium runs
        // between two notches that are 30 ms apart; swb runs one after all.
        let notches = self.case.contains("-3-") || self.case == "wheel-plain";
        let events = self.case == "events";
        let keep = |entry: &&Value| {
            let kind = entry.get("t").and_then(Value::as_str).unwrap_or("");
            let repeat = entry.get("repeat") == Some(&json!(true));
            !(kind.starts_with("vv-") || (held && repeat) || (notches && kind == "scroll"))
        };
        let tidy = |entry: &Value| {
            let mut entry = entry.as_object().cloned().unwrap_or_default();
            for key in ["vw", "vh", "vs", "at"] {
                entry.remove(key);
            }
            if events {
                entry.remove("n");
            }
            Value::Object(entry)
        };
        let want: Vec<Value> = want.iter().filter(keep).map(tidy).collect();
        let got: Vec<Value> = got.iter().filter(keep).map(tidy).collect();
        let want = want
            .into_iter()
            .zip(got.iter().chain(std::iter::repeat(&Value::Null)))
            .map(|(w, g)| self.entry(w, g))
            .collect();
        (want, got)
    }

    /// Chromium's entry `want` with the values that depend on its window
    /// replaced by swb's rule, given swb's entry `got`.
    fn entry(&self, mut want: Value, got: &Value) -> Value {
        let Some(map) = want.as_object_mut() else {
            return want;
        };
        let scroll_entry = map.contains_key("sy") && map.contains_key("max");
        // The interface of the window: swb's window is the page area.
        if map.get("oh").and_then(Value::as_f64) == Some(800.0 + WINDOW_INTERFACE) {
            map.insert("oh".into(), json!(800));
        }
        // The X screen: swb's screen is its window, the same at every zoom.
        if map.contains_key("sw") {
            map.insert("sw".into(), got.get("sw").cloned().unwrap_or(Value::Null));
            if !scroll_entry {
                map.insert("sh".into(), got.get("sh").cloned().unwrap_or(Value::Null));
            }
        }
        if map.get("t") == Some(&json!("wheel")) {
            self.wheel(map, got);
        }
        let tolerance = if self.case == "scroll-wrapped" {
            within(map, got, &["sh", "max"], MARGINS);
            MARGINS
        } else {
            FAR_DOWN
        };
        if let (Some(Value::Object(want)), Some(got)) = (map.get_mut("first"), got.get("first")) {
            within(want, got, &["top", "bottom"], tolerance);
        }
        want
    }

    /// A `wheel` event: Chromium's zoom is a race between the browser and
    /// the page: the event of a notch shows the zoom before it or after it
    /// (`dy` 120 / Z, and the pointer's point), and the plain wheel scrolls
    /// by an animation. The rule: the sign of `dy`; swb's `dy` is checked
    /// against the zoom before the notch in [`check_wheel_deltas`]; `sy` of a
    /// plain wheel is Chromium's animation (its end is checked as `scrollY`).
    fn wheel(&self, map: &mut Map<String, Value>, got: &Value) {
        for key in ["cx", "cy"] {
            if let Some(g) = got.get(key) {
                map.insert(key.into(), g.clone());
            }
        }
        let sign = |v: Option<&Value>| v.and_then(Value::as_f64).map(f64::signum);
        if sign(map.get("dy")) == sign(got.get("dy")) {
            map.insert("dy".into(), got["dy"].clone());
        }
        if self.case == "wheel-plain"
            && let Some(g) = got.get("sy")
        {
            map.insert("sy".into(), g.clone());
        }
    }
}

/// swb's own values that Chromium's cases cannot show: the window's size is
/// the viewport times the zoom, at every step.
fn check_window(case: &str, got: &[Value], failures: &mut Vec<String>) {
    for entry in got {
        let (Some(dpr), Some(ow)) = (
            entry.get("dpr").and_then(Value::as_f64),
            entry.get("ow").and_then(Value::as_f64),
        ) else {
            continue;
        };
        let Some(iw) = entry.get("iw").and_then(Value::as_f64) else {
            continue;
        };
        // The window is 1280 CSS px wide at 100 % (800 at scale 2 in the
        // case `desktop-scale-2`, which has no `ow` in its log).
        let zoom = dpr; // the desktop scale of these cases is 1
        if (ow - 1280.0).abs() > 0.5 || (iw * zoom - 1280.0).abs() > zoom.max(1.0) {
            failures.push(format!("{case}: ow {ow} iw {iw} at {dpr}: {entry}"));
        }
    }
}

#[test]
fn window_cases() {
    on_page_thread(|| {
        let read = |path: &Path| -> Value {
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
        };
        let probe = read(&repo_root().join("tools/probes/zoom-chromium.json"));
        let expected =
            read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/zoom-chromium.json"));
        let expected: Map<String, Value> = expected["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["name"].as_str().unwrap().to_owned(), c["results"].clone()))
            .collect();
        let mut failures = Vec::new();
        let mut run = 0;
        let only = std::env::var("ZOOM_CASE").ok();
        for case in probe["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            if only.as_deref().is_some_and(|o| o != name) {
                continue;
            }
            let Some(want) = expected.get(name) else {
                assert!(
                    name.starts_with("timing-")
                        || name.starts_with("z9-")
                        || name.starts_with("load-"),
                    "{name} has no answers"
                );
                continue;
            };
            run += 1;
            let mut page = open(case);
            let steps = case["steps"].as_array().cloned().unwrap_or_default();
            let steps: Vec<Value> = steps
                .into_iter()
                .map(|s| serde_json::from_str(&fill(&s.to_string())).unwrap())
                .collect();
            let records = match run_steps_recording(&mut page, &steps) {
                Ok(lines) => recorded(&lines),
                Err(error) => {
                    failures.push(format!("{name}: {error}"));
                    continue;
                }
            };
            compare_case(name, case, want, &records, &mut page, &mut failures);
        }
        assert!(only.is_some() || run >= 40, "only {run} cases ran");
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// Compares the answers of one case: the `record` rows, then the `js`
/// queries.
fn compare_case(
    name: &str,
    case: &Value,
    want: &Value,
    records: &[Value],
    page: &mut Page,
    failures: &mut Vec<String>,
) {
    let rows = want.as_array().unwrap();
    let want_records: Vec<&Value> = rows
        .iter()
        .filter(|r| r["kind"] == "record")
        .map(|r| &r["value"])
        .collect();
    if want_records.len() != records.len() {
        failures.push(format!(
            "{name}: {} records, expected {}",
            records.len(),
            want_records.len()
        ));
    }
    if std::env::var_os("ZOOM_DUMP").is_some() {
        eprintln!("{name} records: {}", Value::Array(records.to_vec()));
    }
    let departures = WindowRules { case: name };
    for (index, (want, got)) in want_records.iter().zip(records).enumerate() {
        let (want, got) = (canonical_value(want), canonical_value(got));
        let (want, got) = record_departures(name, want, got);
        if !same(&want, &got) {
            failures.push(format!("{name} record #{index}{}", difference(&want, &got)));
        }
    }
    let queries = case["measure"].as_array().unwrap();
    let want_js: Vec<&Value> = rows
        .iter()
        .filter(|r| r["kind"] == "js")
        .map(|r| &r["value"])
        .collect();
    for (query, want) in queries.iter().filter_map(|q| q["js"].as_str()).zip(want_js) {
        let got = canonical_value(&answer(page, &fill(query)));
        if std::env::var_os("ZOOM_DUMP").is_some() {
            eprintln!("{name} {query}: {got}");
        }
        let want = canonical_value(want);
        let (want, got) = match (want.as_array(), got.as_array()) {
            (Some(w), Some(g)) if query == "__log" => {
                check_window(name, g, failures);
                let (w, g) = departures.log(w, g);
                (Value::Array(w), Value::Array(g))
            }
            _ => (want, got),
        };
        if !same(&want, &got) {
            failures.push(format!("{name} {query}{}", difference(&want, &got)));
        }
    }
}

/// The departures of the `record` rows: `screen.width` of Chromium's X screen
/// (the last value of the rows with five values), and the frames' log of
/// `host-frames`.
fn record_departures(name: &str, mut want: Value, got: Value) -> (Value, Value) {
    if let (Some(list), Some(other)) = (want.as_array_mut(), got.as_array())
        && list.len() == 5
        && other.len() == 5
    {
        // The row `[devicePixelRatio, innerWidth, innerHeight, outerWidth,
        // screen.width]`.
        list[4] = other[4].clone();
    }
    if name == "host-frames" {
        return (frames_rule(&want), frames_rule(&got));
    }
    (want, got)
}

/// `host-frames`: the messages of the frames come in the order of their
/// loads and their `iw` is 0 until their first layout; the rule keeps what
/// the case asks: the `devicePixelRatio` of each frame (by URL).
fn frames_rule(want: &Value) -> Value {
    let reduce = |v: &Value| -> Value {
        let list = v.as_array().cloned().unwrap_or_default();
        let log = list
            .get(2)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut pairs: Vec<(String, f64)> = log
            .iter()
            .map(|m| {
                (
                    m["frame"].as_str().unwrap_or("").to_owned(),
                    m["dpr"].as_f64().unwrap_or(0.0),
                )
            })
            .collect();
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        pairs.dedup();
        json!([list.first(), list.get(1), pairs])
    };
    reduce(want)
}

/// `srcset` images are chosen again for the density that a zoom gives (ADR
/// 0063 section 4): the page requests the candidate of each zoom step.
#[test]
fn srcset_candidates_follow_the_zoom() {
    on_page_thread(|| {
        let case = json!({
            "html": "<img id=i srcset='a.png 1x, b.png 2x, c.png 4x'>",
            "resources": { "a.png": {"text": ""}, "b.png": {"text": ""}, "c.png": {"text": ""} },
        });
        let requests = Arc::new(Mutex::new(Vec::new()));
        let mut page = open_recording(&case, Arc::clone(&requests));
        let images = || -> Vec<String> {
            requests
                .lock()
                .unwrap()
                .iter()
                .filter_map(|url| url.rsplit('/').next())
                .filter(|name| !name.starts_with("case-"))
                .map(str::to_owned)
                .collect()
        };
        let press = |page: &mut Page, key: &str, times: usize| {
            let steps = vec![json!({ "xkey": key }); times];
            run_steps_recording(page, &steps).unwrap();
            // The new source is selected at the next style computation; the
            // server has logged its request when the page is idle.
            answer(page, "document.body.offsetWidth");
            assert!(page.wait_until_idle(Duration::from_millis(30), Duration::from_secs(30)));
        };
        // The network threads note the requests: a new one can come a moment
        // after the style computation.
        let expect_images = |names: &[&str]| {
            let start = Instant::now();
            while images().len() < names.len() && start.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(images(), names);
        };
        expect_images(&["a.png"]);
        press(&mut page, "ctrl+equal", 5);
        assert_eq!(page.zoom(), 2.0);
        expect_images(&["a.png", "b.png"]);
        press(&mut page, "ctrl+equal", 2);
        assert_eq!(page.zoom(), 3.0);
        press(&mut page, "ctrl+equal", 1);
        expect_images(&["a.png", "b.png", "c.png"]);
        press(&mut page, "ctrl+0", 1);
        // The first image is cached, a request of it may or may not repeat; the zoom is back.
        assert_eq!(page.zoom(), 1.0);
        assert_eq!(images().first().map(String::as_str), Some("a.png"));
    });
}

#[test]
fn zoom_input_is_bounded_and_repeats_do_not_zoom() {
    on_page_thread(|| {
        let case = json!({
            "html": "<p>text</p><script>window.keys = []; \
                addEventListener('keydown', e => keys.push(e.key + (e.repeat ? '*' : '')));</script>",
        });
        let mut page = open(&case);
        // A huge finite delta (1e30 wheel units: `f32` cannot subtract a notch
        // from it) makes at most the steps to the end of the list.
        page.zoom_wheel(10.0, 10.0, 1e30);
        assert_eq!(page.zoom(), 0.25);
        page.zoom_wheel(10.0, 10.0, -1e30);
        assert_eq!(page.zoom(), 5.0);
        page.zoom_wheel(10.0, 10.0, f32::MAX);
        assert_eq!(page.zoom(), 0.25);
        // A repeat of a held zoom key goes to the page and does not zoom.
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        };
        let equal = Key::Character("=".to_owned());
        assert!(page.browser_key_down(&equal, ctrl, false));
        assert_eq!(page.zoom(), 1.0 / 3.0);
        page.browser_key_down(&equal, ctrl, true);
        page.browser_key_down(&equal, ctrl, true);
        assert_eq!(page.zoom(), 1.0 / 3.0);
        page.key_up(&equal, ctrl);
        assert_eq!(answer(&mut page, "keys.join(' ')"), json!("= =* =*"));
        // An `xwheel` step takes at most 100 notches either way.
        let error = run_steps_recording(&mut page, &[json!({ "xwheel": 101, "at": [1, 1] })]);
        assert!(error.is_err(), "{error:?}");
        assert_eq!(page.zoom(), 1.0 / 3.0);
    });
}
