//! Tests of the parser: the tree of each grammar rule, scopes and type
//! names, and the places of errors.

use std::fmt::Write as _;

use crate::tree::{
    ArraySize, Callee, Condition, DeclKind, ExprId, ExprKind, External, StmtId, StmtKind, Storage,
    Tree, TypeBase, TypeSpec,
};
use crate::{Limits, Shader, Stage, compile};

const HEAD: &str = "#version 300 es\nprecision mediump float;\n";

fn shader(stage: Stage, src: &str) -> Shader {
    compile(stage, src, &Limits::default())
}

/// The tree of a vertex shader that must compile.
fn tree(body: &str) -> Tree {
    let s = shader(Stage::Vertex, &format!("{HEAD}{body}"));
    assert!(s.compiled, "{body:?}: {}", s.log);
    s.tree.expect("a tree")
}

/// The log of a vertex shader that must fail.
fn error(body: &str) -> String {
    let s = shader(Stage::Vertex, &format!("{HEAD}{body}"));
    assert!(!s.compiled, "{body:?} compiled");
    s.log
        .trim_end_matches('\0')
        .trim_end_matches('\n')
        .to_owned()
}

fn spec(t: &Tree, s: &TypeSpec) -> String {
    let mut out = match s.base {
        TypeBase::Basic(b) => crate::token::basic_type_name(b).to_owned(),
        TypeBase::StructDef(id) | TypeBase::StructRef(id) => t
            .struct_def(id)
            .name
            .map_or("<anon>", |n| t.name(n))
            .to_owned(),
    };
    if let Some(a) = s.array {
        out.push_str(&array(t, a));
    }
    out
}

fn array(t: &Tree, a: ArraySize) -> String {
    match a {
        ArraySize::Unsized => "[]".to_owned(),
        ArraySize::Sized(e) => format!("[{}]", expr(t, e)),
    }
}

/// An expression as an S-expression.
fn expr(t: &Tree, id: ExprId) -> String {
    let list = |args: &[ExprId]| {
        args.iter()
            .map(|&a| expr(t, a))
            .collect::<Vec<_>>()
            .join(" ")
    };
    match &t.expr(id).kind {
        ExprKind::Ident(n) => t.name(*n).to_owned(),
        ExprKind::Int(v) => format!("{v}"),
        ExprKind::Uint(v) => format!("{v}u"),
        ExprKind::Float(v) => format!("{v:?}"),
        ExprKind::Bool(v) => format!("{v}"),
        ExprKind::Unary(op, a) => format!("({op:?} {})", expr(t, *a)),
        ExprKind::PostInc(a) => format!("(post++ {})", expr(t, *a)),
        ExprKind::PostDec(a) => format!("(post-- {})", expr(t, *a)),
        ExprKind::Binary(op, a, b) => format!("({op:?} {} {})", expr(t, *a), expr(t, *b)),
        ExprKind::Assign(op, a, b) => format!("(={op:?} {} {})", expr(t, *a), expr(t, *b)),
        ExprKind::Ternary(c, a, b) => {
            format!("(? {} {} {})", expr(t, *c), expr(t, *a), expr(t, *b))
        }
        ExprKind::Index(a, i) => format!("([] {} {})", expr(t, *a), expr(t, *i)),
        ExprKind::Field(a, n) => format!("(. {} {})", expr(t, *a), t.name(*n)),
        ExprKind::Call {
            callee: Callee::Function(n),
            args,
        } => format!("(call {} {})", t.name(*n), list(args)),
        ExprKind::Call {
            callee: Callee::Constructor(s),
            args,
        } => format!("(new {} {})", spec(t, s), list(args)),
        ExprKind::Method { object, name, args } => {
            format!(
                "(method {} {} {})",
                expr(t, *object),
                t.name(*name),
                list(args)
            )
        }
    }
}

/// A statement in a short form.
fn stmt(t: &Tree, id: StmtId) -> String {
    match &t.stmt(id).kind {
        StmtKind::Block { stmts, scope } => {
            let inner: Vec<String> = stmts.iter().map(|&s| stmt(t, s)).collect();
            format!("{}{{{}}}", if *scope { "" } else { "~" }, inner.join(" "))
        }
        StmtKind::Decl(d) => decl(t, *d),
        StmtKind::Expr(None) => ";".to_owned(),
        StmtKind::Expr(Some(e)) => format!("{};", expr(t, *e)),
        StmtKind::If {
            cond,
            then,
            otherwise,
        } => {
            let mut s = format!("if {} {}", expr(t, *cond), stmt(t, *then));
            if let Some(o) = otherwise {
                let _ = write!(s, " else {}", stmt(t, *o));
            }
            s
        }
        StmtKind::Switch { selector, body } => {
            let inner: Vec<String> = body.iter().map(|&s| stmt(t, s)).collect();
            format!("switch {} [{}]", expr(t, *selector), inner.join(" "))
        }
        StmtKind::Case(Some(e)) => format!("case {}:", expr(t, *e)),
        StmtKind::Case(None) => "default:".to_owned(),
        StmtKind::While { cond, body } => {
            format!("while {} {}", condition(t, *cond), stmt(t, *body))
        }
        StmtKind::DoWhile { body, cond } => {
            format!("do {} while {}", stmt(t, *body), expr(t, *cond))
        }
        StmtKind::For {
            init,
            cond,
            step,
            body,
        } => format!(
            "for {} {} {} {}",
            stmt(t, *init),
            cond.map_or("-".to_owned(), |c| condition(t, c)),
            step.map_or("-".to_owned(), |e| expr(t, e)),
            stmt(t, *body)
        ),
        StmtKind::Continue => "continue;".to_owned(),
        StmtKind::Break => "break;".to_owned(),
        StmtKind::Return(None) => "return;".to_owned(),
        StmtKind::Return(Some(e)) => format!("return {};", expr(t, *e)),
        StmtKind::Discard => "discard;".to_owned(),
    }
}

fn condition(t: &Tree, c: Condition) -> String {
    match c {
        Condition::Expr(e) => expr(t, e),
        Condition::Decl(d) => decl(t, d),
    }
}

fn decl(t: &Tree, id: crate::tree::DeclId) -> String {
    match &t.decl(id).kind {
        DeclKind::Variables { ty, vars } => {
            let names: Vec<String> = vars
                .iter()
                .map(|v| {
                    let mut s = t.name(v.name).to_owned();
                    if let Some(a) = v.array {
                        s.push_str(&array(t, a));
                    }
                    if let Some(e) = v.init {
                        let _ = write!(s, "={}", expr(t, e));
                    }
                    s
                })
                .collect();
            format!("decl {} {}", spec(t, &ty.spec), names.join(","))
        }
        DeclKind::Precision { precision, spec: s } => {
            format!("precision {precision:?} {}", spec(t, s))
        }
        DeclKind::Invariant { names } => {
            let n: Vec<&str> = names.iter().map(|(n, _)| t.name(*n)).collect();
            format!("invariant {}", n.join(","))
        }
        DeclKind::Qualifiers(_) => "qualifiers".to_owned(),
        DeclKind::Block(b) => format!("block {b}"),
        DeclKind::Prototype(f) => format!("prototype {}", t.name(t.function(*f).name)),
    }
}

/// The body of `main` in `void main() { body }`.
fn main_body(body: &str) -> String {
    main_body_with("", body)
}

/// The body of `main` in `globals void main() { body }`.
fn main_body_with(globals: &str, body: &str) -> String {
    let t = tree(&format!("{globals}\nvoid main() {{ {body} }}"));
    let f = t
        .external
        .iter()
        .rev()
        .find_map(|e| match e {
            External::Function(f) => Some(*f),
            External::Decl(_) => None,
        })
        .expect("main");
    let b = t.function(f).body.expect("a body");
    stmt(&t, b)
}

/// The tree of one expression statement in `main`.
fn expression(e: &str) -> String {
    expression_with("", e)
}

/// The tree of one expression statement in `main`, after `globals`.
fn expression_with(globals: &str, e: &str) -> String {
    let body = main_body_with(globals, &format!("{e};"));
    body.trim_start_matches("~{")
        .trim_end_matches(";}")
        .to_owned()
}

#[test]
fn precedence_and_associativity() {
    let floats = "float a, b, c, d, e, f; vec4 m[2]; int n;";
    let e = |x: &str| expression_with(floats, x);
    assert_eq!(e("a + b * c - d"), "(Sub (Add a (Mul b c)) d)");
    assert_eq!(e("a = b = c"), "(=Assign a (=Assign b c))");
    assert_eq!(
        expression_with("float a, c, e, f; bool b, d;", "a += b ? c : d ? e : f"),
        "(=Add a (? b c (? d e f)))"
    );
    assert_eq!(
        expression_with(
            "bool a, b, c, g; int h, i, j, k, l;",
            "a || b ^^ c && g == h < i << j + k * l"
        ),
        "(Or a (Xor b (And c (Eq g (Lt h (Shl i (Add j (Mul k l))))))))"
    );
    assert_eq!(
        expression_with("int d, e, f, g;", "d | e ^ f & g"),
        "(BitOr d (BitXor e (BitAnd f g)))"
    );
    assert_eq!(e("a - b - c"), "(Sub (Sub a b) c)");
    assert_eq!(e("-a++"), "(Minus (post++ a))");
    assert_eq!(e("++m[n].x"), "(PreInc (. ([] m n) x))");
    assert_eq!(e("!(a < b)"), "(Not (Lt a b))");
    assert_eq!(e("a = (b, c)"), "(=Assign a (Comma b c))");
    assert_eq!(e("n <<= 2"), "(=Shl n 2)");
    assert_eq!(expression_with("bool a;", "a = !a"), "(=Assign a (Not a))");
}

#[test]
fn primary_expressions_and_calls() {
    assert_eq!(expression("3000000000"), "-1294967296");
    assert_eq!(expression("0xffffffffu"), "4294967295u");
    assert_eq!(expression(".5e1"), "5.0");
    assert_eq!(expression("true"), "true");
    assert_eq!(expression("vec4(1.0)"), "(new vec4 1.0)");
    assert_eq!(expression("float[2](1.0, 2.0)"), "(new float[2] 1.0 2.0)");
    assert_eq!(expression("float[](1.0)"), "(new float[] 1.0)");
    let f = "float f() { return 1.0; } float x[2];";
    assert_eq!(expression_with(f, "f()"), "(call f )");
    assert_eq!(expression_with(f, "f(void)"), "(call f )");
    assert_eq!(expression("max(1.0, 2.0)"), "(call max 1.0 2.0)");
    assert_eq!(expression_with(f, "x.length()"), "(method x length )");
    assert_eq!(expression("vec2(1.0).yx"), "(. (new vec2 1.0) yx)");
}

#[test]
fn statements() {
    let globals = "bool a, b; float x, y; int n;";
    let main_body = |body: &str| main_body_with(globals, body);
    assert_eq!(main_body(";"), "~{;}");
    assert_eq!(
        main_body("if (a) if (b) x; else y;"),
        "~{if a if b x; else y;}"
    );
    assert_eq!(
        main_body("if (a) { x; } else { y; }"),
        "~{if a ~{x;} else ~{y;}}"
    );
    assert_eq!(
        main_body("for (int i = 0; i < 3; i++) { x; }"),
        "~{for decl int i=0 (Lt i 3) (post++ i) ~{x;}}"
    );
    assert_eq!(main_body("for (;;) break;"), "~{for ; - - break;}");
    assert_eq!(
        main_body("while (bool b = true) continue;"),
        "~{while decl bool b=true continue;}"
    );
    assert_eq!(main_body("while (bool(1)) {}"), "~{while (new bool 1) ~{}}");
    assert_eq!(
        main_body("do x++; while (false);"),
        "~{do (post++ x); while false}"
    );
    assert_eq!(
        main_body("switch (n) { case 1: case 2: x; break; default: return; }"),
        "~{switch n [case 1: case 2: x; break; default: return;]}"
    );
    assert_eq!(main_body("{ { return; } }"), "~{{{return;}}}");
    let fragment = shader(
        Stage::Fragment,
        &format!("{HEAD}float f() {{ discard; return 1.0; }}\nvoid main() {{}}"),
    );
    assert!(fragment.compiled, "{}", fragment.log);
}

#[test]
fn declarations_and_constructors_in_statements() {
    assert_eq!(main_body("vec4(1.0);"), "~{(new vec4 1.0);}");
    assert_eq!(main_body("vec4 v;"), "~{decl vec4 v}");
    assert_eq!(
        main_body("vec4(1.0).x + 1.0;"),
        "~{(Add (. (new vec4 1.0) x) 1.0);}"
    );
    assert_eq!(
        main_body("const float a = 1.0, b[2] = float[2](a, a);"),
        "~{decl float a=1.0,b[2]=(new float[2] a a)}"
    );
    assert_eq!(
        main_body("float a[] = float[](1.0);"),
        "~{decl float a[]=(new float[] 1.0)}"
    );
    assert_eq!(main_body("float[3] a;"), "~{decl float[3] a}");
    assert_eq!(main_body("highp float h;"), "~{decl float h}");
    assert_eq!(main_body("precision lowp int;"), "~{precision Low int}");
    assert_eq!(
        main_body("struct S { float x; } s; S t = S(1.0);"),
        "~{decl S s decl S t=(new S 1.0)}"
    );
}

#[test]
fn type_names_follow_scopes() {
    // A variable hides a struct name in an inner scope; the name is a type
    // again outside.
    let body = "struct S { float x; }; void main() { { float S; S = 1.0; } S s; }";
    let t = tree(body);
    assert_eq!(t.structs.len(), 1);
    // A struct of an inner scope is unknown outside it.
    assert!(
        error("void main() { { struct T { float x; }; } T t; }")
            .contains("'T' : undeclared identifier")
    );
    // A parameter hides a type in the function.
    tree("struct S { float x; }; float f(float S) { return S; } void main() {}");
}

#[test]
fn global_declarations() {
    let t = tree(concat!(
        "invariant centroid out vec4 a;\n",
        "smooth out vec4 b;\n",
        "flat out int c;\n",
        "layout(location = 2) in vec4 d;\n",
        "layout(std140, row_major) uniform;\n",
        "invariant gl_Position;\n",
        "uniform highp sampler2DArray s;\n",
        "struct L { vec3 p; float r[2]; } lights[4];\n",
        "float f(const in highp float x, out vec2 y[2], float);\n",
        "void g(void) {}\n",
        "void main() {}\n",
    ));
    let kinds: Vec<String> = t
        .external
        .iter()
        .map(|e| match e {
            External::Decl(d) => decl(&t, *d),
            External::Function(f) => format!("function {}", t.name(t.function(*f).name)),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "precision Medium float",
            "decl vec4 a",
            "decl vec4 b",
            "decl int c",
            "decl vec4 d",
            "qualifiers",
            "invariant gl_Position",
            "decl sampler2DArray s",
            "decl L lights[4]",
            "prototype f",
            "function g",
            "function main",
        ]
    );
    let DeclKind::Variables { ty, .. } = &t.decl(crate::tree::DeclId(1)).kind else {
        panic!("a variable")
    };
    assert!(ty.qualifiers.invariant);
    assert_eq!(ty.qualifiers.storage, Some(Storage::CentroidOut));
    let DeclKind::Variables { ty, .. } = &t.decl(crate::tree::DeclId(4)).kind else {
        panic!("a variable")
    };
    assert_eq!(ty.qualifiers.layout.len(), 1);
    assert_eq!(ty.qualifiers.layout[0].value, Some(2));
    let proto = t.function(crate::tree::FunctionId(0));
    assert_eq!(proto.params.len(), 3);
    assert!(proto.params[0].is_const);
    assert_eq!(
        proto.params[1]
            .array
            .map(|a| matches!(a, ArraySize::Sized(_))),
        Some(true)
    );
    assert_eq!(proto.params[2].name, None);
}

#[test]
fn syntax_error_places() {
    assert_eq!(
        error("float x\nvoid main() {}"),
        "ERROR: 0:4: 'void' : syntax error"
    );
    assert_eq!(
        error("void main() { float a, b; a + b = 1.0; }"),
        "ERROR: 0:3: '=' : syntax error"
    );
    assert_eq!(error("void main() {"), "ERROR: 0:3: '' : syntax error");
    assert_eq!(
        error("float x;\nvoid main() {}\nvoid f() { x = ; }"),
        "ERROR: 0:5: ';' : syntax error"
    );
    assert_eq!(error("struct S {};"), "ERROR: 0:3: '}' : syntax error");
    assert_eq!(
        error("layout(location = -1) in vec4 a;"),
        "ERROR: 0:3: '-' : syntax error"
    );
    assert_eq!(
        error("void main() { else; }"),
        "ERROR: 0:3: 'else' : syntax error"
    );
    assert_eq!(error("void main() {}\n;"), "ERROR: 0:4: ';' : syntax error");
    assert_eq!(
        error("void f(float a[]) {}"),
        "ERROR: 0:3: ']' : syntax error"
    );
    assert_eq!(
        error("void main() { int x = 1 }"),
        "ERROR: 0:3: '}' : syntax error"
    );
    assert_eq!(
        error("void main() { do {} while (true) }"),
        "ERROR: 0:3: '}' : syntax error"
    );
}

#[test]
fn front_end_errors() {
    assert_eq!(
        error("in flat vec4 v;"),
        "ERROR: 0:3: 'qualifier sequence' : Storage qualifiers have to be after interpolation qualifiers."
    );
    assert_eq!(
        error("out invariant vec4 v;"),
        "ERROR: 0:3: 'qualifier sequence' : The invariant qualifier has to be first in the expression."
    );
    assert_eq!(
        error("in in vec4 v;"),
        "ERROR: 0:3: 'qualifier sequence' : Only one storage qualifier is allowed."
    );
    assert_eq!(
        error("centroid vec4 v;"),
        "ERROR: 0:3: 'qualifier sequence' : centroid must be followed by in or out."
    );
    assert_eq!(
        error("invariant vec4 v;"),
        "ERROR: 0:3: 'qualifier sequence' : The invariant qualifier needs a storage qualifier."
    );
    assert_eq!(
        error("void main() { float f(float); }"),
        "ERROR: 0:3: 'function' : local function prototype declarations are not allowed"
    );
    assert_eq!(
        error("struct T { struct U { float x; } u; };"),
        "ERROR: 0:3: 'struct' : Embedded struct definitions are not allowed"
    );
    assert_eq!(
        error("uniform Block { float x; }"),
        "ERROR: 0:3: '' : syntax error"
    );
    assert_eq!(
        error("uniform Block { float x; } a, b;"),
        "ERROR: 0:3: ',' : syntax error"
    );
    assert_eq!(
        error("uniform Block { };"),
        "ERROR: 0:3: '}' : syntax error"
    );
    assert_eq!(
        error("uniform Block { float x; } b[2][2];"),
        "ERROR: 0:3: '[]' : arrays of arrays supported in GLSL ES 3.10 and above only"
    );
    assert_eq!(
        error("in Block { float x; };"),
        "ERROR: 0:3: 'in' : invalid qualifier: interface blocks must be uniform in version lower than GLSL ES 3.10"
    );
    assert_eq!(error("void f() {}"), "ERROR: -1:-1: '' : Missing main()");
    assert_eq!(
        error("void main() { float a[]; }"),
        "ERROR: 0:3: 'a' : implicitly sized arrays only allowed for tessellation shaders or geometry shader inputs"
    );
}

#[test]
fn declared_names() {
    for (body, token) in [
        ("float gl_x;", "gl_"),
        ("void webgl_f() {}", "webgl_"),
        ("float f(float _webgl_p) { return 1.0; }", "_webgl_"),
        ("struct gl_S { float x; };", "gl_"),
        ("struct S { float webgl_m; };", "webgl_"),
        ("void main() { for (int gl_i = 0; ; ) {} }", "gl_"),
        ("void main() { while (bool gl_b = true) {} }", "gl_"),
        ("float a, gl_b;", "gl_"),
    ] {
        let log = error(body);
        assert_eq!(
            log,
            format!("ERROR: 0:3: '{token}' : reserved built-in name"),
            "{body}"
        );
    }
    assert_eq!(
        error("float a__b;"),
        "ERROR: 0:3: 'a__b' : identifiers containing two consecutive underscores (__) are reserved as possible future keywords"
    );
    // A built-in output may be redeclared invariant.
    tree("invariant gl_Position; void main() {}");
}

#[test]
fn struct_nesting() {
    let ok = "struct A { float x; }; struct B { A a; }; struct C { B b[2]; }; struct D { C c; }; void main() {}";
    tree(ok);
    let deep = "struct A { float x; }; struct B { A a; }; struct C { B b; }; struct D { C c; };\nstruct E { float f; D d; }; void main() {}";
    assert_eq!(
        error(deep),
        "ERROR: 0:4: 'd' : Reference of struct type D exceeds maximum allowed nesting level of 4"
    );
}

#[test]
fn error_order() {
    // A declaration error comes before a directive error on a later line.
    assert_eq!(
        error("float a__b = 1.0;\n#error late").lines().next(),
        Some(
            "ERROR: 0:3: 'a__b' : identifiers containing two consecutive underscores (__) are reserved as possible future keywords"
        )
    );
    // A directive error is reported where the parser reaches it.
    assert_eq!(error("float x\n#error here\n;"), "ERROR: 0:4: '' :  here");
    // Warnings before the error stay; warnings after it go.
    let s = shader(
        Stage::Vertex,
        &format!("{HEAD}#pragma one\nfloat x\nvoid main() {{}}\n#pragma two\n"),
    );
    assert_eq!(
        s.log,
        "WARNING: 0:3: 'one' : unrecognized pragma\nERROR: 0:5: 'void' : syntax error\n\0"
    );
    // A float overflow warns; the shader compiles.
    let s = shader(
        Stage::Vertex,
        &format!("{HEAD}float f = 1e40; void main() {{}}"),
    );
    assert!(s.compiled);
    assert_eq!(s.log, "WARNING: 0:3: '1e40' : Float overflow\n\0");
}

#[test]
fn results() {
    // A source without `#version` is GLSL ES 1.00.
    let s = shader(Stage::Vertex, "void main() {}");
    assert_eq!(s.version, crate::Version::Es100);
    assert!(s.compiled, "{}", s.log);
    assert!(s.tree.is_some());
    let s = shader(
        Stage::Vertex,
        "#version 300 es\nuniform B { float x; };\nvoid main() {}",
    );
    assert_eq!(s.version, crate::Version::Es300);
    assert!(s.compiled, "{}", s.log);
    let s = shader(
        Stage::Vertex,
        "#version 300 es\n#pragma STDGL invariant(all)\nvoid main() {}",
    );
    assert!(s.compiled);
    assert!(s.tree.expect("a tree").invariant_all);
    let s = shader(Stage::Fragment, "#version 300 es\nvoid main() {}\0 garbage");
    assert!(s.compiled, "{}", s.log);
}
