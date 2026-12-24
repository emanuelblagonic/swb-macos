//! The expressions of `#if`, `#elif` and `#line` (GLSL ES 3.00 §3.5,
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! Integer constants and the operators of the §3.5 table in 32-bit
//! arithmetic that wraps. `&&` and `||` evaluate their second operand only
//! when it decides the result; an operand that is not evaluated may hold
//! undefined names and divisions by zero. `defined` is resolved before (the
//! tokens here are macro-expanded). The messages copy Chromium's (measured,
//! case `front-end`).

use super::lexer::{PpKind, PpToken, Punct};
use crate::diag::Diagnostic;
use crate::names::Names;
use crate::token::{Number, parse_integer};

/// A parser over the macro-expanded tokens of one directive line. The last
/// token is the line's end (newline or end of source), so the list is never
/// empty.
pub(super) struct ExprParser<'t> {
    toks: &'t [PpToken],
    pos: usize,
    depth: usize,
    max_depth: usize,
    names: &'t Names,
}

/// Chromium's message for a token that cannot follow (measured).
const UNEXPECTED: &str = "unexpected token after conditional expression";

impl<'t> ExprParser<'t> {
    pub(super) fn new(toks: &'t [PpToken], names: &'t Names, max_depth: usize) -> Self {
        Self {
            toks,
            pos: 0,
            depth: 0,
            max_depth,
            names,
        }
    }

    fn peek(&self) -> PpToken {
        let last = self.toks.len().saturating_sub(1);
        *self
            .toks
            .get(self.pos.min(last))
            .expect("a directive line has an end token")
    }

    /// The next token is the end of the line.
    pub(super) fn at_end(&self) -> bool {
        matches!(self.peek().kind, PpKind::Newline | PpKind::Eof)
    }

    /// The token at the cursor, for errors.
    pub(super) fn current(&self) -> PpToken {
        self.peek()
    }

    /// Parses and evaluates one expression.
    pub(super) fn expression(&mut self) -> Result<i32, Diagnostic> {
        self.binary(1, true)
    }

    /// The binding strength of a binary operator (§3.5 table: 1 is `||`).
    fn precedence(p: Punct) -> Option<u8> {
        Some(match p {
            Punct::OrOr => 1,
            Punct::AndAnd => 2,
            Punct::Pipe => 3,
            Punct::Caret => 4,
            Punct::Amp => 5,
            Punct::EqEq | Punct::Ne => 6,
            Punct::Lt | Punct::Gt | Punct::Le | Punct::Ge => 7,
            Punct::Shl | Punct::Shr => 8,
            Punct::Plus | Punct::Minus => 9,
            Punct::Star | Punct::Slash | Punct::Percent => 10,
            _ => return None,
        })
    }

    fn binary(&mut self, min: u8, eval: bool) -> Result<i32, Diagnostic> {
        let mut lhs = self.unary(eval)?;
        loop {
            let t = self.peek();
            let PpKind::Punct(op) = t.kind else {
                return Ok(lhs);
            };
            let Some(prec) = Self::precedence(op).filter(|&p| p >= min) else {
                return Ok(lhs);
            };
            self.pos += 1;
            let eval_rhs = match op {
                Punct::AndAnd => eval && lhs != 0,
                Punct::OrOr => eval && lhs == 0,
                _ => eval,
            };
            let rhs = self.binary(prec + 1, eval_rhs)?;
            lhs = if eval {
                Self::apply(op, lhs, rhs, &t)?
            } else {
                0
            };
        }
    }

    fn apply(op: Punct, l: i32, r: i32, t: &PpToken) -> Result<i32, Diagnostic> {
        let b = |v: bool| i32::from(v);
        Ok(match op {
            Punct::OrOr => b(l != 0 || r != 0),
            Punct::AndAnd => b(l != 0 && r != 0),
            Punct::Pipe => l | r,
            Punct::Caret => l ^ r,
            Punct::Amp => l & r,
            Punct::EqEq => b(l == r),
            Punct::Ne => b(l != r),
            Punct::Lt => b(l < r),
            Punct::Gt => b(l > r),
            Punct::Le => b(l <= r),
            Punct::Ge => b(l >= r),
            Punct::Shl => l.wrapping_shl(r as u32),
            Punct::Shr => l.wrapping_shr(r as u32),
            Punct::Plus => l.wrapping_add(r),
            Punct::Minus => l.wrapping_sub(r),
            Punct::Star => l.wrapping_mul(r),
            Punct::Slash | Punct::Percent if r == 0 => {
                let text = format!("{l} {} {r}", op.text());
                return Err(error_at(t, &text, "division by zero"));
            }
            Punct::Slash => l.wrapping_div(r),
            Punct::Percent => l.wrapping_rem(r),
            _ => 0,
        })
    }

    fn unary(&mut self, eval: bool) -> Result<i32, Diagnostic> {
        let t = self.peek();
        let PpKind::Punct(op @ (Punct::Plus | Punct::Minus | Punct::Tilde | Punct::Bang)) = t.kind
        else {
            return self.primary(eval);
        };
        self.pos += 1;
        self.enter(&t)?;
        let v = self.unary(eval)?;
        self.depth -= 1;
        Ok(match op {
            Punct::Minus => v.wrapping_neg(),
            Punct::Tilde => !v,
            Punct::Bang => i32::from(v == 0),
            _ => v,
        })
    }

    fn enter(&mut self, t: &PpToken) -> Result<(), Diagnostic> {
        self.depth += 1;
        if self.depth > self.max_depth {
            let message = format!(
                "expression nesting exceeds the limit of {} levels",
                self.max_depth
            );
            return Err(error_at(t, &t.text(self.names), &message));
        }
        Ok(())
    }

    fn primary(&mut self, eval: bool) -> Result<i32, Diagnostic> {
        let t = self.peek();
        let text = t.text(self.names);
        match t.kind {
            PpKind::Number => {
                self.pos += 1;
                match parse_integer(&text) {
                    Ok(Number::Int(v) | Number::Uint(v)) => Ok(v as i32),
                    Ok(Number::Float { .. }) => Err(error_at(&t, &text, "invalid number")),
                    // Chrome's preprocessor has its own words (measured).
                    Err(crate::token::NumberError::Overflow) => {
                        Err(error_at(&t, &text, "integer overflow"))
                    }
                    Err(e) => Err(error_at(&t, &text, e.message())),
                }
            }
            PpKind::Punct(Punct::LParen) => {
                self.pos += 1;
                self.enter(&t)?;
                let v = self.binary(1, eval)?;
                self.depth -= 1;
                let close = self.peek();
                if !close.is_punct(Punct::RParen) {
                    return Err(error_at(&close, &close.text(self.names), UNEXPECTED));
                }
                self.pos += 1;
                Ok(v)
            }
            // An undefined name (§3.5): an error where it is evaluated.
            PpKind::Ident if !eval => {
                self.pos += 1;
                Ok(0)
            }
            PpKind::Ident => Err(error_at(&t, &text, UNEXPECTED)),
            PpKind::Newline | PpKind::Eof => {
                Err(error_at(&t, "syntax error", "invalid expression"))
            }
            _ => Err(error_at(&t, &text, "invalid expression")),
        }
    }
}

fn error_at(t: &PpToken, token: &str, message: &str) -> Diagnostic {
    Diagnostic::error(t.loc, t.offset, token, message)
}

/// The message for tokens after a complete expression.
pub(super) fn trailing_token_error(t: &PpToken, names: &Names) -> Diagnostic {
    Diagnostic::error(t.loc, t.offset, t.text(names), UNEXPECTED)
}
