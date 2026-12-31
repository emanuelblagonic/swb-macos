//! The shared code of the game tests (`rts_game.rs`, `race_game.rs`): the cases of a probe file run
//! against the answers of Chromium. A case page is served from memory, runs in virtual time, and
//! each row of Chromium's answer is measured: the game's `state` exactly, the pixels against a
//! rule (a [`PixelRule`]) that says how far they may differ and is checked for staleness.
//!
//! What stays in the test files: the rules and their reasons, how a page is opened (the HTML and
//! the clock), the measure of the `js`, `pixels` and `boxes` rows, and the environment variables.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use swb_engine::{AgentLimits, Page, PageClock, Size, Url};
use swb_net::{Fetcher, Headers, NetError, Request, Response};

use super::{console_errors, html_response, repo_root};

/// The address of a case's page (the query of the case follows it).
pub(crate) const CASE_PAGE: &str = "file:///case.html";

/// The largest difference of a number in the `state` of a row (the games round to 3 decimals).
pub(crate) const NUMBER_TOLERANCE: f64 = 1e-9;

/// How long the load of a case, one answer and the tasks after one step may take in real time.
const CASE_TIME: Duration = Duration::from_secs(300);

/// The limits of real time for the scripts of a case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScriptLimits {
    /// [`CASE_TIME`] for a task: the test compares values, and no limit ends a script that makes
    /// progress, also on a busy machine (a boot of a game is one task of 3 to 4 s of one core, more
    /// than the 60 s of [`AgentLimits::for_tests`] with 8 copies of the test on that core).
    Long,
    /// The browser's own limits: the test also checks that the game stays within them.
    Browser,
}

/// How a row of a case differs from Chromium's answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Measure {
    /// The game's state differs (or the row did not answer).
    pub(crate) state: bool,
    /// The hash of a canvas differs.
    pub(crate) hash: bool,
    /// The largest difference of a channel at the grid points of the canvases.
    pub(crate) grid: i32,
    /// The largest difference of a channel of the block means of the canvases.
    pub(crate) blocks: i32,
    /// The largest difference of a channel at the points of a `pixels` row (the screenshot), where
    /// the test keeps it apart from the grid.
    pub(crate) page: i32,
}

/// A rule for the rows of a case that differ from Chromium: the pixels, never the game's state.
pub(crate) struct PixelRule {
    /// The case (the rule covers all its rows).
    pub(crate) case: &'static str,
    /// The hash of a canvas may differ.
    pub(crate) hash: bool,
    /// The largest difference of a channel at the grid points of the canvases.
    pub(crate) grid: i32,
    /// The largest difference of a channel of the block means of the canvases.
    pub(crate) blocks: i32,
    /// The largest difference of a channel at the points of the `pixels` rows.
    pub(crate) page: i32,
}

/// One row of a case: its measure and what differs (for the report).
pub(crate) struct Row {
    pub(crate) index: usize,
    pub(crate) label: String,
    pub(crate) measure: Measure,
    pub(crate) notes: Vec<String>,
}

/// Serves the case page (any query) and the case's files, with the type that their extension says.
/// `data:` URLs of base64 payloads (the icons of a game's style sheet) are answered too.
pub(crate) struct CaseSite {
    pub(crate) html: String,
    pub(crate) files: HashMap<String, Vec<u8>>,
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("js") => "text/javascript",
        Some("woff2") => "font/woff2",
        _ => "text/html",
    }
}

impl Fetcher for CaseSite {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let url = request.url.as_str();
        if let Some((mime, payload)) = url
            .strip_prefix("data:")
            .and_then(|rest| rest.split_once(";base64,"))
        {
            let body = data_encoding::BASE64
                .decode(payload.as_bytes())
                .unwrap_or_default();
            let headers: Headers = [("content-type", mime)].into_iter().collect();
            return Ok(Response {
                url: request.url.clone(),
                status: 200,
                headers,
                body,
                redirected: false,
            });
        }
        let without_query = url.split('?').next().unwrap_or(url);
        if without_query == CASE_PAGE {
            return Ok(html_response(request, 200, self.html.as_bytes().to_vec()));
        }
        let name = without_query.strip_prefix("file:///").unwrap_or(url);
        Ok(match self.files.get(name) {
            Some(body) => {
                let headers: Headers = [("content-type", content_type(name))].into_iter().collect();
                Response {
                    url: request.url.clone(),
                    status: 200,
                    headers,
                    body: body.clone(),
                    redirected: false,
                }
            }
            None => html_response(request, 404, b"not found".to_vec()),
        })
    }
}

/// The files of a case (`files`: name to a path from the repository root), read.
pub(crate) fn case_files(case: &Value) -> HashMap<String, Vec<u8>> {
    case["files"]
        .as_object()
        .map(|files| {
            files
                .iter()
                .map(|(file, path)| {
                    let path = repo_root().join(path.as_str().unwrap());
                    (file.clone(), std::fs::read(path).unwrap())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The page of `site` at `url`, loaded in virtual time with `clock`, in the viewport of
/// Chromium's answer, with `limits` for its scripts.
pub(crate) fn open_site(
    site: CaseSite,
    results: &Value,
    clock: PageClock,
    url: &str,
    limits: ScriptLimits,
) -> Page {
    let viewport = results["viewport"].as_array().unwrap();
    let size = Size::new(
        viewport[0].as_f64().unwrap() as f32,
        viewport[1].as_f64().unwrap() as f32,
    );
    let config = swb_engine::PageConfig {
        fetcher: Arc::new(site),
        notify: Arc::new(|| {}),
        network_threads: 2,
        scripts_allowed: true,
    };
    let mut page = Page::new(config, swb_engine::FontContext::for_tests(), size, 1.0);
    page.isolate_media(Duration::ZERO);
    page.set_javascript(true);
    page.set_clock(clock);
    if limits == ScriptLimits::Long {
        page.set_agent_limits(AgentLimits {
            long_tasks: 4 * CASE_TIME,
            page_long_tasks: 8 * CASE_TIME,
            task_time: Some(CASE_TIME),
            top_task_time: Some(CASE_TIME),
            ..AgentLimits::for_tests()
        });
    }
    page.navigate(Url::parse(url).unwrap());
    assert!(page.wait_until_loaded(CASE_TIME));
    page
}

/// The JSON value of a `js` row of a case, or its error as a string ([`super::answer`], which
/// waits for a promise for 30 s only).
pub(crate) fn game_answer(page: &mut Page, expression: &str) -> Value {
    super::answer_within(page, expression, CASE_TIME)
}

/// The differences of the game's `state` objects, by path.
pub(crate) fn state_differences(path: &str, got: &Value, want: &Value, out: &mut Vec<String>) {
    match (got, want) {
        (Value::Number(a), Value::Number(b)) => {
            if (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() > NUMBER_TOLERANCE {
                out.push(format!("{path}: swb {a}, Chromium {b}"));
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                state_differences(&format!("{path}[{i}]"), x, y, out);
            }
        }
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() => {
            for (key, y) in b {
                let x = a.get(key).unwrap_or(&Value::Null);
                state_differences(&format!("{path}.{key}"), x, y, out);
            }
        }
        _ if got == want => {}
        _ => out.push(format!("{path}: swb {got}, Chromium {want}")),
    }
}

/// The largest difference of a channel between two lists of colours (`rrggbb` per point), or
/// `None` if they are not both of one length.
pub(crate) fn color_difference(got: &Value, want: &Value) -> Option<i32> {
    let (got, want) = (got.as_str()?.as_bytes(), want.as_str()?.as_bytes());
    if got.len() != want.len() {
        return None;
    }
    let byte = |text: &[u8], i: usize| -> Option<i32> {
        let pair = std::str::from_utf8(text.get(i..i + 2)?).ok()?;
        Some(i32::from(u8::from_str_radix(pair, 16).ok()?))
    };
    let mut largest = 0;
    for i in (0..got.len()).step_by(2) {
        largest = largest.max((byte(got, i)? - byte(want, i)?).abs());
    }
    Some(largest)
}

/// Adds the row "console errors" to the rows of a case if its page logged errors. A console error
/// is a difference: Chromium's run of the cases has none, and a limit of the scripts shows here.
pub(crate) fn add_console_errors(page: &Page, rows: &mut Vec<Row>) {
    let errors = console_errors(page);
    if !errors.is_empty() {
        rows.push(Row {
            index: rows.len(),
            label: "console errors".to_owned(),
            measure: Measure {
                state: true,
                ..Measure::default()
            },
            notes: errors,
        });
    }
}

/// The outcome of a case: its index in the list, its name and its rows.
pub(crate) type Outcome = (usize, String, Result<Vec<Row>, String>);

/// Runs the cases on `workers` threads (each with a stack of 16 MB) with `run`, in the order of
/// the list.
pub(crate) fn run_cases<F>(cases: &[(&Value, &Value)], workers: usize, run: F) -> Vec<Outcome>
where
    F: Fn(&Value, &Value) -> Result<Vec<Row>, String> + Sync,
{
    let next = std::sync::atomic::AtomicUsize::new(0);
    let outcomes = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            std::thread::Builder::new()
                .stack_size(16 << 20)
                .spawn_scoped(scope, || {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let Some(&(case, results)) = cases.get(i) else {
                            break;
                        };
                        let started = Instant::now();
                        let name = case["name"].as_str().unwrap().to_owned();
                        let rows = run(case, results);
                        eprintln!("{name}: {:.1} s", started.elapsed().as_secs_f64());
                        outcomes.lock().unwrap().push((i, name, rows));
                    }
                })
                .unwrap();
        }
    });
    let mut outcomes = outcomes.into_inner().unwrap();
    outcomes.sort_by_key(|(i, _, _)| *i);
    outcomes
}

/// What a rule has seen in its rows: the maxima and whether the hash differed.
#[derive(Clone, Copy, Default)]
struct Seen {
    hash: bool,
    grid: i32,
    blocks: i32,
    page: i32,
    rows: usize,
}

/// The failure of a row against its rule (or against no rule: it must be exact).
fn row_failure(rule: Option<&PixelRule>, m: &Measure) -> Option<String> {
    let (hash, grid, blocks, page) =
        rule.map_or((false, 0, 0, 0), |d| (d.hash, d.grid, d.blocks, d.page));
    let mut over = Vec::new();
    if m.page > page {
        over.push(format!("the page pixels ({} > {page})", m.page));
    }
    if m.state {
        over.push("the state".to_owned());
    }
    if m.hash && !hash {
        over.push("the hash".to_owned());
    }
    if m.grid > grid || m.grid < 0 {
        over.push(format!("the grid ({} > {grid})", m.grid));
    }
    if m.blocks > blocks || m.blocks < 0 {
        over.push(format!("the blocks ({} > {blocks})", m.blocks));
    }
    (!over.is_empty()).then(|| over.join(", "))
}

/// The result of [`check_outcomes`].
pub(crate) struct Verdict {
    /// How many cases are equal to Chromium in every row.
    pub(crate) equal: usize,
    /// The rows that differ more than their rule allows (or have none).
    pub(crate) failures: Vec<String>,
    /// The rules that are not as the rows show (out of date: tighten or remove).
    pub(crate) stale: Vec<String>,
}

/// Checks the rows of the outcomes against the rules. `report` prints the measure of every row
/// (and the caller does not fail). A rule of a case that did not run is not checked.
pub(crate) fn check_outcomes(outcomes: &[Outcome], rules: &[PixelRule], report: bool) -> Verdict {
    let mut failures = Vec::new();
    let mut seen = vec![Seen::default(); rules.len()];
    let mut equal = 0;
    for (_, name, rows) in outcomes {
        let rows = match rows {
            Ok(rows) => rows,
            Err(error) => {
                failures.push(format!("{name}: {error}"));
                continue;
            }
        };
        let rule_index = rules.iter().position(|d| d.case == name);
        let mut all_exact = true;
        for row in rows {
            if report {
                eprintln!(
                    "{name} #{} {:?}: {:?} {}",
                    row.index,
                    row.label.chars().take(40).collect::<String>(),
                    row.measure,
                    row.notes.join(" | ")
                );
            }
            all_exact &= row.measure == Measure::default();
            if let Some(d) = rule_index {
                let s = &mut seen[d];
                s.hash |= row.measure.hash;
                s.grid = s.grid.max(row.measure.grid);
                s.blocks = s.blocks.max(row.measure.blocks);
                s.page = s.page.max(row.measure.page);
                s.rows += 1;
            }
            if let Some(over) = row_failure(rule_index.map(|d| &rules[d]), &row.measure) {
                failures.push(format!(
                    "{name} #{} {:?}: differs in {over}: {}",
                    row.index,
                    row.label.chars().take(60).collect::<String>(),
                    row.notes.join(" | ")
                ));
            }
        }
        if all_exact {
            equal += 1;
        }
    }
    let mut stale = Vec::new();
    for (d, s) in rules.iter().zip(&seen) {
        let ran = outcomes.iter().any(|(_, name, _)| name == d.case);
        let as_listed =
            s.hash == d.hash && s.grid == d.grid && s.blocks == d.blocks && s.page == d.page;
        if ran && (s.rows == 0 || !as_listed) {
            stale.push(format!(
                "{}: listed hash {} grid {} blocks {} page {}; seen hash {} grid {} blocks {} page {} in {} rows",
                d.case, d.hash, d.grid, d.blocks, d.page, s.hash, s.grid, s.blocks, s.page, s.rows
            ));
        }
    }
    Verdict {
        equal,
        failures,
        stale,
    }
}

/// Fails the test if a row differs or a rule is stale.
pub(crate) fn assert_verdict(verdict: &Verdict) {
    assert!(
        verdict.failures.is_empty() && verdict.stale.is_empty(),
        "rows that differ ({}):\n{}\ndepartures that are not as listed now:\n{}",
        verdict.failures.len(),
        verdict.failures.join("\n"),
        verdict.stale.join("\n")
    );
}
