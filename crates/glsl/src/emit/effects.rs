//! Which expressions of a shader have an effect, and which of them the
//! emitter must write as statements for Apple's compiler (ADR 0185).
//!
//! An **effect** is an assignment, `++`, `--`, or a call that has one: a
//! call of a user function that writes a global, has an `out` or `inout`
//! parameter, runs `discard` or calls a function that does; and `modf`,
//! which writes its second argument. The effects of the functions are
//! found once: one walk over each body, then one pass over the calls
//! (the checker has refused recursion, GLSL ES 3.00 §6.1.1).
//!
//! Each expression gets three facts, in one pass over the tree (the
//! operands of a node always come before it):
//!
//! - **effect**: the expression or one of its operands has an effect.
//! - **unfold**: the emitter cannot write it as one expression. Apple's
//!   compiler evaluates the right operand of `&&` and `||` always, does
//!   not evaluate the object of `.length()`, and evaluates the index in
//!   an `inout` argument twice (measured, ADR 0185). So these are written
//!   as statements when the operand that the language may skip (GLSL ES
//!   3.00 §5.9: the right operand of `&&` and `||`, the second and third
//!   of `?:`) has an effect, when the object of `.length()` has one, and
//!   when an `inout` argument has one. A `?:` without a result (GLSL ES
//!   1.00 has it for calls) is one too: Apple's compiler refuses it. And
//!   an assignment whose left side has an effect (`v[n++] = float(n)`):
//!   Apple's compiler evaluates the index after the right side, unless
//!   the right side is stable, where the order does not show. An
//!   expression with such an operand needs statements too.
//! - **stable**: its value cannot change while the shader runs and it has
//!   no effect: literals, constants, uniforms, inputs, `const` parameters,
//!   and operators, constructors and built-in functions of those. Such an
//!   operand can be written after the statements of a later operand.
//!
//! No walk uses the Rust stack, so an expression of any depth is safe.
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>

use crate::tree::{
    BasicType, BinaryOp, Callee, Condition, DeclId, DeclKind, Direction, ExprId, ExprKind, StmtId,
    StmtKind, Tree, TypeBase, UnaryOp,
};
use crate::types::{Info, Storage, Target};

/// The expression or one of its operands has an effect.
const EFFECT: u8 = 1;
/// The expression is written as statements.
const UNFOLD: u8 = 2;
/// The value cannot change and the expression has no effect.
const STABLE: u8 = 4;

/// The facts of the expressions of one shader.
pub(super) struct Effects {
    /// The facts of each expression of the tree.
    bits: Vec<u8>,
    /// The directions of the parameters of each user function of
    /// `Info::functions`.
    directions: Vec<Vec<Direction>>,
}

impl Effects {
    /// The facts of a shader. `None` when no expression needs statements:
    /// then the emitter writes the shader as it did before.
    pub(super) fn new(tree: &Tree, info: &Info) -> Option<Self> {
        let directions = directions(tree, info);
        let functions = function_effects(tree, info, &directions);
        let mut bits = Vec::with_capacity(tree.exprs.len());
        let mut any = false;
        for id in 0..tree.exprs.len() {
            let b = facts(tree, info, &directions, &functions, &bits, id);
            any |= b & UNFOLD != 0;
            bits.push(b);
        }
        any.then_some(Self { bits, directions })
    }

    fn has(&self, e: ExprId, bit: u8) -> bool {
        self.bits.get(e.index()).is_some_and(|b| b & bit != 0)
    }

    /// The expression or one of its operands has an effect.
    pub(super) fn effect(&self, e: ExprId) -> bool {
        self.has(e, EFFECT)
    }

    /// The expression is written as statements.
    pub(super) fn unfold(&self, e: ExprId) -> bool {
        self.has(e, UNFOLD)
    }

    /// The value cannot change and the expression has no effect.
    pub(super) fn stable(&self, e: ExprId) -> bool {
        self.has(e, STABLE)
    }

    /// The direction of parameter `k` of the user function `f`.
    pub(super) fn direction(&self, f: u32, k: usize) -> Direction {
        self.directions
            .get(f as usize)
            .and_then(|d| d.get(k))
            .copied()
            .unwrap_or(Direction::Default)
    }
}

/// The directions of the parameters of each user function, from its
/// definition or a prototype (`f(void)` has no parameter).
fn directions(tree: &Tree, info: &Info) -> Vec<Vec<Direction>> {
    let mut out = vec![Vec::new(); info.functions.len()];
    for f in &tree.functions {
        let Some(slot) = out.get_mut(f.info as usize) else {
            continue;
        };
        *slot = f
            .params
            .iter()
            .filter(|p| {
                !(p.name.is_none()
                    && p.array.is_none()
                    && matches!(p.spec.base, TypeBase::Basic(BasicType::Void)))
            })
            .map(|p| p.direction)
            .collect();
    }
    out
}

pub(super) fn copies_out(d: Direction) -> bool {
    matches!(d, Direction::Out | Direction::InOut)
}

/// True if every index of the place `e` (a name, a member or an element)
/// is stable: the place is the same one after any other statement.
pub(super) fn fixed_place(tree: &Tree, mut e: ExprId, stable: impl Fn(ExprId) -> bool) -> bool {
    loop {
        e = match &tree.expr(e).kind {
            ExprKind::Index(object, index) if stable(*index) => *object,
            ExprKind::Index(..) => return false,
            ExprKind::Field(object, _) => *object,
            _ => return true,
        };
    }
}

/// Whether each user function has an effect that its caller can see
/// without the arguments: a write of a global, `discard`, or a call of a
/// function that has one. A function without a definition counts as one
/// that has.
fn function_effects(tree: &Tree, info: &Info, directions: &[Vec<Direction>]) -> Vec<bool> {
    let n = info.functions.len();
    let mut effect = vec![true; n];
    let mut callers: Vec<Vec<usize>> = vec![Vec::new(); n];
    for f in &tree.functions {
        let (Some(body), me) = (f.body, f.info as usize) else {
            continue;
        };
        if me >= n {
            continue;
        }
        let mut scan = Scan {
            tree,
            info,
            directions,
            direct: false,
            callees: Vec::new(),
        };
        scan.body(body);
        effect[me] = scan.direct;
        for callee in scan.callees {
            if let Some(list) = callers.get_mut(callee as usize) {
                list.push(me);
            }
        }
    }
    let mut work: Vec<usize> = (0..n).filter(|&f| effect[f]).collect();
    while let Some(f) = work.pop() {
        for &caller in &callers[f] {
            if !effect[caller] {
                effect[caller] = true;
                work.push(caller);
            }
        }
    }
    effect
}

/// The walk over one function body.
struct Scan<'a> {
    tree: &'a Tree,
    info: &'a Info,
    directions: &'a [Vec<Direction>],
    /// The body writes a global or runs `discard`.
    direct: bool,
    /// The user functions that the body calls.
    callees: Vec<u32>,
}

impl Scan<'_> {
    fn body(&mut self, body: StmtId) {
        let tree = self.tree;
        let mut stmts = vec![body];
        let mut exprs: Vec<ExprId> = Vec::new();
        while let Some(s) = stmts.pop() {
            match &tree.stmt(s).kind {
                StmtKind::Block { stmts: list, .. } => stmts.extend(list),
                StmtKind::Decl(d) => self.decl(*d, &mut exprs),
                StmtKind::Expr(e) | StmtKind::Return(e) => exprs.extend(e),
                StmtKind::If {
                    cond,
                    then,
                    otherwise,
                } => {
                    exprs.push(*cond);
                    stmts.push(*then);
                    stmts.extend(otherwise);
                }
                StmtKind::Switch { selector, body } => {
                    exprs.push(*selector);
                    stmts.extend(body);
                }
                StmtKind::While { cond, body } => {
                    self.condition(*cond, &mut exprs);
                    stmts.push(*body);
                }
                StmtKind::DoWhile { body, cond } => {
                    exprs.push(*cond);
                    stmts.push(*body);
                }
                StmtKind::For {
                    init,
                    cond,
                    step,
                    body,
                } => {
                    stmts.extend([*init, *body]);
                    if let Some(c) = cond {
                        self.condition(*c, &mut exprs);
                    }
                    exprs.extend(step);
                }
                StmtKind::Discard => self.direct = true,
                // A label is a constant expression.
                StmtKind::Case(_) | StmtKind::Continue | StmtKind::Break => {}
            }
            while let Some(e) = exprs.pop() {
                self.expr(e, &mut exprs);
            }
            if self.direct {
                return;
            }
        }
    }

    fn condition(&self, c: Condition, exprs: &mut Vec<ExprId>) {
        match c {
            Condition::Expr(e) => exprs.push(e),
            Condition::Decl(d) => self.decl(d, exprs),
        }
    }

    /// The initializers of a declaration (array sizes are constant
    /// expressions).
    fn decl(&self, d: DeclId, exprs: &mut Vec<ExprId>) {
        if let DeclKind::Variables { vars, .. } = &self.tree.decl(d).kind {
            exprs.extend(vars.iter().filter_map(|x| x.init));
        }
    }

    /// One expression: its writes and calls; its operands go to `exprs`.
    fn expr(&mut self, e: ExprId, exprs: &mut Vec<ExprId>) {
        match &self.tree.expr(e).kind {
            ExprKind::Assign(_, l, _) => self.write(*l),
            ExprKind::Unary(UnaryOp::PreInc | UnaryOp::PreDec, a)
            | ExprKind::PostInc(a)
            | ExprKind::PostDec(a) => self.write(*a),
            ExprKind::Call {
                callee: Callee::Function(_),
                args,
            } => match self.info.exprs.get(e.index()).and_then(|t| t.target) {
                Some(Target::Function(f)) => {
                    self.callees.push(f);
                    let directions = self.directions.get(f as usize);
                    for (k, &a) in args.iter().enumerate() {
                        let d = directions.and_then(|d| d.get(k)).copied();
                        if d.is_some_and(copies_out) {
                            self.write(a);
                        }
                    }
                }
                Some(Target::Builtin(name)) => {
                    if let Some(&a) = args.get(1).filter(|_| name == "modf") {
                        self.write(a);
                    }
                }
                // A call that the checks did not resolve: anything.
                _ => self.direct = true,
            },
            _ => {}
        }
        operands(&self.tree.expr(e).kind, exprs);
    }

    /// A write to the place `l`: an effect when its variable is a global.
    /// (A write to an `out` parameter is the caller's effect: every call
    /// with such a parameter has one.)
    fn write(&mut self, mut l: ExprId) {
        loop {
            match &self.tree.expr(l).kind {
                ExprKind::Field(a, _) | ExprKind::Index(a, _) => l = *a,
                ExprKind::Ident(_) => break,
                // No place (never in a checked shader).
                _ => {
                    self.direct = true;
                    return;
                }
            }
        }
        let variable = match self.info.exprs.get(l.index()).and_then(|t| t.target) {
            Some(Target::Variable(v)) => self.info.variables.get(v as usize),
            _ => None,
        };
        if variable.is_none_or(|v| v.global) {
            self.direct = true;
        }
    }
}

/// Pushes the operands of an expression.
pub(super) fn operands(kind: &ExprKind, out: &mut Vec<ExprId>) {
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
        ExprKind::Call { args, .. } => out.extend(args.iter().copied()),
        ExprKind::Method { object, args, .. } => {
            out.push(*object);
            out.extend(args.iter().copied());
        }
    }
}

/// The facts of expression `id`; `bits` has those of the expressions
/// before it, which include its operands.
fn facts(
    tree: &Tree,
    info: &Info,
    directions: &[Vec<Direction>],
    functions: &[bool],
    bits: &[u8],
    id: usize,
) -> u8 {
    let of = |e: &ExprId| bits.get(e.index()).copied().unwrap_or(EFFECT);
    let effect = |e: &ExprId| of(e) & EFFECT != 0;
    // The facts of an operator of `list`: an effect or statements when an
    // operand has them, stable when all are.
    let join = |list: &[ExprId]| {
        let any = list.iter().fold(0, |b, e| b | of(e)) & (EFFECT | UNFOLD);
        let all = list.iter().fold(STABLE, |b, e| b & of(e));
        any | if any & EFFECT == 0 { all } else { 0 }
    };
    let ty = info.exprs.get(id);
    // A constant expression is no exception: `.length()` is one whatever
    // its object does, and the rules below give every other one as stable.
    match &tree.exprs[id].kind {
        ExprKind::Ident(_) => match ty.and_then(|t| t.target) {
            Some(Target::Variable(v)) => {
                let storage = info.variables.get(v as usize).map(|v| v.storage);
                let fixed = matches!(
                    storage,
                    Some(
                        Storage::Const
                            | Storage::Uniform
                            | Storage::In
                            | Storage::Block
                            | Storage::Param { is_const: true, .. }
                    )
                );
                if fixed { STABLE } else { 0 }
            }
            _ => 0,
        },
        ExprKind::Int(_) | ExprKind::Uint(_) | ExprKind::Float(_) | ExprKind::Bool(_) => STABLE,
        ExprKind::Unary(UnaryOp::PreInc | UnaryOp::PreDec, a)
        | ExprKind::PostInc(a)
        | ExprKind::PostDec(a) => EFFECT | (of(a) & UNFOLD),
        ExprKind::Unary(_, a) | ExprKind::Field(a, _) => of(a),
        ExprKind::Binary(BinaryOp::And | BinaryOp::Or, a, b) => {
            join(&[*a, *b]) | if effect(b) { UNFOLD } else { 0 }
        }
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => join(&[*a, *b]),
        ExprKind::Assign(_, l, r) => {
            // Apple's compiler evaluates an index of the left side after
            // the right side: `v[n++] = float(n)` read the old `n`.
            let order = effect(l) && of(r) & STABLE == 0;
            EFFECT | ((of(l) | of(r)) & UNFOLD) | if order { UNFOLD } else { 0 }
        }
        ExprKind::Ternary(c, a, b) => {
            // Apple's compiler refuses a `?:` without a result ("void not
            // allowed except as return type"), which GLSL ES 1.00 has.
            let void = ty.is_some_and(|t| t.ty.is_void());
            let statements = effect(a) || effect(b) || void;
            join(&[*c, *a, *b]) | if statements { UNFOLD } else { 0 }
        }
        ExprKind::Call {
            callee: Callee::Constructor(_),
            args,
        } => join(args),
        ExprKind::Call {
            callee: Callee::Function(_),
            args,
        } => match ty.and_then(|t| t.target) {
            Some(Target::Function(f)) => {
                let direction = |k: usize| directions.get(f as usize).and_then(|d| d.get(k));
                let mut b = join(args) & UNFOLD | EFFECT;
                let own = functions.get(f as usize).copied().unwrap_or(true)
                    || (0..args.len()).any(|k| direction(k).copied().is_some_and(copies_out));
                if !own && !args.iter().any(effect) {
                    b &= !EFFECT;
                }
                // Apple's compiler evaluates the place of an `out` or `inout`
                // argument after the other arguments and after the body, and
                // copies the values back one after the other. So an index
                // changes with a global that the body writes, with an effect
                // of another argument, and with the copy to another one.
                let writes = functions.get(f as usize).copied().unwrap_or(true);
                let out = |k: usize| direction(k).copied().is_some_and(copies_out);
                let stable = |e: ExprId| of(&e) & STABLE != 0;
                let late = |(k, a): (usize, &ExprId)| {
                    let changes = || {
                        let mut others = args.iter().enumerate().filter(|(i, _)| *i != k);
                        writes || others.any(|(i, other)| effect(other) || out(i))
                    };
                    out(k) && (effect(a) || !fixed_place(tree, *a, stable) && changes())
                };
                if args.iter().enumerate().any(late) {
                    b |= UNFOLD;
                }
                b
            }
            Some(Target::Builtin("modf")) => join(args) & UNFOLD | EFFECT,
            Some(Target::Builtin(_)) => join(args),
            _ => join(args) & UNFOLD | EFFECT,
        },
        ExprKind::Method { object, .. } => {
            if effect(object) {
                EFFECT | UNFOLD
            } else {
                STABLE
            }
        }
    }
}
