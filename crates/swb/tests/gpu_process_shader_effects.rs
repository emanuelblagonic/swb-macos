//! The driver test of expressions with effects (ADR 0185), on the software
//! renderer as `gpu_process.rs`: an assignment, `++`, `--` or a call of a
//! function with an effect in an operand that the language may skip (the
//! right operand of `&&` and `||`, a branch of `?:`), in the object of
//! `.length()`, and in the index of an `inout` argument. Apple's GLSL
//! compiler evaluates these wrongly; the emitter writes them as statements
//! for the GLSL 4.10 dialect. Each case is a fragment shader that writes four
//! small integers as a color; the test checks the emitted text with the
//! checker, sends it to the driver, draws, and compares the pixel.
//!
//! The expected values are calculated from the GLSL ES 3.00 specification:
//! §5.8 (the left side of an assignment before the right side), §5.9 (`&&`,
//! `||` and `?:` evaluate only the operands that they need; the sequence
//! operator from left to right), §6.1.1 (arguments once, in order, from left
//! to right) and §6.3 (loops). Where the specification gives no order of
//! the operands, the values are those of left to right. Chrome 159 on macOS
//! gives the same values, except in the cases of [`CHROME`] and in the four
//! cases with a `?:` of calls without a result and a condition that is no
//! constant: their link fails in Chrome, and its WebGL contexts are lost.
//!
//! On Linux the driver gets the page's expression as GLSL ES 3.00 text.
//! Nobody has run this test there: on Linux it prints the cases whose
//! values differ and checks only that the programs link and that the
//! context lives. The cases with a `?:` of calls without a result are not
//! sent there (a GLSL ES 3.00 compiler need not take that form).
//!
//! Run with `just check-webgl` (Linux) or `tools/macos/check.sh swb`. A run
//! on Apple's accelerated renderer, by hand: `cargo test -p swb --features
//! webgl --test gpu_process_shader_effects -- --ignored`.

use std::path::Path;

use swb_glsl::{Bindings, Limits, Stage, compile, link};
use swb_gpu_ipc::{
    AttribType, BufferSource, BufferTarget, BufferUsage, Channel, Command, ContextAttributes, Data,
    DrawMode, Event, GpuHost, ReadRequest, ShaderKind, TEST_DEADLINE, UniformName, UniformValues,
    encode_uniform_names,
};

const SIZE: u32 = 16;
const COLOR_BUFFER_BIT: u32 = 0x4000;

/// A case: its name, the text of the fragment shader after the head, and
/// the four values that the shader writes (each 0 to 10).
type Case = (&'static str, &'static str, [u8; 4]);

/// The head of a GLSL ES 3.00 case. `V` writes four values as a color.
/// `g` counts the calls of `ft` and `ff`, `h` those of `two`.
const HEAD: &str = "#version 300 es
precision highp float;
uniform int u_zero; uniform int u_one; uniform bool u_true; uniform bool u_false;
out vec4 o;
#define V(a, b, c, d) vec4(float(a), float(b), float(c), float(d)) / 10.0
int g = 0; int h = 0;
bool ft() { g++; return true; }
bool ff() { g++; return false; }
int two() { h++; return 2; }
";

/// The head of a GLSL ES 1.00 case (a WebGL 1 context).
const HEAD_100: &str = "precision highp float;
uniform int u_zero; uniform int u_one; uniform bool u_true; uniform bool u_false;
#define o gl_FragColor
#define V(a, b, c, d) vec4(float(a), float(b), float(c), float(d)) / 10.0
int g = 0; int h = 0;
bool ft() { g++; return true; }
bool ff() { g++; return false; }
int two() { h++; return 2; }
";

const VERTEX: &str = "#version 300 es
in vec2 p;
void main() { gl_Position = vec4(p, 0.0, 1.0); }
";

const VERTEX_100: &str = "attribute vec2 p;
void main() { gl_Position = vec4(p, 0.0, 1.0); }
";

/// The uniforms of the heads and their values.
const UNIFORMS: [(&str, i32); 4] = [("u_zero", 0), ("u_one", 1), ("u_true", 1), ("u_false", 0)];

/// The GLSL ES 3.00 cases.
#[rustfmt::skip]
const CASES: &[Case] = &[
    // `&&` and `||`.
    ("and-false-call", "void main() { bool b = u_false && ft(); o = V(g, b, 0, 10); }", [0, 0, 0, 10]),
    ("and-true-call", "void main() { bool b = u_true && ft(); o = V(g, b, 0, 10); }", [1, 1, 0, 10]),
    ("or-true-call", "void main() { bool b = u_true || ff(); o = V(g, b, 0, 10); }", [0, 1, 0, 10]),
    ("or-false-call", "void main() { bool b = u_false || ft(); o = V(g, b, 0, 10); }", [1, 1, 0, 10]),
    ("and-false-assign", "void main() { int i = 1; bool b = u_false && (i = 5) > 0; o = V(i, b, 0, 10); }", [1, 0, 0, 10]),
    ("and-false-inc", "void main() { int i = 1; bool b = u_false && i++ < 3; o = V(i, b, 0, 10); }", [1, 0, 0, 10]),
    ("or-true-predec", "void main() { int i = 4; bool b = u_true || --i < 3; o = V(i, b, 0, 10); }", [4, 1, 0, 10]),
    ("and-chain", "void main() { bool b = u_true && ft() && u_false && ft() && ft(); o = V(g, b, 0, 10); }", [1, 0, 0, 10]),
    ("or-chain", "void main() { bool b = u_false || ff() || ff() || u_true || ff(); o = V(g, b, 0, 10); }", [2, 1, 0, 10]),
    ("and-or-mixed", "void main() { bool b = (u_false && ft()) || (u_true && ff()) || ft(); o = V(g, b, 0, 10); }", [2, 1, 0, 10]),
    ("and-statement", "void main() { u_false && ft(); u_true && ft(); o = V(g, 0, 0, 10); }", [1, 0, 0, 10]),
    ("or-statement", "void main() { u_true || ft(); u_false || ft(); o = V(g, 0, 0, 10); }", [1, 0, 0, 10]),
    ("xor-both", "void main() { bool b = ft() ^^ ff(); o = V(g, b, 0, 10); }", [2, 1, 0, 10]),
    // `?:`.
    ("ternary-true", "void main() { int r = u_true ? 3 : two(); o = V(h, r, 0, 10); }", [0, 3, 0, 10]),
    ("ternary-false", "void main() { int r = u_false ? 3 : two(); o = V(h, r, 0, 10); }", [1, 2, 0, 10]),
    ("ternary-both-assign", "void main() { int i = 1; int r = u_true ? (i += 2) : (i += 5); o = V(i, r, 0, 10); }", [3, 3, 0, 10]),
    ("ternary-nested", "void main() { int i = 0; int j = 0; int k = 0; int r = u_false ? (i = 1) : (u_true ? (j = 2) : (k = 3)); o = V(i, j, k, r); }", [0, 2, 0, 2]),
    ("ternary-condition-effect", "void main() { int i = 0; int r = (i++ == 0) ? i + 3 : (i = 9); o = V(i, r, 0, 10); }", [1, 4, 0, 10]),
    ("ternary-statement", "void main() { int i = 0; u_true ? i++ : i--; u_false ? (i += 4) : (i += 2); o = V(i, 0, 0, 10); }", [3, 0, 0, 10]),
    ("ternary-vector", "void main() { vec3 v = vec3(1.0); vec3 r = u_true ? v : (v *= 3.0); o = V(v.x, r.y, 0, 10); }", [1, 1, 0, 10]),
    ("ternary-in-arithmetic", "void main() { int x = 1; int r = x + (u_true ? (x = 4) : 0) + x; o = V(x, r, 0, 10); }", [4, 9, 0, 10]),
    ("ternary-order-left-read", "void main() { int x = 1; int r = x * 2 + (u_true ? x++ : 0); o = V(x, r, 0, 10); }", [2, 3, 0, 10]),
    ("ternary-lvalue-index", "void main() { int a[3] = int[3](0, 0, 0); int i = 0; a[u_true ? ++i : 2] = 7; o = V(a[0], a[1], a[2], i); }", [0, 7, 0, 1]),
    ("ternary-in-call", "int add(int a, int b) { return a + b; }\nvoid main() { int i = 1; int r = add(i, u_true ? (i = 4) : 0); o = V(i, r, 0, 10); }", [4, 5, 0, 10]),
    ("ternary-inout-arg", "void bump(inout int a, int b) { a += b; }\nvoid main() { int i = 1; bump(i, u_true ? (i = 4) : 0); o = V(i, 0, 0, 10); }", [5, 0, 0, 10]),
    ("ternary-out-arg-index", "void set(out int a, int b) { a = b; }\nvoid main() { int a[3] = int[3](0, 0, 0); int i = 0; set(a[i], u_true ? (i = 2) : 0); o = V(a[0], a[1], a[2], i); }", [2, 0, 0, 2]),
    // The sequence operator.
    ("sequence-then-ternary", "float wrong() { g++; return 0.0; }\nvoid main() { float a = float(u_zero) - 0.5; float r = (a++, a > 0.0 ? 1.0 : wrong()); o = V(g, r, 0, 10); }", [0, 1, 0, 10]),
    ("sequence-then-and", "void main() { bool b = (ft(), u_false == (g == 1) && ff()); o = V(g, b, 0, 10); }", [1, 0, 0, 10]),
    ("sequence-array-compare", "int[2] f2(int p) { return int[2](p, p); }\nvoid main() { int a[2] = int[2](1, 1); int j = 0; bool r = ((++j), (a == f2(j))); o = V(j, r, 0, 10); }", [1, 1, 0, 10]),
    ("sequence-index-lvalue", "void main() { vec4 v = vec4(0.0, 2.0, 4.0, 6.0); float f = (two(), (++v[u_zero + h])); o = V(h, f, v[1], 10); }", [1, 3, 3, 10]),
    // `length()`, an index, a field and a swizzle of an expression with an effect.
    ("length-of-assignment", "void main() { int a[3] = int[3](1, 2, 3); int b[3] = int[3](4, 5, 6); int n = (a = b).length(); o = V(n, a[0], a[1], a[2]); }", [3, 4, 5, 6]),
    ("length-of-call", "int[2] mk() { g++; int a[2]; return a; }\nvoid main() { int n = (mk()).length(); o = V(g, n, 0, 10); }", [1, 2, 0, 10]),
    ("index-of-assignment", "void main() { float a[2] = float[2](0.0, 0.0); float b[2] = float[2](2.0, 1.0); float x = (a = b)[0]; o = V(x, a[0], a[1], 10); }", [2, 2, 1, 10]),
    ("index-of-call", "float[2] mk() { g++; return float[2](float(g), 5.0); }\nvoid main() { float x = mk()[0]; float y = mk()[u_one]; o = V(g, x, y, 10); }", [2, 1, 5, 10]),
    ("field-of-call", "struct S { int a; int b; };\nS mk() { g++; return S(g, 7); }\nvoid main() { int x = mk().a; int y = mk().b; o = V(g, x, y, 10); }", [2, 1, 7, 10]),
    ("swizzle-of-assignment", "void main() { vec3 a = vec3(0.0); vec3 b = vec3(1.0, 2.0, 3.0); float x = (a = b).y; o = V(x, a.x, a.z, 10); }", [2, 1, 3, 10]),
    // An index with an effect in a place that is read and written.
    ("index-effect-assign", "void main() { vec4 v = vec4(1.0, 2.0, 3.0, 4.0); v[two()] = 5.0; o = V(h, v[2], v[1], 10); }", [1, 5, 2, 10]),
    ("index-effect-postinc", "void main() { vec4 v = vec4(1.0, 2.0, 3.0, 4.0); v[two()]++; o = V(h, v[2], v[1], 10); }", [1, 4, 2, 10]),
    ("index-effect-preinc", "void main() { vec4 v = vec4(1.0, 2.0, 3.0, 4.0); float r = ++v[two()]; o = V(h, v[2], r, 10); }", [1, 4, 4, 10]),
    ("index-effect-compound", "void main() { vec4 v = vec4(1.0, 2.0, 3.0, 4.0); v[two()] += 2.0; o = V(h, v[2], v[1], 10); }", [1, 5, 2, 10]),
    ("index-effect-array-compound", "void main() { int a[4] = int[4](1, 2, 3, 4); a[two()] *= 2; o = V(h, a[2], a[1], 10); }", [1, 6, 2, 10]),
    ("index-effect-inout", "void bump(inout float f) { f += 2.0; }\nvoid main() { vec4 v = vec4(1.0, 2.0, 3.0, 4.0); bump(v[two()]); o = V(h, v[2], v[1], 10); }", [1, 5, 2, 10]),
    ("index-effect-out", "void set(out float f) { f = 7.0; }\nvoid main() { vec4 v = vec4(1.0, 2.0, 3.0, 4.0); set(v[two()]); o = V(h, v[2], v[1], 10); }", [1, 7, 2, 10]),
    ("index-effect-out-argument", "void set(out int x, int v) { x = v; }\nvoid main() { int a[3] = int[3](0, 0, 0); int n = 0; set(a[n++], n + 1); o = V(n, a[0], a[1], a[2]); }", [1, 2, 0, 0]),
    ("index-effect-out-component", "void set(out float x, int v) { x = float(v); }\nvoid main() { vec3 v = vec3(0.0); int n = 0; set(v[n++], n + 1); o = V(n, v[0], v[1], v[2]); }", [1, 2, 0, 0]),
    ("index-effect-out-global", "void set(out int x) { x = g + 1; }\nint bump() { return g++; }\nvoid main() { int a[3] = int[3](0, 0, 0); set(a[bump()]); o = V(g, a[0], a[1], a[2]); }", [1, 2, 0, 0]),
    ("index-out-changed-by-body", "void set(out int x) { g = 2; x = 7; }\nvoid main() { int a[3] = int[3](0, 0, 0); set(a[g]); o = V(g, a[0], a[1], a[2]); }", [2, 7, 0, 0]),
    ("index-inout-changed-by-body", "void add(inout int x) { g = 2; x += 3; }\nvoid main() { int a[3] = int[3](1, 2, 3); add(a[g]); o = V(g, a[0], a[1], a[2]); }", [2, 4, 2, 3]),
    ("index-inout-changed-by-argument", "void add(inout int x, int v) { x += v; }\nvoid main() { int a[3] = int[3](1, 2, 3); int n = 0; add(a[n], n++ + 5); o = V(n, a[0], a[1], a[2]); }", [1, 6, 2, 3]),
    ("index-inout-changed-by-call", "int bump() { return g++; }\nvoid add(inout int x, int v) { x += v; }\nvoid main() { int a[3] = int[3](1, 2, 3); add(a[g], bump() + 5); o = V(g, a[0], a[1], a[2]); }", [1, 6, 2, 3]),
    ("index-inout-changed-by-copy", "void f(inout int i, inout int x) { i += 2; x += 3; }\nvoid main() { int a[3] = int[3](1, 2, 3); int n = 0; f(n, a[n]); o = V(n, a[0], a[1], a[2]); }", [2, 4, 2, 3]),
    ("index-out-changed-by-copy", "void f(out int i, out int x) { i = 2; x = 7; }\nvoid main() { int a[3] = int[3](1, 2, 3); int n = 0; f(n, a[n]); o = V(n, a[0], a[1], a[2]); }", [2, 7, 2, 3]),
    ("index-out-two", "void set(out int x, out int y) { x = 5; y = 6; }\nvoid main() { int a[3] = int[3](0, 0, 0); int n = 0; set(a[n++], a[n++]); o = V(n, a[0], a[1], a[2]); }", [2, 5, 6, 0]),
    ("index-effect-nested", "int one() { h++; return h > 1 ? 1 : 0; }\nvoid main() { vec4[2] w; w[0] = vec4(1.0); w[1] = vec4(3.0); w[one()][0]++; w[one()][u_zero + 1]++; w[one()][0]++; o = V(h, w[0][0], w[1][0], w[1][1]); }", [3, 2, 4, 4]),
    ("index-inc-index", "void main() { int a[4] = int[4](1, 2, 3, 4); int i = 0; a[i++] += 4; a[++i]++; o = V(i, a[0], a[1], a[2]); }", [2, 5, 2, 4]),
    ("modf-out-index", "void main() { vec4 v = vec4(1.0, 2.0, 3.0, 4.0); modf(5.5, v[two() + 1]); o = V(h, v[3], v[2], 10); }", [1, 5, 3, 10]),
    // Statements.
    ("if-condition", "void main() { int r = 0; if (u_false && ft()) { r = 1; } if (u_true || ft()) { r += 2; } o = V(g, r, 0, 10); }", [0, 2, 0, 10]),
    ("if-else-chain", "void main() { int r = 0; if (u_false && ft()) { r = 1; } else if (u_true ? ff() : ft()) { r = 2; } else { r = 3; } o = V(g, r, 0, 10); }", [1, 3, 0, 10]),
    ("switch-selector", "void main() { int r = 0; switch (u_true ? two() : 7) { case 2: r = 4; break; default: r = 9; } o = V(h, r, 0, 10); }", [1, 4, 0, 10]),
    ("return-value", "bool f() { return u_false && ft(); }\nint k() { return u_true ? 3 : two(); }\nvoid main() { bool b = f(); int r = k(); o = V(g, h, b, r); }", [0, 0, 0, 3]),
    ("declaration-list", "void main() { int i = 1, j = u_true ? i++ : 0, k = i + j; o = V(i, j, k, 10); }", [2, 1, 3, 10]),
    ("call-argument", "int pick(bool b, int x) { return b ? x : x + 1; }\nvoid main() { int i = 3; int r = pick(u_false && ft(), i); o = V(g, r, 0, 10); }", [0, 4, 0, 10]),
    ("constructor-argument", "void main() { int i = 1; vec3 v = vec3(float(i), u_true ? float(i += 2) : 0.0, float(i)); o = V(v.x, v.y, v.z, 10); }", [1, 3, 3, 10]),
    ("user-function-chain", "int n = 0;\nvoid deep() { n++; }\nbool mid() { deep(); return true; }\nbool top() { return mid(); }\nvoid main() { bool b = u_false && top(); bool c2 = u_true && top(); o = V(n, b, c2, 10); }", [1, 0, 1, 10]),
    ("out-parameter-call", "bool take(out int x) { x = 7; return true; }\nvoid main() { int i = 1; int j = 1; bool b = u_false && take(i); bool c2 = u_true && take(j); o = V(i, j, b, c2); }", [1, 7, 0, 1]),
    ("discard-in-function", "bool stop() { discard; return true; }\nvoid main() { bool b = u_false && stop(); o = V(3, b, 0, 10); }", [3, 0, 0, 10]),
    ("pure-function-stays", "bool pure(int x) { int y = x; y++; return y > 0; }\nvoid main() { bool b = u_false && pure(1); bool c2 = u_true && pure(1); o = V(b, c2, 0, 10); }", [0, 1, 0, 10]),
    // Loops.
    ("while-true", "bool foo() { ++g; return true; }\nvoid main() { int n = 0; while (u_true && foo()) { ++n; if (n >= 5) { break; } } o = V(g, n, 0, 10); }", [5, 5, 0, 10]),
    ("while-false", "bool foo() { ++g; return true; }\nvoid main() { int n = 0; while (u_false && foo()) { ++n; if (n >= 5) { break; } } o = V(g, n, 0, 10); }", [0, 0, 0, 10]),
    ("while-continue", "void main() { int i = 0; int n = 0; while (u_true && i++ < 6) { if (i == 2 || i == 4) { continue; } n++; } o = V(i, n, 0, 10); }", [7, 4, 0, 10]),
    ("while-declaration", "void main() { int i = 0; int n = 0; while (bool b = u_true && i++ < 3) { n += int(b); } o = V(i, n, 0, 10); }", [4, 3, 0, 10]),
    ("for-condition", "bool foo() { ++g; return true; }\nvoid main() { int n = 0; for (int i = 0; u_true && foo(); ) { ++i; n = i; if (i >= 5) { break; } } o = V(g, n, 0, 10); }", [5, 5, 0, 10]),
    ("for-condition-continue", "void main() { int n = 0; int k = 0; for (int i = 0; u_true && k++ < 6; i += 2) { if (k == 2) { continue; } n = i; } o = V(k, n, 0, 10); }", [7, 10, 0, 10]),
    ("for-step", "bool foo() { ++g; return true; }\nvoid main() { int n = 0; for (int i = 0; true; u_true && foo()) { ++i; n = i; if (i > 5) { break; } } o = V(g, n, 0, 10); }", [5, 6, 0, 10]),
    ("for-step-continue", "void main() { int n = 0; int k = 0; for (int i = 0; i < 6; u_true ? i++ : k++) { if (i == 2 || i == 3) { continue; } n++; } o = V(k, n, 0, 10); }", [0, 4, 0, 10]),
    ("for-step-and-condition", "void main() { int n = 0; int a = 0; int b = 0; for (int i = 0; u_true && a++ < 9; u_false || b++ < 0) { i++; if (i == 2) { continue; } n++; if (i >= 4) { break; } } o = V(a, b, n, 10); }", [4, 3, 3, 10]),
    ("for-init", "void main() { int n = 0; int k = 0; for (int i = u_true ? ++k : 0, j = i + 1; i < 3; i++) { n += j; } o = V(k, n, 0, 10); }", [1, 4, 0, 10]),
    ("for-init-expression", "void main() { int n = 0; int i = 0; int k = 0; for (i = u_false ? ++k : 1; i < 3; i++) { n++; } o = V(k, n, i, 10); }", [0, 2, 3, 10]),
    ("do-while", "bool foo() { ++g; return true; }\nvoid main() { int n = 0; do { ++n; if (n > 5) { break; } } while (u_true && foo()); o = V(g, n, 0, 10); }", [5, 6, 0, 10]),
    ("do-while-false", "bool foo() { ++g; return true; }\nvoid main() { int n = 0; do { ++n; if (n > 5) { break; } } while (u_false && foo()); o = V(g, n, 0, 10); }", [0, 1, 0, 10]),
    ("do-while-continue", "void main() { int n = 0; int k = 0; do { k++; if (k == 2) { continue; } n++; } while (u_true && k < 4); o = V(k, n, 0, 10); }", [4, 3, 0, 10]),
    ("do-while-continue-ternary", "void main() { int n = 0; int k = 0; int e = 0; do { k++; if (k < 3) { continue; } n++; } while (k < 5 ? (e++ < 9) : false); o = V(k, n, e, 10); }", [5, 3, 4, 10]),
    ("while-sequence", "bool foo() { ++g; return true; }\nvoid main() { int n = 0; while (u_true, u_true && foo()) { ++n; if (n >= 5) { break; } } o = V(g, n, 0, 10); }", [5, 5, 0, 10]),
    ("loop-in-switch-continue", "void main() { int n = 0; int k = 0; for (int i = 0; u_true && k++ < 5; i++) { switch (i) { case 1: continue; default: n++; } } o = V(k, n, 0, 10); }", [6, 4, 0, 10]),
    ("nested-loops", "void main() { int n = 0; int a = 0; for (int i = 0; i < 2; i++) { int j = 0; while (u_true && j++ < 3) { if (j == 2) { continue; } n++; } a += j; } o = V(n, a, 0, 10); }", [4, 8, 0, 10]),
    ("plain-loop-effect", "void main() { int n = 0; int i = 0; do { n++; } while (i++ < 3); int m = 0; while (i-- > 0) { m++; } o = V(n, m, 0, 10); }", [4, 4, 0, 10]),
    ("counter6", "int counter(int n, int i) { bool s0 = true; while (s0 || (i++ < 3)) { s0 = false; n++; } return n; }\nvoid main() { o = V(counter(u_zero, u_zero), 0, 0, 10); }", [4, 0, 0, 10]),
    ("counter4", "int counter(int n, int i) { bool s0 = true; while (true) { bool bar = s0 || (i++ < 3); bool foo = !bar; if (foo) { break; } s0 = false; n++; } return n; }\nvoid main() { o = V(counter(u_zero, u_zero), 0, 0, 10); }", [4, 0, 0, 10]),
    ("counter7", "int counter(int n, int i) { do { n++; } while (i++ < 3); return n; }\nvoid main() { o = V(counter(u_zero, u_zero), 0, 0, 10); }", [4, 0, 0, 10]),
    ("for-false", "void main() { int n = 0; for (int i = 0; u_false && ft(); i++) { n++; } for (int j = 0; j < 2 && (u_false || ff()); j++) { n++; } o = V(g, n, 0, 10); }", [1, 0, 0, 10]),
    // More forms of `?:`.
    ("ternary-float-calls", "float fa() { g++; return 1.0; }\nfloat fb() { h++; return 2.0; }\nvoid main() { float r = u_true ? fa() : fb(); float s = u_false ? fa() : fb(); o = V(g, h, r, s); }", [1, 1, 1, 2]),
    ("ternary-vector-calls", "vec4 fa() { g++; return vec4(1.0); }\nvec4 fb() { h++; return vec4(2.0); }\nvoid main() { vec4 r = u_true ? fa() : fb(); o = V(g, h, r.x, r.w); }", [1, 0, 1, 1]),
    ("ternary-discard", "float stop() { discard; return 1.0; }\nvoid main() { float r = u_true ? 2.0 : stop(); o = V(3, r, 0, 10); }", [3, 2, 0, 10]),
    ("ternary-while", "bool fa() { g++; return g < 4; }\nbool fb() { h++; return false; }\nvoid main() { int n = 0; while (u_true ? fa() : fb()) { n++; } o = V(g, h, n, 10); }", [4, 0, 3, 10]),
    ("ternary-bool-and", "bool fa() { g++; return true; }\nvoid main() { bool r = u_false ? fa() : (u_false && fa()); bool s = (u_true ? u_false : fa()) || (u_true ? true : fa()); o = V(g, r, s, 10); }", [0, 0, 1, 10]),
    ("ternary-in-if", "void main() { int i = 0; int j = 0; if (u_true ? (i++ == 0) : (j++ == 0)) { i += 2; } o = V(i, j, 0, 10); }", [3, 0, 0, 10]),
    ("ternary-mat", "mat2 fa() { g++; return mat2(1.0); }\nmat2 fb() { h++; return mat2(2.0); }\nvoid main() { mat2 r = u_false ? fa() : fb(); o = V(g, h, r[0][0], r[1][1]); }", [0, 1, 2, 2]),
    ("ternary-int-inc-both", "void main() { int i = 0; int j = 0; int r = u_true ? i++ : j++; int s = u_false ? ++i : ++j; o = V(i, j, r, s); }", [1, 1, 0, 1]),
    ("ternary-global-write", "int q = 0;\nint setq(int v) { q = v; return v; }\nvoid main() { int r = u_true ? setq(3) : setq(7); o = V(q, r, 0, 10); }", [3, 3, 0, 10]),
    // Copies of arguments, compound assignments, indices, nested forms.
    ("compound-reads-first", "void main() { int x = 1; x += u_true ? (x = 5) : 0; o = V(x, 0, 0, 10); }", [6, 0, 0, 10]),
    ("compound-and", "void main() { int x = 2; x *= (u_true && ft()) ? 3 : 1; x <<= (u_false && ft()) ? 3 : 0; o = V(g, x, 0, 10); }", [1, 6, 0, 10]),
    ("inout-copy", "void bump(inout int a, int b) { a += b; }\nvoid main() { int i = 1; bump(i, (u_true && ft()) ? 2 : 0); o = V(g, i, 0, 10); }", [1, 3, 0, 10]),
    ("inout-copy-result", "int bump2(inout int a, int b) { a += b; return a * 2; }\nvoid main() { int i = 1; int r = bump2(i, u_true ? two() : 0); o = V(h, i, r, 10); }", [1, 3, 6, 10]),
    ("inout-index-and-argument", "void bumpf(inout float a, float b) { a += b; }\nvoid main() { vec4 v = vec4(1.0, 2.0, 3.0, 4.0); bumpf(v[two()], (u_true && ft()) ? 2.0 : 0.0); o = V(g, h, v[2], v[1]); }", [1, 1, 5, 2]),
    ("inout-two-arguments", "void swap2(inout int a, inout int b, int c) { int t = a; a = b + c; b = t; }\nvoid main() { int i = 1; int j = 2; swap2(i, j, (u_true && ft()) ? 3 : 0); o = V(g, i, j, 10); }", [1, 5, 1, 10]),
    ("length-in-folded-call", "void main() { int a[3] = int[3](1, 2, 3); int b[3] = int[3](4, 5, 6); int n = max((a = b).length(), 1); o = V(n, a[0], a[1], a[2]); }", [3, 4, 5, 6]),
    ("length-statement", "void main() { int a[3] = int[3](1, 2, 3); int b[3] = int[3](4, 5, 6); (a = b).length(); o = V(a[0], a[1], a[2], 10); }", [4, 5, 6, 10]),
    ("for-all-three", "void main() { int n = 0; int i; for (i = (u_true && ft()) ? 0 : 5; bool b = i < 4 && ft(); i += (b && ft()) ? 1 : 2) { switch (i) { case 1: continue; default: n++; } } o = V(g, i, n, 10); }", [9, 4, 3, 10]),
    ("for-condition-declaration", "void main() { int n = 0; for (int i = 0; bool b = i < 3 && ft(); i += int(b)) { if (i == 1) { continue; } n++; } o = V(g, n, 0, 10); }", [3, 2, 0, 10]),
    ("do-while-and-continue", "void main() { int n = 0; int k = 0; do { k++; if (k == 2) { continue; } n++; } while (u_true && k++ < 6); o = V(k, n, 0, 10); }", [8, 4, 0, 10]),
    ("nested-and-in-and", "void main() { bool b = u_true && (ff() || (u_true && ft())); bool c2 = u_false || (ft() && (u_false || ff())); o = V(g, b, c2, 10); }", [4, 1, 0, 10]),
    ("and-in-index", "void main() { int a[3] = int[3](0, 0, 0); a[(u_true && ft()) ? 1 : 0] = 5; a[(u_false && ft()) ? 1 : 2]++; o = V(g, a[0], a[1], a[2]); }", [1, 0, 5, 1]),
    ("left-effect-before-right", "void main() { int a[3] = int[3](0, 0, 0); int i = 0; a[i++] = i * 2; a[i++] = i * 2; o = V(a[0], a[1], a[2], i); }", [2, 4, 0, 2]),
    ("left-effect-compound", "void main() { int a[3] = int[3](1, 1, 1); int i = 0; a[i++] += i; a[i++] += i; o = V(a[0], a[1], a[2], i); }", [2, 3, 1, 2]),
    ("left-effect-swizzle", "void main() { vec4 v[2] = vec4[2](vec4(0), vec4(0)); int i = 0; v[i++].xy = vec2(i, i + 1); o = V(v[0].x, v[0].y, v[1].x, i); }", [1, 2, 0, 1]),
    ("left-effect-call", "int next() { return ++g; }\nvoid main() { int a[4] = int[4](0, 0, 0, 0); a[next()] = g; a[next()] = g + 3; o = V(a[0], a[1], a[2], g); }", [0, 1, 5, 2]),
    ("left-effect-in-a-loop", "void main() { float v[4]; int n = 0; while (n < 4) v[n++] = float(n); o = V(v[0], v[1], v[2], v[3]); }", [1, 2, 3, 4]),
    ("left-index-before-right", "void main() { int a[3] = int[3](0, 0, 0); int i = 0; a[i] = (u_true && ft()) ? (i = 2) : 0; o = V(a[0], a[1], a[2], i); }", [2, 0, 0, 2]),
    ("stable-operand", "void main() { float r = float(u_one) * 2.0 + (u_true ? float(g++) : 0.0) + float(g); o = V(g, r, 0, 10); }", [1, 3, 0, 10]),
    ("value-indexed", "int[2] mk() { g++; return int[2](g, 5); }\nvoid main() { int x = mk()[(u_true && ft()) ? 0 : 1]; o = V(g, x, 0, 10); }", [2, 1, 0, 10]),
    ("modf-argument", "void main() { float w = 0.0; float f = modf((u_true && ft()) ? 1.5 : 2.5, w); o = V(g, f * 2.0, w, 10); }", [1, 1, 1, 10]),
    ("matrix-index", "void main() { mat2 m = mat2(1.0); int i = 0; m[i][(u_true && ft()) ? (i = 1) : 0] = 3.0; o = V(g, m[0][1], m[1][1], i); }", [1, 3, 1, 1]),
    ("struct-argument", "struct S { int a; int b; };\nint take(S t, int x) { return t.a + t.b + x; }\nvoid main() { S s = S(1, 2); int r = take(s, u_true ? (s.a = 5) : 0); o = V(s.a, r, 0, 10); }", [5, 8, 0, 10]),
    ("array-argument", "int sum(int a[2], int x) { return a[0] + a[1] + x; }\nvoid main() { int a[2] = int[2](1, 2); int r = sum(a, u_true ? (a[0] = 5) : 0); o = V(a[0], r, 0, 10); }", [5, 8, 0, 10]),
    ("sequence-statements", "void main() { int i = 0; i++, u_false && ft(), u_true || ft(), i += 2; int j = (i++, u_true && ft(), i); o = V(g, i, j, 10); }", [1, 4, 4, 10]),
    ("return-ternary-assign", "int q = 0;\nint r1() { return (u_true && ft()) ? (q = 4) : (q = 7); }\nvoid main() { int r = r1(); o = V(g, q, r, 10); }", [1, 4, 4, 10]),
    ("length-const", "int[2] mk() { g++; return int[2](1, 2); }\nvoid main() { const int n = mk().length(); o = V(g, n, 0, 10); }", [1, 2, 0, 10]),
];

/// The GLSL ES 1.00 cases. The last five have a `?:` of calls without a
/// result, which a WebGL 1 context takes and Apple's compiler does not.
#[rustfmt::skip]
const CASES_100: &[Case] = &[
    ("essl1-and", "void main() { bool b = u_false && ft(); bool c2 = u_true || ff(); o = V(g, b, c2, 10); }", [0, 0, 1, 10]),
    ("essl1-ternary", "void main() { int r = u_true ? 3 : two(); int s = u_false ? two() : 4; o = V(h, r, s, 10); }", [0, 3, 4, 10]),
    ("essl1-loop-body", "void main() { int n = 0; for (int i = 0; i < 4; i++) { if (u_false && ft()) { n++; } n += (u_true ? 1 : two()); } o = V(g, h, n, 10); }", [0, 0, 4, 10]),
    ("essl1-global-uniform-and", "bool gb = u_false && u_true;\nint gi = u_true ? 3 : u_one;\nvoid main() { o = V(gb, gi, 0, 10); }", [0, 3, 0, 10]),
    ("essl1-loop-condition", "void main() { int n = 0; for (int i = 0; i < 4; i++) { n += (u_true && ft()) ? 1 : 0; if (u_false || ff()) { n += 5; } } o = V(g, n, 0, 10); }", [8, 4, 0, 10]),
    ("void-ternary", "void a1() { g += 2; }\nvoid a2() { g += 5; }\nvoid main() { u_true ? a1() : a2(); o = V(g, 0, 0, 10); }", [2, 0, 0, 10]),
    ("void-ternary-sequence", "void a1() { g += 2; }\nvoid a2() { g += 5; }\nvoid main() { u_true ? a1() : a2(); (h++, u_false ? a1() : a2()); o = V(g, h, 0, 10); }", [7, 1, 0, 10]),
    ("void-ternary-pure", "void a1() { }\nvoid a2() { }\nvoid main() { u_true ? a1() : a2(); o = V(3, 0, 0, 10); }", [3, 0, 0, 10]),
    ("void-ternary-constant", "void a1() { }\nvoid main() { true ? a1() : a1(); o = V(3, 0, 0, 10); }", [3, 0, 0, 10]),
    ("void-ternary-nested", "void a1() { g += 1; }\nvoid a2() { }\nvoid main() { u_true ? (u_false ? a2() : a1()) : a2(); (u_false ? a1() : a2(), g += 2); o = V(g, 0, 0, 10); }", [3, 0, 0, 10]),
];

/// The case of the vertex stage: the vertex shader has the expressions and
/// the fragment shader writes its result.
const VERTEX_STAGE: (&str, &str, [u8; 4]) = (
    "#version 300 es
precision highp float;
uniform bool u_true; uniform bool u_false;
in vec2 p;
out vec4 v;
#define V(a, b, c, d) vec4(float(a), float(b), float(c), float(d)) / 10.0
int g = 0; int h = 0;
bool ft() { g++; return true; }
bool ff() { g++; return false; }
int two() { h++; return 2; }
void main() { bool b = u_false && ft(); bool c2 = u_true || ff(); int r = u_true ? 3 : two(); int i = 1; int s = (u_true && ft()) ? i++ : two(); v = V(g, h, r, i + s + int(b) + int(c2)); gl_Position = vec4(p, 0.0, 1.0); }
",
    "#version 300 es
precision highp float;
in vec4 v;
out vec4 o;
void main() { o = v; }
",
    [1, 0, 3, 4],
);

/// The cases in which Chrome 159 on macOS gives other values, with its
/// values (10 is also every larger value). In each of them an operand
/// writes a variable that an operand to its left reads: Chrome reads the
/// variable after the write. swb keeps the order of the specification
/// (§5.8 for the left side of an assignment, §6.1.1 for arguments) and
/// left to right where the specification gives no order (the operands of
/// `+`, the two indices of a matrix element, the read of a compound
/// assignment).
const CHROME: &[(&str, [u8; 4])] = &[
    ("ternary-in-arithmetic", [4, 10, 0, 10]),
    ("ternary-in-call", [4, 8, 0, 10]),
    ("ternary-inout-arg", [8, 0, 0, 10]),
    ("ternary-out-arg-index", [0, 0, 2, 2]),
    ("compound-reads-first", [10, 0, 0, 10]),
    ("left-index-before-right", [0, 0, 2, 2]),
    ("matrix-index", [1, 0, 3, 1]),
    ("struct-argument", [5, 10, 0, 10]),
    ("array-argument", [5, 10, 0, 10]),
    ("index-inout-changed-by-argument", [1, 1, 7, 3]),
    ("index-inout-changed-by-call", [1, 1, 7, 3]),
];

/// One program of the test.
struct Program {
    name: &'static str,
    vertex: String,
    fragment: String,
    webgl1: bool,
    want: [u8; 4],
}

/// Every program of the test.
fn programs() -> Vec<Program> {
    let mut programs = Vec::new();
    for (name, body, want) in CASES {
        programs.push(Program {
            name,
            vertex: VERTEX.to_owned(),
            fragment: format!("{HEAD}{body}\n"),
            webgl1: false,
            want: *want,
        });
    }
    for (name, body, want) in CASES_100 {
        // On Linux the text of a `?:` without a result is GLSL ES 3.00 that
        // a driver need not take (ADR 0180).
        if name.starts_with("void-ternary") && !cfg!(target_os = "macos") {
            continue;
        }
        programs.push(Program {
            name,
            vertex: VERTEX_100.to_owned(),
            fragment: format!("{HEAD_100}{body}\n"),
            webgl1: true,
            want: *want,
        });
    }
    let (vertex, fragment, want) = VERTEX_STAGE;
    programs.push(Program {
        name: "vertex-stage",
        vertex: vertex.to_owned(),
        fragment: fragment.to_owned(),
        webgl1: false,
        want,
    });
    programs
}

/// The checker's limits, as `limits()` of `gpu_process_shaders.rs`: on
/// macOS the dialect that the driver takes and what the browser sets there.
fn limits(webgl1: bool) -> Limits {
    let limits = if cfg!(target_os = "macos") {
        Limits {
            dialect: swb_glsl::Dialect::native(),
            max_texture_image_units: 16,
            max_vertex_texture_image_units: 16,
            max_vertex_uniform_blocks: 14,
            max_fragment_uniform_blocks: 14,
            max_combined_uniform_blocks: 28,
            max_uniform_block_size: 65_536,
            ..Limits::default()
        }
    } else {
        Limits::default()
    };
    if webgl1 {
        Limits {
            webgl1: true,
            token_length: 256,
            ..limits
        }
    } else {
        limits
    }
}

/// The emitted texts of a program, the uniform list of its link, and the
/// locations (indices of the list) and values of its uniforms.
struct Emitted {
    vertex: String,
    fragment: String,
    uniforms: Vec<UniformName>,
    values: Vec<(u32, i32)>,
}

/// Checks and links `program` with the checker. Panics if the checker
/// refuses it: every case is valid.
fn emitted(program: &Program) -> Emitted {
    let limits = limits(program.webgl1);
    let vertex = compile(Stage::Vertex, &program.vertex, &limits);
    let fragment = compile(Stage::Fragment, &program.fragment, &limits);
    let name = program.name;
    assert!(vertex.compiled, "{name}: {}", vertex.log);
    assert!(fragment.compiled, "{name}: {}", fragment.log);
    let mut bindings = Bindings::new();
    bindings.bind(0, "p");
    let linked = link(&vertex, &fragment, &bindings, &limits);
    assert!(linked.linked, "{name}: {}", linked.log);
    let active: Vec<_> = linked
        .uniforms
        .iter()
        .filter(|u| u.block.is_none())
        .collect();
    let values = active
        .iter()
        .enumerate()
        .filter_map(|(index, u)| {
            let (_, value) = UNIFORMS.iter().find(|(n, _)| *n == u.name)?;
            Some((index as u32, *value))
        })
        .collect();
    Emitted {
        vertex: linked
            .vertex
            .expect("a linked program has a vertex text")
            .text,
        fragment: linked
            .fragment
            .expect("a linked program has a fragment text")
            .text,
        uniforms: active
            .iter()
            .map(|u| UniformName {
                name: u.emitted.clone(),
                size: 1,
            })
            .collect(),
        values,
    }
}

fn record(channel: &mut Channel, context: u32, commands: &[Command<'_>]) {
    for command in commands {
        channel.record(context, command).expect("a record");
    }
}

/// A context with a rectangle over the whole canvas as attribute 0.
fn setup(channel: &mut Channel) -> u32 {
    let attributes = ContextAttributes {
        alpha: true,
        depth: false,
        stencil: false,
        antialias: false,
        preserve_drawing_buffer: true,
    };
    let context = channel
        .create_context(attributes, SIZE, SIZE)
        .expect("a context");
    let vertices: Vec<u8> = [
        -1.0f32, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0,
    ]
    .iter()
    .flat_map(|v| v.to_le_bytes())
    .collect();
    record(
        channel,
        context,
        &[
            Command::CreateBuffer { buffer: 1 },
            Command::BindBuffer {
                target: BufferTarget::Array,
                buffer: Some(1),
            },
            Command::BufferData {
                target: BufferTarget::Array,
                source: BufferSource::Data(Data::Inline(&vertices)),
                usage: BufferUsage::StaticDraw,
            },
            Command::EnableVertexAttribArray { index: 0 },
            Command::VertexAttribPointer {
                index: 0,
                size: 2,
                kind: AttribType::Float,
                normalized: false,
                stride: 0,
                offset: 0,
            },
        ],
    );
    context
}

/// Records program `id` of `text` (its shaders are `2 * id` and
/// `2 * id + 1`), its uniforms, a clear to transparent black and the draw.
fn draw(channel: &mut Channel, context: u32, id: u32, text: &Emitted) {
    let list = encode_uniform_names(&text.uniforms);
    let mut commands = vec![Command::CreateProgram { program: id }];
    for (shader, kind, source) in [
        (2 * id, ShaderKind::Vertex, &text.vertex),
        (2 * id + 1, ShaderKind::Fragment, &text.fragment),
    ] {
        commands.extend([
            Command::CreateShader { shader, kind },
            Command::CompileShader {
                shader,
                source: Data::Inline(source.as_bytes()),
            },
            Command::AttachShader {
                program: id,
                shader,
            },
        ]);
    }
    commands.extend([
        Command::LinkProgram {
            program: id,
            uniforms: Data::Inline(&list),
        },
        Command::UseProgram { program: Some(id) },
    ]);
    for (location, value) in &text.values {
        commands.push(Command::Uniform {
            location: *location,
            values: UniformValues::Int {
                components: 1,
                values: vec![*value],
            },
        });
    }
    commands.extend([
        Command::Clear {
            mask: COLOR_BUFFER_BIT,
        },
        Command::DrawArrays {
            mode: DrawMode::Triangles,
            first: 0,
            count: 6,
        },
    ]);
    record(channel, context, &commands);
}

/// The four values of the pixel in the middle of the drawing buffer.
fn values(channel: &mut Channel, context: u32) -> [u8; 4] {
    let image = channel
        .read(
            context,
            ReadRequest::DrawingBuffer { offset: 0 },
            u64::from(SIZE * SIZE * 4),
        )
        .expect("a canvas read");
    let i = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    let tenths = |byte: u8| ((f32::from(byte) / 25.5).round()) as u8;
    [
        tenths(image[i]),
        tenths(image[i + 1]),
        tenths(image[i + 2]),
        tenths(image[i + 3]),
    ]
}

/// Draws every program on `host` and compares the values.
fn run(host: &GpuHost) {
    let programs = programs();
    for (name, _) in CHROME {
        assert!(programs.iter().any(|p| p.name == *name), "{name}");
    }
    let mut channel = Channel::new(host);
    let context = setup(&mut channel);
    let (mut failures, mut differences) = (Vec::new(), Vec::new());
    for (index, program) in programs.iter().enumerate() {
        let id = index as u32 + 1;
        let text = emitted(program);
        draw(&mut channel, context, id, &text);
        if let Some(sequence) = channel.flush().expect("a flush") {
            channel.wait_completed(sequence).expect("completed");
        }
        let name = program.name;
        let mut linked = true;
        for event in channel.take_events() {
            match event {
                Event::Completed { .. } => {}
                Event::ProgramFailed {
                    shader_log,
                    link_log,
                    ..
                } => {
                    linked = false;
                    failures.push(format!(
                        "{name}: {shader_log} {link_log}\n{}",
                        text.fragment
                    ));
                }
                other => failures.push(format!("{name}: {other:?}")),
            }
        }
        if linked {
            let got = values(&mut channel, context);
            if got != program.want {
                differences.push(format!(
                    "{name}: {got:?}, not {:?}\n{}",
                    program.want, text.fragment
                ));
            }
        }
        record(
            &mut channel,
            context,
            &[
                Command::UseProgram { program: None },
                Command::DeleteShader { shader: 2 * id },
                Command::DeleteShader { shader: 2 * id + 1 },
                Command::DeleteProgram { program: id },
            ],
        );
    }
    println!(
        "expressions with effects: {} programs, {} that the driver refuses, {} with other values",
        programs.len(),
        failures.len(),
        differences.len()
    );
    assert!(!channel.is_lost(context));
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    if cfg!(target_os = "macos") {
        assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    } else {
        // Not measured on Linux (see the module comment).
        println!("{}", differences.join("\n\n"));
    }
}

#[test]
fn expressions_with_effects_have_the_values_of_the_language() {
    let host = GpuHost::for_tests(Some(Path::new(env!("CARGO_BIN_EXE_swb"))), TEST_DEADLINE);
    run(&host);
}

/// The same on Apple's accelerated renderer (the tests of a check run on
/// the software renderer only, ADR 0179).
#[cfg(target_os = "macos")]
#[test]
#[ignore = "by hand: it runs on the GPU of the machine"]
fn expressions_with_effects_on_the_accelerated_renderer() {
    let binary = Path::new(env!("CARGO_BIN_EXE_swb"));
    let mut config = swb_gpu_ipc::HostConfig::for_tests(Some(binary));
    config
        .env
        .push(("SWB_WEBGL_RENDERER".into(), "accelerated".into()));
    let host = GpuHost::new(config);
    let ready = host.ready().expect("the GPU process starts");
    assert!(!ready.renderer.contains("Software"), "{}", ready.renderer);
    run(&host);
}
