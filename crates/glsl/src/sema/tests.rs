//! Tests of the semantic checks, by rule group (ADR 0061 section 8): types
//! and conversions, scopes, qualifiers, precision, constant folding,
//! expressions, statements, functions, built-in variables, every built-in
//! function overload, counting.

use std::fmt::Write as _;

use super::builtins::all_overloads;
use crate::types::{Base, Scalar, Storage, Type};
use crate::{Limits, Shader, Stage, compile};

/// The strings of `f` for each number of `range`, joined.
fn joined(range: std::ops::Range<usize>, f: impl Fn(usize) -> String) -> String {
    let mut out = String::new();
    for i in range {
        out.push_str(&f(i));
    }
    out
}

fn shader(stage: Stage, src: &str) -> Shader {
    compile(stage, src, &Limits::default())
}

const FS: &str = "#version 300 es\nprecision mediump float;\nout vec4 o;\n";
const VS: &str = "#version 300 es\n";

/// A fragment shader of `body` after the head (3 lines).
fn fs(body: &str) -> Shader {
    shader(Stage::Fragment, &format!("{FS}{body}"))
}

/// A vertex shader of `body` after `#version` (1 line).
fn vs(body: &str) -> Shader {
    shader(Stage::Vertex, &format!("{VS}{body}"))
}

#[track_caller]
fn accepts(s: &Shader) {
    assert!(s.compiled, "rejected: {}", s.log);
    assert_eq!(s.log, "");
}

/// The first error as `LINE: 'TOKEN' : MESSAGE`.
#[track_caller]
fn rejects(s: &Shader) -> String {
    assert!(!s.compiled, "accepted");
    let line = s
        .log
        .lines()
        .find(|l| l.starts_with("ERROR: "))
        .unwrap_or("");
    line.trim_start_matches("ERROR: 0:").to_owned()
}

/// A fragment `main` body that must compile.
#[track_caller]
fn ok(body: &str) {
    accepts(&fs(&format!("void main() {{\n{body}\n}}")));
}

/// A fragment `main` body that must fail at line 5 (the body's line)
/// with a message that contains `what`.
#[track_caller]
fn bad(body: &str, what: &str) {
    let e = rejects(&fs(&format!("void main() {{\n{body}\n}}")));
    assert!(e.starts_with("5:"), "{body:?}: {e}");
    assert!(e.contains(what), "{body:?}: {e}");
}

// ----- Types and conversions -----

#[test]
fn no_implicit_conversions() {
    ok("float f = 1.0; int i = 1; uint u = 1u; bool b = true; vec2 v = vec2(f, i);");
    bad(
        "float f = 1;",
        "cannot convert from 'const int' to 'mediump float'",
    );
    bad("int i = 1u;", "cannot convert");
    bad("vec3 v = vec4(1.0);", "cannot convert");
    bad(
        "float f; f = 1;",
        "cannot convert from 'const int' to 'mediump float'",
    );
    bad("float a = 1.0 + 1;", "wrong operand types");
    bad("uint u = 1u + 1;", "wrong operand types");
    bad("vec3 v = vec3(1.0) + vec2(1.0);", "wrong operand types");
    bad("bool b = true + false;", "wrong operand types");
}

#[test]
fn arithmetic_shapes() {
    ok("mat3 m = mat3(1.0); vec3 v = m * vec3(1.0); v = vec3(1.0) * m; m = m * m;");
    ok("mat2x3 a = mat2x3(1.0); mat3x2 b = mat3x2(1.0); mat3 c = a * b; mat2 d = b * a;");
    ok("mat2x3 a = mat2x3(1.0); vec3 v = a * vec2(1.0); vec2 w = vec3(1.0) * a;");
    ok("vec4 v = 2.0 * vec4(1.0) - vec4(1.0) / 2.0; mat4 m = mat4(1.0) + 1.0;");
    ok("ivec2 i = ivec2(1) % 2; uvec3 u = uvec3(1u) << 2; int s = 1 << 2u; u >>= uvec3(1u);");
    ok("int i = ~1 & 3 | 4 ^ 5; uvec2 u = ~uvec2(1u);");
    ok("bool b = 1.0 < 2.0 && 1 != 2 || !(1u >= 2u) ^^ true;");
    bad("mat2x3 a = mat2x3(1.0); a *= a;", "cannot convert");
    bad("vec3 v = mat3(1.0) * vec2(1.0);", "wrong operand types");
    bad("vec3 v = vec3(1.0) + mat3(1.0);", "wrong operand types");
    bad("float f = 1.0 % 2.0;", "wrong operand types");
    bad("ivec2 i = ivec2(1) << ivec3(1);", "wrong operand types");
    bad("int i = 1 << ivec2(1);", "wrong operand types");
    bad("bool b = vec2(1.0) < vec2(2.0);", "wrong operand types");
    bad("bool b = 1 && true;", "wrong operand types");
    bad("float f = -true;", "wrong operand type");
    bad("bool b = !1;", "wrong operand type");
    bad("float f = ~1.0;", "wrong operand type");
}

#[test]
fn constructors() {
    ok("vec4 a = vec4(vec2(1.0), 1, true); vec3 b = vec3(a); mat2 m = mat2(a); vec4 c = vec4(m);");
    ok("mat3 m = mat3(mat4(1.0)); mat4 n = mat4(m); mat2x3 k = mat2x3(vec2(1.0), 1.0, vec3(1.0));");
    ok("float f = float(vec3(1.0)); ivec2 i = ivec2(1.5, -2.5); bvec2 b = bvec2(0.0, 1);");
    ok(
        "float a[3] = float[3](1.0, 2.0, 3.0); float b[] = float[](1.0, 2.0); int n = a.length() + b.length();",
    );
    bad(
        "vec4 v = vec4();",
        "constructor does not have any arguments",
    );
    bad("vec2 v = vec2(1.0, 2.0, 3.0);", "too many arguments");
    bad("vec3 v = vec3(vec2(1.0));", "not enough data");
    bad("vec2 v = vec2(vec4(1.0), 1.0);", "too many arguments");
    bad("mat2 m = mat2(mat2(1.0), 1.0);", "matrix");
    bad("float a[2] = float[2](1.0);", "array constructor");
    bad("float a[2] = float[2](1.0, 1);", "cannot convert");
    bad("float a[2]; vec2 v = vec2(a);", "constructor");
}

#[test]
fn structs() {
    let s = "struct S { float x; vec2 y[2]; };\nvoid main() {\n";
    accepts(&fs(&format!(
        "{s}S a = S(1.0, vec2[2](vec2(1.0), vec2(2.0))); S b = a; bool e = a == b; float f = a.y[1].x + b.x;\n}}"
    )));
    let e = rejects(&fs(&format!("{s}S a = S(1.0);\n}}")));
    assert!(
        e.starts_with("6:") && e.contains("Number of constructor"),
        "{e}"
    );
    let e = rejects(&fs(&format!(
        "{s}S a = S(1, vec2[2](vec2(1.0), vec2(2.0)));\n}}"
    )));
    assert!(e.contains("do not match"), "{e}");
    let e = rejects(&fs(&format!("{s}S a; float f = a.z;\n}}")));
    assert!(e.contains("'z' : no such field"), "{e}");
    let e = rejects(&fs("struct T { float x; float x; };\nvoid main() {}"));
    assert!(e.starts_with("4:") && e.contains("duplicate field"), "{e}");
    let e = rejects(&fs("struct T { const float x; };\nvoid main() {}"));
    assert!(e.contains("qualifiers"), "{e}");
    let e = rejects(&fs("struct T { float x[]; };\nvoid main() {}"));
    assert!(e.starts_with("4:"), "{e}");
}

#[test]
fn swizzles_and_indexing() {
    ok(
        "vec4 v = vec4(1.0); v.xz = vec2(2.0); v.w += 1.0; vec3 c = v.rgb; vec2 t = v.ts; v[2] = v.x;",
    );
    ok("mat3 m = mat3(1.0); m[1][2] = 1.0; m[0].xy = vec2(1.0); float f = m[2].z;");
    ok("vec2 v = vec2(1.0).yx.xyxy.wz; int i = 1; float f = v[i];");
    bad(
        "vec4 v; v.xx = vec2(1.0);",
        "l-value of swizzle cannot have duplicate components",
    );
    bad("vec4 v; float f = v.xg;", "illegal vector field selection");
    bad("vec2 v; float f = v.z;", "illegal vector field selection");
    bad("float x; float f = x.x;", "field selection");
    bad(
        "vec4 v; float f = v[4];",
        "vector field selection out of range",
    );
    bad(
        "mat3 m; vec3 c = m[3];",
        "matrix field selection out of range",
    );
    bad("float a[4]; float f = a[4];", "array index out of range");
    // Chromium's text for any negative constant index (probe `semantics`).
    bad(
        "float a[4]; float f = a[-1];",
        "index expression is negative",
    );
    bad("vec4 v; float f = v[-1];", "index expression is negative");
    bad("mat2 m; vec2 f = m[-1];", "index expression is negative");
    bad(
        "float a[4]; float f = a[1.0];",
        "integer expression required",
    );
    bad("float f; float g = f[0];", "left of '['");
    bad(
        "float a[2]; float n = a.length();",
        "cannot convert from 'const int'",
    );
}

#[test]
fn lvalues() {
    let e = rejects(&fs("uniform float u;\nvoid main() { u = 1.0; }"));
    assert_eq!(
        e,
        "5: 'assign' : l-value required (can't modify a uniform \"u\")"
    );
    let e = rejects(&fs("const float c = 1.0;\nvoid main() { c = 2.0; }"));
    assert_eq!(e, "5: 'assign' : l-value required (can't modify a const)");
    let e = rejects(&fs("in float v;\nvoid main() { v++; }"));
    assert_eq!(
        e,
        "5: '++' : l-value required (can't modify an input \"v\")"
    );
    bad(
        "gl_FragCoord.x = 1.0;",
        "can't modify an input \"gl_FragCoord\"",
    );
    bad("vec2(1.0).x = 1.0;", "l-value required");
    bad("float a; (a + 1.0)++;", "l-value required");
    bad("float f; modf(1.0, 2.0);", "l-value required");
    let e = rejects(&fs("void f(const float x) { x = 1.0; }\nvoid main() {}"));
    assert!(e.contains("can't modify a const"), "{e}");
    let e = rejects(&fs(
        "uniform sampler2D s;\nuniform sampler2D t;\nvoid main() { s = t; }",
    ));
    assert!(e.contains("sampler"), "{e}");
}

#[test]
fn ternary_and_sequence() {
    ok("float f = true ? 1.0 : 2.0; vec2 v = f > 1.0 ? vec2(1.0) : vec2(2.0); f = (f, 2.0);");
    bad(
        "float a[2]; float b[2]; float c[2] = true ? a : b;",
        "ternary operator is not allowed for arrays",
    );
    bad("float f = 1.0 ? 1.0 : 2.0;", "boolean expression expected");
    bad("float f = true ? 1.0 : 2;", "mismatching ternary");
    bad(
        "float a[2]; float b[2] = (1.0, a);",
        "sequence operator is not allowed",
    );
}

// ----- Scopes and names -----

#[test]
fn scopes() {
    ok(
        "float x = 1.0; { float x = x + 1.0; int y = int(x); } for (int i = 0; i < 2; i++) { float j; }",
    );
    ok("struct S { float x; }; { float S = 1.0; } S s;");
    bad("float x; float x;", "redefinition");
    bad("for (int i = 0; i < 2; i++) { int i; }", "redefinition");
    bad("float x = y;", "'y' : undeclared identifier");
    bad("int z = z;", "'z' : undeclared identifier");
    let e = rejects(&fs("void f(float k) { float k; }\nvoid main() {}"));
    assert!(e.contains("redefinition"), "{e}");
    let e = rejects(&fs("float g;\nvoid g() {}\nvoid main() {}"));
    assert!(e.starts_with("5:") && e.contains("redefinition"), "{e}");
    let e = rejects(&fs("struct T { float x; };\nfloat T;\nvoid main() {}"));
    assert!(e.starts_with("5:") && e.contains("redefinition"), "{e}");
    // A variable may have the name of a built-in function; calling the
    // function there fails.
    ok("float sin = 1.0; float c = cos(sin);");
    bad(
        "float sin = 1.0; float c = sin(1.0);",
        "function name expected",
    );
}

// ----- Qualifiers -----

#[test]
fn storage_qualifiers() {
    accepts(&vs(
        "in vec4 p; in mat3 m; layout(location = 5) in ivec2 i;\nout vec4 v; flat out int n; centroid out vec2 c; invariant out float w;\nuniform mat4 u[2];\nvoid main() { gl_Position = p; v = p; n = 1; c = vec2(0.0); w = 1.0; }",
    ));
    let line = |src: &str| rejects(&vs(src));
    assert!(line("in bool b;\nvoid main() {}").starts_with("2:"));
    assert!(line("in float a[2];\nvoid main() {}").starts_with("2:"));
    assert!(line("struct S { float x; };\nin S s;\nvoid main() {}").starts_with("3:"));
    assert!(line("flat in vec4 a;\nvoid main() {}").starts_with("2:"));
    assert!(line("out int i;\nvoid main() {}").contains("flat"));
    assert!(line("out bool b;\nvoid main() {}").starts_with("2:"));
    assert!(line("uniform float u = 1.0;\nvoid main() {}").contains("cannot initialize"));
    assert!(line("in vec4 p = vec4(1.0);\nvoid main() {}").contains("cannot initialize"));
    assert!(line("const float c;\nvoid main() {}").contains("must be initialized"));
    assert!(line("void main() { in float x; }").contains("Local variables can only use the const"));
    assert!(
        line("void main() { uniform float x; }").contains("Local variables can only use the const")
    );
    assert!(
        line("invariant in vec4 p;\nvoid main() {}").contains("Cannot be qualified as invariant.")
    );
    assert!(line("layout(location = 0) out vec4 p;\nvoid main() {}").contains("layout"));
    assert_eq!(
        line("layout(location = 16) in vec4 p;\nvoid main() {}"),
        "2: 'location' : Attribute location out of range"
    );
    // A matrix whose columns pass the last location compiles; the link
    // fails it (Chromium, probe `link-rules`).
    accepts(&vs("layout(location = 15) in mat2 p;\nvoid main() {}"));
    assert!(
        line("layout(foo = 1) in vec4 p;\nvoid main() {}").contains("invalid layout qualifier")
    );
    assert!(line("layout(std140) uniform float u;\nvoid main() {}").contains("layout"));
    accepts(&vs("layout(std140, row_major) uniform;\nvoid main() {}"));
    assert!(
        line("layout(packed) uniform;\nvoid main() {}")
            .contains("Only std140 layout is allowed in WebGL")
    );
    assert_eq!(
        line("sampler2D s;\nvoid main() {}"),
        "2: 'sampler2D' : sampler2Ds must be uniform"
    );
    assert!(line("void main() { lowp sampler2D s; }").contains("must be uniform"));
    let e = rejects(&fs(
        "const float c = 1.0;\nuniform float u;\nconst float d = u;\nvoid main() {}",
    ));
    assert_eq!(
        e,
        "6: '=' : assigning non-constant to 'const mediump float'"
    );
    let e = rejects(&fs("uniform float u;\nfloat g = u;\nvoid main() {}"));
    assert!(e.starts_with("5:") && e.contains("constant"), "{e}");
}

#[test]
fn fragment_outputs() {
    accepts(&shader(
        Stage::Fragment,
        "#version 300 es\nprecision mediump float;\nlayout(location = 0) out vec4 a;\nlayout(location = 1) out vec4 b[2];\nlayout(location = 3) out uvec4 c;\nvoid main() { a = vec4(0.0); b[1] = a; c = uvec4(1u); }",
    ));
    // Checked after the parse: the first output without a location gets the
    // error (Chromium, probe `semantics`).
    let e = rejects(&fs("out vec4 p;\nvoid main() {}"));
    assert!(
        e.starts_with("3: 'o'") && e.contains("explicitly specify all locations"),
        "{e}"
    );
    let two = |decls: &str| {
        rejects(&shader(
            Stage::Fragment,
            &format!("#version 300 es\nprecision mediump float;\n{decls}\nvoid main() {{}}"),
        ))
    };
    assert_eq!(
        two("layout(location = 1) out vec4 a[2];\nlayout(location = 2) out vec4 b;"),
        "4: 'b' : conflicting output locations with previously defined output 'a'"
    );
    assert!(two("layout(location = 5) out vec4 a[2];").contains("MAX_DRAW_BUFFERS"));
    assert!(two("out vec4 a[7];").contains("MAX_DRAW_BUFFERS"));
    assert!(two("out mat2 m;").starts_with("3:"));
    assert!(two("out bool b;").starts_with("3:"));
    assert!(two("smooth out vec4 b;").starts_with("3:"));
    let e = two("out vec4 a[2];\nuniform int i;\nvoid f() { a[i] = vec4(0.0); }");
    assert!(e.starts_with("5:") && e.contains("constant"), "{e}");
}

#[test]
fn invariant_declarations() {
    accepts(&vs(
        "out vec4 v;\ninvariant gl_Position;\ninvariant v;\nvoid main() { gl_Position = vec4(0.0); v = gl_Position; }",
    ));
    let e = rejects(&vs("in vec4 p;\ninvariant p;\nvoid main() {}"));
    assert!(
        e.starts_with("3:") && e.contains("Cannot be qualified as invariant."),
        "{e}"
    );
    let e = rejects(&vs("invariant q;\nvoid main() {}"));
    assert!(e.contains("undeclared identifier"), "{e}");
    let e = rejects(&vs(
        "out vec4 v;\nvoid f() { v = vec4(1.0); }\ninvariant v;\nvoid main() {}",
    ));
    assert!(e.starts_with("4:"), "{e}");
    let e = rejects(&vs("out vec4 v;\nvoid main() { invariant v; }"));
    assert!(e.contains("global scope"), "{e}");
    let s = vs(
        "#pragma STDGL invariant(all)\nout vec4 v;\nvoid main() { gl_Position = vec4(0.0); v = gl_Position; }",
    );
    accepts(&s);
    let info = s.info.expect("info");
    assert!(
        info.variables
            .iter()
            .find(|v| v.name == "v")
            .is_some_and(|v| v.invariant)
    );
}

// ----- Precision -----

#[test]
fn precision_defaults() {
    // Fragment shaders have no default float precision (GLSL §4.5.4).
    let e = rejects(&shader(
        Stage::Fragment,
        "#version 300 es\nout vec4 o;\nvoid main() { float f = 1.0; o = vec4(f); }",
    ));
    assert_eq!(e, "2: '' : No precision specified for (float)");
    accepts(&shader(
        Stage::Fragment,
        "#version 300 es\nout highp vec4 o;\nvoid main() { precision lowp float; float f = 1.0; int i = 1; o = vec4(f); }",
    ));
    let e = rejects(&shader(
        Stage::Fragment,
        "#version 300 es\nout highp vec4 o;\nvoid main() { { precision lowp float; } float f; }",
    ));
    assert!(
        e.starts_with("3:") && e.contains("No precision specified for (float)"),
        "{e}"
    );
    let e = rejects(&shader(
        Stage::Fragment,
        "#version 300 es\nout highp vec4 o;\nfloat f(highp float x) { return x; }\nvoid main() {}",
    ));
    assert!(e.starts_with("3:"), "{e}");
    // Samplers other than 2D and cube have no default anywhere.
    let e = rejects(&vs("uniform sampler3D s;\nvoid main() {}"));
    assert_eq!(e, "2: 'sampler3D' : No precision specified");
    accepts(&vs(
        "uniform sampler2D a; uniform samplerCube b; uniform highp isampler2D c;\nprecision mediump sampler3D;\nuniform sampler3D d;\nvoid main() {}",
    ));
    let e = rejects(&vs("precision mediump vec2;\nvoid main() {}"));
    assert!(
        e.contains("illegal type argument for default precision qualifier"),
        "{e}"
    );
    assert!(rejects(&vs("precision mediump uint;\nvoid main() {}")).starts_with("2:"));
    assert!(rejects(&vs("lowp bool b;\nvoid main() {}")).contains("precision"));
    // The precision of a declaration shows in the type.
    let s = vs(
        "uniform lowp vec2 a;\nuniform highp float b;\nvoid main() { gl_Position = vec4(a * b, 0.0, 1.0); }",
    );
    accepts(&s);
    let info = s.info.expect("info");
    let a = info.variables.iter().find(|v| v.name == "a").expect("a");
    assert_eq!(a.precision, Some(crate::tree::Precision::Low));
}

// ----- Constant expressions -----

/// A fragment shader that asserts `cond` at compile time: an array size of
/// -1 is an error.
#[track_caller]
fn constant_true(decls: &str, cond: &str) {
    accepts(&fs(&format!(
        "{decls}\nfloat check[({cond}) ? 1 : -1];\nvoid main() {{}}"
    )));
}

#[test]
fn constant_folding() {
    constant_true("const int N = 4;", "N * 2 == 8");
    constant_true("", "2147483647 + 1 == -2147483647 - 1");
    constant_true("", "0u - 1u == 4294967295u");
    constant_true("", "-7 / 2 == -3 && -7 % 2 == -1");
    constant_true("", "1 << 33 == 2");
    constant_true("", "16777216.0 + 1.0 == 16777216.0");
    constant_true(
        "const vec3 c = vec3(1.0, 2.0, 3.0);",
        "c.z == 3.0 && c.zy == vec2(3.0, 2.0)",
    );
    constant_true(
        "const mat2 m = mat2(1.0, 2.0, 3.0, 4.0);",
        "m[1] == vec2(3.0, 4.0) && (m * vec2(1.0))[0] == 4.0",
    );
    constant_true(
        "const float a[3] = float[3](1.0, 2.0, 3.0);",
        "a[2] == 3.0 && a.length() == 3",
    );
    constant_true(
        "struct S { int x; float y[2]; }; const S s = S(1, float[2](2.0, 3.0));",
        "s.y[1] == 3.0 && s == S(1, float[2](2.0, 3.0))",
    );
    constant_true(
        "",
        "int(3.9) == 3 && uint(-1) == 4294967295u && bool(2) && float(true) == 1.0",
    );
    constant_true("", "ivec2(vec2(1.5, -1.5)) == ivec2(1, -1)");
    constant_true(
        "",
        "max(3, 4) == 4 && clamp(5.0, 0.0, 1.0) == 1.0 && abs(-2) == 2",
    );
    constant_true(
        "",
        "floor(-1.5) == -2.0 && fract(1.25) == 0.25 && mod(5.0, 3.0) == 2.0",
    );
    constant_true(
        "",
        "pow(2.0, 3.0) == 8.0 && sqrt(16.0) == 4.0 && exp2(3.0) == 8.0",
    );
    constant_true(
        "",
        "dot(vec2(1.0, 2.0), vec2(3.0, 4.0)) == 11.0 && length(vec2(3.0, 4.0)) == 5.0",
    );
    constant_true(
        "",
        "cross(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0)) == vec3(0.0, 0.0, 1.0)",
    );
    constant_true("", "determinant(mat2(1.0, 2.0, 3.0, 4.0)) == -2.0");
    constant_true(
        "",
        "transpose(mat2x3(1.0, 2.0, 3.0, 4.0, 5.0, 6.0))[2] == vec2(3.0, 6.0)",
    );
    constant_true("", "inverse(mat2(2.0)) == mat2(0.5)");
    constant_true(
        "",
        "all(lessThan(ivec2(1), ivec2(2))) && !any(bvec2(false)) && not(bvec2(true)) == bvec2(false)",
    );
    constant_true(
        "",
        "floatBitsToUint(1.0) == 0x3f800000u && intBitsToFloat(0x40000000) == 2.0",
    );
    constant_true(
        "",
        "packHalf2x16(vec2(1.0, -2.0)) == 0xc0003c00u && unpackHalf2x16(0x3c00u).x == 1.0",
    );
    constant_true(
        "",
        "packUnorm2x16(vec2(1.0, 0.0)) == 0xffffu && packSnorm2x16(vec2(-1.0, 1.0)) == 0x7fff8001u",
    );
    constant_true(
        "",
        "mix(vec2(1.0), vec2(3.0), 0.5) == vec2(2.0) && mix(1.0, 2.0, true) == 2.0",
    );
    constant_true(
        "",
        "step(1.0, 2.0) == 1.0 && smoothstep(0.0, 1.0, 0.5) == 0.5 && sign(-3) == -1",
    );
    constant_true(
        "",
        "matrixCompMult(mat2(2.0), mat2(3.0)) == mat2(6.0) && outerProduct(vec2(1.0), vec3(2.0))[2] == vec2(2.0)",
    );
    constant_true(
        "",
        "gl_MaxDrawBuffers == 6 && gl_MinProgramTexelOffset == -8 && gl_MaxVertexAttribs == 16",
    );
    constant_true("", "(true ? 1 : 2) == 1 && (1 > 2 || 3 > 2)");
    // Not constant: sequences, uniforms, user functions, texture lookups.
    let e = rejects(&fs("float a[(2, 3)];\nvoid main() {}"));
    assert_eq!(e, "4: '' : constant expression required");
    assert!(
        rejects(&fs("uniform int n;\nfloat a[n];\nvoid main() {}"))
            .contains("constant expression required")
    );
    assert!(
        rejects(&fs("int f() { return 1; }\nfloat a[f()];\nvoid main() {}"))
            .contains("constant expression required")
    );
    assert!(rejects(&fs("float a[0];\nvoid main() {}")).contains("greater than zero"));
    assert!(rejects(&fs("float a[2.0];\nvoid main() {}")).contains("integer"));
    assert!(rejects(&fs("float a[65537];\nvoid main() {}")).contains("65536"));
    accepts(&fs("float a[65536];\nvoid main() {}"));
}

// ----- Statements -----

#[test]
fn statements() {
    ok(
        "for (int i = 0; i < 3; i++) { if (i == 1) continue; if (i == 2) break; } while (false) {} do {} while (false);",
    );
    ok("int n = 1; switch (n) { case 0: case 1: n = 2; break; default: n = 3; } switch (n) {}");
    ok("uint u = 1u; switch (u) { case 1u: break; } for (;;) { switch (1) { case 1: continue; } }");
    ok("while (bool b = false) {} for (int i = 0; bool c = i < 2; i++) {}");
    bad("break;", "break statement only allowed");
    bad(
        "int n; switch (n) { case 1: continue; }",
        "continue statement only allowed",
    );
    bad("if (1) {}", "boolean expression expected");
    bad("while (1.0) {}", "boolean expression expected");
    bad("for (int i = 0; i; i++) {}", "boolean expression expected");
    bad("float f; switch (f) { case 1: break; }", "scalar integer");
    bad(
        "int n; switch (n) { case 1: break; case 1: break; }",
        "duplicate case label",
    );
    bad(
        "int n; switch (n) { default: break; default: break; }",
        "duplicate default label",
    );
    bad("int n; switch (n) { case 1u: break; }", "case label type");
    bad(
        "int n; int m; switch (n) { case m: break; }",
        "constant integer",
    );
    bad(
        "int n; switch (n) { n = 1; case 1: break; }",
        "statement before the first label",
    );
    bad(
        "int n; switch (n) { case 1: n = 2; case 2: }",
        "no statement between the last case label",
    );
    bad(
        "int n; switch (n) { case 1: { case 2: break; } }",
        "need to be inside switch statements",
    );
    bad("case 1: ;", "need to be inside switch statements");
    let e = rejects(&vs("void main() { discard; }"));
    assert!(e.contains("fragment shaders only"), "{e}");
}

// ----- Functions -----

#[test]
fn functions() {
    accepts(&fs(
        "float f(float x);\nfloat f(vec2 v) { return v.x; }\nvoid g(out float a, inout vec2 b, const in float c) { a = c; b.x = a; }\nfloat f(float x) { return x * 2.0; }\nfloat[2] h() { return float[2](1.0, 2.0); }\nvoid main() { float a; vec2 b; g(a, b, f(1.0) + f(b)); float c = h()[1]; return; }",
    ));
    let e = |src: &str| rejects(&fs(src));
    assert!(e("float f() { return 1; }\nvoid main() {}").contains("not matching type"));
    assert!(
        e("void f() { return 1.0; }\nvoid main() {}")
            .contains("void function cannot return a value")
    );
    assert!(
        e("float f() { return; }\nvoid main() {}")
            .contains("non-void function must return a value")
    );
    assert!(e("float f(float x);\nint f(float x) { return 1; }\nvoid main() {}").starts_with("5:"));
    assert!(
        e("float f(in float x);\nfloat f(out float x) { return 1.0; }\nvoid main() {}")
            .starts_with("5:")
    );
    assert!(e("void f() {}\nvoid f() {}\nvoid main() {}").contains("already has a body"));
    assert!(e("float sin(float x) { return x; }\nvoid main() {}").contains("built-in function"));
    assert!(e("void main(int x) {}").contains("main"));
    assert!(e("int main() { return 0; }").contains("main"));
    assert!(e("void f(out float x) {}\nvoid main() { f(1.0); }").contains("l-value required"));
    assert!(e("void f(const out float x) {}\nvoid main() {}").contains("const qualifier"));
    assert!(
        e("void f(float x) {}\nvoid main() { f(1); }")
            .contains("no matching overloaded function found")
    );
    assert!(e("void main() { g(); }").contains("'g' : no matching overloaded function found"));
    assert!(e("void f(void x) {}\nvoid main() {}").contains("void"));
    // Recursion and undefined functions: after the parse, without a place
    // (Chromium's messages, probe `semantics`).
    assert_eq!(
        e("float f(float x) { return f(x); }\nvoid main() {}"),
        "ERROR: Recursive function call in the following call chain: f"
    );
    assert_eq!(
        e(
            "float f(float x);\nfloat g(float x) { return f(x); }\nfloat f(float x) { return g(x); }\nvoid main() {}"
        ),
        "ERROR: Recursive function call in the following call chain: g <- f <- g"
    );
    assert_eq!(
        e("float f(float x);\nvoid main() {\n float y = f(1.0);\n}"),
        "ERROR: Function f() called by main() is undefined"
    );
    accepts(&fs("float f(float x);\nvoid main() {}"));
    let missing = fs("void f() {}");
    assert_eq!(missing.log, "ERROR: -1:-1: '' : Missing main()\n\0");
    accepts(&fs("void f(void) {}\nvoid main(void) { f(); }"));
}

// ----- Built-in variables -----

#[test]
fn builtin_variables() {
    accepts(&vs(
        "void main() { gl_Position = vec4(float(gl_VertexID + gl_InstanceID)); gl_PointSize = gl_DepthRange.far - gl_DepthRange.diff; }",
    ));
    accepts(&fs(
        "void main() { o = gl_FragCoord + vec4(gl_PointCoord, 0.0, float(gl_FrontFacing)); gl_FragDepth = gl_DepthRange.near; }",
    ));
    assert!(rejects(&vs("void main() { gl_FragDepth = 1.0; }")).contains("undeclared identifier"));
    assert!(
        rejects(&fs("void main() { gl_Position = vec4(1.0); }")).contains("undeclared identifier")
    );
    assert!(
        rejects(&fs("void main() { gl_FragDepthEXT = 1.0; }"))
            .contains("'gl_FragDepthEXT' : undeclared identifier")
    );
    assert!(rejects(&vs("void main() { gl_VertexID = 1; }")).contains("can't modify an input"));
    assert!(
        rejects(&vs("void main() { gl_MaxDrawBuffers = 1; }")).contains("can't modify a const")
    );
    assert!(
        rejects(&vs("void main() { float f = gl_DepthRange.far2; }")).contains("no such field")
    );
}

// ----- Built-in functions -----

/// The GLSL spelling of a type of the built-in table.
fn glsl(t: Type) -> String {
    match t.base {
        Base::Sampler(s) => crate::token::basic_type_name(s).to_owned(),
        Base::Num {
            scalar,
            cols: 1,
            rows: 1,
        } => scalar.name().to_owned(),
        Base::Num {
            scalar,
            cols: 1,
            rows,
        } => {
            let p = match scalar {
                Scalar::Bool => "b",
                Scalar::Int => "i",
                Scalar::Uint => "u",
                Scalar::Float => "",
            };
            format!("{p}vec{rows}")
        }
        Base::Num { cols, rows, .. } => format!("mat{cols}x{rows}"),
        _ => "void".to_owned(),
    }
}

/// Every overload of the table compiles when called with arguments of its
/// parameter types, and returns its return type: the result initializes a
/// variable of that type, and there are no implicit conversions.
#[test]
fn every_builtin_overload() {
    let all = all_overloads();
    assert!(all.len() > 600, "{} overloads", all.len());
    for o in &all {
        let mut decls = String::new();
        let mut args = Vec::new();
        for (i, p) in o.params.iter().enumerate() {
            let name = format!("a{i}");
            let ty = glsl(*p);
            if matches!(p.base, Base::Sampler(_)) {
                let _ = writeln!(decls, "uniform highp {ty} {name};");
                args.push(name);
            } else if Some(i) == o.offset {
                args.push(format!("{ty}(0)"));
            } else if o.out_params & (1 << i) != 0 {
                let _ = writeln!(decls, "{ty} {name};");
                args.push(name);
            } else {
                let _ = writeln!(decls, "uniform {ty} {name};");
                args.push(name);
            }
        }
        let call = format!("{}({})", o.name, args.join(", "));
        let ret = glsl(o.ret);
        let src = format!(
            "#version 300 es\nprecision highp float;\nprecision highp int;\n{decls}out vec4 o;\nvoid main() {{ {ret} r = {call}; }}"
        );
        let s = shader(Stage::Fragment, &src);
        assert!(s.compiled, "{call} -> {ret}: {}\n{src}", s.log);
        // A vertex shader has the overload unless it is for fragment
        // shaders only.
        let vsrc = src.replace("out vec4 o;\n", "");
        let v = shader(Stage::Vertex, &vsrc);
        assert_eq!(
            v.compiled, !o.fragment_only,
            "{call} in a vertex shader: {}",
            v.log
        );
    }
}

#[test]
fn builtin_calls() {
    let tex = "uniform sampler2D s;\nuniform highp sampler2DShadow sh;\nuniform highp usampler3D u3;\nuniform sampler2D a[2];\n";
    accepts(&fs(&format!(
        "{tex}void main() {{ o = texture(s, vec2(0.0)) + texture(a[1], vec2(0.0), 1.0); float d = texture(sh, vec3(0.0)); uvec4 c = texelFetch(u3, ivec3(0), 0); ivec2 z = textureSize(s, 0); o += textureOffset(s, vec2(0.0), ivec2(-8, 7)); }}"
    )));
    let e = rejects(&fs(&format!(
        "{tex}void main() {{\n o = textureOffset(s, vec2(0.0), ivec2(8, 0)); }}"
    )));
    assert_eq!(e, "9: '8' : Texture offset value out of valid range");
    let e = rejects(&fs(&format!(
        "{tex}void main() {{\n ivec2 k = ivec2(0); o = textureOffset(s, vec2(0.0), k); }}"
    )));
    assert_eq!(
        e,
        "9: 'textureOffset' : Texture offset must be a constant expression"
    );
    let e = rejects(&fs(&format!(
        "{tex}void main() {{\n for (int i = 0; i < 2; i++) o = texture(a[i], vec2(0.0)); }}"
    )));
    assert_eq!(
        e,
        "9: '[' : array index for samplers must be constant integral expressions"
    );
    assert!(
        rejects(&fs(&format!("{tex}void main() {{ o = texture(s, 1.0); }}")))
            .contains("no matching overloaded function")
    );
    assert!(
        rejects(&vs(
            "uniform sampler2D s;\nvoid main() { gl_Position = texture(s, vec2(0.0), 1.0); }"
        ))
        .contains("no matching")
    );
    assert!(rejects(&vs("void main() { float f = dFdx(1.0); }")).contains("no matching"));
    // The precision of a texture lookup is the sampler's.
    let s = fs(&format!(
        "{tex}void main() {{ o = texture(s, vec2(0.0)); }}"
    ));
    let info = s.info.expect("info");
    let lookup = info
        .exprs
        .iter()
        .find(|e| e.target == Some(crate::types::Target::Builtin("texture")))
        .expect("the call");
    assert_eq!(lookup.precision, Some(crate::tree::Precision::Low));
}

// ----- Counting (GLSL §11) -----

/// The counting is part of the link (Chromium compiles these shaders and
/// fails the link, measured); `link/tests.rs` has the limits.
#[test]
fn counting_is_not_a_compile_error() {
    let outs: String = joined(0..40, |i| format!("out vec4 v{i};\n"));
    let writes: String = joined(0..40, |i| format!("v{i} = vec4(0.0);"));
    accepts(&vs(&format!("{outs}void main() {{ {writes} }}")));
    accepts(&vs(
        "uniform vec4 u[1025];\nvoid main() { gl_Position = u[0]; }",
    ));
    let attrs: String = joined(0..17, |i| format!("in vec4 a{i};\n"));
    let sum: String = joined(0..17, |i| format!(" + a{i}"));
    accepts(&vs(&format!(
        "{attrs}void main() {{ gl_Position = vec4(0.0){sum}; }}"
    )));
    accepts(&fs(
        "uniform sampler2D s[33];\nvoid main() { o = texture(s[0], vec2(0.0)); }",
    ));
}

#[test]
fn static_use_and_info() {
    let s = vs(
        "uniform float a, b, c;\nfloat f() { return b; }\nfloat g() { return c; }\nvoid main() { gl_Position = vec4(a + f()); if (false) { gl_Position.x = g(); } }",
    );
    accepts(&s);
    let info = s.info.expect("info");
    let used = |name: &str| {
        info.variables
            .iter()
            .find(|v| v.name == name)
            .is_some_and(|v| v.used)
    };
    assert!(used("a") && used("b") && !used("c") && used("gl_Position"));
    let g = info.functions.iter().find(|f| f.name == "g").expect("g");
    assert!(!g.used && g.defined);
    let a = info.variables.iter().find(|v| v.name == "a").expect("a");
    assert_eq!(a.storage, Storage::Uniform);
    assert_eq!(a.ty, Type::FLOAT);
}

// ----- Chromium's measured corners (M23 step 4c fix round) -----

#[test]
fn derivatives_are_not_constant_expressions() {
    for f in ["dFdx", "dFdy", "fwidth"] {
        let e = rejects(&fs(&format!(
            "void main() {{\n const float c = {f}(1.0);\n o = vec4(c); }}"
        )));
        assert_eq!(
            e,
            "5: '=' : assigning non-constant to 'const mediump float'"
        );
        ok(&format!("float c = {f}(1.0); o = vec4(c);"));
    }
}

#[test]
fn a_fragment_output_location_given_twice() {
    let e = rejects(&fs(
        "layout(location = 0, location = 1) out vec4 p;\nvoid main() {}",
    ));
    assert!(e.contains("'qualifier sequence' : Output layout location specified multiple times."));
    let e = rejects(&fs(
        "layout(location = 0) layout(location = 1) out vec4 p;\nvoid main() {}",
    ));
    assert!(
        e.ends_with("'qualifier sequence' : The layout qualifier specified multiple times."),
        "{e}"
    );
    // A vertex input accepts it (the last one counts).
    accepts(&vs(
        "layout(location = 0, location = 1) in vec4 a;\nvoid main() { gl_Position = a; }",
    ));
}

/// The warnings of the log of a fragment shader whose `main` is `body`.
fn warnings(body: &str) -> Vec<String> {
    let s = fs(&format!("void main() {{\n{body}\n o = vec4(c); }}"));
    assert!(s.compiled, "{}", s.log);
    s.log
        .lines()
        .filter(|l| *l != "\0")
        .map(str::to_owned)
        .collect()
}

#[test]
fn constant_folding_warnings() {
    let line = |t: &str, m: &str| format!("WARNING: 0:5: '{t}' : {m}");
    let undef = "operation result is undefined for the values passed in";
    let div = "Divide by zero during constant folding";
    assert_eq!(warnings("float c = 1.0 / 0.0;"), [line("/", div)]);
    assert_eq!(
        warnings("float c = 0.0 / 0.0;"),
        [line(
            "/",
            "Zero divided by zero during constant folding generated NaN"
        )]
    );
    assert_eq!(
        warnings("vec2 v = vec2(1.0) / vec2(0.0); float c = v.x;"),
        [line("/", div), line("/", div)]
    );
    assert_eq!(warnings("float c = 0.0 / 2.0;"), Vec::<String>::new());
    assert_eq!(warnings("int c = 1 % 0; o = vec4(float(c));").len(), 1);
    assert_eq!(
        warnings("float c = 1.0e30 * 1.0e30;"),
        [line(
            "*",
            "Constant folded multiplication overflowed to infinity"
        )]
    );
    assert_eq!(
        warnings("float c = sqrt(-1.0) + log(0.0) + acos(2.0) + inversesqrt(0.0);"),
        [
            line("sqrt", undef),
            line("log", undef),
            line("acos", undef),
            line("inversesqrt", undef)
        ]
    );
    assert_eq!(
        warnings("vec2 v = sqrt(vec2(-1.0, -2.0)); float c = v.x;"),
        [line("sqrt", undef), line("sqrt", undef)]
    );
    for (call, warns) in [
        ("atanh(1.0)", true),
        ("acosh(0.5)", true),
        ("acosh(1.0)", false),
        ("pow(0.0, -1.0)", true),
        ("pow(0.0, 1.0)", false),
        ("pow(-2.0, 2.0)", true),
        ("log2(0.0)", true),
        ("asin(1.0)", false),
        ("sqrt(0.0)", false),
        ("exp(1000.0)", false),
    ] {
        assert_eq!(
            warnings(&format!("float c = {call};")).len(),
            usize::from(warns),
            "{call}"
        );
    }
    // Only the warnings before the first error stay in the log (ADR 0061 section 6).
    let s = fs("void main() {\n float c = sqrt(-1.0);\n o = vec4(c) + 1;\n}");
    assert!(!s.compiled);
    assert_eq!(s.log.lines().filter(|l| *l != "\0").count(), 2, "{}", s.log);
}

/// Static use as Chromium measures it (probe `link-rules`): `length()`
/// reads no value; a constant condition of `?:` excludes an operand; a
/// `while (false)` body still counts.
#[test]
fn static_use_corners() {
    let used = |body: &str, name: &str| {
        let s = fs(body);
        assert!(s.compiled, "{}", s.log);
        s.info
            .expect("info")
            .variables
            .iter()
            .any(|v| v.name == name && v.used)
    };
    assert!(!used(
        "uniform float u[4];\nvoid main() { o = vec4(float(u.length())); }",
        "u"
    ));
    assert!(used(
        "uniform float u[4];\nvoid main() { o = vec4(float(u.length()) + u[1]); }",
        "u"
    ));
    assert!(!used(
        "uniform float u;\nvoid main() { o = vec4(false ? u : 1.0); }",
        "u"
    ));
    assert!(!used(
        "uniform float u;\nvoid main() { o = vec4(true ? 1.0 : u); }",
        "u"
    ));
    assert!(used(
        "uniform float u;\nvoid main() { o = vec4(true ? u : 1.0); }",
        "u"
    ));
    assert!(used(
        "uniform float u;\nvoid main() { o = vec4(1.0); while (false) { o = vec4(u); } }",
        "u"
    ));
    // A call in an excluded operand does not reach its function.
    assert!(!used(
        "uniform float u;\nfloat f() { return u; }\nvoid main() { o = vec4(false ? f() : 1.0); }",
        "u"
    ));
}

#[test]
fn dynamic_index_on_a_fragment_output() {
    // GLSL ES 3.00 §4.3.6, measured in Chromium: arrays and vectors.
    let message =
        "5: '[' : array indexes for fragment outputs must be constant integral expressions";
    let e = rejects(&shader(
        Stage::Fragment,
        "#version 300 es\nprecision mediump float;\nout vec4 o;\nuniform int i;\nvoid main() { o[i] = 1.0; }\n",
    ));
    assert_eq!(e, message);
    let e = rejects(&shader(
        Stage::Fragment,
        "#version 300 es\nprecision mediump float;\nout vec4 o[2];\nuniform int i;\nvoid main() { o[i] = vec4(1.0); }\n",
    ));
    assert_eq!(e, message);
    accepts(&shader(
        Stage::Fragment,
        "#version 300 es\nprecision mediump float;\nout vec4 o;\nuniform int i;\nvoid main() { o[1] = 1.0; vec4 v = o; v[i] = 1.0; }\n",
    ));
}
