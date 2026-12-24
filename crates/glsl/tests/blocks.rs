//! Chrome's answers to the uniform block cases of
//! `tools/probes/webgl-shaders.json`
//! (`tests/data/chrome159-uniform-blocks.json`; ADR 0180).
//!
//! For every compile, swb's compile status equals Chrome's, and so does
//! the first `ERROR:` line of its log (`SAME_VERDICT` lists the cases
//! where only the status does: both reject, with other words). For every
//! link, the link status and the log equal Chrome's, and for a linked
//! program the reflection does: the blocks (names, data sizes, the indices
//! of their uniforms, the stages that use them), the uniforms (names,
//! sizes, types, block, offset, strides, row-major), and the answers of
//! `getUniformIndices`, `getUniformBlockIndex` and `getUniformLocation`.
//! The limits are Chrome's on the machine of the recording.

use serde_json::Value;
use swb_glsl::{Bindings, Limits, Program, Stage, compile, link};

/// The compiles that both reject with another first error line.
const SAME_VERDICT: &[&str] = &[
    // The words of Chrome 159 for the qualifier order and for repeated
    // qualifiers; swb has those of Chromium 148 (ADR 0061 section 6).
    "member-centroid",
    "highp-uniform-block",
    "centroid-uniform-block",
    "member-uniform-twice",
    "member-precision-before-uniform",
    "member-uniform-before-layout",
    "member-precision-twice",
    // Chrome 159 names the whole identifier, Chromium 148 the prefix.
    "member-gl-name",
    "member-webgl-name",
    "name-gl",
    "name-webgl",
    "instance-gl",
    "line-gl-member",
    // `redefinition of a struct` and `of a function`: swb says
    // `redefinition`.
    "name-struct-after",
    "name-function-after",
    "member-named-main",
    "instance-named-main",
    "block-named-main",
    "function-named-as-member",
    "function-named-as-instance",
    "struct-named-as-member",
    // A negative array size: swb has one message for all sizes below 1.
    "member-array-neg",
    // GLSL ES 1.00 shaders.
    "essl1-block",
    "essl1-layout",
];

fn data() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/chrome159-uniform-blocks.json"
    );
    let text = std::fs::read_to_string(path).expect("the data file exists");
    serde_json::from_str(&text).expect("the data file is JSON")
}

fn limits(data: &Value) -> Limits {
    let value = |name: &str| {
        u32::try_from(data["limits"][name].as_u64().expect("a limit")).expect("a small limit")
    };
    Limits {
        max_vertex_uniform_blocks: value("MAX_VERTEX_UNIFORM_BLOCKS"),
        max_fragment_uniform_blocks: value("MAX_FRAGMENT_UNIFORM_BLOCKS"),
        max_combined_uniform_blocks: value("MAX_COMBINED_UNIFORM_BLOCKS"),
        max_uniform_block_size: value("MAX_UNIFORM_BLOCK_SIZE"),
        ..Limits::default()
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

/// The first `ERROR:` line of a log.
fn first_error(log: &str) -> &str {
    log.lines()
        .find(|l| l.starts_with("ERROR:"))
        .unwrap_or_default()
}

#[test]
fn compiles_as_chrome() {
    let data = data();
    let limits = limits(&data);
    let mut failures = Vec::new();
    for c in data["compile"].as_array().expect("compile list") {
        let name = text(c, "name");
        let stage = if text(c, "stage") == "vertex" {
            Stage::Vertex
        } else {
            Stage::Fragment
        };
        let shader = compile(stage, text(c, "source"), &limits);
        let status = c["status"].as_bool().expect("status");
        let same_log =
            SAME_VERDICT.contains(&name) || first_error(&shader.log) == first_error(text(c, "log"));
        if shader.compiled != status || !same_log {
            failures.push(format!(
                "{name}: swb {} {:?}, Chrome {status} {:?}",
                shader.compiled,
                first_error(&shader.log),
                first_error(text(c, "log"))
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        data["compile"].as_array().map_or(0, Vec::len),
        failures.join("\n")
    );
}

/// The blocks of a program in the form of the recording.
fn blocks(p: &Program) -> Vec<Value> {
    (0u32..)
        .zip(&p.blocks)
        .map(|(i, b)| {
            serde_json::json!({
                "name": b.name,
                "index": i,
                "binding": 0,
                "size": b.size,
                "count": b.uniforms.len(),
                "indices": b.uniforms,
                "vertex": b.vertex,
                "fragment": b.fragment,
            })
        })
        .collect()
}

/// The uniforms of a program in the form of the recording.
fn uniforms(p: &Program) -> Vec<Value> {
    p.uniforms
        .iter()
        .map(|u| {
            let b = u.block;
            serde_json::json!({
                "name": u.name,
                "size": u.size,
                "type": u.ty,
                "block": b.map_or(-1, |b| i64::from(b.block)),
                "offset": b.map_or(-1, |b| i64::from(b.offset)),
                "array": b.map_or(-1, |b| i64::from(b.array_stride)),
                "matrix": b.map_or(-1, |b| i64::from(b.matrix_stride)),
                "row": b.is_some_and(|b| b.row_major),
                "location": p.uniform_location(&u.name).is_some(),
            })
        })
        .collect()
}

/// What differs between swb's link of a case and Chrome's.
fn link_difference(c: &Value, limits: &Limits) -> Option<String> {
    let vertex = compile(Stage::Vertex, text(c, "vertex"), limits);
    let fragment = compile(Stage::Fragment, text(c, "fragment"), limits);
    if vertex.compiled != c["vs"].as_bool()? || fragment.compiled != c["fs"].as_bool()? {
        return Some(format!("compile: {:?} {:?}", vertex.log, fragment.log));
    }
    let p = link(&vertex, &fragment, &Bindings::new(), limits);
    let status = c["link"].as_bool()?;
    let log = p.log.trim_end_matches('\0');
    if p.linked != status || log != text(c, "log") {
        return Some(format!(
            "link: swb {} {log:?}, Chrome {status} {:?}",
            p.linked,
            text(c, "log")
        ));
    }
    if !status {
        return None;
    }
    let invalid = i64::from(u32::MAX);
    let names: Vec<&str> = c["names"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let index = |i: Option<usize>| i.map_or(invalid, |i| i as i64);
    let found = serde_json::json!({
        "blocks": blocks(&p),
        "uniforms": uniforms(&p),
        "indices": names.iter().map(|n| index(p.uniform_index(n))).collect::<Vec<i64>>(),
        "blockIndices": names.iter().map(|n| index(p.block_index(n))).collect::<Vec<i64>>(),
        "locations": names.iter().map(|n| p.uniform_location(n).is_some()).collect::<Vec<bool>>(),
    });
    for key in ["blocks", "uniforms", "indices", "blockIndices", "locations"] {
        if found[key] != c[key] {
            return Some(format!(
                "{key}:\n  swb    {}\n  Chrome {}",
                found[key], c[key]
            ));
        }
    }
    None
}

#[test]
fn links_as_chrome() {
    let data = data();
    let limits = limits(&data);
    let cases = data["link"].as_array().expect("link list");
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|c| link_difference(c, &limits).map(|d| format!("{}: {d}", text(c, "name"))))
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}
