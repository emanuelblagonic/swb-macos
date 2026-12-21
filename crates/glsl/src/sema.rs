//! The per-unit hook of the parser (ADR 0061 section 2, "Order of work").
//!
//! The parser calls it as it completes each expression node, declaration,
//! statement and function, and when it opens and closes a scope, so that
//! the first error in source order stops the compile. In step 4b it does
//! what the parser itself needs: the names of each scope, so that the
//! parser can tell type names from other identifiers (GLSL ES 3.00 §4.2,
//! one name space per scope); the names that a shader may not declare
//! (GLSL ES 3.00 §3.9, WebGL 2 §5.3, Chromium's `__` rule); the struct
//! nesting limit (WebGL 1 §6.22); the count of functions; `main`. Step 4c
//! adds the semantic rules (types, qualifiers, precision, constant folding,
//! statements, built-ins) in the same hooks.
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>

use std::collections::HashMap;

use crate::diag::{Diagnostic, Location};
use crate::limits::Limits;
use crate::names::{NameId, Names};
use crate::tree::{DeclId, ExprId, FunctionId, StmtId, StructId, Tree};

/// What a name of a scope is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Symbol {
    /// A struct type.
    Type(StructId),
    /// A variable or parameter.
    Variable,
    /// A function.
    Function,
}

/// A name being declared, with its place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Declared {
    pub(crate) name: NameId,
    pub(crate) loc: Location,
    pub(crate) offset: usize,
}

/// The state of the checks while the parser runs.
pub(crate) struct Sema<'a> {
    limits: &'a Limits,
    scopes: Vec<HashMap<NameId, Symbol>>,
    /// The nesting level of each struct of the tree (1 for a struct without
    /// struct members).
    struct_depth: Vec<usize>,
    definitions: usize,
    main_defined: bool,
}

impl<'a> Sema<'a> {
    pub(crate) fn new(limits: &'a Limits) -> Self {
        Self {
            limits,
            scopes: vec![HashMap::new()],
            struct_depth: Vec::new(),
            definitions: 0,
            main_defined: false,
        }
    }

    // ----- Scopes and names -----

    pub(crate) fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    pub(crate) fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    /// The struct that `name` names here, if it names a type: the innermost
    /// declaration of the name decides (a variable hides a type).
    pub(crate) fn type_name(&self, name: NameId) -> Option<StructId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|s| s.get(&name))
            .and_then(|s| match s {
                Symbol::Type(id) => Some(*id),
                _ => None,
            })
    }

    /// Records a name in the current scope (functions: in the global one).
    pub(crate) fn declare(&mut self, name: NameId, symbol: Symbol) {
        let scope = if symbol == Symbol::Function {
            self.scopes.first_mut()
        } else {
            self.scopes.last_mut()
        };
        if let Some(scope) = scope {
            scope.insert(name, symbol);
        }
    }

    /// The names that a shader may not declare: `gl_` (GLSL ES 3.00 §3.9),
    /// `webgl_` and `_webgl_` (WebGL 2 §5.3), and any name with `__`
    /// (Chromium, measured). Chromium's messages; the token is the prefix.
    pub(crate) fn check_declared_name(names: &Names, d: Declared) -> Result<(), Diagnostic> {
        let text = names.text(d.name);
        let error = |token: &str, message: &str| Diagnostic::error(d.loc, d.offset, token, message);
        for prefix in ["gl_", "webgl_", "_webgl_"] {
            if text.starts_with(prefix) {
                return Err(error(prefix, "reserved built-in name"));
            }
        }
        if text.contains("__") {
            return Err(error(
                text,
                "identifiers containing two consecutive underscores (__) are reserved as possible future keywords",
            ));
        }
        Ok(())
    }

    // ----- Structs -----

    /// The nesting level of a struct.
    pub(crate) fn struct_depth(&self, id: StructId) -> usize {
        self.struct_depth.get(id.index()).copied().unwrap_or(1)
    }

    /// The check of a struct member of struct type (WebGL 1 §6.22;
    /// Chromium's message, measured): the member makes its struct one level
    /// deeper than the member's type.
    pub(crate) fn check_member_nesting(
        &self,
        names: &Names,
        member: Declared,
        member_type: StructId,
        type_name: Option<NameId>,
    ) -> Result<usize, Diagnostic> {
        let depth = self.struct_depth(member_type) + 1;
        if depth > self.limits.struct_nesting {
            let type_name = type_name.map_or("", |n| names.text(n));
            let message = format!(
                "Reference of struct type {type_name} exceeds maximum allowed nesting level of {}",
                self.limits.struct_nesting
            );
            return Err(Diagnostic::error(
                member.loc,
                member.offset,
                names.text(member.name),
                message,
            ));
        }
        Ok(depth)
    }

    /// Records the nesting level of a new struct.
    pub(crate) fn struct_defined(&mut self, id: StructId, depth: usize) {
        if self.struct_depth.len() <= id.index() {
            self.struct_depth.resize(id.index() + 1, 1);
        }
        self.struct_depth[id.index()] = depth;
    }

    // ----- Functions -----

    /// The start of a function definition: counts it against the limit.
    pub(crate) fn begin_definition(
        &mut self,
        names: &Names,
        d: Declared,
    ) -> Result<(), Diagnostic> {
        self.definitions += 1;
        if self.definitions > self.limits.functions {
            let message = format!("more than {} functions", self.limits.functions);
            return Err(Diagnostic::error(
                d.loc,
                d.offset,
                names.text(d.name),
                message,
            ));
        }
        if names.text(d.name) == "main" {
            self.main_defined = true;
        }
        Ok(())
    }

    // ----- The hooks of completed units (step 4c fills them) -----

    /// An expression node is complete.
    #[allow(clippy::unused_self, clippy::unnecessary_wraps)]
    pub(crate) fn expr(
        &mut self,
        _tree: &Tree,
        _names: &Names,
        _id: ExprId,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// A declaration is complete.
    #[allow(clippy::unused_self, clippy::unnecessary_wraps)]
    pub(crate) fn decl(
        &mut self,
        _tree: &Tree,
        _names: &Names,
        _id: DeclId,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// A statement is complete.
    #[allow(clippy::unused_self, clippy::unnecessary_wraps)]
    pub(crate) fn stmt(
        &mut self,
        _tree: &Tree,
        _names: &Names,
        _id: StmtId,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// A function prototype or definition is complete.
    #[allow(clippy::unused_self, clippy::unnecessary_wraps)]
    pub(crate) fn function(
        &mut self,
        _tree: &Tree,
        _names: &Names,
        _id: FunctionId,
    ) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// The whole shader is parsed: the checks that need all of it come last
    /// (ADR 0061 section 2).
    pub(crate) fn finish(&mut self, _tree: &Tree, _names: &Names) -> Result<(), Diagnostic> {
        if !self.main_defined {
            return Err(Diagnostic::error(
                Location::NOWHERE,
                usize::MAX,
                "",
                "Missing main()",
            ));
        }
        Ok(())
    }
}
