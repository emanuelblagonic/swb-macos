//! The parser: hand-written recursive descent for the grammar of GLSL ES
//! 3.00 §9 (ADR 0061 section 2, "Parser";
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! It pulls tokens from the preprocessor one at a time and only when it
//! needs the next one, so a directive runs when the parser reaches it. An
//! error that the preprocessor or the token conversion finds waits in the
//! look-ahead slot until the parser reaches that token: an error that the
//! parser or the hook finds earlier in the source comes first. The grammar's
//! ambiguities (constructors and declarations that start with a type name)
//! are resolved by asking the scopes whether an identifier names a type. One
//! counter bounds all recursion (`Limits::nesting`). Each completed unit
//! goes to the hooks of `sema/`.
//!
//! This module holds the token stream, the declarations and the types;
//! `expr.rs` the expressions, `stmt.rs` the statements.

mod expr;
mod stmt;

use crate::diag::{Diagnostic, Location};
use crate::limits::Limits;
use crate::pp::lexer::Punct;
use crate::pp::{Preprocessor, Start};
use crate::sema::{Declared, Sema, Symbol};
use crate::token::{Keyword, Tok, Token, convert};
use crate::tree::{
    ArraySize, DeclId, DeclKind, Direction, External, FullType, Function, FunctionId,
    Interpolation, LayoutId, Member, Param, Qualifiers, Storage, StructDef, TypeBase, TypeSpec,
    VarDecl,
};
use crate::{Stage, Version};

/// The look-ahead slot.
enum Slot {
    Token(Token),
    Error(Diagnostic),
}

/// Where a declaration is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Global,
    Local,
}

/// What a declaration at global scope turned out to be.
enum Declaration {
    Decl(DeclId),
    Function(FunctionId),
}

/// A qualifier as written, before the order is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Qual {
    Invariant,
    Interpolation(Interpolation),
    Centroid,
    Storage(Storage),
    Layout,
}

/// The parser of one shader.
pub(crate) struct Parser<'a> {
    pp: Preprocessor<'a>,
    slot: Option<Slot>,
    pub(crate) tree: crate::tree::Tree,
    sema: Sema<'a>,
    limits: &'a Limits,
    depth: usize,
    /// Inside the members of a struct (an embedded struct definition is an
    /// error).
    in_struct: bool,
    /// GLSL ES 1.00: a precision qualifier that `qualifiers` read with the
    /// other qualifiers, for the type specifier that follows.
    taken_precision: Option<crate::tree::Precision>,
    /// The type specifier that comes next is that of a constructor in an
    /// expression (for the messages of GLSL ES 1.00).
    constructor_type: bool,
}

impl<'a> Parser<'a> {
    pub(crate) fn new(src: &'a str, stage: Stage, limits: &'a Limits) -> Self {
        Self {
            pp: Preprocessor::new(src, stage, limits),
            slot: None,
            tree: crate::tree::Tree::default(),
            sema: Sema::new(limits, stage),
            limits,
            depth: 0,
            in_struct: false,
            taken_precision: None,
            constructor_type: false,
        }
    }

    /// The language version of the source, after `run`.
    pub(crate) fn version(&self) -> Version {
        self.pp.version
    }

    fn essl1(&self) -> bool {
        self.pp.version == Version::Es100
    }

    /// Parses the whole shader.
    pub(crate) fn run(&mut self) -> Result<(), Diagnostic> {
        let start = self.pp.start()?;
        self.sema.set_version(self.pp.version);
        match start {
            Start::Version300 | Start::Essl1 => self.translation_unit(),
            Start::Empty => Err(empty_source()),
        }
    }

    /// The tree, with its names, the warnings and the results of the
    /// semantic checks.
    pub(crate) fn finish(mut self) -> (crate::tree::Tree, Vec<Diagnostic>, crate::types::Info) {
        self.tree.names = std::mem::take(&mut self.pp.names);
        self.tree.invariant_all = self.pp.invariant_all;
        let mut warnings = std::mem::take(&mut self.pp.warnings);
        warnings.append(&mut self.sema.warnings);
        warnings.sort_by_key(|w| w.offset);
        let info = self.sema.into_info(&self.tree.names);
        (self.tree, warnings, info)
    }

    // ----- The token stream -----

    fn fill(&mut self) {
        if self.slot.is_some() {
            return;
        }
        let version = self.pp.version;
        let slot = match self.pp.next() {
            Ok(t) => match convert(&t, &self.pp.names, &mut self.pp.warnings, version) {
                Ok(token) => Slot::Token(token),
                Err(e) => Slot::Error(e),
            },
            Err(e) => Slot::Error(e),
        };
        // An `#extension` line before this token changed the state (GLSL ES
        // 1.00 §3.4).
        self.sema.behaviors = self.pp.behaviors;
        self.slot = Some(slot);
    }

    /// The kind of the next token.
    fn peek(&mut self) -> Tok {
        self.fill();
        match &self.slot {
            Some(Slot::Token(t)) => t.tok,
            _ => Tok::Error,
        }
    }

    fn peek_is(&mut self, p: Punct) -> bool {
        self.peek() == Tok::Punct(p)
    }

    fn peek_kw(&mut self, k: Keyword) -> bool {
        self.peek() == Tok::Kw(k)
    }

    /// The place of the next token (for an error slot: of its diagnostic).
    fn here(&mut self) -> (Location, usize) {
        self.fill();
        match &self.slot {
            Some(Slot::Token(t)) => (t.loc, t.offset),
            Some(Slot::Error(e)) => (e.location.unwrap_or(Location::NOWHERE), e.offset),
            None => (Location::NOWHERE, 0),
        }
    }

    /// Takes the next token. Call only after `peek` showed a token.
    fn bump(&mut self) -> Token {
        self.fill();
        match self.slot.take() {
            Some(Slot::Token(t)) => t,
            other => {
                self.slot = other;
                Token {
                    tok: Tok::Error,
                    loc: Location::NOWHERE,
                    offset: 0,
                    name: crate::names::NameId(0),
                }
            }
        }
    }

    /// The error at the next token: the waiting diagnostic of an error
    /// slot, else a syntax error (Chromium's message).
    fn unexpected(&mut self) -> Diagnostic {
        self.fill();
        match self.slot.take() {
            Some(Slot::Error(e)) => e,
            Some(Slot::Token(t)) => {
                Diagnostic::error(t.loc, t.offset, t.text(&self.pp.names), "syntax error")
            }
            None => Diagnostic::unplaced("syntax error"),
        }
    }

    fn expect(&mut self, p: Punct) -> Result<Token, Diagnostic> {
        if self.peek_is(p) {
            Ok(self.bump())
        } else {
            Err(self.unexpected())
        }
    }

    /// An identifier being declared. It may be a type name of an outer
    /// scope, which the declaration hides (GLSL ES 3.00 §4.2.2).
    fn expect_name(&mut self) -> Result<Declared, Diagnostic> {
        match self.peek() {
            Tok::Ident(n) => {
                let t = self.bump();
                Ok(Declared {
                    name: n,
                    loc: t.loc,
                    offset: t.offset,
                })
            }
            _ => Err(self.unexpected()),
        }
    }

    /// Enters one level of recursion.
    fn enter(&mut self) -> Result<(), Diagnostic> {
        self.depth += 1;
        if self.depth > self.limits.nesting {
            let (loc, offset) = self.here();
            let token = match &self.slot {
                Some(Slot::Token(t)) => t.text(&self.pp.names),
                _ => String::new(),
            };
            let message = format!(
                "expressions, statements and blocks nest deeper than the limit of {} levels",
                self.limits.nesting
            );
            return Err(Diagnostic::error(loc, offset, token, message));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn check_name(&self, d: Declared) -> Result<(), Diagnostic> {
        Sema::check_declared_name(&self.pp.names, d, self.essl1())
    }

    /// Reads a parenthesized list up to its `)`, without a check.
    fn skip_parameters(&mut self) -> Result<(), Diagnostic> {
        self.expect(Punct::LParen)?;
        let mut depth = 1_u32;
        while depth > 0 {
            match self.peek() {
                Tok::Punct(Punct::LParen) => depth += 1,
                Tok::Punct(Punct::RParen) => depth -= 1,
                Tok::Eof | Tok::Error => return Err(self.unexpected()),
                _ => {}
            }
            self.bump();
        }
        Ok(())
    }

    // ----- Translation unit -----

    fn translation_unit(&mut self) -> Result<(), Diagnostic> {
        if self.peek() == Tok::Eof {
            return Err(empty_source());
        }
        while self.peek() != Tok::Eof {
            let external = match self.declaration(Place::Global)? {
                Declaration::Decl(d) => External::Decl(d),
                Declaration::Function(f) => External::Function(f),
            };
            self.tree.external.push(external);
        }
        self.sema.finish(self.pp.invariant_all)
    }

    /// Whether the next token starts a declaration and not an expression:
    /// a qualifier, `precision`, `struct`, or `invariant`.
    fn starts_declaration(&mut self) -> bool {
        matches!(
            self.peek(),
            Tok::Kw(
                Keyword::Const
                    | Keyword::Uniform
                    | Keyword::Layout
                    | Keyword::Centroid
                    | Keyword::Flat
                    | Keyword::Smooth
                    | Keyword::In
                    | Keyword::Out
                    | Keyword::InOut
                    | Keyword::Invariant
                    | Keyword::PrecisionStmt
                    | Keyword::Struct
                    | Keyword::Attribute
                    | Keyword::Varying
            )
        )
    }

    /// Whether the next token is the name of an interface block: an
    /// identifier that is not a type name, after qualifiers.
    fn starts_block(&mut self) -> bool {
        matches!(self.peek(), Tok::Ident(n) if self.sema.type_name(n).is_none())
    }

    /// Whether the next token starts a type specifier.
    fn starts_type(&mut self) -> bool {
        match self.peek() {
            Tok::Kw(
                Keyword::Type(_)
                | Keyword::Precision(_)
                | Keyword::Struct
                | Keyword::ExtensionType { .. },
            ) => true,
            Tok::Ident(n) => self.sema.type_name(n).is_some(),
            _ => false,
        }
    }

    /// A declaration (GLSL ES 3.00 §9 `declaration`), or at global scope a
    /// function definition.
    fn declaration(&mut self, place: Place) -> Result<Declaration, Diagnostic> {
        let (loc, offset) = self.here();
        if self.peek_kw(Keyword::PrecisionStmt) {
            return self.precision_declaration().map(Declaration::Decl);
        }
        let (quals, storage_token) = self.qualifiers()?;
        if quals.invariant
            && quals.storage.is_none()
            && quals.interpolation.is_none()
            && quals.layout.is_empty()
            && matches!(self.peek(), Tok::Ident(n) if self.sema.type_name(n).is_none())
        {
            return self
                .invariant_declaration(loc, offset)
                .map(Declaration::Decl);
        }
        if !quals.is_empty() {
            check_qualifier_combination(&quals, offset)?;
            if self.peek_is(Punct::Semicolon) {
                self.bump();
                return self
                    .add_decl(DeclKind::Qualifiers(quals), loc, offset)
                    .map(Declaration::Decl);
            }
            if self.starts_block() {
                if self.essl1() {
                    return Err(self.essl1_not_a_type());
                }
                return self
                    .interface_block(&quals, storage_token, loc, offset)
                    .map(Declaration::Decl);
            }
        }
        // `uniform highp Name {`: Chromium takes a precision before the
        // name of a block (measured).
        let (spec_loc, _) = self.here();
        let precision = self.precision_qualifier();
        if precision.is_some() && self.essl1() && self.starts_block() {
            return Err(self.essl1_not_a_type());
        }
        if precision.is_some() && !quals.is_empty() && self.starts_block() {
            return self
                .interface_block(&quals, storage_token, loc, offset)
                .map(Declaration::Decl);
        }
        let spec = self.type_specifier_after(spec_loc, precision)?;
        self.declaration_after_type(
            FullType {
                qualifiers: quals,
                spec,
            },
            place,
            loc,
            offset,
        )
    }

    /// GLSL ES 1.00: the error for an identifier that is not a type name
    /// after a qualifier or a precision (Chromium, measured): the grammar
    /// takes the identifier as a type name and fails at the token after
    /// it; before `{` it is an interface block.
    fn essl1_not_a_type(&mut self) -> Diagnostic {
        let name = self.bump();
        if self.peek_is(Punct::LBrace) {
            return Diagnostic::error(
                name.loc,
                name.offset,
                name.text(&self.pp.names),
                "interface blocks supported in GLSL ES 3.00 and above only",
            );
        }
        self.unexpected()
    }

    /// The rest of a declaration after its type: no declarator, a function,
    /// or a list of declarators.
    fn declaration_after_type(
        &mut self,
        ty: FullType,
        place: Place,
        loc: Location,
        offset: usize,
    ) -> Result<Declaration, Diagnostic> {
        if self.peek_is(Punct::Semicolon) {
            self.bump();
            let kind = DeclKind::Variables {
                ty,
                vars: Vec::new(),
            };
            return self.add_decl(kind, loc, offset).map(Declaration::Decl);
        }
        // `float, a;`: an empty declarator before the list. The grammar
        // has none (GLSL ES 3.00 §9); Chromium compiles it in both
        // versions (measured), and pages of the Khronos tests have it.
        let empty_first = self.peek_is(Punct::Comma);
        if empty_first {
            self.bump();
        }
        let name = self.expect_name()?;
        if self.peek_is(Punct::LParen) && !empty_first {
            if place == Place::Local {
                if self.essl1() {
                    // Chromium has the message of the prototype at its end
                    // (measured): a `{` after the header comes first.
                    self.skip_parameters()?;
                    if !self.peek_is(Punct::Semicolon) {
                        return Err(self.unexpected());
                    }
                }
                // Chromium's message (measured).
                return Err(Diagnostic::error(
                    name.loc,
                    name.offset,
                    "function",
                    "local function prototype declarations are not allowed",
                ));
            }
            return self.function(ty, name, loc, offset);
        }
        self.check_name(name)?;
        let dt = self
            .sema
            .begin_variables(&self.tree, &self.pp.names, &ty, loc, offset)?;
        let vars = self.declarators(name, &dt)?;
        self.expect(Punct::Semicolon)?;
        self.add_decl(DeclKind::Variables { ty, vars }, loc, offset)
            .map(Declaration::Decl)
    }

    /// Adds a declaration and calls the hook.
    fn add_decl(
        &mut self,
        kind: DeclKind,
        loc: Location,
        offset: usize,
    ) -> Result<DeclId, Diagnostic> {
        let id = self.tree.add_decl(kind, loc, offset);
        self.sema.decl(&self.tree, &self.pp.names, id)?;
        Ok(id)
    }

    /// `name [N] = init, name2, ...` after the first name. Each name is in
    /// scope after its initializer (GLSL ES 3.00 §4.2.2).
    fn declarators(
        &mut self,
        first: Declared,
        dt: &crate::sema::DeclType,
    ) -> Result<Vec<VarDecl>, Diagnostic> {
        let mut vars = Vec::new();
        let mut name = first;
        loop {
            let (bracket_loc, bracket_offset) = self.here();
            let array = self.array_suffix()?;
            if self.essl1() && array.is_some() && self.peek_is(Punct::LBracket) {
                // Chromium's message (measured).
                return Err(Diagnostic::error(
                    bracket_loc,
                    bracket_offset,
                    "[]",
                    "arrays of arrays supported in GLSL ES 3.10 and above only",
                ));
            }
            if self.essl1() && array == Some(ArraySize::Unsized) {
                // Chromium's message (measured).
                return Err(Diagnostic::error(
                    bracket_loc,
                    bracket_offset,
                    "[]",
                    "implicitly sized array supported in GLSL ES 3.00 and above only",
                ));
            }
            let init = if self.peek_is(Punct::Assign) {
                self.bump();
                let init = self.assignment()?;
                if self.essl1() && array.is_some() {
                    // Chromium's message, after the initializer (measured).
                    return Err(Diagnostic::error(
                        bracket_loc,
                        bracket_offset,
                        "[]",
                        "first-class arrays (array initializer) supported in GLSL ES 3.00 and above only",
                    ));
                }
                Some(init)
            } else {
                if array == Some(ArraySize::Unsized) {
                    // The grammar needs an initializer; Chromium's message
                    // (measured).
                    return Err(Diagnostic::error(
                        name.loc,
                        name.offset,
                        self.pp.names.text(name.name),
                        "implicitly sized arrays only allowed for tessellation shaders or geometry shader inputs",
                    ));
                }
                None
            };
            let mut var = VarDecl {
                name: name.name,
                array,
                init,
                loc: name.loc,
                offset: name.offset,
                var: 0,
            };
            var.var = self
                .sema
                .declare_variable(&self.tree, &self.pp.names, dt, &var)?;
            vars.push(var);
            if !self.peek_is(Punct::Comma) {
                return Ok(vars);
            }
            self.bump();
            name = self.expect_name()?;
            self.check_name(name)?;
        }
    }

    /// `[ ]` or `[ constant_expression ]`, if there.
    fn array_suffix(&mut self) -> Result<Option<ArraySize>, Diagnostic> {
        if !self.peek_is(Punct::LBracket) {
            return Ok(None);
        }
        self.bump();
        if self.peek_is(Punct::RBracket) {
            self.bump();
            return Ok(Some(ArraySize::Unsized));
        }
        let size = self.constant_expression()?;
        self.expect(Punct::RBracket)?;
        Ok(Some(ArraySize::Sized(size)))
    }

    /// `precision lowp float;`.
    fn precision_declaration(&mut self) -> Result<DeclId, Diagnostic> {
        let start = self.bump();
        let Tok::Kw(Keyword::Precision(precision)) = self.peek() else {
            return Err(self.unexpected());
        };
        self.bump();
        let spec = self.type_specifier(false)?;
        self.expect(Punct::Semicolon)?;
        self.add_decl(
            DeclKind::Precision { precision, spec },
            start.loc,
            start.offset,
        )
    }

    /// `invariant a, b;` (GLSL ES 3.00 §4.6.1): names of outputs, built-ins
    /// included, so no name check.
    fn invariant_declaration(
        &mut self,
        loc: Location,
        offset: usize,
    ) -> Result<DeclId, Diagnostic> {
        let mut names = Vec::new();
        loop {
            let name = self.expect_name()?;
            names.push((name.name, name.loc));
            if !self.peek_is(Punct::Comma) {
                break;
            }
            self.bump();
        }
        self.expect(Punct::Semicolon)?;
        self.add_decl(DeclKind::Invariant { names }, loc, offset)
    }

    /// The error for a second `[` after an array size (Chromium's message,
    /// probe case `uniform-block-compile`).
    fn arrays_of_arrays(&mut self) -> Diagnostic {
        let (loc, offset) = self.here();
        Diagnostic::error(
            loc,
            offset,
            "[]",
            "arrays of arrays supported in GLSL ES 3.10 and above only",
        )
    }

    /// `QUALIFIERS Name { members } [instance [N]];`: a uniform block (GLSL
    /// ES 3.00 §4.3.7, §9 `interface_block`); the block name is next. GLSL
    /// ES 3.00 has no other interface blocks (Chromium's message,
    /// measured).
    fn interface_block(
        &mut self,
        quals: &Qualifiers,
        storage: Option<Token>,
        loc: Location,
        offset: usize,
    ) -> Result<DeclId, Diagnostic> {
        let name = self.expect_name()?;
        if !self.peek_is(Punct::LBrace) {
            return Err(self.unexpected());
        }
        match (quals.storage, storage) {
            (Some(Storage::Uniform), _) => {}
            (Some(_), Some(t)) => {
                return Err(Diagnostic::error(
                    t.loc,
                    t.offset,
                    t.text(&self.pp.names),
                    "invalid qualifier: interface blocks must be uniform in version lower than GLSL ES 3.10",
                ));
            }
            _ => return Err(self.unexpected()),
        }
        self.check_name(name)?;
        let row_major = self.sema.begin_block(&self.pp.names, quals, name)?;
        self.bump();
        self.enter()?;
        self.in_struct = true;
        let members = self.struct_members(false);
        self.in_struct = false;
        let (members, _) = members?;
        self.leave();
        let instance = match self.peek() {
            Tok::Ident(_) => {
                let d = self.expect_name()?;
                self.check_name(d)?;
                Some(d)
            }
            _ => None,
        };
        let (array_loc, _) = self.here();
        let array = match instance {
            Some(_) => self.array_suffix()?,
            None => None,
        };
        if array.is_some() && self.peek_is(Punct::LBracket) {
            return Err(self.arrays_of_arrays());
        }
        let parsed = crate::sema::BlockParse {
            name,
            row_major,
            members: &members,
            instance,
            array,
            array_loc,
        };
        let block = self
            .sema
            .block_defined(&self.tree, &self.pp.names, &parsed)?;
        self.expect(Punct::Semicolon)?;
        self.add_decl(DeclKind::Block(block), loc, offset)
    }

    // ----- Qualifiers -----

    /// The qualifiers before a type, in any order; the storage qualifier's
    /// token comes back for messages.
    fn qualifiers(&mut self) -> Result<(Qualifiers, Option<Token>), Diagnostic> {
        if self.essl1() {
            return self.essl1_qualifiers();
        }
        let mut seq: Vec<(Qual, Token)> = Vec::new();
        let mut layout = Vec::new();
        loop {
            let qual = match self.peek() {
                Tok::Kw(Keyword::Invariant) => Qual::Invariant,
                Tok::Kw(Keyword::Smooth) => Qual::Interpolation(Interpolation::Smooth),
                Tok::Kw(Keyword::Flat) => Qual::Interpolation(Interpolation::Flat),
                Tok::Kw(Keyword::Centroid) => Qual::Centroid,
                Tok::Kw(Keyword::Const) => Qual::Storage(Storage::Const),
                Tok::Kw(Keyword::In) => Qual::Storage(Storage::In),
                Tok::Kw(Keyword::Out) => Qual::Storage(Storage::Out),
                Tok::Kw(Keyword::Uniform) => Qual::Storage(Storage::Uniform),
                Tok::Kw(Keyword::Layout) => Qual::Layout,
                _ => break,
            };
            let t = self.bump();
            if qual == Qual::Layout {
                if !layout.is_empty() {
                    return Err(qualifier_error(
                        &t,
                        "The layout qualifier specified multiple times.",
                    ));
                }
                layout = self.layout_ids()?;
            }
            seq.push((qual, t));
        }
        order_qualifiers(&seq, layout)
    }

    /// The qualifiers of GLSL ES 1.00 (§4.3, §4.5.2, §4.6.1; Chromium's
    /// messages, measured): `invariant` first, one storage qualifier, then
    /// a precision, which is kept for the type specifier. `in`, `out` and
    /// `inout` qualify parameters only.
    fn essl1_qualifiers(&mut self) -> Result<(Qualifiers, Option<Token>), Diagnostic> {
        let mut q = Qualifiers::default();
        let mut storage_token = None;
        let mut precision = None;
        loop {
            let first = q.loc.is_none() && precision.is_none();
            let storage = match self.peek() {
                Tok::Kw(Keyword::Invariant) => {
                    let t = self.bump();
                    if !first {
                        let m = "The invariant qualifier has to be first in the expression.";
                        return Err(qualifier_error(&t, m));
                    }
                    q.invariant = true;
                    q.loc = Some(t.loc);
                    continue;
                }
                Tok::Kw(Keyword::Precision(p)) => {
                    let t = self.bump();
                    if precision.is_some() {
                        let m = "The precision qualifier specified multiple times.";
                        return Err(qualifier_error(&t, m));
                    }
                    precision = Some(p);
                    continue;
                }
                Tok::Kw(Keyword::Const) => Storage::Const,
                Tok::Kw(Keyword::Uniform) => Storage::Uniform,
                Tok::Kw(Keyword::Attribute) => Storage::Attribute,
                Tok::Kw(Keyword::Varying) => Storage::Varying,
                Tok::Kw(Keyword::In | Keyword::Out | Keyword::InOut) => {
                    let t = self.bump();
                    return Err(Diagnostic::error(
                        t.loc,
                        t.offset,
                        t.text(&self.pp.names),
                        "storage qualifier supported in GLSL ES 3.00 and above only",
                    ));
                }
                _ => break,
            };
            let t = self.bump();
            if precision.is_some() {
                let m = "Precision qualifiers have to be after storage qualifiers.";
                return Err(qualifier_error(&t, m));
            }
            if q.storage.is_some() {
                return Err(Diagnostic::error(
                    t.loc,
                    t.offset,
                    t.text(&self.pp.names),
                    "invalid qualifier combination",
                ));
            }
            q.storage = Some(storage);
            q.loc = q.loc.or(Some(t.loc));
            storage_token = Some(t);
        }
        self.taken_precision = precision;
        Ok((q, storage_token))
    }

    /// `( id [= value], ... )` of `layout`.
    fn layout_ids(&mut self) -> Result<Vec<LayoutId>, Diagnostic> {
        self.expect(Punct::LParen)?;
        let mut ids = Vec::new();
        loop {
            let Tok::Ident(name) = self.peek() else {
                return Err(self.unexpected());
            };
            let t = self.bump();
            let value = if self.peek_is(Punct::Assign) {
                self.bump();
                match self.peek() {
                    Tok::Int(v) => {
                        self.bump();
                        Some(i64::from(v as i32))
                    }
                    Tok::Uint(v) => {
                        self.bump();
                        Some(i64::from(v))
                    }
                    _ => return Err(self.unexpected()),
                }
            } else {
                None
            };
            ids.push(LayoutId {
                name,
                value,
                loc: t.loc,
            });
            if self.peek_is(Punct::Comma) {
                self.bump();
                continue;
            }
            self.expect(Punct::RParen)?;
            return Ok(ids);
        }
    }

    // ----- Types -----

    /// A type specifier; `precision` false for `precision` statements
    /// (`type_specifier_no_prec`).
    fn type_specifier(&mut self, precision: bool) -> Result<TypeSpec, Diagnostic> {
        let (loc, _) = self.here();
        let prec = if precision {
            self.precision_qualifier()
        } else {
            None
        };
        self.type_specifier_after(loc, prec)
    }

    /// A precision qualifier, if it is next.
    fn precision_qualifier(&mut self) -> Option<crate::tree::Precision> {
        if let Some(p) = self.taken_precision.take() {
            return Some(p);
        }
        match self.peek() {
            Tok::Kw(Keyword::Precision(p)) => {
                self.bump();
                Some(p)
            }
            _ => None,
        }
    }

    /// GLSL ES 1.00: a second precision qualifier (Chromium's message,
    /// measured).
    fn one_precision(&mut self) -> Result<(), Diagnostic> {
        if self.essl1() && matches!(self.peek(), Tok::Kw(Keyword::Precision(_))) {
            let t = self.bump();
            let m = "The precision qualifier specified multiple times.";
            return Err(qualifier_error(&t, m));
        }
        Ok(())
    }

    /// The rest of a type specifier that starts at `loc`, after its
    /// precision qualifier `prec`.
    fn type_specifier_after(
        &mut self,
        loc: Location,
        prec: Option<crate::tree::Precision>,
    ) -> Result<TypeSpec, Diagnostic> {
        let constructor = std::mem::take(&mut self.constructor_type);
        if prec.is_some() {
            self.one_precision()?;
        }
        let base = match self.peek() {
            Tok::Kw(Keyword::Type(t)) => {
                self.bump();
                TypeBase::Basic(t)
            }
            Tok::Kw(Keyword::Struct) => TypeBase::StructDef(self.struct_specifier()?),
            Tok::Kw(Keyword::ExtensionType { extension, .. }) => {
                // Chromium's message (measured).
                let t = self.bump();
                let m = "extension is not supported";
                return Err(Diagnostic::error(t.loc, t.offset, extension, m));
            }
            Tok::Ident(n) => match self.sema.type_name(n) {
                Some(id) => {
                    self.bump();
                    TypeBase::StructRef(id)
                }
                None if self.essl1() && prec.is_some() => return Err(self.essl1_not_a_type()),
                None => return Err(self.unexpected()),
            },
            _ => return Err(self.unexpected()),
        };
        if self.essl1() && self.peek_is(Punct::LBracket) {
            // GLSL ES 1.00 has no array type specifier (Chromium's
            // message, measured).
            let (at, offset) = self.here();
            if constructor {
                let m = "array constructor supported in GLSL ES 3.00 and above only";
                return Err(Diagnostic::error(at, offset, "[]", m));
            }
            return Err(Diagnostic::error(
                loc,
                offset,
                "first-class array",
                "not supported",
            ));
        }
        let array = self.array_suffix()?;
        Ok(TypeSpec {
            precision: prec,
            base,
            array,
            loc,
        })
    }

    /// `struct [Name] { members }` (GLSL ES 3.00 §4.1.8).
    fn struct_specifier(&mut self) -> Result<crate::tree::StructId, Diagnostic> {
        let start = self.bump();
        if self.in_struct {
            // Chromium's message (measured).
            return Err(Diagnostic::error(
                start.loc,
                start.offset,
                "struct",
                "Embedded struct definitions are not allowed",
            ));
        }
        let name = match self.peek() {
            Tok::Ident(n) => {
                let t = self.bump();
                Some(Declared {
                    name: n,
                    loc: t.loc,
                    offset: t.offset,
                })
            }
            _ => None,
        };
        self.expect(Punct::LBrace)?;
        self.enter()?;
        self.in_struct = true;
        let members = self.struct_members(true);
        self.in_struct = false;
        let (members, depth) = members?;
        self.leave();
        // The name is checked after the members, as in Chromium
        // (measured: `struct S__T { float f__g; }` names `f__g`).
        if let Some(d) = name {
            self.check_name(d)?;
        }
        let name = name.map(|d| d.name);
        let id = self.tree.add_struct(StructDef {
            name,
            members,
            loc: start.loc,
        });
        self.sema
            .struct_defined(&self.tree, &self.pp.names, id, depth)?;
        if let Some(n) = name {
            self.sema.declare(n, Symbol::Type(id));
        }
        Ok(id)
    }

    /// The members of a struct or of a uniform block up to and with its
    /// `}`, and for a struct (`nesting`) its nesting level.
    fn struct_members(&mut self, nesting: bool) -> Result<(Vec<Member>, usize), Diagnostic> {
        let mut members = Vec::new();
        let mut depth = 1;
        loop {
            let (qualifiers, _) = self.qualifiers()?;
            let spec = self.type_specifier(true)?;
            let member_struct = match spec.base {
                TypeBase::StructDef(id) | TypeBase::StructRef(id) => Some(id),
                TypeBase::Basic(_) => None,
            };
            loop {
                let Tok::Ident(n) = self.peek() else {
                    return Err(self.unexpected());
                };
                let t = self.bump();
                let d = Declared {
                    name: n,
                    loc: t.loc,
                    offset: t.offset,
                };
                self.check_name(d)?;
                if let Some(id) = member_struct.filter(|_| nesting) {
                    let type_name = self.tree.struct_def(id).name;
                    depth = depth.max(self.sema.check_member_nesting(
                        &self.pp.names,
                        d,
                        id,
                        type_name,
                    )?);
                }
                let array = self.array_suffix()?;
                if !nesting && array.is_some() && self.peek_is(Punct::LBracket) {
                    return Err(self.arrays_of_arrays());
                }
                members.push(Member {
                    qualifiers: qualifiers.clone(),
                    spec,
                    name: n,
                    array,
                    loc: t.loc,
                });
                if !self.peek_is(Punct::Comma) {
                    break;
                }
                self.bump();
            }
            self.expect(Punct::Semicolon)?;
            if self.peek_is(Punct::RBrace) {
                self.bump();
                return Ok((members, depth));
            }
        }
    }

    // ----- Functions -----

    /// A function prototype or definition, after its name; `(` is next.
    fn function(
        &mut self,
        return_type: FullType,
        name: Declared,
        loc: Location,
        offset: usize,
    ) -> Result<Declaration, Diagnostic> {
        self.check_name(name)?;
        self.bump();
        self.sema.push_scope();
        let params = self.parameters()?;
        let definition = self.peek_is(Punct::LBrace);
        let info = self.sema.function_header(
            &self.tree,
            &self.pp.names,
            &return_type,
            name,
            definition,
        )?;
        let mut f = Function {
            return_type,
            name: name.name,
            params,
            body: None,
            loc: name.loc,
            offset: name.offset,
            info,
        };
        if self.peek_is(Punct::LBrace) {
            self.sema.begin_definition(&self.pp.names, name)?;
            f.body = Some(self.compound(false)?);
            self.sema.end_definition(&self.pp.names, name)?;
            self.sema.pop_scope();
            let id = self.tree.add_function(f);
            self.sema.function_done();
            return Ok(Declaration::Function(id));
        }
        self.sema.pop_scope();
        self.expect(Punct::Semicolon)?;
        let id = self.tree.add_function(f);
        self.sema.function_done();
        self.add_decl(DeclKind::Prototype(id), loc, offset)
            .map(Declaration::Decl)
    }

    /// `( params )`, the `(` taken.
    fn parameters(&mut self) -> Result<Vec<Param>, Diagnostic> {
        let mut params = Vec::new();
        if self.peek_is(Punct::RParen) {
            self.bump();
            return Ok(params);
        }
        loop {
            params.push(self.parameter()?);
            if self.peek_is(Punct::Comma) {
                self.bump();
                continue;
            }
            self.expect(Punct::RParen)?;
            return Ok(params);
        }
    }

    /// `[const] [in|out|inout] type [name [N]]` (GLSL ES 3.00 §9
    /// `parameter_declaration`).
    fn parameter(&mut self) -> Result<Param, Diagnostic> {
        let (loc, offset) = self.here();
        let is_const = self.peek_kw(Keyword::Const);
        if is_const {
            self.bump();
        }
        let direction = match self.peek() {
            Tok::Kw(Keyword::In) => Direction::In,
            Tok::Kw(Keyword::Out) => Direction::Out,
            Tok::Kw(Keyword::InOut) => Direction::InOut,
            _ => Direction::Default,
        };
        if direction != Direction::Default {
            self.bump();
        }
        let spec = self.type_specifier(true)?;
        let (name, array) = match self.peek() {
            Tok::Ident(n) => {
                let t = self.bump();
                self.check_name(Declared {
                    name: n,
                    loc: t.loc,
                    offset: t.offset,
                })?;
                // `parameter_declarator` has no `[]`.
                let array = if self.peek_is(Punct::LBracket) {
                    self.bump();
                    let size = self.constant_expression()?;
                    self.expect(Punct::RBracket)?;
                    Some(ArraySize::Sized(size))
                } else {
                    None
                };
                (Some(n), array)
            }
            _ => (None, None),
        };
        let mut param = Param {
            is_const,
            direction,
            spec,
            name,
            array,
            loc,
            var: None,
        };
        param.var = self
            .sema
            .param(&self.tree, &self.pp.names, &param, offset)?;
        Ok(param)
    }
}

/// Chromium's error for an empty translation unit (measured).
fn empty_source() -> Diagnostic {
    Diagnostic::error(Location::EMPTY_SOURCE, usize::MAX - 1, "", "syntax error")
}

/// The combinations that the grammar has no rule for: `invariant` needs a
/// storage qualifier (GLSL ES 3.00 §9 `type_qualifier`).
fn check_qualifier_combination(quals: &Qualifiers, offset: usize) -> Result<(), Diagnostic> {
    if quals.invariant && quals.storage.is_none() {
        let loc = quals.loc.unwrap_or(Location::NOWHERE);
        return Err(Diagnostic::error(
            loc,
            offset,
            "qualifier sequence",
            "The invariant qualifier needs a storage qualifier.",
        ));
    }
    Ok(())
}

/// A qualifier order error (Chromium's token and form, measured).
fn qualifier_error(t: &Token, message: &str) -> Diagnostic {
    Diagnostic::error(t.loc, t.offset, "qualifier sequence", message)
}

/// Checks the qualifier order of GLSL ES 3.00 §4.7 and §9 `type_qualifier`
/// (`invariant`, interpolation, storage; `layout` only before storage).
fn order_qualifiers(
    seq: &[(Qual, Token)],
    layout: Vec<LayoutId>,
) -> Result<(Qualifiers, Option<Token>), Diagnostic> {
    let mut q = Qualifiers {
        layout,
        loc: seq.first().map(|(_, t)| t.loc),
        ..Qualifiers::default()
    };
    let mut storage_token = None;
    let mut i = 0;
    let at = |i: usize| seq.get(i).map(|(qual, _)| *qual);
    if at(i) == Some(Qual::Invariant) {
        q.invariant = true;
        i += 1;
    }
    if let Some(Qual::Interpolation(m)) = at(i) {
        q.interpolation = Some(m);
        i += 1;
    }
    if at(i) == Some(Qual::Layout) && i == 0 {
        i += 1;
    }
    match at(i) {
        Some(Qual::Centroid) => {
            let storage = match at(i + 1) {
                Some(Qual::Storage(Storage::In)) => Storage::CentroidIn,
                Some(Qual::Storage(Storage::Out)) => Storage::CentroidOut,
                _ => {
                    let t = &seq[i].1;
                    return Err(qualifier_error(
                        t,
                        "centroid must be followed by in or out.",
                    ));
                }
            };
            q.storage = Some(storage);
            storage_token = Some(seq[i + 1].1);
            i += 2;
        }
        Some(Qual::Storage(s)) => {
            q.storage = Some(s);
            storage_token = Some(seq[i].1);
            i += 1;
        }
        _ => {}
    }
    if let Some((qual, t)) = seq.get(i) {
        let message = match qual {
            Qual::Invariant => "The invariant qualifier has to be first in the expression.",
            Qual::Interpolation(_) if q.interpolation.is_some() => {
                "Only one interpolation qualifier is allowed."
            }
            Qual::Interpolation(_) => {
                "Storage qualifiers have to be after interpolation qualifiers."
            }
            Qual::Layout => {
                "Layout qualifiers have to be first and come only before a storage qualifier."
            }
            Qual::Centroid | Qual::Storage(_) => "Only one storage qualifier is allowed.",
        };
        return Err(qualifier_error(t, message));
    }
    Ok((q, storage_token))
}

#[cfg(test)]
mod tests;
