//! Chromium's answers to the shader cases of `tools/probes/webgl-design.json`
//! (`tests/data/chromium-webgl-design.json`; ADR 0061 sections 6 and 8).
//!
//! For every compile whose verdict the front end decides, swb's compile
//! status and the place of its first `ERROR:` line equal Chromium's, and
//! its log equals Chromium's log up to the first error. The
//! compiles of the link and reflection cases count too. The cases whose
//! first error comes from a semantic rule wait for step 4c; the departures
//! of ADR 0061 have their own expected logs.

use serde_json::Value;
use swb_glsl::{Limits, Stage, compile};

/// Compiles whose first error in Chromium is a semantic rule (step 4c).
const STEP_4C: &[&str] = &[
    "compile/two-errors",
    "compile/type-mismatch-first",
    "compile/no-precision",
    "compile/const-index-out-of-range",
    "compile/line-directive",
    "compile/ternary-array",
    "compile/texel-offset-8",
    "version-position/spaces-before+error",
    "version-position/block-comment-same-line+error",
    "version-position/comment-after-version+error",
    "link/failed-compile/fragment",
    "link/output-location-conflict/fragment",
];

/// The departures of ADR 0061 from Chromium, with swb's log.
const DEPARTURES: &[(&str, &str)] = &[
    // Section 1: GLSL ES 1.00 is not in M23.
    ("compile/essl1-in-webgl2", ESSL1),
    ("version-position/no-version-comment-only", ESSL1),
    ("version-position/no-version-comment-only+error", ESSL1),
    ("link/version-mix/fragment", ESSL1),
    // Section 1: uniform blocks are not in M23.
    (
        "front-end/uniform-block",
        "ERROR: 0:4: 'B' : uniform blocks are not supported by swb\n\0",
    ),
    // Section 2: one nesting limit of 256 for parentheses and blocks.
    ("front-end/nest-parens-300", NESTING),
    ("front-end/nest-blocks-300", NESTING_BLOCKS),
];

const ESSL1: &str = "ERROR: 0:1: '' : swb supports only GLSL ES 3.00 shaders (#version 300 es)\n\0";
const NESTING: &str = "ERROR: 0:4: '(' : expressions, statements and blocks nest deeper than the limit of 256 levels\n\0";
const NESTING_BLOCKS: &str = "ERROR: 0:4: '{' : expressions, statements and blocks nest deeper than the limit of 256 levels\n\0";

/// One compile with Chromium's answer.
struct Case {
    id: String,
    stage: Stage,
    source: String,
    status: bool,
    log: String,
}

fn data() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/chromium-webgl-design.json"
    );
    let text = std::fs::read_to_string(path).expect("the data file exists");
    serde_json::from_str(&text).expect("the data file is JSON")
}

/// Chromium's answer of an entry: the one of both renderers, else
/// `SwiftShader`'s (swb's limits follow the lower values, ADR 0060 section 6).
fn answer(entry: &Value) -> &Value {
    entry.get("chromium").unwrap_or(&entry["swiftshader"])
}

fn stage(name: &str) -> Stage {
    if name == "vertex" {
        Stage::Vertex
    } else {
        Stage::Fragment
    }
}

fn cases() -> Vec<Case> {
    let data = data();
    let mut out = Vec::new();
    for c in data["compile"].as_array().expect("compile list") {
        let a = answer(c);
        out.push(Case {
            id: format!(
                "{}/{}",
                c["case"].as_str().unwrap_or(""),
                c["name"].as_str().unwrap_or("")
            ),
            stage: stage(c["stage"].as_str().unwrap_or("")),
            source: c["source"].as_str().expect("source").to_owned(),
            status: a["status"].as_bool().expect("status"),
            log: a["log"].as_str().expect("log").to_owned(),
        });
    }
    for c in data["link"].as_array().expect("link list") {
        let a = answer(c);
        let name = c["name"].as_str().unwrap_or("");
        for (stage_name, source, status, log) in [
            ("vertex", "vertex", "vs", "vlog"),
            ("fragment", "fragment", "fs", "flog"),
        ] {
            out.push(Case {
                id: format!("link/{name}/{stage_name}"),
                stage: stage(stage_name),
                source: c[source].as_str().expect("source").to_owned(),
                status: a[status].as_bool().expect("status"),
                log: a[log].as_str().expect("log").to_owned(),
            });
        }
    }
    let r = &data["reflection"];
    for (stage_name, status) in [("vertex", "vs"), ("fragment", "fs")] {
        out.push(Case {
            id: format!("reflection/{stage_name}"),
            stage: stage(stage_name),
            source: r[stage_name].as_str().expect("source").to_owned(),
            status: answer(r)[status].as_bool().expect("status"),
            log: String::new(),
        });
    }
    out
}

/// The place (`S:L`) of the first `ERROR:` line, "" for an error without
/// a place; `None` without an error.
fn first_error_place(log: &str) -> Option<String> {
    let line = log.split('\n').find(|l| l.starts_with("ERROR: "))?;
    let rest = &line["ERROR: ".len()..];
    let place = rest
        .split(": ")
        .next()
        .filter(|p| p.split(':').count() == 2 && p.split(':').all(|n| n.parse::<i64>().is_ok()));
    Some(place.unwrap_or("").to_owned())
}

/// Chromium's log cut after its first error: swb stops there (ADR 0061
/// section 6). A quoted token may hold a newline, so a line ends only
/// before the next `ERROR: ` or `WARNING: `.
fn up_to_first_error(log: &str) -> String {
    let body = log.trim_end_matches('\0');
    let Some(start) = (if body.starts_with("ERROR: ") {
        Some(0)
    } else {
        body.find("\nERROR: ")
    }) else {
        return log.to_owned();
    };
    let from = start + 1;
    let end = ["\nERROR: ", "\nWARNING: "]
        .iter()
        .filter_map(|m| body[from..].find(m).map(|i| from + i + 1))
        .min()
        .unwrap_or(body.len());
    format!("{}\0", &body[..end])
}

#[test]
fn front_end_verdicts_equal_chromium() {
    let limits = Limits::default();
    let mut covered = 0;
    let mut failures = Vec::new();
    for case in cases() {
        if STEP_4C.contains(&case.id.as_str()) {
            continue;
        }
        let shader = compile(case.stage, &case.source, &limits);
        if let Some((_, log)) = DEPARTURES.iter().find(|(id, _)| *id == case.id) {
            if shader.log != *log {
                failures.push(format!("{}: departure log {:?}", case.id, shader.log));
            }
            continue;
        }
        covered += 1;
        if shader.compiled != case.status {
            failures.push(format!(
                "{}: status {} (Chromium {}), log {:?}",
                case.id, shader.compiled, case.status, shader.log
            ));
            continue;
        }
        if first_error_place(&shader.log) != first_error_place(&case.log) {
            failures.push(format!(
                "{}: first error {:?}, Chromium {:?}",
                case.id, shader.log, case.log
            ));
            continue;
        }
        if shader.log != up_to_first_error(&case.log) {
            failures.push(format!(
                "{}: log {:?}, Chromium {:?}",
                case.id, shader.log, case.log
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
    // The count that the report of step 4b gives; it changes when cases are
    // added.
    assert_eq!(covered, 161, "front-end cases");
}

#[test]
fn every_listed_case_exists() {
    let ids: Vec<String> = cases().into_iter().map(|c| c.id).collect();
    for id in STEP_4C.iter().chain(DEPARTURES.iter().map(|(id, _)| id)) {
        assert!(ids.iter().any(|i| i == id), "{id} is not a case");
    }
}
