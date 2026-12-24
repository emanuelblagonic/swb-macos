//! Statements (GLSL ES 3.00 §6 and §9, from `statement` to
//! `compound_statement`; <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! Scopes follow §4.2.2 and the grammar's `_with_scope` and
//! `_no_new_scope` rules: a block opens a scope; a function body shares
//! the scope of its parameters; `for` and `while` open one scope for their
//! condition and body; the branches of `if` and the body of `do` each get
//! one. Each statement goes to the hook.

use super::{Declaration, Parser, Place};
use crate::diag::{Diagnostic, Location};
use crate::pp::lexer::Punct;
use crate::sema::At;
use crate::token::{Keyword, Tok};
use crate::tree::{Condition, DeclKind, FullType, Qualifiers, StmtId, StmtKind, VarDecl};

impl Parser<'_> {
    /// Adds a statement and calls the hook.
    fn add_stmt(
        &mut self,
        kind: StmtKind,
        loc: Location,
        offset: usize,
    ) -> Result<StmtId, Diagnostic> {
        let id = self.tree.add_stmt(kind, loc, offset);
        self.sema.stmt(&self.tree, id)?;
        Ok(id)
    }

    /// The place of the next token.
    fn place(&mut self) -> At {
        let (loc, offset) = self.here();
        At { loc, offset }
    }

    /// `statement`.
    fn statement(&mut self) -> Result<StmtId, Diagnostic> {
        self.enter()?;
        self.sema.enter_statement();
        let s = self.statement_inner()?;
        self.sema.leave_statement();
        self.leave();
        Ok(s)
    }

    fn statement_inner(&mut self) -> Result<StmtId, Diagnostic> {
        let (loc, offset) = self.here();
        let kind = match self.peek() {
            Tok::Punct(Punct::LBrace) => return self.compound(true),
            Tok::Punct(Punct::Semicolon) => {
                self.bump();
                StmtKind::Expr(None)
            }
            Tok::Kw(Keyword::If) => return self.if_statement(),
            Tok::Kw(Keyword::Switch) => return self.switch_statement(),
            Tok::Kw(Keyword::While) => return self.while_statement(),
            Tok::Kw(Keyword::Do) => return self.do_statement(),
            Tok::Kw(Keyword::For) => return self.for_statement(),
            Tok::Kw(Keyword::Case) => {
                self.bump();
                let e = self.expression()?;
                self.expect(Punct::Colon)?;
                StmtKind::Case(Some(e))
            }
            Tok::Kw(Keyword::Default) => {
                self.bump();
                self.expect(Punct::Colon)?;
                StmtKind::Case(None)
            }
            Tok::Kw(k @ (Keyword::Continue | Keyword::Break | Keyword::Discard)) => {
                self.bump();
                self.expect(Punct::Semicolon)?;
                match k {
                    Keyword::Continue => StmtKind::Continue,
                    Keyword::Break => StmtKind::Break,
                    _ => StmtKind::Discard,
                }
            }
            Tok::Kw(Keyword::Return) => {
                self.bump();
                let value = if self.peek_is(Punct::Semicolon) {
                    None
                } else {
                    Some(self.expression()?)
                };
                self.expect(Punct::Semicolon)?;
                StmtKind::Return(value)
            }
            _ => return self.simple_statement(),
        };
        self.add_stmt(kind, loc, offset)
    }

    /// A declaration statement or an expression statement.
    fn simple_statement(&mut self) -> Result<StmtId, Diagnostic> {
        let (loc, offset) = self.here();
        let kind = if self.starts_declaration() {
            StmtKind::Decl(self.local_declaration()?)
        } else if self.starts_type() {
            let spec = self.type_specifier(true)?;
            if self.peek_is(Punct::LParen) {
                let call = self.constructor(spec, offset)?;
                let call = self.postfix_from(call)?;
                let e = self.expression_from(Some(call))?;
                self.expect(Punct::Semicolon)?;
                StmtKind::Expr(Some(e))
            } else {
                let ty = FullType {
                    qualifiers: Qualifiers::default(),
                    spec,
                };
                match self.declaration_after_type(ty, Place::Local, loc, offset)? {
                    Declaration::Decl(d) => StmtKind::Decl(d),
                    Declaration::Function(_) => return Err(self.unexpected()),
                }
            }
        } else {
            let e = self.expression()?;
            self.expect(Punct::Semicolon)?;
            StmtKind::Expr(Some(e))
        };
        self.add_stmt(kind, loc, offset)
    }

    /// A declaration inside a function.
    fn local_declaration(&mut self) -> Result<crate::tree::DeclId, Diagnostic> {
        match self.declaration(Place::Local)? {
            Declaration::Decl(d) => Ok(d),
            Declaration::Function(_) => Err(self.unexpected()),
        }
    }

    /// `{ statements }`; `scope` false for `compound_statement_no_new_scope`.
    pub(super) fn compound(&mut self, scope: bool) -> Result<StmtId, Diagnostic> {
        let open = self.expect(Punct::LBrace)?;
        if scope {
            self.sema.push_scope();
        }
        let mut stmts = Vec::new();
        while !self.peek_is(Punct::RBrace) {
            stmts.push(self.statement()?);
        }
        self.bump();
        if scope {
            self.sema.pop_scope();
        }
        self.add_stmt(StmtKind::Block { stmts, scope }, open.loc, open.offset)
    }

    /// `statement_with_scope`: the statement gets a scope of its own.
    fn scoped_statement(&mut self) -> Result<StmtId, Diagnostic> {
        self.sema.push_scope();
        let s = self.statement_no_new_scope()?;
        self.sema.pop_scope();
        Ok(s)
    }

    /// `statement_no_new_scope`: a block here does not open a scope.
    fn statement_no_new_scope(&mut self) -> Result<StmtId, Diagnostic> {
        if !self.peek_is(Punct::LBrace) {
            return self.statement();
        }
        self.enter()?;
        let s = self.compound(false)?;
        self.leave();
        Ok(s)
    }

    fn if_statement(&mut self) -> Result<StmtId, Diagnostic> {
        let t = self.bump();
        self.expect(Punct::LParen)?;
        let cond = self.expression()?;
        self.expect(Punct::RParen)?;
        self.sema.begin_branch(&self.tree, cond, true)?;
        let then = self.scoped_statement()?;
        self.sema.end_branch();
        let otherwise = if self.peek() == Tok::Kw(Keyword::Else) {
            self.bump();
            self.sema.begin_branch(&self.tree, cond, false)?;
            let s = self.scoped_statement()?;
            self.sema.end_branch();
            Some(s)
        } else {
            None
        };
        self.add_stmt(
            StmtKind::If {
                cond,
                then,
                otherwise,
            },
            t.loc,
            t.offset,
        )
    }

    fn switch_statement(&mut self) -> Result<StmtId, Diagnostic> {
        let t = self.bump();
        self.expect(Punct::LParen)?;
        let selector = self.expression()?;
        self.expect(Punct::RParen)?;
        self.expect(Punct::LBrace)?;
        self.sema.begin_switch(&self.tree, selector)?;
        self.sema.push_scope();
        let mut body = Vec::new();
        while !self.peek_is(Punct::RBrace) {
            body.push(self.statement()?);
        }
        self.bump();
        self.sema.pop_scope();
        self.sema.end_switch(&self.tree, &body, t.loc, t.offset)?;
        self.add_stmt(StmtKind::Switch { selector, body }, t.loc, t.offset)
    }

    fn while_statement(&mut self) -> Result<StmtId, Diagnostic> {
        let t = self.bump();
        self.sema.essl1_loop_not_allowed("while", t.loc, t.offset)?;
        self.expect(Punct::LParen)?;
        self.sema.push_scope();
        let cond = self.condition()?;
        self.expect(Punct::RParen)?;
        self.sema.enter_loop(&self.tree, Some(cond))?;
        let body = self.statement_no_new_scope()?;
        self.sema.leave_loop();
        self.sema.pop_scope();
        self.add_stmt(StmtKind::While { cond, body }, t.loc, t.offset)
    }

    fn do_statement(&mut self) -> Result<StmtId, Diagnostic> {
        let t = self.bump();
        self.sema.essl1_loop_not_allowed("do", t.loc, t.offset)?;
        self.sema.enter_loop(&self.tree, None)?;
        let body = self.scoped_statement()?;
        self.sema.leave_loop();
        if self.peek() != Tok::Kw(Keyword::While) {
            return Err(self.unexpected());
        }
        self.bump();
        self.expect(Punct::LParen)?;
        let cond = self.expression()?;
        self.expect(Punct::RParen)?;
        self.expect(Punct::Semicolon)?;
        self.add_stmt(StmtKind::DoWhile { body, cond }, t.loc, t.offset)
    }

    fn for_statement(&mut self) -> Result<StmtId, Diagnostic> {
        let t = self.bump();
        self.expect(Punct::LParen)?;
        self.sema.push_scope();
        let init = self.simple_statement_or_empty()?;
        let index = self.sema.essl1_for_init(&self.tree, &self.pp.names, init)?;
        let cond_at = self.place();
        let cond = if self.peek_is(Punct::Semicolon) {
            None
        } else {
            Some(self.condition()?)
        };
        let semicolon = self.place();
        self.sema
            .essl1_for_condition(&self.tree, cond, cond_at, index)?;
        self.expect(Punct::Semicolon)?;
        let step_at = self.place();
        let step = if self.peek_is(Punct::RParen) {
            None
        } else {
            Some(self.expression()?)
        };
        self.sema
            .essl1_for_step(&self.tree, step, step_at, semicolon, index)?;
        self.expect(Punct::RParen)?;
        self.sema.enter_loop(&self.tree, cond)?;
        let body = self.statement_no_new_scope()?;
        self.sema.leave_loop();
        self.sema.essl1_leave_for();
        self.sema.pop_scope();
        self.add_stmt(
            StmtKind::For {
                init,
                cond,
                step,
                body,
            },
            t.loc,
            t.offset,
        )
    }

    /// `for_init_statement`: an expression statement (maybe empty) or a
    /// declaration.
    fn simple_statement_or_empty(&mut self) -> Result<StmtId, Diagnostic> {
        if self.peek_is(Punct::Semicolon) {
            let t = self.bump();
            return self.add_stmt(StmtKind::Expr(None), t.loc, t.offset);
        }
        self.simple_statement()
    }

    /// `condition`: an expression, or `type name = initializer`.
    fn condition(&mut self) -> Result<Condition, Diagnostic> {
        let (loc, offset) = self.here();
        let qualified = self.starts_declaration();
        if !qualified && !self.starts_type() {
            return self.expression().map(Condition::Expr);
        }
        let (qualifiers, _) = self.qualifiers()?;
        let spec = self.type_specifier(true)?;
        if !qualified && self.peek_is(Punct::LParen) {
            let call = self.constructor(spec, offset)?;
            let call = self.postfix_from(call)?;
            return self.expression_from(Some(call)).map(Condition::Expr);
        }
        let name = self.expect_name()?;
        self.check_name(name)?;
        let ty = FullType { qualifiers, spec };
        let dt = self
            .sema
            .begin_variables(&self.tree, &self.pp.names, &ty, loc, offset)?;
        self.expect(Punct::Assign)?;
        let init = self.assignment()?;
        let mut var = VarDecl {
            name: name.name,
            array: None,
            init: Some(init),
            loc: name.loc,
            offset: name.offset,
            var: 0,
        };
        var.var = self
            .sema
            .declare_variable(&self.tree, &self.pp.names, &dt, &var)?;
        let d = self.add_decl(
            DeclKind::Variables {
                ty,
                vars: vec![var],
            },
            loc,
            offset,
        )?;
        Ok(Condition::Decl(d))
    }
}
