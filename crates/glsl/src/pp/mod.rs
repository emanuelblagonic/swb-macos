//! The preprocessor (GLSL ES 3.00 §3.4 and §3.5, C++ rules where GLSL
//! refers to them;
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! It gives tokens to the parser on demand (ADR 0061 section 2, "Order of
//! work"): it reads and expands the source only as far as the parser asks,
//! and carries out a directive when it reaches it. Macro expansion keeps a
//! stack of the expansions in progress: a macro name inside its own
//! expansion is not replaced and is marked so that it never is (the C++
//! rule, so `#define A B` with `#define B A` ends). The arguments of a
//! function-like macro are expanded before they are substituted.
//!
//! Messages copy Chromium's where the probe measured them (cases `compile`,
//! `version-position`, `macro-underscores` and `front-end` of
//! `tools/probes/webgl-design.json`).

mod expr;
pub(crate) mod lexer;

use std::collections::HashMap;

use crate::diag::{Diagnostic, Location};
use crate::limits::Limits;
use crate::names::{NameId, Names};
use crate::{Stage, Version};
use expr::{ExprParser, trailing_token_error};
use lexer::{FROM_MACRO, LEADING_SPACE, LINE_START, Lexer, NO_EXPAND, PpKind, PpToken, Punct};

/// What the start of the source says about the language version (§3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// `#version 300 es` on the first line.
    Version300,
    /// No token at all.
    Empty,
    /// No `#version` first, or `#version 100`: GLSL ES 1.00.
    Essl1,
}

/// The shader extensions of GLSL ES 1.00 that a WebGL 1 context can
/// enable (ADR 0180 section 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Extension {
    /// `GL_OES_standard_derivatives`.
    StandardDerivatives,
    /// `GL_EXT_shader_texture_lod`.
    ShaderTextureLod,
    /// `GL_EXT_frag_depth`.
    FragDepth,
    /// `GL_EXT_draw_buffers`.
    DrawBuffers,
}

impl Extension {
    /// All extensions, in the order of their state.
    pub(crate) const ALL: [Self; 4] = [
        Self::StandardDerivatives,
        Self::ShaderTextureLod,
        Self::FragDepth,
        Self::DrawBuffers,
    ];

    /// The name in `#extension` and of the macro.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::StandardDerivatives => "GL_OES_standard_derivatives",
            Self::ShaderTextureLod => "GL_EXT_shader_texture_lod",
            Self::FragDepth => "GL_EXT_frag_depth",
            Self::DrawBuffers => "GL_EXT_draw_buffers",
        }
    }

    /// Whether the context has the extension.
    pub(crate) fn available(self, limits: &Limits) -> bool {
        let e = limits.extensions;
        match self {
            Self::StandardDerivatives => e.standard_derivatives,
            Self::ShaderTextureLod => e.shader_texture_lod,
            Self::FragDepth => e.frag_depth,
            Self::DrawBuffers => e.draw_buffers,
        }
    }
}

/// What `#extension` said last about an extension (§3.5 of GLSL ES 1.00).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Behavior {
    /// `disable`, and the state at the start.
    #[default]
    Disabled,
    /// `warn`.
    Warn,
    /// `enable` or `require`.
    Enabled,
}

/// The behavior of each extension of [`Extension::ALL`].
pub(crate) type Behaviors = [Behavior; 4];

/// The message of a `#version` after other tokens (Chromium's).
const VERSION_NOT_FIRST: &str =
    "#version directive must occur before anything else, except for comments and white space";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MacroKind {
    User,
    Line,
    File,
    Version,
    /// A predefined macro with the value 1: `GL_ES`,
    /// `GL_FRAGMENT_PRECISION_HIGH`, the name of an extension.
    One,
}

#[derive(Clone, Debug)]
struct Macro {
    kind: MacroKind,
    /// `None` for an object-like macro.
    params: Option<Vec<NameId>>,
    body: Vec<PpToken>,
}

/// An expansion in progress, or an argument being expanded (`name` None).
struct Context {
    name: Option<NameId>,
    tokens: Vec<PpToken>,
    pos: usize,
}

/// An open `#if` group.
struct Cond {
    directive: &'static str,
    loc: Location,
    offset: usize,
    parent_active: bool,
    active: bool,
    taken: bool,
    in_else: bool,
}

/// Where tokens come from while expanding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Text lines: newlines are white space, directives are carried out.
    Text,
    /// One directive line: the newline ends it.
    Line,
    /// One macro argument: the context at `base - 1` ends it.
    Arg { base: usize },
}

/// Well-known names, interned once.
struct Words {
    version: NameId,
    defined: NameId,
    es: NameId,
}

/// The preprocessor of one shader.
pub(crate) struct Preprocessor<'a> {
    lexer: Lexer<'a>,
    pub(crate) names: Names,
    limits: &'a Limits,
    stage: Stage,
    macros: HashMap<NameId, Macro>,
    user_macros: usize,
    conds: Vec<Cond>,
    contexts: Vec<Context>,
    /// Source tokens read ahead and given back (last in, first out).
    pushback: Vec<PpToken>,
    /// Warnings so far, in the order found.
    pub(crate) warnings: Vec<Diagnostic>,
    /// A token that is not part of a directive has been read (WebGL 2
    /// §6.24, the place of `#extension`).
    seen_text: bool,
    /// Tokens made by macro replacement plus tokens given to the parser.
    budget: usize,
    /// `#pragma STDGL invariant(all)` was seen.
    pub(crate) invariant_all: bool,
    /// The language version; GLSL ES 3.00 until `start` has read the
    /// first line.
    pub(crate) version: Version,
    /// The state of the extensions of GLSL ES 1.00.
    pub(crate) behaviors: Behaviors,
    words: Words,
}

impl<'a> Preprocessor<'a> {
    pub(crate) fn new(src: &'a str, stage: Stage, limits: &'a Limits) -> Self {
        let mut names = Names::default();
        let words = Words {
            version: names.intern("version"),
            defined: names.intern("defined"),
            es: names.intern("es"),
        };
        let mut macros = HashMap::new();
        for (name, kind) in [
            ("__LINE__", MacroKind::Line),
            ("__FILE__", MacroKind::File),
            ("__VERSION__", MacroKind::Version),
            ("GL_ES", MacroKind::One),
            // Chromium defines it in both versions and stages (measured).
            ("GL_FRAGMENT_PRECISION_HIGH", MacroKind::One),
        ] {
            macros.insert(
                names.intern(name),
                Macro {
                    kind,
                    params: None,
                    body: Vec::new(),
                },
            );
        }
        Self {
            lexer: Lexer::new(src),
            names,
            limits,
            stage,
            macros,
            user_macros: 0,
            conds: Vec::new(),
            contexts: Vec::new(),
            pushback: Vec::new(),
            warnings: Vec::new(),
            seen_text: false,
            budget: 0,
            invariant_all: false,
            version: Version::Es300,
            behaviors: Behaviors::default(),
            words,
        }
    }

    fn error(&self, t: &PpToken, message: impl Into<String>) -> Diagnostic {
        Diagnostic::error(t.loc, t.offset, t.text(&self.names), message)
    }

    /// The next source token, read ahead tokens first.
    fn lex(&mut self) -> Result<PpToken, Diagnostic> {
        match self.pushback.pop() {
            Some(t) => Ok(t),
            None => self.lexer.next(&mut self.names),
        }
    }

    /// The error for an identifier or number longer than the limit (WebGL 2
    /// §5.3.1; Chromium's message, measured).
    fn check_length(&self, t: &PpToken) -> Result<(), Diagnostic> {
        if matches!(t.kind, PpKind::Ident | PpKind::Number)
            && self.names.text(t.name).len() > self.limits.token_length
        {
            return Err(self.error(t, "token too long"));
        }
        Ok(())
    }

    fn skipping(&self) -> bool {
        self.conds.last().is_some_and(|c| !c.active)
    }

    // ----- The start: #version (§3.4) -----

    /// Reads the `#version` directive, when the source starts with one,
    /// and sets the version: without the directive the source is GLSL ES
    /// 1.00 (GLSL ES 1.00 §3.3).
    pub(crate) fn start(&mut self) -> Result<Start, Diagnostic> {
        let mut first = self.lex()?;
        while first.kind == PpKind::Newline {
            first = self.lex()?;
        }
        match first.kind {
            PpKind::Eof => return Ok(Start::Empty),
            PpKind::Hash => {
                let name = self.lex()?;
                if name.kind == PpKind::Ident && name.name == self.words.version {
                    let start = self.version_line(&first)?;
                    if start == Start::Essl1 {
                        self.begin_essl1();
                    }
                    return Ok(start);
                }
                self.pushback.push(name);
            }
            // A first character outside ASCII (a byte-order mark, say) is
            // a syntax error before the GLSL ES 1.00 decision (Chromium,
            // measured: `'?' : syntax error`).
            PpKind::Other(c) if !c.is_ascii() => {
                return Err(error_at(&first, "?", "syntax error"));
            }
            _ => {}
        }
        self.pushback.push(first);
        self.begin_essl1();
        Ok(Start::Essl1)
    }

    /// The source is GLSL ES 1.00: the version, and the macros of the
    /// extensions that the context has (each has the value 1; Chromium,
    /// measured: a WebGL 2 context defines none).
    fn begin_essl1(&mut self) {
        self.version = Version::Es100;
        if !self.limits.webgl1 {
            return;
        }
        for e in Extension::ALL {
            if e.available(self.limits) {
                self.macros.insert(
                    self.names.intern(e.name()),
                    Macro {
                        kind: MacroKind::One,
                        params: None,
                        body: Vec::new(),
                    },
                );
            }
        }
    }

    /// The rest of a `#version` line (Chromium, measured: probe cases
    /// `essl1-compile-*` of `tools/probes/webgl-shaders.json`). Only white
    /// space and comments may come before it; `#version 300 es` must also
    /// be on line 1. No macro expansion on the line (§3.5). A WebGL 1
    /// context accepts version 100 only.
    fn version_line(&mut self, hash: &PpToken) -> Result<Start, Diagnostic> {
        let invalid = || error_at(hash, "\n", "invalid version directive");
        let number = self.lex()?;
        match number.kind {
            PpKind::Number => {}
            PpKind::Newline | PpKind::Eof => return Err(invalid()),
            _ => return Err(self.error(&number, "invalid version number")),
        }
        let Ok(crate::token::Number::Int(value @ (100 | 300 | 310 | 320))) =
            crate::token::parse_integer(self.names.text(number.name))
        else {
            return Err(self.error(&number, "client/version number not supported"));
        };
        if value == 100 {
            let end = self.lex()?;
            if !matches!(end.kind, PpKind::Newline | PpKind::Eof) {
                return Err(self.error(&end, "unexpected token"));
            }
            return Ok(Start::Essl1);
        }
        if hash.loc.line != 1 {
            return Err(error_at(
                hash,
                "\n",
                "#version directive must occur on the first line of the shader",
            ));
        }
        let es = self.lex()?;
        match es.kind {
            PpKind::Ident if es.name == self.words.es => {}
            PpKind::Newline | PpKind::Eof => return Err(invalid()),
            _ => return Err(self.error(&es, "unexpected token")),
        }
        let end = self.lex()?;
        if !matches!(end.kind, PpKind::Newline | PpKind::Eof) {
            return Err(self.error(&end, "unexpected token"));
        }
        if self.limits.webgl1 {
            let message = format!("unsupported shader version {value}");
            return Err(error_at(hash, "", message));
        }
        if value != 300 {
            // Chromium 159 says "0:1: '' : unsupported shader version 310";
            // the recorded verdicts of older versions have these words.
            return Err(Diagnostic::unplaced("unsupported shader version"));
        }
        Ok(Start::Version300)
    }

    // ----- Tokens for the parser -----

    /// The next macro-expanded token for the parser; `Eof` at the end.
    pub(crate) fn next(&mut self) -> Result<PpToken, Diagnostic> {
        let t = self.expanded(Mode::Text)?;
        let Some(t) = t else {
            return Err(Diagnostic::unplaced(
                "internal error: text ended without end of source",
            ));
        };
        if t.kind != PpKind::Eof {
            self.count(1, &t)?;
        }
        Ok(t)
    }

    fn count(&mut self, n: usize, at: &PpToken) -> Result<(), Diagnostic> {
        self.budget += n;
        if self.budget > self.limits.expanded_tokens {
            let message = format!(
                "the shader has more than {} tokens after macro expansion",
                self.limits.expanded_tokens
            );
            return Err(self.error(at, message));
        }
        Ok(())
    }

    /// A source token of text: carries out directives, drops newlines and
    /// skipped groups.
    fn source_token(&mut self) -> Result<PpToken, Diagnostic> {
        loop {
            let t = self.lex()?;
            match t.kind {
                PpKind::Hash if t.has(LINE_START) => self.directive()?,
                PpKind::Newline => {}
                PpKind::Eof => {
                    if let Some(c) = self.conds.last() {
                        return Err(Diagnostic::error(
                            c.loc,
                            c.offset,
                            c.directive,
                            "unexpected end of file found in conditional block",
                        ));
                    }
                    return Ok(t);
                }
                _ if self.skipping() => {}
                _ => {
                    self.check_length(&t)?;
                    self.seen_text = true;
                    return Ok(t);
                }
            }
        }
    }

    /// A source token of a directive line; the newline (or the end of the
    /// source) ends it.
    fn line_token(&mut self) -> Result<PpToken, Diagnostic> {
        let t = self.lex()?;
        self.check_length(&t)?;
        Ok(t)
    }

    /// Skips the rest of a directive line.
    fn skip_line(&mut self) -> Result<(), Diagnostic> {
        loop {
            let t = self.lex()?;
            if matches!(t.kind, PpKind::Newline | PpKind::Eof) {
                return Ok(());
            }
        }
    }

    /// The next token before expansion: from the expansions in progress
    /// (dropping the ones that ended), else from the source. `None` at the
    /// end of an argument.
    fn take(&mut self, mode: Mode) -> Result<Option<PpToken>, Diagnostic> {
        loop {
            let depth = self.contexts.len();
            let Some(ctx) = self.contexts.last_mut() else {
                break;
            };
            if let Some(&t) = ctx.tokens.get(ctx.pos) {
                ctx.pos += 1;
                return Ok(Some(t));
            }
            if mode == (Mode::Arg { base: depth }) {
                return Ok(None);
            }
            self.contexts.pop();
        }
        match mode {
            Mode::Text => self.source_token().map(Some),
            Mode::Line => self.line_token().map(Some),
            Mode::Arg { .. } => Ok(None),
        }
    }

    /// The next token after macro expansion. `None` at the end of an
    /// argument.
    fn expanded(&mut self, mode: Mode) -> Result<Option<PpToken>, Diagnostic> {
        loop {
            let Some(mut t) = self.take(mode)? else {
                return Ok(None);
            };
            if t.kind != PpKind::Ident || t.has(NO_EXPAND) {
                return Ok(Some(t));
            }
            let Some(m) = self.macros.get(&t.name) else {
                return Ok(Some(t));
            };
            if self.contexts.iter().any(|c| c.name == Some(t.name)) {
                t.flags |= NO_EXPAND;
                return Ok(Some(t));
            }
            let value = match m.kind {
                MacroKind::User => None,
                MacroKind::Line => Some(t.loc.line),
                MacroKind::File => Some(t.loc.string),
                MacroKind::Version => Some(match self.version {
                    Version::Es100 => 100,
                    Version::Es300 => 300,
                }),
                MacroKind::One => Some(1),
            };
            if let Some(value) = value {
                t.kind = PpKind::Number;
                t.name = self.names.intern(&value.to_string());
                return Ok(Some(t));
            }
            let params = m.params.clone();
            let body = m.body.clone();
            let counted = params.is_some();
            let tokens = match params {
                None => body,
                Some(params) => {
                    if !self.next_is_lparen(mode)? {
                        return Ok(Some(t));
                    }
                    let args = self.collect_args(mode, &t)?;
                    self.check_arg_count(&t, params.len(), &args)?;
                    self.substitute(&params, &body, args, &t)?
                }
            };
            if !counted {
                self.count(tokens.len(), &t)?;
            }
            self.push_expansion(Some(t.name), tokens, &t)?;
        }
    }

    /// Pushes the tokens of an expansion, placed at the macro name. The
    /// caller counted them.
    fn push_expansion(
        &mut self,
        name: Option<NameId>,
        mut tokens: Vec<PpToken>,
        at: &PpToken,
    ) -> Result<(), Diagnostic> {
        if self.contexts.len() >= self.limits.macro_nesting {
            let message = format!(
                "macro expansion nesting exceeds the limit of {}",
                self.limits.macro_nesting
            );
            return Err(self.error(at, message));
        }
        for (i, tok) in tokens.iter_mut().enumerate() {
            tok.loc = at.loc;
            tok.offset = at.offset;
            tok.flags = (tok.flags & (LEADING_SPACE | NO_EXPAND)) | FROM_MACRO;
            if i == 0 {
                tok.flags = (tok.flags & !LEADING_SPACE) | (at.flags & LEADING_SPACE);
            }
        }
        self.contexts.push(Context {
            name,
            tokens,
            pos: 0,
        });
        Ok(())
    }

    /// Whether `(` comes next, without taking it. In text, newlines may come
    /// before it, but not a directive.
    fn next_is_lparen(&mut self, mode: Mode) -> Result<bool, Diagnostic> {
        let bottom = match mode {
            Mode::Arg { base } => base - 1,
            _ => 0,
        };
        for ctx in self.contexts.get(bottom..).unwrap_or_default().iter().rev() {
            if let Some(t) = ctx.tokens.get(ctx.pos) {
                return Ok(t.is_punct(Punct::LParen));
            }
        }
        match mode {
            Mode::Arg { .. } => Ok(false),
            Mode::Line => {
                let t = self.lex()?;
                self.pushback.push(t);
                Ok(t.is_punct(Punct::LParen))
            }
            Mode::Text => loop {
                let t = self.lex()?;
                if t.kind == PpKind::Newline {
                    continue;
                }
                self.pushback.push(t);
                return Ok(t.is_punct(Punct::LParen));
            },
        }
    }

    /// A token of a macro invocation's argument list.
    fn arg_token(&mut self, mode: Mode, name: &PpToken) -> Result<PpToken, Diagnostic> {
        let unterminated = |this: &Self| this.error(name, "unterminated macro invocation");
        if mode == Mode::Text && self.contexts.iter().all(|c| c.pos >= c.tokens.len()) {
            self.contexts.clear();
            loop {
                let t = self.lex()?;
                match t.kind {
                    PpKind::Newline => {}
                    PpKind::Eof => return Err(unterminated(self)),
                    PpKind::Hash if t.has(LINE_START) => return Err(unterminated(self)),
                    _ => {
                        self.check_length(&t)?;
                        self.seen_text = true;
                        return Ok(t);
                    }
                }
            }
        }
        match self.take(mode)? {
            Some(t) if !matches!(t.kind, PpKind::Newline | PpKind::Eof) => Ok(t),
            _ => Err(unterminated(self)),
        }
    }

    /// Reads `( args )` of a function-like macro.
    fn collect_args(
        &mut self,
        mode: Mode,
        name: &PpToken,
    ) -> Result<Vec<Vec<PpToken>>, Diagnostic> {
        self.arg_token(mode, name)?;
        let mut args = vec![Vec::new()];
        let mut depth = 0usize;
        loop {
            let t = self.arg_token(mode, name)?;
            match t.kind {
                PpKind::Punct(Punct::LParen) => depth += 1,
                PpKind::Punct(Punct::RParen) if depth == 0 => return Ok(args),
                PpKind::Punct(Punct::RParen) => depth -= 1,
                PpKind::Punct(Punct::Comma) if depth == 0 => {
                    args.push(Vec::new());
                    continue;
                }
                _ => {}
            }
            // Every collected token counts, so nested invocations that
            // collect the same tokens again at each level stay bounded.
            self.count(1, name)?;
            if let Some(arg) = args.last_mut() {
                arg.push(t);
            }
        }
    }

    /// Chromium's messages for a wrong argument count (measured).
    fn check_arg_count(
        &self,
        name: &PpToken,
        params: usize,
        args: &[Vec<PpToken>],
    ) -> Result<(), Diagnostic> {
        // `F()` passes one empty argument, which a macro without
        // parameters takes as none.
        let empty_call = args.len() == 1 && args[0].is_empty();
        let args = if params == 0 && empty_call {
            0
        } else {
            args.len()
        };
        match args.cmp(&params) {
            std::cmp::Ordering::Less => Err(self.error(name, "Not enough arguments for macro")),
            std::cmp::Ordering::Greater => Err(self.error(name, "Too many arguments for macro")),
            std::cmp::Ordering::Equal => Ok(()),
        }
    }

    /// The body of a function-like macro with each parameter replaced by
    /// its expanded argument.
    fn substitute(
        &mut self,
        params: &[NameId],
        body: &[PpToken],
        args: Vec<Vec<PpToken>>,
        at: &PpToken,
    ) -> Result<Vec<PpToken>, Diagnostic> {
        let mut expanded: Vec<Option<Vec<PpToken>>> = vec![None; args.len()];
        let mut raw: Vec<Option<Vec<PpToken>>> = args.into_iter().map(Some).collect();
        self.count(body.len(), at)?;
        let mut out = Vec::with_capacity(body.len());
        for tok in body {
            let index = if tok.kind == PpKind::Ident {
                params.iter().position(|&p| p == tok.name)
            } else {
                None
            };
            let Some(i) = index else {
                out.push(*tok);
                continue;
            };
            if expanded[i].is_none() {
                let arg = raw[i].take().unwrap_or_default();
                expanded[i] = Some(self.expand_arg(arg)?);
            }
            let Some(arg) = expanded[i].as_ref() else {
                continue;
            };
            self.count(arg.len(), at)?;
            let start = out.len();
            out.extend_from_slice(arg);
            if let Some(first) = out.get_mut(start) {
                first.flags = (first.flags & !LEADING_SPACE) | (tok.flags & LEADING_SPACE);
            }
        }
        Ok(out)
    }

    /// Expands one argument on its own, before substitution.
    fn expand_arg(&mut self, tokens: Vec<PpToken>) -> Result<Vec<PpToken>, Diagnostic> {
        let Some(&first) = tokens.first() else {
            return Ok(tokens);
        };
        if self.contexts.len() >= self.limits.macro_nesting {
            let message = format!(
                "macro expansion nesting exceeds the limit of {}",
                self.limits.macro_nesting
            );
            return Err(self.error(&first, message));
        }
        self.contexts.push(Context {
            name: None,
            tokens,
            pos: 0,
        });
        let base = self.contexts.len();
        let mut out = Vec::new();
        while let Some(t) = self.expanded(Mode::Arg { base })? {
            self.count(1, &first)?;
            out.push(t);
        }
        self.contexts.pop();
        Ok(out)
    }

    // ----- Directives (§3.5) -----

    /// Carries out a directive; the `#` was just read.
    fn directive(&mut self) -> Result<(), Diagnostic> {
        let name = self.lex()?;
        if matches!(name.kind, PpKind::Newline | PpKind::Eof) {
            return Ok(());
        }
        let directive = if name.kind == PpKind::Ident {
            directive_name(self.names.text(name.name))
        } else {
            ""
        };
        match directive {
            "if" | "ifdef" | "ifndef" | "elif" | "else" | "endif" => {
                self.conditional(&name, directive)
            }
            _ if self.skipping() => self.skip_line(),
            "define" => self.define(),
            "undef" => self.undef(),
            "error" => self.error_directive(&name),
            "pragma" => self.pragma(),
            "extension" => self.extension(&name),
            "line" => self.line_directive(&name),
            "version" => Err(error_at(&name, "version", VERSION_NOT_FIRST)),
            _ => Err(self.error(&name, "invalid directive name")),
        }
    }

    fn conditional(&mut self, name: &PpToken, directive: &str) -> Result<(), Diagnostic> {
        let parent_active = !self.skipping();
        match directive {
            "if" | "ifdef" | "ifndef" => {
                if self.conds.len() >= self.limits.conditional_nesting {
                    let message = format!(
                        "#if nesting exceeds the limit of {}",
                        self.limits.conditional_nesting
                    );
                    return Err(self.error(name, message));
                }
                let active = if parent_active {
                    match directive {
                        "if" => self.if_expression()?,
                        "ifdef" => self.ifdef_name()?,
                        _ => !self.ifdef_name()?,
                    }
                } else {
                    self.skip_line()?;
                    false
                };
                let directive = match directive {
                    "if" => "if",
                    "ifdef" => "ifdef",
                    _ => "ifndef",
                };
                self.conds.push(Cond {
                    directive,
                    loc: name.loc,
                    offset: name.offset,
                    parent_active,
                    active,
                    taken: active,
                    in_else: false,
                });
                Ok(())
            }
            "elif" => {
                let Some(c) = self.conds.last() else {
                    return Err(self.error(name, "unexpected #elif found without a matching #if"));
                };
                if c.in_else {
                    return Err(self.error(name, "unexpected #elif found after #else"));
                }
                let (outer, taken) = (c.parent_active, c.taken);
                let active = if outer && !taken {
                    self.if_expression()?
                } else {
                    self.skip_line()?;
                    false
                };
                if let Some(c) = self.conds.last_mut() {
                    c.active = active;
                    c.taken |= active;
                }
                Ok(())
            }
            "else" => {
                let Some(c) = self.conds.last() else {
                    return Err(self.error(name, "unexpected #else found without a matching #if"));
                };
                if c.in_else {
                    return Err(self.error(name, "unexpected #else found after #else"));
                }
                let (outer, taken) = (c.parent_active, c.taken);
                self.end_of_conditional(outer)?;
                if let Some(c) = self.conds.last_mut() {
                    c.active = outer && !taken;
                    c.taken = true;
                    c.in_else = true;
                }
                Ok(())
            }
            _ => {
                let Some(c) = self.conds.last() else {
                    return Err(self.error(name, "unexpected #endif found without a matching #if"));
                };
                let outer = c.parent_active;
                self.end_of_conditional(outer)?;
                self.conds.pop();
                Ok(())
            }
        }
    }

    /// The end of `#else` and `#endif` lines: nothing may follow where the
    /// group around is active (Chromium, measured).
    fn end_of_conditional(&mut self, check: bool) -> Result<(), Diagnostic> {
        if !check {
            return self.skip_line();
        }
        let t = self.line_token()?;
        if matches!(t.kind, PpKind::Newline | PpKind::Eof) {
            return Ok(());
        }
        Err(trailing_token_error(&t, &self.names))
    }

    /// The name of `#ifdef` and `#ifndef`: whether it is defined.
    fn ifdef_name(&mut self) -> Result<bool, Diagnostic> {
        let t = self.line_token()?;
        if t.kind != PpKind::Ident {
            return Err(self.error(&t, "unexpected token"));
        }
        let defined = self.macros.contains_key(&t.name);
        self.end_of_conditional(true)?;
        Ok(defined)
    }

    /// The macro-expanded tokens of a directive line, with `defined X` and
    /// `defined(X)` replaced by 1 or 0. The last token is the line's end.
    fn expression_line(&mut self) -> Result<Vec<PpToken>, Diagnostic> {
        let mut out = Vec::new();
        while let Some(t) = self.expanded(Mode::Line)? {
            if out.len() >= self.limits.expanded_tokens {
                return Err(self.error(&t, "directive line too long"));
            }
            if t.kind == PpKind::Ident && t.name == self.words.defined {
                // WebGL 1 §6.34: `defined` that a macro makes is an error;
                // Chromium's message (measured).
                if t.has(FROM_MACRO) {
                    return Err(self.error(&t, "unexpected token after conditional expression"));
                }
                out.push(self.defined_operator(t)?);
                continue;
            }
            out.push(t);
            if matches!(t.kind, PpKind::Newline | PpKind::Eof) {
                return Ok(out);
            }
        }
        // Not reached: a line ends with its newline or the end of the
        // source. The parser of the expression needs an end token.
        let loc = self.lexer.location();
        let name = self.words.defined;
        out.push(PpToken {
            kind: PpKind::Eof,
            name,
            loc,
            offset: 0,
            flags: 0,
        });
        Ok(out)
    }

    /// `defined X` or `defined ( X )`, read without expansion.
    fn defined_operator(&mut self, at: PpToken) -> Result<PpToken, Diagnostic> {
        let mut t = self.line_token()?;
        let paren = t.is_punct(Punct::LParen);
        if paren {
            t = self.line_token()?;
        }
        if t.kind != PpKind::Ident {
            return Err(self.error(&t, "unexpected token after conditional expression"));
        }
        if paren {
            let close = self.line_token()?;
            if !close.is_punct(Punct::RParen) {
                return Err(self.error(&close, "unexpected token after conditional expression"));
            }
        }
        let value = if self.macros.contains_key(&t.name) {
            "1"
        } else {
            "0"
        };
        Ok(PpToken {
            kind: PpKind::Number,
            name: self.names.intern(value),
            ..at
        })
    }

    /// Evaluates the expression of `#if` or `#elif`.
    fn if_expression(&mut self) -> Result<bool, Diagnostic> {
        let toks = self.expression_line()?;
        let mut p = ExprParser::new(&toks, &self.names, self.limits.nesting);
        let value = p.expression()?;
        if !p.at_end() {
            return Err(trailing_token_error(&p.current(), &self.names));
        }
        Ok(value != 0)
    }

    /// `#define`.
    fn define(&mut self) -> Result<(), Diagnostic> {
        let name = self.line_token()?;
        if name.kind != PpKind::Ident {
            return Err(self.error(&name, "unexpected token"));
        }
        let text = self.names.text(name.name);
        if self
            .macros
            .get(&name.name)
            .is_some_and(|m| m.kind != MacroKind::User)
        {
            return Err(self.error(&name, "predefined macro redefined"));
        }
        if name.name == self.words.defined || text.starts_with("GL_") {
            return Err(self.error(&name, "macro name is reserved"));
        }
        let reserved_by_convention = text.contains("__");
        let mut next = self.line_token()?;
        let params = if next.is_punct(Punct::LParen) && !next.has(LEADING_SPACE) {
            let params = self.macro_params()?;
            next = self.line_token()?;
            Some(params)
        } else {
            None
        };
        let mut body = Vec::new();
        while !matches!(next.kind, PpKind::Newline | PpKind::Eof) {
            body.push(next);
            next = self.line_token()?;
        }
        if let Some(first) = body.first_mut() {
            first.flags &= !LEADING_SPACE;
        }
        if reserved_by_convention {
            self.warnings.push(Diagnostic::warning(
                name.loc,
                name.offset,
                self.names.text(name.name),
                "macro name with a double underscore is reserved - unintented behavior is possible",
            ));
        }
        let new = Macro {
            kind: MacroKind::User,
            params,
            body,
        };
        if let Some(old) = self.macros.get(&name.name) {
            if !same_definition(old, &new) {
                return Err(self.error(&name, "macro redefined"));
            }
            return Ok(());
        }
        if self.user_macros >= self.limits.macros {
            let message = format!("more than {} macros", self.limits.macros);
            return Err(self.error(&name, message));
        }
        self.user_macros += 1;
        self.macros.insert(name.name, new);
        Ok(())
    }

    /// The parameter list of a function-like `#define`, after its `(`.
    fn macro_params(&mut self) -> Result<Vec<NameId>, Diagnostic> {
        let mut params: Vec<NameId> = Vec::new();
        let first = self.line_token()?;
        if first.is_punct(Punct::RParen) {
            return Ok(params);
        }
        let mut t = first;
        loop {
            if t.kind != PpKind::Ident {
                return Err(self.error(&t, "unexpected token"));
            }
            if params.contains(&t.name) {
                return Err(self.error(&t, "duplicate macro parameter name"));
            }
            if params.len() >= self.limits.macro_parameters {
                let message = format!(
                    "more than {} macro parameters",
                    self.limits.macro_parameters
                );
                return Err(self.error(&t, message));
            }
            params.push(t.name);
            let sep = self.line_token()?;
            if sep.is_punct(Punct::RParen) {
                return Ok(params);
            }
            if !sep.is_punct(Punct::Comma) {
                return Err(self.error(&sep, "unexpected token"));
            }
            t = self.line_token()?;
        }
    }

    /// `#undef`. A name that is not defined is no error, nor a `GL_` name
    /// (measured).
    fn undef(&mut self) -> Result<(), Diagnostic> {
        let name = self.line_token()?;
        if name.kind != PpKind::Ident {
            return Err(self.error(&name, "unexpected token"));
        }
        if self
            .macros
            .get(&name.name)
            .is_some_and(|m| m.kind != MacroKind::User)
        {
            return Err(self.error(&name, "predefined macro undefined"));
        }
        if name.name == self.words.defined {
            return Err(self.error(&name, "macro name is reserved"));
        }
        let end = self.line_token()?;
        if !matches!(end.kind, PpKind::Newline | PpKind::Eof) {
            return Err(self.error(&end, "unexpected token"));
        }
        if self.macros.remove(&name.name).is_some() {
            self.user_macros -= 1;
        }
        Ok(())
    }

    /// `#error`: the message is the rest of the line (Chromium keeps the
    /// space after `error`, measured).
    fn error_directive(&mut self, name: &PpToken) -> Result<(), Diagnostic> {
        let mut message = String::new();
        loop {
            let t = self.lex()?;
            if matches!(t.kind, PpKind::Newline | PpKind::Eof) {
                break;
            }
            if t.has(LEADING_SPACE) {
                message.push(' ');
            }
            message.push_str(&t.text(&self.names));
        }
        Err(error_at(name, "", message))
    }

    /// The tokens of a directive line without expansion.
    fn raw_line(&mut self) -> Result<Vec<PpToken>, Diagnostic> {
        let mut out = Vec::new();
        loop {
            let t = self.line_token()?;
            if matches!(t.kind, PpKind::Newline | PpKind::Eof) {
                return Ok(out);
            }
            out.push(t);
        }
    }

    /// `#pragma` (§3.5, §4.6.1). Not macro-expanded.
    fn pragma(&mut self) -> Result<(), Diagnostic> {
        let toks = self.raw_line()?;
        let Some(first) = toks.first() else {
            return Ok(());
        };
        let words: Vec<String> = toks
            .iter()
            .map(|t| t.text(&self.names).into_owned())
            .collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["STDGL", "invariant", "(", "all", ")"] => {
                // GLSL ES 1.00 has the pragma in both stages (measured).
                if self.stage == Stage::Fragment && self.version == Version::Es300 {
                    return Err(error_at(
                        &toks[1],
                        "invariant",
                        "#pragma STDGL invariant(all) can not be used in fragment shader",
                    ));
                }
                self.invariant_all = true;
            }
            ["STDGL", ..] | ["optimize" | "debug", "(", "on" | "off", ")"] => {}
            ["optimize" | "debug", "(", _, ..] => {
                return Err(self.error(&toks[2], "invalid pragma value - 'on' or 'off' expected"));
            }
            _ => self.warnings.push(Diagnostic::warning(
                first.loc,
                first.offset,
                first.text(&self.names),
                "unrecognized pragma",
            )),
        }
        Ok(())
    }

    /// `#extension NAME : BEHAVIOR` (§3.5; Chromium, measured). GLSL ES
    /// 3.00 has no extension in swb; GLSL ES 1.00 in a WebGL 1 context has
    /// those that the context enabled. No macro expansion on the line.
    fn extension(&mut self, directive: &PpToken) -> Result<(), Diagnostic> {
        let late = self.extension_place(directive)?;
        let name = self.line_token()?;
        if matches!(name.kind, PpKind::Newline | PpKind::Eof) && self.version == Version::Es100 {
            return Err(error_at(directive, "\n", "invalid extension directive"));
        }
        if name.kind != PpKind::Ident {
            return Err(self.error(&name, "unexpected token"));
        }
        let colon = self.line_token()?;
        if !colon.is_punct(Punct::Colon) {
            return Err(self.error(&colon, "unexpected token"));
        }
        let behavior = self.line_token()?;
        let behavior_text = self.names.text(behavior.name);
        let behavior_text = if behavior.kind == PpKind::Ident {
            behavior_text
        } else {
            ""
        };
        let state = match behavior_text {
            "require" | "enable" => Behavior::Enabled,
            "warn" => Behavior::Warn,
            "disable" => Behavior::Disabled,
            _ => return Err(self.error(&name, "behavior invalid")),
        };
        if late && state == Behavior::Disabled {
            // A WebGL 1 context takes a late directive with a warning, but
            // not one that disables (Chromium, measured: probe case
            // `webgl1-late-extensions`).
            self.warnings.pop();
            let message = "extension directive with disable behavior must occur before any non-preprocessor tokens";
            return Err(error_at(directive, "\n", message));
        }
        let require = behavior_text == "require";
        let behavior_text = behavior_text.to_owned();
        let end = self.line_token()?;
        if !matches!(end.kind, PpKind::Newline | PpKind::Eof) {
            return Err(self.error(&end, "unexpected token"));
        }
        let text = self.names.text(name.name);
        if text == "all" {
            if state == Behavior::Enabled {
                let message = format!("extension cannot have '{behavior_text}' behavior");
                return Err(self.error(&name, message));
            }
            for (k, e) in Extension::ALL.into_iter().enumerate() {
                if self.has_extension(e) {
                    self.behaviors[k] = state;
                }
            }
            return Ok(());
        }
        let known = Extension::ALL
            .into_iter()
            .position(|e| e.name() == text && self.has_extension(e));
        match known {
            Some(k) => self.behaviors[k] = state,
            None if require => return Err(self.error(&name, "extension is not supported")),
            None => {
                let w = Diagnostic::warning(
                    name.loc,
                    name.offset,
                    self.names.text(name.name),
                    "extension is not supported",
                );
                self.warnings.push(w);
            }
        }
        Ok(())
    }

    /// Whether a shader of this version and context can use the extension.
    fn has_extension(&self, e: Extension) -> bool {
        self.version == Version::Es100 && self.limits.webgl1 && e.available(self.limits)
    }

    /// `#extension` after a token that is not part of a directive: an error
    /// in a WebGL 2 context, a warning in a WebGL 1 context (WebGL 2
    /// §6.24; Chromium, measured). True when it gave the warning (the last
    /// of the warnings).
    fn extension_place(&mut self, directive: &PpToken) -> Result<bool, Diagnostic> {
        if !self.seen_text {
            return Ok(false);
        }
        let message = match (self.version, self.limits.webgl1) {
            (Version::Es300, _) => {
                "extension directive must occur before any non-preprocessor tokens in ESSL3"
            }
            (Version::Es100, false) => {
                "extension directive must occur before any non-preprocessor tokens in ESSL1"
            }
            (Version::Es100, true) => {
                self.warnings.push(Diagnostic::warning(
                    directive.loc,
                    directive.offset,
                    "\n",
                    "extension directive should occur before any non-preprocessor tokens",
                ));
                return Ok(true);
            }
        };
        Err(error_at(directive, "\n", message))
    }

    /// `#line N` and `#line N S`: the next line is N (GLSL ES 3.00 rule,
    /// measured), the source string S.
    fn line_directive(&mut self, directive: &PpToken) -> Result<(), Diagnostic> {
        let toks = self.expression_line()?;
        let mut p = ExprParser::new(&toks, &self.names, self.limits.nesting);
        let invalid = |t: &PpToken, names: &Names| {
            Diagnostic::error(t.loc, t.offset, t.text(names), "invalid line directive")
        };
        if p.at_end() {
            return Err(invalid(&p.current(), &self.names));
        }
        let line = p.expression()?;
        let string = if p.at_end() {
            None
        } else {
            Some(p.expression()?)
        };
        if !p.at_end() {
            return Err(invalid(&p.current(), &self.names));
        }
        if line < 0 || string.is_some_and(|s| s < 0) {
            return Err(invalid(directive, &self.names));
        }
        self.lexer.line_offset = i64::from(line) - i64::from(self.lexer.physical_line());
        if let Some(s) = string {
            self.lexer.string = i64::from(s);
        }
        Ok(())
    }
}

/// An error at a token with a given token text.
fn error_at(t: &PpToken, token: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(t.loc, t.offset, token, message)
}

/// The static spelling of a known directive name, else "".
fn directive_name(text: &str) -> &'static str {
    const NAMES: [&str; 13] = [
        "if",
        "ifdef",
        "ifndef",
        "elif",
        "else",
        "endif",
        "define",
        "undef",
        "error",
        "pragma",
        "extension",
        "line",
        "version",
    ];
    NAMES.iter().find(|&&n| n == text).copied().unwrap_or("")
}

/// Whether two definitions of one macro are the same (C++ rule: the same
/// parameters and the same replacement tokens with the same spacing).
fn same_definition(a: &Macro, b: &Macro) -> bool {
    a.kind == b.kind
        && a.params == b.params
        && a.body.len() == b.body.len()
        && a.body.iter().zip(&b.body).all(|(x, y)| {
            x.kind == y.kind && x.name == y.name && x.has(LEADING_SPACE) == y.has(LEADING_SPACE)
        })
}

#[cfg(test)]
mod tests;
