//! The conformance score of compile and link verdicts (ADR 0061 sections
//! 6 and 7) on the recorded compiles and links of the Khronos WebGL
//! conformance suite (`tests/data/khronos-glsl3.json`, `swbtools webgl-cts
//! record`, step 4a).
//!
//! Every compile runs on a thread with a 2 MiB stack without a panic. The
//! counts: GLSL ES 3.00 compiles whose status equals the expected one;
//! of those that swb and the expectation both reject, the ones whose first
//! `ERROR:` line has the same line number; GLSL ES 1.00 compiles whose
//! status equals the expected one (ADR 0180 section 5; the recording is
//! of a WebGL 2 context). The expected verdict is
//! Chromium's; a case that only one renderer made gets the verdict that
//! swb's limits give (texel offsets of -8 to 7, as on `SwiftShader`).
//!
//! The links (step 4d): link statuses equal to the expected one (links
//! with GLSL ES 1.00 shaders are counted apart); of the
//! links that both make, the ones whose reflection equals Chromium's:
//! active attribute names, types and sizes; attribute locations; active
//! uniform names, types and sizes; whether `getUniformLocation` finds a
//! location for each active uniform, its element 1 and the element past
//! its size; `getFragDataLocation` of the outputs. Where the renderers
//! differ in a uniform location (3 links: llvmpipe's driver prunes), the
//! expected answer is `SwiftShader`'s, which is swb's rule (ADR 0061
//! section 4). The order of the entries is not scored (Chromium's order is
//! neither the declaration nor the name order).
//!
//! The counts are in `tests/data/khronos-glsl3-scores.json`. The test fails
//! when a count drops and prints when one rises; `just glsl-scores
//! --update` (the variable `SWB_GLSL_SCORES_UPDATE=1`) writes the new
//! counts. `SWB_GLSL_SCORES_LIST=1` prints every case that differs.

use std::collections::HashMap;

use serde_json::{Value, json};
use swb_glsl::{Bindings, Limits, Program, Shader, Stage, compile, link};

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
    es100_status: u64,
    links: u64,
    link_status: u64,
    links_es100: u64,
    links_es100_status: u64,
    both_link: u64,
    attributes: u64,
    attribute_locations: u64,
    uniforms: u64,
    uniform_locations: u64,
    frag_data: u64,
}

/// The counts that the ratchet keeps.
const RATCHETED: &[&str] = &[
    "compile_status",
    "first_error_line",
    "es100_status",
    "link_status",
    "links_es100_status",
    "reflection_attributes",
    "attribute_locations",
    "reflection_uniforms",
    "uniform_locations",
    "frag_data_locations",
];

fn data() -> Value {
    let text = std::fs::read_to_string(DATA).expect("the data file exists");
    serde_json::from_str(&text).expect("the data file is JSON")
}

fn stage_of(c: &Value) -> Stage {
    if c["stage"] == "vertex" {
        Stage::Vertex
    } else {
        Stage::Fragment
    }
}

/// Compiles on a thread with a 2 MiB stack.
fn compile_small_stack(stage: Stage, source: String) -> Shader {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || compile(stage, &source, &Limits::default()))
        .expect("the thread starts")
        .join()
        .expect("the compile does not panic")
}

/// Every recorded compile by id.
fn all_compiles(data: &Value) -> HashMap<u64, (Shader, &Value)> {
    data["compiles"]
        .as_array()
        .expect("compile list")
        .iter()
        .map(|c| {
            let source = c["source"].as_str().expect("source").to_owned();
            let id = c["id"].as_u64().expect("id");
            (id, (compile_small_stack(stage_of(c), source), c))
        })
        .collect()
}

/// The bindings of a recorded link.
fn bindings(l: &Value) -> Bindings {
    let mut b = Bindings::new();
    if let Some(map) = l["bindings"].as_object() {
        for (name, loc) in map {
            b.bind(u32::try_from(loc.as_u64().unwrap_or(0)).unwrap_or(0), name);
        }
    }
    b
}

/// The links of the data with their two compiles.
fn links<'a>(
    data: &'a Value,
    compiles: &'a HashMap<u64, (Shader, &'a Value)>,
) -> Vec<(&'a Value, &'a Shader, &'a Shader, bool)> {
    let mut out = Vec::new();
    for l in data["links"].as_array().expect("link list") {
        let ids: Vec<u64> = l["shaders"]
            .as_array()
            .expect("shaders")
            .iter()
            .filter_map(Value::as_u64)
            .collect();
        let [v, f] = ids.as_slice() else { continue };
        let (Some((vs, vc)), Some((fs, fc))) = (compiles.get(v), compiles.get(f)) else {
            continue;
        };
        let es100 = vc["language"] != "300 es" || fc["language"] != "300 es";
        out.push((l, vs, fs, es100));
    }
    out
}

/// The expected answer of a link: `SwiftShader`'s, else llvmpipe's.
fn link_answer(l: &Value) -> &Value {
    if l["swiftshader"].is_null() {
        &l["llvmpipe"]
    } else {
        &l["swiftshader"]
    }
}

/// The sorted (name, type, size) of a list.
fn entries(list: &Value) -> Vec<(String, u64, u64)> {
    let mut out: Vec<(String, u64, u64)> = list
        .as_array()
        .map(|a| {
            a.iter()
                .map(|e| {
                    (
                        e["name"].as_str().unwrap_or("").to_owned(),
                        e["type"].as_u64().unwrap_or(0),
                        e["size"].as_u64().unwrap_or(0),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// Which reflection parts of a link equal Chromium's: attributes,
/// attribute locations, uniforms, uniform locations, fragment outputs.
fn reflection_equal(r: &Value, p: &Program) -> [bool; 5] {
    let mut attributes: Vec<(String, u64, u64)> = p
        .attributes
        .iter()
        .map(|a| (a.name.clone(), u64::from(a.ty), u64::from(a.size)))
        .collect();
    attributes.sort();
    let mut uniforms: Vec<(String, u64, u64)> = p
        .uniforms
        .iter()
        .map(|u| (u.name.clone(), u64::from(u.ty), u64::from(u.size)))
        .collect();
    uniforms.sort();
    let empty = Vec::new();
    let attribute_locations = r["attribs"].as_array().unwrap_or(&empty).iter().all(|a| {
        let name = a["name"].as_str().unwrap_or("");
        a["location"]
            .as_i64()
            .is_none_or(|l| i64::from(p.attrib_location(name)) == l)
    });
    let uniform_locations = r["uniforms"].as_array().unwrap_or(&empty).iter().all(|u| {
        let name = u["name"].as_str().unwrap_or("");
        let base = name.strip_suffix("[0]").unwrap_or(name);
        let size = u["size"].as_u64().unwrap_or(1);
        let found = |n: &str| p.uniform_location(n).is_some();
        let same = |key: &str, n: &str| u[key].as_bool().is_none_or(|b| b == found(n));
        same("location", name)
            && same("location1", &format!("{base}[1]"))
            && same("locationSize", &format!("{base}[{size}]"))
    });
    let frag_data = r["fragData"].as_object().is_none_or(|m| {
        m.iter().all(|(name, l)| {
            l.as_i64()
                .is_none_or(|l| i64::from(p.frag_data_location(name)) == l)
        })
    });
    [
        attributes == entries(&r["attribs"]),
        attribute_locations,
        uniforms == entries(&r["uniforms"]),
        uniform_locations,
        frag_data,
    ]
}

fn score_compiles(compiles: &HashMap<u64, (Shader, &Value)>, s: &mut Scores, list: bool) {
    let mut ids: Vec<&u64> = compiles.keys().collect();
    ids.sort();
    for id in ids {
        let (shader, c) = &compiles[id];
        if c["language"] != "300 es" {
            let Some((status, _)) = expected(c) else {
                continue;
            };
            s.es100 += 1;
            s.es100_status += u64::from(status == shader.compiled);
            if list && status != shader.compiled {
                println!(
                    "GLSL ES 1.00 differs: {} expected {status}, swb {} {:?}",
                    c["id"],
                    shader.compiled,
                    shader.log.trim_end_matches(['\0', '\n'])
                );
            }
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
}

fn score_links(
    data: &Value,
    compiles: &HashMap<u64, (Shader, &Value)>,
    s: &mut Scores,
    list: bool,
) {
    for (l, vs, fs, es100) in links(data, compiles) {
        let program = link(vs, fs, &bindings(l), &Limits::default());
        let answer = link_answer(l);
        if es100 {
            let status = answer["status"].as_bool().unwrap_or(false);
            s.links_es100 += 1;
            s.links_es100_status += u64::from(status == program.linked);
            if list && status != program.linked {
                println!(
                    "GLSL ES 1.00 link differs: {} expected {status}, swb {} {:?}",
                    l["id"],
                    program.linked,
                    program.log.trim_end_matches(['\0', '\n'])
                );
            }
            continue;
        }
        let outside_limits = !vs.compiled || !fs.compiled;
        let status = answer["status"].as_bool().unwrap_or(false) && !outside_limits_expected(l);
        s.links += 1;
        s.link_status += u64::from(status == program.linked);
        if list && status != program.linked {
            println!(
                "link differs: {} expected {status}, swb {} {:?} (compiled {})",
                l["id"],
                program.linked,
                program.log.trim_end_matches(['\0', '\n']),
                !outside_limits
            );
        }
        if !(status && program.linked) {
            continue;
        }
        s.both_link += 1;
        let equal = reflection_equal(&answer["reflection"], &program);
        s.attributes += u64::from(equal[0]);
        s.attribute_locations += u64::from(equal[1]);
        s.uniforms += u64::from(equal[2]);
        s.uniform_locations += u64::from(equal[3]);
        s.frag_data += u64::from(equal[4]);
        if list && equal.contains(&false) {
            println!(
                "reflection differs: {} {equal:?}: Chromium {}, swb attributes {:?} uniforms {:?}",
                l["id"], answer["reflection"], program.attributes, program.uniforms
            );
        }
    }
}

#[test]
fn recorded_compiles_and_links() {
    let data = data();
    let list = std::env::var_os("SWB_GLSL_SCORES_LIST").is_some();
    let compiles = all_compiles(&data);
    let mut s = Scores::default();
    score_compiles(&compiles, &mut s, list);
    score_links(&data, &compiles, &mut s, list);
    println!(
        "Khronos GLSL ES 3.00 compiles: {} scored, status equal {}, both reject {} with the same first error line {}; GLSL ES 1.00: status equal {} of {}",
        s.compiles, s.compile_status, s.both_reject, s.first_error_line, s.es100_status, s.es100
    );
    println!(
        "Khronos links: {} scored, status equal {}; with GLSL ES 1.00: status equal {} of {}; both link {}: attributes {}, attribute locations {}, uniforms {}, uniform locations {}, fragment outputs {}",
        s.links,
        s.link_status,
        s.links_es100_status,
        s.links_es100,
        s.both_link,
        s.attributes,
        s.attribute_locations,
        s.uniforms,
        s.uniform_locations,
        s.frag_data
    );
    let counts = json!({
        "compiles": s.compiles,
        "compile_status": s.compile_status,
        "first_error_line": s.first_error_line,
        "es100": s.es100,
        "es100_status": s.es100_status,
        "links": s.links,
        "link_status": s.link_status,
        "links_es100": s.links_es100,
        "links_es100_status": s.links_es100_status,
        "both_link": s.both_link,
        "reflection_attributes": s.attributes,
        "attribute_locations": s.attribute_locations,
        "reflection_uniforms": s.uniforms,
        "uniform_locations": s.uniform_locations,
        "frag_data_locations": s.frag_data,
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
    for &key in RATCHETED {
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

/// A link of a shader whose texel offset is outside swb's limits: swb's
/// compile fails, so the expected link status is false.
fn outside_limits_expected(l: &Value) -> bool {
    l["shaders"].as_array().is_some_and(|ids| {
        ids.iter().any(|i| {
            OFFSET_OUTSIDE_SWB_LIMITS
                .iter()
                .any(|(o, _)| Some(*o) == i.as_u64())
        })
    })
}

/// The round trip at scale (ADR 0061 section 8): the emitted text of every
/// recorded compile that swb accepts compiles again without a log, and
/// the emitted text of every recorded link that swb links links again,
/// with as many active attributes and uniforms.
#[test]
fn emitted_text_checks_again() {
    let data = data();
    let compiles = all_compiles(&data);
    let limits = Limits::default();
    let mut failures = Vec::new();
    for (id, (shader, _)) in &compiles {
        let Some(e) = swb_glsl::emit(shader, &limits) else {
            continue;
        };
        let again = compile(shader.stage, &e.text, &limits);
        if !again.compiled || !again.log.is_empty() {
            failures.push(format!("compile {id}: {}\n{}", again.log, e.text));
        }
    }
    for (l, vs, fs, _) in links(&data, &compiles) {
        let p = link(vs, fs, &bindings(l), &limits);
        let (Some(v), Some(f)) = (&p.vertex, &p.fragment) else {
            continue;
        };
        let v2 = compile(Stage::Vertex, &v.text, &limits);
        let f2 = compile(Stage::Fragment, &f.text, &limits);
        let q = link(&v2, &f2, &Bindings::new(), &limits);
        if !q.linked
            || q.attributes.len() != p.attributes.len()
            || q.uniforms.len() != p.uniforms.len()
        {
            failures.push(format!("link {}: {}", l["id"], q.log));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The emitted-text check in Chromium (ADR 0061 section 7; a one-off run,
/// not part of `just check`; docs/testing.md "The emitted text in
/// Chromium"): writes a probe file whose cases compile, in Chromium, the
/// emitted text of every recorded compile that swb accepts and link the
/// emitted text of every recorded link that swb links. Run with `cargo
/// test -p swb-glsl --test khronos -- --ignored emitted_text_probe`; the
/// file is `SWB_GLSL_EMIT_PROBE` (default `out/glsl-emitted-probe.json` in
/// the checkout), for `swbtools probe --json --webgl llvmpipe FILE`.
#[test]
#[ignore = "writes a probe file for Chromium; see docs/testing.md"]
fn emitted_text_probe() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let out = std::env::var("SWB_GLSL_EMIT_PROBE")
        .unwrap_or_else(|_| format!("{root}/out/glsl-emitted-probe.json"));
    let data = data();
    let compiles = all_compiles(&data);
    let limits = Limits::default();
    // (vertex text, fragment text, id) of each program; (stage, text, id)
    // of each single shader.
    let mut pairs: Vec<(String, String, String)> = Vec::new();
    let mut singles: Vec<(&str, String, String)> = Vec::new();
    for (l, vs, fs, _) in links(&data, &compiles) {
        let p = link(vs, fs, &bindings(l), &limits);
        if let (Some(v), Some(f)) = (p.vertex, p.fragment) {
            pairs.push((v.text, f.text, format!("link {}", l["id"])));
        }
    }
    let mut ids: Vec<&u64> = compiles.keys().collect();
    ids.sort();
    for id in ids {
        let (shader, _) = &compiles[id];
        if let Some(e) = swb_glsl::emit(shader, &limits) {
            let stage = if shader.stage == Stage::Vertex {
                "v"
            } else {
                "f"
            };
            singles.push((stage, e.text, format!("compile {id}")));
        }
    }
    design_shaders(root, &mut pairs, &mut singles);
    // The programs first, two shaders each, so that the cases (of an even
    // number of shaders) never split one.
    let mut shaders: Vec<(&str, String, String)> = Vec::new();
    let mut programs: Vec<(usize, usize, String)> = Vec::new();
    for (v, f, id) in pairs {
        shaders.push(("v", v, format!("{id} vertex")));
        shaders.push(("f", f, format!("{id} fragment")));
        programs.push((shaders.len() - 2, shaders.len() - 1, id));
    }
    shaders.extend(singles);
    let cases = probe_cases(root, &shaders, &programs);
    let file = json!({"viewport": [400, 300], "cases": cases});
    std::fs::write(&out, serde_json::to_string(&file).expect("JSON"))
        .expect("the probe file is written");
    println!(
        "{out}: {} shaders, {} programs, {} cases",
        shaders.len(),
        programs.len(),
        cases.len()
    );
}

/// The emitted text of the probe's programs and shaders
/// (`tests/data/chromium-webgl-design.json`).
fn design_shaders(
    root: &str,
    pairs: &mut Vec<(String, String, String)>,
    singles: &mut Vec<(&str, String, String)>,
) {
    let limits = Limits::default();
    let design: Value = serde_json::from_str(
        &std::fs::read_to_string(format!(
            "{root}/crates/glsl/tests/data/chromium-webgl-design.json"
        ))
        .expect("the design data exists"),
    )
    .expect("the design data is JSON");
    for c in design["link"]
        .as_array()
        .into_iter()
        .chain(design["link_rules"].as_array())
        .flatten()
    {
        let v = compile(Stage::Vertex, c["vertex"].as_str().unwrap_or(""), &limits);
        let f = compile(
            Stage::Fragment,
            c["fragment"].as_str().unwrap_or(""),
            &limits,
        );
        let mut b = Bindings::new();
        for pair in c["bind"].as_array().into_iter().flatten() {
            let location = u32::try_from(pair[0].as_u64().unwrap_or(0)).unwrap_or(0);
            b.bind(location, pair[1].as_str().unwrap_or(""));
        }
        let p = link(&v, &f, &b, &limits);
        if let (Some(v), Some(f)) = (p.vertex, p.fragment) {
            pairs.push((v.text, f.text, format!("probe {}", c["name"])));
        }
    }
    for c in design["compile"].as_array().into_iter().flatten() {
        let stage = stage_of(c);
        let shader = compile(stage, c["source"].as_str().unwrap_or(""), &limits);
        if let Some(e) = swb_glsl::emit(&shader, &limits) {
            let s = if stage == Stage::Vertex { "v" } else { "f" };
            singles.push((s, e.text, format!("probe {}/{}", c["case"], c["name"])));
        }
    }
}

/// The probe cases: at most 300 shaders each, so that each finishes in
/// time.
fn probe_cases(
    root: &str,
    shaders: &[(&str, String, String)],
    programs: &[(usize, usize, String)],
) -> Vec<Value> {
    let probe_file = format!("{root}/tools/probes/webgl-design.json");
    let probe: Value =
        serde_json::from_str(&std::fs::read_to_string(probe_file).expect("the probe file exists"))
            .expect("the probe file is JSON");
    let html = probe["cases"]
        .as_array()
        .and_then(|c| c.iter().find(|c| c["name"] == "link"))
        .map(|c| c["html"].clone())
        .expect("the link case");
    let mut cases = Vec::new();
    let mut start = 0;
    while start < shaders.len() {
        let end = (start + 300).min(shaders.len());
        let chunk: Vec<Value> = shaders[start..end]
            .iter()
            .map(|(s, t, id)| json!([s, t, id]))
            .collect();
        let progs: Vec<Value> = programs
            .iter()
            .filter(|(v, f, _)| (start..end).contains(v) && (start..end).contains(f))
            .map(|(v, f, id)| json!([v - start, f - start, id]))
            .collect();
        let js = format!(
            "(() => {{ const gl = __gl(); const shaders = {}; const programs = {}; const bad = []; let compiled = 0, linked = 0; \
             const objs = shaders.map(([stage, src, id]) => {{ const s = gl.createShader(stage === 'v' ? gl.VERTEX_SHADER : gl.FRAGMENT_SHADER); gl.shaderSource(s, src); gl.compileShader(s); if (gl.getShaderParameter(s, gl.COMPILE_STATUS)) compiled++; else bad.push([id, gl.getShaderInfoLog(s).slice(0, 400)]); return s; }}); \
             for (const [v, f, id] of programs) {{ const p = gl.createProgram(); gl.attachShader(p, objs[v]); gl.attachShader(p, objs[f]); gl.linkProgram(p); if (gl.getProgramParameter(p, gl.LINK_STATUS)) linked++; else bad.push([id, gl.getProgramInfoLog(p).slice(0, 400)]); gl.deleteProgram(p); }} \
             for (const s of objs) gl.deleteShader(s); \
             return {{shaders: shaders.length, compiled, programs: programs.length, linked, lost: gl.isContextLost(), bad}}; }})()",
            Value::Array(chunk),
            Value::Array(progs)
        );
        cases.push(json!({
            "name": format!("emitted-{}", cases.len()),
            "javascript": true,
            "html": html,
            "js_timeout_s": 600,
            "measure": [{"js": js}],
        }));
        start = end;
    }
    cases
}
