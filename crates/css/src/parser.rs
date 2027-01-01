//! CSS parser: stylesheets, rules, declarations and component values.
//!
//! Implements the parsing algorithms of CSS Syntax Level 3:
//! <https://www.w3.org/TR/css-syntax-3/#parsing>. For blocks it follows the
//! current Editor's Draft (<https://drafts.csswg.org/css-syntax/#consume-block-contents>):
//! inside a block, the parser first tries a declaration and falls back to a
//! nested rule. This gives the same error recovery as browsers that support
//! CSS Nesting.
//!
//! The parser builds the stylesheet model directly. It decides how to parse
//! an at-rule's block from the at-rule name, so it never builds component
//! values for the contents of `@media` or `@supports` blocks.
//!
//! Deviations and limitations:
//!
//! - Inside `@media`, `@supports`, `@layer` and `@container` blocks
//!   outside of style rules (or in an `@scope` rule, which can be in one), the
//!   parser does not try declarations first (declarations are not valid there),
//!   and a rule there does not end at `;`: in `@media all { a {}; b {} }`, `b` is
//!   lost, as in browsers (measured in Chromium 159).
//! - Blocks nested deeper than [`MAX_NESTING_DEPTH`] are skipped, so that
//!   hostile input cannot overflow the stack.

use std::sync::Arc;

use log::{debug, warn};

use crate::container::ContainerCondition;
use crate::cursor::ParseError;
use crate::media::MediaQueryList;
use crate::selector::SelectorList;
use crate::serialize::{DisplayValues, serialize_component_values};
use crate::stylesheet::{
    ContainerRule, CounterStyleRule, CssRule, Declaration, FontFaceRule, ImportRule, Keyframe,
    KeyframeSelector, KeyframesRule, LayerBlockRule, LayerName, LayerStatementRule, MediaRule,
    NestedDeclarationsRule, PropertyRule, ScopeRule, StartingStyleRule, StyleRule, Stylesheet,
    SupportsRule, TimelineRange,
};
use crate::supports::SupportsCondition;
use crate::tokenizer::{Token, Tokenizer, preprocess};
use crate::values::{
    BlockKind, ComponentValue, Function, SimpleBlock, split_on_commas, trim_whitespace,
};

/// The maximum nesting depth of blocks and functions. Deeper blocks are
/// skipped and replaced with empty ones.
pub(crate) const MAX_NESTING_DEPTH: usize = 64;

/// Parses a stylesheet.
///
/// <https://www.w3.org/TR/css-syntax-3/#parse-stylesheet>
pub fn parse_stylesheet(css: &str) -> Stylesheet {
    let input = preprocess(css);
    let mut parser = RuleParser::new(&input);
    Stylesheet {
        rules: parser.consume_stylesheet_contents(),
    }
}

/// Parses the declarations of a `style` attribute (a declaration list
/// without braces). Nested rules are dropped.
///
/// <https://drafts.csswg.org/css-syntax/#parse-block-contents>
pub fn parse_style_attribute(css: &str) -> Vec<Declaration> {
    let input = preprocess(css);
    let mut parser = RuleParser::new(&input);
    let mut declarations = Vec::new();
    parser.consume_block_contents(Context::Descriptors, &mut declarations, &mut Vec::new());
    declarations
}

/// Parses a list of component values, for example a property value.
///
/// <https://www.w3.org/TR/css-syntax-3/#parse-list-of-component-values>
pub fn parse_component_values(css: &str) -> Vec<ComponentValue> {
    let input = preprocess(css);
    let mut parser = RuleParser::new(&input);
    let mut values = Vec::new();
    while let Some(value) = parser.consume_component_value() {
        values.push(value);
    }
    values
}

/// Parses `css` as the value of the descriptor `name` (lowercase) that a
/// script gives: [`parse_component_values`], and the `unicode-range` special
/// case of a declaration. `None` for an invalid `unicode-range`.
pub fn parse_descriptor_value(name: &str, css: &str) -> Option<Vec<ComponentValue>> {
    if name == "unicode-range" {
        return parse_unicode_ranges(&preprocess(css));
    }
    Some(parse_component_values(css))
}

/// Builds a declaration from its name and raw value: removes `!important`
/// and surrounding whitespace, lowercases the name of a non-custom property
/// and applies the `unicode-range` special case. Returns `None` if the value
/// is not valid for a declaration.
///
/// `raw` is the source text of the value, if known.
///
/// <https://drafts.csswg.org/css-syntax/#consume-declaration>
fn finish_declaration(
    name: Box<str>,
    mut value: Vec<ComponentValue>,
    raw: Option<&str>,
) -> Option<Declaration> {
    let is_custom = name.starts_with("--");
    let mut important = false;
    if let Some(last) = value.iter().rposition(|v| !v.is_whitespace())
        && value[last].is_ident("important")
        && let Some(bang) = value[..last].iter().rposition(|v| !v.is_whitespace())
        && value[bang].is_delim('!')
    {
        value.truncate(bang);
        important = true;
    }
    while value.last().is_some_and(ComponentValue::is_whitespace) {
        value.pop();
    }
    let leading = value.iter().take_while(|v| v.is_whitespace()).count();
    value.drain(..leading);
    if !is_custom {
        // A top-level {}-block is valid only as the entire value.
        let has_curly_block = value
            .iter()
            .any(|v| matches!(v, ComponentValue::Block(b) if b.kind == BlockKind::Curly));
        let non_whitespace = value.iter().filter(|v| !v.is_whitespace()).count();
        if has_curly_block && non_whitespace > 1 {
            return None;
        }
    }
    let name = if is_custom || !name.bytes().any(|b| b.is_ascii_uppercase()) {
        name.into_string()
    } else {
        name.to_ascii_lowercase()
    };
    if name == "unicode-range"
        && let Some(ranges) = raw.and_then(parse_unicode_ranges)
    {
        value = ranges;
    }
    Some(Declaration {
        name,
        value,
        important,
    })
}

/// Parses a declaration from component values (for example the contents of
/// `(display: grid)` in `@supports`).
pub(crate) fn parse_declaration_from_values(values: &[ComponentValue]) -> Option<Declaration> {
    let mut iter = values.iter().skip_while(|v| v.is_whitespace());
    let ComponentValue::Ident(name) = iter.next()? else {
        return None;
    };
    let mut iter = iter.skip_while(|v| v.is_whitespace());
    if !matches!(iter.next(), Some(ComponentValue::Colon)) {
        return None;
    }
    finish_declaration(name.clone(), iter.cloned().collect(), None)
}

/// Where a list of rules or declarations appears. It decides which rules
/// are valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Context {
    /// The top level of a stylesheet.
    TopLevel,
    /// Inside `@media`, `@supports`, `@layer` or `@container`.
    Grouping,
    /// Inside a style rule.
    Style,
    /// Inside `@media`, `@supports`, `@layer` or `@container` in a style rule.
    StyleGrouping,
    /// Inside `@scope`: style rules whose selectors are relative to the scoping
    /// root, and declarations for the root itself.
    Scope {
        /// True if the `@scope` rule is somewhere inside a style rule.
        nested: bool,
    },
    /// Inside `@media`, `@supports`, `@layer` or `@container` in `@scope`: as
    /// [`Context::Scope`], without declarations.
    ScopeGrouping {
        /// As in [`Context::Scope`].
        nested: bool,
    },
    /// Inside a `style` attribute or an at-rule that holds descriptors, such as
    /// `@font-face`: rules are dropped.
    Descriptors,
}

impl Context {
    /// True where the at-rules that do not concern elements are valid
    /// (`@font-face`, `@keyframes`, `@property` and `@layer` statements).
    fn holds_rules(self) -> bool {
        matches!(
            self,
            Context::TopLevel
                | Context::Grouping
                | Context::Scope { nested: false }
                | Context::ScopeGrouping { nested: false }
        )
    }

    /// True where declarations are valid.
    fn holds_declarations(self) -> bool {
        !matches!(
            self,
            Context::TopLevel | Context::Grouping | Context::ScopeGrouping { .. }
        )
    }

    /// True directly inside a style rule or in groups in it: rules are nested rules.
    fn is_nested(self) -> bool {
        matches!(self, Context::Style | Context::StyleGrouping)
    }

    /// The context inside a conditional rule or a layer that is in this context.
    fn grouping(self) -> Context {
        match self {
            Context::Scope { nested } | Context::ScopeGrouping { nested } => {
                Context::ScopeGrouping { nested }
            }
            _ if self.is_nested() => Context::StyleGrouping,
            _ => Context::Grouping,
        }
    }

    /// The context inside an `@scope` rule that is in this context.
    fn scope(self) -> Context {
        let nested = match self {
            Context::Scope { nested } | Context::ScopeGrouping { nested } => nested,
            _ => self.is_nested(),
        };
        Context::Scope { nested }
    }

    /// Parses the selectors of a style rule in this context, or the start of an
    /// `@scope` rule: `None` where there are no such rules.
    fn parse_selectors(self, prelude: &[ComponentValue]) -> Option<SelectorList> {
        match self {
            Context::TopLevel | Context::Grouping => SelectorList::parse(prelude),
            Context::Style | Context::StyleGrouping => SelectorList::parse_nested(prelude),
            Context::Scope { .. } | Context::ScopeGrouping { .. } => {
                SelectorList::parse_scoped(prelude)
            }
            Context::Descriptors => return None,
        }
        .ok()
    }
}

/// A token stream with one token of lookahead and the ability to rewind.
struct TokenStream<'a> {
    tokenizer: Tokenizer<'a>,
    peeked: Option<Token>,
    peeked_start: usize,
}

impl<'a> TokenStream<'a> {
    fn new(input: &'a str) -> Self {
        TokenStream {
            tokenizer: Tokenizer::new(input),
            peeked: None,
            peeked_start: 0,
        }
    }

    fn peek(&mut self) -> Option<&Token> {
        if self.peeked.is_none() {
            self.peeked_start = self.tokenizer.position();
            self.peeked = self.tokenizer.next_token();
        }
        self.peeked.as_ref()
    }

    fn next(&mut self) -> Option<Token> {
        match self.peeked.take() {
            Some(token) => Some(token),
            None => self.tokenizer.next_token(),
        }
    }

    /// The byte offset where the next token (or a comment before it) starts.
    fn position(&self) -> usize {
        if self.peeked.is_some() {
            self.peeked_start
        } else {
            self.tokenizer.position()
        }
    }

    /// Rewinds to a position returned by [`TokenStream::position`].
    fn reset(&mut self, position: usize) {
        self.peeked = None;
        self.tokenizer.set_position(position);
    }

    fn source(&self) -> &'a str {
        self.tokenizer.input()
    }
}

/// The rule and declaration parser.
struct RuleParser<'a> {
    input: TokenStream<'a>,
    /// The current nesting depth of blocks and functions.
    depth: usize,
    /// True until the first rule that is not `@charset`, `@import` or an
    /// `@layer` statement. `@import` is valid only before that rule.
    allow_import: bool,
}

impl<'a> RuleParser<'a> {
    fn new(input: &'a str) -> Self {
        RuleParser {
            input: TokenStream::new(input),
            depth: 0,
            allow_import: true,
        }
    }

    /// Consumes the top-level rules up to the end of the input.
    ///
    /// <https://drafts.csswg.org/css-syntax/#consume-stylesheet-contents>
    fn consume_stylesheet_contents(&mut self) -> Vec<CssRule> {
        let context = Context::TopLevel;
        let mut rules = Vec::new();
        loop {
            match self.input.peek() {
                None => return rules,
                Some(Token::Whitespace | Token::Cdo | Token::Cdc) => {
                    self.input.next();
                }
                Some(Token::AtKeyword(_)) => self.consume_at_rule(false, context, &mut rules),
                Some(_) => self.consume_qualified_rule(false, false, context, &mut rules),
            }
        }
    }

    /// Consumes the contents of a `{}` block (the `{` is already consumed)
    /// up to the closing `}`, which is not consumed.
    ///
    /// <https://drafts.csswg.org/css-syntax/#consume-block-contents>
    fn consume_block_contents(
        &mut self,
        context: Context,
        declarations: &mut Vec<Declaration>,
        rules: &mut Vec<CssRule>,
    ) {
        let declares = context.holds_declarations();
        loop {
            match self.input.peek() {
                None | Some(Token::CloseCurly) => return,
                Some(Token::Whitespace) => {
                    self.input.next();
                }
                Some(Token::Semicolon) if declares => {
                    self.input.next();
                }
                Some(Token::AtKeyword(_)) => self.consume_at_rule(true, context, rules),
                Some(_) => {
                    if declares {
                        let mark = self.input.position();
                        if let Some(declaration) = self.consume_declaration() {
                            add_declaration(declaration, context, declarations, rules);
                            continue;
                        }
                        self.input.reset(mark);
                    }
                    self.consume_qualified_rule(declares, true, context, rules);
                }
            }
        }
    }

    /// <https://drafts.csswg.org/css-syntax/#consume-at-rule>
    fn consume_at_rule(&mut self, nested: bool, context: Context, out: &mut Vec<CssRule>) {
        let Some(Token::AtKeyword(name)) = self.input.next() else {
            return;
        };
        let mut prelude = Vec::new();
        let has_block = loop {
            match self.input.peek() {
                None => break false,
                Some(Token::Semicolon) => {
                    self.input.next();
                    break false;
                }
                Some(Token::CloseCurly) if nested => break false,
                Some(Token::OpenCurly) => {
                    self.input.next();
                    break true;
                }
                Some(_) => {
                    if let Some(value) = self.consume_component_value() {
                        prelude.push(value);
                    }
                }
            }
        };
        let lower = name.to_ascii_lowercase();
        let before = out.len();
        self.handle_at_rule(&lower, &prelude, has_block, context, out);
        if context == Context::TopLevel {
            let ends_imports = match out.get(before) {
                Some(CssRule::Import(_) | CssRule::LayerStatement(_)) => false,
                Some(_) => true,
                None => is_dropped_rule(&lower, &prelude, has_block),
            };
            self.allow_import &= !ends_imports;
        }
    }

    /// Consumes the block of an `@property` or `@counter-style` rule:
    /// <https://www.w3.org/TR/css-properties-values-api-1/#at-property-rule>,
    /// <https://www.w3.org/TR/css-counter-styles-3/#the-counter-style-rule>.
    /// `None` if the name in the prelude is invalid.
    fn consume_named_descriptors(
        &mut self,
        rule: &str,
        prelude: &[ComponentValue],
    ) -> Option<CssRule> {
        let property = rule == "property";
        let name = if property {
            property_name(prelude)
        } else {
            counter_style_name(prelude)
        };
        let Some(name) = name else {
            debug!("dropped @{rule} with invalid name");
            self.skip_block(BlockKind::Curly);
            return None;
        };
        let declarations = self.consume_declaration_block(Context::Descriptors);
        Some(if property {
            CssRule::Property(PropertyRule { name, declarations })
        } else {
            CssRule::CounterStyle(CounterStyleRule { name, declarations })
        })
    }

    /// Builds the rule for an at-rule whose prelude is consumed. If
    /// `has_block` is true, the `{` is consumed and this function consumes
    /// the block up to and including the `}`.
    fn handle_at_rule(
        &mut self,
        name: &str,
        prelude: &[ComponentValue],
        has_block: bool,
        context: Context,
        out: &mut Vec<CssRule>,
    ) {
        let holds_rules = context.holds_rules();
        let groups = context != Context::Descriptors;
        let inside = context.grouping();
        match (name, has_block) {
            ("media", true) if groups => {
                let media = MediaQueryList::parse(prelude);
                let rules = self.consume_rule_block(inside);
                out.push(CssRule::Media(MediaRule { media, rules }));
            }
            // https://www.w3.org/TR/css-contain-3/#container-rule
            ("container", true) if groups => {
                if let Some(condition) = ContainerCondition::parse(prelude) {
                    let rules = self.consume_rule_block(inside);
                    out.push(CssRule::Container(ContainerRule { condition, rules }));
                } else {
                    debug!(
                        "dropped @container with invalid condition `{}`",
                        DisplayValues(prelude)
                    );
                    self.skip_block(BlockKind::Curly);
                }
            }
            ("supports", true) if groups => {
                if let Ok(condition) = SupportsCondition::parse(prelude) {
                    let rules = self.consume_rule_block(inside);
                    let text = serialize_component_values(trim_whitespace(prelude));
                    out.push(CssRule::Supports(SupportsRule {
                        condition,
                        text,
                        rules,
                    }));
                } else {
                    debug!(
                        "dropped @supports with invalid condition `{}`",
                        DisplayValues(prelude)
                    );
                    self.skip_block(BlockKind::Curly);
                }
            }
            // https://www.w3.org/TR/css-cascade-5/#layer-block
            ("layer", true) if groups => {
                if let Ok(name) = layer_block_name(prelude) {
                    let rules = self.consume_rule_block(inside);
                    out.push(CssRule::LayerBlock(LayerBlockRule { name, rules }));
                } else {
                    debug!("dropped @layer block with invalid name");
                    self.skip_block(BlockKind::Curly);
                }
            }
            ("scope", true) if groups => out.extend(self.consume_scope(prelude, context)),
            // https://drafts.csswg.org/css-transitions-2/#at-ruledef-starting-style
            ("starting-style", true) if groups && trim_whitespace(prelude).is_empty() => {
                let rules = self.consume_rule_block(inside);
                out.push(CssRule::StartingStyle(StartingStyleRule { rules }));
            }
            // https://www.w3.org/TR/css-cascade-5/#layer-empty
            ("layer", false) if holds_rules => match layer_statement_names(prelude) {
                Some(names) => out.push(CssRule::LayerStatement(LayerStatementRule { names })),
                None => debug!("dropped @layer statement with invalid names"),
            },
            ("font-face", true) if holds_rules => {
                let declarations = self.consume_declaration_block(Context::Descriptors);
                out.push(CssRule::FontFace(FontFaceRule { declarations }));
            }
            ("property" | "counter-style", true) if holds_rules => {
                out.extend(self.consume_named_descriptors(name, prelude));
            }
            // `@-webkit-keyframes` is an alias (Chromium 148).
            ("keyframes" | "-webkit-keyframes", true) if holds_rules => {
                let webkit_prefixed = name == "-webkit-keyframes";
                if let Some(name) = keyframes_name(prelude) {
                    let keyframes = self.consume_keyframe_list();
                    out.push(CssRule::Keyframes(Arc::new(KeyframesRule {
                        name,
                        keyframes,
                        webkit_prefixed,
                    })));
                } else {
                    debug!("dropped @keyframes with invalid name");
                    self.skip_block(BlockKind::Curly);
                }
            }
            ("import", false) if context == Context::TopLevel && self.allow_import => {
                match ImportRule::parse(prelude) {
                    Some(rule) => out.push(CssRule::Import(rule)),
                    None => debug!("dropped @import with invalid prelude"),
                }
            }
            ("charset", false) if context == Context::TopLevel => {}
            _ => {
                debug!("dropped @{name} rule");
                if has_block {
                    self.skip_block(BlockKind::Curly);
                }
            }
        }
    }

    /// The block of an `@scope` rule with the prelude `prelude`, and the rule if that is
    /// valid. <https://drafts.csswg.org/css-cascade-6/#scope-atrule>
    fn consume_scope(&mut self, prelude: &[ComponentValue], context: Context) -> Option<CssRule> {
        if let Some((start, end)) = scope_prelude(prelude, context) {
            let rules = self.consume_rule_block(context.scope());
            return Some(CssRule::Scope(ScopeRule { start, end, rules }));
        }
        debug!(
            "dropped @scope with invalid prelude `{}`",
            DisplayValues(prelude)
        );
        self.skip_block(BlockKind::Curly);
        None
    }

    /// <https://drafts.csswg.org/css-syntax/#consume-qualified-rule>
    fn consume_qualified_rule(
        &mut self,
        stop_at_semicolon: bool,
        nested: bool,
        context: Context,
        out: &mut Vec<CssRule>,
    ) {
        let mut prelude = Vec::new();
        loop {
            match self.input.peek() {
                None => {
                    debug!("dropped rule: end of input in prelude");
                    return;
                }
                Some(Token::Semicolon) if stop_at_semicolon => return,
                Some(Token::CloseCurly) if nested => return,
                Some(Token::OpenCurly) => {
                    if starts_like_custom_property(&prelude) {
                        // In a group that is not in a style rule only the block goes
                        // (measured in Chromium 159).
                        if stop_at_semicolon {
                            self.consume_bad_declaration_remnants();
                        } else {
                            self.input.next();
                            self.skip_block(BlockKind::Curly);
                        }
                        return;
                    }
                    self.input.next();
                    break;
                }
                Some(_) => {
                    if let Some(value) = self.consume_component_value() {
                        prelude.push(value);
                    }
                }
            }
        }
        if let Some(selectors) = context.parse_selectors(&prelude) {
            let mut declarations = Vec::new();
            let mut rules = Vec::new();
            if self.enter_block(BlockKind::Curly) {
                self.consume_block_contents(Context::Style, &mut declarations, &mut rules);
                self.leave_block();
            }
            out.push(CssRule::Style(StyleRule {
                selectors,
                declarations,
                rules,
            }));
            if context == Context::TopLevel {
                self.allow_import = false;
            }
        } else {
            debug!(
                "dropped rule with invalid selector `{}`",
                DisplayValues(&prelude)
            );
            self.skip_block(BlockKind::Curly);
        }
    }

    /// Consumes a `{}` block of rules. The `{` is already consumed.
    fn consume_rule_block(&mut self, context: Context) -> Vec<CssRule> {
        let mut rules = Vec::new();
        if !self.enter_block(BlockKind::Curly) {
            return rules;
        }
        self.consume_block_contents(context, &mut Vec::new(), &mut rules);
        self.leave_block();
        rules
    }

    /// Consumes a `{}` block of declarations. The `{` is already consumed.
    fn consume_declaration_block(&mut self, context: Context) -> Vec<Declaration> {
        let mut declarations = Vec::new();
        if !self.enter_block(BlockKind::Curly) {
            return declarations;
        }
        self.consume_block_contents(context, &mut declarations, &mut Vec::new());
        self.leave_block();
        declarations
    }

    /// Consumes the `{}` block of an `@keyframes` rule (the `{` is already
    /// consumed): keyframe rules, each a list of keyframe selectors and a
    /// declaration block. A keyframe with an invalid selector and nested
    /// at-rules are dropped.
    /// <https://drafts.csswg.org/css-animations-1/#keyframes>
    fn consume_keyframe_list(&mut self) -> Vec<Keyframe> {
        let mut keyframes = Vec::new();
        if !self.enter_block(BlockKind::Curly) {
            return keyframes;
        }
        loop {
            match self.input.peek() {
                None | Some(Token::CloseCurly) => break,
                Some(Token::Whitespace | Token::Semicolon) => {
                    self.input.next();
                }
                Some(Token::AtKeyword(_)) => {
                    self.consume_at_rule(true, Context::Descriptors, &mut Vec::new());
                }
                Some(_) => {
                    let mut prelude = Vec::new();
                    let has_block = loop {
                        match self.input.peek() {
                            None | Some(Token::CloseCurly) => break false,
                            Some(Token::Semicolon) => {
                                self.input.next();
                                break false;
                            }
                            Some(Token::OpenCurly) => {
                                self.input.next();
                                break true;
                            }
                            Some(_) => {
                                if let Some(value) = self.consume_component_value() {
                                    prelude.push(value);
                                }
                            }
                        }
                    };
                    if !has_block {
                        continue;
                    }
                    let declarations = self.consume_declaration_block(Context::Descriptors);
                    match keyframe_selectors(&prelude) {
                        Some(keys) => keyframes.push(Keyframe { keys, declarations }),
                        None => debug!("dropped keyframe `{}`", DisplayValues(&prelude)),
                    }
                }
            }
        }
        self.leave_block();
        keyframes
    }

    /// Increments the nesting depth for a block or function of `kind` whose
    /// opening token is consumed. If it is too deep, skips it (up to and
    /// including the closing token) and returns false.
    fn enter_block(&mut self, kind: BlockKind) -> bool {
        if self.depth >= MAX_NESTING_DEPTH {
            warn!("CSS blocks nested too deeply; block dropped");
            self.skip_block(kind);
            return false;
        }
        self.depth += 1;
        true
    }

    /// Consumes the closing `}` of a `{}` block started with
    /// [`RuleParser::enter_block`].
    fn leave_block(&mut self) {
        self.depth -= 1;
        // The `}`, or nothing at the end of the input.
        self.input.next();
    }

    /// Tries to consume a declaration. Returns `None` if the input does not
    /// start with a valid declaration; the caller must then rewind.
    ///
    /// <https://drafts.csswg.org/css-syntax/#consume-declaration>
    fn consume_declaration(&mut self) -> Option<Declaration> {
        let Some(Token::Ident(_)) = self.input.peek() else {
            return None;
        };
        let Some(Token::Ident(name)) = self.input.next() else {
            return None;
        };
        self.skip_whitespace();
        if !matches!(self.input.peek(), Some(Token::Colon)) {
            return None;
        }
        self.input.next();
        self.skip_whitespace();
        let is_custom = name.starts_with("--");
        let value_start = self.input.position();
        let mut value = Vec::new();
        let mut seen_non_block = false;
        loop {
            match self.input.peek() {
                None | Some(Token::Semicolon | Token::CloseCurly) => break,
                // A {}-block after other values makes the declaration
                // invalid. Fail early: this is the common case of a nested
                // rule such as `a:hover { ... }`, and consuming the rest
                // would make the parser quadratic.
                Some(Token::OpenCurly) if !is_custom && seen_non_block => return None,
                Some(Token::OpenCurly | Token::Whitespace) => {}
                Some(_) => seen_non_block = true,
            }
            if let Some(v) = self.consume_component_value() {
                value.push(v);
            }
        }
        let value_end = self.input.position();
        let raw = self.input.source().get(value_start..value_end);
        finish_declaration(name, value, raw)
    }

    /// <https://drafts.csswg.org/css-syntax/#consume-the-remnants-of-a-bad-declaration>
    fn consume_bad_declaration_remnants(&mut self) {
        loop {
            match self.input.peek() {
                None | Some(Token::CloseCurly) => return,
                Some(Token::Semicolon) => {
                    self.input.next();
                    return;
                }
                Some(_) => self.skip_component_value(),
            }
        }
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.input.peek(), Some(Token::Whitespace)) {
            self.input.next();
        }
    }

    /// <https://www.w3.org/TR/css-syntax-3/#consume-component-value>
    fn consume_component_value(&mut self) -> Option<ComponentValue> {
        let token = self.input.next()?;
        Some(match token {
            Token::OpenCurly => ComponentValue::Block(self.consume_simple_block(BlockKind::Curly)),
            Token::OpenSquare => {
                ComponentValue::Block(self.consume_simple_block(BlockKind::Square))
            }
            Token::OpenParen => ComponentValue::Block(self.consume_simple_block(BlockKind::Paren)),
            Token::Function(name) => ComponentValue::Function(Function {
                name,
                arguments: self.consume_nested_values(BlockKind::Paren),
            }),
            other => ComponentValue::from_preserved_token(other)?,
        })
    }

    /// <https://www.w3.org/TR/css-syntax-3/#consume-simple-block>
    fn consume_simple_block(&mut self, kind: BlockKind) -> SimpleBlock {
        SimpleBlock {
            kind,
            contents: self.consume_nested_values(kind),
        }
    }

    /// Consumes component values up to the closing token of a block or
    /// function of `kind`. The opening token is already consumed.
    fn consume_nested_values(&mut self, kind: BlockKind) -> Vec<ComponentValue> {
        let mut values = Vec::new();
        if !self.enter_block(kind) {
            return values;
        }
        loop {
            match self.input.peek() {
                None => break,
                Some(token) if closes(token, kind) => {
                    self.input.next();
                    break;
                }
                Some(_) => {
                    if let Some(value) = self.consume_component_value() {
                        values.push(value);
                    }
                }
            }
        }
        self.depth -= 1;
        values
    }

    /// Skips one component value without building it.
    fn skip_component_value(&mut self) {
        match self.input.next() {
            Some(Token::OpenCurly) => self.skip_block(BlockKind::Curly),
            Some(Token::OpenSquare) => self.skip_block(BlockKind::Square),
            Some(Token::OpenParen | Token::Function(_)) => self.skip_block(BlockKind::Paren),
            _ => {}
        }
    }

    /// Skips the rest of a block of `kind` whose opening token is consumed,
    /// including the closing token. Uses a heap stack, so any nesting depth
    /// is safe.
    fn skip_block(&mut self, kind: BlockKind) {
        let mut stack = vec![kind];
        while let Some(token) = self.input.next() {
            let opened = match token {
                Token::OpenCurly => Some(BlockKind::Curly),
                Token::OpenSquare => Some(BlockKind::Square),
                Token::OpenParen | Token::Function(_) => Some(BlockKind::Paren),
                _ => None,
            };
            if let Some(opened) = opened {
                stack.push(opened);
                continue;
            }
            if let Some(&top) = stack.last()
                && closes(&token, top)
            {
                stack.pop();
                if stack.is_empty() {
                    return;
                }
            }
        }
    }
}

/// The name of an `@keyframes` rule: one identifier (not a CSS-wide
/// keyword or `none`) or one string.
/// <https://drafts.csswg.org/css-animations-1/#typedef-keyframes-name>
fn keyframes_name(prelude: &[ComponentValue]) -> Option<String> {
    match trim_whitespace(prelude) {
        [ComponentValue::Ident(name)] => {
            let reserved = [
                "initial",
                "inherit",
                "unset",
                "revert",
                "revert-layer",
                "default",
                "none",
            ];
            (!reserved.iter().any(|r| name.eq_ignore_ascii_case(r))).then(|| name.to_string())
        }
        [ComponentValue::String(name)] => Some(name.to_string()),
        _ => None,
    }
}

/// The name of an `@counter-style` rule: one identifier, but not one that always has its
/// predefined meaning.
/// <https://www.w3.org/TR/css-counter-styles-3/#typedef-counter-style-name>
fn counter_style_name(prelude: &[ComponentValue]) -> Option<String> {
    const RESERVED: [&str; 13] = [
        "initial",
        "inherit",
        "unset",
        "revert",
        "revert-layer",
        "default",
        "none",
        "decimal",
        "disc",
        "square",
        "circle",
        "disclosure-open",
        "disclosure-closed",
    ];
    match trim_whitespace(prelude) {
        [ComponentValue::Ident(name)] => {
            (!RESERVED.iter().any(|r| name.eq_ignore_ascii_case(r))).then(|| name.to_string())
        }
        _ => None,
    }
}

/// The name of an `@property` rule: one custom property name (`--` and
/// at least one more character).
/// <https://www.w3.org/TR/css-properties-values-api-1/#at-property-rule>
fn property_name(prelude: &[ComponentValue]) -> Option<String> {
    match trim_whitespace(prelude) {
        [ComponentValue::Ident(name)] if name.starts_with("--") && name.len() > 2 => {
            Some(name.to_string())
        }
        _ => None,
    }
}

/// The keyframe selectors of a keyframe rule's prelude: a comma-separated
/// list of `from`, `to`, percentages from 0% to 100%, and any percentages
/// after the name of a timeline's range.
/// <https://drafts.csswg.org/css-animations-1/#typedef-keyframe-selector>
fn keyframe_selectors(prelude: &[ComponentValue]) -> Option<Vec<KeyframeSelector>> {
    let whole = |percent| KeyframeSelector {
        range: None,
        percent,
    };
    split_on_commas(prelude)
        .map(|part| match trim_whitespace(part) {
            [ComponentValue::Ident(word)] if word.eq_ignore_ascii_case("from") => Some(whole(0.0)),
            [ComponentValue::Ident(word)] if word.eq_ignore_ascii_case("to") => Some(whole(100.0)),
            [ComponentValue::Percentage(n)] if (0.0..=100.0).contains(&n.value_f64) => {
                Some(whole(n.value_f64))
            }
            [
                ComponentValue::Ident(word),
                ComponentValue::Whitespace,
                ComponentValue::Percentage(n),
            ] => Some(KeyframeSelector {
                range: Some(TimelineRange::of(word)?),
                percent: n.value_f64,
            }),
            _ => None,
        })
        .collect()
}

/// The name of an `@layer` block: `None` for an anonymous layer (an empty
/// prelude), `Some(name)` for one valid name; an error for anything else
/// (several names, an invalid name).
fn layer_block_name(prelude: &[ComponentValue]) -> Result<Option<LayerName>, ParseError> {
    let prelude = trim_whitespace(prelude);
    if prelude.is_empty() {
        return Ok(None);
    }
    LayerName::parse(prelude)
        .map(Some)
        .ok_or(ParseError::Invalid)
}

/// The start and the end of an `@scope` rule in `context`: `(<selectors>)? [to
/// (<selectors>)]?`. The start is a list as of a style rule there, the end is relative
/// to the scoping root. `None` for an invalid prelude; neither list is forgiving, and
/// neither can have a pseudo-element (measured in Chromium 159).
/// <https://drafts.csswg.org/css-cascade-6/#scope-syntax>
fn scope_prelude(
    prelude: &[ComponentValue],
    context: Context,
) -> Option<(Option<SelectorList>, Option<SelectorList>)> {
    let mut values = prelude.iter().filter(|v| !v.is_whitespace()).peekable();
    let elements = |list: &SelectorList| {
        let mut selectors = list.iter();
        selectors.all(|s| s.pseudo_element().is_none() && s.shadow_pseudo().is_none())
    };
    let mut start = None;
    if let Some(list) = values.peek().and_then(|v| v.as_block(BlockKind::Paren)) {
        values.next();
        start = Some(context.parse_selectors(list).filter(elements)?);
    }
    let mut end = None;
    if let Some(word) = values.next() {
        let list = values.next()?.as_block(BlockKind::Paren)?;
        let list = SelectorList::parse_scoped(list).ok().filter(elements);
        end = Some(list.filter(|_| word.is_ident("to"))?);
    }
    values.next().is_none().then_some((start, end))
}

/// The names of an `@layer` statement: a comma-separated list of layer
/// names. Any invalid name, or an empty list, invalidates the statement.
fn layer_statement_names(prelude: &[ComponentValue]) -> Option<Vec<LayerName>> {
    split_on_commas(prelude)
        .map(|part| LayerName::parse(trim_whitespace(part)))
        .collect()
}

/// At-rules that [`parse_rule`] accepts: those that the stylesheet model
/// keeps as rules.
pub(crate) const RULE_AT_RULES: &[&str] = &[
    "container",
    "counter-style",
    "media",
    "supports",
    "import",
    "font-face",
    "keyframes",
    "-webkit-keyframes",
    "layer",
    "property",
    "scope",
    "starting-style",
];

/// Parses exactly one rule (CSS Syntax "parse a rule", for CSSOM
/// `insertRule`): optional whitespace, a style rule or a supported
/// at-rule, optional whitespace. A rule that the stylesheet parser would
/// drop (an invalid selector or prelude, an at-rule that the model does not
/// keep, a rule without a block) is an error, and so is any other content
/// before the end.
/// <https://drafts.csswg.org/css-syntax/#parse-rule>
pub fn parse_rule(css: &str) -> Result<CssRule, ParseError> {
    let input = preprocess(css);
    let mut parser = RuleParser::new(&input);
    parser.skip_whitespace();
    let mut out = Vec::new();
    let at_rule = match parser.input.peek() {
        None => return Err(ParseError::EndOfInput),
        Some(Token::AtKeyword(name)) => Some(name.to_ascii_lowercase()),
        Some(_) => None,
    };
    match at_rule {
        Some(name) if !RULE_AT_RULES.contains(&name.as_str()) => {
            return Err(ParseError::Unexpected);
        }
        Some(_) => parser.consume_at_rule(false, Context::TopLevel, &mut out),
        None => parser.consume_qualified_rule(false, false, Context::TopLevel, &mut out),
    }
    parser.skip_whitespace();
    if parser.input.peek().is_some() || out.len() != 1 {
        return Err(ParseError::Unexpected);
    }
    out.pop().ok_or(ParseError::Unexpected)
}

/// Parses exactly one rule for a place inside a style rule (`insertRule` of a style rule or
/// of a grouping rule in one): a nested style rule, a conditional rule or a layer block, or
/// declarations without braces, which become a [`NestedDeclarationsRule`].
/// <https://drafts.csswg.org/css-nesting-1/#cssom>
pub fn parse_nested_rule(css: &str) -> Result<CssRule, ParseError> {
    parse_inner_rule(css, Context::StyleGrouping)
}

/// Parses exactly one rule, or declarations, for a place inside an `@scope` rule (or a
/// grouping rule in one), as [`parse_nested_rule`]. `nested`: the `@scope` rule is
/// inside a style rule.
pub fn parse_scoped_rule(css: &str, nested: bool) -> Result<CssRule, ParseError> {
    parse_inner_rule(css, Context::Scope { nested })
}

fn parse_inner_rule(css: &str, context: Context) -> Result<CssRule, ParseError> {
    let input = preprocess(css);
    let mut parser = RuleParser::new(&input);
    parser.skip_whitespace();
    let mut out = Vec::new();
    let at_rule = matches!(parser.input.peek(), Some(Token::AtKeyword(_)));
    if at_rule {
        parser.consume_at_rule(false, context, &mut out);
    } else {
        parser.consume_qualified_rule(false, false, context, &mut out);
    }
    parser.skip_whitespace();
    if !at_rule && out.is_empty() {
        parser = RuleParser::new(&input);
        parser.consume_block_contents(context, &mut Vec::new(), &mut out);
    }
    if parser.input.peek().is_some() || out.len() != 1 {
        return Err(ParseError::Unexpected);
    }
    out.pop().ok_or(ParseError::Unexpected)
}

/// Adds a declaration of a block: to `declarations`, or, in a style rule after a nested
/// rule or in a group, and in `@scope`, to the [`NestedDeclarationsRule`] at the end of
/// `rules`.
fn add_declaration(
    declaration: Declaration,
    context: Context,
    declarations: &mut Vec<Declaration>,
    rules: &mut Vec<CssRule>,
) {
    let own = !matches!(context, Context::StyleGrouping | Context::Scope { .. });
    if own && rules.is_empty() {
        declarations.push(declaration);
    } else if let Some(CssRule::NestedDeclarations(last)) = rules.last_mut() {
        last.declarations.push(declaration);
    } else {
        rules.push(CssRule::NestedDeclarations(NestedDeclarationsRule {
            declarations: vec![declaration],
        }));
    }
}

/// True for an at-rule that browsers keep and swb does not. All rules but `@import` and
/// `@layer` statements end the part of the sheet where `@import` is allowed; an invalid or
/// unknown one does not count. `name` is in lowercase.
/// <https://www.w3.org/TR/css-cascade-5/#at-import> (which preludes are valid: measured in
/// Chromium 159)
fn is_dropped_rule(name: &str, prelude: &[ComponentValue], has_block: bool) -> bool {
    let mut words = prelude.iter().filter(|v| !v.is_whitespace());
    let is_url = |v: &ComponentValue| match v {
        ComponentValue::String(_) | ComponentValue::Url(_) => true,
        ComponentValue::Function(function) => function.name.eq_ignore_ascii_case("url"),
        _ => false,
    };
    match (name, words.next(), words.next()) {
        // A prefix can come before the URL.
        ("namespace", Some(first), None) => !has_block && is_url(first),
        ("namespace", Some(ComponentValue::Ident(_)), Some(second)) => !has_block && is_url(second),
        ("view-transition", first, _) => has_block && first.is_none(),
        ("page", ..) => has_block,
        ("font-feature-values" | "font-palette-values" | "position-try" | "function", first, _) => {
            has_block && first.is_some()
        }
        _ => false,
    }
}

fn closes(token: &Token, kind: BlockKind) -> bool {
    matches!(
        (token, kind),
        (Token::CloseCurly, BlockKind::Curly)
            | (Token::CloseSquare, BlockKind::Square)
            | (Token::CloseParen, BlockKind::Paren)
    )
}

/// True if the first two non-whitespace values are a custom property name
/// and a colon (`--foo:`). Such a prelude is a declaration, not a rule.
fn starts_like_custom_property(prelude: &[ComponentValue]) -> bool {
    let mut iter = prelude.iter().filter(|v| !v.is_whitespace());
    matches!(
        (iter.next(), iter.next()),
        (Some(ComponentValue::Ident(name)), Some(ComponentValue::Colon)) if name.starts_with("--")
    )
}

/// Parses the source text of a `unicode-range` value into
/// [`ComponentValue::UnicodeRange`] values separated by commas. Returns
/// `None` if any range is invalid.
///
/// <https://drafts.csswg.org/css-syntax/#urange-syntax>
fn parse_unicode_ranges(raw: &str) -> Option<Vec<ComponentValue>> {
    let raw = strip_comments(raw);
    let mut out = Vec::new();
    for (i, part) in raw.split(',').enumerate() {
        if i > 0 {
            out.push(ComponentValue::Comma);
        }
        let (start, end) = parse_urange(part.trim_matches([' ', '\t', '\n']))?;
        out.push(ComponentValue::UnicodeRange { start, end });
    }
    Some(out)
}

/// Removes `/* ... */` comments.
fn strip_comments(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains("/*") {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => rest = "",
        }
    }
    out.push_str(rest);
    std::borrow::Cow::Owned(out)
}

fn parse_urange(s: &str) -> Option<(u32, u32)> {
    let rest = s.strip_prefix(['u', 'U'])?.strip_prefix('+')?;
    let (first, second) = match rest.split_once('-') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    let hex_len = first.bytes().take_while(u8::is_ascii_hexdigit).count();
    let wildcards = first.len() - hex_len;
    if first.is_empty() || first.len() > 6 || !first.bytes().skip(hex_len).all(|b| b == b'?') {
        return None;
    }
    let base = if hex_len == 0 {
        0
    } else {
        u32::from_str_radix(&first[..hex_len], 16).ok()?
    };
    let (start, end) = if wildcards > 0 {
        if second.is_some() {
            return None;
        }
        let shift = 4 * wildcards as u32;
        (base << shift, (base << shift) | ((1 << shift) - 1))
    } else {
        let end = match second {
            Some(b) => {
                if b.is_empty() || b.len() > 6 || !b.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return None;
                }
                u32::from_str_radix(b, 16).ok()?
            }
            None => base,
        };
        (base, end)
    };
    (end <= 0x10_FFFF && start <= end).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serialize::serialize_component_values;
    use crate::stylesheet::ImportLayer;

    fn style_rules(css: &str) -> Vec<StyleRule> {
        parse_stylesheet(css)
            .rules
            .into_iter()
            .filter_map(|r| match r {
                CssRule::Style(s) => Some(s),
                _ => None,
            })
            .collect()
    }

    fn decl_summary(decls: &[Declaration]) -> Vec<(String, String, bool)> {
        decls
            .iter()
            .map(|d| {
                (
                    d.name.clone(),
                    serialize_component_values(&d.value),
                    d.important,
                )
            })
            .collect()
    }

    fn s(name: &str, value: &str, important: bool) -> (String, String, bool) {
        (name.to_owned(), value.to_owned(), important)
    }

    #[test]
    fn simple_stylesheet() {
        let rules = style_rules("a { color: red; margin : 0 auto } b{x:y}");
        assert_eq!(rules.len(), 2);
        assert_eq!(
            decl_summary(&rules[0].declarations),
            vec![s("color", "red", false), s("margin", "0 auto", false)]
        );
        assert_eq!(
            decl_summary(&rules[1].declarations),
            vec![s("x", "y", false)]
        );
    }

    #[test]
    fn important_variants() {
        let decls = parse_style_attribute(
            "a: 1 !important; b: 2 ! important; c: 3!IMPORTANT ; d: 4 !important x; e: !important; f: 5 !imp",
        );
        assert_eq!(
            decl_summary(&decls),
            vec![
                s("a", "1", true),
                s("b", "2", true),
                s("c", "3", true),
                s("d", "4 !important x", false),
                s("e", "", true),
                s("f", "5 !imp", false),
            ]
        );
    }

    #[test]
    fn declaration_names() {
        let decls = parse_style_attribute("COLOR: Red; --My-Var: { a: b }; --empty:;");
        assert_eq!(
            decl_summary(&decls),
            vec![
                s("color", "Red", false),
                s("--My-Var", "{ a: b }", false),
                s("--empty", "", false),
            ]
        );
    }

    #[test]
    fn missing_semicolons_and_garbage() {
        // A missing semicolon makes one bad declaration that swallows the
        // next one; parsing continues after the next semicolon.
        let decls = parse_style_attribute("color: red background: blue; margin: 0");
        assert_eq!(
            decl_summary(&decls),
            vec![
                s("color", "red background: blue", false),
                s("margin", "0", false)
            ]
        );
        let decls = parse_style_attribute("color red; 12px: x; : y; margin: 0;;; padding: 1px");
        assert_eq!(
            decl_summary(&decls),
            vec![s("margin", "0", false), s("padding", "1px", false)]
        );
    }

    #[test]
    fn garbage_before_rules() {
        let rules = style_rules("garbage; a { color: red } } b { color: blue } c { x: y }");
        // `garbage; a` is one invalid prelude; `} b` is another.
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].selectors.to_string(), "c");
        let rules = style_rules("<!-- a { x: y } -->");
        assert_eq!(rules.len(), 1);
    }

    #[test]
    fn unclosed_blocks_at_eof() {
        let rules = style_rules("a { color: red; b: rgb(1, 2");
        assert_eq!(rules.len(), 1);
        assert_eq!(
            decl_summary(&rules[0].declarations),
            vec![s("color", "red", false), s("b", "rgb(1, 2)", false)]
        );
        let sheet = parse_stylesheet("@media screen { a { color: red");
        assert_eq!(sheet.rules.len(), 1);
        let CssRule::Media(media) = &sheet.rules[0] else {
            panic!("expected @media");
        };
        assert_eq!(media.rules.len(), 1);
        // A prelude without a block is dropped.
        assert_eq!(parse_stylesheet("a, b").rules.len(), 0);
    }

    /// The rules in one line: `selectors[declarations rules]`.
    fn text(rules: &[CssRule]) -> String {
        let names = |d: &[Declaration]| {
            let names: Vec<_> = d.iter().map(|d| d.name.clone() + ";").collect();
            names.concat()
        };
        let text = |rule: &CssRule| match rule {
            CssRule::Style(r) => {
                let own = names(&r.declarations);
                format!("{}[{own}{}]", r.selectors, text(&r.rules))
            }
            CssRule::NestedDeclarations(r) => names(&r.declarations),
            CssRule::Media(r) => format!("@media[{}]", text(&r.rules)),
            CssRule::LayerBlock(r) => format!("@layer[{}]", text(&r.rules)),
            CssRule::StartingStyle(r) => format!("@starting-style[{}]", text(&r.rules)),
            CssRule::Scope(r) => {
                let list = |l: &Option<SelectorList>| l.as_ref().map(ToString::to_string);
                let start = list(&r.start).map_or(String::new(), |s| format!("({s})"));
                let end = list(&r.end).map_or(String::new(), |s| format!(" to ({s})"));
                format!("@scope{start}{end}[{}]", text(&r.rules))
            }
            CssRule::FontFace(_) => "@font-face".to_owned(),
            other => format!("{other:?}"),
        };
        rules.iter().map(text).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn nested_rules() {
        for (css, expected) in [
            (
                "a{x:0;&:hover{y:0} .b{y:0} z:0; div:hover{y:0} z:1}",
                "a[x;&:hover[y;] & .b[y;] z; & div:hover[y;] z;]",
            ),
            // Declarations after a dropped rule stay with the ones before it.
            ("a{x:0;%{y:0} z:0;b{} u:0;v:0}", "a[x;z;& b[] u;v;]"),
            (
                "a{@media all{x:0;b{} y:0} z:0}",
                "a[@media[x; & b[] y;] z;]",
            ),
            (
                "a{@layer q{x:0} @layer r; @font-face{y:0} @import 'x'; z:0}",
                "a[@layer[x;] z;]",
            ),
            (
                "a{b{c{x:0}}} @media all{x:0; d{} e{}}",
                "a[& b[& c[x;]]] @media[e[]]",
            ),
            // `@starting-style` holds rules, in a style rule also declarations; it has no prelude.
            (
                "@starting-style{x:0; d{} e{y:0} @media all{f{}}} @starting-style q{g{}}",
                "@starting-style[e[y;] @media[f[]]]",
            ),
            (
                "a{x:0;@starting-style{y:0;b{} z:0} @starting-style q{y:0} u:0}",
                "a[x;@starting-style[y; & b[] z;] u;]",
            ),
        ] {
            assert_eq!(text(&parse_stylesheet(css).rules), expected, "{css}");
        }
        // A `style` attribute has no rules.
        let attribute = parse_style_attribute("x: 0; &:hover { y: 0 } z: 0");
        let expected = [s("x", "0", false), s("z", "0", false)];
        assert_eq!(decl_summary(&attribute), expected);
    }

    #[test]
    fn scope_rules() {
        for (css, expected) in [
            ("@scope{p{x:0}}", "@scope[p[x;]]"),
            ("@scope(.a){}", "@scope(.a)[]"),
            ("@scope (.a, .b)TO (>.c){}", "@scope(.a, .b) to (> .c)[]"),
            ("@scope to (& .c, :scope){}", "@scope to (& .c, :scope)[]"),
            ("@scope (& .a){}", "@scope(& .a)[]"),
            // Declarations directly inside, and rules relative to the root.
            (
                "@scope (.a){x:0;y:0;>p,&{x:0}z:0;%{} u:0;a:hover{v:0}}",
                "@scope(.a)[x;y; > p, &[x;] z;u; a:hover[v;]]",
            ),
            (
                "@scope (.a){@media all{%{} + p{x:0}}@layer q{b{}}@font-face{}@import 'x';}",
                "@scope(.a)[@media[+ p[x;]] @layer[b[]] @font-face]",
            ),
            // A rule in a style rule in the scope is a nested one.
            (
                "@scope (.a){p{x:0;> b{} @media all{y:0} @scope (.c) to (.d){.e{} z:0}}}",
                "@scope(.a)[p[x;& > b[] @media[y;] @scope(& .c) to (.d)[.e[] z;]]]",
            ),
            // The start of an inner scope is relative to the outer root.
            (
                "@scope (.a){@scope (> .b){i{}} @media all{@scope{i{}}}}",
                "@scope(.a)[@scope(> .b)[i[]] @media[@scope[i[]]]]",
            ),
            (
                ".a{@scope (.b){@font-face{} @layer q; c{} @media all{@font-face{} > c{}}}}",
                ".a[@scope(& .b)[c[] @media[> c[]]]]",
            ),
        ] {
            assert_eq!(text(&parse_stylesheet(css).rules), expected, "{css}");
        }
        // The rule is dropped, and nothing after it.
        for prelude in [
            ".a",
            "(.a)(.b)",
            "(.a) (.b)",
            "(.a) to",
            "(.a) to .b",
            "(.a) to{}",
            "(.a)to(.b)",
            "to (.a) to (.b)",
            "(.a) from (.b)",
            "(.a) to (.b) c",
            "()",
            "((.a))",
            "[.a]",
            "(.a,)",
            "(,.a)",
            "(.a >)",
            "(.a, %)",
            "(> .a)",
            "(.a::before)",
            "(::slotted(a))",
            "(.a) to (.b::before)",
            "(.a) to ()",
        ] {
            let css = format!("@scope {prelude} {{ p {{ x: 0 }} }} q {{ }}");
            let rules = parse_stylesheet(&css).rules;
            assert!(!text(&rules).contains("@scope"), "{css}: {}", text(&rules));
            assert!(text(&rules).ends_with("q[]"), "{css}: {}", text(&rules));
        }
        assert_eq!(parse_stylesheet("@scope (.a);").rules.len(), 0);
    }

    #[test]
    fn parse_scoped_rule_accepts_declarations_and_relative_selectors() {
        for (css, in_sheet, in_style_rule) in [
            ("> a { x: 0 }", true, true),
            (" x: 0; y: 0 ", true, true),
            ("@scope (> a) { }", true, true),
            ("@media all { }", true, true),
            ("@layer x;", true, false),
            ("@font-face { }", true, false),
            ("@import 'x';", false, false),
            ("x: 0; a { }", false, false),
            ("% { }", false, false),
            ("", false, false),
        ] {
            assert_eq!(parse_scoped_rule(css, false).is_ok(), in_sheet, "{css}");
            assert_eq!(parse_scoped_rule(css, true).is_ok(), in_style_rule, "{css}");
        }
        assert!(parse_rule("@scope (.a) { }").is_ok());
        assert!(parse_rule("@scope (> .a) { }").is_err());
        assert!(parse_nested_rule("@scope (> .a) { }").is_ok());
    }

    #[test]
    fn parse_nested_rule_accepts_declarations() {
        for (css, valid) in [
            ("> a { x: 0 }", true),
            (" x: 0; y: 0 ", true),
            ("@media all { x: 0 }", true),
            ("@layer x;", false),
            ("@font-face { }", false),
            ("% { }", false),
            ("a { } b { }", false),
            ("", false),
            ("x: 0 }", false),
        ] {
            assert_eq!(parse_nested_rule(css).is_ok(), valid, "{css}");
        }
        assert!(parse_rule("x: 0").is_err());
        assert!(parse_rule("> a { }").is_err());
    }

    #[test]
    fn at_rules() {
        let sheet = parse_stylesheet(
            "@charset \"utf-8\"; @import url(a.css) screen; @import 'b.css' layer(x) supports(display: grid); \
             @namespace svg url(http://www.w3.org/2000/svg); @keyframes spin { from { x: y } to { x: z } } \
             @font-face { font-family: X; src: url(x.woff2) format('woff2'); unicode-range: U+0-7F, U+4??; } \
             @page :first { margin: 1in } @unknown foo; @layer base, components; \
             @layer base { a { x: y } } @supports (display: grid) and (not (display: inline-grid)) { b { x: y } } \
             @import url(late.css); c { x: y }",
        );
        let kinds: Vec<&str> = sheet
            .rules
            .iter()
            .map(|r| match r {
                CssRule::Style(_) => "style",
                CssRule::Media(_) => "media",
                CssRule::Import(_) => "import",
                CssRule::FontFace(_) => "font-face",
                CssRule::Supports(_) => "supports",
                CssRule::Keyframes(_) => "keyframes",
                CssRule::LayerBlock(_) => "layer",
                CssRule::LayerStatement(_) => "layer-statement",
                CssRule::Container(_) => "container",
                CssRule::Property(_) => "property",
                CssRule::CounterStyle(_) => "counter-style",
                CssRule::Scope(_) => "scope",
                CssRule::StartingStyle(_) => "starting-style",
                CssRule::NestedDeclarations(_) => "declarations",
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                "import",
                "import",
                "keyframes",
                "font-face",
                "layer-statement",
                "layer",
                "supports",
                "style"
            ]
        );
        let CssRule::Keyframes(spin) = &sheet.rules[2] else {
            panic!("expected @keyframes");
        };
        assert_eq!(spin.name, "spin");
        assert_eq!(spin.keyframes.len(), 2);
        assert_eq!(percents(&spin.keyframes[1]), vec![100.0]);
        let CssRule::Import(import) = &sheet.rules[0] else {
            panic!("expected @import");
        };
        assert_eq!(import.url, "a.css");
        assert!(!import.media.is_empty());
        let CssRule::Import(import) = &sheet.rules[1] else {
            panic!("expected @import");
        };
        assert_eq!(import.url, "b.css");
        assert!(import.media.is_empty());
        let CssRule::FontFace(font_face) = &sheet.rules[3] else {
            panic!("expected @font-face");
        };
        let range = &font_face.declarations[2];
        assert_eq!(range.name, "unicode-range");
        assert_eq!(
            range.value,
            vec![
                ComponentValue::UnicodeRange {
                    start: 0,
                    end: 0x7F
                },
                ComponentValue::Comma,
                ComponentValue::UnicodeRange {
                    start: 0x400,
                    end: 0x4FF
                },
            ]
        );
    }

    #[test]
    fn import_after_rule_is_dropped() {
        let sheet = parse_stylesheet("a { x: y } @import url(late.css);");
        assert_eq!(sheet.rules.len(), 1);
        // Dropped but valid rules close the @import window too.
        let sheet = parse_stylesheet("@keyframes k {} @import url(late.css);");
        assert!(matches!(&sheet.rules[..], [CssRule::Keyframes(_)]));
        let sheet = parse_stylesheet("@namespace x url(y); @import url(late.css);");
        assert_eq!(sheet.rules.len(), 0);
        let sheet = parse_stylesheet("@layer a, b; @import url(ok.css);");
        assert!(matches!(
            &sheet.rules[..],
            [CssRule::LayerStatement(_), CssRule::Import(_)]
        ));
        // Invalid rules do not close the @import window.
        let sheet = parse_stylesheet("@foo; !! { } @import 'x.css';");
        assert!(matches!(&sheet.rules[..], [CssRule::Import(_)]));
    }

    #[test]
    fn nested_media() {
        let sheet = parse_stylesheet(
            "@media screen { @media (min-width: 100px) { a { x: y } } b { x: y } @import 'x'; }",
        );
        let CssRule::Media(outer) = &sheet.rules[0] else {
            panic!("expected @media");
        };
        assert_eq!(outer.rules.len(), 2);
        let CssRule::Media(inner) = &outer.rules[0] else {
            panic!("expected nested @media");
        };
        assert_eq!(inner.rules.len(), 1);
    }

    #[test]
    fn container_rules_nest_and_invalid_ones_drop() {
        let sheet = parse_stylesheet(
            "@container card (width > 1px) { a { x: y } @media screen { b { x: y } } \
             @container (height > 0px) { c { x: y } } } \
             @media screen { @container (width > 0px) { d { x: y } } } \
             @container none (width > 1px) { e { x: y } } @container { f { x: y } } \
             @container (width > 1px) and (width < 2px) or (width > 3px) { g { x: y } } h { x: y }",
        );
        assert_eq!(sheet.rules.len(), 3, "{:?}", sheet.rules);
        let CssRule::Container(outer) = &sheet.rules[0] else {
            panic!("expected @container");
        };
        assert_eq!(outer.condition.name(), Some("card"));
        assert!(matches!(
            &outer.rules[..],
            [CssRule::Style(_), CssRule::Media(_), CssRule::Container(_)]
        ));
        let CssRule::Media(media) = &sheet.rules[1] else {
            panic!("expected @media");
        };
        assert!(matches!(&media.rules[..], [CssRule::Container(_)]));
        assert!(matches!(
            parse_rule("@container (width > 1px) { a { x: y } }"),
            Ok(CssRule::Container(_))
        ));
        assert!(parse_rule("@container { a { x: y } }").is_err());
    }

    #[test]
    fn grouping_rule_recovery() {
        for (css, expected) in [
            // Inside a grouping rule, a qualified rule does not end at `;`.
            ("@media all{x:0;a{} b{}}", "@media[b[]]"),
            ("@media all{a{};b{} c{}}", "@media[a[] c[]]"),
            ("@media all{a{};@layer q{b{}} c{}}", "@media[a[] c[]]"),
            ("@media all{%} a{}", "@media[] a[]"),
            (
                "@scope (.a){@media all{x:0;a{} b{}}}",
                "@scope(.a)[@media[b[]]]",
            ),
            // Where declarations are valid, it does.
            ("a{@media all{%;b{} c{}}}", "a[@media[& b[] & c[]]]"),
            ("@scope (.a){%;b{};c{}}", "@scope(.a)[b[] c[]]"),
        ] {
            assert_eq!(text(&parse_stylesheet(css).rules), expected, "{css}");
        }
    }

    #[test]
    fn at_rule_without_block_in_block() {
        let sheet = parse_stylesheet("@media screen { @foo bar } a { x: y }");
        assert_eq!(sheet.rules.len(), 2);
    }

    /// The names of the layer rules of a sheet, flattened with their
    /// depth: `statement a,b.c`, `block a`, `block <anonymous>`.
    fn layer_outline(rules: &[CssRule], depth: usize, out: &mut Vec<String>) {
        for rule in rules {
            let pad = " ".repeat(depth);
            match rule {
                CssRule::LayerStatement(s) => {
                    let names: Vec<String> = s.names.iter().map(ToString::to_string).collect();
                    out.push(format!("{pad}statement {}", names.join(",")));
                }
                CssRule::LayerBlock(b) => {
                    let name = b
                        .name
                        .as_ref()
                        .map_or("<anonymous>".to_owned(), ToString::to_string);
                    out.push(format!("{pad}block {name}"));
                    layer_outline(&b.rules, depth + 1, out);
                }
                CssRule::Media(m) => {
                    out.push(format!("{pad}media"));
                    layer_outline(&m.rules, depth + 1, out);
                }
                CssRule::Supports(m) => {
                    out.push(format!("{pad}supports"));
                    layer_outline(&m.rules, depth + 1, out);
                }
                _ => {}
            }
        }
    }

    fn outline(css: &str) -> Vec<String> {
        let mut out = Vec::new();
        layer_outline(&parse_stylesheet(css).rules, 0, &mut out);
        out
    }

    /// Valid and invalid `@layer` preludes, as Chromium 148 treats them
    /// (`tools/probes/cascade-layers.json`, the `invalid-*` and `keyword-*`
    /// cases).
    #[test]
    fn layer_preludes() {
        assert_eq!(
            outline("@layer a, b.c ,d; @layer x.y{} @layer{} @layer   z  {}"),
            [
                "statement a,b.c,d",
                "block x.y",
                "block <anonymous>",
                "block z"
            ]
        );
        // Comments vanish; a name may use `--` identifiers and CSS-wide
        // keywords; names are case-sensitive.
        assert_eq!(
            outline("@layer a/**/.b; @layer a.--b, Initial, inherit; @LAYER Up{}"),
            [
                "statement a.b",
                "statement a.--b,Initial,inherit",
                "block Up"
            ]
        );
        // Whitespace inside a name, empty names, other tokens and several
        // names in a block make the whole rule invalid.
        for bad in [
            "@layer a b;",
            "@layer a,;",
            "@layer ,a;",
            "@layer a, b {}",
            "@layer a.;",
            "@layer .a;",
            "@layer a. b;",
            "@layer a .b;",
            "@layer 1a;",
            "@layer 'a';",
            "@layer a !important;",
            "@layer a(b);",
            "@layer a, b c;",
            "@layer;",
            "@layer ;",
            "@layer a..b;",
            "@layer a.1;",
            "@layer a b{}",
            "@layer 1a{}",
            "@layer a,{}",
        ] {
            assert_eq!(outline(bad), Vec::<String>::new(), "{bad}");
        }
        // Rules that follow an invalid one are kept.
        assert_eq!(outline("@layer a b; @layer c;"), ["statement c"]);
    }

    #[test]
    fn layer_nesting_and_groups() {
        assert_eq!(
            outline(
                "@layer a { @layer b, c; @layer d { x { y: z } } } \
                 @media screen { @layer m; @layer n { } } \
                 @supports (display: grid) { @layer s { } }"
            ),
            [
                "block a",
                " statement b,c",
                " block d",
                "media",
                " statement m",
                " block n",
                "supports",
                " block s"
            ]
        );
        // The rules of a layer block stay in the block.
        let sheet = parse_stylesheet("@layer a { p { x: y } q { x: y } }");
        assert_eq!(sheet.rules.len(), 1);
        let CssRule::LayerBlock(block) = &sheet.rules[0] else {
            panic!("expected @layer");
        };
        assert_eq!(block.rules.len(), 2);
        // A layer rule inside a style rule is dropped (nesting).
        assert_eq!(
            outline("p { @layer a { x: y } color: red }"),
            Vec::<String>::new()
        );
    }

    /// `@layer` statements before `@import` do not end the import window; a
    /// block does.
    #[test]
    fn layer_and_the_import_window() {
        let sheet =
            parse_stylesheet("@layer a, b; @import url(x.css); @layer c {} @import url(y.css);");
        let kinds: Vec<&str> = sheet
            .rules
            .iter()
            .map(|r| match r {
                CssRule::LayerStatement(_) => "statement",
                CssRule::Import(_) => "import",
                CssRule::LayerBlock(_) => "block",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["statement", "import", "block"]);
    }

    #[test]
    fn import_layers() {
        let import = |css: &str| {
            let sheet = parse_stylesheet(css);
            match sheet.rules.first() {
                Some(CssRule::Import(i)) => i.clone(),
                other => panic!("expected @import, got {other:?}"),
            }
        };
        assert_eq!(import("@import url(a.css);").layer, None);
        assert_eq!(
            import("@import url(a.css) layer;").layer,
            Some(ImportLayer::Anonymous)
        );
        let named = import("@import 'a.css' LAYER( x.y ) supports(display:grid) screen;");
        assert_eq!(
            named.layer.as_ref().map(|l| match l {
                ImportLayer::Named(n) => n.to_string(),
                ImportLayer::Anonymous => String::new(),
            }),
            Some("x.y".to_owned())
        );
        assert_eq!(named.supports_text.as_deref(), Some("display:grid"));
        assert!(!named.media.is_empty());
        // An invalid name is no layer; the function lands in the media
        // query list, which then matches nothing.
        let bad = import("@import url(a.css) layer(a b);");
        assert_eq!(bad.layer, None);
        assert!(!bad.media.is_empty());
    }

    #[test]
    fn invalid_selector_drops_rule() {
        let rules =
            style_rules("a, ::-moz-progress-bar { x: y } b { x: y } c:-moz-focusring { x: y }");
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].selectors.to_string(), "b");
        // A `::-webkit-` pseudo-element is valid (Selectors 4, "Compatibility").
        let rules = style_rules("a, ::-webkit-scrollbar { x: y }");
        assert_eq!(rules.len(), 1);
    }

    #[test]
    fn custom_property_like_prelude_at_top_level() {
        let rules = style_rules("--foo: { a: b } c { x: y }");
        assert_eq!(rules.len(), 1);
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let deep = "(".repeat(100_000);
        let values = parse_component_values(&deep);
        assert_eq!(values.len(), 1);
        let deep_rules = format!("{} a {{ x: y }}", "@media screen {".repeat(10_000));
        let _ = parse_stylesheet(&deep_rules);
        let deep_decl = format!("a {{ b: {} }} c {{ x: y }}", "[".repeat(50_000));
        let _ = parse_stylesheet(&deep_decl);
        let deep_curly = format!("a {{ b: {}", "{".repeat(50_000));
        let _ = parse_stylesheet(&deep_curly);
    }

    #[test]
    fn component_values() {
        let values = parse_component_values("a(b [c] {d}) ) }");
        assert_eq!(values.len(), 5);
        assert!(values[0].is_function("a"));
        assert_eq!(values[2], ComponentValue::CloseParen);
        assert_eq!(values[4], ComponentValue::CloseCurly);
    }

    #[test]
    fn unicode_range_parsing() {
        assert_eq!(parse_urange("U+26"), Some((0x26, 0x26)));
        assert_eq!(parse_urange("u+0-7F"), Some((0, 0x7F)));
        assert_eq!(parse_urange("U+4??"), Some((0x400, 0x4FF)));
        assert_eq!(parse_urange("U+??????"), None);
        assert_eq!(parse_urange("U+10FFFF"), Some((0x10_FFFF, 0x10_FFFF)));
        assert_eq!(parse_urange("U+110000"), None);
        assert_eq!(parse_urange("U+7F-0"), None);
        assert_eq!(parse_urange("U+"), None);
        assert_eq!(parse_urange("U+1?-2"), None);
        assert_eq!(parse_urange("U+1234567"), None);
        assert_eq!(parse_urange("V+12"), None);
        let decls = parse_style_attribute("unicode-range: U+0-7F /* latin */, /**/U+100");
        assert_eq!(
            decls[0].value,
            vec![
                ComponentValue::UnicodeRange {
                    start: 0,
                    end: 0x7F
                },
                ComponentValue::Comma,
                ComponentValue::UnicodeRange {
                    start: 0x100,
                    end: 0x100
                },
            ]
        );
        assert_eq!(strip_comments("a/* b */c/* d"), "ac");
        // An invalid range keeps the tokens.
        let decls = parse_style_attribute("unicode-range: U+X");
        assert!(matches!(decls[0].value[0], ComponentValue::Ident(_)));
    }

    #[test]
    fn crlf_in_stylesheet() {
        let rules = style_rules("a {\r\n  color: red;\r\n}\r\nb { x: y }");
        assert_eq!(rules.len(), 2);
    }

    /// The texts that Chromium 148 accepts and rejects in `insertRule`
    /// (`tools/probes/web-cssom-sheets.json`, case `insert-rule`), for the
    /// rules that the model keeps.
    #[test]
    fn parse_rule_accepts_exactly_one_rule() {
        for ok in [
            "#b {",
            "  #b { color: red }  ",
            "/* c */ #b {} /* d */",
            "#b { color: red",
            "@media screen { #b { color: red }",
            "@media print {}",
            "@import url(x.css);",
            "@supports (display: grid) { #a { color: red } }",
            "@keyframes pulse { 0% { opacity: 1 } 60% { opacity: 0.3 } 100% { opacity: 1 } }",
            "@font-face { font-family: X; src: url(x.woff2) }",
            "@MEDIA screen {}",
            "@layer a;",
            "@layer a, b.c;",
            "@layer { }",
            "@layer x { p { color: red } }",
        ] {
            assert!(parse_rule(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "   ",
            "#b {} #c {}",
            "garbage",
            "@media screen",
            "#b {};",
            "a::after * {}",
            "<!-- #b {} -->",
            "#b {} garbage",
            "@charset \"utf-8\";",
            "@unknown {}",
            "@unknown x;",
            "@layer a b;",
            "@layer a, b { }",
            "@layer ;",
            "@layer a {} @layer b;",
            "@page { margin: 1cm }",
            "@keyframes none {}",
            "@supports (( {}",
        ] {
            assert!(parse_rule(bad).is_err(), "{bad}");
        }
        let Ok(CssRule::Supports(s)) = parse_rule("@supports  (a:b)  { }") else {
            panic!("expected @supports");
        };
        assert_eq!(s.text, "(a:b)");
    }

    /// The offsets of `keyframe`.
    fn percents(keyframe: &Keyframe) -> Vec<f64> {
        keyframe.keys.iter().map(|k| k.percent).collect()
    }

    /// Offsets in the ranges of a view timeline: a name needs a percentage,
    /// which may lie outside of the range (measured in Chrome 159).
    #[test]
    fn keyframes_in_named_ranges() {
        let sheet = parse_stylesheet(
            "@keyframes a { ENTRY 5%, 50% { top: 0 } exit-crossing -20% { top: 1px } entry { x: y } \
             foo 10% { x: y } 10% entry { x: y } entry 0 { x: y } }",
        );
        let CssRule::Keyframes(rule) = &sheet.rules[0] else {
            panic!("expected @keyframes");
        };
        let key = |range, percent| KeyframeSelector { range, percent };
        let keys: Vec<Vec<KeyframeSelector>> =
            rule.keyframes.iter().map(|k| k.keys.clone()).collect();
        assert_eq!(
            keys,
            vec![
                vec![key(Some(TimelineRange::Entry), 5.0), key(None, 50.0)],
                vec![key(Some(TimelineRange::ExitCrossing), -20.0)],
            ]
        );
    }

    #[test]
    fn keyframes() {
        let sheet = parse_stylesheet(
            "@keyframes 'q' { from, 50% { top: 0 } bad { top: 1px } 120% { x: y } to { top: 2px; } @media x {} }",
        );
        let CssRule::Keyframes(k) = &sheet.rules[0] else {
            panic!("expected @keyframes");
        };
        assert_eq!(k.name, "q");
        assert!(!k.webkit_prefixed);
        let keys: Vec<Vec<f64>> = k.keyframes.iter().map(percents).collect();
        assert_eq!(keys, vec![vec![0.0, 50.0], vec![100.0]]);
        assert_eq!(
            decl_summary(&k.keyframes[1].declarations),
            vec![s("top", "2px", false)]
        );
    }

    /// `@-webkit-keyframes` is an alias that keeps its prefix; the offsets
    /// are `f64` (`keyframes-cssom` of `tools/probes/css-animations-3a.json`).
    #[test]
    fn webkit_keyframes_and_offsets() {
        let sheet = parse_stylesheet(
            "@-WEBKIT-KEYFRAMES Up { 33.3% { top: 0 } 12.345678% { top: 1px } } @-moz-keyframes m {}",
        );
        let [CssRule::Keyframes(k)] = &sheet.rules[..] else {
            panic!("expected one @keyframes: {:?}", sheet.rules);
        };
        assert!(k.webkit_prefixed);
        assert_eq!(k.name, "Up");
        assert_eq!(percents(&k.keyframes[0]), vec![33.3]);
        assert_eq!(percents(&k.keyframes[1]), vec![12.345_678]);
        assert!(matches!(
            parse_rule("@-webkit-keyframes ins { from { top: 0px } }"),
            Ok(CssRule::Keyframes(_))
        ));
    }

    #[test]
    fn property_rules() {
        let sheet = parse_stylesheet(
            "@property --a { syntax: '<length>'; INHERITS: false; initial-value: 0px; foo: bar } \
             @property b { syntax: '*'; inherits: true } @property -- { syntax: '*' } \
             @property --c; @media all { @property --d { syntax: '*'; inherits: true !important } } \
             @property --e { }",
        );
        let CssRule::Property(a) = &sheet.rules[0] else {
            panic!("expected @property");
        };
        assert_eq!(a.name, "--a");
        // Descriptor names are lower case; unknown ones stay for the model.
        assert_eq!(
            decl_summary(&a.declarations),
            vec![
                s("syntax", "\"<length>\"", false),
                s("inherits", "false", false),
                s("initial-value", "0px", false),
                s("foo", "bar", false),
            ]
        );
        // `b` and `--` are not names; `--c;` has no block.
        let names: Vec<&str> = sheet
            .rules
            .iter()
            .filter_map(|r| match r {
                CssRule::Property(p) => Some(p.name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(names, vec!["--a", "--e"]);
        // Inside `@media` the rule is kept (its descriptors are checked by
        // the style model).
        let CssRule::Media(m) = &sheet.rules[1] else {
            panic!("expected @media");
        };
        assert!(matches!(&m.rules[..], [CssRule::Property(p)] if p.name == "--d"));
        assert!(matches!(
            parse_rule("@property --x { syntax: '*'; inherits: false }"),
            Ok(CssRule::Property(_))
        ));
        assert!(parse_rule("@property x { }").is_err());
    }
}
