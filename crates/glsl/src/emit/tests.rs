//! Tests of the emitter: each transform, the renaming, the parentheses,
//! and the round trip (the emitted text checks again, with the same
//! reflection up to the renaming).

use crate::{Bindings, Limits, Program, Shader, Stage, compile, link};

const VS: &str = "#version 300 es\n";
const FS: &str = "#version 300 es\nprecision mediump float;\nout vec4 o;\n";
const FS_ONE: &str =
    "#version 300 es\nprecision mediump float;\nout vec4 o;\nvoid main() { o = vec4(1.0); }\n";
const VS_A: &str = "#version 300 es\nin vec4 a;\nvoid main() { gl_Position = a; }\n";

fn shader(stage: Stage, src: &str) -> Shader {
    let s = compile(stage, src, &Limits::default());
    assert!(s.compiled, "{}", s.log);
    s
}

/// The emitted text of one shader; it compiles again.
#[track_caller]
fn emitted(stage: Stage, src: &str) -> String {
    let s = shader(stage, src);
    let e = crate::emit(&s, &Limits::default()).expect("emitted");
    let again = compile(stage, &e.text, &Limits::default());
    assert!(again.compiled, "{}\n{}", again.log, e.text);
    assert_eq!(again.log, "", "{}", e.text);
    e.text
}

fn fs(body: &str) -> String {
    emitted(Stage::Fragment, &format!("{FS}{body}\n"))
}

fn vs(body: &str) -> String {
    emitted(Stage::Vertex, &format!("{VS}{body}\n"))
}

#[track_caller]
fn has(text: &str, part: &str) {
    assert!(text.contains(part), "{part:?} is not in\n{text}");
}

#[track_caller]
fn lacks(text: &str, part: &str) {
    assert!(!text.contains(part), "{part:?} is in\n{text}");
}

#[test]
fn header_names_and_precision() {
    let t = fs(
        "#define TWICE(x) ((x) * 2.0)\n#pragma optimize(off)\n#line 40\nuniform float buffer;\nfloat shared_ = 1.0;\nfloat helper(float precise) { return TWICE(precise); }\nvoid main() { float packed = helper(buffer); o = vec4(packed + shared_); }",
    );
    assert!(
        t.starts_with("#version 300 es\nprecision mediump float;\n"),
        "{t}"
    );
    assert_eq!(t.matches('#').count(), 1, "{t}");
    // Every user name is renamed; built-ins keep theirs.
    for page in [" buffer", "shared_", "helper", "precise", "packed", "TWICE"] {
        lacks(&t, page);
    }
    has(&t, "uniform mediump float _ubuffer;");
    has(&t, "mediump float _l2 = 1.0;");
    has(&t, "mediump float _f0(mediump float _l3)");
    has(&t, "return _l3 * 2.0;");
    has(&t, "layout(location = 0) out mediump vec4 _o0;");
    has(&t, "void main() {");
    // The same tree gives the same text.
    assert_eq!(
        t,
        fs(
            "#define TWICE(x) ((x) * 2.0)\n#pragma optimize(off)\n#line 40\nuniform float buffer;\nfloat shared_ = 1.0;\nfloat helper(float precise) { return TWICE(precise); }\nvoid main() { float packed = helper(buffer); o = vec4(packed + shared_); }"
        )
    );
}

#[test]
fn parentheses_by_precedence() {
    let t = fs(
        "uniform float a, b, c;\nuniform int i, j;\nuniform bool p, q;\nfloat f(float x, float y) { return x + y; }\nvoid main() {\n float c2;\n float r = (a + b) * c + a - (b - c) - -(-a);\n int k = (i << 2) + (j & 3) | i ^ (j | 1);\n bool m = (p || q) && !(p && q);\n float s = p ? (q ? a : b) : (c2 = a, b);\n s += f((a, b), c);\n o = vec4(r + s + float(k) + (m ? 1.0 : 0.0));\n}",
    );
    has(&t, "(_ua + _ub) * _uc + _ua - (_ub - _uc) - -(-_ua)");
    has(&t, "(_ui << 2) + (_uj & 3) | _ui ^ (_uj | 1)");
    has(&t, "(_up || _uq) && !(_up && _uq)");
    has(&t, "_up ? (_uq ? _ua : _ub) : (_l10 = _ua, _ub)");
    has(&t, "_f0((_ua, _ub), _uc)");
    // A left-deep chain of 10,000 operators needs no parentheses and no
    // recursion.
    let sum = vec!["a"; 10_000].join(" + ");
    let t = fs(&format!(
        "uniform float a;\nvoid main() {{ o = vec4({sum}); }}"
    ));
    has(&t, &vec!["_ua"; 10_000].join(" + "));
}

#[test]
fn dynamic_indices_are_clamped() {
    let t = fs(
        "uniform int i;\nuniform uint u;\nuniform float arr[3];\nuniform mat3x2 m;\nvoid main() {\n vec4 v = vec4(1.0);\n int k = i;\n float x = arr[i] + arr[u] + v[i] + m[i].y + arr[2] + v[k++];\n const int c = 1;\n x += arr[c + 1];\n o = vec4(x);\n}",
    );
    has(&t, "_uarr[clamp(_ui, 0, 2)]");
    has(&t, "_uarr[min(_uu, 2u)]");
    has(&t, "[clamp(_ui, 0, 3)]");
    has(&t, "_um[clamp(_ui, 0, 2)].y");
    has(&t, "_uarr[2]");
    // The index is evaluated once.
    assert_eq!(t.matches("++").count(), 1, "{t}");
    has(&t, "_l5[clamp(_l6++, 0, 3)]");
    // A bare literal is not clamped; a constant expression is.
    has(&t, "_uarr[clamp(_l8 + 1, 0, 2)]");
    // l-values too.
    let t = fs("uniform int i;\nvoid main() { float a[4]; a[i] = 1.0; o = vec4(a[i]); }");
    has(&t, "[clamp(_ui, 0, 3)] = 1.0");
}

#[test]
fn zero_values() {
    let t = fs(
        "struct S { float f; int g[2]; };\nfloat gx;\nfloat garr[2];\nS gs;\nvoid main() {\n float x; int n; bvec2 b; mat2x3 m; float arr[3]; S s;\n for (int i; i < 2; ++i) {}\n o = vec4(x + float(n) + gx + garr[1] + float(gs.g[0]) + arr[0] + s.f + m[0].x + (b.x ? 1.0 : 0.0));\n}",
    );
    has(&t, "mediump float _l1 = 0.0;");
    has(&t, "mediump float _l4 = 0.0;");
    has(&t, "mediump int _l5 = 0;");
    has(&t, "bvec2 _l6 = bvec2(false);");
    has(&t, "mediump mat2x3 _l7 = mat2x3(0.0);");
    has(&t, "for (mediump int _l10 = 0; ");
    // Arrays and structs through helpers: in main for globals (not a
    // constant expression), at the declaration for locals.
    has(&t, "mediump float _l2[2];");
    has(&t, "_l2 = _z0();");
    has(&t, "_l3 = _z2();");
    has(&t, "mediump float _l8[3] = _z3();");
    has(&t, "_t0 _l9 = _z2();");
    has(&t, "highp float[2] _z0() {");
    has(
        &t,
        "_t0 _z2() { _t0 _r; _r._uf = 0.0; _r._ug = _z1(); return _r; }",
    );
    // Uniforms and inputs get no value.
    let t = vs("uniform float u[2];\nin vec4 p;\nvoid main() { gl_Position = p * u[1]; }");
    has(&t, "uniform highp float _uu[2];");
    has(&t, "layout(location = 0) in highp vec4 _a0;");
}

#[test]
fn outputs_at_the_start_of_main() {
    let t = vs(
        "in vec4 p;\nout vec4 v;\nout float unused;\nflat out int k[2];\nvoid main() { v = p; k[0] = 1; gl_Position = p; }",
    );
    has(
        &t,
        "void main() {\n  gl_Position = vec4(0.0);\n  _uv = vec4(0.0);\n  _uunused = 0.0;\n  _uk = _z0();\n",
    );
    has(&t, "_uunused = 0.0;");
    has(&t, "flat out highp int _uk[2];");
    let t = emitted(
        Stage::Fragment,
        "#version 300 es\nprecision mediump float;\nlayout(location = 0) out vec4 c[2];\nuniform bool b;\nvoid main() { c[0] = vec4(1.0); if (b) gl_FragDepth = 0.5; }\n",
    );
    has(
        &t,
        "void main() {\n  _o0[0] = vec4(0.0);\n  _o0[1] = vec4(0.0);\n  gl_FragDepth = 0.0;\n",
    );
    let t = fs("void main() { o = vec4(1.0); }");
    lacks(&t, "gl_FragDepth");
    lacks(&t, "gl_Position");
}

#[test]
fn return_at_the_end() {
    let t = fs(
        "struct S { float x; };\nfloat f(float a) { if (a > 0.0) return 1.0; }\nS g() { S s; s.x = 1.0; return s; }\nfloat[2] h() { return float[2](1.0, 2.0); }\nvoid v() {}\nvoid main() { o = vec4(f(1.0) + g().x + h()[1]); v(); }",
    );
    has(&t, "return 1.0;\n  }\n  return 0.0;\n}");
    has(&t, "return _l2;\n  return _z0();\n}");
    has(&t, "mediump float[2] _f2() {");
    has(&t, "return float[2](1.0, 2.0);\n  return _z1();\n}");
    has(&t, "void _f3() {\n}");
}

#[test]
fn texel_fetches() {
    let t = fs(
        "uniform highp isampler2DArray s;\nuniform sampler2D t;\nuniform highp usampler3D u;\nuniform int i;\nvoid main() { o = vec4(texelFetch(s, ivec3(i), 0)) + texelFetch(t, ivec2(i), 1) + texelFetchOffset(t, ivec2(i), 0, ivec2(1, -1)) + vec4(texelFetchOffset(s, ivec3(i), 0, ivec2(2))) + vec4(texelFetch(u, ivec3(0), i)); }",
    );
    has(
        &t,
        "highp ivec4 _x0(highp isampler2DArray _s, highp ivec3 _p, highp int _q)",
    );
    has(
        &t,
        "highp vec4 _x1(lowp sampler2D _s, highp ivec2 _p, highp int _q)",
    );
    has(
        &t,
        "highp uvec4 _x2(highp usampler3D _s, highp ivec3 _p, highp int _q)",
    );
    has(&t, "return uvec4(0u);");
    has(&t, "_x0(_us, ivec3(_ui), 0)");
    has(&t, "_x1(_ut, ivec2(_ui) + ivec2(1, -1), 0)");
    has(&t, "_x0(_us, ivec3(_ui) + ivec3(ivec2(2), 0), 0)");
    // The helpers call texelFetch; the page's calls do not.
    assert_eq!(t.matches("texelFetch(").count(), 3, "{t}");
    lacks(&t, "texelFetchOffset");
}

#[test]
fn invariant_on_the_declaration() {
    let t = vs(
        "in vec4 p;\nout vec4 v;\nout vec4 w;\ninvariant v;\ninvariant gl_Position;\nvoid main() { v = p; w = p; gl_Position = p; }",
    );
    has(&t, "#version 300 es\ninvariant gl_Position;\n");
    has(&t, "invariant out highp vec4 _uv;");
    has(&t, "\nout highp vec4 _uw;");
    assert_eq!(t.matches("invariant").count(), 2, "{t}");
    let t = vs(
        "#pragma STDGL invariant(all)\nin vec4 p;\nout vec4 v;\nvoid main() { v = p; gl_Position = p; }",
    );
    has(&t, "invariant gl_Position;");
    has(&t, "invariant out highp vec4 _uv;");
    lacks(&t, "pragma");
    // A fragment output keeps its location, without `invariant`.
    let t = emitted(
        Stage::Fragment,
        "#version 300 es\nprecision mediump float;\ninvariant out vec4 o;\nvoid main() { o = vec4(1.0); }\n",
    );
    lacks(&t, "invariant");
}

#[test]
fn structs_and_statements() {
    let t = fs(
        "uniform int n;\nstruct G { vec2 a; };\nuniform G g;\nvoid main() {\n struct L { float x; G y[2]; };\n L l;\n float acc = 0.0;\n for (int i = 0, j = 1; i < n; ++i) { acc += float(j); }\n int k = 0;\n while (k < 3) k++;\n do { k--; } while (k > 0);\n switch (n) { case 0: acc += 1.0; break; case 1: case 2: { acc -= 1.0; } default: int; }\n if (n > 0) if (n > 1) acc = 2.0; else acc = 3.0;\n bool c;\n while (bool d = acc > 1.0) { acc -= 1.0; }\n o = vec4(acc + l.x + l.y[1].a.x + g.a.y);\n}",
    );
    // Struct definitions at the top, the interface struct with `_u`.
    has(
        &t,
        "struct _uG { mediump vec2 _ua; };\nstruct _t1 { mediump float _ux; _uG _uy[2]; };\n",
    );
    has(&t, "uniform _uG _ug;");
    has(&t, "for (mediump int _l5 = 0, _l6 = 1; _l5 < _un; ++_l5)");
    has(&t, "while (_l7 < 3)\n  {\n    _l7++;\n  }");
    has(&t, "do\n  {\n    _l7--;\n  }\n  while (_l7 > 0);");
    has(&t, "case 1:\n    case 2:\n");
    has(&t, "default:\n    int;\n");
    // The `else` stays with the inner `if`.
    has(
        &t,
        "if (_un > 0)\n  {\n    if (_un > 1)\n    {\n      _l4 = 2.0;\n    }\n    else\n    {\n      _l4 = 3.0;\n    }\n  }",
    );
    has(&t, "while (bool _l9 = _l4 > 1.0)");
    has(&t, "_l3._uy[1]._ua.x");
}

#[test]
fn literals() {
    let t = fs(
        "void main() { int i = 3000000000; uint u = 0xffffffffu; float f = 1e-7 + 3.4e38 + 0.1 + 1e50; o = vec4(float(i) + float(u) + f); }",
    );
    has(&t, "mediump int _l1 = 0xb2d05e00;");
    has(&t, "4294967295u");
    has(&t, "1e-7 + 3.4e38 + 0.1 + uintBitsToFloat(0x7f800000u)");
}

#[test]
fn the_size_stays_linear() {
    // 2,000 nested blocks would be deep indentation: it is capped.
    let blocks = format!("{}o = vec4(1.0);{}", "{".repeat(200), "}".repeat(200));
    let src = format!("{FS}void main() {{ {blocks} }}\n");
    let t = emitted(Stage::Fragment, &src);
    assert!(t.len() < 20 * src.len(), "{} for {}", t.len(), src.len());
    // A long uniform array: no constructor of its size.
    let t =
        fs("float big[65536];\nvoid main() { float local[65536]; o = vec4(big[1] + local[2]); }");
    assert!(t.len() < 2_000, "{t}");
}

// ----- The round trip -----

fn linked(vs: &str, fs: &str) -> Program {
    let limits = Limits::default();
    let v = shader(Stage::Vertex, vs);
    let f = shader(Stage::Fragment, fs);
    let p = link(&v, &f, &Bindings::new(), &limits);
    assert!(p.linked, "{}", p.log);
    p
}

/// Links a program, then its emitted text again: the second program has
/// the reflection of the first, with the emitted names.
#[track_caller]
fn round_trip(vs: &str, fs: &str) {
    let first = linked(vs, fs);
    let v = first.vertex.as_ref().expect("vertex");
    let f = first.fragment.as_ref().expect("fragment");
    let second = linked(&v.text, &f.text);
    let renamed: Vec<(String, u32, u32)> = first
        .uniforms
        .iter()
        .map(|u| {
            let name = if u.array {
                format!("{}[0]", u.emitted)
            } else {
                u.emitted.clone()
            };
            (name, u.ty, u.size)
        })
        .collect();
    let again: Vec<(String, u32, u32)> = second
        .uniforms
        .iter()
        .map(|u| (u.name.clone(), u.ty, u.size))
        .collect();
    assert_eq!(again, renamed);
    let attributes = |p: &Program| -> Vec<(u32, Option<u32>)> {
        p.attributes.iter().map(|a| (a.ty, a.location)).collect()
    };
    assert_eq!(attributes(&second), attributes(&first));
    let outputs = |p: &Program| -> Vec<(u32, Option<u32>)> {
        p.outputs.iter().map(|o| (o.location, o.size)).collect()
    };
    assert_eq!(outputs(&second), outputs(&first));
    for (a, b) in v
        .interface
        .iter()
        .zip(&second.vertex.as_ref().expect("vertex").interface)
    {
        assert_eq!((a.kind, a.used, a.location), (b.kind, b.used, b.location));
    }
}

#[test]
fn round_trips() {
    round_trip(
        "#version 300 es\nin vec4 pos;\nin vec4 unusedAttr;\nin mat2 m;\nuniform mat4 mvp;\nuniform vec3 arr[3];\nstruct S { float f; vec2 g[2]; };\nuniform S st;\nout vec4 v;\nflat out ivec2 k;\nvoid main() { gl_Position = mvp * pos + vec4(m[0], 0.0, 0.0); v = vec4(arr[1], 1.0) + vec4(st.g[1], st.f, 0.0); k = ivec2(gl_VertexID); }\n",
        "#version 300 es\nprecision mediump float;\nlayout(location = 1) out vec4 o;\nlayout(location = 0) out vec4 p[1];\nuniform sampler2D tex;\nuniform highp int mode;\nuniform bool flag;\nin vec4 v;\nflat in ivec2 k;\nvoid main() { o = v + texture(tex, v.xy) * float(mode + k.x) * (flag ? 1.0 : 0.0); p[0] = texelFetch(tex, k, 0); }\n",
    );
    round_trip(VS_A, FS_ONE);
    round_trip(
        VS_A,
        &format!(
            "{FS}struct A {{ float x; }};\nstruct B {{ A a; A b[2]; }};\nuniform B u;\nuniform sampler2D ts[3];\nvoid main() {{ o = vec4(u.a.x + u.b[1].x) + texture(ts[2], vec2(0.0)); }}\n"
        ),
    );
}

/// Every constant expression with an undefined value is clamped, for
/// arrays, vectors and matrices; a bare literal is not.
#[test]
fn constant_indices_are_clamped() {
    let indices = [
        "1/0",
        "7%0",
        "1<<32",
        "1>>33",
        "(-2147483647-1)%-1",
        "int(0.0/0.0)",
        "7 % -3",
        "int(sqrt(-1.0))",
        "int(pow(0.0,0.0))",
        "int(asin(2.0))",
        "int(acos(2.0))",
        "int(atan(0.0,0.0))",
        "1/(1-1)",
    ];
    for index in indices {
        let src = format!(
            "{FS}uniform float a[3];\nuniform mat3 m;\nvoid main() {{ vec3 v = vec3(1.0); const int K = {index}; o = vec4(a[{index}] + v[{index}] + m[{index}].x + a[K] + v[K] + m[K].y); }}\n"
        );
        // The checker warns about a division by zero; the text is fine.
        let t = crate::emit(&shader(Stage::Fragment, &src), &Limits::default())
            .expect("emitted")
            .text;
        has(&t, "_ua[clamp(");
        has(&t, "_um[clamp(");
        // Six indices, six clamps; the variable K is clamped at its use.
        assert_eq!(t.matches("clamp(").count(), 6, "{index}\n{t}");
    }
    let t = fs(
        "uniform float a[3];\nuniform mat3 m;\nvoid main() { vec3 v = vec3(1.0); o = vec4(a[2] + v[1] + m[0].x + a[0u]); }",
    );
    has(&t, "_ua[2]");
    has(&t, "[1]");
    has(&t, "_um[0].x");
    has(&t, "_ua[0u]");
}

/// A page struct named like the old placeholder is no problem.
#[test]
fn helper_names_do_not_collide_with_the_page() {
    let t = fs(
        "struct NAME { float x; };\nuniform NAME un;\nvoid main() { NAME t; float a[2]; o = vec4(t.x + un.x + a[0]); }",
    );
    has(&t, "_z0() {");
    lacks(&t, "NAME()");
}

#[test]
fn every_vertex_output_is_zeroed() {
    let t = vs(
        "in vec4 p;\nout vec4 never;\nout vec4 used;\nvoid main() { used = p; gl_Position = p; }",
    );
    has(&t, "_unever = vec4(0.0);");
    has(&t, "_uused = vec4(0.0);");
}

#[test]
fn texel_helper_takes_the_sampler_precision() {
    let t = fs(
        "uniform lowp sampler2D a;\nuniform mediump sampler2D b;\nuniform highp sampler2D c;\nvoid main() { o = texelFetch(a, ivec2(0), 0) + texelFetch(b, ivec2(0), 0) + texelFetch(c, ivec2(0), 0); }",
    );
    has(&t, "(lowp sampler2D _s,");
    has(&t, "(mediump sampler2D _s,");
    has(&t, "(highp sampler2D _s,");
}

/// An index whose type or size is not known fails the emission: no
/// unclamped index is written (fail closed).
#[test]
fn an_index_without_a_known_size_fails_closed() {
    use super::{EmitError, Target};
    let limits = Limits::default();
    let emit = |tree, info, stage, locations| {
        super::emit(tree, info, stage, locations, Target::new(&limits))
    };
    let src =
        format!("{FS}uniform int i;\nuniform float a[3];\nvoid main() {{ o = vec4(a[i]); }}\n");
    let s = shader(Stage::Fragment, &src);
    let (tree, info) = (s.tree.as_ref().unwrap(), s.info.as_ref().unwrap());
    assert!(emit(tree, info, Stage::Fragment, &[]).is_ok());
    // The type information of the expressions is lost.
    let mut broken = info.clone();
    broken.exprs.clear();
    assert_eq!(
        emit(tree, &broken, Stage::Fragment, &[]).err(),
        Some(EmitError::UnsafeAccess)
    );
    // A texel fetch without a sampler type fails too.
    let src =
        format!("{FS}uniform sampler2D t;\nvoid main() {{ o = texelFetch(t, ivec2(0), 0); }}\n");
    let s = shader(Stage::Fragment, &src);
    let (tree, info) = (s.tree.as_ref().unwrap(), s.info.as_ref().unwrap());
    let mut broken = info.clone();
    broken.exprs.clear();
    assert_ne!(emit(tree, &broken, Stage::Fragment, &[]).err(), None);
    // A bare literal index needs no size.
    let src = format!("{FS}uniform float a[3];\nvoid main() {{ o = vec4(a[1]); }}\n");
    let s = shader(Stage::Fragment, &src);
    let (tree, info) = (s.tree.as_ref().unwrap(), s.info.as_ref().unwrap());
    let mut broken = info.clone();
    broken.exprs.clear();
    assert!(emit(tree, &broken, Stage::Fragment, &[]).is_ok());
}
