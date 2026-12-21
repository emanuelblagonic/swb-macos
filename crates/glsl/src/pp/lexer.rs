//! Preprocessing tokens (GLSL ES 3.00 §3.1 phases 7 and 8, §3.6;
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! Comments become white space; a block comment may span lines and does
//! not end a directive (measured, case `front-end`, `comment-in-directive`).
//! Numbers are C++ preprocessing numbers: a digit or `.digit`, then digits,
//! letters, `_`, `.`, and a sign after `e` or `E`. Any character outside the
//! GLSL set becomes an `Other` token: it is an error only where it reaches
//! the parser or a directive that reads it (WebGL 1 §6.21).

use crate::chars::Chars;
use crate::diag::{Diagnostic, Location};
use crate::names::{NameId, Names};

/// Operators and punctuation (GLSL ES 3.00 §5.1, §9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Punct {
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Dot,
    Comma,
    Colon,
    Semicolon,
    Question,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Lt,
    Gt,
    Le,
    Ge,
    EqEq,
    Ne,
    Bang,
    Tilde,
    Amp,
    Pipe,
    Caret,
    AndAnd,
    OrOr,
    XorXor,
    Shl,
    Shr,
    Inc,
    Dec,
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    ModAssign,
    ShlAssign,
    ShrAssign,
    AndAssign,
    OrAssign,
    XorAssign,
}

impl Punct {
    /// The spelling.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::LParen => "(",
            Self::RParen => ")",
            Self::LBracket => "[",
            Self::RBracket => "]",
            Self::LBrace => "{",
            Self::RBrace => "}",
            Self::Dot => ".",
            Self::Comma => ",",
            Self::Colon => ":",
            Self::Semicolon => ";",
            Self::Question => "?",
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Star => "*",
            Self::Slash => "/",
            Self::Percent => "%",
            Self::Lt => "<",
            Self::Gt => ">",
            Self::Le => "<=",
            Self::Ge => ">=",
            Self::EqEq => "==",
            Self::Ne => "!=",
            Self::Bang => "!",
            Self::Tilde => "~",
            Self::Amp => "&",
            Self::Pipe => "|",
            Self::Caret => "^",
            Self::AndAnd => "&&",
            Self::OrOr => "||",
            Self::XorXor => "^^",
            Self::Shl => "<<",
            Self::Shr => ">>",
            Self::Inc => "++",
            Self::Dec => "--",
            Self::Assign => "=",
            Self::AddAssign => "+=",
            Self::SubAssign => "-=",
            Self::MulAssign => "*=",
            Self::DivAssign => "/=",
            Self::ModAssign => "%=",
            Self::ShlAssign => "<<=",
            Self::ShrAssign => ">>=",
            Self::AndAssign => "&=",
            Self::OrAssign => "|=",
            Self::XorAssign => "^=",
        }
    }
}

/// The kind of a preprocessing token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PpKind {
    Ident,
    Number,
    Punct(Punct),
    Hash,
    /// A character outside the GLSL character set.
    Other(char),
    Newline,
    Eof,
}

/// White space or a comment came before the token on its line.
pub(crate) const LEADING_SPACE: u8 = 1;
/// The first token of a line.
pub(crate) const LINE_START: u8 = 2;
/// A macro name that must not be expanded again (it was found inside its
/// own expansion).
pub(crate) const NO_EXPAND: u8 = 4;
/// The token comes from a macro expansion.
pub(crate) const FROM_MACRO: u8 = 8;

/// A preprocessing token.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PpToken {
    pub(crate) kind: PpKind,
    /// The spelling of identifiers and numbers.
    pub(crate) name: NameId,
    pub(crate) loc: Location,
    /// The byte offset of the token, or of the macro invocation it comes
    /// from.
    pub(crate) offset: usize,
    pub(crate) flags: u8,
}

impl PpToken {
    pub(crate) fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    pub(crate) fn is_punct(&self, p: Punct) -> bool {
        self.kind == PpKind::Punct(p)
    }

    /// The spelling, for logs and `#error`.
    pub(crate) fn text<'n>(&self, names: &'n Names) -> std::borrow::Cow<'n, str> {
        use std::borrow::Cow;
        match self.kind {
            PpKind::Ident | PpKind::Number => Cow::Borrowed(names.text(self.name)),
            PpKind::Punct(p) => Cow::Borrowed(p.text()),
            PpKind::Hash => Cow::Borrowed("#"),
            PpKind::Other(c) => Cow::Owned(c.to_string()),
            PpKind::Newline => Cow::Borrowed("\n"),
            PpKind::Eof => Cow::Borrowed(""),
        }
    }
}

/// The lexer of preprocessing tokens.
pub(crate) struct Lexer<'a> {
    chars: Chars<'a>,
    at_line_start: bool,
    /// Added to the physical line to give the line of the log (`#line`).
    pub(crate) line_offset: i64,
    /// The source string number of the log (`#line N S`).
    pub(crate) string: i64,
    buf: String,
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(src: &'a str) -> Self {
        Self {
            chars: Chars::new(src),
            at_line_start: true,
            line_offset: 0,
            string: 0,
            buf: String::new(),
        }
    }

    /// The physical line of the next character.
    pub(crate) fn physical_line(&self) -> u32 {
        self.chars.line()
    }

    /// The location of the next character.
    pub(crate) fn location(&self) -> Location {
        Location {
            string: self.string,
            line: i64::from(self.chars.line()) + self.line_offset,
        }
    }

    /// The next token.
    pub(crate) fn next(&mut self, names: &mut Names) -> Result<PpToken, Diagnostic> {
        let mut flags = 0;
        loop {
            match (self.chars.peek(), self.chars.peek2()) {
                (Some(' ' | '\t' | '\x0b' | '\x0c'), _) => {
                    self.chars.bump();
                    flags |= LEADING_SPACE;
                }
                (Some('/'), Some('/')) => {
                    while !matches!(self.chars.peek(), None | Some('\n')) {
                        self.chars.bump();
                    }
                    flags |= LEADING_SPACE;
                }
                (Some('/'), Some('*')) => {
                    self.block_comment()?;
                    flags |= LEADING_SPACE;
                }
                _ => break,
            }
        }
        if self.at_line_start {
            flags |= LINE_START;
        }
        let loc = self.location();
        let offset = self.chars.offset();
        let mut name = NameId(u32::MAX);
        let kind = match self.chars.peek() {
            None => PpKind::Eof,
            Some('\n') => {
                self.chars.bump();
                self.at_line_start = true;
                return Ok(PpToken {
                    kind: PpKind::Newline,
                    name,
                    loc,
                    offset,
                    flags,
                });
            }
            Some(c) if c == '_' || c.is_ascii_alphabetic() => {
                self.read_while(|c, _| c == '_' || c.is_ascii_alphanumeric());
                name = names.intern(&self.buf);
                PpKind::Ident
            }
            Some(c)
                if c.is_ascii_digit()
                    || (c == '.' && self.chars.peek2().is_some_and(|d| d.is_ascii_digit())) =>
            {
                self.read_while(|c, prev| {
                    c == '_'
                        || c == '.'
                        || c.is_ascii_alphanumeric()
                        || (matches!(c, '+' | '-') && matches!(prev, Some('e' | 'E')))
                });
                name = names.intern(&self.buf);
                PpKind::Number
            }
            Some('#') => {
                self.chars.bump();
                PpKind::Hash
            }
            Some(c) => {
                if let Some(p) = self.punct() {
                    PpKind::Punct(p)
                } else {
                    self.chars.bump();
                    PpKind::Other(c)
                }
            }
        };
        self.at_line_start = false;
        Ok(PpToken {
            kind,
            name,
            loc,
            offset,
            flags,
        })
    }

    /// Skips a block comment; its end must come before the end of the
    /// source.
    fn block_comment(&mut self) -> Result<(), Diagnostic> {
        self.chars.bump();
        self.chars.bump();
        loop {
            match self.chars.bump() {
                None => {
                    return Err(Diagnostic::error(
                        self.location(),
                        self.chars.offset(),
                        "EOF while in a comment",
                        "unexpected end of file found in comment",
                    ));
                }
                Some('*') if self.chars.peek() == Some('/') => {
                    self.chars.bump();
                    return Ok(());
                }
                Some(_) => {}
            }
        }
    }

    /// Reads characters into `buf` while `accept(char, previous char)`.
    fn read_while(&mut self, accept: impl Fn(char, Option<char>) -> bool) {
        self.buf.clear();
        let mut prev = None;
        while let Some(c) = self.chars.peek() {
            if !accept(c, prev) {
                break;
            }
            self.buf.push(c);
            self.chars.bump();
            prev = Some(c);
        }
    }

    /// Reads the longest operator at the cursor.
    fn punct(&mut self) -> Option<Punct> {
        let c1 = self.chars.peek()?;
        let c2 = self.chars.peek2();
        let three = |s: &Self| {
            let mut next = s.chars;
            next.bump();
            next.bump();
            next.peek()
        };
        let (p, len) = match (c1, c2) {
            ('<', Some('<')) if three(self) == Some('=') => (Punct::ShlAssign, 3),
            ('>', Some('>')) if three(self) == Some('=') => (Punct::ShrAssign, 3),
            ('<', Some('<')) => (Punct::Shl, 2),
            ('>', Some('>')) => (Punct::Shr, 2),
            ('<', Some('=')) => (Punct::Le, 2),
            ('>', Some('=')) => (Punct::Ge, 2),
            ('=', Some('=')) => (Punct::EqEq, 2),
            ('!', Some('=')) => (Punct::Ne, 2),
            ('&', Some('&')) => (Punct::AndAnd, 2),
            ('|', Some('|')) => (Punct::OrOr, 2),
            ('^', Some('^')) => (Punct::XorXor, 2),
            ('+', Some('+')) => (Punct::Inc, 2),
            ('-', Some('-')) => (Punct::Dec, 2),
            ('+', Some('=')) => (Punct::AddAssign, 2),
            ('-', Some('=')) => (Punct::SubAssign, 2),
            ('*', Some('=')) => (Punct::MulAssign, 2),
            ('/', Some('=')) => (Punct::DivAssign, 2),
            ('%', Some('=')) => (Punct::ModAssign, 2),
            ('&', Some('=')) => (Punct::AndAssign, 2),
            ('|', Some('=')) => (Punct::OrAssign, 2),
            ('^', Some('=')) => (Punct::XorAssign, 2),
            ('(', _) => (Punct::LParen, 1),
            (')', _) => (Punct::RParen, 1),
            ('[', _) => (Punct::LBracket, 1),
            (']', _) => (Punct::RBracket, 1),
            ('{', _) => (Punct::LBrace, 1),
            ('}', _) => (Punct::RBrace, 1),
            ('.', _) => (Punct::Dot, 1),
            (',', _) => (Punct::Comma, 1),
            (':', _) => (Punct::Colon, 1),
            (';', _) => (Punct::Semicolon, 1),
            ('?', _) => (Punct::Question, 1),
            ('+', _) => (Punct::Plus, 1),
            ('-', _) => (Punct::Minus, 1),
            ('*', _) => (Punct::Star, 1),
            ('/', _) => (Punct::Slash, 1),
            ('%', _) => (Punct::Percent, 1),
            ('<', _) => (Punct::Lt, 1),
            ('>', _) => (Punct::Gt, 1),
            ('!', _) => (Punct::Bang, 1),
            ('~', _) => (Punct::Tilde, 1),
            ('&', _) => (Punct::Amp, 1),
            ('|', _) => (Punct::Pipe, 1),
            ('^', _) => (Punct::Caret, 1),
            ('=', _) => (Punct::Assign, 1),
            _ => return None,
        };
        for _ in 0..len {
            self.chars.bump();
        }
        Some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex(src: &str) -> Vec<String> {
        let mut names = Names::default();
        let mut lexer = Lexer::new(src);
        let mut out = Vec::new();
        loop {
            let t = lexer.next(&mut names).expect("no error");
            if t.kind == PpKind::Eof {
                break;
            }
            let mut s = format!("{}:{}", t.loc.line, t.text(&names).escape_debug());
            if t.has(LEADING_SPACE) {
                s.insert(0, ' ');
            }
            if t.has(LINE_START) {
                s.insert(0, '^');
            }
            out.push(s);
        }
        out
    }

    #[test]
    fn tokens_comments_and_lines() {
        assert_eq!(lex("a+=b\n"), ["^1:a", "1:+=", "1:b", "1:\\n"]);
        assert_eq!(lex("/* x\n y */ #version"), ["^ 2:#", "2:version"]);
        assert_eq!(lex("a // c\nb"), ["^1:a", " 1:\\n", "^2:b"]);
        assert_eq!(
            lex("x<<=y>>z^^w"),
            ["^1:x", "1:<<=", "1:y", "1:>>", "1:z", "1:^^", "1:w"]
        );
        assert_eq!(lex("ve\\\nc4"), ["^1:vec4"]);
    }

    #[test]
    fn numbers_are_preprocessing_numbers() {
        assert_eq!(lex("1.0e-5f+.5"), ["^1:1.0e-5f", "1:+", "1:.5"]);
        assert_eq!(lex("0x1Fu 1.0x 09"), ["^1:0x1Fu", " 1:1.0x", " 1:09"]);
        assert_eq!(
            lex("a.x 1.-2"),
            ["^1:a", "1:.", "1:x", " 1:1.", "1:-", "1:2"]
        );
    }

    #[test]
    fn other_characters() {
        assert_eq!(lex("$é\""), ["^1:$", "1:é", "1:\\\""]);
    }

    #[test]
    fn unterminated_comment_is_an_error_at_the_end() {
        let mut names = Names::default();
        let mut lexer = Lexer::new("a\n/* x\n");
        lexer.next(&mut names).expect("a");
        lexer.next(&mut names).expect("newline");
        let e = lexer.next(&mut names).expect_err("unterminated");
        assert_eq!(e.location, Some(Location { string: 0, line: 3 }));
        assert_eq!(e.token, "EOF while in a comment");
    }
}
