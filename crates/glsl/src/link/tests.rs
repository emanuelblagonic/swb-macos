//! Tests of the link rules, the counting at link and the reflection. The
//! expected sentences and answers are Chromium's (probe `link`,
//! `reflection` and `link-rules` of `tools/probes/webgl-design.json`).

use super::*;
use crate::compile;

const VS: &str = "#version 300 es\n";
const FS: &str = "#version 300 es\nprecision mediump float;\nout vec4 o;\n";
const FS_ONE: &str =
    "#version 300 es\nprecision mediump float;\nout vec4 o;\nvoid main() { o = vec4(1.0); }\n";
const VS_A: &str = "#version 300 es\nin vec4 a;\nvoid main() { gl_Position = a; }\n";

fn joined(range: std::ops::Range<usize>, f: impl Fn(usize) -> String) -> String {
    range.map(f).collect()
}

fn program_with(vs: &str, fs: &str, bindings: &Bindings) -> Program {
    let limits = Limits::default();
    let v = compile(Stage::Vertex, vs, &limits);
    let f = compile(Stage::Fragment, fs, &limits);
    assert!(v.compiled, "{}", v.log);
    assert!(f.compiled, "{}", f.log);
    link(&v, &f, bindings, &limits)
}

fn program(vs: &str, fs: &str) -> Program {
    program_with(vs, fs, &Bindings::new())
}

#[track_caller]
fn links(vs: &str, fs: &str) -> Program {
    let p = program(vs, fs);
    assert!(p.linked, "{}", p.log);
    assert_eq!(p.log, "");
    p
}

/// The log of a failed link, without the NUL.
#[track_caller]
fn fails(vs: &str, fs: &str) -> String {
    fails_with(vs, fs, &Bindings::new())
}

#[track_caller]
fn fails_with(vs: &str, fs: &str, bindings: &Bindings) -> String {
    let p = program_with(vs, fs, bindings);
    assert!(!p.linked, "the link must fail");
    assert!(p.log.ends_with("\n\0"), "{:?}", p.log);
    assert!(p.vertex.is_none() && p.uniforms.is_empty());
    p.log.trim_end_matches('\0').to_owned()
}

#[test]
fn compiled_shaders_only() {
    let limits = Limits::default();
    let v = compile(Stage::Vertex, VS_A, &limits);
    let f = compile(Stage::Fragment, FS_ONE, &limits);
    let bad_v = compile(
        Stage::Vertex,
        "#version 300 es\nvoid main() { x; }",
        &limits,
    );
    let bad_f = compile(
        Stage::Fragment,
        "#version 300 es\nvoid main() { x; }",
        &limits,
    );
    let b = Bindings::new();
    assert_eq!(link(&v, &f, &b, &limits).log, "");
    assert_eq!(
        link(&bad_v, &f, &b, &limits).log,
        "Vertex shader is not compiled.\n\0"
    );
    assert_eq!(
        link(&v, &bad_f, &b, &limits).log,
        "Fragment shader is not compiled.\n\0"
    );
    // Both failed: the vertex sentence only (measured).
    assert_eq!(
        link(&bad_v, &bad_f, &b, &limits).log,
        "Vertex shader is not compiled.\n\0"
    );
    // A fragment shader in the vertex place is not a compiled vertex
    // shader.
    assert!(!link(&f, &f, &b, &limits).linked);
}

#[test]
fn varyings() {
    let out = |decl: &str, write: &str| {
        format!("{VS}in vec4 a;\n{decl}\nvoid main() {{ {write} gl_Position = a; }}\n")
    };
    let used = |decl: &str| format!("{FS}{decl}\nvoid main() {{ o = vec4(v); }}\n");
    let unused = |decl: &str| format!("{FS}{decl}\nvoid main() {{ o = vec4(1.0); }}\n");
    assert_eq!(
        fails(&out("out vec3 v;", "v = a.xyz;"), &used("in vec4 v;")),
        "Types of varying 'v' differ between VERTEX and FRAGMENT shaders.\nFRAGMENT varying v does not match any VERTEX varying\n"
    );
    assert_eq!(
        fails(VS_A, &used("in vec4 v;")),
        "FRAGMENT varying v does not match any VERTEX varying\n"
    );
    links(VS_A, &unused("in vec4 v;"));
    links(&out("out vec4 v;", "v = a;"), FS_ONE);
    // A vertex output that is not written links.
    links(&out("out vec4 v;", ""), &used("in vec4 v;"));
    assert_eq!(
        fails(&out("flat out vec4 v;", "v = a;"), &used("in vec4 v;")),
        "Interpolation types of varying 'v' differ between VERTEX and FRAGMENT shaders.\nFRAGMENT varying v does not match any VERTEX varying\n"
    );
    // Unused pairs that differ fail too (llvmpipe; SwiftShader links).
    assert_eq!(
        fails(&out("flat out vec4 v;", "v = a;"), &unused("in vec4 v;")),
        "Interpolation types of varying 'v' differ between VERTEX and FRAGMENT shaders.\n"
    );
    assert_eq!(
        fails(&out("out vec3 v;", "v = a.xyz;"), &unused("in vec4 v;")),
        "Types of varying 'v' differ between VERTEX and FRAGMENT shaders.\n"
    );
    // smooth is the default; centroid, precision and invariant may differ.
    links(&out("smooth out vec4 v;", "v = a;"), &used("in vec4 v;"));
    links(&out("centroid out vec4 v;", "v = a;"), &used("in vec4 v;"));
    links(
        &out("out highp vec4 v;", "v = a;"),
        &used("in lowp vec4 v;"),
    );
    links(&out("invariant out vec4 v;", "v = a;"), &used("in vec4 v;"));
    assert_eq!(
        fails(
            &out("out float v[2];", "v[0] = a.x; v[1] = a.y;"),
            &format!("{FS}in float v[3];\nvoid main() {{ o = vec4(v[0]); }}\n")
        ),
        "Array sizes of varying 'v' differ between VERTEX and FRAGMENT shaders.\nFRAGMENT varying v does not match any VERTEX varying\n"
    );
    let s_out = "struct S { float x; vec2 y; };\nout S v;";
    links(
        &out(s_out, "v.x = a.x; v.y = a.yz;"),
        &format!(
            "{FS}struct S {{ float x; vec2 y; }};\nin S v;\nvoid main() {{ o = vec4(v.x, v.y, 1.0); }}\n"
        ),
    );
    assert_eq!(
        fails(
            &out(s_out, "v.x = a.x; v.y = a.yz;"),
            &format!(
                "{FS}struct S {{ float x; vec2 z; }};\nin S v;\nvoid main() {{ o = vec4(v.x, v.z, 1.0); }}\n"
            )
        ),
        "Field names of varying 'v' differ between VERTEX and FRAGMENT shaders.\nFRAGMENT varying v does not match any VERTEX varying\n"
    );
    // A vertex input and a fragment uniform may share a name.
    links(
        VS_A,
        &format!("{FS}uniform vec4 a;\nvoid main() {{ o = a; }}\n"),
    );
}

#[test]
fn uniforms() {
    let vs = |decl: &str, use_: &str| {
        format!("{VS}{decl}\nvoid main() {{ gl_Position = vec4({use_}); }}\n")
    };
    let fs = |decl: &str, use_: &str| format!("{FS}{decl}\nvoid main() {{ o = vec4({use_}); }}\n");
    assert_eq!(
        fails(
            &vs("uniform float u;", "u"),
            &fs("uniform vec2 u;", "u, 0.0, 1.0")
        ),
        "Types of uniform 'u' differ between VERTEX and FRAGMENT shaders.\n"
    );
    assert_eq!(
        fails(
            &vs("uniform highp float u;", "u"),
            &fs("uniform mediump float u;", "u")
        ),
        "Precisions of uniform 'u' differ between VERTEX and FRAGMENT shaders.\n"
    );
    // Also when unused: the type (Chromium) and the precision (llvmpipe).
    assert_eq!(
        fails(
            &vs("uniform float u;", "0.0"),
            &fs("uniform vec2 u;", "1.0")
        ),
        "Types of uniform 'u' differ between VERTEX and FRAGMENT shaders.\n"
    );
    assert_eq!(
        fails(
            &vs("uniform highp float u;", "0.0"),
            &fs("uniform mediump float u;", "1.0")
        ),
        "Precisions of uniform 'u' differ between VERTEX and FRAGMENT shaders.\n"
    );
    assert_eq!(
        fails(
            &vs("uniform bool u;", "u ? 1.0 : 0.0"),
            &fs("uniform int u;", "float(u)")
        ),
        "Types of uniform 'u' differ between VERTEX and FRAGMENT shaders.\n"
    );
    assert_eq!(
        fails(
            &vs("uniform float u[2];", "u[0]"),
            &fs("uniform mediump float u[3];", "u[0]")
        ),
        "Array sizes of uniform 'u' differ between VERTEX and FRAGMENT shaders.\n"
    );
    let st = |s: &str| format!("struct {s};\nuniform S u;");
    links(
        &vs(&st("S { mediump float f; vec2 g; }"), "u.f"),
        &fs(&st("S { float f; highp vec2 g; }"), "u.g, 0.0, 1.0"),
    );
    assert_eq!(
        fails(
            &vs(&st("S { float f; }"), "u.f"),
            &fs(&st("S { float f; }"), "u.f")
        ),
        "Precisions of uniform 'u' member 'u.f' differ between VERTEX and FRAGMENT shaders.\n"
    );
    assert_eq!(
        fails(
            &vs(&st("S { float f; }"), "u.f"),
            &fs(&st("S { highp float g; }"), "u.g")
        ),
        "Field names of uniform 'u' differ between VERTEX and FRAGMENT shaders.\n"
    );
    assert_eq!(
        fails(
            &vs("struct S { float f; };\nuniform S u;", "u.f"),
            &fs("struct T { highp float f; };\nuniform T u;", "u.f")
        ),
        "Structure names of uniform 'u' differ between VERTEX and FRAGMENT shaders.\n"
    );
    // The varyings are checked first, and the link stops there.
    let log = fails(
        "#version 300 es\nin vec4 a;\nout vec3 v;\nuniform float u;\nvoid main() { v = a.xyz * u; gl_Position = a; }\n",
        &format!("{FS}in vec4 v;\nuniform vec2 u;\nvoid main() {{ o = v + vec4(u, 0.0, 0.0); }}\n"),
    );
    assert!(log.starts_with("Types of varying 'v'"), "{log}");
    assert!(!log.contains("uniform"), "{log}");
}

#[test]
fn attribute_locations() {
    let mut b = Bindings::new();
    // Declaration order, the unused inputs included: pos 0, m 3 (probe
    // `reflection`).
    let p = links(
        "#version 300 es\nin vec4 pos;\nin vec4 unusedAttr;\nin vec2 deadAttr;\nin mat2 m;\nvoid main() { gl_Position = pos + vec4(m[0], 0.0, 0.0); if (false) { gl_Position += vec4(deadAttr, 0.0, 0.0); } }\n",
        FS_ONE,
    );
    assert_eq!(p.attrib_location("pos"), 0);
    assert_eq!(p.attrib_location("m"), 3);
    assert_eq!(p.attrib_location("unusedAttr"), -1);
    assert_eq!(p.attrib_location("deadAttr"), -1);
    assert_eq!(p.attrib_location("nothing"), -1);
    // layout wins over a binding of the same name (OpenGL ES 3.0.6
    // §2.12.5; measured).
    b.bind(5, "a");
    let p = program_with(
        "#version 300 es\nlayout(location = 2) in vec4 a;\nvoid main() { gl_Position = a; }\n",
        FS_ONE,
        &b,
    );
    assert_eq!(p.attrib_location("a"), 2);
    // Bindings first, then the lowest free locations in declaration order.
    let mut b = Bindings::new();
    b.bind(0, "b");
    b.bind(5, "nothing");
    let p = program_with(
        "#version 300 es\nin vec4 a;\nin vec4 b;\nin vec4 c;\nvoid main() { gl_Position = a + b + c; }\n",
        FS_ONE,
        &b,
    );
    assert_eq!(
        (
            p.attrib_location("a"),
            p.attrib_location("b"),
            p.attrib_location("c")
        ),
        (1, 0, 2)
    );
    // A matrix takes the lowest run of free locations.
    let p = links(
        "#version 300 es\nlayout(location = 1) in vec4 a;\nin mat2 m;\nin vec4 b;\nvoid main() { gl_Position = a + vec4(m[0], 0.0, 0.0) + b; }\n",
        FS_ONE,
    );
    assert_eq!(
        (
            p.attrib_location("a"),
            p.attrib_location("m"),
            p.attrib_location("b")
        ),
        (1, 2, 0)
    );
    // Aliasing, also of an unused input, by layout or by bindings.
    assert_eq!(
        fails(
            "#version 300 es\nlayout(location = 1) in vec4 a;\nlayout(location = 1) in vec4 b;\nvoid main() { gl_Position = a; }\n",
            FS_ONE
        ),
        "Attribute 'b' aliases attribute 'a' at location 1\n"
    );
    let mut b = Bindings::new();
    b.bind(3, "a");
    b.bind(3, "b");
    assert_eq!(
        fails_with(
            "#version 300 es\nin vec4 a;\nin vec4 b;\nvoid main() { gl_Position = a; }\n",
            FS_ONE,
            &b
        ),
        "Attribute 'b' aliases attribute 'a' at location 3\n"
    );
    let mut b = Bindings::new();
    b.bind(3, "m");
    b.bind(4, "b");
    assert_eq!(
        fails_with(
            "#version 300 es\nin mat2 m;\nin vec4 b;\nvoid main() { gl_Position = vec4(m[1], 0.0, 0.0) + b; }\n",
            FS_ONE,
            &b
        ),
        "Attribute 'b' aliases attribute 'm' at location 4\n"
    );
    // A later binding of a name replaces the earlier one.
    let mut b = Bindings::new();
    b.bind(3, "a");
    b.bind(4, "a");
    assert_eq!(b.get("a"), Some(4));
}

#[test]
fn attribute_counting() {
    let attrs = |n: usize, used: usize| {
        let decls = joined(0..n, |i| format!("in vec4 a{i};"));
        let sum = joined(0..used, |i| format!(" + a{i}"));
        format!("{VS}{decls}\nvoid main() {{ gl_Position = vec4(0.0){sum}; }}\n")
    };
    links(&attrs(16, 16), FS_ONE);
    assert_eq!(fails(&attrs(17, 17), FS_ONE), "Too many attributes (a16)\n");
    // Every declared input takes a location, used or not (measured).
    assert_eq!(fails(&attrs(17, 16), FS_ONE), "Too many attributes (a16)\n");
    let mat = |loc: u32, used: bool| {
        format!(
            "{VS}layout(location = {loc}) in mat4 m;\nvoid main() {{ gl_Position = {}; }}\n",
            if used { "m[0]" } else { "vec4(0.0)" }
        )
    };
    assert_eq!(links(&mat(12, true), FS_ONE).attrib_location("m"), 12);
    assert_eq!(
        fails(&mat(14, true), FS_ONE),
        "Attribute (m) at location 14 is too big to fit\n"
    );
    assert_eq!(
        fails(&mat(14, false), FS_ONE),
        "Attribute (m) at location 14 is too big to fit\n"
    );
    let mut b = Bindings::new();
    b.bind(14, "m");
    assert_eq!(
        fails_with(
            "#version 300 es\nin mat4 m;\nvoid main() { gl_Position = m[0]; }\n",
            FS_ONE,
            &b
        ),
        "Attribute (m) at location 14 is too big to fit\n"
    );
    let fifteen = joined(0..15, |i| format!("in vec4 a{i};"));
    assert_eq!(
        fails(
            &format!(
                "{VS}{fifteen}in mat2 m;\nvoid main() {{ gl_Position = vec4(m[0], 0.0, 0.0); }}\n"
            ),
            FS_ONE
        ),
        "Too many attributes (m)\n"
    );
}

#[test]
fn uniform_and_sampler_counting() {
    let vs_u = |n: usize, used: bool| {
        let read = if used {
            format!("u[0] + u[{}]", n - 1)
        } else {
            "vec4(0.0)".to_owned()
        };
        format!("{VS}uniform vec4 u[{n}];\nvoid main() {{ gl_Position = {read}; }}\n")
    };
    links(&vs_u(1024, true), FS_ONE);
    assert_eq!(
        fails(&vs_u(1025, true), FS_ONE),
        "VERTEX shader uniforms count exceeds MAX_VERTEX_UNIFORM_VECTORS(1024)\n"
    );
    links(&vs_u(1025, false), FS_ONE);
    assert_eq!(
        fails(
            &format!("{VS}uniform mat4 u[257];\nvoid main() {{ gl_Position = u[0][0]; }}\n"),
            FS_ONE
        ),
        "VERTEX shader uniforms count exceeds MAX_VERTEX_UNIFORM_VECTORS(1024)\n"
    );
    // 1,024 vec4 and one float do not fit (llvmpipe, measured).
    assert!(
        fails(
            &format!("{VS}uniform vec4 u[1024];uniform float f;\nvoid main() {{ gl_Position = u[0] + vec4(f); }}\n"),
            FS_ONE
        )
        .contains("VERTEX shader uniforms count")
    );
    assert_eq!(
        fails(
            VS_A,
            &format!("{FS}uniform vec4 u[1025];\nvoid main() {{ o = u[0] + u[1024]; }}\n")
        ),
        "FRAGMENT shader uniforms count exceeds MAX_FRAGMENT_UNIFORM_VECTORS(1024)\n"
    );
    let samplers = |n: usize, used: usize| {
        let decls = joined(0..n, |i| format!("uniform sampler2D s{i};"));
        let reads = joined(0..used, |i| format!(" + texture(s{i}, vec2(0.0))"));
        (decls, reads)
    };
    let (d, r) = samplers(32, 32);
    links(
        VS_A,
        &format!("{FS}{d}\nvoid main() {{ o = vec4(0.0){r}; }}\n"),
    );
    let (d, r) = samplers(33, 33);
    assert_eq!(
        fails(
            VS_A,
            &format!("{FS}{d}\nvoid main() {{ o = vec4(0.0){r}; }}\n")
        ),
        "FRAGMENT shader texture image units count exceeds MAX_TEXTURE_IMAGE_UNITS(32)\n"
    );
    let (d, r) = samplers(33, 32);
    links(
        VS_A,
        &format!("{FS}{d}\nvoid main() {{ o = vec4(0.0){r}; }}\n"),
    );
    let (d, r) = samplers(33, 33);
    assert_eq!(
        fails(
            &format!("{VS}{d}\nvoid main() {{ gl_Position = vec4(0.0){r}; }}\n"),
            FS_ONE
        ),
        "VERTEX shader texture image units count exceeds MAX_VERTEX_TEXTURE_IMAGE_UNITS(32)\n"
    );
    assert_eq!(
        fails(
            VS_A,
            &format!(
                "{FS}uniform sampler2D s[33];\nvoid main() {{ o = texture(s[0], vec2(0.0)); }}\n"
            )
        ),
        "FRAGMENT shader texture image units count exceeds MAX_TEXTURE_IMAGE_UNITS(32)\n"
    );
}

#[test]
fn varying_counting() {
    let pair = |n: usize, fs_used: usize, kind: &str, extra: &str| {
        let outs = joined(0..n, |i| format!("out {kind} v{i};"));
        let writes = joined(0..n, |i| format!(" v{i} = {kind}(1.0);"));
        let ins = joined(0..n, |i| format!("in {kind} v{i};"));
        let x = if kind == "float" { "" } else { ".x" };
        let reads = joined(0..fs_used, |i| format!(" + float(v{i}{x})"));
        (
            format!("{VS}{outs}\nvoid main() {{ gl_Position = vec4(0.0);{writes} }}\n"),
            format!("{FS}{ins}\nvoid main() {{ o = vec4(0.0{reads}{extra}); }}\n"),
        )
    };
    let (v, f) = pair(31, 31, "vec4", "");
    links(&v, &f);
    // 31 rows, as SwiftShader (llvmpipe links 32).
    let (v, f) = pair(32, 32, "vec4", "");
    assert_eq!(fails(&v, &f), "Could not pack varying v31\n");
    // Only the fragment shader's statically used inputs count.
    let (v, f) = pair(32, 1, "vec4", "");
    links(&v, &f);
    let (v, f) = pair(31, 31, "vec4", " + gl_FragCoord.x");
    assert_eq!(fails(&v, &f), "Could not pack varying gl_FragCoord\n");
    let (v, f) = pair(31, 31, "vec4", " + gl_PointCoord.x");
    assert_eq!(fails(&v, &f), "Could not pack varying gl_PointCoord\n");
    let (v, f) = pair(124, 124, "float", "");
    links(&v, &f);
    let (v, f) = pair(125, 125, "float", "");
    assert_eq!(fails(&v, &f), "Could not pack varying v124\n");
}

/// The reflection of probe `reflection` (both renderers agree on these
/// answers, except where swb follows `SwiftShader`).
#[test]
fn reflection() {
    let vs = "#version 300 es\nin vec4 pos;\nin vec4 unusedAttr;\nin vec2 deadAttr;\nin mat2 m;\nuniform mat4 mvp;\nuniform float unusedU;\nuniform float deadU;\nuniform vec3 arr[3];\nuniform float partial[4];\nstruct S { float f; vec2 g[2]; };\nuniform S st;\nout vec4 v;\nvoid main() {\n  gl_Position = mvp * pos + vec4(m[0], 0.0, 0.0);\n  if (false) { gl_Position += vec4(deadU) + vec4(deadAttr, 0.0, 0.0); }\n  v = vec4(arr[1], partial[2]) + vec4(st.g[1], st.f, 0.0);\n}\n";
    let fs = "#version 300 es\nprecision mediump float;\nout vec4 o;\nuniform sampler2D tex;\nuniform highp int mode;\nuniform bool flag;\nin vec4 v;\nvoid main() { o = v + texture(tex, v.xy) * float(mode) * (flag ? 1.0 : 0.0); }\n";
    let p = links(vs, fs);
    let uniforms: Vec<(&str, u32, u32)> = p
        .uniforms
        .iter()
        .map(|u| (u.name.as_str(), u.size, u.ty))
        .collect();
    // swb's order: the vertex shader's in declaration order, then the
    // fragment shader's.
    assert_eq!(
        uniforms,
        [
            ("mvp", 1, 35676),
            ("arr[0]", 3, 35665),
            ("partial[0]", 4, 5126),
            ("st.f", 1, 5126),
            ("st.g[0]", 2, 35664),
            ("tex", 1, 35678),
            ("mode", 1, 5124),
            ("flag", 1, 35670),
        ]
    );
    let attributes: Vec<(&str, u32, Option<u32>)> = p
        .attributes
        .iter()
        .map(|a| (a.name.as_str(), a.ty, a.location))
        .collect();
    assert_eq!(attributes, [("pos", 35666, Some(0)), ("m", 35674, Some(3))]);
    for (name, found) in [
        ("mvp", true),
        ("unusedU", false),
        ("deadU", false),
        ("arr", true),
        ("arr[0]", true),
        ("arr[2]", true),
        ("arr[3]", false),
        ("partial", true),
        ("partial[0]", true),
        ("partial[3]", true),
        ("st.f", true),
        ("st.g", true),
        ("st.g[1]", true),
        ("tex", true),
        ("mode", true),
        ("flag", true),
        ("nothing", false),
        ("arr [1]", false),
    ] {
        assert_eq!(p.uniform_location(name).is_some(), found, "{name}");
    }
    let (i, element) = p.uniform_location("arr[2]").expect("arr[2]");
    assert_eq!((p.uniforms[i].name.as_str(), element), ("arr[0]", 2));
    assert_eq!(p.uniforms[i].emitted_element(element), "_uarr[2]");
    let (i, _) = p.uniform_location("st.g[1]").expect("st.g[1]");
    assert_eq!(p.uniforms[i].emitted_element(1), "_ust._ug[1]");
}

#[test]
fn reflection_names() {
    let p = links(
        VS_A,
        &format!("{FS}uniform vec4 arr[3];\nvoid main() {{ o = arr[2]; }}\n"),
    );
    for (name, found) in [
        ("arr", true),
        ("arr[1]", true),
        ("arr[01]", true),
        ("arr[+1]", false),
        ("arr[ 1]", false),
        ("arr[1] ", false),
        ("arr[-1]", false),
        ("arr[0][0]", false),
        ("arr[99999999999]", false),
    ] {
        assert_eq!(p.uniform_location(name).is_some(), found, "{name}");
    }
    // Arrays of structs: an entry per element and member.
    let p = links(
        VS_A,
        &format!(
            "{FS}struct S {{ float f; vec2 g[2]; }};\nuniform S s[2];\nvoid main() {{ o = vec4(s[1].g[1], s[0].f, 1.0); }}\n"
        ),
    );
    let names: Vec<&str> = p.uniforms.iter().map(|u| u.name.as_str()).collect();
    assert_eq!(names, ["s[0].f", "s[0].g[0]", "s[1].f", "s[1].g[0]"]);
    for (name, found) in [
        ("s", false),
        ("s[0]", false),
        ("s[1].f", true),
        ("s[1].g", true),
        ("s[1].g[1]", true),
        ("s[1].g[2]", false),
        ("s[2].f", false),
        ("s.f", false),
    ] {
        assert_eq!(p.uniform_location(name).is_some(), found, "{name}");
    }
    let (i, _) = p.uniform_location("s[1].g[1]").expect("an entry");
    assert_eq!(p.uniforms[i].emitted_element(1), "_us[1]._ug[1]");
    // Nested structs and samplers in structs.
    let p = links(
        VS_A,
        &format!(
            "{FS}struct A {{ float x; }};\nstruct B {{ A a; A b[2]; }};\nuniform B u;\nvoid main() {{ o = vec4(u.a.x + u.b[1].x); }}\n"
        ),
    );
    let names: Vec<&str> = p.uniforms.iter().map(|u| u.name.as_str()).collect();
    assert_eq!(names, ["u.a.x", "u.b[0].x", "u.b[1].x"]);
    assert!(p.uniform_location("u.b[1]").is_none() && p.uniform_location("u.a").is_none());
    let p = links(
        VS_A,
        &format!(
            "{FS}struct S {{ sampler2D t; float f; }};\nuniform S s;\nvoid main() {{ o = texture(s.t, vec2(s.f)); }}\n"
        ),
    );
    let types: Vec<(&str, u32)> = p.uniforms.iter().map(|u| (u.name.as_str(), u.ty)).collect();
    assert_eq!(types, [("s.t", 35678), ("s.f", 5126)]);
    // A struct uniform is active as a whole.
    let p = links(
        VS_A,
        &format!(
            "{FS}struct S {{ float f; vec2 g; }};\nuniform S st;\nvoid main() {{ o = vec4(st.f); }}\n"
        ),
    );
    assert!(p.uniform_location("st.g").is_some());
}

#[test]
fn reflection_types_and_builtins() {
    let p = links(
        VS_A,
        &format!(
            "{FS}uniform bvec3 b;\nuniform uvec2 u;\nuniform mat2x3 m;\nuniform mat4x3 n;\nuniform ivec4 i;\nuniform highp usampler3D t;\nuniform highp isampler2DArray q;\nuniform mediump samplerCubeShadow c;\nuniform mediump sampler2DArrayShadow d;\n\
             void main() {{ o = vec4(b.x ? 1.0 : 0.0, float(u.y), m[1].z + n[3].x, float(i.w)) + vec4(texture(t, vec3(0.0)) + uvec4(texture(q, vec3(0.0)))) + vec4(texture(c, vec4(0.0)) + texture(d, vec4(0.0))); }}\n"
        ),
    );
    let mut types: Vec<(&str, u32)> = p.uniforms.iter().map(|u| (u.name.as_str(), u.ty)).collect();
    types.sort_unstable();
    assert_eq!(
        types,
        [
            ("b", 35672),
            ("c", 36293),
            ("d", 36292),
            ("i", 35669),
            ("m", 35685),
            ("n", 35690),
            ("q", 36303),
            ("t", 36307),
            ("u", 36294),
        ]
    );
    let p = links(
        "#version 300 es\nin ivec3 i;\nin uvec2 u;\nin mat3x2 m;\nin float f;\nvoid main() { gl_Position = vec4(float(i.x + int(u.y)) + m[2].x + f + float(gl_VertexID + gl_InstanceID)); }\n",
        FS_ONE,
    );
    let attributes: Vec<(&str, u32, i32)> = p
        .attributes
        .iter()
        .map(|a| (a.name.as_str(), a.ty, p.attrib_location(&a.name)))
        .collect();
    assert_eq!(
        attributes,
        [
            ("i", 35668, 0),
            ("u", 36294, 1),
            ("m", 35687, 2),
            ("f", 5126, 5),
            ("gl_VertexID", 5124, -1),
            ("gl_InstanceID", 5124, -1),
        ]
    );
    // Not active: length() only, a dead ?: operand, an uncalled function.
    for body in [
        "uniform float u[4];\nvoid main() { o = vec4(float(u.length())); }",
        "uniform float u;\nvoid main() { o = vec4(false ? u : 1.0); }",
        "uniform float u;\nfloat f() { return u; }\nvoid main() { o = vec4(1.0); }",
    ] {
        let p = links(VS_A, &format!("{FS}{body}\n"));
        assert!(p.uniforms.is_empty(), "{body}");
    }
}

#[test]
fn fragment_outputs() {
    let p = links(
        VS_A,
        "#version 300 es\nprecision mediump float;\nlayout(location = 1) out vec4 o[2];\nvoid main() { o[0] = vec4(1.0); o[1] = vec4(0.0); }\n",
    );
    for (name, location) in [("o", 1), ("o[0]", 1), ("o[1]", 2), ("o[2]", -1), ("p", -1)] {
        assert_eq!(p.frag_data_location(name), location, "{name}");
    }
    let p = links(
        VS_A,
        "#version 300 es\nprecision mediump float;\nlayout(location = 0) out vec4 o;\nlayout(location = 1) out vec4 p;\nvoid main() { o = vec4(1.0); }\n",
    );
    assert_eq!(
        (p.frag_data_location("o"), p.frag_data_location("p")),
        (0, -1)
    );
}

/// `getUniformIndices` names: an entry's name, and an array's without
/// `[0]`; no other element and no struct.
#[test]
fn uniform_indices() {
    let p = links(
        VS_A,
        &format!(
            "{FS}uniform float a;\nuniform vec4 b[3];\nstruct S {{ float f; }};\nuniform S s;\nvoid main() {{ o = vec4(a) + b[2] + vec4(s.f); }}\n"
        ),
    );
    let index = |name: &str| p.uniform_index(name).map(|i| p.uniforms[i].name.clone());
    assert_eq!(index("a").as_deref(), Some("a"));
    assert_eq!(index("b").as_deref(), Some("b[0]"));
    assert_eq!(index("b[0]").as_deref(), Some("b[0]"));
    assert_eq!(index("s.f").as_deref(), Some("s.f"));
    for name in ["b[1]", "a[0]", "s", "", "nope"] {
        assert_eq!(index(name), None, "{name}");
    }
}

/// `gl_DepthRange` is listed with its three members when a shader uses one,
/// once for both shaders, and has no location (Chrome 159; the Khronos page
/// `biuDepthRange_001_to_002.html`).
#[test]
fn the_built_in_depth_range() {
    let vs =
        "#version 300 es\nuniform vec4 u;\nvoid main() { gl_Position = u * gl_DepthRange.near; }\n";
    let fs = |value: &str| {
        format!("{FS}uniform float z;\nvoid main() {{ o = vec4({value}, 0.0, z, 1.0); }}\n")
    };
    let names = |p: &Program| -> Vec<(String, u32, bool)> {
        let uniforms = p.uniforms.iter();
        uniforms
            .map(|u| (u.name.clone(), u.ty, u.has_location()))
            .collect()
    };
    let range = ["near", "far", "diff"].map(|m| (format!("gl_DepthRange.{m}"), 0x1406, false));
    let (u, z) = (
        ("u".to_owned(), 0x8B52, true),
        ("z".to_owned(), 0x1406, true),
    );
    let both = links(vs, &fs("gl_DepthRange.far"));
    let [near, far, diff] = range.clone();
    assert_eq!(names(&both), [u, near, far, diff, z.clone()]);
    assert!(both.uniform_index("gl_DepthRange.near").is_some());
    assert_eq!(both.uniform_location("gl_DepthRange.near"), None);
    assert!(both.uniform_location("z").is_some());
    let [near, far, diff] = range;
    let fragment = links(VS_A, &fs("gl_DepthRange.diff"));
    assert_eq!(names(&fragment), [z.clone(), near, far, diff]);
    assert_eq!(names(&links(VS_A, &fs("1.0"))), [z]);
}

/// The outputs keep their element types (M23 step 5b3: the draws check
/// them against the color buffers); an output that is never written is
/// not active.
#[test]
fn fragment_output_types() {
    let p = links(
        VS_A,
        "#version 300 es\nprecision mediump float;\nlayout(location = 0) out vec4 a;\nlayout(location = 1) out highp ivec2 b[2];\nlayout(location = 3) out highp uint c;\nlayout(location = 4) out vec4 d;\nvoid main() { a = vec4(1.0); b[1] = ivec2(1); c = 2u; }\n",
    );
    let outputs: Vec<(&str, u32, u32, Option<u32>)> = p
        .outputs
        .iter()
        .map(|o| (o.name.as_str(), o.ty, o.location, o.size))
        .collect();
    assert_eq!(
        outputs,
        [
            ("a", 0x8B52, 0, None),
            ("b", 0x8B53, 1, Some(2)),
            ("c", 0x1405, 3, None),
        ]
    );
}

#[test]
fn interface_maps_and_long_names() {
    let long = "x".repeat(1024);
    let p = links(
        &format!(
            "{VS}in vec4 a;\nout vec4 {long};\nuniform float u;\nvoid main() {{ {long} = a * u; gl_Position = a; }}\n"
        ),
        &format!("{FS}in vec4 {long};\nvoid main() {{ o = {long}; }}\n"),
    );
    let v = p.vertex.as_ref().expect("vertex text");
    let f = p.fragment.as_ref().expect("fragment text");
    let hashed = emit::interface_name(&long);
    assert!(hashed.starts_with("_h") && hashed.len() == 18);
    assert!(!v.text.contains(&long) && v.text.contains(&hashed) && f.text.contains(&hashed));
    let kinds: Vec<(&str, &str, crate::InterfaceKind, Option<u32>, bool)> = v
        .interface
        .iter()
        .map(|x| {
            (
                x.name.as_str(),
                x.emitted.as_str(),
                x.kind,
                x.location,
                x.used,
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("a", "_a0", crate::InterfaceKind::Input, Some(0), true),
            (
                long.as_str(),
                hashed.as_str(),
                crate::InterfaceKind::Output,
                None,
                true
            ),
            ("u", "_uu", crate::InterfaceKind::Uniform, None, true),
        ]
    );
    // The fragment shader's output first (declared first), then its input.
    assert_eq!(f.interface[0].location, Some(0));
    assert_eq!(f.interface[0].emitted, "_o0");
    assert_eq!(f.interface[1].emitted, hashed);
    // 1,000 characters keep the `_u` form.
    assert_eq!(emit::interface_name(&"y".repeat(1000)).len(), 1002);
}
