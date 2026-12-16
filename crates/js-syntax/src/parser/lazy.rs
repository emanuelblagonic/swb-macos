//! The parse of one function at its first call (ADR 0054): the text of
//! the function alone, in the context that the first parse of its script
//! recorded ([`OuterContext`]), below a synthetic function whose scope
//! declares the bindings that the function captures.
//!
//! The first parse of the script checked every early error, so this parse
//! of the same text in the same context finds none; it rebuilds the tree
//! and the scopes of the function and of the functions inside it. The
//! lexer reads only the function's text, with the offset of the script
//! ([`crate::Lexer::new_at`]), so the tree has the positions of the first
//! parse.
//!
//! The synthetic code around the function: the top-level script scope
//! (names that are not captured resolve there as globals, as they did),
//! a synthetic arrow function whose scope declares one binding per capture
//! of the function in the order of its capture list, and one class body
//! scope per captured private environment with the private names that the
//! function uses. The analysis seeds the function's capture list with
//! them ([`analysis::Seed`]).

use swb_js_text::{CodeUnit, RecursionBudget, Str16, String16};

use super::functions::FunctionHead;
use super::{Context, PResult, Parser, classes};
use crate::ast::{ExprKind, FunctionId, FunctionKind, OuterContext};
use crate::error::ParseError;
use crate::interner::names;
use crate::lexer::{Checkpoint, LexerOptions};
use crate::scope::{BindingKind, CodeKind, ScopeKind, analysis};
use crate::token::{Goal, TokenKind};
use crate::{BindingId, Script};

/// How a function is written, which decides where its parse starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunctionForm {
    /// A function declaration (`function f() {}`, also `async`, `*` and
    /// `export default function () {}`): its name belongs to the code
    /// around it.
    Declaration,
    /// A function expression, with the scope of its own name if it has
    /// one.
    Expression,
    /// A method, getter or setter: the parse starts at its parameter list
    /// (the key belongs to the code around it).
    Method,
    /// An arrow function.
    Arrow,
}

/// What the parse of one function alone needs, from the first parse of
/// its script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LazyFunction {
    /// How it is written.
    pub form: FunctionForm,
    /// The kind (`Normal`, `Arrow`, `Method`, `Getter` or `Setter`).
    pub kind: FunctionKind,
    /// Whether it is a generator.
    pub is_generator: bool,
    /// Whether it is async.
    pub is_async: bool,
    /// The offset of its first byte in the script.
    pub start: u32,
    /// The offset after its last byte in the script.
    pub end: u32,
    /// The offset of its parameter list (where a method's parse starts).
    pub params_start: u32,
    /// The parser context where it starts.
    pub outer: OuterContext,
}

impl LazyFunction {
    /// The record of function `id` of a parsed script; `None` for the
    /// kinds that compile with their class or script (constructors,
    /// initializers, the top level).
    pub fn of(script: &Script, id: FunctionId) -> Option<LazyFunction> {
        let function = script.ast.function(id);
        let form = match function.kind {
            FunctionKind::Normal if function.is_declaration => FunctionForm::Declaration,
            FunctionKind::Normal => FunctionForm::Expression,
            FunctionKind::Arrow => FunctionForm::Arrow,
            FunctionKind::Method | FunctionKind::Getter | FunctionKind::Setter => {
                FunctionForm::Method
            }
            _ => return None,
        };
        Some(LazyFunction {
            form,
            kind: function.kind,
            is_generator: function.is_generator,
            is_async: function.is_async,
            start: function.span.start,
            end: function.span.end,
            params_start: script.scopes.scope(function.scope).start,
            outer: function.outer,
        })
    }
}

/// A binding of the code around a function that the function captures:
/// one per entry of its capture list, in that order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OuterBinding {
    /// The name (`this`, `new.target`, `super`, `%private` for the
    /// implicit bindings, as in the scope tree).
    pub name: String16,
    /// The kind.
    pub kind: BindingKind,
    /// Whether a load in the function checks the temporal dead zone.
    pub tdz: bool,
    /// For a private environment ([`BindingKind::PrivateEnvironment`]):
    /// the private names (with `#`) that the function uses, each with its
    /// index in the environment.
    pub private: Vec<(String16, u32)>,
}

/// A function parsed alone ([`parse_lazy_function`]).
#[derive(Debug)]
pub struct LazyScript {
    /// The script: its top level and a synthetic function are only
    /// scaffolding; [`LazyScript::function`] and the functions inside it
    /// are the parsed function.
    pub script: Script,
    /// The function.
    pub function: FunctionId,
    /// The synthetic binding of each outer binding, in the input's order.
    pub outer_bindings: Vec<BindingId>,
    /// The synthetic private name bindings: (binding, index of its outer
    /// binding, index in that binding's private names).
    pub private_bindings: Vec<(BindingId, usize, usize)>,
}

/// Parses the function `function` again (ADR 0054). `text` is its source
/// text: the units from `function.start` to `function.end` of its script.
/// `outer` describes its captures in the order of its capture list. The
/// result has the tree and the scope analysis of the function and of the
/// functions inside it, with the offsets of the script. A failure is an
/// error of resources (the recursion budget, a `RangeError`) or an engine
/// bug: the first parse of the script accepted the text.
pub fn parse_lazy_function(
    text: Str16<'_>,
    function: &LazyFunction,
    outer: &[OuterBinding],
    budget: &mut RecursionBudget,
) -> Result<LazyScript, ParseError> {
    let initial = *budget;
    let result = match text {
        Str16::Latin1(units) => Parser::new_part(units, function.start, budget, CodeKind::Script)
            .parse_lazy(function, outer),
        Str16::Wide(units) => Parser::new_part(units, function.start, budget, CodeKind::Script)
            .parse_lazy(function, outer),
    };
    *budget = initial;
    result
}

/// The error of a parse of one function that does not give the function
/// that the first parse found.
fn mismatch(offset: u32) -> ParseError {
    ParseError::syntax(
        offset,
        "internal error: the function parses differently alone",
    )
}

impl<U: CodeUnit> Parser<'_, '_, U> {
    /// [`parse_lazy_function`] with the parser over the function's text.
    fn parse_lazy(
        mut self,
        function: &LazyFunction,
        outer: &[OuterBinding],
    ) -> PResult<LazyScript> {
        let module = function.outer.has(OuterContext::MODULE);
        if module {
            self.lexer.set_options(LexerOptions::module());
        }
        let top_scope = self.scope;
        let owner = self.begin_function(0);
        let owner_scope = self
            .scopes
            .push_scope(ScopeKind::Function, Some(top_scope), owner, 0);
        if let Some(record) = self.ast.function_mut(owner) {
            record.kind = FunctionKind::Arrow;
            record.scope = owner_scope;
            record.body_scope = owner_scope;
        }
        self.ctx = Context::new(owner, FunctionKind::Arrow, false, false, 0);
        self.set_outer_context(function.outer);
        self.scope = owner_scope;
        let (outer_bindings, private_bindings, frame) =
            self.declare_outer(owner, owner_scope, outer);
        self.classes.push(frame);
        let id = self.parse_lazy_body(function)?;
        if let Some(frame) = self.classes.pop() {
            self.resolve_private_names(frame)?;
        }
        let span = self.ast.function(id).span;
        if span.start != function.start || span.end != function.end || !self.at(TokenKind::Eof) {
            return Err(mismatch(self.token.start));
        }
        if self.ast.function(id).parent != Some(owner) {
            return Err(mismatch(function.start));
        }
        let bindings: Vec<(BindingId, bool)> = outer_bindings
            .iter()
            .zip(outer)
            .map(|(&binding, entry)| (binding, entry.tdz))
            .collect();
        let private: Vec<(BindingId, u32)> = private_bindings
            .iter()
            .filter_map(|&(binding, entry, index)| {
                let (_, position) = outer.get(entry)?.private.get(index)?;
                Some((binding, *position))
            })
            .collect();
        let seed = analysis::Seed {
            function: id,
            owner,
            bindings: &bindings,
            private: &private,
        };
        let script = self.finish_seeded(&seed)?;
        Ok(LazyScript {
            script,
            function: id,
            outer_bindings,
            private_bindings,
        })
    }

    /// Declares the outer bindings in the synthetic function's scope and
    /// the private environments in class body scopes below it; the current
    /// scope becomes the innermost of them. Returns the bindings, the
    /// private name bindings and the private names for the parser's check.
    fn declare_outer(
        &mut self,
        owner: FunctionId,
        owner_scope: crate::ScopeId,
        outer: &[OuterBinding],
    ) -> (
        Vec<BindingId>,
        Vec<(BindingId, usize, usize)>,
        classes::PrivateNames,
    ) {
        let mut bindings = Vec::with_capacity(outer.len());
        let mut private_bindings = Vec::new();
        let mut frame = classes::PrivateNames::default();
        for (index, entry) in outer.iter().enumerate() {
            if entry.kind == BindingKind::PrivateEnvironment {
                let body = self
                    .scopes
                    .push_scope(ScopeKind::ClassBody, Some(self.scope), owner, 0);
                for (position, (name, _)) in entry.private.iter().enumerate() {
                    let id = self.lexer.interner_mut().intern(name.as_str16());
                    let binding = self
                        .scopes
                        .declare_synthetic(body, id, BindingKind::PrivateName);
                    frame.declare_outer(id);
                    private_bindings.push((binding, index, position));
                }
                let env = self.scopes.declare_synthetic(
                    body,
                    names::PRIVATE_ENV,
                    BindingKind::PrivateEnvironment,
                );
                bindings.push(env);
                self.scope = body;
            } else {
                let id = self.lexer.interner_mut().intern(entry.name.as_str16());
                bindings.push(self.scopes.declare_synthetic(owner_scope, id, entry.kind));
            }
        }
        (bindings, private_bindings, frame)
    }

    /// Parses the function in its form; returns its id.
    fn parse_lazy_body(&mut self, function: &LazyFunction) -> PResult<FunctionId> {
        let start = function.start;
        if function.form == FunctionForm::Method {
            self.lexer.restore(Checkpoint {
                offset: function.params_start,
                newline_before: false,
            });
        }
        self.token = self.lexer.next_token(Goal::RegExp)?;
        let expr = match function.form {
            FunctionForm::Declaration => {
                if function.is_async {
                    self.advance()?;
                }
                self.expect(TokenKind::Function)?;
                let generator = self.eat(TokenKind::Star)?;
                if self.at_identifier() {
                    self.advance()?;
                }
                let id = self.begin_function(start);
                let head = FunctionHead {
                    kind: FunctionKind::Normal,
                    generator,
                    is_async: function.is_async,
                    is_declaration: true,
                    name: None,
                    start,
                };
                self.parse_function_rest(id, head, self.scope)?;
                return Ok(id);
            }
            FunctionForm::Expression => {
                if function.is_async {
                    self.advance()?;
                }
                if !self.at(TokenKind::Function) {
                    return Err(mismatch(self.token.start));
                }
                self.parse_function_expression(start, function.is_async)?
            }
            FunctionForm::Method => {
                let head = FunctionHead::method(
                    function.kind,
                    function.is_generator,
                    function.is_async,
                    start,
                );
                self.parse_method(head)?
            }
            FunctionForm::Arrow => {
                let no_in = function.outer.has(OuterContext::NO_IN);
                self.parse_assignment(no_in)?
            }
        };
        match self.ast.expr(expr).kind {
            ExprKind::Function(id) => Ok(id),
            _ => Err(mismatch(start)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scope::Resolution;

    /// The outer bindings of function `id` of `script`, as a stub keeps
    /// them.
    fn outer_of(script: &Script, id: FunctionId) -> Vec<OuterBinding> {
        let scopes = &script.scopes;
        let text = |name| {
            script
                .names
                .get(name)
                .map(Str16::to_string16)
                .unwrap_or_default()
        };
        scopes
            .function(id)
            .captures
            .iter()
            .map(|capture| {
                let binding = scopes.binding(capture.binding);
                let private = scopes
                    .private_references()
                    .iter()
                    .filter(|&&(_, name)| {
                        scopes.private_environment(scopes.binding(name).scope)
                            == Some(capture.binding)
                    })
                    .filter_map(|&(_, name)| match scopes.binding(name).storage {
                        crate::Storage::Private(index) => {
                            Some((text(scopes.binding(name).name), index))
                        }
                        _ => None,
                    })
                    .collect();
                OuterBinding {
                    name: text(binding.name),
                    kind: binding.kind,
                    tdz: scopes.closure_needs_tdz(&script.ast, id, capture.binding),
                    private,
                }
            })
            .collect()
    }

    /// The resolutions of the references inside function `id` (in
    /// order), with their names.
    fn resolutions(script: &Script, id: FunctionId) -> Vec<(String, Resolution, bool)> {
        let scopes = &script.scopes;
        scopes
            .reference_ids()
            .map(|r| scopes.reference(r))
            .filter(|r| !r.dead && scopes.scope(r.scope).function == id)
            .map(|r| {
                let name = script.name_text(r.name);
                // A global name is looked up at run time, which checks the
                // dead zone of a global `let` there; the flag of such a
                // reference is unused (the second parse does not declare the
                // script's globals, so it has no flag).
                let tdz = r.tdz_check && r.resolution != Resolution::Global;
                (name, r.resolution, tdz)
            })
            .collect()
    }

    #[test]
    fn a_function_parsed_alone_resolves_as_in_its_script() {
        let source = "let late; const k = 1;
            class C { #p = 1; static #q() {} m(o) { return () => this.#p + C.#q() + o + k + late + arguments.length; } }
            function f(a, b = () => a) { var v = a; return async (x, { y } = {}) => v + x + y + b() + g + new.target; }
            const g = function named(n) { return n ? named(n - 1) : late; };
            var o = { get z() { return () => super.z; } };
            late = 2;";
        let units: Vec<u16> = source.encode_utf16().collect();
        let mut budget = RecursionBudget::default();
        let script = crate::parse_script(Str16::Wide(&units), &mut budget).expect("parses");
        let mut checked = 0;
        for id in script.ast.function_ids() {
            let Some(function) = LazyFunction::of(&script, id) else {
                continue;
            };
            let outer = outer_of(&script, id);
            let text = Str16::Wide(&units)
                .slice(function.start as usize, function.end as usize)
                .expect("the function's text");
            let lazy =
                parse_lazy_function(text, &function, &outer, &mut budget).expect("parses alone");
            let again = lazy.script.ast.function(lazy.function);
            assert_eq!(
                (again.span.start, again.span.end),
                (function.start, function.end)
            );
            assert_eq!(
                lazy.script.scopes.function(lazy.function).captures.len(),
                outer.len()
            );
            assert_eq!(
                resolutions(&lazy.script, lazy.function),
                resolutions(&script, id),
                "function at {}",
                function.start
            );
            checked += 1;
        }
        assert!(checked >= 8, "{checked}");
    }
}
