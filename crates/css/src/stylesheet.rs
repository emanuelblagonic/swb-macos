//! The stylesheet model: rules and declarations.
//!
//! The parser ([`crate::parse_stylesheet`]) builds these types. Property
//! values stay as component values; the style crate parses them.
//!
//! Supported rules: style rules (with nested ones), `@media`, `@supports`, `@import`,
//! `@font-face`, `@keyframes` and its alias `@-webkit-keyframes`
//! and the cascade layer rules: `@layer` blocks ([`LayerBlockRule`], named
//! or anonymous, with the rules inside) and `@layer` statements
//! ([`LayerStatementRule`]); `@import` keeps its `layer` and `layer(name)`.
//! The model keeps the layer structure; the style crate's stylist decides
//! the order (CSS Cascade 5, <https://www.w3.org/TR/css-cascade-5/#layering>).
//! `@container` ([`ContainerRule`], ADR 0038) keeps its condition and rules, and
//! `@scope` ([`ScopeRule`], ADR 0201) its selectors and rules,
//! `@starting-style` ([`StartingStyleRule`], ADR 0211) its rules, and
//! `@counter-style` ([`CounterStyleRule`], ADR 0220) its name and descriptors.
//! `@charset` is ignored. All other at-rules (`@page`, `@namespace` and unknown
//! ones) are dropped.

use std::fmt;
use std::sync::Arc;

use crate::container::ContainerCondition;
use crate::cursor::Parser;
use crate::media::MediaQueryList;
use crate::selector::SelectorList;
use crate::serialize::{serialize_component_values, serialize_identifier};
use crate::supports::{SupportsCondition, parse_condition_or_declaration};
use crate::values::{ComponentValue, trim_whitespace};

/// A parsed stylesheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stylesheet {
    /// The top-level rules, in source order.
    pub rules: Vec<CssRule>,
}

/// A rule.
#[derive(Clone, Debug, PartialEq)]
pub enum CssRule {
    /// A style rule: `selectors { declarations }`.
    Style(StyleRule),
    /// `@media`.
    Media(MediaRule),
    /// `@import`.
    Import(ImportRule),
    /// `@font-face`.
    FontFace(FontFaceRule),
    /// `@supports`.
    Supports(SupportsRule),
    /// `@keyframes` or `@-webkit-keyframes`, shared with the stylists that
    /// collect it.
    Keyframes(Arc<KeyframesRule>),
    /// `@layer name { ... }` and `@layer { ... }`.
    LayerBlock(LayerBlockRule),
    /// `@layer a, b.c;`.
    LayerStatement(LayerStatementRule),
    /// `@container`.
    Container(ContainerRule),
    /// `@property`.
    Property(PropertyRule),
    /// `@counter-style`.
    CounterStyle(CounterStyleRule),
    /// `@scope`.
    Scope(ScopeRule),
    /// `@starting-style`.
    StartingStyle(StartingStyleRule),
    /// Declarations inside a style rule, after or inside a nested rule, or directly
    /// inside `@scope`.
    NestedDeclarations(NestedDeclarationsRule),
}

/// A style rule.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleRule {
    /// The selectors. A rule whose selector list does not parse is dropped
    /// during parsing, so this list is valid. For a nested rule, `&` is not
    /// resolved ([`SelectorList::nested_in`]).
    pub selectors: SelectorList,
    /// The declarations before the first nested rule, in source order.
    pub declarations: Vec<Declaration>,
    /// The nested rules, with the declarations between and after them.
    pub rules: Vec<CssRule>,
}

/// Declarations of a style rule that follow a nested rule, or that are in a conditional
/// rule or a layer inside the style rule: they apply to what the style rule matches, at
/// their place in the order of the rules. Directly inside `@scope` they apply to the
/// scoping root, with no specificity.
/// <https://drafts.csswg.org/css-nesting-1/#nested-declarations-rule>
#[derive(Clone, Debug, PartialEq)]
pub struct NestedDeclarationsRule {
    /// The declarations, in source order.
    pub declarations: Vec<Declaration>,
}

/// A declaration: `name: value [!important]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    /// The property name. ASCII-lowercased, except for custom properties
    /// (`--foo`), which keep their case.
    pub name: String,
    /// The value, without leading and trailing whitespace and without
    /// `!important`.
    pub value: Vec<ComponentValue>,
    /// True if the declaration ends with `!important`.
    pub important: bool,
}

/// An `@media` rule.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaRule {
    /// The media query list.
    pub media: MediaQueryList,
    /// The rules inside the block.
    pub rules: Vec<CssRule>,
}

/// An `@container` rule (ADR 0038).
#[derive(Clone, Debug, PartialEq)]
pub struct ContainerRule {
    /// The container name and query.
    pub condition: ContainerCondition,
    /// The rules inside the block.
    pub rules: Vec<CssRule>,
}

/// An `@scope` rule (ADR 0201).
/// <https://drafts.csswg.org/css-cascade-6/#scoped-styles>
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeRule {
    /// The selectors of the scoping roots (`<scope-start>`), as those of a style rule
    /// at the same place. Without them, the root is the parent element of the `style`
    /// element.
    pub start: Option<SelectorList>,
    /// The selectors of the elements that end the scope (`<scope-end>`), relative to
    /// the root ([`SelectorList::parse_scoped`]).
    pub end: Option<SelectorList>,
    /// The rules inside the block. The selectors of the style rules are relative to
    /// the root ([`SelectorList::parse_scoped`]).
    pub rules: Vec<CssRule>,
}

/// An `@starting-style` rule (ADR 0211).
/// <https://drafts.csswg.org/css-transitions-2/#defining-before-change-style>
#[derive(Clone, Debug, PartialEq)]
pub struct StartingStyleRule {
    /// The rules inside the block.
    pub rules: Vec<CssRule>,
}

/// A cascade layer name: identifiers joined by `.`, such as `a.b.c`
/// (a sublayer `c` of `b` of `a`).
/// <https://www.w3.org/TR/css-cascade-5/#typedef-layer-name>
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayerName {
    segments: Vec<Box<str>>,
}

impl LayerName {
    /// Parses a layer name from component values without surrounding
    /// whitespace: an identifier, then any number of `.` and identifier
    /// with nothing between them (not even whitespace). Comments are gone
    /// after tokenization, so `a/**/.b` is the name `a.b`. CSS-wide
    /// keywords are valid names (measured in Chromium 148).
    pub fn parse(values: &[ComponentValue]) -> Option<LayerName> {
        let mut segments = Vec::new();
        let mut iter = values.iter();
        loop {
            match iter.next()? {
                ComponentValue::Ident(segment) => segments.push(segment.clone()),
                _ => return None,
            }
            match iter.next() {
                None => return Some(LayerName { segments }),
                Some(v) if v.is_delim('.') => {}
                Some(_) => return None,
            }
        }
    }

    /// The identifiers, outermost layer first. Never empty.
    pub fn segments(&self) -> &[Box<str>] {
        &self.segments
    }
}

impl fmt::Display for LayerName {
    /// The CSSOM text: the identifiers serialized and joined with `.`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, segment) in self.segments.iter().enumerate() {
            if i > 0 {
                f.write_str(".")?;
            }
            let mut text = String::new();
            serialize_identifier(segment, &mut text);
            f.write_str(&text)?;
        }
        Ok(())
    }
}

/// An `@layer` block rule: `@layer name { rules }`, or an anonymous layer
/// `@layer { rules }`.
/// <https://www.w3.org/TR/css-cascade-5/#layer-block>
#[derive(Clone, Debug, PartialEq)]
pub struct LayerBlockRule {
    /// The name; `None` for an anonymous layer.
    pub name: Option<LayerName>,
    /// The rules inside the block.
    pub rules: Vec<CssRule>,
}

/// An `@layer` statement rule: `@layer a, b.c;`.
/// <https://www.w3.org/TR/css-cascade-5/#layer-empty>
#[derive(Clone, Debug, PartialEq)]
pub struct LayerStatementRule {
    /// The names, in source order. Never empty.
    pub names: Vec<LayerName>,
}

/// The `layer` part of an `@import` rule.
#[derive(Clone, Debug, PartialEq)]
pub enum ImportLayer {
    /// `layer`: an anonymous layer.
    Anonymous,
    /// `layer(name)`.
    Named(LayerName),
}

/// An `@import` rule.
///
/// swb does not load the imported sheet, but the rule still declares its
/// layer (Chromium does the same for a sheet that fails to load). Load the
/// stylesheet only if `supports` (if any) is true and `media` matches.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportRule {
    /// The URL, as written (not resolved against a base URL).
    pub url: String,
    /// The layer of the imported rules, if the prelude has `layer` or
    /// `layer(name)`. A `layer(...)` with an invalid name is not a layer:
    /// it stays in the media query list, which then matches nothing.
    pub layer: Option<ImportLayer>,
    /// The condition of `supports(...)`, if the prelude has one. A bare
    /// declaration (`supports(display: grid)`) becomes
    /// [`SupportsCondition::Declaration`].
    pub supports: Option<SupportsCondition>,
    /// The text inside `supports(...)`, serialized from its component
    /// values (CSSOM `supportsText`).
    pub supports_text: Option<String>,
    /// The media query list. Empty if the prelude has none.
    pub media: MediaQueryList,
}

impl ImportRule {
    /// Parses the prelude of an `@import` rule.
    /// <https://www.w3.org/TR/css-cascade-5/#at-import>
    pub(crate) fn parse(prelude: &[ComponentValue]) -> Option<ImportRule> {
        let mut p = Parser::new(prelude);
        let url = p.expect_url_or_string().ok()?.to_owned();
        let layer = p
            .try_parse(|p| match p.next() {
                Some(v) if v.is_ident("layer") => Ok(ImportLayer::Anonymous),
                Some(v) => v
                    .as_function()
                    .filter(|f| f.name.eq_ignore_ascii_case("layer"))
                    .and_then(|f| LayerName::parse(trim_whitespace(&f.arguments)))
                    .map(ImportLayer::Named)
                    .ok_or(()),
                None => Err(()),
            })
            .ok();
        let supports_args = p.expect_function_matching("supports").ok();
        let supports = supports_args.map(|args| parse_condition_or_declaration(args.remaining()));
        let supports_text =
            supports_args.map(|args| serialize_component_values(trim_whitespace(args.remaining())));
        Some(ImportRule {
            url,
            layer,
            supports,
            supports_text,
            media: MediaQueryList::parse(p.remaining()),
        })
    }
}

/// An `@font-face` rule.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFaceRule {
    /// The descriptors, in source order. `unicode-range` values are
    /// [`ComponentValue::UnicodeRange`] values when they parse.
    pub declarations: Vec<Declaration>,
}

/// An `@property` rule (CSS Properties and Values API 1, section 3). The
/// parser checks the name; the descriptors are checked by `swb_style`
/// (`registered.rs`), which owns the syntax grammar.
/// <https://www.w3.org/TR/css-properties-values-api-1/#at-property-rule>
#[derive(Clone, Debug, PartialEq)]
pub struct PropertyRule {
    /// The custom property name (`--foo`), with its case.
    pub name: String,
    /// The descriptors in source order (names in lower case; `syntax`,
    /// `inherits` and `initial-value` are the known ones).
    pub declarations: Vec<Declaration>,
}

/// An `@counter-style` rule. The parser checks the name; `swb_style`
/// (`counter_style.rs`) parses the descriptors.
/// <https://www.w3.org/TR/css-counter-styles-3/#the-counter-style-rule>
#[derive(Clone, Debug, PartialEq)]
pub struct CounterStyleRule {
    /// The name, with its case.
    pub name: String,
    /// The descriptors in source order (names in lower case).
    pub declarations: Vec<Declaration>,
}

/// An `@supports` rule.
#[derive(Clone, Debug, PartialEq)]
pub struct SupportsRule {
    /// The condition.
    pub condition: SupportsCondition,
    /// The condition as written, serialized from its component values
    /// without the surrounding whitespace (CSSOM `conditionText`: Chromium
    /// keeps the text, `(a:b)` stays without a space).
    pub text: String,
    /// The rules inside the block.
    pub rules: Vec<CssRule>,
}

/// An `@keyframes` rule (CSS Animations 1 §4,
/// <https://drafts.csswg.org/css-animations-1/#keyframes>), also written
/// `@-webkit-keyframes` (an alias in Chromium 148: the same rule type, its
/// `cssText` keeps the prefix).
#[derive(Clone, Debug, PartialEq)]
pub struct KeyframesRule {
    /// The name: an identifier or a string.
    pub name: String,
    /// The keyframes that have valid selectors, in source order.
    pub keyframes: Vec<Keyframe>,
    /// True if written `@-webkit-keyframes`.
    pub webkit_prefixed: bool,
}

/// One keyframe of an `@keyframes` rule.
#[derive(Clone, Debug, PartialEq)]
pub struct Keyframe {
    /// The offsets, in source order.
    pub keys: Vec<KeyframeSelector>,
    /// The declarations.
    pub declarations: Vec<Declaration>,
}

/// One offset of a keyframe: `from`, `to`, `50%`, or in a named range of a
/// view timeline `entry 50%`
/// (<https://drafts.csswg.org/scroll-animations-1/#named-range-keyframes>).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyframeSelector {
    /// The range that the offset counts in; `None`: the whole animation.
    pub range: Option<TimelineRange>,
    /// The offset in percent (`from` is 0, `to` 100), in `f64` as Chromium
    /// keeps it (`33.3%` is the offset 0.33299999999999996). In a named
    /// range it may lie outside of it.
    pub percent: f64,
}

/// The names of the ranges of a view timeline
/// (<https://drafts.csswg.org/scroll-animations-1/#view-timelines-ranges>).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimelineRange {
    /// `cover`: from the first visible pixel of the subject to the last.
    Cover,
    /// `contain`: while the subject is completely visible, or fills the
    /// scrollport.
    Contain,
    /// `entry`: from the start of `cover` to the start of `contain`.
    Entry,
    /// `exit`: from the end of `contain` to the end of `cover`.
    Exit,
    /// `entry-crossing`: while the subject crosses the end edge.
    EntryCrossing,
    /// `exit-crossing`: while the subject crosses the start edge.
    ExitCrossing,
    /// `scroll`: the whole scroll range of the container.
    Scroll,
}

impl TimelineRange {
    /// Every name.
    pub const ALL: [TimelineRange; 7] = [
        TimelineRange::Cover,
        TimelineRange::Contain,
        TimelineRange::Entry,
        TimelineRange::Exit,
        TimelineRange::EntryCrossing,
        TimelineRange::ExitCrossing,
        TimelineRange::Scroll,
    ];

    /// The keyword.
    pub fn as_str(self) -> &'static str {
        match self {
            TimelineRange::Cover => "cover",
            TimelineRange::Contain => "contain",
            TimelineRange::Entry => "entry",
            TimelineRange::Exit => "exit",
            TimelineRange::EntryCrossing => "entry-crossing",
            TimelineRange::ExitCrossing => "exit-crossing",
            TimelineRange::Scroll => "scroll",
        }
    }

    /// The range of the keyword `ident`.
    pub fn of(ident: &str) -> Option<TimelineRange> {
        TimelineRange::ALL
            .into_iter()
            .find(|name| ident.eq_ignore_ascii_case(name.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_prelude() {
        let rule = ImportRule::parse(&crate::parse_component_values("url(\"x.css\") layer print"))
            .expect("valid @import");
        assert_eq!(rule.url, "x.css");
        assert!(!rule.media.is_empty());
        assert_eq!(rule.supports, None);
        let rule = ImportRule::parse(&crate::parse_component_values(
            "'a.css' supports(display: grid) screen",
        ))
        .expect("valid @import");
        let Some(SupportsCondition::Declaration(d)) = &rule.supports else {
            panic!("expected a declaration condition");
        };
        assert_eq!(d.name, "display");
        assert!(!rule.media.is_empty());
        let rule = ImportRule::parse(&crate::parse_component_values(
            "'a.css' supports((display: grid) and (not (x: y)))",
        ))
        .expect("valid @import");
        assert!(matches!(rule.supports, Some(SupportsCondition::And(_))));
        assert!(ImportRule::parse(&crate::parse_component_values("foo")).is_none());
    }
}
