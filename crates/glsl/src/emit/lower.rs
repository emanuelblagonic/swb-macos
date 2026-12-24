//! Expressions that Apple's compiler does not evaluate as GLSL ES 3.00
//! says, written as statements ([`super::Dialect::AppleGl410`] only; ADR
//! 0185).
//! `effects.rs` says which expressions those are.
//!
//! The statements keep the order of evaluation of GLSL ES 3.00: the
//! operands of an operator from left to right, the left side of an
//! assignment before the right side (§5.8), the left operand of the
//! sequence operator before the right (§5.9), the arguments of a call
//! from left to right (§6.1.1), and only the operands that §5.9 names for
//! `&&`, `||` and `?:`:
//!
//! - `a && b` is `bool _w0 = a; if (_w0) { _w0 = b; }`, `a || b` the same
//!   with `if (!_w0)`, and `c ? a : b` is `T _w0; if (c) { _w0 = a; } else
//!   { _w0 = b; }`. A statement that needs no value has no temporary:
//!   `if (a) { b; }`.
//! - `x.length()` is the statement `x;` and the size.
//! - An operand that stands before one with statements gets a temporary
//!   (`T _w1 = operand;`), unless it is stable. A place (the left side of
//!   an assignment, the operand of `++`, an `out` or `inout` argument, an
//!   array that is indexed, a sampler) keeps its text, with each index
//!   that is not stable in a temporary. An `inout` argument is read into a
//!   temporary, which the call gets, and written back after the call. The
//!   left side of a compound assignment is read into a temporary too.
//!
//! One machine does this for an expression of any depth without the Rust
//! stack: a stack of steps ([`Op`]) and a stack of texts ([`Val`]). A step
//! writes lines, or takes the texts of its operands and leaves its own.
//! The lines of an operand are written before the lines of the next one,
//! and each node adds a bounded number of lines, so the text stays linear
//! in the tree.
//!
//! The statements that hold such an expression are at the end of the
//! file: a declaration is written by declarator, and a loop whose
//! condition or third expression needs statements gets them in its body.
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>

use std::cmp::Ordering;

use super::effects::{copies_out, fixed_place, operands};
use super::expr::{ASSIGN, Bound, COMMA, POSTFIX, Task, compound};
use super::{Emitter, array_suffix};
use crate::tree::{
    AssignOp, BinaryOp, Callee, Condition, DeclId, DeclKind, Direction, ExprId, ExprKind, StmtId,
    StmtKind, UnaryOp,
};
use crate::types::{Base, Storage, Target, Type};

/// What a text of the machine is.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Kind {
    /// An expression: it is evaluated where the text stands.
    #[default]
    Open,
    /// A name or a literal: no later statement changes its value.
    Settled,
    /// The `bool` temporary of `&&` or `||`, which nothing else names.
    Flag,
}

/// A text on the value stack of the machine.
#[derive(Default)]
struct Val {
    text: String,
    kind: Kind,
}

impl Val {
    fn open(text: String) -> Self {
        Self {
            text,
            kind: Kind::Open,
        }
    }

    fn settled(text: String) -> Self {
        Self {
            text,
            kind: Kind::Settled,
        }
    }
}

/// A part of the text of a node.
enum Part {
    Text(&'static str),
    Owned(String),
    /// The text of an operand, from the value stack.
    Popped,
}

/// An argument of a call of a user function.
enum Slot {
    /// Its text.
    Text(String),
    /// Its text is on the value stack.
    Popped,
    /// An `inout` argument that the call gets as a copy: its place and the
    /// temporary are on the value stack.
    Copy,
}

/// A step of the machine.
enum Op {
    /// The value of the expression where at least the level binds: its
    /// statements, then its text on the value stack.
    Value(ExprId, u8),
    /// The same for a text that is used after later statements.
    Settle(ExprId, u8),
    /// The place of the expression; `true`: for a use after later
    /// statements.
    Place(ExprId, bool),
    /// The expression for its effects alone.
    Effects(ExprId),
    /// A text.
    Push(String, Kind),
    /// Takes a text and writes it as a statement.
    Statement,
    /// Takes a text; unless it is settled, declares a temporary of the
    /// type of the expression with it.
    Save(ExprId),
    /// Declares a temporary with the value of the place on the stack.
    Read(ExprId),
    /// Takes a condition, declares the `bool` temporary of `&&` or `||`
    /// with it and opens `if`.
    Flag { negate: bool },
    /// Takes a condition and opens `if`.
    If { negate: bool },
    /// Takes a condition, declares the temporary of `?:` and opens `if`.
    Choice(ExprId),
    /// Takes a text and assigns it to the temporary on the stack.
    Store,
    /// `} else {`.
    Else,
    /// `}`.
    Close,
    /// Adds `.name` to the place on the stack.
    Field(String),
    /// Takes an index and adds it to the place on the stack.
    Index(Bound),
    /// Takes the operands of a node and leaves its text.
    Compose { parts: Vec<Part>, wrap: bool },
    /// Takes the two sides of an assignment (and, with the operator of a
    /// compound assignment, the value that was read) and leaves its text.
    Assign {
        binary: Option<&'static str>,
        wrap: bool,
    },
    /// Takes the arguments of a call of a user function and leaves the
    /// call, or its result.
    Call {
        e: ExprId,
        name: String,
        slots: Vec<Slot>,
    },
}

/// The stacks of the machine.
struct Machine {
    ops: Vec<Op>,
    vals: Vec<Val>,
}

impl Machine {
    /// Adds steps that run in the order of `list`.
    fn then<const N: usize>(&mut self, list: [Op; N]) {
        self.ops.extend(list.into_iter().rev());
    }

    fn pop(&mut self) -> Val {
        self.vals.pop().unwrap_or_default()
    }

    /// The text at the top of the value stack.
    fn top(&self) -> String {
        self.vals.last().map(|v| v.text.clone()).unwrap_or_default()
    }

    fn open(&mut self, text: String) {
        self.vals.push(Val::open(text));
    }
}

impl Emitter<'_> {
    /// Whether the expression is written as statements.
    pub(super) fn unfolds(&self, e: ExprId) -> bool {
        self.effects.as_ref().is_some_and(|fx| fx.unfold(e))
    }

    fn effect(&self, e: ExprId) -> bool {
        self.effects.as_ref().is_some_and(|fx| fx.effect(e))
    }

    fn stable(&self, e: ExprId) -> bool {
        self.effects.as_ref().is_some_and(|fx| fx.stable(e))
    }

    fn type_of(&self, e: ExprId) -> Type {
        self.info.exprs.get(e.index()).map_or(Type::VOID, |t| t.ty)
    }

    /// Whether a temporary can hold a value of the type.
    fn copyable(&self, ty: Type) -> bool {
        !ty.is_void() && !matches!(ty.base, Base::Block(_)) && !self.has_sampler(ty)
    }

    /// The name of a new temporary.
    fn temporary(&mut self) -> String {
        self.apple.temporary()
    }

    /// `type name[N]` of a temporary for the value of `e`.
    fn temporary_decl(&mut self, e: ExprId) -> (String, String) {
        let name = self.temporary();
        let (ty, precision) = self
            .info
            .exprs
            .get(e.index())
            .map_or((Type::VOID, None), |t| (t.ty, t.precision));
        let decl = format!(
            "{} {name}{}",
            self.full_type(ty.base, precision),
            array_suffix(ty)
        );
        (name, decl)
    }

    fn open_block(&mut self, head: &str) {
        self.line(head);
        self.line("{");
        self.depth += 1;
    }

    fn close_block(&mut self) {
        self.depth = self.depth.saturating_sub(1);
        self.line("}");
    }

    /// The text of the expression where at least `min` binds, after the
    /// statements that it needs.
    pub(super) fn lowered(&mut self, e: ExprId, min: u8) -> String {
        if !self.unfolds(e) {
            return self.expr(e, min);
        }
        self.run(Op::Value(e, min))
    }

    /// The expression as statements, for its effects.
    pub(super) fn lowered_stmt(&mut self, e: ExprId) {
        self.run(Op::Effects(e));
    }

    fn run(&mut self, start: Op) -> String {
        let mut m = Machine {
            ops: vec![start],
            vals: Vec::new(),
        };
        while let Some(op) = m.ops.pop() {
            match op {
                Op::Value(e, min) => self.value(e, min, &mut m),
                Op::Settle(e, min) => self.settle(e, min, &mut m),
                Op::Place(e, later) => self.place(e, later, &mut m),
                Op::Effects(e) => self.effects_of(e, &mut m),
                Op::Push(text, kind) => m.vals.push(Val { text, kind }),
                Op::Compose { parts, wrap } => compose(parts, wrap, &mut m),
                Op::Assign { binary, wrap } => assign(binary, wrap, &mut m),
                Op::Call { e, name, slots } => self.call_text(e, &name, slots, &mut m),
                other => self.step(other, &mut m),
            }
        }
        m.pop().text
    }

    /// The steps that write lines or change the text on the stack.
    fn step(&mut self, op: Op, m: &mut Machine) {
        match op {
            Op::Statement => {
                let v = m.pop();
                if v.kind == Kind::Open && !v.text.is_empty() {
                    self.line(&format!("{};", v.text));
                }
            }
            Op::Save(e) => {
                let v = m.pop();
                if v.kind != Kind::Open || !self.copyable(self.type_of(e)) {
                    m.vals.push(v);
                    return;
                }
                let (name, decl) = self.temporary_decl(e);
                self.line(&format!("{decl} = {};", v.text));
                m.vals.push(Val::settled(name));
            }
            Op::Read(e) => {
                let (name, decl) = self.temporary_decl(e);
                self.line(&format!("{decl} = {};", m.top()));
                m.vals.push(Val::settled(name));
            }
            Op::Flag { negate } => {
                let v = m.pop();
                let name = if v.kind == Kind::Flag {
                    v.text
                } else {
                    let name = self.temporary();
                    self.line(&format!("bool {name} = {};", v.text));
                    name
                };
                let not = if negate { "!" } else { "" };
                self.open_block(&format!("if ({not}{name})"));
                m.vals.push(Val {
                    text: name,
                    kind: Kind::Flag,
                });
            }
            Op::If { negate } => {
                let not = if negate { "!" } else { "" };
                self.open_block(&format!("if ({not}{})", m.pop().text));
            }
            Op::Choice(e) => {
                let condition = m.pop().text;
                let (name, decl) = self.temporary_decl(e);
                self.line(&format!("{decl};"));
                self.open_block(&format!("if ({condition})"));
                m.vals.push(Val::settled(name));
            }
            Op::Store => {
                let v = m.pop();
                self.line(&format!("{} = {};", m.top(), v.text));
            }
            Op::Else => {
                self.close_block();
                self.open_block("else");
            }
            Op::Close => self.close_block(),
            Op::Field(name) => {
                let mut v = m.pop();
                v.text.push('.');
                v.text.push_str(&name);
                m.open(v.text);
            }
            Op::Index(bound) => {
                let index = m.pop().text;
                let mut v = m.pop();
                let (open, close) = bound.wrap();
                let index = if bound == Bound::Unknown {
                    "0"
                } else {
                    index.as_str()
                };
                v.text.push('[');
                v.text.extend([open, index, close.as_str(), "]"]);
                m.open(v.text);
            }
            // `run` has the other steps.
            _ => {}
        }
    }

    /// The value of `e` where at least `min` binds.
    fn value(&mut self, e: ExprId, min: u8, m: &mut Machine) {
        if !self.unfolds(e) {
            let text = self.expr(e, min);
            return m.open(text);
        }
        let tree = self.tree;
        match &tree.expr(e).kind {
            ExprKind::Binary(op @ (BinaryOp::And | BinaryOp::Or), a, b) if self.effect(*b) => {
                let negate = *op == BinaryOp::Or;
                m.then([
                    Op::Value(*a, ASSIGN),
                    Op::Flag { negate },
                    Op::Value(*b, ASSIGN),
                    Op::Store,
                    Op::Close,
                ]);
            }
            ExprKind::Binary(BinaryOp::Comma, a, b) => {
                m.then([Op::Effects(*a), Op::Value(*b, min)]);
            }
            // GLSL ES 1.00 has a `?:` of calls without a result.
            ExprKind::Ternary(..) if self.type_of(e).is_void() => {
                m.then([Op::Effects(e), Op::Push(String::new(), Kind::Settled)]);
            }
            ExprKind::Ternary(cond, a, b) if self.effect(*a) || self.effect(*b) => {
                m.then([
                    Op::Value(*cond, COMMA),
                    Op::Choice(e),
                    Op::Value(*a, ASSIGN),
                    Op::Store,
                    Op::Else,
                    Op::Value(*b, ASSIGN),
                    Op::Store,
                    Op::Close,
                ]);
            }
            ExprKind::Method { object, .. } if self.effect(*object) => {
                let size = self.type_of(*object).array.unwrap_or(0);
                m.then([
                    Op::Effects(*object),
                    Op::Push(size.to_string(), Kind::Settled),
                ]);
            }
            ExprKind::Assign(op, l, r)
                if self.unfolds(*r) || (self.effect(*l) && !self.stable(*r)) =>
            {
                assignment(*op, *l, *r, min, m);
            }
            ExprKind::Index(..) | ExprKind::Field(..) => m.then([Op::Place(e, false)]),
            ExprKind::Call {
                callee: Callee::Function(_),
                args,
            } => match self.info.exprs.get(e.index()).and_then(|t| t.target) {
                Some(Target::Function(f)) => self.user_call(e, f, args, m),
                _ => self.operator(e, min, m),
            },
            _ => self.operator(e, min, m),
        }
    }

    /// Any other node with an operand that needs statements: the operands
    /// before the last such operand are settled, the last one is written
    /// in place, the ones after it are plain text.
    fn operator(&mut self, e: ExprId, min: u8, m: &mut Machine) {
        let (level, tasks) = self.node(e);
        let last = tasks
            .iter()
            .rposition(|t| matches!(t, Task::Expr(c, _) if self.unfolds(*c)));
        let Some(last) = last else {
            return self.folded(e, min, m);
        };
        let mut parts = Vec::with_capacity(tasks.len());
        let mut ops = Vec::new();
        for (k, task) in tasks.into_iter().enumerate() {
            let (c, c_min) = match task {
                Task::Text(t) => {
                    parts.push(Part::Text(t));
                    continue;
                }
                Task::Owned(t) => {
                    parts.push(Part::Owned(t));
                    continue;
                }
                Task::Expr(c, c_min) => (c, c_min),
            };
            let place = self.is_place(e, c);
            parts.push(match (k.cmp(&last), place) {
                (Ordering::Greater, _) => Part::Owned(self.expr(c, c_min)),
                (order, true) => {
                    ops.push(Op::Place(c, order == Ordering::Less));
                    Part::Popped
                }
                (Ordering::Less, false) => {
                    ops.push(Op::Settle(c, c_min));
                    Part::Popped
                }
                (Ordering::Equal, false) => {
                    ops.push(Op::Value(c, c_min));
                    Part::Popped
                }
            });
        }
        m.ops.push(Op::Compose {
            parts,
            wrap: level < min,
        });
        m.ops.extend(ops.into_iter().rev());
    }

    /// A node whose text does not have its operands: a constant
    /// expression that the emitter writes as its value (a folded call of a
    /// built-in function, `apple.rs`). Its operands are written for their
    /// effects (`.length()` of an assignment is a constant expression).
    fn folded(&mut self, e: ExprId, min: u8, m: &mut Machine) {
        let text = self.expr(e, min);
        let mut list = Vec::new();
        operands(&self.tree.expr(e).kind, &mut list);
        m.ops.push(Op::Push(text, Kind::Settled));
        m.ops.extend(list.into_iter().rev().map(Op::Effects));
    }

    /// Whether the operand `c` of `e` is a place that `e` writes: the left
    /// side of an assignment, the operand of `++` or `--`, the second
    /// argument of `modf`.
    fn is_place(&self, e: ExprId, c: ExprId) -> bool {
        match &self.tree.expr(e).kind {
            ExprKind::Assign(_, l, _) => *l == c,
            ExprKind::Unary(UnaryOp::PreInc | UnaryOp::PreDec, _)
            | ExprKind::PostInc(_)
            | ExprKind::PostDec(_) => true,
            ExprKind::Call { args, .. } => {
                let target = self.info.exprs.get(e.index()).and_then(|t| t.target);
                target == Some(Target::Builtin("modf")) && args.get(1) == Some(&c)
            }
            _ => false,
        }
    }

    /// A call of the user function `f` with an argument that needs
    /// statements. The arguments are evaluated from left to right (GLSL ES
    /// 3.00 §6.1.1). An `inout` argument before the last such argument is
    /// read where it stands: the call gets a copy, which is written back
    /// after the call.
    fn user_call(&mut self, e: ExprId, f: u32, args: &[ExprId], m: &mut Machine) {
        let direction = |k: usize| {
            self.effects
                .as_ref()
                .map_or(Direction::Default, |fx| fx.direction(f, k))
        };
        // The place of an `out` or `inout` argument that is not settled
        // here: Apple's compiler evaluates it after the other arguments and
        // the body of the function, an index of an `inout` argument twice.
        let late = |k: usize, a: ExprId| {
            copies_out(direction(k))
                && (self.effect(a) || !fixed_place(self.tree, a, |e| self.stable(e)))
        };
        let hoisted = |(k, a): (usize, &ExprId)| self.unfolds(*a) || late(k, *a);
        let last = args.iter().enumerate().rposition(hoisted).unwrap_or(0);
        let directions: Vec<Direction> = (0..args.len()).map(direction).collect();
        let mut slots = Vec::with_capacity(args.len());
        let mut ops = Vec::new();
        for (k, (&a, d)) in args.iter().zip(directions).enumerate() {
            let slot = match (k.cmp(&last), d) {
                (Ordering::Greater, _) => Slot::Text(self.expr(a, ASSIGN)),
                (Ordering::Less, Direction::InOut) => {
                    ops.extend([Op::Place(a, true), Op::Read(a)]);
                    Slot::Copy
                }
                (_, Direction::Out | Direction::InOut) => {
                    ops.push(Op::Place(a, true));
                    Slot::Popped
                }
                (Ordering::Less, _) => {
                    ops.push(Op::Settle(a, ASSIGN));
                    Slot::Popped
                }
                (Ordering::Equal, _) => {
                    ops.push(Op::Value(a, ASSIGN));
                    Slot::Popped
                }
            };
            slots.push(slot);
        }
        let name = self.fn_names.get(f as usize).cloned().unwrap_or_default();
        m.ops.push(Op::Call { e, name, slots });
        m.ops.extend(ops.into_iter().rev());
    }

    /// The call of [`Self::user_call`] from the texts of its arguments.
    /// With a copy of an `inout` argument the call is a statement, and its
    /// result a temporary.
    fn call_text(&mut self, e: ExprId, name: &str, slots: Vec<Slot>, m: &mut Machine) {
        let count: usize = slots
            .iter()
            .map(|s| match s {
                Slot::Text(_) => 0,
                Slot::Popped => 1,
                Slot::Copy => 2,
            })
            .sum();
        let start = m.vals.len().saturating_sub(count);
        let mut vals = m.vals.split_off(start).into_iter();
        let mut next = || vals.next().unwrap_or_default().text;
        let mut copies = Vec::new();
        let mut text = format!("{name}(");
        for (k, slot) in slots.into_iter().enumerate() {
            if k > 0 {
                text.push_str(", ");
            }
            match slot {
                Slot::Text(t) => text.push_str(&t),
                Slot::Popped => text.push_str(&next()),
                Slot::Copy => {
                    let (place, copy) = (next(), next());
                    text.push_str(&copy);
                    copies.push((place, copy));
                }
            }
        }
        text.push(')');
        if copies.is_empty() {
            return m.open(text);
        }
        let result = if self.type_of(e).is_void() {
            self.line(&format!("{text};"));
            String::new()
        } else {
            let (result, decl) = self.temporary_decl(e);
            self.line(&format!("{decl} = {text};"));
            result
        };
        for (place, copy) in copies {
            self.line(&format!("{place} = {copy};"));
        }
        m.vals.push(Val::settled(result));
    }

    /// The value of `e` for a use after later statements: its text when it
    /// is stable, its place when no temporary can hold it (a sampler),
    /// else a temporary.
    fn settle(&mut self, e: ExprId, min: u8, m: &mut Machine) {
        if self.stable(e) {
            let text = self.expr(e, min);
            m.vals.push(Val::settled(text));
        } else if !self.copyable(self.type_of(e)) {
            m.then([Op::Place(e, true)]);
        } else {
            m.then([Op::Value(e, ASSIGN), Op::Save(e)]);
        }
    }

    /// The place of `e`: a name, a member or an element. `later`: each
    /// index that is not stable gets a temporary, so that the text names
    /// the same place after later statements. An expression that is no
    /// place (a call that is indexed) gives its value.
    fn place(&mut self, e: ExprId, later: bool, m: &mut Machine) {
        if (!later && !self.unfolds(e)) || (later && self.stable(e)) {
            let text = self.expr(e, POSTFIX);
            return m.open(text);
        }
        let tree = self.tree;
        match &tree.expr(e).kind {
            ExprKind::Ident(_) => {
                let text = self.expr(e, POSTFIX);
                m.open(text);
            }
            ExprKind::Field(a, f) => {
                let name = self.field_name(*a, *f);
                m.then([Op::Place(*a, later), Op::Field(name)]);
            }
            ExprKind::Index(a, i) => {
                let bound = self.bound(*a, *i);
                // The array comes first: with statements in the index it
                // is used after them.
                let index = if later {
                    Op::Settle(*i, ASSIGN)
                } else {
                    Op::Value(*i, ASSIGN)
                };
                let array = Op::Place(*a, later || self.unfolds(*i));
                m.then([array, index, Op::Index(bound)]);
            }
            ExprKind::Binary(BinaryOp::Comma, a, b) => {
                m.then([Op::Effects(*a), Op::Place(*b, later)]);
            }
            _ if !self.copyable(self.type_of(e)) => {
                // No temporary can hold it and it has no place: its text
                // (never in a checked shader).
                let text = self.expr(e, POSTFIX);
                m.open(text);
            }
            _ if later => m.then([Op::Value(e, ASSIGN), Op::Save(e)]),
            _ => m.then([Op::Value(e, POSTFIX)]),
        }
    }

    /// `e` for its effects alone: no temporary for the value.
    fn effects_of(&mut self, e: ExprId, m: &mut Machine) {
        if !self.unfolds(e) {
            if !self.stable(e) {
                let text = self.expr(e, COMMA);
                self.line(&format!("{text};"));
            }
            return;
        }
        let tree = self.tree;
        match &tree.expr(e).kind {
            ExprKind::Binary(op @ (BinaryOp::And | BinaryOp::Or), a, b) if self.effect(*b) => {
                let negate = *op == BinaryOp::Or;
                let min = if negate { POSTFIX } else { COMMA };
                m.then([
                    Op::Value(*a, min),
                    Op::If { negate },
                    Op::Effects(*b),
                    Op::Close,
                ]);
            }
            ExprKind::Binary(BinaryOp::Comma, a, b) => {
                m.then([Op::Effects(*a), Op::Effects(*b)]);
            }
            ExprKind::Ternary(cond, a, b) if self.effect(*a) && self.effect(*b) => {
                m.then([
                    Op::Value(*cond, COMMA),
                    Op::If { negate: false },
                    Op::Effects(*a),
                    Op::Else,
                    Op::Effects(*b),
                    Op::Close,
                ]);
            }
            // One branch does nothing.
            ExprKind::Ternary(cond, a, _) if self.effect(*a) => {
                let test = Op::If { negate: false };
                m.then([Op::Value(*cond, COMMA), test, Op::Effects(*a), Op::Close]);
            }
            ExprKind::Ternary(cond, _, b) if self.effect(*b) => {
                let test = Op::If { negate: true };
                m.then([Op::Value(*cond, POSTFIX), test, Op::Effects(*b), Op::Close]);
            }
            // No branch does anything (a `?:` without a result).
            ExprKind::Ternary(cond, _, _) if self.type_of(e).is_void() => {
                m.then([Op::Effects(*cond)]);
            }
            ExprKind::Method { object, .. } if self.effect(*object) => {
                m.then([Op::Effects(*object)]);
            }
            _ => m.then([Op::Value(e, COMMA), Op::Statement]),
        }
    }
}

/// An assignment whose right side needs statements, or whose left side
/// has an effect that the right side can see: the place of the left side
/// first (GLSL ES 3.00 §5.8), and for a compound assignment its value.
fn assignment(op: AssignOp, l: ExprId, r: ExprId, min: u8, m: &mut Machine) {
    let wrap = min > ASSIGN;
    match compound(op) {
        Some((level, binary)) => m.then([
            Op::Place(l, true),
            Op::Read(l),
            Op::Value(r, level + 1),
            Op::Assign {
                binary: Some(binary),
                wrap,
            },
        ]),
        None => m.then([
            Op::Place(l, true),
            Op::Value(r, ASSIGN),
            Op::Assign { binary: None, wrap },
        ]),
    }
}

/// The text of a node from its parts; the operands come from the value
/// stack. A chain of operators keeps one buffer: the text of the first
/// operand grows.
fn compose(parts: Vec<Part>, wrap: bool, m: &mut Machine) {
    let count = parts.iter().filter(|p| matches!(p, Part::Popped)).count();
    let start = m.vals.len().saturating_sub(count);
    let mut vals = m.vals.split_off(start).into_iter();
    let mut out = String::new();
    if wrap {
        out.push('(');
    }
    for part in parts {
        match part {
            Part::Text(t) => out.push_str(t),
            Part::Owned(t) => out.push_str(&t),
            Part::Popped => {
                let text = vals.next().unwrap_or_default().text;
                if out.is_empty() {
                    out = text;
                } else {
                    out.push_str(&text);
                }
            }
        }
    }
    if wrap {
        out.push(')');
    }
    m.open(out);
}

/// `place = value`, or `place = read op value` for a compound assignment.
fn assign(binary: Option<&'static str>, wrap: bool, m: &mut Machine) {
    let value = m.pop().text;
    let read = binary.map(|op| (m.pop().text, op));
    let place = m.pop().text;
    let mut out = String::new();
    if wrap {
        out.push('(');
    }
    out.push_str(&place);
    out.push_str(" = ");
    if let Some((read, op)) = read {
        out.push_str(&read);
        out.push_str(op);
    }
    out.push_str(&value);
    if wrap {
        out.push(')');
    }
    m.open(out);
}

// ----- Statements -----

impl Emitter<'_> {
    /// A local declaration with an initializer that needs statements:
    /// each declarator is a declaration, after the statements of its
    /// initializer. `false`: the declaration needs none.
    pub(super) fn lowered_decl(&mut self, d: DeclId) -> bool {
        let tree = self.tree;
        let DeclKind::Variables { vars, .. } = &tree.decl(d).kind else {
            return false;
        };
        if !vars.iter().any(|x| x.init.is_some_and(|e| self.unfolds(e))) {
            return false;
        }
        for x in vars {
            let v = x.var as usize;
            let Some(var) = self.info.variables.get(v) else {
                continue;
            };
            let constant = if var.storage == Storage::Const {
                "const "
            } else {
                ""
            };
            let mut text = format!(
                "{constant}{} {}{}",
                self.full_type(var.ty.base, var.precision),
                self.var_names[v],
                array_suffix(var.ty)
            );
            if let Some(init) = x.init {
                text = format!("{text} = {}", self.lowered(init, ASSIGN));
            } else if !self.has_sampler(var.ty) {
                text = format!("{text} = {}", self.zero(var.ty));
            }
            text.push(';');
            self.line(&text);
        }
        true
    }

    fn condition_unfolds(&self, c: Condition) -> bool {
        match c {
            Condition::Expr(e) => self.unfolds(e),
            Condition::Decl(d) => self.decl_unfolds(d),
        }
    }

    fn decl_unfolds(&self, d: DeclId) -> bool {
        match &self.tree.decl(d).kind {
            DeclKind::Variables { vars, .. } => {
                vars.iter().any(|x| x.init.is_some_and(|e| self.unfolds(e)))
            }
            _ => false,
        }
    }

    /// The test of a loop at the start or the end of its body: the
    /// statements of the condition, then `break` when it is false. `outer`:
    /// the variable of a declaration in the condition is declared before
    /// the loop ([`Self::condition_variable`]).
    fn loop_test(&mut self, c: Condition, outer: bool) {
        let tree = self.tree;
        let test = match c {
            Condition::Expr(e) => self.lowered(e, POSTFIX),
            Condition::Decl(d) => {
                let DeclKind::Variables { vars, .. } = &tree.decl(d).kind else {
                    return;
                };
                let Some(x) = vars.first() else {
                    return;
                };
                let name = self.var_names[x.var as usize].clone();
                if outer {
                    if let Some(init) = x.init {
                        let value = self.lowered(init, ASSIGN);
                        self.line(&format!("{name} = {value};"));
                    }
                } else if !self.lowered_decl(d)
                    && let Some(text) = self.local_decl(d)
                {
                    self.line(&format!("{text};"));
                }
                name
            }
        };
        self.open_block(&format!("if (!{test})"));
        self.line("break;");
        self.close_block();
    }

    /// The variable of a declaration in the condition of a `for` loop,
    /// declared before the loop: the third expression can name it.
    fn condition_variable(&mut self, c: Option<Condition>) {
        let tree = self.tree;
        let Some(Condition::Decl(d)) = c else {
            return;
        };
        let DeclKind::Variables { vars, .. } = &tree.decl(d).kind else {
            return;
        };
        for x in vars {
            let v = x.var as usize;
            let Some(var) = self.info.variables.get(v) else {
                continue;
            };
            let zero = self.zero(var.ty);
            let text = format!(
                "{} {}{} = {zero};",
                self.full_type(var.ty.base, var.precision),
                self.var_names[v],
                array_suffix(var.ty),
            );
            self.line(&text);
        }
    }

    /// `while (condition) body` with a condition that needs statements:
    /// `while (true) { statements; if (!condition) { break; } body }`.
    /// `false`: the loop needs none.
    pub(super) fn lowered_while(&mut self, c: Condition, body: StmtId) -> bool {
        if !self.condition_unfolds(c) {
            return false;
        }
        self.open_block("while (true)");
        self.loop_test(c, false);
        self.loop_body(body);
        self.close_block();
        true
    }

    /// `do body while (condition);` with a condition that needs
    /// statements: `while (true) { body statements; if (!condition) {
    /// break; } }`. A `continue` in the body must reach the condition, so
    /// with one the test stands at the start, behind a flag that is false
    /// in the first round. `false`: the loop needs none.
    pub(super) fn lowered_do(&mut self, body: StmtId, cond: ExprId) -> bool {
        if !self.unfolds(cond) {
            return false;
        }
        let c = Condition::Expr(cond);
        if !self.continues(body) {
            self.open_block("while (true)");
            self.loop_body(body);
            self.loop_test(c, false);
            self.close_block();
            return true;
        }
        let started = self.temporary();
        self.line("{");
        self.depth += 1;
        self.line(&format!("bool {started} = false;"));
        self.open_block("while (true)");
        self.open_block(&format!("if ({started})"));
        self.loop_test(c, false);
        self.close_block();
        self.line(&format!("{started} = true;"));
        self.loop_body(body);
        self.close_block();
        self.close_block();
        true
    }

    /// A `for` loop with statements in its init statement, its condition
    /// or its third expression. `false`: the loop needs none.
    ///
    /// - The init statement stands before the loop, in a block.
    /// - The condition is a test at the start of the body
    ///   ([`Self::loop_test`]); the third expression stays in the header,
    ///   where a `continue` reaches it.
    /// - The third expression stands at the end of the body. With a
    ///   `continue` in the body it stands at the start, behind a flag that
    ///   is false in the first round, and the condition after it.
    pub(super) fn lowered_for(
        &mut self,
        init: StmtId,
        cond: Option<Condition>,
        step: Option<ExprId>,
        body: StmtId,
    ) -> bool {
        let tree = self.tree;
        let init_unfolds = match &tree.stmt(init).kind {
            StmtKind::Decl(d) => self.decl_unfolds(*d),
            StmtKind::Expr(Some(e)) => self.unfolds(*e),
            _ => false,
        };
        let cond_unfolds = cond.is_some_and(|c| self.condition_unfolds(c));
        let step_unfolds = step.filter(|&e| self.unfolds(e));
        if !init_unfolds && !cond_unfolds && step_unfolds.is_none() {
            return false;
        }
        let flagged = step_unfolds.is_some() && self.continues(body);
        let declared = matches!(cond, Some(Condition::Decl(_))) && (cond_unfolds || flagged);
        let block = init_unfolds || flagged || declared;
        if block {
            self.line("{");
            self.depth += 1;
        }
        let mut header = String::new();
        if init_unfolds || flagged {
            if !matches!(tree.stmt(init).kind, StmtKind::Expr(None)) {
                self.stmt(init);
            }
        } else {
            header = match &tree.stmt(init).kind {
                StmtKind::Decl(d) => self.local_decl(*d).unwrap_or_default(),
                StmtKind::Expr(Some(e)) => self.expr(*e, COMMA),
                _ => String::new(),
            };
        }
        if declared {
            self.condition_variable(cond);
        }
        let started = flagged.then(|| self.temporary());
        if let Some(started) = &started {
            self.line(&format!("bool {started} = false;"));
        }
        let test_inside = cond_unfolds || flagged || declared;
        let condition = match cond {
            Some(c) if !test_inside => self.condition(c),
            _ => String::new(),
        };
        let third = match step {
            Some(e) if step_unfolds.is_none() => self.expr(e, COMMA),
            _ => String::new(),
        };
        self.open_block(&format!("for ({header}; {condition}; {third})"));
        if let (Some(started), Some(e)) = (&started, step_unfolds) {
            self.open_block(&format!("if ({started})"));
            self.lowered_stmt(e);
            self.close_block();
            self.line(&format!("{started} = true;"));
        }
        if let Some(c) = cond.filter(|_| test_inside) {
            self.loop_test(c, declared);
        }
        self.loop_body(body);
        if let Some(e) = step_unfolds.filter(|_| !flagged) {
            self.lowered_stmt(e);
        }
        self.close_block();
        if block {
            self.close_block();
        }
        true
    }
}

#[cfg(test)]
mod tests;
