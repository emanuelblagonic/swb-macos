//! Expressions (GLSL ES 3.00 §5, §4.3.3, §8; WebGL 2 §6.11, §6.26;
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! Each node gets its type, precision and constant value from those of its
//! operands when the parser completes it. There are no implicit
//! conversions (GLSL §4.1.10). Messages copy Chromium's where its logs
//! showed the same error (the Khronos recordings and the probe): `cannot
//! convert from '...' to '...'`, `undeclared identifier`, `l-value
//! required (...)`, `array index out of range`, the `?:` and `,` rules,
//! the texel offset rules; the others are swb's own.

use std::sync::Arc;

use super::builtins::{self, Overload};
use super::essl1::ESSL1_BITWISE;
use super::value::{self, Const, Value};
use super::{ExprInfo, Sema, Symbol, error, max_precision};
use crate::Stage;
use crate::diag::Diagnostic;
use crate::names::{NameId, Names};
use crate::tree::{
    ArraySize, AssignOp, BinaryOp, Callee, Expr, ExprId, ExprKind, Precision, Tree, TypeBase,
    TypeSpec, UnaryOp,
};
use crate::types::{BUILTIN_DEPTH_RANGE, Base, Scalar, Storage, Target, Type};

impl Sema<'_> {
    /// An expression node is complete.
    pub(crate) fn expr(
        &mut self,
        tree: &Tree,
        names: &Names,
        id: ExprId,
    ) -> Result<(), Diagnostic> {
        let e = tree.expr(id);
        let info = match &e.kind {
            ExprKind::Ident(n) => self.ident(names, e, *n, id)?,
            ExprKind::Int(v) => literal(Type::INT, Value::Int(*v)),
            ExprKind::Uint(v) => literal(Type::UINT, Value::Uint(*v)),
            ExprKind::Float(v) => literal(Type::FLOAT, Value::Float(*v)),
            ExprKind::Bool(v) => literal(Type::BOOL, Value::Bool(*v)),
            ExprKind::Unary(op, a) => self.unary(tree, names, e, *op, *a)?,
            ExprKind::PostInc(a) => self.unary(tree, names, e, UnaryOp::PreInc, *a)?,
            ExprKind::PostDec(a) => self.unary(tree, names, e, UnaryOp::PreDec, *a)?,
            ExprKind::Binary(op, l, r) => self.binary(names, e, *op, *l, *r)?,
            ExprKind::Assign(op, l, r) => self.assign(tree, names, e, *op, *l, *r)?,
            ExprKind::Ternary(c, a, b) => self.ternary(names, e, *c, *a, *b)?,
            ExprKind::Index(a, i) => self.index(tree, names, e, *a, *i)?,
            ExprKind::Field(a, f) => self.field(names, e, *a, *f)?,
            ExprKind::Call { callee, args } => match callee {
                Callee::Function(n) => self.call(tree, names, e, *n, args)?,
                Callee::Constructor(spec) => self.constructor(tree, names, e, spec, args)?,
            },
            ExprKind::Method { object, name, args } => {
                self.method(tree, names, e, *object, *name, args)?
            }
        };
        if self.exprs.len() < id.index() {
            self.exprs
                .resize(id.index(), ExprInfo::new(Type::VOID, None));
        }
        self.exprs.truncate(id.index());
        self.exprs.push(info);
        Ok(())
    }

    /// The info of a completed operand.
    pub(crate) fn info(&self, id: ExprId) -> ExprInfo {
        self.exprs
            .get(id.index())
            .cloned()
            .unwrap_or_else(|| ExprInfo::new(Type::VOID, None))
    }

    /// The constant value of a completed expression.
    pub(crate) fn value_of(&self, id: ExprId) -> Option<Const> {
        self.exprs.get(id.index()).and_then(|i| i.value.clone())
    }

    // ----- Names -----

    fn ident(
        &mut self,
        names: &Names,
        e: &Expr,
        n: NameId,
        id: ExprId,
    ) -> Result<ExprInfo, Diagnostic> {
        let text = names.text(n);
        let var = match self.lookup(n) {
            Some(Symbol::Variable(v)) => Some(v),
            Some(Symbol::Type(_)) => None,
            // Chromium's message (probe case `uniform-block-compile`).
            Some(Symbol::Block) => {
                return Err(error(e.loc, e.offset, text, "variable expected"));
            }
            Some(Symbol::Function) | None => self.builtin_variable(text),
        };
        let Some(v) = var else {
            return Err(error(e.loc, e.offset, text, "undeclared identifier"));
        };
        if self.essl1() && self.vars[v as usize].public.builtin {
            self.essl1_builtin_use(text, e.loc, e.offset)?;
        }
        self.use_variable(v, id);
        let var = &self.vars[v as usize];
        Ok(ExprInfo {
            ty: var.public.ty,
            precision: var.public.precision,
            value: var.value.clone(),
            target: Some(Target::Variable(v)),
        })
    }

    /// The built-in variable `name` of this stage, added to the variables
    /// when first used.
    pub(crate) fn builtin_variable(&mut self, name: &str) -> Option<u32> {
        if let Some(&v) = self.builtin_vars.get(name) {
            return Some(v);
        }
        let b = if self.essl1() {
            let size = self.frag_data_size();
            builtins::essl1_builtin_var(name, self.stage, self.limits, size)?
        } else {
            builtins::builtin_var(name, self.stage, self.limits)?
        };
        let v = self.add_var(super::Var {
            public: crate::types::Variable {
                name: b.name.to_owned(),
                ty: b.ty,
                precision: b.precision,
                storage: b.storage,
                global: true,
                builtin: true,
                interpolation: None,
                centroid: false,
                invariant: false,
                location: None,
                used: false,
                referenced: false,
                loc: crate::diag::Location::NOWHERE,
            },
            value: b.value.map(|x| Arc::from([Value::Int(x)])),
            referenced: false,
            offset: 0,
        });
        self.builtin_vars.insert(b.name, v);
        Some(v)
    }

    /// Records a use of a variable by the expression `e`: by the current
    /// function, for static use (outside branches that a constant
    /// condition excludes).
    fn use_variable(&mut self, v: u32, e: ExprId) {
        let Some(var) = self.vars.get_mut(v as usize) else {
            return;
        };
        var.referenced = true;
        if !var.public.global || self.dead > 0 {
            return;
        }
        if self.current.is_none() {
            // A global initializer (GLSL ES 1.00 has uniforms in them): it
            // runs with `main`.
            self.global_uses.push((v, e));
        }
        if let Some(f) = self.current
            && let Some(func) = self.fns.get_mut(f as usize)
        {
            func.uses.push((v, e));
        }
    }

    // ----- Operators -----

    fn unary(
        &mut self,
        tree: &Tree,
        names: &Names,
        e: &Expr,
        op: UnaryOp,
        a: ExprId,
    ) -> Result<ExprInfo, Diagnostic> {
        let x = self.info(a);
        let token = match (&e.kind, op) {
            (ExprKind::PostInc(_), _) | (_, UnaryOp::PreInc) => "++",
            (ExprKind::PostDec(_), _) | (_, UnaryOp::PreDec) => "--",
            (_, UnaryOp::Plus) => "+",
            (_, UnaryOp::Minus) => "-",
            (_, UnaryOp::Not) => "!",
            (_, UnaryOp::BitNot) => "~",
        };
        if self.essl1() && op == UnaryOp::BitNot {
            return Err(error(e.loc, e.offset, token, ESSL1_BITWISE));
        }
        let ok = match (op, x.ty.as_num()) {
            (
                UnaryOp::Plus | UnaryOp::Minus | UnaryOp::PreInc | UnaryOp::PreDec,
                Some((s, _, _)),
            ) => s != Scalar::Bool,
            (UnaryOp::Not, Some((Scalar::Bool, 1, 1))) => true,
            (UnaryOp::BitNot, Some((s, 1, _))) => s.is_integer(),
            _ => false,
        };
        if !ok {
            let message = format!(
                "wrong operand type - no operation '{token}' exists that takes an operand of type {} (or there is no acceptable conversion)",
                self.describe_expr(names, &x)
            );
            return Err(error(e.loc, e.offset, token, message));
        }
        if matches!(op, UnaryOp::PreInc | UnaryOp::PreDec) {
            self.check_lvalue(tree, names, a, e, token)?;
            return Ok(ExprInfo::new(x.ty, x.precision));
        }
        let mut out = ExprInfo::new(x.ty, x.precision);
        if let Some(v) = &x.value {
            self.fold_budget(v.len() as u64, e.loc, e.offset)?;
            out.value = Some(Arc::from(value::unary(op, v)));
        }
        Ok(out)
    }

    fn binary(
        &mut self,
        names: &Names,
        e: &Expr,
        op: BinaryOp,
        lhs: ExprId,
        rhs: ExprId,
    ) -> Result<ExprInfo, Diagnostic> {
        let (a, b) = (self.info(lhs), self.info(rhs));
        if self.essl1() {
            self.essl1_binary(e, op, a.ty, b.ty)?;
        }
        if matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
            let message = "Invalid operation for interface blocks";
            Self::no_blocks(&[a.ty, b.ty], e.loc, e.offset, binary_token(op), message)?;
        }
        if op == BinaryOp::Comma {
            let message = "sequence operator is not allowed for interface blocks";
            Self::no_blocks(&[a.ty, b.ty], e.loc, e.offset, ",", message)?;
            // WebGL 2 §6.26 (Chromium's message, measured: a WebGL 1
            // context does not have the rule).
            if !self.limits.webgl1
                && [a.ty, b.ty]
                    .iter()
                    .any(|t| t.is_void() || self.has_array(*t))
            {
                return Err(error(
                    e.loc,
                    e.offset,
                    ",",
                    "sequence operator is not allowed for void, arrays, or structs containing arrays",
                ));
            }
            // A sequence is no constant expression in GLSL ES 3.00
            // (§4.3.3). In GLSL ES 1.00 a sequence of constant
            // expressions is one, with the value of the last (§5.10 has
            // no rule against it; Chromium, measured: `float a[(2, 3)]`
            // has 3 elements).
            let mut out = ExprInfo::new(b.ty, b.precision);
            if self.essl1() && a.value.is_some() {
                out.value.clone_from(&b.value);
            }
            return Ok(out);
        }
        let token = binary_token(op);
        let Some(ty) = self.binary_type(op, a.ty, b.ty) else {
            let message = format!(
                "wrong operand types - no operation '{token}' exists that takes a left-hand operand of type '{}' and a right operand of type '{}' (or there is no acceptable conversion)",
                self.describe_expr(names, &a),
                self.describe_expr(names, &b)
            );
            return Err(error(e.loc, e.offset, token, message));
        };
        let precision = if ty.scalar_kind() == Some(Scalar::Bool) {
            None
        } else {
            max_precision(a.precision, b.precision)
        };
        let mut out = ExprInfo::new(ty, precision);
        if let (Some(left), Some(right)) = (&a.value, &b.value) {
            self.fold_budget((left.len() + right.len()) as u64, e.loc, e.offset)?;
            self.fold_warnings(e, op, token, (a.ty, left), (b.ty, right), ty);
            out.value = Some(Arc::from(value::binary(op, a.ty, left, b.ty, right, ty)));
        }
        Ok(out)
    }

    /// Chromium's warnings for a division by zero and a multiplication
    /// that overflows in a constant expression (probe `semantics`), one for
    /// each component.
    fn fold_warnings(
        &mut self,
        e: &Expr,
        op: BinaryOp,
        token: &'static str,
        (lt, left): (Type, &[Value]),
        (rt, right): (Type, &[Value]),
        result: Type,
    ) {
        let mut warn = |token: &'static str, message: &str| {
            self.warnings
                .push(Diagnostic::warning(e.loc, e.offset, token, message));
        };
        let int_zero = |v: &Value| matches!(v, Value::Int(0) | Value::Uint(0));
        let at = |v: &[Value], i: usize| v.get(if v.len() == 1 { 0 } else { i }).copied();
        if matches!(op, BinaryOp::Div | BinaryOp::Mod)
            && result.scalar_kind() != Some(Scalar::Float)
        {
            // Chromium names `/` for `%` too.
            for _ in right.iter().filter(|v| int_zero(v)) {
                warn("/", "Divide by zero error during constant folding");
            }
        }
        let componentwise = |t: Type| t.as_num().is_some_and(|(_, c, r)| c == 1 || r == 1);
        if result.scalar_kind() != Some(Scalar::Float) || !componentwise(lt) || !componentwise(rt) {
            return;
        }
        for i in 0..left.len().max(right.len()) {
            let (Some(Value::Float(l)), Some(Value::Float(r))) = (at(left, i), at(right, i)) else {
                continue;
            };
            if op == BinaryOp::Div && r == 0.0 {
                warn(
                    token,
                    if l == 0.0 {
                        "Zero divided by zero during constant folding generated NaN"
                    } else {
                        "Divide by zero during constant folding"
                    },
                );
            } else if op == BinaryOp::Mul && (l * r).is_infinite() && l.is_finite() && r.is_finite()
            {
                warn(
                    token,
                    "Constant folded multiplication overflowed to infinity",
                );
            }
        }
    }

    /// The result type of a binary operator (GLSL §5.7, §5.9), `None` when
    /// the operands do not fit.
    pub(crate) fn binary_type(&self, op: BinaryOp, l: Type, r: Type) -> Option<Type> {
        use BinaryOp as B;
        if matches!(op, B::Eq | B::Ne) {
            let block = matches!(l.base, Base::Block(_));
            let ok = l == r && !l.is_void() && !self.has_sampler(l) && !block;
            return ok.then_some(Type::BOOL);
        }
        let (ls, lc, lr) = l.as_num()?;
        let (rs, rc, rr) = r.as_num()?;
        let l_scalar = lc == 1 && lr == 1;
        let r_scalar = rc == 1 && rr == 1;
        // Scalar with anything, or two of the same shape (component-wise).
        let componentwise = || {
            if l_scalar {
                Some(r)
            } else if r_scalar || (lc == rc && lr == rr) {
                Some(l)
            } else {
                None
            }
        };
        match op {
            B::Add | B::Sub | B::Mul | B::Div => {
                if ls != rs || ls == Scalar::Bool {
                    return None;
                }
                if op == B::Mul && !l_scalar && !r_scalar && (lc > 1 || rc > 1) {
                    // Linear algebra: left columns = right rows (§5.9).
                    let (left_cols, left_rows) = if lc == 1 { (lr, 1) } else { (lc, lr) };
                    if left_cols != rr {
                        return None;
                    }
                    return Some(if left_rows == 1 {
                        Type::vector(Scalar::Float, rc)
                    } else {
                        Type::num(Scalar::Float, rc, left_rows)
                    });
                }
                if (lc > 1 && rc == 1 && !r_scalar) || (rc > 1 && lc == 1 && !l_scalar) {
                    return None; // vector with matrix, not `*`.
                }
                componentwise()
            }
            B::Mod | B::BitAnd | B::BitOr | B::BitXor => {
                if ls != rs || !ls.is_integer() || lc > 1 || rc > 1 {
                    return None;
                }
                componentwise()
            }
            B::Shl | B::Shr => {
                if !ls.is_integer() || !rs.is_integer() || lc > 1 || rc > 1 {
                    return None;
                }
                (r_scalar || (!l_scalar && lr == rr)).then_some(l)
            }
            B::Lt | B::Gt | B::Le | B::Ge => {
                (ls == rs && ls != Scalar::Bool && l_scalar && r_scalar).then_some(Type::BOOL)
            }
            B::And | B::Or | B::Xor => {
                (ls == Scalar::Bool && rs == Scalar::Bool && l_scalar && r_scalar)
                    .then_some(Type::BOOL)
            }
            B::Eq | B::Ne | B::Comma => None,
        }
    }

    fn assign(
        &mut self,
        tree: &Tree,
        names: &Names,
        e: &Expr,
        op: AssignOp,
        lhs: ExprId,
        rhs: ExprId,
    ) -> Result<ExprInfo, Diagnostic> {
        self.check_lvalue(tree, names, lhs, e, "assign")?;
        let (a, b) = (self.info(lhs), self.info(rhs));
        if self.essl1() {
            self.essl1_assign(e, op, a.ty, b.ty)?;
        } else if op == AssignOp::Assign && a.ty.array.is_some() != b.ty.array.is_some() {
            // Chrome 159 (measured).
            return Err(error(e.loc, e.offset, "=", "array / non-array mismatch"));
        }
        let ok = match assign_binary(op) {
            None => a.ty == b.ty,
            Some(bop) => self.binary_type(bop, a.ty, b.ty) == Some(a.ty),
        };
        if !ok {
            let message = format!(
                "cannot convert from '{}' to '{}'",
                self.describe_expr(names, &b),
                self.describe_expr(names, &a)
            );
            return Err(error(e.loc, e.offset, "assign", message));
        }
        Ok(ExprInfo::new(a.ty, a.precision))
    }

    /// The l-value rules (GLSL §5.8): walks from the assigned expression
    /// down to its variable, without recursion. `at` is the place of the
    /// message.
    pub(crate) fn check_lvalue(
        &self,
        tree: &Tree,
        names: &Names,
        target: ExprId,
        at: &Expr,
        token: &str,
    ) -> Result<(), Diagnostic> {
        let fail = |why: &str| {
            let message = if why.is_empty() {
                "l-value required".to_owned()
            } else {
                format!("l-value required ({why})")
            };
            Err(error(at.loc, at.offset, token, message))
        };
        if self.has_sampler(self.info(target).ty) && !self.essl1() {
            return fail("can't modify a sampler");
        }
        let mut id = target;
        loop {
            let Some(e) = tree.exprs.get(id.index()) else {
                return fail("");
            };
            match &e.kind {
                ExprKind::Ident(_) => {
                    let Some(Target::Variable(v)) = self.info(id).target else {
                        return fail("");
                    };
                    let var = &self.vars[v as usize];
                    let name = &var.public.name;
                    if self.essl1() {
                        if self.is_loop_index(v) {
                            let m = "Loop index cannot be statically assigned to within the body of the loop";
                            return Err(error(at.loc, at.offset, name, m));
                        }
                        if let Some(why) = self.essl1_not_lvalue(v) {
                            return fail(&why);
                        }
                    }
                    return match var.public.storage {
                        Storage::Const | Storage::Param { is_const: true, .. } => {
                            fail("can't modify a const")
                        }
                        Storage::Uniform | Storage::Block => {
                            fail(&format!("can't modify a uniform \"{name}\""))
                        }
                        Storage::In => fail(&format!("can't modify an input \"{name}\"")),
                        _ => Ok(()),
                    };
                }
                ExprKind::Index(base, _) => id = *base,
                ExprKind::Field(base, f) => {
                    if !matches!(self.info(*base).ty.base, Base::Struct(_)) {
                        let mut seen = [false; 128];
                        let repeated = names
                            .text(*f)
                            .bytes()
                            .any(|b| std::mem::replace(&mut seen[usize::from(b & 127)], true));
                        if repeated {
                            // Chromium's message, measured.
                            return Err(error(
                                at.loc,
                                at.offset,
                                token,
                                " l-value of swizzle cannot have duplicate components",
                            ));
                        }
                    }
                    id = *base;
                }
                _ => {
                    return if self.info(id).value.is_some() {
                        fail("can't modify a const")
                    } else {
                        fail("")
                    };
                }
            }
        }
    }

    fn ternary(
        &mut self,
        names: &Names,
        e: &Expr,
        cond_id: ExprId,
        then_id: ExprId,
        else_id: ExprId,
    ) -> Result<ExprInfo, Diagnostic> {
        let (cond, x, y) = (self.info(cond_id), self.info(then_id), self.info(else_id));
        if cond.ty != Type::BOOL {
            return Err(error(e.loc, e.offset, "?:", "boolean expression expected"));
        }
        let message = "ternary operator is not allowed for interface blocks";
        Self::no_blocks(&[x.ty, y.ty], e.loc, e.offset, "?:", message)?;
        // WebGL 2 §6.26 (Chromium's messages, measured).
        let rule = if (x.ty.is_void() || y.ty.is_void()) && !self.limits.webgl1 {
            Some("ternary operator is not allowed for void")
        } else if x.ty.array.is_some() || y.ty.array.is_some() {
            Some("ternary operator is not allowed for arrays in ESSL 1.0 and webgl")
        } else if matches!(x.ty.base, Base::Struct(_)) || matches!(y.ty.base, Base::Struct(_)) {
            Some("ternary operator is not allowed for structures in ESSL 1.0 and webgl")
        } else {
            None
        };
        if let Some(message) = rule {
            return Err(error(e.loc, e.offset, "?:", message));
        }
        if x.ty != y.ty || self.has_sampler(x.ty) {
            // Chrome 159 leaves one quote out (measured for GLSL ES 1.00).
            let quote = if self.essl1() { "" } else { "'" };
            let message = format!(
                "mismatching ternary operator operand types '{}{quote} and '{}'",
                self.describe_expr(names, &x),
                self.describe_expr(names, &y)
            );
            return Err(error(e.loc, e.offset, "?:", message));
        }
        let mut out = ExprInfo::new(x.ty, max_precision(x.precision, y.precision));
        if let (Some(cv), Some(xv), Some(yv)) = (&cond.value, &x.value, &y.value) {
            let pick = cv.first().is_some_and(|v| v.truth());
            out.value = Some(if pick { xv.clone() } else { yv.clone() });
        }
        Ok(out)
    }

    // ----- Postfix -----

    fn index(
        &mut self,
        tree: &Tree,
        _names: &Names,
        e: &Expr,
        a: ExprId,
        i: ExprId,
    ) -> Result<ExprInfo, Diagnostic> {
        let (base, index) = (self.info(a), self.info(i));
        if !matches!(index.ty.as_scalar(), Some(Scalar::Int | Scalar::Uint)) {
            return Err(error(e.loc, e.offset, "[]", "integer expression required"));
        }
        let (result, size, what) = match (base.ty.array, base.ty.as_num()) {
            (Some(n), _) => (base.ty.element(), n, "array"),
            (None, Some((s, 1, rows))) if rows > 1 => (Type::scalar(s), u32::from(rows), "vector"),
            (None, Some((s, cols, rows))) if cols > 1 => {
                (Type::vector(s, rows), u32::from(cols), "matrix")
            }
            _ => {
                // The words of Chrome 159 (measured in both versions of
                // the language), with their spaces.
                let token = match (&tree.expr(a).kind, base.target) {
                    (ExprKind::Ident(_), Some(Target::Variable(v))) => {
                        self.vars[v as usize].public.name.clone()
                    }
                    _ => "expression".to_owned(),
                };
                let m = " left of '[' is not of type array, matrix, or vector ";
                return Err(error(e.loc, e.offset, token, m));
            }
        };
        let constant = index.value.as_ref().and_then(|v| v.first().copied());
        // `gl_FragData` is the one fragment output of GLSL ES 1.00 that is
        // an array. A component of `gl_FragColor` takes every index that
        // a vector takes (Chrome 159, probe case `essl1-color-index`).
        let frag_data = self.essl1() && what == "array" && self.is_fragment_output(tree, a);
        if frag_data {
            self.essl1_frag_data_index(e, constant.map(Value::as_i64))?;
        }
        if self.essl1() {
            self.essl1_index(tree, e, a, i)?;
        }
        let essl1 = self.essl1();
        if what == "array"
            && matches!(result.base, Base::Sampler(_))
            && constant.is_none()
            && !essl1
        {
            // GLSL §4.1.7.1 (Chromium's message, measured).
            return Err(error(
                e.loc,
                e.offset,
                "[",
                "array index for samplers must be constant integral expressions",
            ));
        }
        if constant.is_none() && matches!(result.base, Base::Block(_)) {
            // GLSL §4.3.7 (Chromium's message, probe case
            // `uniform-block-compile`).
            return Err(error(
                e.loc,
                e.offset,
                "[",
                "array indexes for uniform block arrays must be constant integral expressions",
            ));
        }
        if constant.is_none() && !essl1 && self.is_fragment_output(tree, a) {
            return Err(error(
                e.loc,
                e.offset,
                "[",
                "array indexes for fragment outputs must be constant integral expressions",
            ));
        }
        if let Some(k) = constant {
            let k = k.as_i64();
            if k < 0 || k >= i64::from(size) {
                let message = match what {
                    _ if k < 0 => "index expression is negative",
                    "array" => "array index out of range",
                    "vector" => "vector field selection out of range",
                    _ => "matrix field selection out of range",
                };
                return Err(error(e.loc, e.offset, "[]", message));
            }
        }
        let mut out = ExprInfo::new(result, base.precision);
        if let (Some(v), Some(k)) = (&base.value, constant) {
            let n = self.components(result);
            #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
            let start = (k.as_i64() as u64).saturating_mul(n) as usize;
            self.fold_budget(n, e.loc, e.offset)?;
            let end = start.saturating_add(n as usize);
            if let Some(slice) = v.get(start..end) {
                out.value = Some(Arc::from(slice));
            }
        }
        Ok(out)
    }

    /// Whether an expression names a fragment output (GLSL ES 3.00 §4.3.6:
    /// outputs, arrays or vectors, take only constant indices; Chromium
    /// measured for both).
    fn is_fragment_output(&self, tree: &Tree, id: ExprId) -> bool {
        self.stage == Stage::Fragment
            && matches!(
                tree.exprs.get(id.index()).map(|e| &e.kind),
                Some(ExprKind::Ident(_))
            )
            && matches!(self.info(id).target, Some(Target::Variable(v))
                if self.vars.get(v as usize).is_some_and(|x| x.public.storage == Storage::Out))
    }

    fn field(
        &mut self,
        names: &Names,
        e: &Expr,
        a: ExprId,
        f: NameId,
    ) -> Result<ExprInfo, Diagnostic> {
        let base = self.info(a);
        let text = names.text(f);
        if let Base::Block(block) = base.ty.base {
            return self.block_field(e, &base, block, f, text);
        }
        if base.ty.array.is_some() {
            return Err(error(e.loc, e.offset, text, self.field_selection_message()));
        }
        match base.ty.base {
            Base::Struct(id) => self.struct_field(names, e, &base, id, f),
            Base::Num {
                scalar,
                cols: 1,
                rows,
            } if rows > 1 => {
                let Some(picks) = swizzle(text, rows) else {
                    let mixed = self.essl1() && mixed_sets(text);
                    let m = if mixed {
                        // The words of Chrome 159 (measured).
                        "illegal - vector component fields not from the same set"
                    } else {
                        "illegal vector field selection"
                    };
                    return Err(error(e.loc, e.offset, text, m));
                };
                #[allow(clippy::cast_possible_truncation)]
                let ty = Type::vector(scalar, picks.len() as u8);
                let mut out = ExprInfo::new(ty, base.precision);
                if let Some(v) = &base.value {
                    let picked: Vec<Value> =
                        picks.iter().filter_map(|&k| v.get(k).copied()).collect();
                    out.value = Some(Arc::from(picked));
                }
                Ok(out)
            }
            _ => Err(error(e.loc, e.offset, text, self.field_selection_message())),
        }
    }

    /// A member of a block instance (GLSL §4.3.7; Chromium's messages,
    /// probe case `uniform-block-compile`).
    fn block_field(
        &self,
        e: &Expr,
        base: &ExprInfo,
        block: u32,
        field: NameId,
        text: &str,
    ) -> Result<ExprInfo, Diagnostic> {
        if base.ty.array.is_some() {
            let message = "cannot apply dot operator to an array";
            return Err(error(e.loc, e.offset, ".", message));
        }
        match self.block_info(block).and_then(|b| b.member(field)) {
            Some(m) => Ok(ExprInfo::new(m.ty, m.precision)),
            None => Err(error(
                e.loc,
                e.offset,
                text,
                " no such field in interface block",
            )),
        }
    }

    fn struct_field(
        &mut self,
        names: &Names,
        e: &Expr,
        base: &ExprInfo,
        id: crate::tree::StructId,
        field: NameId,
    ) -> Result<ExprInfo, Diagnostic> {
        let text = names.text(field);
        let not_found = || error(e.loc, e.offset, text, "no such field in structure");
        if id == BUILTIN_DEPTH_RANGE {
            let k = builtins::DEPTH_RANGE_MEMBERS
                .iter()
                .position(|m| *m == text)
                .ok_or_else(not_found)?;
            let mut out = ExprInfo::new(Type::FLOAT, Some(Precision::High));
            out.value = base
                .value
                .as_ref()
                .and_then(|v| v.get(k..=k).map(Arc::from));
            return Ok(out);
        }
        let Some(s) = self.struct_info(id) else {
            return Err(not_found());
        };
        let k = *s.index.get(&field).ok_or_else(not_found)?;
        let (_, ty, precision) = s.members[k];
        let start: u64 = s.members[..k].iter().map(|m| self.components(m.1)).sum();
        let n = self.components(ty);
        let mut out = ExprInfo::new(ty, precision);
        if let Some(v) = &base.value {
            #[allow(clippy::cast_possible_truncation)]
            let range = start as usize..(start + n) as usize;
            self.fold_budget(n, e.loc, e.offset)?;
            out.value = v.get(range).map(Arc::from);
        }
        Ok(out)
    }

    fn method(
        &mut self,
        tree: &Tree,
        names: &Names,
        e: &Expr,
        object: ExprId,
        name: NameId,
        args: &[ExprId],
    ) -> Result<ExprInfo, Diagnostic> {
        let base = self.info(object);
        let text = names.text(name);
        if text != "length" {
            return Err(error(e.loc, e.offset, text, "unknown method"));
        }
        let Some(n) = base.ty.array else {
            return Err(error(
                e.loc,
                e.offset,
                text,
                "length can only be called on arrays",
            ));
        };
        if !args.is_empty() {
            return Err(error(e.loc, e.offset, text, "method takes no arguments"));
        }
        // `length()` reads no value: the variable that it names is not a
        // static use (Chromium, probe `link-rules`: `uniform-length-only`).
        let mut root = object;
        loop {
            match &tree.expr(root).kind {
                ExprKind::Field(a, _) | ExprKind::Index(a, _) => root = *a,
                ExprKind::Ident(_) => {
                    self.length_objects.insert(root);
                    break;
                }
                _ => break,
            }
        }
        // GLSL §4.1.9: a constant integral expression, whether or not the
        // array is constant.
        let mut out = ExprInfo::new(Type::INT, None);
        out.value = Some(Arc::from([Value::Int(
            i32::try_from(n).unwrap_or(i32::MAX),
        )]));
        Ok(out)
    }

    /// The message for a field selection on a value without fields; GLSL
    /// ES 1.00 has no interface blocks (the words of Chrome 159, measured).
    fn field_selection_message(&self) -> &'static str {
        if self.essl1() {
            " field selection requires structure or vector on left hand side"
        } else {
            " field selection requires structure, vector, or interface block on left hand side"
        }
    }

    // ----- Calls -----

    fn call(
        &mut self,
        tree: &Tree,
        names: &Names,
        e: &Expr,
        n: NameId,
        args: &[ExprId],
    ) -> Result<ExprInfo, Diagnostic> {
        let text = names.text(n);
        let arg_infos: Vec<ExprInfo> = args.iter().map(|&a| self.info(a)).collect();
        let types: Vec<Type> = arg_infos.iter().map(|a| a.ty).collect();
        if matches!(self.lookup(n), Some(Symbol::Variable(_))) {
            return Err(error(e.loc, e.offset, text, "function name expected"));
        }
        if self.fn_names.contains_key(&n) {
            // GLSL ES 1.00 lets a shader overload a built-in function
            // (§6.1): a call that matches no user function may match it.
            match self.fn_sigs.get(&(n, types.clone())) {
                Some(&f) => return self.user_call(tree, names, f, args),
                None if self.essl1() => {}
                None => {
                    return Err(error(
                        e.loc,
                        e.offset,
                        text,
                        "no matching overloaded function found",
                    ));
                }
            }
        }
        let Some(o) = self.builtin_overload(text, &types) else {
            return Err(error(
                e.loc,
                e.offset,
                text,
                "no matching overloaded function found",
            ));
        };
        if let Some(x) = o.extension {
            self.use_extension(x, e.loc, e.offset)?;
        }
        self.builtin_call(tree, names, e, o, args, &arg_infos)
    }

    /// The built-in function `name` that takes `types` in this version,
    /// stage and context.
    pub(super) fn builtin_overload(&self, name: &str, types: &[Type]) -> Option<&'static Overload> {
        let fragment = self.stage == Stage::Fragment;
        let overloads = if self.essl1() {
            builtins::essl1_overloads(name)
        } else {
            builtins::overloads(name)
        };
        overloads.iter().find(|o| {
            o.params == types
                && (fragment || !o.fragment_only)
                && (!fragment || !o.vertex_only)
                && o.extension.is_none_or(|x| self.extension(x).is_some())
        })
    }

    fn user_call(
        &mut self,
        tree: &Tree,
        names: &Names,
        f: u32,
        args: &[ExprId],
    ) -> Result<ExprInfo, Diagnostic> {
        let params = self.fns[f as usize].params.clone();
        for (p, &a) in params.iter().zip(args) {
            if p.output {
                // Chromium's token (measured).
                self.check_lvalue(tree, names, a, tree.expr(a), "assign")?;
            }
        }
        if let Some(caller) = self.current {
            let live = self.dead == 0;
            self.fns[caller as usize]
                .calls
                .push(super::Call { callee: f, live });
        }
        let func = &self.fns[f as usize];
        let mut out = ExprInfo::new(func.public.ret, func.ret_precision);
        out.target = Some(Target::Function(f));
        Ok(out)
    }

    fn builtin_call(
        &mut self,
        tree: &Tree,
        names: &Names,
        e: &Expr,
        o: &'static Overload,
        args: &[ExprId],
        infos: &[ExprInfo],
    ) -> Result<ExprInfo, Diagnostic> {
        for (i, &a) in args.iter().enumerate() {
            if o.out_params & (1 << i) != 0 {
                self.check_lvalue(tree, names, a, tree.expr(a), "assign")?;
            }
        }
        if let Some(k) = o.offset {
            self.check_texel_offset(e, o, infos.get(k))?;
        }
        let precision = if o.ret.scalar_kind() == Some(Scalar::Bool) {
            None
        } else if o.ret_precision.is_some() {
            o.ret_precision
        } else if o.texture {
            infos.first().and_then(|s| s.precision)
        } else {
            infos
                .iter()
                .fold(None, |p, a| max_precision(p, a.precision))
        };
        let mut out = ExprInfo::new(o.ret, precision);
        out.target = Some(Target::Builtin(o.emit));
        if infos.iter().all(|a| a.value.is_some()) {
            let work: u64 = infos
                .iter()
                .map(|a| a.value.as_ref().map_or(0, |v| v.len() as u64))
                .sum();
            self.fold_budget(work + 16, e.loc, e.offset)?;
            let vals: Vec<(Type, &[Value])> = infos
                .iter()
                .map(|a| (a.ty, a.value.as_deref().unwrap_or(&[])))
                .collect();
            out.value = builtins::fold(o, &vals).map(Arc::from);
            for _ in 0..builtins::undefined_results(o, &vals) {
                self.warnings.push(Diagnostic::warning(
                    e.loc,
                    e.offset,
                    o.name,
                    "operation result is undefined for the values passed in",
                ));
            }
        }
        Ok(out)
    }

    /// The texel offset of a texture function: a constant expression
    /// (GLSL §8.8) whose components are inside swb's limits (WebGL 2 §6.11;
    /// Chromium's messages, measured).
    fn check_texel_offset(
        &self,
        e: &Expr,
        o: &Overload,
        offset: Option<&ExprInfo>,
    ) -> Result<(), Diagnostic> {
        let Some(v) = offset.and_then(|i| i.value.clone()) else {
            return Err(error(
                e.loc,
                e.offset,
                o.name,
                "Texture offset must be a constant expression",
            ));
        };
        let (min, max) = (
            i64::from(self.limits.min_program_texel_offset),
            i64::from(self.limits.max_program_texel_offset),
        );
        if let Some(bad) = v.iter().map(|c| c.as_i64()).find(|&c| c < min || c > max) {
            return Err(error(
                e.loc,
                e.offset,
                bad.to_string(),
                "Texture offset value out of valid range",
            ));
        }
        Ok(())
    }

    fn constructor(
        &mut self,
        tree: &Tree,
        names: &Names,
        e: &Expr,
        spec: &TypeSpec,
        args: &[ExprId],
    ) -> Result<ExprInfo, Diagnostic> {
        let base = match spec.base {
            TypeBase::Basic(b) => Base::basic(b),
            TypeBase::StructDef(id) | TypeBase::StructRef(id) => Base::Struct(id),
        };
        let token = match spec.base {
            TypeBase::Basic(b) => crate::token::basic_type_name(b).to_owned(),
            TypeBase::StructDef(id) | TypeBase::StructRef(id) => self
                .struct_info(id)
                .and_then(|s| s.name)
                .map_or(String::new(), |n| names.text(n).to_owned()),
        };
        let fail = |m: &str| Err(error(e.loc, e.offset, "constructor", m));
        if args.is_empty() {
            // Chromium's message (measured).
            return fail("constructor does not have any arguments");
        }
        let infos: Vec<ExprInfo> = args.iter().map(|&a| self.info(a)).collect();
        let types: Vec<Type> = infos.iter().map(|a| a.ty).collect();
        let message = "an interface block cannot be used as a constructor argument for this type";
        Self::no_blocks(&types, e.loc, e.offset, "constructor", message)?;
        let array = match spec.array {
            None => None,
            Some(ArraySize::Unsized) => Some(u32::try_from(args.len()).unwrap_or(u32::MAX)),
            Some(ArraySize::Sized(size)) => Some(self.array_size(tree, size)?),
        };
        let ty = Type { base, array };
        if matches!(base, Base::Void | Base::Sampler(_)) {
            return Err(error(e.loc, e.offset, token, "cannot construct this type"));
        }
        let precision = infos
            .iter()
            .fold(None, |p, a| max_precision(p, a.precision));
        if let Some(n) = array {
            if args.len() != n as usize {
                return fail("array constructor needs one argument per array element");
            }
            if let Some(bad) = infos.iter().find(|a| a.ty != ty.element()) {
                let message = format!(
                    "cannot convert from '{}' to '{}'",
                    self.describe_expr(names, bad),
                    self.describe(names, "", ty.element(), None)
                );
                return Err(error(e.loc, e.offset, "constructor", message));
            }
            return self.fold_aggregate(e, ty, precision, &infos);
        }
        if let Base::Struct(id) = base {
            let members: Vec<Type> = self
                .struct_info(id)
                .map(|s| s.members.iter().map(|m| m.1).collect())
                .unwrap_or_default();
            if members.len() != args.len() {
                return fail(
                    "Number of constructor parameters does not match the number of structure fields",
                );
            }
            if members.iter().zip(&infos).any(|(m, a)| *m != a.ty) {
                return fail("Structure constructor arguments do not match structure fields");
            }
            return self.fold_aggregate(e, ty, None, &infos);
        }
        self.numeric_constructor(e, ty, precision, &infos)
    }

    /// An array or struct constructor's value: its arguments in order.
    fn fold_aggregate(
        &mut self,
        e: &Expr,
        ty: Type,
        precision: Option<Precision>,
        infos: &[ExprInfo],
    ) -> Result<ExprInfo, Diagnostic> {
        let mut out = ExprInfo::new(ty, precision);
        if infos.iter().all(|a| a.value.is_some()) {
            let parts: Vec<&[Value]> = infos.iter().filter_map(|a| a.value.as_deref()).collect();
            self.fold_budget(self.components(ty), e.loc, e.offset)?;
            out.value = Some(Arc::from(value::concat(&parts)));
        }
        Ok(out)
    }

    /// A scalar, vector or matrix constructor (GLSL §5.4.1, §5.4.2).
    fn numeric_constructor(
        &mut self,
        e: &Expr,
        ty: Type,
        precision: Option<Precision>,
        infos: &[ExprInfo],
    ) -> Result<ExprInfo, Diagnostic> {
        let fail = |m: &str| Err(error(e.loc, e.offset, "constructor", m));
        let Some((_, cols, rows)) = ty.as_num() else {
            return fail("cannot construct this type");
        };
        let size = u64::from(cols) * u64::from(rows);
        if infos.iter().any(|a| a.ty.as_num().is_none()) {
            return fail("cannot convert a void, array, structure or sampler in a constructor");
        }
        let target_matrix = cols > 1;
        if target_matrix && infos.len() > 1 && infos.iter().any(|a| a.ty.is_matrix()) {
            return fail("constructing matrix from matrix can only take one argument");
        }
        let single_scalar = infos.len() == 1 && infos[0].ty.as_scalar().is_some();
        let from_matrix = target_matrix && infos.len() == 1 && infos[0].ty.is_matrix();
        if !single_scalar && !from_matrix {
            let mut total = 0u64;
            for (i, a) in infos.iter().enumerate() {
                if total >= size {
                    let _ = i;
                    return fail("too many arguments");
                }
                total += self.components(a.ty);
            }
            if total < size {
                return fail("not enough data provided for construction");
            }
        }
        let mut out = ExprInfo::new(ty, precision);
        if infos.iter().all(|a| a.value.is_some()) {
            let args: Vec<(Type, &[Value])> = infos
                .iter()
                .map(|a| (a.ty, a.value.as_deref().unwrap_or(&[])))
                .collect();
            self.fold_budget(size + args.len() as u64, e.loc, e.offset)?;
            out.value = Some(Arc::from(value::construct_num(ty, &args)));
        }
        Ok(out)
    }

    /// The size of an array from its size expression (GLSL §4.1.9): a
    /// constant integral expression greater than zero, at most the limit of
    /// ADR 0061 section 2. Chromium's messages where measured.
    pub(crate) fn array_size(&self, tree: &Tree, size: ExprId) -> Result<u32, Diagnostic> {
        let info = self.info(size);
        let (loc, offset) = tree
            .exprs
            .get(size.index())
            .map_or((crate::diag::Location::NOWHERE, 0), |e| (e.loc, e.offset));
        let fail = |m: &str| Err(error(loc, offset, "", m));
        let Some(v) = info.value.as_ref().and_then(|v| v.first().copied()) else {
            return fail("constant expression required");
        };
        if !matches!(info.ty.as_scalar(), Some(Scalar::Int | Scalar::Uint)) {
            return fail("array size must be a constant integer expression");
        }
        let n = v.as_i64();
        if n < 0 && self.essl1() {
            // The words of Chrome 159 (measured).
            return fail("array size must be non-negative");
        }
        if n <= 0 {
            return fail("array size must be greater than zero");
        }
        if n > i64::from(self.limits.array_size) {
            return Err(error(
                loc,
                offset,
                "",
                format!(
                    "array size exceeds the limit of {} elements",
                    self.limits.array_size
                ),
            ));
        }
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }
}

/// A literal constant: no precision (GLSL §4.5.3).
fn literal(ty: Type, v: Value) -> ExprInfo {
    ExprInfo {
        ty,
        precision: None,
        value: Some(Arc::from([v])),
        target: None,
    }
}

/// The components that a swizzle picks (GLSL §5.5): one set of names, at
/// most 4, inside the vector's size.
fn swizzle(text: &str, size: u8) -> Option<Vec<usize>> {
    const SETS: [&str; 3] = ["xyzw", "rgba", "stpq"];
    if text.is_empty() || text.len() > 4 {
        return None;
    }
    let first = text.chars().next()?;
    let set = SETS.iter().find(|s| s.contains(first))?;
    text.chars()
        .map(|c| set.find(c).filter(|&k| k < usize::from(size)))
        .collect()
}

/// Whether a field selection of a vector takes letters of more than one
/// of the sets `xyzw`, `rgba` and `stpq`.
fn mixed_sets(text: &str) -> bool {
    let set = |c: char| ["xyzw", "rgba", "stpq"].iter().position(|s| s.contains(c));
    let mut sets = text.chars().map(set);
    let first = sets.next().flatten();
    first.is_some() && sets.all(|s| s.is_some()) && text.chars().map(set).any(|s| s != first)
}

/// The token of a binary operator in messages.
pub(super) fn binary_token(op: BinaryOp) -> &'static str {
    use BinaryOp as B;
    match op {
        B::Mul => "*",
        B::Div => "/",
        B::Mod => "%",
        B::Add => "+",
        B::Sub => "-",
        B::Shl => "<<",
        B::Shr => ">>",
        B::Lt => "<",
        B::Gt => ">",
        B::Le => "<=",
        B::Ge => ">=",
        B::Eq => "==",
        B::Ne => "!=",
        B::BitAnd => "&",
        B::BitXor => "^",
        B::BitOr => "|",
        B::And => "&&",
        B::Xor => "^^",
        B::Or => "||",
        B::Comma => ",",
    }
}

/// The binary operator of a compound assignment.
fn assign_binary(op: AssignOp) -> Option<BinaryOp> {
    use AssignOp as A;
    use BinaryOp as B;
    Some(match op {
        A::Assign => return None,
        A::Mul => B::Mul,
        A::Div => B::Div,
        A::Mod => B::Mod,
        A::Add => B::Add,
        A::Sub => B::Sub,
        A::Shl => B::Shl,
        A::Shr => B::Shr,
        A::BitAnd => B::BitAnd,
        A::BitXor => B::BitXor,
        A::BitOr => B::BitOr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swizzles() {
        assert_eq!(swizzle("xy", 2), Some(vec![0, 1]));
        assert_eq!(swizzle("wzyx", 4), Some(vec![3, 2, 1, 0]));
        assert_eq!(swizzle("rgb", 3), Some(vec![0, 1, 2]));
        assert_eq!(swizzle("z", 2), None);
        assert_eq!(swizzle("xg", 4), None);
        assert_eq!(swizzle("xyzwx", 4), None);
        assert_eq!(swizzle("stpq", 4), Some(vec![0, 1, 2, 3]));
    }
}
