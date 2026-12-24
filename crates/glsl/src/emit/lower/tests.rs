//! The text of each form that `lower.rs` writes (ADR 0185). What the
//! statements do on Apple's compiler is tested through the GPU process
//! (`crates/swb/tests/gpu_process_shader_effects.rs`).

use serde_json::Value;

use super::super::effects::Effects;
use crate::{Dialect, Extensions, Limits, Stage, compile};

/// The start of each shader: `t` is `_ut`, `u` is `_uu`, `g` is `_l3`, and
/// `f`, which has an effect, is `_f0`.
const HEAD: &str = "#version 300 es\nprecision mediump float;\nout vec4 o;\nuniform bool t;\nuniform int u;\nint g;\nbool f() { g++; return true; }\n";

fn apple() -> Limits {
    Limits {
        dialect: Dialect::AppleGl410,
        ..Limits::default()
    }
}

/// The emitted text of the fragment shader `source`.
#[track_caller]
fn emitted(source: &str, limits: &Limits) -> String {
    let shader = compile(Stage::Fragment, source, limits);
    assert!(shader.compiled, "{}", shader.log);
    crate::emit(&shader, limits).expect("emitted").text
}

/// The text without line breaks and indentation.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What the emitter wrote for [`HEAD`], `globals` and a `main` with
/// `body`, each in one line: the text of `globals`, and the statements of
/// `main`.
#[track_caller]
fn both(globals: &str, body: &str) -> (String, String) {
    let source = format!("{HEAD}{globals}void main() {{ {body} }}\n");
    let text = flat(&emitted(&source, &apple()));
    let (_, rest) = text
        .split_once("bool _f0() { _l3++; return true; return false; } ")
        .expect("the function of the head");
    let (functions, main) = rest.rsplit_once("void main() { ").expect("main");
    let main = main.strip_suffix(" }").expect("the end of main");
    (functions.trim().to_owned(), main.to_owned())
}

/// The statements of `main` ([`both`]).
#[track_caller]
fn stmts(globals: &str, body: &str) -> String {
    both(globals, body).1
}

/// `a && b` with an effect in `b`: a temporary and `if`.
#[test]
fn and_in_a_declaration() {
    assert_eq!(
        stmts("", "bool a = t && f();"),
        "bool _w0 = _ut; if (_w0) { _w0 = _f0(); } bool _l4 = _w0;"
    );
}

/// `a || b`: the same with `if (!...)`.
#[test]
fn or_in_a_declaration() {
    assert_eq!(
        stmts("", "bool a = t || f();"),
        "bool _w0 = _ut; if (!_w0) { _w0 = _f0(); } bool _l4 = _w0;"
    );
}

/// A chain of `&&` and `||` uses the temporary of its left operand again.
#[test]
fn a_chain_keeps_one_temporary() {
    assert_eq!(
        stmts("", "bool a = t && f() && f() || f();"),
        "bool _w0 = _ut; if (_w0) { _w0 = _f0(); } if (_w0) { _w0 = _f0(); } if (!_w0) { _w0 = _f0(); } bool _l4 = _w0;"
    );
}

/// A right operand that is such an expression itself: its statements are in
/// the `if`.
#[test]
fn nested_right() {
    assert_eq!(
        stmts("", "bool a = t && (f() || (t && f()));"),
        "bool _w0 = _ut; if (_w0) { bool _w1 = _f0(); if (!_w1) { bool _w2 = _ut; if (_w2) { _w2 = _f0(); } _w1 = _w2; } _w0 = _w1; } bool _l4 = _w0;"
    );
}

/// Without an effect in the right operand the text stays.
#[test]
fn no_effect_on_the_right() {
    assert_eq!(
        stmts("", "bool a = f() && t; bool b = t || u > 1;"),
        "bool _l4 = _f0() && _ut; bool _l5 = _ut || _uu > 1;"
    );
}

/// A statement needs no value: `if` alone; a branch of `?:` without an
/// effect is left out.
#[test]
fn statements_have_no_temporary() {
    assert_eq!(
        stmts(
            "",
            "t && f(); t || f(); t ? g++ : g--; t ? g++ : 0; t ? 0 : g--;"
        ),
        "if (_ut) { _f0(); } if (!_ut) { _f0(); } if (_ut) { _l3++; } else { _l3--; } if (_ut) { _l3++; } if (!_ut) { _l3--; }"
    );
}

/// `c ? a : b` with an effect in a branch.
#[test]
fn ternary_value() {
    assert_eq!(
        stmts("", "int a = t ? g++ : g--;"),
        "mediump int _w0; if (_ut) { _w0 = _l3++; } else { _w0 = _l3--; } mediump int _l4 = _w0;"
    );
}

/// Statements in the condition of `?:` alone: the `?:` stays.
#[test]
fn ternary_condition_alone() {
    assert_eq!(
        stmts("", "int a = (t && f()) ? 1 : 2;"),
        "bool _w0 = _ut; if (_w0) { _w0 = _f0(); } mediump int _l4 = _w0 ? 1 : 2;"
    );
}

/// `.length()` of an expression with an effect: the expression as a
/// statement, and the size; also where the checker folded a call with it.
#[test]
fn length_of_an_assignment() {
    assert_eq!(
        stmts(
            "",
            "float a[2]; float b[2]; int n = (a = b).length(); int k = max((a = b).length(), 1); (a = b).length();"
        ),
        "mediump float _l4[2] = _z0(); mediump float _l5[2] = _z0(); _l4 = _l5; mediump int _l6 = 2; _l4 = _l5; mediump int _l7 = 2; _l4 = _l5;"
    );
}

/// An operand before the one with statements is read first.
#[test]
fn earlier_operands_get_temporaries() {
    assert_eq!(
        stmts("", "int x = 1; int y = x + (t ? (x = 4) : 0) + x;"),
        "mediump int _l4 = 1; mediump int _w0 = _l4; mediump int _w1; if (_ut) { _w1 = _l4 = 4; } else { _w1 = 0; } mediump int _l5 = _w0 + _w1 + _l4;"
    );
}

/// Constants, uniforms, inputs and built-in functions of them keep their
/// place.
#[test]
fn stable_operands_get_none() {
    let (functions, main) = both(
        "uniform float w;\nin float v;\n",
        "const float c = 2.0; float y = w * c + v + sin(w) + (t ? float(g++) : 0.0);",
    );
    assert_eq!(
        functions,
        "uniform mediump float _uw; in mediump float _uv;"
    );
    assert_eq!(
        main,
        "const mediump float _l6 = 2.0; mediump float _w0; if (_ut) { _w0 = float(_l3++); } else { _w0 = 0.0; } mediump float _l7 = _uw * _l6 + _uv + sin(_uw) + _w0;"
    );
}

/// The left side of an assignment is evaluated first (GLSL ES 3.00 §5.8):
/// an index that can change gets a temporary.
#[test]
fn left_side_first() {
    assert_eq!(
        stmts(
            "",
            "int a[4]; a[g] = (t && f()) ? 1 : 0; a[u] = (t && f()) ? 1 : 0; a[2] = (t && f()) ? 1 : 0;"
        ),
        "mediump int _l4[4] = _z0(); mediump int _w0 = _l3; bool _w1 = _ut; if (_w1) { _w1 = _f0(); } _l4[clamp(_w0, 0, 3)] = _w1 ? 1 : 0; bool _w2 = _ut; if (_w2) { _w2 = _f0(); } _l4[clamp(_uu, 0, 3)] = _w2 ? 1 : 0; bool _w3 = _ut; if (_w3) { _w3 = _f0(); } _l4[2] = _w3 ? 1 : 0;"
    );
}

/// An index with an effect is evaluated before a right side that can see
/// the effect. With a stable right side the order does not show, and the
/// assignment stays as it is.
#[test]
fn left_effect_before_the_right_side() {
    assert_eq!(
        stmts(
            "",
            "int a[4]; a[g++] = g; a[g++] = 2; a[g++] += g; a[u] = g++;"
        ),
        "mediump int _l4[4] = _z0(); mediump int _w0 = _l3++; _l4[clamp(_w0, 0, 3)] = _l3; _l4[clamp(_l3++, 0, 3)] = 2; mediump int _w1 = _l3++; mediump int _w2 = _l4[clamp(_w1, 0, 3)]; _l4[clamp(_w1, 0, 3)] = _w2 + _l3; _l4[clamp(_uu, 0, 3)] = _l3++;"
    );
}

/// A compound assignment reads its left side before the right side runs.
#[test]
fn compound_assignment_reads_first() {
    assert_eq!(
        stmts(
            "",
            "int x = 1; x += (t && f()) ? 1 : 0; x <<= (t && f()) ? 1 : 0;"
        ),
        "mediump int _l4 = 1; mediump int _w0 = _l4; bool _w1 = _ut; if (_w1) { _w1 = _f0(); } _l4 = _w0 + (_w1 ? 1 : 0); mediump int _w2 = _l4; bool _w3 = _ut; if (_w3) { _w3 = _f0(); } _l4 = _w2 << (_w3 ? 1 : 0);"
    );
}

/// Statements in an index: the place stays; a value that is indexed gets a
/// temporary.
#[test]
fn index_with_statements() {
    assert_eq!(
        stmts(
            "",
            "int a[4]; a[(t && f()) ? 1 : 0]++; int b = ivec2(g)[0 + ((t && f()) ? 1 : 0)];"
        ),
        "mediump int _l4[4] = _z0(); bool _w0 = _ut; if (_w0) { _w0 = _f0(); } _l4[clamp(_w0 ? 1 : 0, 0, 3)]++; mediump ivec2 _w1 = ivec2(_l3); bool _w2 = _ut; if (_w2) { _w2 = _f0(); } mediump int _l5 = _w1[clamp(0 + (_w2 ? 1 : 0), 0, 1)];"
    );
}

/// A call that is indexed is evaluated before the index.
#[test]
fn value_that_is_indexed() {
    let (functions, main) = both(
        "struct S { int b[2]; };\nS mk() { g++; return S(int[2](1, 2)); }\n",
        "int m = mk().b[(t && f()) ? 0 : 1];",
    );
    assert_eq!(
        functions,
        "_t0 _f1() { _l3++; return _t0(int[2](1, 2)); return _z1(); }"
    );
    assert_eq!(
        main,
        "_t0 _w0 = _f1(); bool _w1 = _ut; if (_w1) { _w1 = _f0(); } mediump int _l4 = _w0._ub[clamp(_w1 ? 0 : 1, 0, 1)];"
    );
}

/// An `inout` argument with an effect in its index: the index gets a
/// temporary (Apple's compiler evaluates it twice). Without an effect in it
/// the call stays.
#[test]
fn inout_argument_with_an_effect() {
    let (functions, main) = both(
        "void io(inout float x, out int k, int j) { x += 1.0; k = j; }\nint idx() { return g++; }\n",
        "vec4 v = vec4(0.0); int k; io(v[idx()], k, 3); io(v.x, k, idx());",
    );
    assert_eq!(
        functions,
        "void _f1(inout mediump float _l4, out mediump int _l5, mediump int _l6) { _l4 += 1.0; _l5 = _l6; } mediump int _f2() { return _l3++; return 0; }"
    );
    assert_eq!(
        main,
        "mediump vec4 _l7 = vec4(0.0); mediump int _l8 = 0; mediump int _w0 = _f2(); _f1(_l7[clamp(_w0, 0, 3)], _l8, 3); _f1(_l7.x, _l8, _f2());"
    );
}

/// An `inout` argument before an argument with statements is read where it
/// stands and written back after the call; an `out` argument keeps its
/// place.
#[test]
fn inout_argument_before_statements() {
    let (functions, main) = both(
        "void io(inout float x, out int k, int j) { x += 1.0; k = j; }\nfloat fio(inout float x, out int k, int j) { return x; }\n",
        "vec4 v = vec4(0.0); int k[2]; io(v[g], k[g], (t && f()) ? 1 : 2); float r = fio(v.x, k[1], (t && f()) ? 1 : 2);",
    );
    assert_eq!(
        functions,
        "void _f1(inout mediump float _l4, out mediump int _l5, mediump int _l6) { _l4 += 1.0; _l5 = _l6; } mediump float _f2(inout mediump float _l7, out mediump int _l8, mediump int _l9) { return _l7; return 0.0; }"
    );
    assert_eq!(
        main,
        "mediump vec4 _l10 = vec4(0.0); mediump int _l11[2] = _z0(); mediump int _w0 = _l3; mediump float _w1 = _l10[clamp(_w0, 0, 3)]; mediump int _w2 = _l3; bool _w3 = _ut; if (_w3) { _w3 = _f0(); } _f1(_w1, _l11[clamp(_w2, 0, 1)], _w3 ? 1 : 2); _l10[clamp(_w0, 0, 3)] = _w1; mediump float _w4 = _l10.x; bool _w5 = _ut; if (_w5) { _w5 = _f0(); } mediump float _w6 = _f2(_w4, _l11[1], _w5 ? 1 : 2); _l10.x = _w4; mediump float _l12 = _w6;"
    );
}

/// The arguments of a user function from left to right (GLSL ES 3.00
/// §6.1.1).
#[test]
fn arguments_in_order() {
    let (functions, main) = both(
        "int add(int a, int b, int c) { return a + b + c; }\n",
        "int x = 1; int r = add(x, (t && f()) ? (x = 7) : 0, x++);",
    );
    assert_eq!(
        functions,
        "mediump int _f1(mediump int _l4, mediump int _l5, mediump int _l6) { return _l4 + _l5 + _l6; return 0; }"
    );
    assert_eq!(
        main,
        "mediump int _l7 = 1; mediump int _w0 = _l7; bool _w1 = _ut; if (_w1) { _w1 = _f0(); } mediump int _w2; if (_w1) { _w2 = _l7 = 7; } else { _w2 = 0; } mediump int _l8 = _f1(_w0, _w2, _l7++);"
    );
}

/// The arguments of built-in functions and constructors; the second
/// argument of `modf` is a place.
#[test]
fn built_in_and_constructor_arguments() {
    assert_eq!(
        stmts(
            "",
            "float x = 1.0; float y = max(x, (t && f()) ? (x = 2.0) : 0.0); vec3 v = vec3(x, (t || f()) ? 1.0 : 0.0, x); float w; float z = modf((t && f()) ? 1.5 : 2.5, w);"
        ),
        "mediump float _l4 = 1.0; mediump float _w0 = _l4; bool _w1 = _ut; if (_w1) { _w1 = _f0(); } mediump float _w2; if (_w1) { _w2 = _l4 = 2.0; } else { _w2 = 0.0; } mediump float _l5 = max(_w0, _w2); mediump float _w3 = _l4; bool _w4 = _ut; if (!_w4) { _w4 = _f0(); } mediump vec3 _l6 = vec3(_w3, _w4 ? 1.0 : 0.0, _l4); mediump float _l7 = 0.0; bool _w5 = _ut; if (_w5) { _w5 = _f0(); } mediump float _l8 = modf(_w5 ? 1.5 : 2.5, _l7);"
    );
}

/// The sequence operator: the left side is a statement.
#[test]
fn sequence() {
    assert_eq!(
        stmts("", "int x = (g++, t && f(), g); x++, t && f(), x--;"),
        "_l3++; if (_ut) { _f0(); } mediump int _l4 = _l3; _l4++; if (_ut) { _f0(); } _l4--;"
    );
}

/// `return`, `if`, `else if` and `switch` get the statements before them.
#[test]
fn return_if_and_switch() {
    let (functions, main) = both(
        "int r() { return (t && f()) ? 1 : 0; }\n",
        "if (t && f()) { g++; } else if (t || f()) { g--; } switch ((t && f()) ? 1 : 0) { case 1: g++; break; default: break; }",
    );
    assert_eq!(
        functions,
        "mediump int _f1() { bool _w0 = _ut; if (_w0) { _w0 = _f0(); } return _w0 ? 1 : 0; return 0; }"
    );
    assert_eq!(
        main,
        "bool _w1 = _ut; if (_w1) { _w1 = _f0(); } if (_w1) { _l3++; } else { bool _w2 = _ut; if (!_w2) { _w2 = _f0(); } if (_w2) { _l3--; } } bool _w3 = _ut; if (_w3) { _w3 = _f0(); } switch (_w3 ? 1 : 0) { case 1: _l3++; break; default: break; }"
    );
}

/// A declaration with several declarators: one declaration each.
#[test]
fn declarators_are_split() {
    assert_eq!(
        stmts("", "int a = 1, b = (t && f()) ? a : 2, c;"),
        "mediump int _l4 = 1; bool _w0 = _ut; if (_w0) { _w0 = _f0(); } mediump int _l5 = _w0 ? _l4 : 2; mediump int _l6 = 0;"
    );
}

/// `while`: the condition is a test at the start of the body.
#[test]
fn while_loop() {
    assert_eq!(
        stmts("", "int i = 0; while (i < 3 && f()) { i++; }"),
        "mediump int _l4 = 0; while (true) { bool _w0 = _l4 < 3; if (_w0) { _w0 = _f0(); } if (!_w0) { break; } { _l4++; } }"
    );
}

/// A declaration in the condition of `while`.
#[test]
fn while_with_a_declaration() {
    assert_eq!(
        stmts(
            "",
            "int i = 0; while (bool b = i < 3 && f()) { i++; if (b) continue; }"
        ),
        "mediump int _l4 = 0; while (true) { bool _w0 = _l4 < 3; if (_w0) { _w0 = _f0(); } bool _l5 = _w0; if (!_l5) { break; } { _l4++; if (_l5) { continue; } } }"
    );
}

/// `do`: the test stands at the end of the body.
#[test]
fn do_loop() {
    assert_eq!(
        stmts("", "int i = 0; do { i++; } while (i < 3 && f());"),
        "mediump int _l4 = 0; while (true) { { _l4++; } bool _w0 = _l4 < 3; if (_w0) { _w0 = _f0(); } if (!_w0) { break; } }"
    );
}

/// `do` with a `continue`: the test stands at the start, behind a flag, so
/// that the `continue` reaches it.
#[test]
fn do_loop_with_continue() {
    assert_eq!(
        stmts(
            "",
            "int i = 0; do { i++; if (i == 1) continue; } while (i < 3 && f());"
        ),
        "mediump int _l4 = 0; { bool _w0 = false; while (true) { if (_w0) { bool _w1 = _l4 < 3; if (_w1) { _w1 = _f0(); } if (!_w1) { break; } } _w0 = true; { _l4++; if (_l4 == 1) { continue; } } } }"
    );
}

/// `for`: the condition is a test in the body; the third expression stays,
/// a `continue` reaches it.
#[test]
fn for_condition() {
    assert_eq!(
        stmts(
            "",
            "for (int i = 0; i < 3 && f(); i++) { if (i == 1) continue; g++; }"
        ),
        "for (mediump int _l4 = 0; ; _l4++) { bool _w0 = _l4 < 3; if (_w0) { _w0 = _f0(); } if (!_w0) { break; } { if (_l4 == 1) { continue; } _l3++; } }"
    );
}

/// The third expression of `for` at the end of the body.
#[test]
fn for_third_expression() {
    assert_eq!(
        stmts("", "for (int i = 0; i < 3; (i++, t && f())) { g++; }"),
        "for (mediump int _l4 = 0; _l4 < 3; ) { { _l3++; } _l4++; if (_ut) { _f0(); } }"
    );
}

/// The third expression of `for` with a `continue` in the body: at the
/// start, behind a flag.
#[test]
fn for_third_expression_with_continue() {
    assert_eq!(
        stmts(
            "",
            "for (int i = 0; i < 3; (i++, t && f())) { if (i == 1) continue; g++; }"
        ),
        "{ mediump int _l4 = 0; bool _w0 = false; for (; ; ) { if (_w0) { _l4++; if (_ut) { _f0(); } } _w0 = true; if (!(_l4 < 3)) { break; } { if (_l4 == 1) { continue; } _l3++; } } }"
    );
}

/// The init statement of `for` before the loop, which stays a `for` loop
/// with its condition and third expression.
#[test]
fn for_init() {
    assert_eq!(
        stmts("", "for (int i = (t && f()) ? 0 : 1; i < 3; i++) { g++; }"),
        "{ bool _w0 = _ut; if (_w0) { _w0 = _f0(); } mediump int _l4 = _w0 ? 0 : 1; for (; _l4 < 3; _l4++) { { _l3++; } } }"
    );
}

/// All three parts of `for`, a declaration in the condition, and a
/// `continue` in a `switch`.
#[test]
fn for_with_all_three() {
    assert_eq!(
        stmts(
            "",
            "int i; for (i = (t && f()) ? 0 : 1; bool b = i < 3 && f(); i += (b && f()) ? 1 : 2) { switch (i) { case 1: continue; default: break; } }"
        ),
        "mediump int _l4 = 0; { bool _w0 = _ut; if (_w0) { _w0 = _f0(); } _l4 = _w0 ? 0 : 1; bool _l5 = false; bool _w1 = false; for (; ; ) { if (_w1) { mediump int _w2 = _l4; bool _w3 = _l5; if (_w3) { _w3 = _f0(); } _l4 = _w2 + (_w3 ? 1 : 2); } _w1 = true; bool _w4 = _l4 < 3; if (_w4) { _w4 = _f0(); } _l5 = _w4; if (!_l5) { break; } { { bool _c0 = false; switch (_l4) { case 1: _c0 = true; break; default: break; } if (_c0) { continue; } } } } }"
    );
}

/// A loop whose header has no such expression keeps its form, whatever its
/// body has.
#[test]
fn loops_without_such_expressions_stay() {
    assert_eq!(
        stmts(
            "",
            "for (int i = 0; i < 3 && t; i++) { if (t && f()) { g++; } } int j = 0; while (j < 3) { j++; } do { j--; } while (j > 0);"
        ),
        "for (mediump int _l4 = 0; _l4 < 3 && _ut; _l4++) { bool _w0 = _ut; if (_w0) { _w0 = _f0(); } if (_w0) { _l3++; } } mediump int _l5 = 0; while (_l5 < 3) { _l5++; } do { _l5--; } while (_l5 > 0);"
    );
}

/// The effects of user functions: a write of a global, through a call (also
/// of a function that is defined later), `discard`, an `out` parameter. A
/// function without one stays in the expression.
#[test]
fn function_effects() {
    let (functions, main) = both(
        "int h;\nbool pure(int a) { int b = a; b++; return b > 0; }\nbool writes() { h = 1; return true; }\nbool calls() { return writes(); }\nbool discards() { if (h > 0) { discard; } return true; }\nbool out1(out int a) { a = 1; return true; }\nbool later();\nbool early() { return later(); }\nbool later() { h++; return true; }\n",
        "int k; bool a = t && pure(1); bool b = t && writes(); bool c = t && calls(); bool d = t && discards(); bool e = t && out1(k); bool e2 = t && early();",
    );
    assert_eq!(
        functions,
        "mediump int _l4 = 0; bool _f1(mediump int _l5) { mediump int _l6 = _l5; _l6++; return _l6 > 0; return false; } bool _f2() { _l4 = 1; return true; return false; } bool _f3() { return _f2(); return false; } bool _f4() { if (_l4 > 0) { discard; } return true; return false; } bool _f5(out mediump int _l7) { _l7 = 1; return true; return false; } bool _f6(); bool _f7() { return _f6(); return false; } bool _f6() { _l4++; return true; return false; }"
    );
    assert_eq!(
        main,
        "mediump int _l8 = 0; bool _l9 = _ut && _f1(1); bool _w0 = _ut; if (_w0) { _w0 = _f2(); } bool _l10 = _w0; bool _w1 = _ut; if (_w1) { _w1 = _f3(); } bool _l11 = _w1; bool _w2 = _ut; if (_w2) { _w2 = _f4(); } bool _l12 = _w2; bool _w3 = _ut; if (_w3) { _w3 = _f5(_l8); } bool _l13 = _w3; bool _w4 = _ut; if (_w4) { _w4 = _f7(); } bool _l14 = _w4;"
    );
}

/// A sampler has no temporary.
#[test]
fn sampler_arguments() {
    let (functions, main) = both(
        "uniform sampler2D s;\nfloat tex(sampler2D p, float x) { return texture(p, vec2((t && f()) ? x : 0.0)).r; }\n",
        "float a = tex(s, (t && f()) ? 1.0 : 0.0);",
    );
    assert_eq!(
        functions,
        "uniform lowp sampler2D _us; mediump float _f1(lowp sampler2D _l5, mediump float _l6) { bool _w0 = _ut; if (_w0) { _w0 = _f0(); } return texture(_l5, vec2(_w0 ? _l6 : 0.0)).r; return 0.0; }"
    );
    assert_eq!(
        main,
        "bool _w1 = _ut; if (_w1) { _w1 = _f0(); } mediump float _l7 = _f1(_us, _w1 ? 1.0 : 0.0);"
    );
}

/// Parentheses by precedence around the texts of operands.
#[test]
fn precedence() {
    assert_eq!(
        stmts(
            "",
            "int x = 1; int a = -((t && f()) ? 1 : 2) * (x + ((t && f()) ? 1 : 2)); bool b = !(t && f()); int c = (x = (t && f()) ? 1 : 2) + 1;"
        ),
        "mediump int _l4 = 1; bool _w0 = _ut; if (_w0) { _w0 = _f0(); } int _w1 = -(_w0 ? 1 : 2); mediump int _w2 = _l4; bool _w3 = _ut; if (_w3) { _w3 = _f0(); } mediump int _l5 = _w1 * (_w2 + (_w3 ? 1 : 2)); bool _w4 = _ut; if (_w4) { _w4 = _f0(); } bool _l6 = !_w4; bool _w5 = _ut; if (_w5) { _w5 = _f0(); } mediump int _l7 = (_l4 = _w5 ? 1 : 2) + 1;"
    );
}

/// The text for GLSL ES 3.00 does not change: the driver there evaluates
/// these expressions as the language says.
#[test]
fn the_text_of_glsl_es_stays() {
    let source = format!(
        "{HEAD}void main() {{ bool a = t && f(); int n = t ? g++ : g--; while (a || f()) {{ a = true; }} }}\n"
    );
    let text = flat(&emitted(&source, &Limits::default()));
    for part in [
        "bool _l4 = _ut && _f0();",
        "mediump int _l5 = _ut ? _l3++ : _l3--;",
        "while (_l4 || _f0())",
    ] {
        assert!(text.contains(part), "{part:?} is not in\n{text}");
    }
    assert!(!text.contains("_w"), "{text}");
}

/// A shader without such an expression has the text that it had: the
/// same as for GLSL ES 3.00 after the first line.
#[test]
fn a_shader_without_such_an_expression_keeps_its_text() {
    let source = format!(
        "{HEAD}void main() {{ bool a = f() && t; int n = t ? u : g; int x[2]; x[g++] = u; x[n] = g; for (int i = 0; i < 2 || a; i++) {{ g += t ? 1 : 2; }} o = vec4(a ? float(x.length()) : 0.0); }}\n"
    );
    let apple = emitted(&source, &apple());
    let es = emitted(&source, &Limits::default());
    assert!(!apple.contains("_w"), "{apple}");
    assert_eq!(
        apple.split_once('\n').map(|(_, rest)| rest),
        es.split_once('\n').map(|(_, rest)| rest)
    );
}

/// GLSL ES 1.00 in a WebGL 1 context has `?:` of calls without a result:
/// an `if` whatever stands around it.
#[test]
fn a_ternary_without_a_value() {
    let limits = Limits {
        webgl1: true,
        ..apple()
    };
    let source = "precision mediump float;\nuniform bool t;\nint g;\nvoid a() { g++; }\nvoid b() { g--; }\nvoid main() { t ? a() : b(); (g++, t ? a() : b()); }\n";
    let text = flat(&emitted(source, &limits));
    assert!(
        text.ends_with(
            "if (_ut) { _f0(); } else { _f1(); } _l1++; if (_ut) { _f0(); } else { _f1(); } }"
        ),
        "{text}"
    );
}

/// Apple's compiler refuses a `?:` without a result, so one without an
/// effect is written as statements too: its condition, and a branch that
/// does something.
#[test]
fn a_ternary_without_a_value_and_without_an_effect() {
    let limits = Limits {
        webgl1: true,
        ..apple()
    };
    let source = "precision mediump float;\nuniform bool t;\nint g;\nvoid a() { g++; }\nvoid b() { }\nvoid main() { t ? b() : b(); g++ > 0 ? b() : b(); t ? (t ? b() : a()) : b(); (t ? b() : b(), g--); }\n";
    let text = flat(&emitted(source, &limits));
    assert!(
        text.ends_with("_l1++ > 0; if (_ut) { if (!_ut) { _f0(); } } _l1--; }"),
        "{text}"
    );
    assert!(!text.contains('?'), "{text}");
}

/// The names of the temporaries are the emitter's own: a page's `_w0` is
/// `_l` and a number, as every local name.
#[test]
fn temporaries_do_not_meet_page_names() {
    assert_eq!(
        stmts(
            "uniform bool w0;\n",
            "bool _w0 = w0; bool _w1 = _w0 && f();"
        ),
        "bool _l5 = _uw0; bool _w0 = _l5; if (_w0) { _w0 = _f0(); } bool _l6 = _w0;"
    );
}

/// The text is linear in the tree: each `&&` of a chain adds one `if`, and
/// each operand before statements one declaration.
#[test]
fn the_text_is_linear() {
    let size = |n: usize| {
        let chain = vec!["f()"; n].join(" && ");
        let sum = vec!["(g + (t && f() ? 1 : 0))"; n].join(" + ");
        stmts("", &format!("bool a = {chain}; int b = {sum};")).len()
    };
    let (small, large) = (size(100), size(1000));
    assert!(large < 11 * small, "{small} {large}");
}

/// The recorded shaders of `tests/data`, each in a WebGL 2 and in a WebGL 1
/// context: few have such an expression (29 of the 2,334 that compile,
/// all from the Khronos pages that test these expressions, when this was
/// written). Every other shader is written as before: without such an
/// expression nothing of this module writes a line.
#[test]
fn few_recorded_shaders_have_such_an_expression() {
    let data = |file: &str| -> Value {
        let path = format!("{}/tests/data/{file}", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(path).expect("the data file exists");
        serde_json::from_str(&text).expect("the data file is JSON")
    };
    let webgl1 = Limits {
        webgl1: true,
        token_length: 256,
        extensions: Extensions {
            standard_derivatives: true,
            shader_texture_lod: true,
            frag_depth: true,
            draw_buffers: true,
        },
        ..apple()
    };
    let mut sources: Vec<(Stage, String)> = Vec::new();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    for (file, key) in [
        ("khronos-glsl3.json", "compiles"),
        ("chrome159-essl1.json", "compile"),
        ("chrome159-uniform-blocks.json", "compile"),
        ("chromium-webgl-design.json", "compile"),
    ] {
        for c in data(file)[key].as_array().expect("a list") {
            let stage = if c["stage"] == "vertex" {
                Stage::Vertex
            } else {
                Stage::Fragment
            };
            sources.push((stage, text(&c["source"])));
        }
    }
    for (file, key) in [
        ("chrome159-essl1.json", "link"),
        ("chrome159-uniform-blocks.json", "link"),
        ("chromium-webgl-design.json", "link"),
        ("chromium-webgl-design.json", "link_rules"),
    ] {
        for c in data(file)[key].as_array().expect("a list") {
            sources.push((Stage::Vertex, text(&c["vertex"])));
            sources.push((Stage::Fragment, text(&c["fragment"])));
        }
    }
    let (mut compiled, mut with) = (0, 0);
    for (stage, source) in &sources {
        for limits in [&apple(), &webgl1] {
            let shader = compile(*stage, source, limits);
            let (Some(tree), Some(info)) = (&shader.tree, &shader.info) else {
                continue;
            };
            compiled += 1;
            with += usize::from(Effects::new(tree, info).is_some());
        }
    }
    assert!(compiled > 2000, "{compiled}");
    assert!(with > 0 && with * 50 < compiled, "{with} of {compiled}");
}
