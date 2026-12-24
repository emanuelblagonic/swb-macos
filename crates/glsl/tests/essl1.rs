//! Chrome's answers to the GLSL ES 1.00 cases of
//! `tools/probes/webgl-shaders.json` (`tests/data/chrome159-essl1.json`;
//! ADR 0180 section 5), in three contexts: WebGL 1, WebGL 1 with the four
//! shader extensions enabled, and WebGL 2.
//!
//! For every compile, swb's compile status equals Chrome's, and so does
//! the log up to and with its first `ERROR:` line (the checker stops at
//! the first error; `SAME_VERDICT` lists the cases where only the status
//! is equal: both reject, with other words). For every link, in both
//! dialects of the emitted text, the statuses
//! and the log equal Chrome's (`ES300_LINKS` lists the links that fail
//! where the driver takes GLSL ES 3.00), and for a linked program the active
//! attributes (in Chrome's order, with their locations) and the active
//! uniforms do (as a set: Chrome lists the members of structs and the
//! samplers after the other uniforms, swb in the order of the
//! declarations). The GLSL ES 3.00 text of every shader that compiles is
//! compiled again with the checker (`emitted_text_compiles_again`).

use serde_json::Value;
use swb_glsl::{Bindings, Dialect, Extensions, Limits, Stage, compile, link};

/// The compiles that both reject with another first error line.
const SAME_VERDICT: &[&str] = &[
    // Chrome 159 has a place and the number; swb has the words of Chromium
    // 148 for a version of GLSL ES that WebGL 2 does not have.
    "version-310-es",
    "version-320-es",
    // Chrome names the struct with a number of its symbol table.
    "struct-return-with-array",
    // `gl_DepthRangeParameters` as a type name: swb says "undeclared
    // identifier", Chrome "reserved built-in name".
    "depth-range-struct",
    // `##` in a macro: Chrome reports the two characters when it reads
    // them ("invalid character"), before the error of the token before
    // them; swb reports that error first.
    "pp-concat",
    // An array of 1e40 elements: swb names its own limit of the size of
    // an array, Chrome its limit of the size of a variable (after the
    // warning of the number).
    "warning-then-error-same-token",
    "es3-warning-then-error-same-token",
];

/// The links that both fail with another log.
const LINK_SAME_VERDICT: &[&str] = &[
    // A struct of a uniform whose members differ in precision and then in
    // type: Chrome names the first member that differs ("Precisions of
    // uniform 'u' member 'u.f' differ"), swb the type of the uniform.
    "uniform-struct-differs",
];

/// The links that Chrome makes (on macOS) and that swb fails when the
/// emitted text is GLSL ES 3.00 ([`Dialect::Es300`]), with swb's log.
const ES300_LINKS: &[(&str, &str)] = &[
    // The precisions of a uniform that not both stages use: Mesa fails
    // such a program in the driver (ADR 0180 section 5).
    ("uniform-precision-unused", PRECISIONS),
    ("uniform-precision-vs-used", PRECISIONS),
    ("uniform-precision-fs-used", PRECISIONS),
    ("es3-uniform-precision-unused", PRECISIONS),
    ("es3-uniform-precision-vs-used", PRECISIONS),
    // An element of a sampler array at a loop index as the argument of
    // a user function: GLSL ES 3.00 has no such element.
    (
        "sampler-array-param-loop",
        "swb: a sampler array with a variable index is supported only as the sampler of a texture function\n",
    ),
];

const PRECISIONS: &str = "Precisions of uniform 'u' differ between VERTEX and FRAGMENT shaders.\n";

/// The compiles that swb rejects and Chrome accepts, deliberately (ADR
/// 0180 section 5).
const REJECTED: &[&str] = &[
    // `(a, b) = 1.0`: a sequence is no l-value (GLSL ES 1.00 §5.8).
    "op-comma-lvalue",
];

const CONTEXTS: [&str; 3] = ["webgl1", "webgl1ext", "webgl2"];

fn data() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/chrome159-essl1.json"
    );
    let text = std::fs::read_to_string(path).expect("the data file exists");
    serde_json::from_str(&text).expect("the data file is JSON")
}

/// The limits of Chrome's context on the machine of the recording.
fn limits(data: &Value, context: &str) -> Limits {
    let key = if context == "webgl2" {
        "webgl2"
    } else {
        "webgl1"
    };
    let value = |name: &str| {
        u32::try_from(data["limits"][key][name].as_u64().expect("a limit")).expect("a small limit")
    };
    let all = context == "webgl1ext";
    // The links of the recording ran in a WebGL 1 context with
    // `EXT_frag_depth` and `WEBGL_draw_buffers`.
    let some = all || context == "webgl1links";
    Limits {
        max_vertex_attribs: value("MAX_VERTEX_ATTRIBS"),
        max_varying_vectors: value("MAX_VARYING_VECTORS"),
        max_vertex_uniform_vectors: value("MAX_VERTEX_UNIFORM_VECTORS"),
        max_fragment_uniform_vectors: value("MAX_FRAGMENT_UNIFORM_VECTORS"),
        max_vertex_texture_image_units: value("MAX_VERTEX_TEXTURE_IMAGE_UNITS"),
        max_texture_image_units: value("MAX_TEXTURE_IMAGE_UNITS"),
        max_combined_texture_image_units: value("MAX_COMBINED_TEXTURE_IMAGE_UNITS"),
        max_draw_buffers: value("MAX_DRAW_BUFFERS"),
        webgl1: context != "webgl2",
        // WebGL 1 §6.24: the longest token.
        token_length: if context == "webgl2" { 1024 } else { 256 },
        extensions: Extensions {
            standard_derivatives: all,
            shader_texture_lod: all,
            frag_depth: some,
            draw_buffers: some,
        },
        ..Limits::default()
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

/// A log up to and with its first `ERROR:` line.
fn to_first_error(log: &str) -> String {
    let mut out = String::new();
    for line in log.lines() {
        out.push_str(line);
        out.push('\n');
        if line.starts_with("ERROR:") {
            break;
        }
    }
    out
}

fn stage(name: &str) -> Stage {
    if name == "vertex" {
        Stage::Vertex
    } else {
        Stage::Fragment
    }
}

#[test]
fn compiles_as_chrome() {
    let data = data();
    let only = std::env::var("SWB_ESSL1_ONLY").unwrap_or_default();
    let mut failures = Vec::new();
    let mut count = 0;
    for context in CONTEXTS {
        let limits = limits(&data, context);
        for c in data["compile"].as_array().expect("compile list") {
            let name = text(c, "name");
            if !only.is_empty() && !name.starts_with(only.as_str()) {
                continue;
            }
            let answer = if c["all"].is_array() {
                &c["all"]
            } else {
                &c[context]
            };
            let status = answer[0].as_bool().expect("status");
            let log = to_first_error(answer[1].as_str().expect("log"));
            let shader = compile(stage(text(c, "stage")), text(c, "source"), &limits);
            let mine = to_first_error(shader.log.trim_end_matches('\0'));
            let same_log = mine == log || (SAME_VERDICT.contains(&name) && !status);
            count += 1;
            if REJECTED.contains(&name) {
                assert!(status && !shader.compiled, "{name}");
                continue;
            }
            if shader.compiled != status || !same_log {
                failures.push(format!(
                    "{context} {name}: swb {} {mine:?}, Chrome {status} {log:?}",
                    shader.compiled
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {count} differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The active attributes and uniforms in the form of the recording.
fn reflection(p: &swb_glsl::Program) -> (Value, Vec<String>) {
    let attributes: Vec<Value> = p
        .attributes
        .iter()
        .map(|a| {
            let location = a.location.map_or(-1, i64::from);
            serde_json::json!([a.name, a.size, a.ty, location])
        })
        .collect();
    let mut uniforms: Vec<String> = p
        .uniforms
        .iter()
        .map(|u| serde_json::json!([u.name, u.size, u.ty]).to_string())
        .collect();
    uniforms.sort();
    (Value::Array(attributes), uniforms)
}

/// What differs between swb's link of a case and Chrome's.
fn link_difference(c: &Value, context: &str, limits: &Limits) -> Option<String> {
    let chrome = &c[context];
    let vertex = compile(Stage::Vertex, text(c, "vertex"), limits);
    let fragment = compile(Stage::Fragment, text(c, "fragment"), limits);
    if vertex.compiled != chrome["vs"].as_bool()? || fragment.compiled != chrome["fs"].as_bool()? {
        return Some(format!("compile: {:?} {:?}", vertex.log, fragment.log));
    }
    let p = link(&vertex, &fragment, &Bindings::new(), limits);
    let status = chrome["link"].as_bool()?;
    let log = p.log.trim_end_matches('\0');
    let es300 = ES300_LINKS.iter().find(|(n, _)| *n == text(c, "name"));
    if let (Dialect::Es300, true, Some((_, expected))) = (limits.dialect, status, es300) {
        let same = !p.linked && log == *expected;
        return (!same).then(|| format!("link: swb {} {log:?}", p.linked));
    }
    let same_verdict = !status && LINK_SAME_VERDICT.contains(&text(c, "name"));
    if p.linked != status || (log != text(chrome, "log") && !same_verdict) {
        return Some(format!(
            "link: swb {} {log:?}, Chrome {status} {:?}",
            p.linked,
            text(chrome, "log")
        ));
    }
    if !status {
        return None;
    }
    let (attributes, uniforms) = reflection(&p);
    if attributes != chrome["attributes"] {
        return Some(format!(
            "attributes:\n  swb    {attributes}\n  Chrome {}",
            chrome["attributes"]
        ));
    }
    // Chrome lists the members of `gl_DepthRange` that a shader uses as
    // active uniforms; swb does not (they have no location).
    let mut theirs: Vec<String> = chrome["uniforms"]
        .as_array()?
        .iter()
        .filter(|u| !u[0].as_str().unwrap_or_default().starts_with("gl_"))
        .map(Value::to_string)
        .collect();
    theirs.sort();
    if uniforms != theirs {
        return Some(format!(
            "uniforms:\n  swb    {uniforms:?}\n  Chrome {theirs:?}"
        ));
    }
    // `getFragDataLocation` of a WebGL 2 context: -1 for `gl_FragColor`,
    // `gl_FragData` and `gl_FragData[0]`.
    for name in ["gl_FragColor", "gl_FragData", "gl_FragData[0]"] {
        if p.frag_data_location(name) != -1 {
            return Some(format!("getFragDataLocation({name}) is not -1"));
        }
    }
    None
}

#[test]
fn links_as_chrome() {
    let data = data();
    let cases = data["link"].as_array().expect("link list");
    let mut failures = Vec::new();
    for (context, dialect) in [
        ("webgl1", Dialect::AppleGl410),
        ("webgl2", Dialect::AppleGl410),
        ("webgl1", Dialect::Es300),
        ("webgl2", Dialect::Es300),
    ] {
        let key = if context == "webgl1" {
            "webgl1links"
        } else {
            context
        };
        let limits = Limits {
            dialect,
            ..limits(&data, key)
        };
        for c in cases {
            if let Some(d) = link_difference(c, context, &limits) {
                failures.push(format!("{context} {dialect:?} {}: {d}", text(c, "name")));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        4 * cases.len(),
        failures.join("\n")
    );
}

/// The shaders whose text for GLSL ES 3.00 the emitter does not write
/// (`emit` gives nothing, and the link fails with swb's sentence): an
/// element of a sampler array at a loop index that is an argument of a
/// user function, or whose array is a member of a struct (ADR 0180
/// section 5).
const NO_ES300_TEXT: &[&str] = &["sampler-array-param-loop", "sampler-struct-array-loop"];

/// The shaders whose text for GLSL ES 3.00 the checker refuses: forms
/// that GLSL ES 1.00 has and that a GLSL ES 3.00 compiler need not have
/// (§5.7 and §5.9, the footnotes: the sequence operator with arrays, the
/// ternary operator with `void`). Chrome refuses them in a GLSL ES 3.00
/// shader, and so does the checker; the emitter writes them as they are.
const OPTIONAL_IN_ES300: &[&str] = &["comma-array", "op-ternary-void", "ternary-void-vs"];

/// The emitted GLSL ES 3.00 text of every recorded shader that compiles
/// is a shader that the checker accepts again, but for the two lists
/// above. The checker has the rules of GLSL ES 3.00 that GLSL ES 1.00 has
/// not (constant indices of fragment outputs and of sampler arrays,
/// constant initializers of globals), so a text that passes has none of
/// those forms for a driver to refuse. The text of GLSL 4.10 has no
/// checker here; it is written for every case.
#[test]
fn emitted_text_compiles_again() {
    let data = data();
    // The emitter alone gives every attribute a location (the link
    // refuses more than the limit), so the second compile takes more.
    let again_limits = Limits {
        max_vertex_attribs: 64,
        ..limits(&data, "webgl2")
    };
    let mut failures = Vec::new();
    let mut count = 0;
    for context in CONTEXTS {
        let limits = limits(&data, context);
        let apple = Limits {
            dialect: Dialect::AppleGl410,
            ..limits.clone()
        };
        for c in data["compile"].as_array().expect("compile list") {
            let (name, stage) = (text(c, "name"), stage(text(c, "stage")));
            let shader = compile(stage, text(c, "source"), &limits);
            if !shader.compiled {
                continue;
            }
            count += 1;
            assert!(swb_glsl::emit(&shader, &apple).is_some(), "{name}");
            let Some(es) = swb_glsl::emit(&shader, &limits) else {
                if !NO_ES300_TEXT.contains(&name) {
                    failures.push(format!("{context} {name}: no text"));
                }
                continue;
            };
            let again = compile(stage, &es.text, &again_limits);
            let expected = !OPTIONAL_IN_ES300.contains(&name) && !NO_ES300_TEXT.contains(&name);
            if again.compiled != expected {
                failures.push(format!("{context} {name}: {}\n{}", again.log, es.text));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {count} differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(count > 1100, "{count}");
}
