//! The conformance score of compile verdicts (ADR 0061 sections 6 and 7)
//! on the recorded compiles of the Khronos WebGL conformance suite
//! (`tests/data/khronos-glsl3.json`, `swbtools webgl-cts record`, step 4a).
//!
//! Every compile runs on a thread with a 2 MiB stack without a panic. The
//! counts: GLSL ES 3.00 compiles whose status equals the expected one;
//! of those that swb and the expectation both reject, the ones whose first
//! `ERROR:` line has the same line number; GLSL ES 1.00 compiles that swb
//! rejects (ADR 0061 section 1: all of them). The expected verdict is
//! Chromium's; a case that only one renderer made gets the verdict that
//! swb's limits give (texel offsets of -8 to 7, as on `SwiftShader`).
//!
//! The counts are in `tests/data/khronos-glsl3-scores.json`. The test fails
//! when a count drops and prints when one rises; `just glsl-scores
//! --update` (the variable `SWB_GLSL_SCORES_UPDATE=1`) writes the new
//! counts. `SWB_GLSL_SCORES_LIST=1` prints every case that differs.

use serde_json::{Value, json};
use swb_glsl::{Limits, Stage, compile};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/khronos-glsl3.json");
const SCORES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/khronos-glsl3-scores.json"
);

/// Cases that only llvmpipe made and whose texel offset is outside swb's
/// limits (-8 to 7): llvmpipe accepts -32 to 31; swb, like `SwiftShader`,
/// rejects them at the line of the call (ADR 0061 section 7).
const OFFSET_OUTSIDE_SWB_LIMITS: &[(u64, i64)] = &[(791, 10), (792, 10)];

/// The line number of the first `ERROR:` line of a log; `None` without an
/// error or for an error without a place.
fn first_error_line(log: &str) -> Option<i64> {
    let line = log.split('\n').find(|l| l.starts_with("ERROR: "))?;
    let rest = &line["ERROR: ".len()..];
    let place = rest.split(": ").next().unwrap_or("");
    let mut parts = place.split(':');
    let (Some(_), Some(n), None) = (parts.next(), parts.next(), parts.next()) else {
        return None;
    };
    n.parse().ok()
}

/// The expected status and first error line of a compile.
fn expected(c: &Value) -> Option<(bool, Option<i64>)> {
    let id = c["id"].as_u64()?;
    if let Some(&(_, line)) = OFFSET_OUTSIDE_SWB_LIMITS.iter().find(|(i, _)| *i == id) {
        return Some((false, Some(line)));
    }
    let answer = if c["swiftshader"].is_null() {
        &c["llvmpipe"]
    } else {
        &c["swiftshader"]
    };
    let status = answer["status"].as_bool()?;
    let line = first_error_line(answer["log"].as_str().unwrap_or(""));
    Some((status, line))
}

#[derive(Default)]
struct Scores {
    compiles: u64,
    compile_status: u64,
    both_reject: u64,
    first_error_line: u64,
    es100: u64,
    es100_rejected: u64,
}

#[test]
fn recorded_compiles() {
    let text = std::fs::read_to_string(DATA).expect("the data file exists");
    let data: Value = serde_json::from_str(&text).expect("the data file is JSON");
    let compiles = data["compiles"].as_array().expect("compile list");
    let list = std::env::var_os("SWB_GLSL_SCORES_LIST").is_some();
    let mut s = Scores::default();
    for c in compiles {
        let source = c["source"].as_str().expect("source").to_owned();
        let stage = if c["stage"] == "vertex" {
            Stage::Vertex
        } else {
            Stage::Fragment
        };
        let shader = std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || compile(stage, &source, &Limits::default()))
            .expect("the thread starts")
            .join()
            .expect("the compile does not panic");
        if c["language"] != "300 es" {
            s.es100 += 1;
            s.es100_rejected += u64::from(!shader.compiled);
            continue;
        }
        let Some((status, line)) = expected(c) else {
            continue;
        };
        s.compiles += 1;
        let swb_line = first_error_line(&shader.log);
        let same_status = status == shader.compiled;
        s.compile_status += u64::from(same_status);
        if !status && !shader.compiled {
            s.both_reject += 1;
            s.first_error_line += u64::from(line == swb_line);
        }
        if list && (!same_status || (!status && line != swb_line)) {
            println!(
                "differs: {} expected {status} line {line:?}, swb {} {:?}",
                c["id"],
                shader.compiled,
                shader.log.trim_end_matches(['\0', '\n'])
            );
        }
    }
    println!(
        "Khronos GLSL ES 3.00 compiles: {} scored, status equal {}, both reject {} with the same first error line {}; GLSL ES 1.00: {} of {} rejected",
        s.compiles, s.compile_status, s.both_reject, s.first_error_line, s.es100_rejected, s.es100
    );
    let counts = json!({
        "compiles": s.compiles,
        "compile_status": s.compile_status,
        "first_error_line": s.first_error_line,
        "es100_rejected": s.es100_rejected,
    });
    if std::env::var_os("SWB_GLSL_SCORES_UPDATE").is_some() {
        let text = serde_json::to_string_pretty(&counts).expect("the counts are JSON") + "\n";
        std::fs::write(SCORES, text).expect("the scores file is written");
        return;
    }
    let old: Value =
        serde_json::from_str(&std::fs::read_to_string(SCORES).expect("the scores file exists"))
            .expect("the scores file is JSON");
    let mut dropped = Vec::new();
    for key in ["compile_status", "first_error_line", "es100_rejected"] {
        let (was, now) = (
            old[key].as_u64().unwrap_or(0),
            counts[key].as_u64().unwrap_or(0),
        );
        if now < was {
            dropped.push(format!("{key}: {was} -> {now}"));
        } else if now > was {
            println!("{key} rose: {was} -> {now} (just glsl-scores --update)");
        }
    }
    assert!(dropped.is_empty(), "scores dropped: {}", dropped.join(", "));
}
