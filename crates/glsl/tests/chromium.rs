//! Chromium's answers to the shader cases of `tools/probes/webgl-design.json`
//! (`tests/data/chromium-webgl-design.json`; ADR 0061 sections 6 and 8).
//!
//! For every compile, swb's compile status and the place of its first
//! `ERROR:` line equal Chromium's, and its log equals Chromium's log up to
//! the first error. The compiles of the link, reflection and link-rules
//! cases count too. The departures of ADR 0061 have their own expected
//! logs.
//!
//! For every link (cases `link`, `reflection`, `link-rules`; step 4d),
//! swb's link status and log equal Chromium's, and for a linked program
//! the reflection does: the active attributes and uniforms (names, sizes,
//! types, in any order), the attribute locations and the answers of
//! `getUniformLocation`, `getAttribLocation` and `getFragDataLocation` to
//! the names that the probe asked. Where the renderers differ, swb's
//! limits and rules pick one (`RENDERER`).

use std::collections::BTreeMap;

use serde_json::Value;
use swb_glsl::{Bindings, Limits, Program, Stage, compile, link};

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
    // Section 2: `invariant` after a use is an error (GLSL §4.6.1, Mesa
    // through llvmpipe); Chromium on SwiftShader accepts it.
    (
        "semantics/invariant-after-use",
        "ERROR: 0:4: 'v' : invariant declarations must come before the use of the variable\n\0",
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
    for c in data["link_rules"].as_array().expect("link rule list") {
        let a = rule_answer(c);
        let name = c["name"].as_str().unwrap_or("");
        for (stage_name, source, status, log) in [
            ("vertex", "vertex", "vs", "vlog"),
            ("fragment", "fragment", "fs", "flog"),
        ] {
            out.push(Case {
                id: format!("link-rules/{name}/{stage_name}"),
                stage: stage(stage_name),
                source: c[source].as_str().expect("source").to_owned(),
                status: a[status].as_bool().expect("status"),
                log: a[log].as_str().unwrap_or("").to_owned(),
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
fn verdicts_equal_chromium() {
    let limits = Limits::default();
    let mut covered = 0;
    let mut failures = Vec::new();
    for case in cases() {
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
    // 161 front-end cases (step 4b), 12 cases of the first probe, 104 of
    // the 105 of the case `semantics` (step 4c and its fix rounds; one
    // departure) and the 150 shaders of the 75 programs of `link-rules`
    // (step 4d); the count changes when cases are added.
    assert_eq!(covered, 427, "checked cases");
}

#[test]
fn every_listed_case_exists() {
    let ids: Vec<String> = cases().into_iter().map(|c| c.id).collect();
    for (id, _) in DEPARTURES {
        assert!(ids.iter().any(|i| i == id), "{id} is not a case");
    }
}

// ----- Links (step 4d) -----

/// The link-rules cases where the renderers differ and swb takes
/// llvmpipe's answer (else `SwiftShader`'s), and why (ADR 0060 section 6,
/// ADR 0061 section 4).
const RENDERER: &[(&str, &str)] = &[
    // MAX_*_UNIFORM_VECTORS is 1024 (llvmpipe; SwiftShader has 4096).
    ("uniforms-vs-1025", "llvmpipe"),
    ("uniforms-fs-1025", "llvmpipe"),
    ("uniforms-vs-mat4-257", "llvmpipe"),
    // Declarations that differ fail also where the fragment shader does
    // not use them: llvmpipe's driver fails them (swb's log has
    // Chromium's sentence, see `LINK_LOGS`).
    ("varying-flat-smooth-unused", "llvmpipe"),
    ("varying-type-mismatch-unused", "llvmpipe"),
    ("uniform-precision-mismatch-unused", "llvmpipe"),
    ("uniform-sampler-precision-mismatch", "llvmpipe"),
    ("uniform-one-stage-used", "llvmpipe"),
];

/// swb's link log where Chromium's is the driver's (llvmpipe) or a
/// warning of a link that swb fails.
const LINK_LOGS: &[(&str, &str)] = &[
    (
        "varying-flat-smooth-unused",
        "Interpolation types of varying 'v' differ between VERTEX and FRAGMENT shaders.\n\0",
    ),
    (
        "varying-type-mismatch-unused",
        "Types of varying 'v' differ between VERTEX and FRAGMENT shaders.\n\0",
    ),
    (
        "uniform-precision-mismatch-unused",
        "Precisions of uniform 'u' differ between VERTEX and FRAGMENT shaders.\n\0",
    ),
    (
        "uniform-sampler-precision-mismatch",
        "Precisions of uniform 't' differ between VERTEX and FRAGMENT shaders.\n\0",
    ),
    (
        "uniform-one-stage-used",
        "Precisions of uniform 'u' differ between VERTEX and FRAGMENT shaders.\n\0",
    ),
    // GLSL ES 1.00 is not in M23: the fragment shader does not compile.
    ("version-mix", "Fragment shader is not compiled.\n\0"),
];

/// The answer of a link-rules case that swb follows.
fn rule_answer(c: &Value) -> &Value {
    let name = c["name"].as_str().unwrap_or("");
    match RENDERER.iter().find(|(n, _)| *n == name) {
        Some((_, renderer)) => &c[*renderer],
        None => answer(c),
    }
}

fn link_case(c: &Value, bind: &Value) -> Program {
    let limits = Limits::default();
    let v = compile(
        Stage::Vertex,
        c["vertex"].as_str().expect("vertex"),
        &limits,
    );
    let f = compile(
        Stage::Fragment,
        c["fragment"].as_str().expect("fragment"),
        &limits,
    );
    let mut b = Bindings::new();
    for pair in bind.as_array().into_iter().flatten() {
        let location = u32::try_from(pair[0].as_u64().expect("location")).expect("location");
        b.bind(location, pair[1].as_str().expect("name"));
    }
    link(&v, &f, &b, &limits)
}

/// The differences between swb's reflection and Chromium's answer `a`.
fn reflection_differences(p: &Program, a: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut uniforms: Vec<(String, u64, u64)> = p
        .uniforms
        .iter()
        .map(|u| (u.name.clone(), u64::from(u.size), u64::from(u.ty)))
        .collect();
    uniforms.sort();
    let mut attributes: Vec<(String, u64, u64, i64)> = p
        .attributes
        .iter()
        .map(|x| {
            (
                x.name.clone(),
                u64::from(x.size),
                u64::from(x.ty),
                i64::from(p.attrib_location(&x.name)),
            )
        })
        .collect();
    attributes.sort();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut expected_u: Vec<(String, u64, u64)> = list(&a["reflect"]["uniforms"])
        .iter()
        .map(|u| {
            (
                u[0].as_str().unwrap_or("").to_owned(),
                u[1].as_u64().unwrap_or(0),
                u[2].as_u64().unwrap_or(0),
            )
        })
        .collect();
    expected_u.sort();
    let mut expected_a: Vec<(String, u64, u64, i64)> = list(&a["reflect"]["attributes"])
        .iter()
        .map(|x| {
            (
                x[0].as_str().unwrap_or("").to_owned(),
                x[1].as_u64().unwrap_or(0),
                x[2].as_u64().unwrap_or(0),
                x[3].as_i64().unwrap_or(0),
            )
        })
        .collect();
    expected_a.sort();
    if uniforms != expected_u {
        out.push(format!("uniforms {uniforms:?}, Chromium {expected_u:?}"));
    }
    if attributes != expected_a {
        out.push(format!(
            "attributes {attributes:?}, Chromium {expected_a:?}"
        ));
    }
    let map = |v: &Value| -> BTreeMap<String, Value> {
        v.as_object()
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default()
    };
    for (name, l) in map(&a["locations"]) {
        // `true`/`false` (case link-rules) or "object"/null (reflection).
        let expected = l.as_bool().unwrap_or(!l.is_null());
        if p.uniform_location(&name).is_some() != expected {
            out.push(format!("getUniformLocation({name:?}) should be {expected}"));
        }
    }
    for (name, l) in map(&a["attribs"]) {
        if Some(i64::from(p.attrib_location(&name))) != l.as_i64() {
            out.push(format!("getAttribLocation({name:?}) should be {l}"));
        }
    }
    for (name, l) in map(&a["fragData"]) {
        if Some(i64::from(p.frag_data_location(&name))) != l.as_i64() {
            out.push(format!("getFragDataLocation({name:?}) should be {l}"));
        }
    }
    out
}

#[test]
fn links_equal_chromium() {
    let data = data();
    let mut failures = Vec::new();
    let mut checked = 0;
    let mut check = |id: String, p: &Program, a: &Value, reflection: bool| {
        checked += 1;
        let status = a["link"].as_bool().expect("link status");
        let name = id.rsplit('/').next().unwrap_or("");
        let log = LINK_LOGS.iter().find(|(n, _)| *n == name).map_or_else(
            || a["log"].as_str().unwrap_or("").to_owned(),
            |(_, l)| (*l).to_owned(),
        );
        let expected_status = if name == "version-mix" { false } else { status };
        if p.linked != expected_status || p.log != log {
            failures.push(format!(
                "{id}: link {} {:?}, Chromium {status} {:?}",
                p.linked, p.log, a["log"]
            ));
            return;
        }
        if reflection && p.linked {
            for d in reflection_differences(p, a) {
                failures.push(format!("{id}: {d}"));
            }
        }
    };
    for c in data["link"].as_array().expect("link list") {
        let p = link_case(c, &c["bind"]);
        check(
            format!("link/{}", c["name"].as_str().unwrap_or("")),
            &p,
            answer(c),
            false,
        );
    }
    let r = &data["reflection"];
    let p = link_case(r, &Value::Null);
    // swb follows SwiftShader where the drivers prune (`arr[2]`,
    // `partial[3]`).
    check("reflection".to_owned(), &p, &r["swiftshader"], true);
    for c in data["link_rules"].as_array().expect("link rule list") {
        let p = link_case(c, &c["bind"]);
        let id = format!("link-rules/{}", c["name"].as_str().unwrap_or(""));
        check(id, &p, rule_answer(c), true);
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert_eq!(checked, 92, "checked links");
}
