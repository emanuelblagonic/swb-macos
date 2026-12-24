//! Expressions (GLSL ES 3.00 §5 and §9, from `primary_expression` to
//! `expression`; <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! Precedence climbing for the binary operators (§5.1 table). An
//! assignment needs a `unary_expression` on its left: the parser reads one
//! first and decides from the next token, so `a + b = c` is a syntax error
//! at `=`, as in Chromium (measured, case `front-end`). Constructors start
//! with a type specifier (`vec4(...)`, `float[2](...)`, `S(...)`). Each new
//! node goes to the hook.

use super::Parser;
use crate::diag::{Diagnostic, Location};
use crate::pp::lexer::Punct;
use crate::token::{Keyword, Tok};
use crate::tree::{AssignOp, BinaryOp, Callee, ExprId, ExprKind, TypeSpec, UnaryOp};

/// The binary operator of a token with its precedence (1 binds least).
fn binary_op(t: Tok) -> Option<(BinaryOp, u8)> {
    let Tok::Punct(p) = t else { return None };
    Some(match p {
        Punct::OrOr => (BinaryOp::Or, 1),
        Punct::XorXor => (BinaryOp::Xor, 2),
        Punct::AndAnd => (BinaryOp::And, 3),
        Punct::Pipe => (BinaryOp::BitOr, 4),
        Punct::Caret => (BinaryOp::BitXor, 5),
        Punct::Amp => (BinaryOp::BitAnd, 6),
        Punct::EqEq => (BinaryOp::Eq, 7),
        Punct::Ne => (BinaryOp::Ne, 7),
        Punct::Lt => (BinaryOp::Lt, 8),
        Punct::Gt => (BinaryOp::Gt, 8),
        Punct::Le => (BinaryOp::Le, 8),
        Punct::Ge => (BinaryOp::Ge, 8),
        Punct::Shl => (BinaryOp::Shl, 9),
        Punct::Shr => (BinaryOp::Shr, 9),
        Punct::Plus => (BinaryOp::Add, 10),
        Punct::Minus => (BinaryOp::Sub, 10),
        Punct::Star => (BinaryOp::Mul, 11),
        Punct::Slash => (BinaryOp::Div, 11),
        Punct::Percent => (BinaryOp::Mod, 11),
        _ => return None,
    })
}

/// The assignment operator of a token.
fn assign_op(t: Tok) -> Option<AssignOp> {
    let Tok::Punct(p) = t else { return None };
    Some(match p {
        Punct::Assign => AssignOp::Assign,
        Punct::MulAssign => AssignOp::Mul,
        Punct::DivAssign => AssignOp::Div,
        Punct::ModAssign => AssignOp::Mod,
        Punct::AddAssign => AssignOp::Add,
        Punct::SubAssign => AssignOp::Sub,
        Punct::ShlAssign => AssignOp::Shl,
        Punct::ShrAssign => AssignOp::Shr,
        Punct::AndAssign => AssignOp::BitAnd,
        Punct::XorAssign => AssignOp::BitXor,
        Punct::OrAssign => AssignOp::BitOr,
        _ => return None,
    })
}

impl Parser<'_> {
    /// Adds an expression node and calls the hook.
    fn add_expr(
        &mut self,
        kind: ExprKind,
        loc: Location,
        offset: usize,
    ) -> Result<ExprId, Diagnostic> {
        let id = self.tree.add_expr(kind, loc, offset);
        self.sema.expr(&self.tree, &self.pp.names, id)?;
        Ok(id)
    }

    /// `expression`: assignments separated by commas.
    pub(super) fn expression(&mut self) -> Result<ExprId, Diagnostic> {
        self.expression_from(None)
    }

    /// `expression` whose first unary expression is already parsed.
    pub(super) fn expression_from(&mut self, first: Option<ExprId>) -> Result<ExprId, Diagnostic> {
        let mut lhs = self.assignment_from(first)?;
        while self.peek_is(Punct::Comma) {
            let t = self.bump();
            let rhs = self.assignment()?;
            lhs = self.add_expr(ExprKind::Binary(BinaryOp::Comma, lhs, rhs), t.loc, t.offset)?;
        }
        Ok(lhs)
    }

    /// `assignment_expression`.
    pub(super) fn assignment(&mut self) -> Result<ExprId, Diagnostic> {
        self.assignment_from(None)
    }

    fn assignment_from(&mut self, first: Option<ExprId>) -> Result<ExprId, Diagnostic> {
        self.enter()?;
        let unary = match first {
            Some(e) => e,
            None => self.unary()?,
        };
        let result = if let Some(op) = assign_op(self.peek()) {
            let t = self.bump();
            let rhs = self.assignment()?;
            self.add_expr(ExprKind::Assign(op, unary, rhs), t.loc, t.offset)?
        } else {
            let e = self.conditional_from(unary)?;
            if assign_op(self.peek()).is_some() {
                return Err(self.unexpected());
            }
            e
        };
        self.leave();
        Ok(result)
    }

    /// `constant_expression`: a `conditional_expression`.
    pub(super) fn constant_expression(&mut self) -> Result<ExprId, Diagnostic> {
        self.enter()?;
        let unary = self.unary()?;
        let e = self.conditional_from(unary)?;
        self.leave();
        Ok(e)
    }

    /// `conditional_expression` from its first unary expression.
    fn conditional_from(&mut self, unary: ExprId) -> Result<ExprId, Diagnostic> {
        let cond = self.binary_from(unary, 1)?;
        if !self.peek_is(Punct::Question) {
            return Ok(cond);
        }
        let t = self.bump();
        // A constant condition excludes one operand from static use
        // (Chromium, probe `link-rules`: `uniform-in-ternary-false`).
        let excluded = self.sema.begin_operand(cond, true);
        let then = self.expression();
        self.sema.end_operand(excluded);
        let then = then?;
        self.expect(Punct::Colon)?;
        let excluded = self.sema.begin_operand(cond, false);
        let otherwise = self.assignment();
        self.sema.end_operand(excluded);
        let otherwise = otherwise?;
        self.add_expr(ExprKind::Ternary(cond, then, otherwise), t.loc, t.offset)
    }

    /// Binary operators of precedence `min` and above, from a left operand.
    fn binary_from(&mut self, mut lhs: ExprId, min: u8) -> Result<ExprId, Diagnostic> {
        while let Some((op, prec)) = binary_op(self.peek()).filter(|&(_, p)| p >= min) {
            let t = self.bump();
            let mut rhs = self.unary()?;
            while binary_op(self.peek()).is_some_and(|(_, p)| p > prec) {
                rhs = self.binary_from(rhs, prec + 1)?;
            }
            lhs = self.add_expr(ExprKind::Binary(op, lhs, rhs), t.loc, t.offset)?;
        }
        Ok(lhs)
    }

    /// `unary_expression`.
    fn unary(&mut self) -> Result<ExprId, Diagnostic> {
        let op = match self.peek() {
            Tok::Punct(Punct::Inc) => UnaryOp::PreInc,
            Tok::Punct(Punct::Dec) => UnaryOp::PreDec,
            Tok::Punct(Punct::Plus) => UnaryOp::Plus,
            Tok::Punct(Punct::Minus) => UnaryOp::Minus,
            Tok::Punct(Punct::Bang) => UnaryOp::Not,
            Tok::Punct(Punct::Tilde) => UnaryOp::BitNot,
            _ => return self.postfix(),
        };
        let t = self.bump();
        self.enter()?;
        let operand = self.unary()?;
        self.leave();
        self.add_expr(ExprKind::Unary(op, operand), t.loc, t.offset)
    }

    /// `postfix_expression`.
    fn postfix(&mut self) -> Result<ExprId, Diagnostic> {
        let primary = self.primary()?;
        self.postfix_from(primary)
    }

    /// The postfix operators after a primary expression.
    pub(super) fn postfix_from(&mut self, mut e: ExprId) -> Result<ExprId, Diagnostic> {
        loop {
            e = match self.peek() {
                Tok::Punct(Punct::LBracket) => {
                    let t = self.bump();
                    let index = self.expression()?;
                    self.expect(Punct::RBracket)?;
                    self.add_expr(ExprKind::Index(e, index), t.loc, t.offset)?
                }
                Tok::Punct(Punct::Dot) => {
                    // The place of a field selection is its `.` (Chromium,
                    // probe case `uniform-block-lines`).
                    let dot = self.bump();
                    let Tok::Ident(name) = self.peek() else {
                        return Err(self.unexpected());
                    };
                    let t = self.bump();
                    if self.peek_is(Punct::LParen) {
                        if self.essl1() {
                            // Chromium's message (measured).
                            let m = "methods supported in GLSL ES 3.00 and above only";
                            return Err(Diagnostic::error(t.loc, t.offset, "", m));
                        }
                        let args = self.call_arguments()?;
                        let kind = ExprKind::Method {
                            object: e,
                            name,
                            args,
                        };
                        self.add_expr(kind, t.loc, t.offset)?
                    } else {
                        self.add_expr(ExprKind::Field(e, name), dot.loc, t.offset)?
                    }
                }
                Tok::Punct(Punct::Inc) => {
                    let t = self.bump();
                    self.add_expr(ExprKind::PostInc(e), t.loc, t.offset)?
                }
                Tok::Punct(Punct::Dec) => {
                    let t = self.bump();
                    self.add_expr(ExprKind::PostDec(e), t.loc, t.offset)?
                }
                _ => return Ok(e),
            };
        }
    }

    /// `primary_expression` and calls (`function_call`).
    fn primary(&mut self) -> Result<ExprId, Diagnostic> {
        let (loc, offset) = self.here();
        match self.peek() {
            Tok::Ident(n) if self.sema.type_name(n).is_none() => {
                self.bump();
                if self.peek_is(Punct::LParen) {
                    let args = self.call_arguments()?;
                    let kind = ExprKind::Call {
                        callee: Callee::Function(n),
                        args,
                    };
                    return self.add_expr(kind, loc, offset);
                }
                self.add_expr(ExprKind::Ident(n), loc, offset)
            }
            Tok::Ident(_) | Tok::Kw(Keyword::Type(_) | Keyword::Precision(_)) => {
                self.constructor_type = true;
                let spec = self.type_specifier(true);
                self.constructor_type = false;
                self.constructor(spec?, offset)
            }
            Tok::Int(v) => {
                self.bump();
                self.add_expr(ExprKind::Int(v as i32), loc, offset)
            }
            Tok::Uint(v) => {
                self.bump();
                self.add_expr(ExprKind::Uint(v), loc, offset)
            }
            Tok::Float(v) => {
                self.bump();
                self.add_expr(ExprKind::Float(v), loc, offset)
            }
            Tok::Bool(v) => {
                self.bump();
                self.add_expr(ExprKind::Bool(v), loc, offset)
            }
            Tok::Punct(Punct::LParen) => {
                self.bump();
                let e = self.expression()?;
                self.expect(Punct::RParen)?;
                Ok(e)
            }
            _ => Err(self.unexpected()),
        }
    }

    /// A constructor call after its type specifier; `(` must follow.
    pub(super) fn constructor(
        &mut self,
        spec: TypeSpec,
        offset: usize,
    ) -> Result<ExprId, Diagnostic> {
        if !self.peek_is(Punct::LParen) {
            return Err(self.unexpected());
        }
        let args = self.call_arguments()?;
        self.add_expr(
            ExprKind::Call {
                callee: Callee::Constructor(spec),
                args,
            },
            spec.loc,
            offset,
        )
    }

    /// `( )`, `( void )` or `( arguments )` of a call.
    fn call_arguments(&mut self) -> Result<Vec<ExprId>, Diagnostic> {
        self.expect(Punct::LParen)?;
        let mut args = Vec::new();
        if self.peek_is(Punct::RParen) {
            self.bump();
            return Ok(args);
        }
        if self.peek() == Tok::Kw(Keyword::Type(crate::tree::BasicType::Void)) {
            self.bump();
            self.expect(Punct::RParen)?;
            return Ok(args);
        }
        loop {
            args.push(self.assignment()?);
            if self.peek_is(Punct::Comma) {
                self.bump();
                continue;
            }
            self.expect(Punct::RParen)?;
            return Ok(args);
        }
    }
}
