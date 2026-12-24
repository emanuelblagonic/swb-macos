//! Expressions of the emitted shader, written with an explicit stack: a
//! chain of operators of any length needs no recursion (ADR 0061 section
//! 2, "Limits").
//!
//! The tree has no parentheses; they are written by precedence (GLSL ES
//! 3.00 §5.1): an operand gets parentheses when its operator binds less
//! tightly than its place needs. Dynamic indices are clamped here (ADR
//! 0061 section 5).

use std::fmt::Write as _;

use super::{Emitter, interface_name};
use crate::tree::{AssignOp, BinaryOp, Callee, ExprId, ExprKind, TypeBase, UnaryOp};
use crate::types::{BUILTIN_DEPTH_RANGE, Base, Scalar, Target, Type};

/// The precedence levels, from the loosest.
pub(super) const COMMA: u8 = 1;
pub(super) const ASSIGN: u8 = 2;
const TERNARY: u8 = 3;
const PREFIX: u8 = 15;
pub(super) const POSTFIX: u8 = 16;
const PRIMARY: u8 = 17;

/// A piece of work: an expression to write where at least `min` binds, or
/// text.
pub(super) enum Task {
    Expr(ExprId, u8),
    Text(&'static str),
    Owned(String),
}

/// How the index of `a[i]` is written (ADR 0061 section 5).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Bound {
    /// A bare integer literal: the checker has range-checked it.
    Literal,
    /// `clamp(i, 0, N)`, with the largest index.
    Clamp(u32),
    /// `min(i, Nu)` for an index of type `uint`, with the largest index.
    Min(u32),
    /// Neither a size nor a type is known: `0`, and the emission fails.
    Unknown,
}

impl Bound {
    /// The text before and after the index expression.
    pub(super) fn wrap(self) -> (&'static str, String) {
        match self {
            Self::Clamp(n) => ("clamp(", format!(", 0, {n})")),
            Self::Min(n) => ("min(", format!(", {n}u)")),
            Self::Literal | Self::Unknown => ("", String::new()),
        }
    }
}

fn binary(op: BinaryOp) -> (u8, &'static str) {
    use BinaryOp as B;
    match op {
        B::Mul => (14, " * "),
        B::Div => (14, " / "),
        B::Mod => (14, " % "),
        B::Add => (13, " + "),
        B::Sub => (13, " - "),
        B::Shl => (12, " << "),
        B::Shr => (12, " >> "),
        B::Lt => (11, " < "),
        B::Gt => (11, " > "),
        B::Le => (11, " <= "),
        B::Ge => (11, " >= "),
        B::Eq => (10, " == "),
        B::Ne => (10, " != "),
        B::BitAnd => (9, " & "),
        B::BitXor => (8, " ^ "),
        B::BitOr => (7, " | "),
        B::And => (6, " && "),
        B::Xor => (5, " ^^ "),
        B::Or => (4, " || "),
        B::Comma => (COMMA, ", "),
    }
}

fn assign(op: AssignOp) -> &'static str {
    use AssignOp as A;
    match op {
        A::Assign => " = ",
        A::Mul => " *= ",
        A::Div => " /= ",
        A::Mod => " %= ",
        A::Add => " += ",
        A::Sub => " -= ",
        A::Shl => " <<= ",
        A::Shr => " >>= ",
        A::BitAnd => " &= ",
        A::BitXor => " ^= ",
        A::BitOr => " |= ",
    }
}

/// The binary operator of a compound assignment (`+=` has `+`): its
/// precedence and text. `None` for `=`.
pub(super) fn compound(op: AssignOp) -> Option<(u8, &'static str)> {
    use AssignOp as A;
    use BinaryOp as B;
    Some(binary(match op {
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
    }))
}

/// The text of a float literal that reads back as the same `f32`.
pub(super) fn float_literal(v: f32) -> String {
    if v.is_infinite() {
        // A literal too large for a float (Chromium warns and gives
        // infinity).
        return "uintBitsToFloat(0x7f800000u)".to_owned();
    }
    let text = format!("{v:?}");
    if text.contains(['.', 'e']) {
        text
    } else {
        format!("{text}.0")
    }
}

/// The text of an int literal: its 32 bits, in hexadecimal when the value
/// is negative (a source literal such as `3000000000` wraps, GLSL ES 3.00
/// §4.1.3).
pub(super) fn int_literal(v: i32) -> String {
    if v < 0 {
        format!("0x{:x}", v as u32)
    } else {
        v.to_string()
    }
}

impl Emitter<'_> {
    /// The text of an expression where at least `min` must bind.
    pub(super) fn expr(&mut self, root: ExprId, min: u8) -> String {
        let mut out = String::new();
        let mut stack = vec![Task::Expr(root, min)];
        while let Some(task) = stack.pop() {
            match task {
                Task::Text(t) => out.push_str(t),
                Task::Owned(t) => out.push_str(&t),
                Task::Expr(e, min) => {
                    let (prec, parts) = self.node(e);
                    if prec < min {
                        stack.push(Task::Text(")"));
                        stack.extend(parts.into_iter().rev());
                        stack.push(Task::Text("("));
                    } else {
                        stack.extend(parts.into_iter().rev());
                    }
                }
            }
        }
        out
    }

    /// The precedence of a node and its parts in order.
    pub(super) fn node(&mut self, e: ExprId) -> (u8, Vec<Task>) {
        use Task::{Expr, Owned, Text};
        let tree = self.tree;
        match &tree.expr(e).kind {
            ExprKind::Ident(n) => {
                let name = match self.info.exprs.get(e.index()).and_then(|t| t.target) {
                    Some(Target::Variable(v)) => self.var_names[v as usize].clone(),
                    _ => tree.name(*n).to_owned(),
                };
                (PRIMARY, vec![Owned(name)])
            }
            ExprKind::Int(v) => (PRIMARY, vec![Owned(int_literal(*v))]),
            ExprKind::Uint(v) => (PRIMARY, vec![Owned(format!("{v}u"))]),
            ExprKind::Float(v) => (PRIMARY, vec![Owned(float_literal(*v))]),
            ExprKind::Bool(v) => (PRIMARY, vec![Text(if *v { "true" } else { "false" })]),
            ExprKind::Unary(op, a) => {
                let text = match op {
                    UnaryOp::Plus => "+",
                    UnaryOp::Minus => "-",
                    UnaryOp::Not => "!",
                    UnaryOp::BitNot => "~",
                    UnaryOp::PreInc => "++",
                    UnaryOp::PreDec => "--",
                };
                // A prefix operand of a prefix operator gets parentheses, so
                // that `-(-x)` does not read as `--x`.
                (PREFIX, vec![Text(text), Expr(*a, POSTFIX)])
            }
            ExprKind::PostInc(a) => (POSTFIX, vec![Expr(*a, POSTFIX), Text("++")]),
            ExprKind::PostDec(a) => (POSTFIX, vec![Expr(*a, POSTFIX), Text("--")]),
            ExprKind::Binary(op, l, r) => {
                let (p, text) = binary(*op);
                let constant = self.info.exprs.get(e.index()).is_some_and(|t| t.constant);
                if *op == BinaryOp::Comma && constant {
                    // A constant sequence of GLSL ES 1.00 (ADR 0180
                    // section 5): no dialect takes it as a constant
                    // expression, and its left side does nothing.
                    return (p, vec![Expr(*r, p + 1)]);
                }
                (p, vec![Expr(*l, p), Text(text), Expr(*r, p + 1)])
            }
            ExprKind::Assign(op, l, r) => (
                ASSIGN,
                vec![Expr(*l, PREFIX), Text(assign(*op)), Expr(*r, ASSIGN)],
            ),
            ExprKind::Ternary(c, a, b) => (
                TERNARY,
                vec![
                    Expr(*c, TERNARY + 1),
                    Text(" ? "),
                    // The grammar allows any expression here; parentheses
                    // keep a nested `?:` plain to read.
                    Expr(*a, TERNARY + 1),
                    Text(" : "),
                    Expr(*b, TERNARY),
                ],
            ),
            ExprKind::Index(a, i) => (POSTFIX, self.index(*a, *i)),
            ExprKind::Field(a, f) => {
                let field = self.field_name(*a, *f);
                (POSTFIX, vec![Expr(*a, POSTFIX), Text("."), Owned(field)])
            }
            ExprKind::Call { callee, args } => (PRIMARY, self.call(e, *callee, args)),
            ExprKind::Method { object, .. } => {
                match self.info.exprs.get(object.index()).map(|t| t.ty) {
                    // The length of an array of blocks: its value (the
                    // drivers differ on `length()` of a block instance).
                    Some(Type {
                        base: Base::Block(_),
                        array: Some(n),
                    }) => (PRIMARY, vec![Owned(n.to_string())]),
                    _ => (POSTFIX, vec![Expr(*object, POSTFIX), Text(".length()")]),
                }
            }
        }
    }

    /// The emitted name of the field or swizzle `f` of `a`.
    pub(super) fn field_name(&self, a: ExprId, f: crate::NameId) -> String {
        let name = self.tree.name(f);
        match self.info.exprs.get(a.index()).map(|t| t.ty) {
            Some(t) if t.array.is_none() => match t.base {
                Base::Struct(id) if id != BUILTIN_DEPTH_RANGE => interface_name(name),
                Base::Block(_) => interface_name(name),
                _ => name.to_owned(),
            },
            _ => name.to_owned(),
        }
    }

    /// How the index of `a[i]` is written: clamped to the size of `a` (an
    /// array, the components of a vector, the columns of a matrix), unless
    /// it is a bare integer literal, which the checker has range-checked. A
    /// constant expression is clamped too: its value can be undefined
    /// (`1/0`), and the driver would fold it its own way.
    pub(super) fn bound(&self, a: ExprId, i: ExprId) -> Bound {
        if self.variable_sampler_index(a, i) {
            // Not the sampler of a texture function (`call` writes that).
            self.essl1.sampler_index.set(true);
        }
        let index = self.info.exprs.get(i.index());
        let size = self
            .info
            .exprs
            .get(a.index())
            .and_then(|t| match t.ty.array {
                Some(n) => Some(n),
                None => match t.ty.base {
                    Base::Num { cols: 1, rows, .. } if rows > 1 => Some(u32::from(rows)),
                    Base::Num { cols, .. } if cols > 1 => Some(u32::from(cols)),
                    _ => None,
                },
            });
        let literal = matches!(self.tree.expr(i).kind, ExprKind::Int(_) | ExprKind::Uint(_));
        match (index, size) {
            (Some(t), Some(n)) if n > 0 && !literal => {
                if t.ty.as_scalar() == Some(Scalar::Uint) {
                    Bound::Min(n - 1)
                } else {
                    Bound::Clamp(n - 1)
                }
            }
            _ if literal => Bound::Literal,
            // Anything else without a known size or type fails closed: no
            // unclamped index is ever written.
            _ => {
                self.unsafe_access.set(true);
                Bound::Unknown
            }
        }
    }

    /// `a[i]` with its bound ([`Self::bound`]). The index is evaluated
    /// once, as in the source.
    fn index(&self, a: ExprId, i: ExprId) -> Vec<Task> {
        use Task::{Expr, Owned, Text};
        let bound = self.bound(a, i);
        let (open, close) = bound.wrap();
        let mut parts = vec![Expr(a, POSTFIX), Text("[")];
        match bound {
            Bound::Clamp(_) | Bound::Min(_) => {
                parts.extend([Text(open), Expr(i, ASSIGN), Owned(close)]);
            }
            Bound::Literal => parts.push(Expr(i, COMMA)),
            Bound::Unknown => parts.push(Text("0")),
        }
        parts.push(Text("]"));
        parts
    }

    /// A call: a user function by its emitted name, a built-in by its own
    /// (the texel fetches through their helpers), a constructor by its type.
    fn call(&mut self, e: ExprId, callee: Callee, args: &[ExprId]) -> Vec<Task> {
        use Task::{Expr, Owned, Text};
        let mut parts = Vec::with_capacity(args.len() * 2 + 2);
        match callee {
            Callee::Function(n) => match self.info.exprs.get(e.index()).and_then(|t| t.target) {
                Some(Target::Function(f)) => {
                    parts.push(Owned(self.fn_names[f as usize].clone()));
                }
                Some(Target::Builtin(name @ ("texelFetch" | "texelFetchOffset"))) => {
                    let sampler = args
                        .first()
                        .and_then(|a| self.info.exprs.get(a.index()))
                        .and_then(|t| match t.ty.base {
                            Base::Sampler(s) => Some((s, t.precision)),
                            _ => None,
                        });
                    if let Some((s, precision)) = sampler {
                        let helper = self.texel_helper(s, precision);
                        if name == "texelFetchOffset" {
                            return self.texel_fetch_offset(helper, s, args);
                        }
                        parts.push(Owned(helper));
                    } else {
                        // No sampler type: no unguarded fetch.
                        self.unsafe_access.set(true);
                        parts.push(Text("texelFetchUnchecked"));
                    }
                }
                Some(Target::Builtin(name)) => {
                    if let Some(value) = self.folded_call(e) {
                        return vec![Owned(value)];
                    }
                    if let Some((helper, index)) = self.sampler_element_helper(e, name, args) {
                        let mut parts = vec![Owned(helper), Text("("), Expr(index, ASSIGN)];
                        for &a in args.iter().skip(1) {
                            parts.extend([Text(", "), Expr(a, ASSIGN)]);
                        }
                        parts.push(Text(")"));
                        return parts;
                    }
                    parts.push(Text(self.builtin_name(name)));
                }
                _ => {
                    // A call without a resolved target (never in a checked
                    // shader): it could be a texel fetch, so it fails.
                    self.unsafe_access.set(true);
                    parts.push(Owned(self.tree.name(n).to_owned()));
                }
            },
            Callee::Constructor(spec) => {
                let base = match spec.base {
                    TypeBase::Basic(b) => crate::token::basic_type_name(b).to_owned(),
                    TypeBase::StructDef(id) | TypeBase::StructRef(id) => {
                        self.type_name(Base::Struct(id))
                    }
                };
                let mut text = base;
                if spec.array.is_some()
                    && let Some(n) = self.info.exprs.get(e.index()).and_then(|t| t.ty.array)
                {
                    let _ = write!(text, "[{n}]");
                }
                parts.push(Owned(text));
            }
        }
        parts.push(Text("("));
        for (k, &a) in args.iter().enumerate() {
            if k > 0 {
                parts.push(Text(", "));
            }
            parts.push(Expr(a, ASSIGN));
        }
        parts.push(Text(")"));
        parts
    }

    /// `texelFetchOffset(s, p, lod, offset)` as the helper's fetch at
    /// `p + offset` (GLSL ES 3.00 §8.8: the same texel).
    fn texel_fetch_offset(
        &self,
        helper: String,
        sampler: crate::tree::BasicType,
        args: &[ExprId],
    ) -> Vec<Task> {
        use Task::{Expr, Owned, Text};
        let [s, p, lod, offset] = args else {
            self.unsafe_access.set(true);
            return vec![Owned(helper), Text("()")];
        };
        let layered = matches!(
            sampler,
            crate::tree::BasicType::Sampler2DArray
                | crate::tree::BasicType::ISampler2DArray
                | crate::tree::BasicType::USampler2DArray
        );
        let mut parts = vec![
            Owned(helper),
            Text("("),
            Expr(*s, ASSIGN),
            Text(", "),
            Expr(*p, 13),
            Text(" + "),
        ];
        if layered {
            parts.extend([Text("ivec3("), Expr(*offset, ASSIGN), Text(", 0)")]);
        } else {
            parts.push(Expr(*offset, 14));
        }
        parts.extend([Text(", "), Expr(*lod, ASSIGN), Text(")")]);
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_read_back() {
        for v in [
            0.0f32,
            1.0,
            0.1,
            1e-7,
            3.402_823_5e38,
            1e16,
            123_456.79,
            1e-45,
        ] {
            let text = float_literal(v);
            assert_eq!(text.parse::<f32>().ok(), Some(v), "{text}");
        }
        assert_eq!(float_literal(f32::INFINITY), "uintBitsToFloat(0x7f800000u)");
        assert_eq!(int_literal(7), "7");
        assert_eq!(int_literal(-1_294_967_296), "0xb2d05e00");
    }
}
