//! The rules that GLSL ES 1.00 has and GLSL ES 3.00 has not (ADR 0180
//! section 5): the loops and index expressions of Appendix A as WebGL 1
//! §4.3 requires them, the storage qualifiers `attribute` and `varying`,
//! the fragment outputs `gl_FragColor` and `gl_FragData`, and the
//! extensions that `#extension` enables.
//!
//! The parser calls the hooks in source order, so that these errors come
//! between the others where Chromium has them (measured: probe cases
//! `essl1-compile-*` of `tools/probes/webgl-shaders.json`). The messages
//! are Chromium's.
//!
//! <https://registry.khronos.org/OpenGL/specs/es/2.0/GLSL_ES_Specification_1.00.pdf>,
//! <https://registry.khronos.org/webgl/specs/latest/1.0/#4.3>

use super::decl::DeclType;
use super::{Sema, error};
use crate::Stage;
use crate::diag::{Diagnostic, Location};
use crate::names::Names;
use crate::pp::{Behavior, Extension};
use crate::tree::{
    AssignOp, BinaryOp, Callee, Condition, DeclKind, Expr, ExprId, ExprKind, FullType, StmtId,
    StmtKind, Tree, UnaryOp,
};
use crate::types::{Base, Scalar, Storage, Target, Type};

/// The state of the rules of GLSL ES 1.00.
#[derive(Default)]
pub(super) struct State {
    /// The index variables of the `for` loops that are open.
    loop_indices: Vec<u32>,
    /// `gl_FragColor` is named somewhere.
    pub(super) frag_color: bool,
    /// `gl_FragData` is named somewhere.
    pub(super) frag_data: bool,
}

/// A place in the source.
#[derive(Clone, Copy, Debug)]
pub(crate) struct At {
    pub(crate) loc: Location,
    pub(crate) offset: usize,
}

impl Sema<'_> {
    // ----- Extensions -----

    /// The state of an extension that the context has; `None` when the
    /// context does not have it (its names do not exist then).
    pub(super) fn extension(&self, e: Extension) -> Option<Behavior> {
        let k = Extension::ALL.into_iter().position(|x| x == e)?;
        (self.essl1() && self.limits.webgl1 && e.available(self.limits)).then(|| self.behaviors[k])
    }

    /// A use of a name of an extension that the context has (GLSL ES 1.00
    /// §3.4): an error while the extension is disabled, a warning after
    /// `warn`.
    pub(super) fn use_extension(
        &mut self,
        e: Extension,
        loc: Location,
        offset: usize,
    ) -> Result<(), Diagnostic> {
        match self.extension(e) {
            Some(Behavior::Enabled) => Ok(()),
            Some(Behavior::Warn) => {
                let w = Diagnostic::warning(loc, offset, e.name(), "extension is being used");
                self.warnings.push(w);
                Ok(())
            }
            Some(Behavior::Disabled) | None => {
                Err(error(loc, offset, e.name(), "extension is disabled"))
            }
        }
    }

    /// The size of `gl_FragData`: `gl_MaxDrawBuffers` elements when the
    /// context has the draw buffers extension, else one (measured).
    pub(super) fn frag_data_size(&self) -> u32 {
        if self.limits.webgl1 && self.limits.extensions.draw_buffers {
            self.limits.max_draw_buffers.max(1)
        } else {
            1
        }
    }

    /// Whether the shader may write the elements of `gl_FragData` after the
    /// first.
    fn draw_buffers_enabled(&self) -> bool {
        matches!(
            self.extension(Extension::DrawBuffers),
            Some(Behavior::Enabled | Behavior::Warn)
        )
    }

    /// A built-in variable of GLSL ES 1.00 is named: the uses that need an
    /// extension, and the two fragment color outputs.
    pub(super) fn essl1_builtin_use(
        &mut self,
        name: &str,
        loc: Location,
        offset: usize,
    ) -> Result<(), Diagnostic> {
        match name {
            "gl_FragColor" => self.essl1.frag_color = true,
            "gl_FragData" => self.essl1.frag_data = true,
            "gl_FragDepthEXT" => self.use_extension(Extension::FragDepth, loc, offset)?,
            _ => {}
        }
        Ok(())
    }

    /// The end of the shader: one fragment color output only (GLSL ES 1.00
    /// §7.2; Chromium's message has no place).
    pub(super) fn essl1_finish(&self) -> Result<(), Diagnostic> {
        if self.essl1.frag_color && self.essl1.frag_data {
            return Err(Diagnostic::unplaced(
                "cannot use both gl_FragData and gl_FragColor",
            ));
        }
        Ok(())
    }

    /// Whether `gl_FragColor`, or the one element that the shader may write
    /// of `gl_FragData`, goes to every draw buffer (the draw buffers
    /// extension: a shader that enables it and writes `gl_FragColor`
    /// writes all of them; Chromium, measured: probe case
    /// `essl1-frag-outputs`, also for `gl_FragData[0]` of a shader that
    /// does not enable it).
    pub(super) fn essl1_broadcast(&self) -> bool {
        if self.frag_data_size() == 1 {
            return false;
        }
        if self.essl1.frag_color {
            self.draw_buffers_enabled()
        } else {
            self.essl1.frag_data && !self.draw_buffers_enabled()
        }
    }

    // ----- Declarations -----

    /// The qualifiers of a variable declaration of GLSL ES 1.00 (§4.3,
    /// §4.6.1): the storage, and the errors that come before the type.
    pub(super) fn essl1_storage(
        &self,
        full: &FullType,
        loc: Location,
        offset: usize,
    ) -> Result<(Storage, &'static str), Diagnostic> {
        use crate::tree::Storage as S;
        let q = &full.qualifiers;
        let qloc = q.loc.unwrap_or(loc);
        let fail = |token: &str, message: &str| Err(error(qloc, offset, token, message));
        let vertex = self.stage == Stage::Vertex;
        let (storage, word) = match q.storage {
            None => (Storage::Temporary, ""),
            Some(S::Const) => (Storage::Const, "const"),
            Some(S::Uniform) => (Storage::Uniform, "uniform"),
            Some(S::Attribute) => (Storage::In, "attribute"),
            Some(S::Varying) if vertex => (Storage::Out, "varying"),
            Some(S::Varying) => (Storage::In, "varying"),
            // The grammar of GLSL ES 1.00 does not make these.
            Some(S::In | S::CentroidIn) => (Storage::In, "in"),
            Some(S::Out | S::CentroidOut) => (Storage::Out, "out"),
        };
        if q.storage == Some(S::Attribute) && !vertex {
            return fail(word, " supported in vertex shaders only");
        }
        if !self.global() && matches!(storage, Storage::In | Storage::Out | Storage::Uniform) {
            return fail(word, "only allowed at global scope");
        }
        if q.invariant && q.storage != Some(S::Varying) {
            return fail("invariant", "Cannot be qualified as invariant.");
        }
        Ok((storage, word))
    }

    /// The types that `attribute` and `varying` allow (GLSL ES 1.00 §4.3.3,
    /// §4.3.5), and arrays of `const` (§4.3.2: nothing can initialize
    /// them).
    pub(super) fn essl1_interface_type(
        ty: Type,
        dt: &DeclType,
        loc: Location,
        offset: usize,
    ) -> Result<(), Diagnostic> {
        let word = dt.word;
        let fail = |m: &str| Err(error(loc, offset, word, m));
        let is_struct = matches!(ty.base, Base::Struct(_));
        match word {
            "const" if ty.array.is_some() => fail("cannot declare arrays of this qualifier"),
            "attribute" | "varying" => {
                if is_struct {
                    return fail("cannot be used with a structure");
                }
                if matches!(
                    ty.scalar_kind(),
                    Some(Scalar::Bool | Scalar::Int | Scalar::Uint)
                ) {
                    return fail("cannot be bool or int");
                }
                if word == "attribute" && ty.array.is_some() {
                    return fail("cannot declare arrays of this qualifier");
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// A global initializer that is not a constant expression (GLSL ES
    /// 1.00 §4.3; Chromium, measured): uniforms, other globals and
    /// built-in functions may be in it, with a warning. An attribute, a
    /// varying, a built-in variable, a write to a variable, a call of a
    /// user function, of a texture function or of a derivative may not.
    pub(super) fn essl1_global_initializer(
        &mut self,
        tree: &Tree,
        init: ExprId,
        loc: Location,
        offset: usize,
    ) -> Result<(), Diagnostic> {
        let mut stack = vec![init];
        let mut allowed = true;
        while let Some(id) = stack.pop() {
            let Some(e) = tree.exprs.get(id.index()) else {
                continue;
            };
            match &e.kind {
                ExprKind::Ident(_) => {
                    if let Some(Target::Variable(v)) = self.info(id).target {
                        let v = &self.vars[v as usize].public;
                        allowed &= !matches!(v.storage, Storage::In | Storage::Out);
                        allowed &= !v.builtin || v.storage == Storage::Const;
                    }
                }
                ExprKind::Call { callee, args } => {
                    allowed &= match self.info(id).target {
                        Some(Target::Function(_)) => false,
                        Some(Target::Builtin(name)) => {
                            !name.starts_with("texture")
                                && !matches!(name, "dFdx" | "dFdy" | "fwidth")
                        }
                        _ => true,
                    };
                    let _ = callee;
                    stack.extend(args.iter().copied());
                }
                ExprKind::Assign(..)
                | ExprKind::PostInc(_)
                | ExprKind::PostDec(_)
                | ExprKind::Unary(UnaryOp::PreInc | UnaryOp::PreDec, _) => allowed = false,
                _ => children(&e.kind, &mut stack),
            }
        }
        if !allowed {
            let m = "global variable initializers must be constant expressions";
            return Err(error(loc, offset, "=", m));
        }
        self.warnings.push(Diagnostic::warning(
            loc,
            offset,
            "=",
            "global variable initializers should be constant expressions (uniforms and globals are allowed in global initializers for legacy compatibility)",
        ));
        Ok(())
    }

    // ----- Operators -----

    /// The operators that GLSL ES 1.00 reserves (§5.1) and the operations
    /// that it does not have for arrays and for structs that hold arrays
    /// (§5.7, §5.8).
    pub(super) fn essl1_binary(
        &self,
        e: &Expr,
        op: BinaryOp,
        a: Type,
        b: Type,
    ) -> Result<(), Diagnostic> {
        let token = super::expr::binary_token(op);
        let fail = |m: &str| Err(error(e.loc, e.offset, token, m));
        match op {
            BinaryOp::Mod => fail(MODULUS),
            BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::BitAnd
            | BinaryOp::BitXor
            | BinaryOp::BitOr => fail(BITWISE),
            BinaryOp::Eq | BinaryOp::Ne => {
                if self.has_sampler(a) || self.has_sampler(b) {
                    return fail("Invalid operation for variables with an opaque type");
                }
                self.essl1_whole_value(e, token, a, b)
            }
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
                if a == b && a.array.is_none() && a.as_num().is_some_and(|n| n.2 > 1) =>
            {
                fail("comparison operator only defined for scalars")
            }
            _ => Ok(()),
        }
    }

    /// Assignment operators: as [`Sema::essl1_binary`].
    pub(super) fn essl1_assign(
        &self,
        e: &Expr,
        op: AssignOp,
        a: Type,
        b: Type,
    ) -> Result<(), Diagnostic> {
        let token = assign_text(op);
        let fail = |m: &str| Err(error(e.loc, e.offset, token, m));
        match op {
            AssignOp::Mod => fail(MODULUS),
            AssignOp::Shl
            | AssignOp::Shr
            | AssignOp::BitAnd
            | AssignOp::BitXor
            | AssignOp::BitOr => fail(BITWISE),
            AssignOp::Assign => self.essl1_whole_value(e, token, a, b),
            _ => Ok(()),
        }
    }

    /// `=`, `==` and `!=` on arrays and on structs that hold arrays
    /// (Chromium's messages, measured).
    pub(super) fn essl1_whole_value(
        &self,
        e: &Expr,
        token: &str,
        a: Type,
        b: Type,
    ) -> Result<(), Diagnostic> {
        if a.array.is_some() && b.array.is_some() {
            return Err(error(
                e.loc,
                e.offset,
                token,
                "Invalid operation for arrays",
            ));
        }
        if a.array.is_some() != b.array.is_some() {
            return Err(error(e.loc, e.offset, token, "array / non-array mismatch"));
        }
        if a == b && matches!(a.base, Base::Struct(_)) && self.has_array(a) {
            let m = "undefined operation for structs containing arrays";
            return Err(error(e.loc, e.offset, token, m));
        }
        Ok(())
    }

    /// Why a variable of GLSL ES 1.00 is no l-value, in Chromium's words
    /// (measured); `None` for the variables that GLSL ES 3.00 says the
    /// same of.
    pub(super) fn essl1_not_lvalue(&self, v: u32) -> Option<String> {
        let var = &self.vars[v as usize].public;
        let name = &var.name;
        match var.storage {
            Storage::In if var.builtin => Some(format!("can't modify {name} \"{name}\"")),
            Storage::In if self.stage == Stage::Vertex => {
                Some(format!("can't modify an attribute \"{name}\""))
            }
            Storage::In => Some(format!("can't modify a varying \"{name}\"")),
            Storage::Param { is_const: true, .. } => {
                Some(format!("can't modify a const \"{name}\""))
            }
            _ => None,
        }
    }

    // ----- Loops (Appendix A §4) -----

    /// `while` and `do`: WebGL has only the `for` loops of Appendix A.
    pub(crate) fn essl1_loop_not_allowed(
        &self,
        word: &str,
        loc: Location,
        offset: usize,
    ) -> Result<(), Diagnostic> {
        if self.essl1() {
            return Err(error(loc, offset, word, "This type of loop is not allowed"));
        }
        Ok(())
    }

    /// The init statement of a `for` loop: `T i = constant`. Gives the
    /// index. Each part of the header `for (T i = constant; i OP constant;
    /// i++ | i-- | i += constant | i -= constant)` is checked when it is
    /// complete (Chromium, measured).
    pub(crate) fn essl1_for_init(
        &mut self,
        tree: &Tree,
        names: &Names,
        init: StmtId,
    ) -> Result<Option<u32>, Diagnostic> {
        if !self.essl1() {
            return Ok(None);
        }
        self.for_init(tree, names, init).map(Some)
    }

    /// The condition of a `for` loop, when it is complete: `index
    /// relational_operator constant_expression`. `at` is its first token.
    pub(crate) fn essl1_for_condition(
        &mut self,
        tree: &Tree,
        cond: Option<Condition>,
        at: At,
        index: Option<u32>,
    ) -> Result<(), Diagnostic> {
        match index {
            Some(index) => self.for_condition(tree, cond, at, index),
            None => Ok(()),
        }
    }

    /// The step of a `for` loop, when it is complete: `index++`,
    /// `index--`, `++index`, `--index`, `index += constant_expression` or
    /// `index -= constant_expression`. `at` is its first token, `missing`
    /// the place for a step that is not there. The index is a loop index
    /// from here until [`Sema::essl1_leave_for`].
    pub(crate) fn essl1_for_step(
        &mut self,
        tree: &Tree,
        step: Option<ExprId>,
        at: At,
        missing: At,
        index: Option<u32>,
    ) -> Result<(), Diagnostic> {
        let Some(index) = index else {
            return Ok(());
        };
        self.for_step(tree, step, at, missing, index)?;
        self.essl1.loop_indices.push(index);
        Ok(())
    }

    /// The body of a `for` loop is complete.
    pub(crate) fn essl1_leave_for(&mut self) {
        if self.essl1() {
            self.essl1.loop_indices.pop();
        }
    }

    /// The init statement: one variable of type `int` or `float` with a
    /// constant initializer and without a qualifier. Gives the variable.
    fn for_init(&self, tree: &Tree, names: &Names, init: StmtId) -> Result<u32, Diagnostic> {
        let stmt = tree.stmt(init);
        let fail = |token: &str, m: &str| Err(error(stmt.loc, stmt.offset, token, m));
        let invalid = || fail("for", "Invalid init declaration");
        let StmtKind::Decl(d) = stmt.kind else {
            return invalid();
        };
        let DeclKind::Variables { ty, vars } = &tree.decl(d).kind else {
            return invalid();
        };
        let [var] = vars.as_slice() else {
            return invalid();
        };
        let Some(init) = var.init else {
            return invalid();
        };
        if ty.qualifiers.storage.is_some() || var.array.is_some() {
            return invalid();
        }
        let declared = self.vars[var.var as usize].public.ty;
        if !matches!(declared.as_scalar(), Some(Scalar::Int | Scalar::Float)) {
            let token = match declared.base {
                Base::Num { scalar, .. } => scalar.name(),
                _ => "structure",
            };
            return fail(token, "Invalid type for loop index");
        }
        if self.info(init).value.is_none() {
            let m = "Loop index cannot be initialized with non-constant expression";
            return fail(names.text(var.name), m);
        }
        Ok(var.var)
    }

    /// The variable that an expression names directly.
    fn named_variable(&self, tree: &Tree, id: ExprId) -> Option<u32> {
        match (
            tree.exprs.get(id.index()).map(|e| &e.kind),
            self.info(id).target,
        ) {
            (Some(ExprKind::Ident(_)), Some(Target::Variable(v))) => Some(v),
            _ => None,
        }
    }

    /// The error for an operand that must be the loop index: `Ok` for the
    /// index, `Err(None)` for an expression that is no variable.
    fn expect_index(
        &self,
        tree: &Tree,
        id: ExprId,
        index: u32,
        at: At,
    ) -> Result<(), Option<Diagnostic>> {
        match self.named_variable(tree, id) {
            Some(v) if v == index => Ok(()),
            Some(v) => {
                let name = &self.vars[v as usize].public.name;
                Err(Some(error(at.loc, at.offset, name, "Expected loop index")))
            }
            None => Err(None),
        }
    }

    fn for_condition(
        &self,
        tree: &Tree,
        cond: Option<Condition>,
        at: At,
        index: u32,
    ) -> Result<(), Diagnostic> {
        let fail = |token: &str, m: &str| Err(error(at.loc, at.offset, token, m));
        let Some(cond) = cond else {
            return fail("for", "Missing condition");
        };
        let Condition::Expr(cond) = cond else {
            return fail("for", "Invalid condition");
        };
        let kind = tree.exprs.get(cond.index()).map(|e| &e.kind);
        let Some(&ExprKind::Binary(op, l, r)) = kind else {
            return fail("for", "Invalid condition");
        };
        let relational = matches!(
            op,
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge | BinaryOp::Eq | BinaryOp::Ne
        );
        if !relational {
            return fail("for", "Invalid condition");
        }
        match self.expect_index(tree, l, index, at) {
            Ok(()) => {}
            Err(Some(e)) => return Err(e),
            Err(None) => return fail("for", "Invalid condition"),
        }
        if self.info(r).value.is_none() {
            let name = &self.vars[index as usize].public.name;
            let m = "Loop index cannot be compared with non-constant expression";
            return fail(name, m);
        }
        Ok(())
    }

    fn for_step(
        &self,
        tree: &Tree,
        step: Option<ExprId>,
        at: At,
        missing: At,
        index: u32,
    ) -> Result<(), Diagnostic> {
        let Some(step) = step else {
            let at = missing;
            return Err(error(at.loc, at.offset, "for", "Missing expression"));
        };
        let fail = |token: &str, m: &str| Err(error(at.loc, at.offset, token, m));
        let invalid = || fail("for", "Invalid expression");
        let (operand, amount) = match tree.exprs.get(step.index()).map(|e| &e.kind) {
            Some(
                &(ExprKind::PostInc(x)
                | ExprKind::PostDec(x)
                | ExprKind::Unary(UnaryOp::PreInc | UnaryOp::PreDec, x)),
            ) => (x, None),
            Some(&ExprKind::Assign(op, l, r)) => {
                if !matches!(op, AssignOp::Add | AssignOp::Sub) {
                    return fail(assign_text(op), "Invalid operator");
                }
                (l, Some(r))
            }
            _ => return invalid(),
        };
        match self.expect_index(tree, operand, index, at) {
            Ok(()) => {}
            Err(Some(e)) => return Err(e),
            Err(None) => return invalid(),
        }
        if amount.is_some_and(|r| self.info(r).value.is_none()) {
            let name = &self.vars[index as usize].public.name;
            return fail(
                name,
                "Loop index cannot be modified by non-constant expression",
            );
        }
        Ok(())
    }

    /// Whether a variable is the index of an open `for` loop: its body may
    /// not assign to it.
    pub(super) fn is_loop_index(&self, v: u32) -> bool {
        self.essl1.loop_indices.contains(&v)
    }

    // ----- Index expressions (Appendix A §5) -----

    /// The index of `array[index]`: a constant expression, or an
    /// expression of constants and loop indices without a call of a user
    /// function. A vertex shader may index a uniform with any expression.
    ///
    /// The uniform is a name: an array, a vector or a matrix that is a
    /// uniform itself (`u[i]`, also in parentheses). What an expression
    /// takes out of a uniform is not: a member of a struct (`u.v[i]`), an
    /// element of an array or a column of a matrix (`m[i][j]`: the first
    /// index is free, the second is not), a swizzle. Chrome 159 refuses
    /// those in a vertex shader with the sentence for other variables
    /// (probe case `essl1-uniform-index`, 71 shaders in both stages, the
    /// same in WebGL 1 and WebGL 2; `tests/essl1.rs` has the answers), and
    /// so does swb.
    pub(super) fn essl1_index(
        &self,
        tree: &Tree,
        e: &Expr,
        array: ExprId,
        index: ExprId,
    ) -> Result<(), Diagnostic> {
        if self.info(index).value.is_some() {
            return Ok(());
        }
        let uniform = self.named_variable(tree, array).is_some_and(|v| {
            matches!(
                self.vars[v as usize].public.storage,
                Storage::Uniform | Storage::Block
            )
        });
        if uniform && self.stage == Stage::Vertex {
            return Ok(());
        }
        // The expression in source order; Chromium names the last symbol
        // that is not allowed (measured).
        let mut stack = vec![index];
        let mut order = Vec::new();
        while let Some(id) = stack.pop() {
            let Some(node) = tree.exprs.get(id.index()) else {
                continue;
            };
            order.push(id);
            let before = stack.len();
            children(&node.kind, &mut stack);
            stack[before..].reverse();
        }
        let mut bad = None;
        for id in order {
            let Some(node) = tree.exprs.get(id.index()) else {
                continue;
            };
            match (&node.kind, self.info(id).target) {
                (ExprKind::Call { .. }, Some(Target::Function(_))) => {
                    let m = "Index expression cannot contain function calls";
                    return Err(error(e.loc, e.offset, "[]", m));
                }
                (ExprKind::Ident(_), Some(Target::Variable(v))) => {
                    let constant = self.info(id).value.is_some();
                    if !constant && !self.is_loop_index(v) {
                        bad = Some(v);
                    }
                }
                _ => {}
            }
        }
        if let Some(v) = bad {
            let name = &self.vars[v as usize].public.name;
            let m = "Index expression can only contain const or loop symbols";
            return Err(error(e.loc, e.offset, name, m));
        }
        Ok(())
    }

    /// An index of `gl_FragData` (Chromium's messages, measured): only
    /// element zero without the draw buffers extension in the shader, and
    /// a WebGL 2 context wants a constant.
    pub(super) fn essl1_frag_data_index(
        &self,
        e: &Expr,
        constant: Option<i64>,
    ) -> Result<(), Diagnostic> {
        if !self.limits.webgl1 && constant.is_none() {
            let m = "array index for gl_FragData must be constant zero";
            return Err(error(e.loc, e.offset, "[", m));
        }
        if constant.is_some_and(|k| k > 0) && !self.draw_buffers_enabled() {
            let m = "array index for gl_FragData must be zero when GL_EXT_draw_buffers is disabled";
            return Err(error(e.loc, e.offset, "[]", m));
        }
        Ok(())
    }
}

const BITWISE: &str = "bit-wise operator supported in GLSL ES 3.00 and above only";
const MODULUS: &str = "integer modulus operator supported in GLSL ES 3.00 and above only";

/// The message for `~` (the other operators are checked here).
pub(super) const ESSL1_BITWISE: &str = BITWISE;

/// The spelling of an assignment operator.
fn assign_text(op: AssignOp) -> &'static str {
    match op {
        AssignOp::Assign => "=",
        AssignOp::Add => "+=",
        AssignOp::Sub => "-=",
        AssignOp::Mul => "*=",
        AssignOp::Div => "/=",
        AssignOp::Mod => "%=",
        AssignOp::Shl => "<<=",
        AssignOp::Shr => ">>=",
        AssignOp::BitAnd => "&=",
        AssignOp::BitXor => "^=",
        AssignOp::BitOr => "|=",
    }
}

/// Pushes the operands of an expression, in source order.
fn children(kind: &ExprKind, out: &mut Vec<ExprId>) {
    match kind {
        ExprKind::Ident(_)
        | ExprKind::Int(_)
        | ExprKind::Uint(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_) => {}
        ExprKind::Unary(_, a)
        | ExprKind::PostInc(a)
        | ExprKind::PostDec(a)
        | ExprKind::Field(a, _) => out.push(*a),
        ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) | ExprKind::Index(a, b) => {
            out.extend([*a, *b]);
        }
        ExprKind::Ternary(a, b, c) => out.extend([*a, *b, *c]),
        ExprKind::Call { callee, args } => {
            let _: &Callee = callee;
            out.extend(args.iter().copied());
        }
        ExprKind::Method { object, args, .. } => {
            out.push(*object);
            out.extend(args.iter().copied());
        }
    }
}
