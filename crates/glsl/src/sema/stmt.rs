//! Statements (GLSL ES 3.00 §6;
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! The parser tells the checks when it enters a loop, a `switch` body or a
//! branch of `if`, so that `break`, `continue` and the labels are checked
//! where they are, and the uses inside a branch that a constant condition
//! excludes do not count as static uses (ADR 0061 section 4).

use super::{Ctx, Sema, SwitchState, error};
use crate::Stage;
use crate::diag::Diagnostic;
use crate::names::Names;
use crate::tree::{Condition, DeclKind, ExprId, StmtId, StmtKind, Tree};
use crate::types::{Scalar, Type};

impl Sema<'_> {
    // ----- Nesting -----

    /// The parser enters a statement.
    pub(crate) fn enter_statement(&mut self) {
        self.stmt_depth += 1;
    }

    /// The parser leaves a statement.
    pub(crate) fn leave_statement(&mut self) {
        self.stmt_depth = self.stmt_depth.saturating_sub(1);
    }

    /// A condition must be a scalar Boolean (GLSL §6.2, §6.3).
    fn check_condition(&self, tree: &Tree, cond: ExprId) -> Result<(), Diagnostic> {
        if self.info(cond).ty != Type::BOOL {
            let e = tree.expr(cond);
            return Err(error(e.loc, e.offset, "", "boolean expression expected"));
        }
        Ok(())
    }

    /// The parser starts a branch of `if`: `then` for the first one.
    pub(crate) fn begin_branch(
        &mut self,
        tree: &Tree,
        cond: ExprId,
        then: bool,
    ) -> Result<(), Diagnostic> {
        if then {
            self.check_condition(tree, cond)?;
        }
        let excluded = self
            .value_of(cond)
            .and_then(|v| v.first().copied())
            .is_some_and(|v| v.truth() != then);
        if excluded {
            self.dead += 1;
        }
        self.ctx.push(Ctx::Branch { dead: excluded });
        Ok(())
    }

    /// The parser starts an operand of `?:`: the second (`then`) or the
    /// third. Returns whether a constant condition excludes it; such an
    /// operand's uses are not static uses.
    pub(crate) fn begin_operand(&mut self, cond: ExprId, then: bool) -> bool {
        let excluded = self
            .value_of(cond)
            .and_then(|v| v.first().copied())
            .is_some_and(|v| v.truth() != then);
        if excluded {
            self.dead += 1;
        }
        excluded
    }

    /// The parser ends an operand of `?:`.
    pub(crate) fn end_operand(&mut self, excluded: bool) {
        if excluded {
            self.dead = self.dead.saturating_sub(1);
        }
    }

    /// The parser ends a branch of `if`.
    pub(crate) fn end_branch(&mut self) {
        if let Some(Ctx::Branch { dead: true }) = self.ctx.pop() {
            self.dead = self.dead.saturating_sub(1);
        }
    }

    /// The parser enters the body of a loop, after its condition.
    pub(crate) fn enter_loop(
        &mut self,
        tree: &Tree,
        cond: Option<Condition>,
    ) -> Result<(), Diagnostic> {
        match cond {
            Some(Condition::Expr(e)) => self.check_condition(tree, e)?,
            Some(Condition::Decl(d)) => {
                if let DeclKind::Variables { vars, .. } = &tree.decl(d).kind
                    && let Some(init) = vars.first().and_then(|v| v.init)
                {
                    self.check_condition(tree, init)?;
                }
            }
            None => {}
        }
        self.ctx.push(Ctx::Loop);
        Ok(())
    }

    /// The parser leaves the body of a loop.
    pub(crate) fn leave_loop(&mut self) {
        self.ctx.pop();
    }

    /// The parser starts the body of a `switch` (GLSL §6.2): the selector
    /// is a scalar integer.
    pub(crate) fn begin_switch(&mut self, tree: &Tree, selector: ExprId) -> Result<(), Diagnostic> {
        let ty = self.info(selector).ty;
        if !matches!(ty.as_scalar(), Some(Scalar::Int | Scalar::Uint)) {
            let e = tree.expr(selector);
            return Err(error(
                e.loc,
                e.offset,
                "switch",
                "init-expression in a switch statement must be a scalar integer",
            ));
        }
        self.ctx.push(Ctx::Switch(SwitchState {
            selector: ty,
            depth: self.stmt_depth + 1,
            labels: Vec::new(),
            default: false,
        }));
        Ok(())
    }

    /// The `switch` body ends: no statement before the first label (the
    /// error at that statement), and a statement after the last label (the
    /// error at `switch`, `loc` and `offset`). GLSL §6.2; Chromium's
    /// messages, token and places (probe `semantics`).
    pub(crate) fn end_switch(
        &mut self,
        tree: &Tree,
        body: &[StmtId],
        loc: crate::diag::Location,
        offset: usize,
    ) -> Result<(), Diagnostic> {
        self.ctx.pop();
        let fail = |m: &str| Err(error(loc, offset, "switch", m));
        if let Some(s) = body.first().map(|&s| tree.stmt(s))
            && !matches!(s.kind, StmtKind::Case(_))
        {
            return Err(error(
                s.loc,
                s.offset,
                "switch",
                "statement before the first label",
            ));
        }
        if body
            .last()
            .is_some_and(|&s| matches!(tree.stmt(s).kind, StmtKind::Case(_)))
        {
            return fail(
                "no statement between the last case label and the end of the switch statement",
            );
        }
        Ok(())
    }

    // ----- Statements -----

    /// A statement is complete.
    pub(crate) fn stmt(&mut self, tree: &Tree, id: StmtId) -> Result<(), Diagnostic> {
        let s = tree.stmt(id);
        let fail = |token: &str, m: &str| Err(error(s.loc, s.offset, token, m));
        match &s.kind {
            StmtKind::Case(label) => self.case_label(tree, s, *label),
            StmtKind::Break => {
                if self
                    .ctx
                    .iter()
                    .any(|c| matches!(c, Ctx::Loop | Ctx::Switch(_)))
                {
                    Ok(())
                } else {
                    fail(
                        "",
                        "break statement only allowed in loops and switch statements",
                    )
                }
            }
            StmtKind::Continue => {
                if self.ctx.iter().any(|c| matches!(c, Ctx::Loop)) {
                    Ok(())
                } else {
                    fail("", "continue statement only allowed in loops")
                }
            }
            StmtKind::Discard => {
                if self.stage == Stage::Fragment {
                    Ok(())
                } else {
                    fail("discard", "discard supported in fragment shaders only")
                }
            }
            StmtKind::Return(value) => self.return_statement(s, *value),
            StmtKind::DoWhile { cond, .. } => self.check_condition(tree, *cond),
            // Chromium's message (probe case `uniform-block-compile`).
            StmtKind::Expr(Some(e)) | StmtKind::For { step: Some(e), .. } => Self::no_blocks(
                &[self.info(*e).ty],
                s.loc,
                s.offset,
                "",
                "expression statement is not allowed for interface blocks",
            ),
            _ => Ok(()),
        }
    }

    fn case_label(
        &mut self,
        tree: &Tree,
        s: &crate::tree::Stmt,
        label: Option<ExprId>,
    ) -> Result<(), Diagnostic> {
        let token = if label.is_some() { "case" } else { "default" };
        let depth = self.stmt_depth;
        let value = label.map(|l| (self.info(l), tree.expr(l)));
        let Some(Ctx::Switch(state)) = self.ctx.last_mut() else {
            // Chromium's message (Khronos `switch-case`).
            return Err(error(
                s.loc,
                s.offset,
                token,
                "case and default labels need to be inside switch statements",
            ));
        };
        if state.depth != depth {
            return Err(error(
                s.loc,
                s.offset,
                token,
                "case and default labels need to be inside switch statements",
            ));
        }
        let Some((info, e)) = value else {
            if std::mem::replace(&mut state.default, true) {
                return Err(error(s.loc, s.offset, token, "duplicate default label"));
            }
            return Ok(());
        };
        let Some(v) = info.value.as_ref().and_then(|v| v.first().copied()) else {
            return Err(error(
                e.loc,
                e.offset,
                token,
                "case label must be a constant integer expression",
            ));
        };
        if info.ty != state.selector {
            return Err(error(
                e.loc,
                e.offset,
                token,
                "case label type does not match switch init-expression type",
            ));
        }
        let k = v.as_i64();
        if state.labels.contains(&k) {
            return Err(error(e.loc, e.offset, token, "duplicate case label"));
        }
        state.labels.push(k);
        Ok(())
    }

    fn return_statement(
        &mut self,
        s: &crate::tree::Stmt,
        value: Option<ExprId>,
    ) -> Result<(), Diagnostic> {
        let Some(f) = self.current else {
            return Ok(());
        };
        self.returns = true;
        let ret = self.fns[f as usize].public.ret;
        let fail = |m: String| Err(error(s.loc, s.offset, "return", m));
        match value {
            None if !ret.is_void() => fail("non-void function must return a value".into()),
            Some(_) if ret.is_void() => fail("void function cannot return a value".into()),
            Some(v) => {
                let info = self.info(v);
                if info.ty != ret {
                    // Chromium's message (probe `semantics`).
                    return fail("function return is not matching type:".into());
                }
                Ok(())
            }
            None => Ok(()),
        }
    }

    // ----- Functions -----

    /// The start of a function definition: counts it against the limit.
    pub(crate) fn begin_definition(
        &mut self,
        names: &Names,
        d: super::Declared,
    ) -> Result<(), Diagnostic> {
        self.definitions += 1;
        self.returns = false;
        if self.definitions > self.limits.functions {
            let message = format!("more than {} functions", self.limits.functions);
            return Err(error(d.loc, d.offset, names.text(d.name), message));
        }
        Ok(())
    }

    /// The body of a function definition is complete. A function with a
    /// return type has a `return` statement, also one that is never
    /// reached (Chrome's message, measured in both versions of the
    /// language).
    pub(crate) fn end_definition(
        &mut self,
        names: &Names,
        d: super::Declared,
    ) -> Result<(), Diagnostic> {
        let returns_value = self
            .current
            .is_some_and(|f| !self.fns[f as usize].public.ret.is_void());
        if returns_value && !self.returns {
            let m = "Function does not return a value";
            return Err(error(d.loc, d.offset, names.text(d.name), m));
        }
        Ok(())
    }

    /// A function prototype or definition is complete.
    pub(crate) fn function_done(&mut self) {
        self.current = None;
        self.ctx.clear();
        self.dead = 0;
    }
}
