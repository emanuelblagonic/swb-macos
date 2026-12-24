//! Tests of the preprocessor: directives, macro expansion, `#if`
//! arithmetic, `#line`, and their errors.

use super::*;

/// The macro-expanded tokens of `body` after a `#version 300 es` line,
/// joined by spaces; or the first error as `S:L: 'token' : message`.
fn expand_stage(stage: Stage, body: &str) -> Result<String, String> {
    let src = format!("#version 300 es\n{body}");
    let limits = Limits::default();
    let mut pp = Preprocessor::new(&src, stage, &limits);
    let show = |e: Diagnostic| match e.location {
        Some(l) => format!("{}:{}: '{}' : {}", l.string, l.line, e.token, e.message),
        None => e.message,
    };
    assert_eq!(pp.start().map_err(show)?, Start::Version300);
    let mut out = Vec::new();
    loop {
        let t = pp.next().map_err(show)?;
        if t.kind == PpKind::Eof {
            return Ok(out.join(" "));
        }
        out.push(t.text(&pp.names).into_owned());
    }
}

fn expand(body: &str) -> Result<String, String> {
    expand_stage(Stage::Vertex, body)
}

fn ok(body: &str) -> String {
    expand(body).unwrap_or_else(|e| panic!("{body:?}: {e}"))
}

fn err(body: &str) -> String {
    expand(body).expect_err(body)
}

#[test]
fn object_like_macros() {
    assert_eq!(ok("#define A 1 + 2\nA * A"), "1 + 2 * 1 + 2");
    assert_eq!(ok("#define E\na E b"), "a b");
    assert_eq!(ok("#define A B\n#define B C\nA"), "C");
    // A name inside its own expansion stays (C++ rule).
    assert_eq!(ok("#define A B\n#define B A\nA B"), "A B");
    assert_eq!(ok("#define A A + 1\nA"), "A + 1");
    assert_eq!(ok("#define A 1\n#undef A\nA"), "A");
    assert_eq!(ok("#undef NOTHING\nx"), "x");
}

#[test]
fn function_like_macros() {
    assert_eq!(ok("#define F(a, b) a - b\nF(1, 2)"), "1 - 2");
    assert_eq!(ok("#define F(a) [a]\nF((1, 2))"), "[ ( 1 , 2 ) ]");
    assert_eq!(ok("#define F() 7\nF()"), "7");
    assert_eq!(ok("#define F(a) <a>\nF()"), "< >");
    // Without `(` the name stays; a space before `(` makes it object-like.
    assert_eq!(ok("#define F(a) a\nF + 1"), "F + 1");
    assert_eq!(ok("#define F (a) a\nF"), "( a ) a");
    // Nested calls of the same macro: arguments expand first.
    assert_eq!(
        ok("#define M(a, b) (a > b ? a : b)\nM(M(1, 2), 3)").replace(' ', ""),
        "((1>2?1:2)>3?(1>2?1:2):3)"
    );
    // A call across lines in text.
    assert_eq!(ok("#define F(a) a\nF\n(9)"), "9");
    // A macro name that the expansion makes, called with tokens after it.
    assert_eq!(ok("#define F(a) a + 1\n#define G F\nG(2)"), "2 + 1");
    // A function-like name inside its own expansion is not expanded again.
    assert_eq!(ok("#define f(x) x f\nf(1)(2)"), "1 f ( 2 )");
    assert_eq!(ok("#define L __LINE__\nL\nL"), "3 4");
}

#[test]
fn macro_errors() {
    assert_eq!(
        err("#define F(a, b) a\nF(1)"),
        "0:3: 'F' : Not enough arguments for macro"
    );
    assert_eq!(
        err("#define F(a) a\nF(1, 2)"),
        "0:3: 'F' : Too many arguments for macro"
    );
    assert_eq!(
        err("#define F() 1\nF(2)"),
        "0:3: 'F' : Too many arguments for macro"
    );
    assert_eq!(
        err("#define F(a) a\nF(1"),
        "0:3: 'F' : unterminated macro invocation"
    );
    assert_eq!(
        err("#define F(a) a\nF(1\n#define X\n)"),
        "0:3: 'F' : unterminated macro invocation"
    );
    assert_eq!(
        err("#define F(a) a\n#if F(1\n#endif"),
        "0:3: 'F' : unterminated macro invocation"
    );
    assert_eq!(
        err("#define F(a, a) a"),
        "0:2: 'a' : duplicate macro parameter name"
    );
    assert_eq!(err("#define F(a b) a"), "0:2: 'b' : unexpected token");
    assert_eq!(err("#define"), "0:2: '' : unexpected token");
    assert_eq!(
        err("#define A 1\n#define A 2"),
        "0:3: 'A' : macro redefined"
    );
    assert_eq!(ok("#define A 1 + 2\n#define A 1 /* c */ + 2\nA"), "1 + 2");
    assert_eq!(
        err("#define GL_A 1"),
        "0:2: 'GL_A' : macro name is reserved"
    );
    assert_eq!(
        err("#define defined"),
        "0:2: 'defined' : macro name is reserved"
    );
    assert_eq!(
        err("#define __FILE__ 2"),
        "0:2: '__FILE__' : predefined macro redefined"
    );
    assert_eq!(
        err("#undef __VERSION__"),
        "0:2: '__VERSION__' : predefined macro undefined"
    );
    let params: Vec<String> = (0..257).map(|i| format!("p{i}")).collect();
    let many = format!("#define F({}) 1", params.join(","));
    assert_eq!(err(&many), "0:2: 'p256' : more than 256 macro parameters");
    let name = "N".repeat(1025);
    assert_eq!(
        err(&format!("#define {name} 1")),
        format!("0:2: '{name}' : token too long")
    );
}

#[test]
fn macro_name_warnings() {
    let src = "#version 300 es\n#define a__b 1\n#define _x 2\n";
    let limits = Limits::default();
    let mut pp = Preprocessor::new(src, Stage::Vertex, &limits);
    pp.start().expect("version");
    while pp.next().expect("no error").kind != PpKind::Eof {}
    assert_eq!(pp.warnings.len(), 1);
    assert_eq!(pp.warnings[0].token, "a__b");
}

#[test]
fn predefined_macros() {
    assert_eq!(ok("__LINE__ __FILE__ __VERSION__ GL_ES"), "2 0 300 1");
    assert_eq!(ok("#line 40 7\n__LINE__ __FILE__"), "40 7");
    assert_eq!(
        ok("#if defined(GL_ES) && defined __VERSION__ && __VERSION__ == 300\nyes\n#endif"),
        "yes"
    );
}

#[test]
fn conditionals() {
    assert_eq!(ok("#if 1\na\n#else\nb\n#endif"), "a");
    assert_eq!(ok("#if 0\na\n#elif 2 > 1\nb\n#else\nc\n#endif"), "b");
    assert_eq!(ok("#ifdef X\na\n#endif\n#ifndef X\nb\n#endif"), "b");
    assert_eq!(ok("#define X\n#ifdef X\na\n#endif"), "a");
    // A skipped group: no evaluation, any characters, nested groups.
    assert_eq!(
        ok("#if 0\n#if 1/0\n$ é \"\n#else\nno\n#endif\n#error no\n#endif\nz"),
        "z"
    );
    // Once a group was taken, later #elif are not evaluated.
    assert_eq!(ok("#if 1\na\n#elif 1/0\nb\n#endif"), "a");
    assert_eq!(
        err("#if 1\n#else\n#else\n#endif"),
        "0:4: 'else' : unexpected #else found after #else"
    );
    assert_eq!(
        err("#elif 1"),
        "0:2: 'elif' : unexpected #elif found without a matching #if"
    );
    assert_eq!(
        err("#if 1\n#if 0\n"),
        "0:3: 'if' : unexpected end of file found in conditional block"
    );
    assert_eq!(err("#ifdef 3\n#endif"), "0:2: '3' : unexpected token");
    assert_eq!(
        err("#ifdef A B\n#endif"),
        "0:2: 'B' : unexpected token after conditional expression"
    );
    // Extra tokens after #else and #endif in a skipped group are skipped.
    assert_eq!(ok("#if 0\n#if 1\n#else X\n#endif Y\n#endif\nq"), "q");
}

/// The value of a `#if` expression.
fn eval(expr: &str) -> Result<i64, String> {
    let body =
        format!("#if ({expr}) == 0\nzero\n#else\nnonzero\n#endif\n#if ({expr}) < 0\nneg\n#endif");
    let out = expand(&body)?;
    Ok(match out.as_str() {
        "zero" => 0,
        "nonzero" => 1,
        _ => -1,
    })
}

#[test]
fn if_arithmetic() {
    assert_eq!(eval("1 + 2 * 3 == 7"), Ok(1));
    assert_eq!(eval("(1 + 2) * 3 == 9"), Ok(1));
    assert_eq!(eval("7 / 2 == 3 && 7 % 2 == 1 && -7 / 2 == -3"), Ok(1));
    assert_eq!(
        eval("1 << 4 == 16 && 256 >> 4 == 16 && (5 & 3) == 1 && (5 | 3) == 7 && (5 ^ 3) == 6"),
        Ok(1)
    );
    assert_eq!(
        eval("~0 == -1 && !0 == 1 && !5 == 0 && -(-3) == 3 && +4 == 4"),
        Ok(1)
    );
    assert_eq!(eval("1 < 2 && 2 <= 2 && 3 > 2 && 2 >= 2 && 1 != 2"), Ok(1));
    // 32-bit arithmetic that wraps.
    assert_eq!(eval("2147483647 + 1 < 0"), Ok(1));
    assert_eq!(eval("0xffffffff == -1"), Ok(1));
    assert_eq!(eval("010 == 8 && 0x10 == 16 && 3u == 3"), Ok(1));
    // Short-circuit: the operand that is not evaluated may be anything.
    assert_eq!(eval("0 && UNDEFINED"), Ok(0));
    assert_eq!(eval("1 || 1 / 0"), Ok(1));
    assert_eq!(eval("0 && (1 % 0)"), Ok(0));
    assert_eq!(
        err("#if UNDEFINED\n#endif"),
        "0:2: 'UNDEFINED' : unexpected token after conditional expression"
    );
    assert_eq!(err("#if 1 % 0\n#endif"), "0:2: '1 % 0' : division by zero");
    assert_eq!(err("#if 1.5\n#endif"), "0:2: '1.5' : invalid number");
    assert_eq!(
        err("#if 5000000000\n#endif"),
        "0:2: '5000000000' : integer overflow"
    );
    assert_eq!(
        err("#if (1\n#endif"),
        "0:2: '\n' : unexpected token after conditional expression"
    );
    assert_eq!(
        err("#if 1 +\n#endif"),
        "0:2: 'syntax error' : invalid expression"
    );
    assert_eq!(
        err("#if 1 2\n#endif"),
        "0:2: '2' : unexpected token after conditional expression"
    );
    assert_eq!(err("#if é\n#endif"), "0:2: 'é' : invalid expression");
}

#[test]
fn defined_operator() {
    assert_eq!(eval("defined X"), Ok(0));
    assert_eq!(ok("#define X\n#if defined X && defined(X)\ny\n#endif"), "y");
    // `defined` that a macro makes is an error (WebGL 1 §6.34).
    assert_eq!(
        err("#define D defined(X)\n#if D\n#endif"),
        "0:3: 'defined' : unexpected token after conditional expression"
    );
    assert_eq!(
        err("#define F(a) a\n#if F(defined X)\n#endif"),
        "0:3: 'defined' : unexpected token after conditional expression"
    );
    assert_eq!(
        err("#if defined(X\n#endif"),
        "0:2: '\n' : unexpected token after conditional expression"
    );
    assert_eq!(
        err("#if defined 1\n#endif"),
        "0:2: '1' : unexpected token after conditional expression"
    );
    // The operand is not expanded.
    assert_eq!(ok("#define A B\n#if defined A\ny\n#endif"), "y");
}

#[test]
fn line_directive() {
    assert_eq!(ok("#line 10\n__LINE__\n__LINE__"), "10 11");
    assert_eq!(ok("#define N 20\n#line N + 1\n__LINE__"), "21");
    // Continuations count: the next line after the directive is N.
    assert_eq!(ok("#line \\\n 5\n__LINE__"), "5");
    assert_eq!(err("#line\n"), "0:2: '\n' : invalid line directive");
    assert_eq!(err("#line 1 2 3\n"), "0:2: '3' : invalid line directive");
    assert_eq!(err("#line -1\n"), "0:2: 'line' : invalid line directive");
}

#[test]
fn error_pragma_and_unknown_directives() {
    assert_eq!(err("#error a  b(c)"), "0:2: '' :  a b(c)");
    assert_eq!(err("#error"), "0:2: '' : ");
    assert_eq!(err("#foo"), "0:2: 'foo' : invalid directive name");
    assert_eq!(
        err("#version 300 es"),
        "0:2: 'version' : #version directive must occur before anything else, except for comments and white space"
    );
    assert_eq!(ok("#\n# \nx"), "x");
    assert_eq!(
        ok("#pragma optimize(on)\n#pragma debug(off)\n#pragma STDGL anything\nx"),
        "x"
    );
    assert_eq!(
        err("#pragma debug(1)"),
        "0:2: '1' : invalid pragma value - 'on' or 'off' expected"
    );
    // A `#` after other tokens on its line is no directive.
    assert_eq!(ok("a # define"), "a # define");
}

#[test]
fn pragma_invariant_all() {
    let limits = Limits::default();
    let src = "#version 300 es\n#pragma STDGL invariant(all)\n";
    let mut pp = Preprocessor::new(src, Stage::Vertex, &limits);
    pp.start().expect("version");
    while pp.next().expect("no error").kind != PpKind::Eof {}
    assert!(pp.invariant_all);
    assert_eq!(
        expand_stage(Stage::Fragment, "#pragma STDGL invariant(all)"),
        Err(
            "0:2: 'invariant' : #pragma STDGL invariant(all) can not be used in fragment shader"
                .into()
        )
    );
}

#[test]
fn extension_directive() {
    assert_eq!(
        ok("#extension all : warn\n#extension all : disable\nx"),
        "x"
    );
    assert_eq!(
        err("#extension all : require"),
        "0:2: 'all' : extension cannot have 'require' behavior"
    );
    assert_eq!(
        err("#extension GL_X : require"),
        "0:2: 'GL_X' : extension is not supported"
    );
    assert_eq!(
        err("#extension GL_X : maybe"),
        "0:2: 'GL_X' : behavior invalid"
    );
    assert_eq!(
        err("#extension GL_X enable"),
        "0:2: 'enable' : unexpected token"
    );
    assert_eq!(
        err("x\n#extension GL_X : enable"),
        "0:3: '\n' : extension directive must occur before any non-preprocessor tokens in ESSL3"
    );
    // Directives before it are fine; no expansion on the line.
    assert_eq!(ok("#define EXT 1\n#extension all : warn\ny"), "y");
}

#[test]
fn version_line() {
    let start = |src: &str| {
        let limits = Limits::default();
        let mut pp = Preprocessor::new(src, Stage::Vertex, &limits);
        pp.start().map_err(|e| {
            format!(
                "{:?} '{}' : {}",
                e.location.map(|l| l.line),
                e.token,
                e.message
            )
        })
    };
    assert_eq!(start("#version 300 es"), Ok(Start::Version300));
    assert_eq!(
        start("  /* c */ # version 300 es // c\n"),
        Ok(Start::Version300)
    );
    assert_eq!(start("#version 300 es\r\nx"), Ok(Start::Version300));
    assert_eq!(start(""), Ok(Start::Empty));
    assert_eq!(start("// only a comment\n"), Ok(Start::Empty));
    assert_eq!(start("void main() {}"), Ok(Start::Essl1));
    assert_eq!(start("#version 100\n"), Ok(Start::Essl1));
    // A `#version` line after another directive is an error of that line,
    // when the preprocessor reaches it.
    assert_eq!(start("#define X\n#version 300 es\n"), Ok(Start::Essl1));
    assert_eq!(start("\n// c\n  #version 100\n"), Ok(Start::Essl1));
    assert_eq!(
        start("#version 100 es\n"),
        Err("Some(1) 'es' : unexpected token".into())
    );
    assert_eq!(
        start("#version 200\n"),
        Err("Some(1) '200' : client/version number not supported".into())
    );
    assert_eq!(
        start("#version\n"),
        Err("Some(1) '\n' : invalid version directive".into())
    );
    assert_eq!(
        start("#version foo\n"),
        Err("Some(1) 'foo' : invalid version number".into())
    );
    assert_eq!(
        start("#version 310 es\n"),
        Err("None '' : unsupported shader version".into())
    );
    assert_eq!(
        start("#version 300\n"),
        Err("Some(1) '\n' : invalid version directive".into())
    );
    assert_eq!(
        start("#version 300 es x\n"),
        Err("Some(1) 'x' : unexpected token".into())
    );
    assert_eq!(
        start("#version 300 ES\n"),
        Err("Some(1) 'ES' : unexpected token".into())
    );
    assert_eq!(
        start("\n#version 300 es\n"),
        Err("Some(2) '\n' : #version directive must occur on the first line of the shader".into())
    );
}

#[test]
fn essl1_sources() {
    let run = |src: &str, limits: &Limits| {
        let mut pp = Preprocessor::new(src, Stage::Fragment, limits);
        assert_eq!(pp.start(), Ok(Start::Essl1));
        assert_eq!(pp.version, Version::Es100);
        let mut out = Vec::new();
        loop {
            match pp.next() {
                Ok(t) if t.kind == PpKind::Eof => break,
                Ok(t) => out.push(t.text(&pp.names).into_owned()),
                Err(e) => {
                    out.push(format!("!{} : {}", e.token, e.message));
                    break;
                }
            }
        }
        (out.join(" "), pp.behaviors, pp.warnings.len())
    };
    // The macros of GLSL ES 1.00.
    let webgl2 = Limits::default();
    let (text, _, _) = run("__VERSION__ GL_ES GL_FRAGMENT_PRECISION_HIGH", &webgl2);
    assert_eq!(text, "100 1 1");
    // A WebGL 1 context with an extension: its macro, and its directive.
    let extensions = crate::Extensions {
        standard_derivatives: true,
        ..crate::Extensions::default()
    };
    let webgl1 = Limits {
        webgl1: true,
        extensions,
        ..Limits::default()
    };
    let source = "#extension GL_OES_standard_derivatives : enable\nGL_OES_standard_derivatives GL_EXT_frag_depth";
    let (text, behaviors, warnings) = run(source, &webgl1);
    assert_eq!(text, "1 GL_EXT_frag_depth");
    assert_eq!(behaviors[0], Behavior::Enabled);
    assert_eq!((behaviors[2], warnings), (Behavior::Disabled, 0));
    // An extension that the context does not have: a warning, or an error
    // for `require`.
    let (_, behaviors, warnings) = run("#extension GL_EXT_frag_depth : enable\nx", &webgl1);
    assert_eq!((behaviors[2], warnings), (Behavior::Disabled, 1));
    let (text, _, _) = run("#extension GL_EXT_frag_depth : require\nx", &webgl1);
    assert_eq!(text, "!GL_EXT_frag_depth : extension is not supported");
    // A WebGL 2 context has none of them.
    let (text, _, _) = run(
        "#extension GL_OES_standard_derivatives : require\nx",
        &webgl2,
    );
    assert_eq!(
        text,
        "!GL_OES_standard_derivatives : extension is not supported"
    );
    // After a token: a warning in WebGL 1, an error in WebGL 2.
    let late = "x\n#extension GL_OES_standard_derivatives : enable\ny";
    let (text, behaviors, warnings) = run(late, &webgl1);
    assert_eq!((text.as_str(), warnings), ("x y", 1));
    assert_eq!(behaviors[0], Behavior::Enabled);
    let (text, _, _) = run(late, &webgl2);
    assert_eq!(
        text,
        "x !\n : extension directive must occur before any non-preprocessor tokens in ESSL1"
    );
    // A late directive that disables is an error in WebGL 1 too, for every
    // name (probe case `webgl1-late-extensions`); before the first token
    // it is none.
    for name in ["GL_OES_standard_derivatives", "all", "GL_FOO_bar"] {
        let (text, _, warnings) = run(&format!("x\n#extension {name} : disable\ny"), &webgl1);
        assert_eq!(
            (text.as_str(), warnings),
            (
                "x !\n : extension directive with disable behavior must occur before any non-preprocessor tokens",
                0
            ),
            "{name}"
        );
    }
    let (text, _, _) = run("#extension all : disable\nx", &webgl1);
    assert_eq!(text, "x");
}
