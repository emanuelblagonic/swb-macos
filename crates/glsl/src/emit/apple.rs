//! The dialect for the OpenGL 4.1 of macOS ([`Dialect::AppleGl410`], ADR
//! 0179): the emitted text as GLSL 4.10 core, with what Apple's compiler
//! needs. The differences from the GLSL ES 3.00 text are few, and each is
//! measured on Apple's software renderer and on the Apple M1 renderer
//! (macOS 26):
//!
//! - **Header:** `#version 410 core`. GLSL 4.10 takes the precision
//!   statements and qualifiers of GLSL ES and gives them no meaning (GLSL
//!   4.10 §4.5), so they stay.
//! - **Built-in functions** that GLSL 4.10 does not have (GLSL ES 3.00
//!   §8.4): `packSnorm2x16`, `unpackSnorm2x16`, `packHalf2x16`,
//!   `unpackHalf2x16` are helper functions (`_m` + a name; the helpers'
//!   locals start with `_m` too), written only into a shader that calls
//!   them.
//! - **Constant calls:** a call of a built-in function with constant
//!   arguments is a constant expression in GLSL ES 3.00 (§4.3.3). Apple's
//!   compiler does not take every such call as one: a call of a helper
//!   function never is, and `inverse` and `determinant` are not (`const
//!   mat2 m = inverse(mat2(1.0));` gives "Initializer not allowed", and a
//!   global constant from `inverse` of a `mat3` or `mat4` ends the process
//!   on the M1 renderer). So each call of a built-in function that the
//!   checker folded is written as its value: a literal, or a constructor
//!   of literals. The value is the checker's, the same that the checker
//!   used for an array size or a `case` label.
//! - **Built-in constants** are written as their values of the checks, in
//!   every dialect ([`Target::constant`]). Apple's GLSL 4.10 does not have
//!   four of them (`gl_MaxVertexOutputVectors`,
//!   `gl_MaxFragmentInputVectors`, `gl_MinProgramTexelOffset`,
//!   `gl_MaxProgramTexelOffset`).
//! - **`invariant`:** GLSL 4.10 wants the same invariance on a fragment
//!   input as on the vertex output (GLSL 4.10 §4.6.1; GLSL ES 3.00 has no
//!   `invariant` on inputs), so the link names the invariant vertex outputs
//!   and the fragment shader declares those inputs `invariant`.
//! - **`switch`:** Apple's compiler ends the process for an empty
//!   statement, and on the M1 renderer for a block with nothing in it,
//!   directly in the statements of a `switch`. Those are not written; a
//!   `switch` that would then end with a label ends with `break;`.
//! - **`continue` in a `switch`:** a program whose shader has a `continue`
//!   in a `switch` in a loop does not link. A flag (`_c` + a number) takes
//!   its place: the `continue` sets the flag and breaks out of the
//!   `switch`, and the loop continues after the `switch`.
//! - **Expressions with effects** (ADR 0185): Apple's compiler evaluates
//!   the right operand of `&&` and `||` always, does not evaluate the
//!   object of `.length()`, and evaluates the index of an `inout` argument
//!   twice (M1 renderer). With an assignment, `++`, `--` or a call with an
//!   effect there, the result is wrong. Such an expression is written as
//!   statements with temporaries (`_w` + a number): `effects.rs` finds
//!   them, `lower.rs` writes them. A shader without such an expression
//!   keeps its text.

use std::collections::HashMap;

use super::expr::{float_literal, int_literal};
use super::{Emitter, num_name};
use crate::Limits;
use crate::sema::Value;
use crate::tree::{ExprId, StmtId, StmtKind};
use crate::types::Base;

/// The GLSL dialect of the emitted text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dialect {
    /// GLSL ES 3.00, for a driver of OpenGL ES 3.0 (ADR 0061).
    #[default]
    Es300,
    /// GLSL 4.10 core for the OpenGL 4.1 of macOS, with the workarounds for
    /// Apple's compiler (ADR 0179).
    AppleGl410,
}

impl Dialect {
    /// The dialect of the driver that swb uses on this system: GLSL 4.10
    /// on macOS, GLSL ES 3.00 elsewhere.
    #[must_use]
    pub const fn native() -> Dialect {
        if cfg!(target_os = "macos") {
            Dialect::AppleGl410
        } else {
            Dialect::Es300
        }
    }

    /// The first line of the emitted text.
    pub(super) fn version_line(self) -> &'static str {
        match self {
            Dialect::Es300 => "#version 300 es\n",
            Dialect::AppleGl410 => "#version 410 core\n",
        }
    }
}

/// What an emission is for: the dialect and what the dialect needs.
#[derive(Clone, Copy)]
pub(crate) struct Target<'a> {
    pub(crate) dialect: Dialect,
    /// The page names of the vertex outputs that are `invariant`, for the
    /// fragment shader of a link ([`Dialect::AppleGl410`] only).
    pub(crate) invariant_inputs: &'a [&'a str],
    /// The limits of the checks: the values of the built-in constants.
    pub(crate) limits: &'a Limits,
}

impl<'a> Target<'a> {
    /// The target of a shader on its own, in the dialect of `limits`.
    pub(crate) fn new(limits: &'a Limits) -> Target<'a> {
        Target {
            dialect: limits.dialect,
            invariant_inputs: &[],
            limits,
        }
    }

    /// The text of a built-in constant of GLSL ES 3.00: its value in the
    /// context, the one that the checker used. `None` for every other
    /// name. The driver's own constant can be another number: a context
    /// has at most 6 draw buffers and 64 texture units, and the compilers
    /// of the drivers say 8 and more (the conformance test
    /// `conformance2/rendering/draw-buffers` compares `gl_MaxDrawBuffers`
    /// with `MAX_DRAW_BUFFERS`; Chrome, measured: probe case
    /// `shader-limits`). A GLSL ES 1.00 shader has its constants from
    /// `essl1::builtin_name`.
    pub(super) fn constant(&self, name: &str) -> Option<String> {
        let (_, value) = crate::sema::builtin_constant(name, self.limits)?;
        Some(format!("({value})"))
    }
}

/// The helper functions of the dialect: the name in GLSL ES, the helper's
/// name, the text. The conversions to and from half floats (`_mh`, `_mg`)
/// are [`HALF`]; both half helpers need them.
const HELPERS: [(&str, &str, &str); 4] = [
    (
        "packSnorm2x16",
        "_mPackSnorm",
        "uint _mPackSnorm(vec2 _mv) { ivec2 _mi = ivec2(round(clamp(_mv, -1.0, 1.0) * 32767.0)); return (uint(_mi.x) & 0xFFFFu) | ((uint(_mi.y) & 0xFFFFu) << 16); }\n",
    ),
    (
        "unpackSnorm2x16",
        "_mUnpackSnorm",
        "vec2 _mUnpackSnorm(uint _mv) { return clamp(vec2(ivec2(int(_mv << 16) >> 16, int(_mv) >> 16)) / 32767.0, -1.0, 1.0); }\n",
    ),
    (
        "packHalf2x16",
        "_mPackHalf",
        "uint _mPackHalf(vec2 _mv) { return _mh(_mv.x) | (_mh(_mv.y) << 16); }\n",
    ),
    (
        "unpackHalf2x16",
        "_mUnpackHalf",
        "vec2 _mUnpackHalf(uint _mv) { return vec2(_mg(_mv & 0xFFFFu), _mg(_mv >> 16)); }\n",
    ),
];

/// The bits of [`State::helpers`] of the two half helpers.
const HALF_HELPERS: u8 = 0b1100;

/// A float as the bits of an IEEE half float (`_mh`: round to nearest
/// even, out of range to infinity) and back (`_mg`), as the checker's own
/// folding does it (`sema/builtins.rs`).
const HALF: &str = "\
uint _mh(float _mf) {
  uint _mx = floatBitsToUint(_mf);
  uint _ms = (_mx >> 16) & 0x8000u;
  uint _me = (_mx >> 23) & 0xFFu;
  uint _mm = _mx & 0x7FFFFFu;
  if (_me == 255u) { return _ms | 0x7C00u | (_mm != 0u ? 0x200u : 0u); }
  if (_me > 142u) { return _ms | 0x7C00u; }
  if (_me < 102u) { return _ms; }
  bool _mb = _me >= 113u;
  uint _mn = _mb ? 13u : 126u - _me;
  uint _md = _mb ? _mm : _mm | 0x800000u;
  uint _mv = _mb ? ((_me - 112u) << 10) | (_mm >> 13) : _md >> _mn;
  uint _mr = _md & ((1u << _mn) - 1u);
  uint _mk = 1u << (_mn - 1u);
  if (_mr > _mk || (_mr == _mk && (_mv & 1u) == 1u)) { _mv += 1u; }
  return _ms | _mv;
}
float _mg(uint _mx) {
  uint _ms = (_mx & 0x8000u) << 16;
  uint _me = (_mx >> 10) & 0x1Fu;
  uint _mm = _mx & 0x3FFu;
  if (_me == 31u) { return uintBitsToFloat(_ms | 0x7F800000u | (_mm << 13)); }
  if (_me == 0u) { return uintBitsToFloat(_ms | floatBitsToUint(float(_mm) * 5.9604644775390625e-8)); }
  return uintBitsToFloat(_ms | ((_me + 112u) << 23) | (_mm << 13));
}
";

/// The text of one component of a folded value. A float that is not
/// finite has no literal: it is written by its bits, which Apple's
/// compiler takes as a constant expression. Every NaN has the same bits:
/// the sign of a computed NaN depends on the processor.
fn component(value: Value) -> String {
    match value {
        Value::Bool(v) => v.to_string(),
        Value::Int(v) => int_literal(v),
        Value::Uint(v) => format!("{v}u"),
        Value::Float(v) if v.is_finite() => float_literal(v),
        Value::Float(v) if v.is_nan() => "uintBitsToFloat(0x7fc00000u)".to_owned(),
        Value::Float(v) => format!("uintBitsToFloat(0x{:08x}u)", v.to_bits()),
    }
}

/// The state of the dialect in one emission.
#[derive(Default)]
pub(super) struct State {
    /// The helpers of [`HELPERS`] that the shader calls, one bit each.
    helpers: u8,
    /// What a `continue` is where the emitter is: one entry for each loop
    /// (`None`: a plain `continue`) and for each `switch` with a flag.
    flags: Vec<Option<String>>,
    /// The flags made.
    flag_count: usize,
    /// Whether a `switch` holds a `continue` of a loop around it.
    continues: HashMap<usize, bool>,
    /// The temporaries made for expressions that are written as
    /// statements (`lower.rs`).
    temporaries: usize,
}

impl State {
    /// The name of a new temporary: `_w` and a number, which no other
    /// emitted name starts with.
    pub(super) fn temporary(&mut self) -> String {
        self.temporaries += 1;
        format!("_w{}", self.temporaries - 1)
    }
}

impl Emitter<'_> {
    /// The emitted name of a built-in function.
    pub(super) fn builtin_name(&mut self, name: &'static str) -> &'static str {
        if self.target.dialect != Dialect::AppleGl410 {
            return name;
        }
        match HELPERS.iter().position(|(es, ..)| *es == name) {
            Some(i) => {
                self.apple.helpers |= 1 << i;
                HELPERS[i].1
            }
            None => name,
        }
    }

    /// The value of the call `e` of a built-in function, if the checker
    /// folded it, as the text of a constant expression: a literal for a
    /// scalar, a constructor of literals for a vector or a matrix (in
    /// column order, as the constructor takes them). `None` in the other
    /// dialect and for a call that is not constant.
    pub(super) fn folded_call(&self, e: ExprId) -> Option<String> {
        if self.target.dialect != Dialect::AppleGl410 {
            return None;
        }
        let info = self.info.exprs.get(e.index())?;
        let value = self
            .info
            .folded_calls
            .get(&u32::try_from(e.index()).ok()?)?;
        let Base::Num { scalar, cols, rows } = info.ty.base else {
            return None;
        };
        let count = usize::from(cols) * usize::from(rows);
        if info.ty.array.is_some() || value.len() != count {
            return None;
        }
        let components: Vec<String> = value.iter().map(|&v| component(v)).collect();
        Some(match components.as_slice() {
            // A sign needs parentheses: `x - -1.0` must not read as `x--1.0`.
            [one] if one.starts_with('-') => format!("({one})"),
            [one] => one.clone(),
            many => format!("{}({})", num_name(scalar, cols, rows), many.join(", ")),
        })
    }

    /// The helper functions that the shader calls.
    pub(super) fn dialect_helpers(&self) -> String {
        let mut text = String::new();
        if self.apple.helpers & HALF_HELPERS != 0 {
            text.push_str(HALF);
        }
        for (i, (.., helper)) in HELPERS.iter().enumerate() {
            if self.apple.helpers & (1 << i) != 0 {
                text.push_str(helper);
            }
        }
        text
    }

    /// The body of a loop: a `continue` in it belongs to this loop.
    pub(super) fn loop_body(&mut self, body: StmtId) {
        self.apple.flags.push(None);
        self.body(body);
        self.apple.flags.pop();
    }

    /// A `continue` statement, or what stands for it in a `switch` of
    /// [`Dialect::AppleGl410`].
    pub(super) fn continue_stmt(&mut self) {
        match self.apple.flags.last().cloned().flatten() {
            Some(flag) => {
                self.line(&format!("{flag} = true;"));
                self.line("break;");
            }
            None => self.line("continue;"),
        }
    }

    /// A `switch` statement of [`Dialect::AppleGl410`] (module docs);
    /// `selector` is the text of its expression.
    pub(super) fn apple_switch(&mut self, s: StmtId, selector: &str, body: &[StmtId]) {
        let in_loop = !self.apple.flags.is_empty();
        let flag = (in_loop && self.continues(s)).then(|| {
            self.apple.flag_count += 1;
            format!("_c{}", self.apple.flag_count - 1)
        });
        if let Some(flag) = &flag {
            self.line("{");
            self.depth += 1;
            self.line(&format!("bool {flag} = false;"));
            self.apple.flags.push(Some(flag.clone()));
        }
        self.line(&format!("switch ({selector}) {{"));
        self.depth += 1;
        let mut after_label = None;
        for &x in body {
            if self.is_empty(x) {
                continue;
            }
            self.stmt(x);
            if matches!(self.tree.stmt(x).kind, StmtKind::Case(_)) {
                after_label = Some(self.out.len());
            }
        }
        if after_label == Some(self.out.len()) {
            self.line("break;");
        }
        self.depth -= 1;
        self.line("}");
        if let Some(flag) = flag {
            self.apple.flags.pop();
            self.line(&format!("if ({flag})"));
            self.line("{");
            self.depth += 1;
            self.continue_stmt();
            self.depth -= 1;
            self.line("}");
            self.depth -= 1;
            self.line("}");
        }
    }

    /// Whether the statement is an empty statement or a block with nothing
    /// but such statements and blocks.
    fn is_empty(&self, s: StmtId) -> bool {
        match &self.tree.stmt(s).kind {
            StmtKind::Expr(None::<ExprId>) => true,
            StmtKind::Block { stmts, .. } => stmts.iter().all(|&x| self.is_empty(x)),
            _ => false,
        }
    }

    /// Whether the statement holds a `continue` of a loop around it (not
    /// of a loop in it). The answer for a `switch` is kept, so that nested
    /// `switch` statements are each read once.
    pub(super) fn continues(&mut self, s: StmtId) -> bool {
        let tree = self.tree;
        match &tree.stmt(s).kind {
            StmtKind::Continue => true,
            StmtKind::Block { stmts, .. } => stmts.iter().any(|&x| self.continues(x)),
            StmtKind::If {
                then, otherwise, ..
            } => self.continues(*then) || otherwise.is_some_and(|o| self.continues(o)),
            StmtKind::Switch { body, .. } => {
                if let Some(&known) = self.apple.continues.get(&s.index()) {
                    return known;
                }
                let found = body.iter().any(|&x| self.continues(x));
                self.apple.continues.insert(s.index(), found);
                found
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Dialect;
    use crate::{Bindings, Limits, Stage, compile, link};

    const FS: &str = "#version 300 es\nprecision mediump float;\nout vec4 o;\nuniform int u;\n";

    fn limits() -> Limits {
        Limits {
            dialect: Dialect::AppleGl410,
            ..Limits::default()
        }
    }

    /// The emitted text of a fragment shader with `body` after [`FS`].
    #[track_caller]
    fn fs(body: &str) -> String {
        let shader = compile(Stage::Fragment, &format!("{FS}{body}\n"), &limits());
        assert!(shader.compiled, "{}", shader.log);
        crate::emit(&shader, &limits()).expect("emitted").text
    }

    /// The text without line breaks and indentation, for comparisons.
    fn flat(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_native_dialect_is_the_system_s() {
        let expected = if cfg!(target_os = "macos") {
            Dialect::AppleGl410
        } else {
            Dialect::Es300
        };
        assert_eq!(Dialect::native(), expected);
        assert_eq!(Limits::default().dialect, Dialect::Es300);
    }

    #[test]
    fn the_header_is_glsl_410_and_the_rest_stays() {
        let text = fs("void main() { o = vec4(float(u)); }");
        assert!(
            text.starts_with("#version 410 core\nprecision mediump float;\n"),
            "{text}"
        );
        assert_eq!(text.matches('#').count(), 1, "{text}");
        assert!(!text.contains("_m"), "{text}");
        // The same shader in GLSL ES: only the first line differs.
        let shader = compile(
            Stage::Fragment,
            &format!("{FS}void main() {{ o = vec4(float(u)); }}\n"),
            &Limits::default(),
        );
        let es = crate::emit(&shader, &Limits::default())
            .expect("emitted")
            .text;
        assert_eq!(
            text.split_once('\n').map(|(_, rest)| rest),
            es.split_once('\n').map(|(_, rest)| rest)
        );
    }

    #[test]
    fn pack_functions_that_glsl_410_lacks_are_helpers() {
        let text = fs(
            "uniform vec2 v;\nvoid main() { uint a = packSnorm2x16(v) + packHalf2x16(v) + packUnorm2x16(v); o = vec4(unpackSnorm2x16(a), unpackUnorm2x16(a)); }",
        );
        for part in [
            "uint _mPackSnorm(vec2 _mv)",
            "uint _mPackHalf(vec2 _mv)",
            "uint _mh(float _mf)",
            "vec2 _mUnpackSnorm(uint _mv)",
            "_mPackSnorm(_uv) + _mPackHalf(_uv) + packUnorm2x16(_uv)",
            "vec4(_mUnpackSnorm(",
            "unpackUnorm2x16(",
        ] {
            assert!(text.contains(part), "{part:?} is not in\n{text}");
        }
        // Only the helpers that the shader calls.
        assert!(!text.contains("_mUnpackHalf"), "{text}");
        assert!(!text.contains(" packSnorm2x16"), "{text}");
        let text = fs("uniform uint p;\nvoid main() { o = vec4(unpackHalf2x16(p), 0.0, 1.0); }");
        assert!(text.contains("float _mg(uint _mx)"), "{text}");
        assert!(text.contains("vec4(_mUnpackHalf(_up), 0.0, 1.0)"), "{text}");
        assert!(!text.contains("_mPackSnorm"), "{text}");
    }

    /// A call of a built-in function with constant arguments is written
    /// as its value: Apple's compiler takes no helper call, no `inverse`
    /// and no `determinant` as a constant expression.
    #[test]
    fn constant_calls_of_built_in_functions_are_their_values() {
        let text = flat(&fs(
            "const vec2 h = unpackHalf2x16(0x3c003c00u);\nconst uint g = packSnorm2x16(vec2(1.));\nconst float k = inverse(mat2(2.))[0][0];\nfloat a[int(determinant(mat2(2.)))];\nvoid main() { o = vec4(h, float(g), k + float(a.length())); switch (u) { case int(packHalf2x16(vec2(0))): o = vec4(1); break; default: break; } }",
        ));
        for part in [
            "= vec2(1.0, 1.0);",
            "= 2147450879u;",
            "= mat2(0.5, -0.0, -0.0, 0.5)[0][0];",
            // The checker gives the size of an array.
            "[4];",
            "case int(0u):",
        ] {
            assert!(text.contains(part), "{part:?} is not in\n{text}");
        }
        for part in ["_m", "inverse", "determinant", "pack"] {
            assert!(!text.contains(part), "{part:?} is in\n{text}");
        }
        // Signs, values that are not finite, and the other scalar kinds.
        let text = flat(&fs(
            "void main() { float f = 2.0 - sin(-0.5) - log(0.0) + sqrt(-1.0) + min(-0.0, 1.0); int i = 7 - min(-2, 1) - abs(-3); uint n = max(3u, 4u); bvec2 b = lessThan(vec2(1.0), vec2(2.0, 0.0)); bool c = any(b) && all(bvec2(true)); mat2x3 m = outerProduct(vec3(1.0, 2.0, 3.0), vec2(1.0, -1.0)); o = vec4(f, float(i), float(n), m[1][2]); }",
        ));
        for part in [
            "2.0 - (-0.47942555) - uintBitsToFloat(0xff800000u) + uintBitsToFloat(0x7fc00000u) + (-0.0);",
            "7 - 0xfffffffe - 3;",
            "= 4u;",
            "= bvec2(true, false);",
            "&& true;",
            "= mat2x3(1.0, 2.0, 3.0, -1.0, -2.0, -3.0);",
        ] {
            assert!(text.contains(part), "{part:?} is not in\n{text}");
        }
        // A call that is not constant stays, and a constructor stays.
        let text = flat(&fs(
            "void main() { o = vec4(sin(float(u)), inverse(mat2(float(u)))[0], float(int(3.5))); }",
        ));
        assert!(text.contains("sin(float(_uu))"), "{text}");
        assert!(text.contains("inverse(mat2(float(_uu)))"), "{text}");
        assert!(text.contains("float(int(3.5))"), "{text}");
        // The other dialect keeps the calls.
        let source = format!(
            "{FS}const float k = inverse(mat2(2.))[0][0];\nvoid main() {{ o = vec4(k, sin(0.5), 0, 1); }}\n"
        );
        let shader = compile(Stage::Fragment, &source, &Limits::default());
        assert!(
            shader
                .info
                .as_ref()
                .is_some_and(|i| i.folded_calls.is_empty())
        );
        let es = crate::emit(&shader, &Limits::default())
            .expect("emitted")
            .text;
        assert!(
            es.contains("inverse(mat2(2.0))") && es.contains("sin(0.5)"),
            "{es}"
        );
    }

    #[test]
    fn built_in_constants_are_their_values() {
        let source = "void main() { o = vec4(float(gl_MaxVertexOutputVectors + gl_MaxFragmentInputVectors), float(gl_MinProgramTexelOffset), float(gl_MaxProgramTexelOffset), float(gl_MaxDrawBuffers + gl_MaxCombinedTextureImageUnits)); }";
        let want = "vec4(float((32) + (32)), float((-8)), float((7)), float((6) + (64)))";
        let text = fs(source);
        assert!(text.contains(want), "{text}");
        // The GLSL ES dialect too: Mesa's compiler has its own numbers.
        let limits = Limits::default();
        let shader = compile(Stage::Fragment, &format!("{FS}{source}\n"), &limits);
        let text = crate::emit(&shader, &limits).expect("emitted").text;
        assert!(text.contains(want), "{text}");
        assert!(!text.contains("gl_Max"), "{text}");
    }

    #[test]
    fn a_fragment_input_takes_the_invariance_of_the_vertex_output() {
        let vertex = compile(
            Stage::Vertex,
            "#version 300 es\ninvariant out vec4 v;\nflat out int w;\nvoid main() { v = vec4(1.0); w = 1; gl_Position = v; }\n",
            &limits(),
        );
        let fragment = compile(
            Stage::Fragment,
            "#version 300 es\nprecision mediump float;\nin vec4 v;\nflat in int w;\nout vec4 o;\nvoid main() { o = v * float(w); }\n",
            &limits(),
        );
        let program = link(&vertex, &fragment, &Bindings::new(), &limits());
        assert!(program.linked, "{}", program.log);
        let text = program.fragment.expect("emitted").text;
        assert!(text.contains("invariant in mediump vec4 _uv;"), "{text}");
        assert!(text.contains("\nflat in mediump int _uw;"), "{text}");
        let text = program.vertex.expect("emitted").text;
        assert!(text.contains("invariant out highp vec4 _uv;"), "{text}");
        // GLSL ES has no `invariant` on inputs.
        let program = link(&vertex, &fragment, &Bindings::new(), &Limits::default());
        let text = program.fragment.expect("emitted").text;
        assert!(text.contains("\nin mediump vec4 _uv;"), "{text}");
    }

    #[test]
    fn a_switch_has_no_empty_statement_and_ends_with_a_statement() {
        let text = flat(&fs(
            "void main() { switch (u) { case 0: ; case 1: { } { ; { } } o = vec4(1.0); ; break; default: ; } }",
        ));
        assert!(
            text.contains(
                "switch (_uu) { case 0: case 1: _o0 = vec4(1.0); break; default: break; }"
            ),
            "{text}"
        );
        // Outside a `switch`, and in a block of a `switch`, nothing changes.
        let text = flat(&fs(
            "void main() { ; { } switch (u) { case 0: { o = vec4(1.0); ; { } } } }",
        ));
        assert!(
            text.contains("; { } switch (_uu) { case 0: { _o0 = vec4(1.0); ; { } } }"),
            "{text}"
        );
    }

    #[test]
    fn a_continue_in_a_switch_is_a_flag() {
        let text = flat(&fs(
            "void main() { for (int i = 0; i < 4; ++i) { switch (i) { case 1: continue; case 2: if (u == 0) { continue; } break; default: break; } o.x += 0.25; } }",
        ));
        assert!(
            text.contains(
                "{ bool _c0 = false; switch (_l2) { case 1: _c0 = true; break; case 2: if (_uu == 0) { _c0 = true; break; } break; default: break; } if (_c0) { continue; } } _o0.x += 0.25;"
            ),
            "{text}"
        );
        assert_eq!(text.matches("continue;").count(), 1, "{text}");
    }

    #[test]
    fn nested_switches_pass_the_continue_outwards() {
        let text = flat(&fs(
            "void main() { int i = 0; do { ++i; switch (i) { case 1: switch (u) { case 0: continue; } break; } } while (i < 4); }",
        ));
        assert!(
            text.contains(
                "{ bool _c0 = false; switch (_l2) { case 1: { bool _c1 = false; switch (_uu) { case 0: _c1 = true; break; } if (_c1) { _c0 = true; break; } } break; } if (_c0) { continue; } }"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_continue_of_a_loop_in_the_switch_and_a_switch_without_one_stay() {
        let text = flat(&fs(
            "void main() { for (int i = 0; i < 4; ++i) { switch (u) { case 0: for (int j = 0; j < 2; ++j) { continue; } break; } if (i == 1) { continue; } } switch (u) { case 0: break; } }",
        ));
        assert!(!text.contains("_c0"), "{text}");
        assert_eq!(text.matches("continue;").count(), 2, "{text}");
        // GLSL ES keeps every `continue` and every empty statement.
        let source = format!(
            "{FS}void main() {{ for (int i = 0; i < 4; ++i) {{ switch (i) {{ case 1: continue; default: ; }} }} }}\n"
        );
        let shader = compile(Stage::Fragment, &source, &Limits::default());
        let es = flat(
            &crate::emit(&shader, &Limits::default())
                .expect("emitted")
                .text,
        );
        assert!(
            es.contains("switch (_l2) { case 1: continue; default: ; }"),
            "{es}"
        );
    }
}
