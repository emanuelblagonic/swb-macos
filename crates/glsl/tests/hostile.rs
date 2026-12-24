//! Hostile shaders of ADR 0061 section 8 (the front end and the semantic
//! checks): each gives a verdict without a panic, on a thread with a 2 MiB
//! stack (a quarter of the GUI main thread's), most of them an error that
//! names the limit.

use std::fmt::Write as _;

use swb_glsl::{Bindings, Limits, Program, Shader, Stage, compile, link};

const HEAD: &str = "#version 300 es\nprecision mediump float;\nout vec4 o;\n";

/// Compiles `source` on a thread with a 2 MiB stack.
fn compile_small_stack(stage: Stage, source: String) -> Shader {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || compile(stage, &source, &Limits::default()))
        .expect("the thread starts")
        .join()
        .expect("the compile does not panic")
}

const VS_A: &str = "#version 300 es\nin vec4 a;\nvoid main() { gl_Position = a; }\n";

/// Links `vertex` with a compiled fragment shader on a thread with a 2 MiB
/// stack (the link writes the emitted text of both).
fn link_small_stack(vertex: &str, fragment: Shader) -> Program {
    let vertex = compile_small_stack(Stage::Vertex, vertex.to_owned());
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || link(&vertex, &fragment, &Bindings::new(), &Limits::default()))
        .expect("the thread starts")
        .join()
        .expect("the link does not panic")
}

fn fragment(source: String) -> Shader {
    compile_small_stack(Stage::Fragment, source)
}

/// The message of the error.
fn error_message(shader: &Shader) -> String {
    shader
        .diagnostics
        .last()
        .map(|d| d.message.clone())
        .unwrap_or_default()
}

#[track_caller]
fn assert_error(shader: &Shader, expected: &str) {
    assert!(!shader.compiled, "the shader must fail");
    let message = error_message(shader);
    assert!(
        message.contains(expected),
        "{message:?} does not contain {expected:?}"
    );
}

#[test]
fn deep_parentheses_and_blocks() {
    let n = 100_000;
    let parens = format!(
        "{HEAD}void main() {{ o = vec4({}1.0{}); }}\n",
        "(".repeat(n),
        ")".repeat(n)
    );
    assert_error(
        &fragment(parens),
        "nest deeper than the limit of 256 levels",
    );
    let blocks = format!(
        "{HEAD}void main() {{ {}{} o = vec4(1.0); }}\n",
        "{".repeat(n),
        "}".repeat(n)
    );
    assert_error(
        &fragment(blocks),
        "nest deeper than the limit of 256 levels",
    );
    let unary = format!("{HEAD}void main() {{ o = vec4({}1.0); }}\n", "-".repeat(n));
    assert_error(&fragment(unary), "nest deeper than the limit of 256 levels");
    let ifs = format!(
        "{HEAD}void main() {{ {} o = vec4(1.0); }}\n",
        "if (true) ".repeat(n)
    );
    assert_error(&fragment(ifs), "nest deeper than the limit of 256 levels");
    let index = format!(
        "{HEAD}uniform int a[2];\nvoid main() {{ int i = {}0{}; }}\n",
        "a[".repeat(n),
        "]".repeat(n)
    );
    assert_error(&fragment(index), "nest deeper than the limit of 256 levels");
    // Every other recursive rule reaches the limit, not the end of the stack.
    let deep = |body: String| format!("{HEAD}float a;\nvoid main() {{ {body} }}\n");
    let n = 10_000;
    for body in [
        format!("a = {}1.0{};", "f(".repeat(n), ")".repeat(n)),
        format!("a = {}1.0{};", "vec4(".repeat(n), ")".repeat(n)),
        format!("a = {}1.0{};", "true ? ".repeat(n), " : 0.0".repeat(n)),
        format!("a = {}1.0{};", "false ? 0.0 : ".repeat(n), ""),
        format!("{}1.0;", "a = ".repeat(n)),
        format!("a = {}1.0{};", "-(".repeat(n), ")".repeat(n)),
        format!("{};", "while (true) ".repeat(n)),
        format!("{};", "for (;;) ".repeat(n)),
        format!("{};{}", "do ".repeat(n), " while (true);".repeat(n)),
        format!("{}{}", "switch (1) { case 1: ".repeat(n), "}".repeat(n)),
        format!("{};", "if (true) ; else ".repeat(n)),
        format!("float x[{}1{}];", "a[".repeat(n), "]".repeat(n)),
    ] {
        let start: String = body.chars().take(20).collect();
        let shader = fragment(deep(body));
        assert!(!shader.compiled, "{start}");
        assert!(
            error_message(&shader).contains("nest deeper than the limit of 256 levels"),
            "{start}: {}",
            shader.log
        );
    }
    // The deepest nesting that the limit allows still fits the stack.
    let deepest = format!(
        "{HEAD}void main() {{ o = vec4({}1.0{}); }}\n",
        "(".repeat(250),
        ")".repeat(250)
    );
    let shader = fragment(deepest);
    assert!(shader.compiled, "{}", shader.log);
    let deepest = format!(
        "{HEAD}void main() {{ {}{} o = vec4(1.0); }}\n",
        "{".repeat(250),
        "}".repeat(250)
    );
    assert!(fragment(deepest).compiled);
}

#[test]
fn macro_bomb() {
    let mut src = String::from(HEAD);
    src.push_str("#define A0 1.0\n");
    for i in 1..=40 {
        let _ = writeln!(src, "#define A{i} A{} + A{}", i - 1, i - 1);
    }
    src.push_str("void main() { o = vec4(A40); }\n");
    assert_error(&fragment(src.clone()), "tokens after macro expansion");
    // The same inside an argument, a `#if` and an unused argument.
    let arg = src
        .replace("vec4(A40)", "vec4(F(A40))")
        .replace("#define A0", "#define F(x) x\n#define A0");
    assert_error(&fragment(arg), "tokens after macro expansion");
    let cond = src.replace("void main()", "#if A40\n#endif\nvoid main()");
    assert_error(&fragment(cond), "tokens after macro expansion");
    // Empty expansions count too.
    let mut empty = String::from(HEAD);
    empty.push_str("#define E\n");
    let _ = writeln!(empty, "#define B {}", "E ".repeat(1000));
    let _ = writeln!(empty, "#define C {}", "B ".repeat(2000));
    empty.push_str("C\nvoid main() { o = vec4(1.0); }\n");
    assert_error(&fragment(empty), "tokens after macro expansion");
}

#[test]
fn deep_macros() {
    // A chain of 300 macros, each naming the next.
    let mut src = String::from(HEAD);
    for i in 0..300 {
        let _ = writeln!(src, "#define M{i} M{}", i + 1);
    }
    src.push_str("#define M300 1.0\nvoid main() { o = vec4(M0); }\n");
    assert_error(
        &fragment(src),
        "macro expansion nesting exceeds the limit of 256",
    );
    // Function-like macros nested 1,000 deep in their arguments.
    let n = 1000;
    let src = format!(
        "{HEAD}#define F(x) x\nvoid main() {{ o = vec4({}1.0{}); }}\n",
        "F(".repeat(n),
        ")".repeat(n)
    );
    assert_error(
        &fragment(src),
        "macro expansion nesting exceeds the limit of 256",
    );
    // A self-referencing macro ends.
    let src = format!("{HEAD}#define A A + A\nvoid main() {{ float A = 1.0; o = vec4(1.0); }}\n");
    assert!(!fragment(src).compiled);
}

/// Macro arguments that nest 255 deep around about 480,000 tokens: every
/// level would collect the same tokens again. The expansion budget counts
/// them, so the verdict comes fast and the memory stays in proportion to
/// the source.
#[test]
fn nested_macro_arguments_are_counted() {
    let n = 255;
    let inner = "1.0 + ".repeat(80_000);
    for (define, open, close) in [
        ("#define F(x) x", "F(", ")"),
        ("#define F(x, y) x", "F(", ", 2.0)"),
    ] {
        let src = format!(
            "{HEAD}{define}\nvoid main() {{ o = vec4({}{inner}1.0{}); }}\n",
            open.repeat(n),
            close.repeat(n)
        );
        let start = std::time::Instant::now();
        let shader = fragment(src);
        assert_error(&shader, "tokens after macro expansion");
        assert!(
            start.elapsed() < std::time::Duration::from_secs(2),
            "took {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn stray_hash_and_non_ascii_start() {
    // A `#` that is not a directive.
    let src = format!("{HEAD}#define P(a, b) a##b\nvoid main() {{ o = vec4(P(1, .0)); }}\n");
    let shader = fragment(src);
    assert_error(&shader, "invalid character");
    assert!(shader.log.contains("'#' : invalid character"));
    let src = format!("{HEAD}void main() {{ o = vec4(1.0); }} # define A\n");
    let shader = fragment(src);
    assert_error(&shader, "invalid character");
    assert!(shader.log.contains("'#' : invalid character"));
    // A byte-order mark before `#version` is a syntax error.
    let src = format!("\u{feff}{HEAD}void main() {{ o = vec4(1.0); }}\n");
    let shader = fragment(src);
    assert_error(&shader, "syntax error");
    assert!(shader.log.starts_with("ERROR: 0:1: '?' : syntax error"));
}

#[test]
fn nested_conditionals() {
    let src = format!(
        "{HEAD}{}void main() {{ o = vec4(1.0); }}\n{}",
        "#if 1\n".repeat(1000),
        "#endif\n".repeat(1000)
    );
    assert_error(&fragment(src), "#if nesting exceeds the limit of 256");
    let src = format!(
        "{HEAD}#if {}1{}\n#endif\nvoid main() {{ o = vec4(1.0); }}\n",
        "(".repeat(100_000),
        ")".repeat(100_000)
    );
    assert_error(
        &fragment(src),
        "expression nesting exceeds the limit of 256 levels",
    );
    let src = format!(
        "{HEAD}#if {}1\n#endif\nvoid main() {{ o = vec4(1.0); }}\n",
        "- ".repeat(100_000)
    );
    assert_error(
        &fragment(src),
        "expression nesting exceeds the limit of 256 levels",
    );
}

#[test]
fn source_length() {
    let valid = format!("{HEAD}void main() {{ o = vec4(1.0); }}\n//");
    let limit = 1 << 20;
    let at_limit = format!("{valid}{}", "x".repeat(limit - valid.len()));
    assert_eq!(at_limit.len(), limit);
    let shader = fragment(at_limit.clone());
    assert!(shader.compiled, "{}", shader.log);
    let over = format!("{at_limit}x");
    assert_error(
        &fragment(over),
        "longer than the limit of 1048576 characters",
    );
    // UTF-16 code units count, not bytes: 600,000 two-byte characters fit.
    let wide = format!("{valid}{}", "é".repeat(600_000));
    assert!(fragment(wide).compiled);
}

#[test]
fn long_tokens() {
    for n in [1025, 1_000_000] {
        let name = "a".repeat(n);
        let src = format!("{HEAD}float {name};\nvoid main() {{ o = vec4(1.0); }}\n");
        assert_error(&fragment(src), "token too long");
        let number = "1".repeat(n);
        let src = format!("{HEAD}void main() {{ o = vec4({number}.0); }}\n");
        assert_error(&fragment(src), "token too long");
        let src = format!("{HEAD}#define {name} 1\nvoid main() {{ o = vec4(1.0); }}\n");
        assert_error(&fragment(src), "token too long");
    }
}

#[test]
fn many_declarations_functions_and_macros() {
    // 100,000 variables in 100 declarations of 1,000 (one per line would
    // pass the source length limit).
    let mut src = String::from(HEAD);
    for d in 0..100 {
        let names: Vec<String> = (0..1000).map(|i| format!("v{}", d * 1000 + i)).collect();
        let _ = writeln!(src, "float {};", names.join(","));
    }
    src.push_str("void main() { o = vec4(1.0); }\n");
    let shader = fragment(src);
    assert!(shader.compiled, "{}", shader.log);

    let mut src = String::from(HEAD);
    for i in 0..4096 {
        let _ = writeln!(src, "void f{i}() {{}}");
    }
    src.push_str("void main() { o = vec4(1.0); }\n");
    assert_error(&fragment(src.clone()), "more than 4096 functions");
    let fits = src.replacen("void f0() {}\n", "", 1);
    assert!(fragment(fits).compiled);

    // 100,000 `#define`s fit the source only with one short name: the same
    // definition again is no error.
    let src = format!(
        "{HEAD}{}void main() {{ o = vec4(1.0); }}\n",
        "#define A\n".repeat(100_000)
    );
    assert!(fragment(src).compiled);
    // 70,000 names with base-36 spellings: the 65,537th is an error.
    let mut src = String::from(HEAD);
    for i in 0..70_000u32 {
        let _ = writeln!(src, "#define {}", base36(i));
    }
    src.push_str("void main() { o = vec4(1.0); }\n");
    assert_error(&fragment(src), "more than 65536 macros");
}

/// A short identifier for `i`: a letter, then base-36 digits.
fn base36(mut i: u32) -> String {
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = vec![b'm'];
    loop {
        out.push(digits[(i % 36) as usize]);
        i /= 36;
        if i == 0 {
            break;
        }
    }
    String::from_utf8(out).expect("ASCII")
}

#[test]
fn deep_structs() {
    let mut chain = String::from(HEAD);
    chain.push_str("struct S0 { float x; };\n");
    for i in 1..1000 {
        let _ = writeln!(chain, "struct S{i} {{ S{} s; }};", i - 1);
    }
    chain.push_str("void main() { o = vec4(1.0); }\n");
    assert_error(
        &fragment(chain),
        "exceeds maximum allowed nesting level of 4",
    );
    let embedded = format!(
        "{HEAD}{}float x;{} s;\nvoid main() {{ o = vec4(1.0); }}\n",
        "struct { ".repeat(1000),
        " } s;".repeat(999) + " }"
    );
    assert_error(
        &fragment(embedded),
        "Embedded struct definitions are not allowed",
    );
}

#[test]
fn garbage_gives_a_verdict() {
    let inputs = [
        String::new(),
        "\0".to_owned(),
        "#".to_owned(),
        "#version".to_owned(),
        "#version 300 es".to_owned(),
        "#version 300 es\n#define F(".to_owned(),
        "#version 300 es\n#define F(a) a\nF(".to_owned(),
        "#version 300 es\n#if".to_owned(),
        "#version 300 es\n#line 2147483647\n\n\nfloat".to_owned(),
        "#version 300 es\n#if 0x7fffffff + 1 < 0 && -2147483647 - 1 == 1 << 31 && -2147483648 / -1\n#endif\n".to_owned(),
        "#version 300 es\n/*".to_owned(),
        "#version 300 es\n\\".to_owned(),
        "#version 300 es\nvoid main() { switch (1) { case 1: default: } for (;;) {} do ; while (false); }".to_owned(),
        "\u{feff}#version 300 es\n".to_owned(),
        "#version 300 es\nstruct S { float x; } ; S S;".to_owned(),
    ];
    for src in inputs {
        let shader = fragment(src.clone());
        assert!(shader.compiled || !shader.log.is_empty(), "{src:?}");
    }
}

#[test]
fn every_prefix_gives_a_verdict() {
    let full = concat!(
        "#version 300 es\n",
        "#define F(a, b) ((a) > (b) ? (a) : (b))\n",
        "#if defined(GL_ES) && __VERSION__ >= 300 /* c */\n",
        "precision highp float;\n",
        "#else\n",
        "#error no\n",
        "#endif\n",
        "#line 20\n",
        "layout(location = 0) out vec4 o;\n",
        "uniform highp sampler2DArray s;\n",
        "struct L { vec3 p; float r[2]; };\n",
        "uniform L lights[2];\n",
        "flat in int n;\n",
        "float g(const in float x, out vec2 y) { y = vec2(x); return x; }\n",
        "void main() {\n",
        "  vec2 y; float a = F(g(1.0, y), 2e1) + float[2](1., .5)[1];\n",
        "  for (int i = 0; i < 2; i++) { if (i == n) continue; else a += lights[i].r[0]; }\n",
        "  while (bool b = a > 0.0) { a -= 1.0; }\n",
        "  do { a++; } while (a < 0.0);\n",
        "  switch (n) { case 0: a = -a; break; default: discard; }\n",
        "  o = texture(s, vec3(y, a)) * vec4(a, 1u, 0x1, true ? 1.0 : 0.0);\n",
        "}\n",
    );
    let limits = Limits::default();
    let whole = compile(Stage::Fragment, full, &limits);
    assert!(whole.compiled, "{}", whole.log);
    for end in (0..full.len()).filter(|&i| full.is_char_boundary(i)) {
        let shader = compile(Stage::Fragment, &full[..end], &limits);
        assert!(
            shader.compiled || !shader.log.is_empty(),
            "prefix of {end} bytes"
        );
        let without = format!("{}{}", &full[..end], &full[(end + 1).min(full.len())..]);
        let shader = compile(Stage::Fragment, &without, &limits);
        assert!(
            shader.compiled || !shader.log.is_empty(),
            "byte {end} removed"
        );
        // What compiles is emitted, and the emitted text compiles again.
        if shader.compiled {
            let text = swb_glsl::emit(&shader, &limits).expect("emitted").text;
            let again = compile(Stage::Fragment, &text, &limits);
            assert!(again.compiled, "byte {end} removed: {}\n{text}", again.log);
        }
    }
}

// ----- Semantics (M23 step 4c) -----

#[test]
fn call_chains_and_recursion_cycles() {
    // A chain of 4,096 functions (4,095 and `main`), each calling the one
    // before it.
    let mut src = String::from(HEAD);
    src.push_str("float f0(float x) { return x; }\n");
    for i in 1..4095 {
        let _ = writeln!(src, "float f{i}(float x) {{ return f{}(x); }}", i - 1);
    }
    src.push_str("void main() { o = vec4(f4094(1.0)); }\n");
    let shader = fragment(src);
    assert!(shader.compiled, "{}", shader.log);
    // A recursion cycle through 4,095 functions: the walk of the call
    // graph has no recursion.
    let mut src = String::from(HEAD);
    for i in 0..4095 {
        let _ = writeln!(src, "float f{i}(float x);");
    }
    for i in 0..4095 {
        let _ = writeln!(
            src,
            "float f{i}(float x) {{ return f{}(x); }}",
            (i + 1) % 4095
        );
    }
    src.push_str("void main() { o = vec4(f0(1.0)); }\n");
    assert_error(
        &fragment(src),
        "Recursive function call in the following call chain: f0 <- f4094",
    );
    // 4,000 overloads of one name and 20,000 calls: lookups are by
    // signature.
    let mut src = String::from(HEAD);
    for i in 1..=4000 {
        let _ = writeln!(src, "float g(float x[{i}]) {{ return x[0]; }}");
    }
    src.push_str("void main() { float a[4000]; float s = 0.0;\n");
    for _ in 0..20_000 {
        src.push_str("s += g(a);\n");
    }
    src.push_str("o = vec4(s); }\n");
    let shader = fragment(src);
    assert!(shader.compiled, "{}", shader.log);
}

#[test]
fn huge_arrays() {
    for decl in [
        "float a[2147483647];\nvoid main() {}",
        "uniform vec4 u[2147483647];\nvoid main() {}",
        "void main() { float a[2147483647]; }",
        "void main() { float a = float[2147483647](1.0)[0]; }",
        "struct S { float x[2147483647]; };\nvoid main() {}",
        "void f(float x[2147483647]) {}\nvoid main() {}",
        "float a[0x7fffffff * 3];\nvoid main() {}",
    ] {
        assert_error(&fragment(format!("{HEAD}{decl}")), "array size");
    }
    // The private variables: at most 1,048,576 components.
    let mut arrays = String::new();
    for i in 0..16 {
        let _ = writeln!(arrays, "float a{i}[65536];");
    }
    let shader = fragment(format!("{HEAD}{arrays}void main() {{}}"));
    assert!(shader.compiled, "{}", shader.log);
    let shader = fragment(format!("{HEAD}{arrays}void main() {{ float b; }}"));
    assert_error(&shader, "more than 1048576 components");
    // Uniform arrays of the largest size compile; a used one fails the
    // link (`length()` alone is no use).
    let shader = fragment(format!(
        "{HEAD}uniform float u[65536];\nvoid main() {{ o = vec4(float(u.length())); }}"
    ));
    assert!(shader.compiled, "{}", shader.log);
    assert!(link_small_stack(VS_A, shader).linked);
    let shader = fragment(format!(
        "{HEAD}uniform float u[65536];\nvoid main() {{ o = vec4(u[1]); }}"
    ));
    let p = link_small_stack(VS_A, shader);
    assert_eq!(
        p.log,
        "FRAGMENT shader uniforms count exceeds MAX_FRAGMENT_UNIFORM_VECTORS(1024)\n\0"
    );
}

#[test]
fn constant_folding_work_is_bounded() {
    // A constant array of 50,000 elements compared with itself 20,000
    // times would be 2 * 10^9 steps: the folding budget stops it.
    let elements = vec!["1.0"; 50_000].join(",");
    let compares = vec!["a == a"; 20_000].join(" && ");
    let src = format!(
        "{HEAD}const float a[50000] = float[50000]({elements});\nconst bool b = {compares};\nvoid main() {{}}\n"
    );
    assert_error(&fragment(src), "steps to fold");
    // Deeply nested built-in calls and arithmetic fold.
    let nested = format!("{}1.0{}", "sin(".repeat(200), ")".repeat(200));
    let src = format!("{HEAD}const float c = {nested};\nvoid main() {{ o = vec4(c); }}\n");
    let shader = fragment(src);
    assert!(shader.compiled, "{}", shader.log);
    let sum = vec!["1"; 100_000].join(" + ");
    let src =
        format!("{HEAD}float a[({sum}) == 100000 ? 1 : -1];\nvoid main() {{ o = vec4(1.0); }}\n");
    let shader = fragment(src);
    assert!(shader.compiled, "{}", shader.log);
}

#[test]
fn many_names_in_one_scope() {
    // 100,000 locals in one block and a use of the first and the last.
    let mut src = format!("{HEAD}void main() {{\n");
    for d in 0..100 {
        let names: Vec<String> = (0..1000).map(|i| format!("v{}", d * 1000 + i)).collect();
        let _ = writeln!(src, "float {};", names.join(","));
    }
    src.push_str("o = vec4(v0 + v99999);\n}\n");
    let shader = fragment(src);
    assert!(shader.compiled, "{}", shader.log);
    // A struct of 50,000 members and 20,000 field selections.
    let mut members = String::new();
    for i in 0..50_000 {
        let _ = write!(members, "float m{i};");
    }
    let mut src =
        format!("{HEAD}struct S {{ {members} }};\nuniform S s;\nvoid main() {{ float x = 0.0;\n");
    for i in 0..20_000 {
        let _ = writeln!(src, "x += s.m{};", i * 2);
    }
    src.push_str("o = vec4(x); }\n");
    let shader = fragment(src);
    assert!(shader.compiled, "{}", shader.log);
    let p = link_small_stack(VS_A, shader);
    assert!(p.log.contains("uniforms count exceeds"), "{}", p.log);
}

// ----- Link and emitted text (step 4d) -----

/// `f(0) f(1) ... f(n - 1)`.
fn repeated(n: usize, f: impl Fn(usize) -> String) -> String {
    (0..n).fold(String::new(), |mut out, i| {
        out.push_str(&f(i));
        out
    })
}

#[test]
fn many_uniforms_and_attributes_at_link() {
    // 20,000 used float uniforms: the counting fails the link.
    let decls = repeated(20_000, |i| format!("uniform float u{i};"));
    let sum = repeated(20_000, |i| format!("+u{i}"));
    let shader = fragment(format!(
        "{HEAD}{decls}\nvoid main() {{ o = vec4(0.0{sum}); }}\n"
    ));
    assert!(shader.compiled, "{}", shader.log);
    let p = link_small_stack(VS_A, shader);
    assert!(p.log.contains("uniforms count exceeds"), "{}", p.log);
    // 4,096 used float uniforms fit 1,024 vectors; the reflection lists
    // them all.
    let decls = repeated(4096, |i| format!("uniform float u{i};"));
    let sum = repeated(4096, |i| format!("+u{i}"));
    let shader = fragment(format!(
        "{HEAD}{decls}\nvoid main() {{ o = vec4(0.0{sum}); }}\n"
    ));
    let p = link_small_stack(VS_A, shader);
    assert!(p.linked, "{}", p.log);
    assert_eq!(p.uniforms.len(), 4096);
    assert!(p.uniform_location("u4095").is_some());
    // 20,000 vertex inputs: the 17th has no location.
    let decls = repeated(20_000, |i| format!("in vec4 a{i};"));
    let vertex = format!("#version 300 es\n{decls}\nvoid main() {{ gl_Position = a0; }}\n");
    let p = link_small_stack(
        &vertex,
        fragment(format!("{HEAD}void main() {{ o = vec4(1.0); }}")),
    );
    assert_eq!(p.log, "Too many attributes (a16)\n\0");
    // An array of structs with many members: the entries stay bounded by
    // the counting.
    let members = repeated(64, |i| format!("float m{i};"));
    let shader = fragment(format!(
        "{HEAD}struct S {{ {members} }};\nuniform S s[60000];\nvoid main() {{ o = vec4(s[1].m0); }}\n"
    ));
    let p = link_small_stack(VS_A, shader);
    assert!(p.log.contains("uniforms count exceeds"), "{}", p.log);
}

#[test]
fn long_names_are_hashed() {
    // Names of 1,024 characters (the token limit): `_h` names.
    let long = |c: char| std::iter::repeat_n(c, 1024).collect::<String>();
    let (uniform, varying, ty, field) = (long('u'), long('v'), long('s'), long('f'));
    let vertex = format!(
        "#version 300 es\nin vec4 a;\nout vec4 {varying};\nvoid main() {{ {varying} = a; gl_Position = a; }}\n"
    );
    let shader = fragment(format!(
        "{HEAD}struct {ty} {{ float {field}; }};\nuniform {ty} {uniform};\nin vec4 {varying};\nvoid main() {{ o = {varying} * {uniform}.{field}; }}\n"
    ));
    let p = link_small_stack(&vertex, shader);
    assert!(p.linked, "{}", p.log);
    let text = &p.fragment.as_ref().expect("text").text;
    assert!(!text.contains(&uniform) && !text.contains(&varying) && !text.contains(&field));
    assert!(text.len() < 2_000, "{text}");
    let name = format!("{uniform}.{field}");
    let (i, _) = p.uniform_location(&name).expect("the uniform");
    assert!(p.uniforms[i].emitted.starts_with("_h"));
    assert_eq!(p.uniforms[i].emitted.len(), 2 * 18 + 1);
}

#[test]
fn deep_expressions_in_the_emitter() {
    // 100,000 terms, swizzles and dynamic indices: no recursion, a text
    // linear in the source.
    let sum = vec!["v.x"; 100_000].join("+");
    let swizzles = ".xyzw".repeat(50_000);
    let indices = vec!["arr[i]"; 100_000].join("+");
    for body in [
        format!("uniform vec4 v;\nvoid main() {{ o = vec4({sum}); }}"),
        format!("uniform vec4 v;\nvoid main() {{ o = v{swizzles}; }}"),
        format!("uniform int i;\nuniform float arr[4];\nvoid main() {{ o = vec4({indices}); }}"),
    ] {
        let source = format!("{HEAD}{body}\n");
        let shader = fragment(source.clone());
        assert!(shader.compiled, "{}", shader.log);
        let p = link_small_stack(VS_A, shader);
        assert!(p.linked, "{}", p.log);
        let text = &p.fragment.as_ref().expect("text").text;
        assert!(
            text.len() < 4 * source.len(),
            "{} for {}",
            text.len(),
            source.len()
        );
    }
    // The deepest nesting the parser allows, through the emitter.
    let nested = format!("{}1.0{}", "(".repeat(250), ")".repeat(250));
    let shader = fragment(format!("{HEAD}void main() {{ o = vec4(-{nested}); }}\n"));
    assert!(link_small_stack(VS_A, shader).linked);
    let blocks = format!("{}o = vec4(1.0);{}", "{".repeat(250), "}".repeat(250));
    let shader = fragment(format!("{HEAD}void main() {{ {blocks} }}\n"));
    assert!(link_small_stack(VS_A, shader).linked);
}

/// The emitted text of a fragment shader for the dialect of macOS, on a
/// thread with a 2 MiB stack.
fn apple_text(source: String) -> String {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            let limits = Limits {
                dialect: swb_glsl::Dialect::AppleGl410,
                ..Limits::default()
            };
            let shader = compile(Stage::Fragment, &source, &limits);
            assert!(shader.compiled, "{}", shader.log);
            swb_glsl::emit(&shader, &limits).expect("emitted").text
        })
        .expect("the thread starts")
        .join()
        .expect("the emission does not panic")
}

#[test]
fn expressions_with_effects_in_the_emitter() {
    // The dialect of macOS writes an expression with an effect in an
    // operand that the language may skip as statements (ADR 0185): no
    // recursion for long chains, and a text linear in the source for
    // every form.
    let globals = concat!(
        "uniform bool t;\nint g;\nvec4 v;\nint k;\n",
        "bool f() { g++; return true; }\n",
        "int h(inout int a, int b) { a += b; return a; }\n",
    );
    let text = |body: String| {
        let source = format!("{HEAD}{globals}void main() {{ {body} }}\n");
        (source.len(), apple_text(source).len())
    };
    let chains: [&dyn Fn(usize) -> String; 9] = [
        // An effect in every operand of a chain of `&&`.
        &|n| format!("bool a = {};", vec!["f()"; n].join(" && ")),
        // Statements at the start and at the end of a chain of operators.
        &|n| format!("int a = (t && f() ? 1 : 0){};", " + 1".repeat(n)),
        &|n| format!("int a = {}(t && f() ? 1 : 0);", "g + ".repeat(n)),
        // An operand with statements in every term.
        &|n| {
            format!(
                "int a = {};",
                vec!["(g + (t && f() ? 1 : 0))"; n].join(" + ")
            )
        },
        // Swizzles of a `?:` with an effect, and a place with as many.
        &|n| format!("vec4 a = (t ? (v = vec4(1.0)) : v){};", ".xyzw".repeat(n)),
        &|n| format!("v{} = (t && f()) ? vec4(1.0) : v;", ".xyzw".repeat(n)),
        // Every operand of a sequence, every statement, every argument.
        &|n| format!("{};", vec!["t && f()"; n].join(", ")),
        &|n| "t ? g++ : g--; ".repeat(n),
        &|n| format!("k = {};", vec!["h(k, t && f() ? 1 : 0)"; n].join(" + ")),
    ];
    for (i, chain) in chains.iter().enumerate() {
        let (small, large) = (text(chain(2_000)), text(chain(20_000)));
        assert!(large.1 < 12 * small.1, "chain {i}: {small:?} {large:?}");
        assert!(large.1 < 40 * large.0, "chain {i}: {large:?}");
    }
    // Deep: operands, branches, indices, arguments, and loops of each
    // kind (a level of most of these forms is two of the parser's 256; a
    // loop without a block is one).
    let d = 100;
    for body in [
        format!(
            "bool a = {}f(){};",
            "t && (f() || (".repeat(d),
            "))".repeat(d)
        ),
        format!("int a = {}g++{};", "t ? g-- : (".repeat(d), ")".repeat(d)),
        format!(
            "int a[2]; int b = {}0{};",
            "a[t && f() ? 1 : ".repeat(d),
            "]".repeat(d)
        ),
        format!(
            "k = {}1{};",
            "h(k, t && f() ? 1 : ".repeat(d),
            ")".repeat(d)
        ),
        format!("{} {{ g++; }}", "while (t && f())".repeat(2 * d + 50)),
        format!(
            "{} g++; {}",
            "do {".repeat(d),
            "} while (t || f());".repeat(d)
        ),
        format!(
            "{} {{ g++; }}",
            "for (int i = (t && f()) ? 0 : 1; i < 2 && f(); (i++, t && f()))".repeat(2 * d + 50)
        ),
        format!(
            "{} if (t) continue; {}",
            "for (int i = 0; bool b = i < 2 && f(); (i++, b && f())) {".repeat(d),
            "}".repeat(d)
        ),
    ] {
        let start: String = body.chars().take(24).collect();
        let (source, emitted) = text(body);
        assert!(emitted < 80 * source, "{start}: {source} {emitted}");
    }
}

/// Four struct types, each with `k` members of the one before it: `A` has
/// `k` members of the type `leaf`, `D` has `k` to the power of 4 of them.
fn nested_structs(k: usize, leaf: &str) -> String {
    let mut out = String::new();
    for (name, member) in [("A", leaf), ("B", "A"), ("C", "B"), ("D", "C")] {
        let members = repeated(k, |i| format!("{member} m{i}; "));
        let _ = writeln!(out, "struct {name} {{ {members}}};");
    }
    out
}

#[test]
fn nested_structs_at_link() {
    // 200 members at each of 4 levels: 1,600,000,000 floats in a value of
    // `D`, from 7 KB of source. The link computes the layout, the sizes
    // and the comparison of each struct type once, so every case here
    // ends in a few milliseconds. The limit of the time is far above that
    // (a walk of all the members takes hours) and stands for "does not
    // hang".
    const K: usize = 200;
    let start = std::time::Instant::now();
    let structs = nested_structs(K, "float");
    let first = "m0.m0.m0.m0";
    let vertex = |decls: &str| {
        format!(
            "#version 300 es\nprecision mediump float;\n{decls}void main() {{ gl_Position = vec4(1.0); }}\n"
        )
    };
    // A uniform block, in the fragment shader and then in both stages.
    let block = format!("{structs}uniform U {{ D d[{K}]; }};\n");
    let fs = format!("{HEAD}{block}void main() {{ o = vec4(d[1].{first}); }}\n");
    let size = "Size of uniform block U in FRAGMENT shader exceeds GL_MAX_UNIFORM_BLOCK_SIZE";
    let p = link_small_stack(VS_A, fragment(fs.clone()));
    assert!(p.log.contains(size), "{}", p.log);
    let p = link_small_stack(&vertex(&block), fragment(fs.clone()));
    let size = "Size of uniform block U in VERTEX shader exceeds GL_MAX_UNIFORM_BLOCK_SIZE";
    assert!(p.log.contains(size), "{}", p.log);
    // The last float of `A` has another type, or another precision, in
    // the vertex shader: the comparison finds it and names its place.
    let last = format!("float m{}; }}", K - 1);
    let other_type = structs.replace(&last, &format!("int m{}; }}", K - 1));
    let other_precision = structs.replace(&last, &format!("lowp float m{}; }}", K - 1));
    assert!(other_type != structs && other_precision != structs);
    for (other, kind) in [(&other_type, "Types"), (&other_precision, "Precisions")] {
        let p = link_small_stack(
            &vertex(&block.replace(&structs, other)),
            fragment(fs.clone()),
        );
        let expected = format!(
            "{kind} of uniform block 'U' member 'U.d.m0.m0.m0.m{}' differ",
            K - 1
        );
        assert!(p.log.contains(&expected), "{}", p.log);
    }
    // A uniform of the default block: used, it is too large; not used, in
    // both stages, the link compares the types and the precisions.
    let fs = format!("{HEAD}{structs}uniform D u;\nvoid main() {{ o = vec4(u.{first}); }}\n");
    let p = link_small_stack(VS_A, fragment(fs));
    assert!(p.log.contains("uniforms count exceeds"), "{}", p.log);
    let fs = format!("{HEAD}{structs}uniform D u;\nvoid main() {{ o = vec4(1.0); }}\n");
    let p = link_small_stack(
        &vertex(&format!("{structs}uniform D u;\n")),
        fragment(fs.clone()),
    );
    assert!(p.linked, "{}", p.log);
    assert_eq!(p.uniforms.len(), 0);
    let p = link_small_stack(
        &vertex(&format!("{other_type}uniform D u;\n")),
        fragment(fs.clone()),
    );
    let types = "Types of uniform 'u' differ between VERTEX and FRAGMENT shaders.";
    assert!(p.log.contains(types), "{}", p.log);
    let p = link_small_stack(
        &vertex(&format!("{other_precision}uniform D u;\n")),
        fragment(fs),
    );
    let precisions = format!(
        "Precisions of uniform 'u' member 'u.m0.m0.m0.m{}' differ",
        K - 1
    );
    assert!(p.log.contains(&precisions), "{}", p.log);
    // Samplers instead of floats: the count of the texture units.
    let samplers = nested_structs(K, "sampler2D");
    let fs = format!(
        "{HEAD}{samplers}uniform D u;\nvoid main() {{ o = texture(u.{first}, vec2(0.0)); }}\n"
    );
    let p = link_small_stack(VS_A, fragment(fs));
    assert!(
        p.log.contains("texture image units count exceeds"),
        "{}",
        p.log
    );
    // A global of such a type that is as large as the checks allow
    // (810,000 floats): the emitter writes one helper for the zero value
    // of each type.
    let structs = nested_structs(30, "float");
    let fs = format!("{HEAD}{structs}D g;\nvoid main() {{ o = vec4(g.{first}); }}\n");
    let p = link_small_stack(VS_A, fragment(fs.clone()));
    assert!(p.linked, "{}", p.log);
    let text = &p.fragment.as_ref().expect("text").text;
    assert!(text.len() < 4 * fs.len(), "{}", text.len());
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

#[test]
fn many_declarations_in_both_stages_at_link() {
    // The link finds the declaration of the other stage by name in a map,
    // so its work is linear in the declarations (a search through the
    // list for each took 2 s for the uniforms and varyings below).
    // 16,000 uniform blocks in each stage are compared, and then they are
    // too many.
    let vertex = |decls: &str| {
        format!(
            "#version 300 es\nprecision mediump float;\n{decls}void main() {{ gl_Position = vec4(1.0); }}\n"
        )
    };
    let one = |decls: &str| format!("{HEAD}{decls}void main() {{ o = vec4(1.0); }}\n");
    let blocks = repeated(16_000, |i| format!("uniform B{i} {{ float f{i}; }};\n"));
    let p = link_small_stack(&vertex(&blocks), fragment(one(&blocks)));
    let count = "VERTEX shader uniform block count exceeds GL_MAX_VERTEX_UNIFORM_BUFFERS (12)";
    assert!(p.log.contains(count), "{}", p.log);
    // The last block has another member type in the vertex shader.
    let other = blocks.replace("float f15999;", "int f15999;");
    assert_ne!(other, blocks);
    let p = link_small_stack(&vertex(&other), fragment(one(&blocks)));
    let types = "Types of uniform block 'B15999' member 'B15999.f15999' differ";
    assert!(p.log.contains(types), "{}", p.log);
    // Blocks that only the fragment shader has: the count of both stages.
    let few = repeated(12, |i| format!("uniform V{i} {{ float v{i}; }};\n"));
    let p = link_small_stack(&vertex(&few), fragment(one(&blocks)));
    let count = "FRAGMENT shader uniform block count exceeds GL_MAX_FRAGMENT_UNIFORM_BUFFERS (12)";
    assert!(p.log.contains(count), "{}", p.log);
    // 20,000 uniforms and 20,000 varyings that both stages declare and
    // do not use: the last uniform differs.
    let uniforms = repeated(20_000, |i| format!("uniform float u{i};\n"));
    let outputs = repeated(20_000, |i| format!("out float v{i};\n"));
    let inputs = repeated(20_000, |i| format!("in float v{i};\n"));
    let vs = vertex(&format!("{uniforms}{outputs}"));
    let p = link_small_stack(&vs, fragment(one(&format!("{uniforms}{inputs}"))));
    assert!(p.linked, "{}", p.log);
    assert_eq!(p.uniforms.len(), 0);
    let other = uniforms.replace("uniform float u19999;", "uniform int u19999;");
    let p = link_small_stack(&vs, fragment(one(&format!("{other}{inputs}"))));
    let types = "Types of uniform 'u19999' differ between VERTEX and FRAGMENT shaders.";
    assert!(p.log.contains(types), "{}", p.log);
}

// ----- GLSL ES 1.00 (ADR 0180 section 5) -----

/// The limits of a WebGL 1 context with the four shader extensions.
fn webgl1() -> Limits {
    Limits {
        webgl1: true,
        token_length: 256,
        extensions: swb_glsl::Extensions {
            standard_derivatives: true,
            shader_texture_lod: true,
            frag_depth: true,
            draw_buffers: true,
        },
        ..Limits::default()
    }
}

/// Compiles a GLSL ES 1.00 fragment shader on a thread with a 2 MiB stack.
fn essl1(source: String, limits: &Limits) -> Shader {
    let limits = limits.clone();
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || compile(Stage::Fragment, &source, &limits))
        .expect("the thread starts")
        .join()
        .expect("the compile does not panic")
}

#[test]
fn essl1_every_prefix_gives_a_verdict() {
    let full = concat!(
        "#extension GL_EXT_draw_buffers : enable\n",
        "#extension GL_OES_standard_derivatives : enable\n",
        "#extension GL_EXT_shader_texture_lod : enable\n",
        "#extension GL_EXT_frag_depth : enable\n",
        "#define F(a, b) ((a) > (b) ? (a) : (b))\n",
        "#if defined(GL_ES) && __VERSION__ == 100 /* c */\n",
        "precision mediump float;\n",
        "#endif\n",
        "uniform sampler2D s[2]; uniform samplerCube c;\n",
        "struct L { vec3 p; float r[2]; };\n",
        "uniform L lights[2];\n",
        "varying vec2 v; invariant varying vec3 w;\n",
        "const int N = 2; float t = lights[0].r[1];\n",
        "float g(const in float x, out vec2 y) { y = vec2(x); return x; }\n",
        "void main() {\n",
        "  vec2 y; float a = F(g(1.0, y), 2e1) + t;\n",
        "  for (int i = 0; i < N; i++) { if (i == 1) continue; a += lights[i].r[0] + texture2D(s[i], v).x; }\n",
        "  for (float f = 4.0; f >= 0.5; f -= 0.5) { a -= dFdx(f * v.x); }\n",
        "  gl_FragData[1] = textureCube(c, w) + texture2DLodEXT(s[0], y, a) * vec4(a, 1, 0, true ? 1.0 : 0.0);\n",
        "  gl_FragDepthEXT = gl_FragCoord.z * gl_DepthRange.diff;\n",
        "}\n",
    );
    let apple = Limits {
        dialect: swb_glsl::Dialect::AppleGl410,
        ..webgl1()
    };
    let whole = essl1(full.to_owned(), &webgl1());
    assert!(whole.compiled, "{}", whole.log);
    for limits in [webgl1(), apple, Limits::default()] {
        for end in (0..full.len()).filter(|&i| full.is_char_boundary(i)) {
            let prefix = compile(Stage::Fragment, &full[..end], &limits);
            assert!(
                prefix.compiled || !prefix.log.is_empty(),
                "prefix of {end} bytes"
            );
            let without = format!("{}{}", &full[..end], &full[(end + 1).min(full.len())..]);
            let shader = compile(Stage::Fragment, &without, &limits);
            assert!(
                shader.compiled || !shader.log.is_empty(),
                "byte {end} removed"
            );
            // What compiles is emitted, and the GLSL ES 3.00 text compiles
            // again.
            for shader in [prefix, shader] {
                if !shader.compiled {
                    continue;
                }
                let text = swb_glsl::emit(&shader, &limits).expect("emitted").text;
                if limits.dialect == swb_glsl::Dialect::Es300 {
                    let again = compile(Stage::Fragment, &text, &Limits::default());
                    assert!(again.compiled, "byte {end}: {}\n{text}", again.log);
                }
            }
        }
    }
}

#[test]
fn essl1_sizes_and_depths() {
    let limits = webgl1();
    // The deepest nesting of loops that the parser allows.
    let mut loops = String::new();
    for i in 0..120 {
        let _ = write!(loops, "for (int i{i} = 0; i{i} < 2; i{i}++) {{ ");
    }
    let source = format!(
        "precision mediump float; uniform float a[2];\nvoid main() {{ float x = 0.0; {loops}x += a[i119];{} gl_FragColor = vec4(x); }}\n",
        " }".repeat(120)
    );
    let shader = essl1(source, &limits);
    assert!(shader.compiled, "{}", shader.log);
    // An index expression of 100,000 loop indices, and an index inside
    // an index, 200 deep: the walk of the index rule has no recursion.
    let sum = vec!["i"; 100_000].join("+");
    let nested = format!("{}0{}", "k[".repeat(200), "]".repeat(200));
    let source = format!(
        "precision mediump float; uniform float a[2]; uniform int k[2];\nvoid main() {{ float x = 0.0; for (int i = 0; i < 2; i++) {{ x += a[{sum}] + a[{nested}]; }} gl_FragColor = vec4(x); }}\n"
    );
    let shader = essl1(source, &limits);
    assert_error(
        &shader,
        "Index expression can only contain const or loop symbols",
    );
    // 20,000 calls of a texture function with a loop index: the emitted
    // text is linear in the source in both dialects (one helper for GLSL
    // ES 3.00).
    let calls = vec!["texture2D(s[i], v)"; 20_000].join("+");
    let source = format!(
        "precision mediump float; uniform sampler2D s[4]; varying vec2 v;\nvoid main() {{ for (int i = 0; i < 4; i++) {{ gl_FragColor += {calls}; }} }}\n"
    );
    for dialect in [swb_glsl::Dialect::Es300, swb_glsl::Dialect::AppleGl410] {
        let limits = Limits {
            dialect,
            ..webgl1()
        };
        let shader = essl1(source.clone(), &limits);
        assert!(shader.compiled, "{}", shader.log);
        let text = swb_glsl::emit(&shader, &limits).expect("emitted").text;
        assert!(text.len() < 4 * source.len(), "{}", text.len());
    }
    // 4,000 global initializers that are assignments at the start of
    // `main`, each naming the one before it.
    let mut source = String::from("precision mediump float; uniform float u; float g0 = u;\n");
    for i in 1..4000 {
        let _ = writeln!(source, "float g{i} = g{} + 1.0;", i - 1);
    }
    source.push_str("void main() { gl_FragColor = vec4(g3999); }\n");
    let shader = essl1(source.clone(), &limits);
    assert!(shader.compiled, "{}", shader.log);
    let text = swb_glsl::emit(&shader, &limits).expect("emitted").text;
    assert!(text.len() < 4 * source.len(), "{}", text.len());
    // A token longer than WebGL 1 allows, and one that is as long.
    let long = "a".repeat(257);
    let shader = essl1(format!("uniform int {long};\nvoid main() {{}}\n"), &limits);
    assert!(!shader.compiled);
    let shader = essl1(
        format!("uniform int {};\nvoid main() {{}}\n", &long[..256]),
        &limits,
    );
    assert!(shader.compiled, "{}", shader.log);
}
