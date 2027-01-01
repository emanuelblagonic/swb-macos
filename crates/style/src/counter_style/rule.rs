//! `@counter-style` rules: their descriptors, as the cascade and `CSSCounterStyleRule` use
//! them. <https://www.w3.org/TR/css-counter-styles-3/#the-counter-style-rule>
//!
//! The descriptors are parsed when the sheet is read. An invalid one is left out: the one
//! before it stays, and the rule too, also one that has no symbols (Chrome 159).

use std::fmt::Write as _;
use std::sync::Arc;

use swb_css::{
    Declaration, ParseError, Parser, parse_component_values, serialize_identifier, serialize_string,
};

use super::{MAX_SYMBOLS, MAX_TEXT, alphabetic, can_be_defined, canonical_name, numeric};
use crate::properties::longhand::is_reserved_ident;

type ParseResult<T> = Result<T, ParseError>;

/// A `<symbol>`: a string or an identifier. (Chrome takes no images.)
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Symbol {
    pub(super) text: Arc<str>,
    /// True if it was written as an identifier.
    identifier: bool,
}

impl Symbol {
    pub(super) fn string(text: &str) -> Symbol {
        Symbol {
            text: Arc::from(text),
            identifier: false,
        }
    }

    fn parse(p: &mut Parser<'_>) -> ParseResult<Symbol> {
        if let Ok(text) = p.expect_string() {
            return Ok(Symbol::string(text));
        }
        let name = p.expect_ident()?;
        if is_reserved_ident(name) {
            return Err(ParseError::Invalid);
        }
        Ok(Symbol {
            text: Arc::from(name),
            identifier: true,
        })
    }

    pub(super) fn write_css(&self, out: &mut String) {
        if self.identifier {
            serialize_identifier(&self.text, out);
        } else {
            serialize_string(&self.text, out);
        }
    }

    fn css(&self) -> String {
        let mut out = String::new();
        self.write_css(&mut out);
        out
    }
}

/// The `system` descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum System {
    Cyclic,
    Numeric,
    Alphabetic,
    Symbolic,
    Additive,
    /// With the value of the first symbol.
    Fixed(i32),
    Extends(Arc<str>),
}

impl System {
    fn parse(p: &mut Parser<'_>) -> ParseResult<System> {
        let name = p.expect_ident()?.to_ascii_lowercase();
        Ok(match name.as_str() {
            "cyclic" => System::Cyclic,
            "numeric" => System::Numeric,
            "alphabetic" => System::Alphabetic,
            "symbolic" => System::Symbolic,
            "additive" => System::Additive,
            "fixed" if p.is_exhausted() => System::Fixed(1),
            "fixed" => System::Fixed(p.expect_integer()?),
            "extends" => System::Extends(parse_style_name(p)?),
            _ => return Err(ParseError::Invalid),
        })
    }

    pub(super) fn name(&self) -> &'static str {
        match self {
            System::Cyclic => "cyclic",
            System::Numeric => "numeric",
            System::Alphabetic => "alphabetic",
            System::Symbolic => "symbolic",
            System::Additive => "additive",
            System::Fixed(_) => "fixed",
            System::Extends(_) => "extends",
        }
    }

    fn css(&self) -> String {
        match self {
            System::Fixed(first) => format!("fixed {first}"),
            System::Extends(name) => {
                let mut out = String::from("extends ");
                serialize_identifier(name, &mut out);
                out
            }
            other => other.name().to_owned(),
        }
    }

    /// The number of `symbols` that the system needs.
    pub(super) fn least_symbols(&self) -> usize {
        match self {
            System::Numeric | System::Alphabetic => 2,
            System::Additive | System::Extends(_) => 0,
            System::Cyclic | System::Symbolic | System::Fixed(_) => 1,
        }
    }

    /// The values of `range: auto`.
    pub(super) fn range(&self) -> (i32, i32) {
        let first = match self {
            System::Alphabetic | System::Symbolic => 1,
            System::Additive => 0,
            _ => i32::MIN,
        };
        (first, i32::MAX)
    }

    /// True if a negative value is the text of its absolute value with a sign.
    pub(super) fn has_sign(&self) -> bool {
        !matches!(self, System::Cyclic | System::Fixed(_))
    }
}

/// The `range` descriptor.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Range {
    Auto,
    /// Ranges with both ends. `infinite` is the end of the integers.
    List(Arc<[(i32, i32)]>),
}

impl Range {
    fn parse(p: &mut Parser<'_>) -> ParseResult<Range> {
        if p.expect_ident_matching("auto").is_ok() {
            return Ok(Range::Auto);
        }
        let bound = |p: &mut Parser<'_>, infinite: i32| {
            if p.expect_ident_matching("infinite").is_ok() {
                Ok(infinite)
            } else {
                p.expect_integer()
            }
        };
        let list = p.parse_comma_separated(|p| {
            let low = bound(p, i32::MIN)?;
            let high = bound(p, i32::MAX)?;
            if low > high {
                return Err(ParseError::Invalid);
            }
            Ok((low, high))
        })?;
        Ok(Range::List(Arc::from(list)))
    }

    fn css(&self) -> String {
        let Range::List(list) = self else {
            return "auto".to_owned();
        };
        let bound = |value: i32, infinite: i32| {
            if value == infinite {
                "infinite".to_owned()
            } else {
                value.to_string()
            }
        };
        let list: Vec<String> = list
            .iter()
            .map(|&(low, high)| format!("{} {}", bound(low, i32::MIN), bound(high, i32::MAX)))
            .collect();
        list.join(", ")
    }
}

/// A weight of `additive-symbols` or the length of `pad`, with its symbol, in any order.
fn parse_weighted(p: &mut Parser<'_>) -> ParseResult<(u32, Symbol)> {
    let weight = |p: &mut Parser<'_>| {
        let value = p.expect_integer()?;
        u32::try_from(value).map_err(|_| ParseError::Invalid)
    };
    if let Ok(value) = p.try_parse(weight) {
        return Ok((value, Symbol::parse(p)?));
    }
    let symbol = Symbol::parse(p)?;
    Ok((weight(p)?, symbol))
}

/// A style name for `extends` and `fallback`: not `none`.
fn parse_style_name(p: &mut Parser<'_>) -> ParseResult<Arc<str>> {
    let name = p.expect_ident()?;
    if is_reserved_ident(name) || name.eq_ignore_ascii_case("none") {
        return Err(ParseError::Invalid);
    }
    Ok(canonical_name(name))
}

/// The descriptors, in the order of `cssText`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CounterStyleDescriptor {
    /// `system`
    System,
    /// `symbols`
    Symbols,
    /// `additive-symbols`
    AdditiveSymbols,
    /// `negative`
    Negative,
    /// `prefix`
    Prefix,
    /// `suffix`
    Suffix,
    /// `range`
    Range,
    /// `pad`
    Pad,
    /// `fallback`
    Fallback,
    /// `speak-as`
    SpeakAs,
}

impl CounterStyleDescriptor {
    const ALL: [(CounterStyleDescriptor, &'static str); 10] = [
        (CounterStyleDescriptor::System, "system"),
        (CounterStyleDescriptor::Symbols, "symbols"),
        (CounterStyleDescriptor::AdditiveSymbols, "additive-symbols"),
        (CounterStyleDescriptor::Negative, "negative"),
        (CounterStyleDescriptor::Prefix, "prefix"),
        (CounterStyleDescriptor::Suffix, "suffix"),
        (CounterStyleDescriptor::Pad, "pad"),
        (CounterStyleDescriptor::Range, "range"),
        (CounterStyleDescriptor::Fallback, "fallback"),
        (CounterStyleDescriptor::SpeakAs, "speak-as"),
    ];
}

/// An `@counter-style` rule.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CounterStyleRule {
    name: Arc<str>,
    system: Option<System>,
    symbols: Box<[Symbol]>,
    additive: Box<[(u32, Symbol)]>,
    pub(super) negative: Option<(Symbol, Option<Symbol>)>,
    pub(super) prefix: Option<Symbol>,
    pub(super) suffix: Option<Symbol>,
    pub(super) range: Option<Range>,
    pub(super) pad: Option<(u32, Symbol)>,
    pub(super) fallback: Option<Arc<str>>,
    speak_as: Option<Arc<str>>,
}

impl CounterStyleRule {
    /// The rule that the parser read.
    pub(crate) fn new(rule: &swb_css::CounterStyleRule) -> CounterStyleRule {
        let mut new = CounterStyleRule {
            name: canonical_name(&rule.name),
            ..CounterStyleRule::default()
        };
        for declaration in &rule.declarations {
            new.add(declaration);
        }
        new
    }

    fn add(&mut self, declaration: &Declaration) {
        let descriptor = CounterStyleDescriptor::ALL
            .iter()
            .find(|(_, name)| *name == declaration.name);
        if let Some(&(descriptor, _)) = descriptor
            && !declaration.important
        {
            // An invalid value leaves the one before it.
            let _ = self.parse(descriptor, &mut Parser::new(&declaration.value));
        }
    }

    /// Sets `descriptor` to the value in `p`.
    fn parse(&mut self, descriptor: CounterStyleDescriptor, p: &mut Parser<'_>) -> ParseResult<()> {
        use CounterStyleDescriptor as D;
        match descriptor {
            D::System => self.system = Some(whole(p, System::parse)?),
            D::Symbols => {
                let mut symbols = vec![Symbol::parse(p)?];
                while !p.is_exhausted() {
                    symbols.push(Symbol::parse(p)?);
                }
                self.symbols = symbols.into();
            }
            D::AdditiveSymbols => {
                let symbols = whole(p, |p| p.parse_comma_separated(parse_weighted))?;
                if !symbols.is_sorted_by(|a, b| a.0 > b.0) {
                    return Err(ParseError::Invalid);
                }
                self.additive = symbols.into();
            }
            D::Negative => {
                let before = Symbol::parse(p)?;
                let after = if p.is_exhausted() {
                    None
                } else {
                    Some(whole(p, Symbol::parse)?)
                };
                self.negative = Some((before, after));
            }
            D::Prefix => self.prefix = Some(whole(p, Symbol::parse)?),
            D::Suffix => self.suffix = Some(whole(p, Symbol::parse)?),
            D::Range => self.range = Some(whole(p, Range::parse)?),
            D::Pad => self.pad = Some(whole(p, parse_weighted)?),
            D::Fallback => self.fallback = Some(whole(p, parse_style_name)?),
            D::SpeakAs => self.speak_as = Some(whole(p, parse_style_name)?),
        }
        Ok(())
    }

    /// The name of the style.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The system: `symbolic` without the descriptor.
    pub(super) fn system(&self) -> &System {
        self.system.as_ref().unwrap_or(&System::Symbolic)
    }

    /// The name of the style that this one extends.
    pub(super) fn extends(&self) -> Option<&str> {
        match self.system() {
            System::Extends(name) => Some(name),
            _ => None,
        }
    }

    /// True if the rule defines a style: it has the symbols that its system needs. A style that
    /// extends another one has none of its own.
    pub(super) fn is_complete(&self) -> bool {
        match self.system() {
            System::Extends(_) => self.symbols.is_empty() && self.additive.is_empty(),
            System::Additive => !self.additive.is_empty(),
            system => self.symbols.len() >= system.least_symbols(),
        }
    }

    /// The value of `descriptor` as `CSSCounterStyleRule` gives it: empty if the rule does not
    /// have it.
    pub fn descriptor(&self, descriptor: CounterStyleDescriptor) -> String {
        use CounterStyleDescriptor as D;
        let symbol = |symbol: &Option<Symbol>| symbol.as_ref().map(Symbol::css);
        let weighted = |(weight, symbol): &(u32, Symbol)| format!("{weight} {}", symbol.css());
        let name = |name: &Arc<str>| {
            let mut out = String::new();
            serialize_identifier(name, &mut out);
            out
        };
        match descriptor {
            D::System => self.system.as_ref().map(System::css),
            D::Symbols => {
                let symbols: Vec<String> = self.symbols.iter().map(Symbol::css).collect();
                Some(symbols.join(" "))
            }
            D::AdditiveSymbols => {
                let symbols: Vec<String> = self.additive.iter().map(weighted).collect();
                Some(symbols.join(", "))
            }
            D::Negative => self.negative.as_ref().map(|(before, after)| {
                let after = symbol(after).map(|after| format!(" {after}"));
                before.css() + after.as_deref().unwrap_or_default()
            }),
            D::Prefix => symbol(&self.prefix),
            D::Suffix => symbol(&self.suffix),
            D::Range => self.range.as_ref().map(Range::css),
            D::Pad => self.pad.as_ref().map(weighted),
            D::Fallback => self.fallback.as_ref().map(name),
            D::SpeakAs => self.speak_as.as_ref().map(name),
        }
        .unwrap_or_default()
    }

    /// `cssText`.
    pub fn css_text(&self) -> String {
        let mut out = String::from("@counter-style ");
        serialize_identifier(&self.name, &mut out);
        out.push_str(" {");
        for (descriptor, name) in CounterStyleDescriptor::ALL {
            let value = self.descriptor(descriptor);
            if !value.is_empty() {
                let _ = write!(out, " {name}: {value};");
            }
        }
        out.push_str(" }");
        out
    }

    /// The setter of `name`. False if nothing changed: a script cannot give a rule a name
    /// that no rule can have.
    pub fn set_name(&mut self, text: &str) -> bool {
        let values = parse_component_values(text);
        let mut p = Parser::new(&values);
        let Ok(name) = whole(&mut p, parse_style_name) else {
            return false;
        };
        if !can_be_defined(&name) || name == self.name {
            return false;
        }
        self.name = name;
        true
    }

    /// The setter of `descriptor`. False if nothing changed: an invalid value, another system,
    /// or symbols that do not fit the system (Chrome 159).
    /// <https://www.w3.org/TR/css-counter-styles-3/#the-csscounterstylerule-interface>
    pub fn set_descriptor(&mut self, descriptor: CounterStyleDescriptor, text: &str) -> bool {
        let values = parse_component_values(text);
        let mut new = self.clone();
        if new.parse(descriptor, &mut Parser::new(&values)).is_err() {
            return false;
        }
        let fits = match descriptor {
            CounterStyleDescriptor::System => new.system().name() == self.system().name(),
            CounterStyleDescriptor::Symbols | CounterStyleDescriptor::AdditiveSymbols => {
                new.extends().is_none() && (new.is_complete() || !self.is_complete())
            }
            _ => true,
        };
        if !fits || new == *self {
            return false;
        }
        *self = new;
        true
    }

    /// Appends the text of `value` without its sign.
    pub(super) fn write(&self, value: i32, out: &mut String) -> bool {
        write(self.system(), &self.symbols, &self.additive, value, out)
    }
}

/// Parses a whole value with `f`.
fn whole<T>(
    p: &mut Parser<'_>,
    f: impl FnOnce(&mut Parser<'_>) -> ParseResult<T>,
) -> ParseResult<T> {
    let value = f(p)?;
    p.expect_exhausted()?;
    Ok(value)
}

/// Appends the text of `value` in `system`, without a sign. False if there is none, or if it
/// would be too long; then `out` can have a part of it.
pub(super) fn write(
    system: &System,
    symbols: &[Symbol],
    additive: &[(u32, Symbol)],
    value: i32,
    out: &mut String,
) -> bool {
    let limit = out.len() + MAX_TEXT;
    let size = value.unsigned_abs();
    let mut push = |symbol: Option<&Symbol>| {
        let Some(symbol) = symbol else {
            return false;
        };
        let fits = out.len() + symbol.text.len() <= limit;
        if fits {
            out.push_str(&symbol.text);
        }
        fits
    };
    let Ok(count) = i64::try_from(symbols.len()) else {
        return false;
    };
    let index = |i: i64| usize::try_from(i).ok().and_then(|i| symbols.get(i));
    match system {
        System::Cyclic if count > 0 => push(index((i64::from(value) - 1).rem_euclid(count))),
        System::Fixed(first) => push(index(i64::from(value) - i64::from(*first))),
        System::Numeric => numeric(size, symbols.len())
            .iter()
            .all(|&i| push(symbols.get(i))),
        System::Alphabetic => {
            size > 0
                && alphabetic(size, symbols.len())
                    .iter()
                    .all(|&i| push(symbols.get(i)))
        }
        System::Symbolic if count > 0 && size > 0 => {
            let last = i64::from(size) - 1;
            let repeat = usize::try_from(last / count + 1).unwrap_or(usize::MAX);
            repeat <= MAX_SYMBOLS && (0..repeat).all(|_| push(index(last % count)))
        }
        System::Additive => write_additive(additive, size, push),
        System::Cyclic | System::Symbolic | System::Extends(_) => false,
    }
}

/// <https://www.w3.org/TR/css-counter-styles-3/#additive-system>
fn write_additive(
    symbols: &[(u32, Symbol)],
    mut value: u32,
    mut push: impl FnMut(Option<&Symbol>) -> bool,
) -> bool {
    if value == 0 {
        let zero = symbols.iter().find(|(weight, _)| *weight == 0);
        return push(zero.map(|(_, symbol)| symbol));
    }
    let mut written = 0;
    while value > 0 {
        // The weights fall. Each step writes a symbol, so there are few.
        let next = symbols.partition_point(|(weight, _)| *weight > value);
        let Some((weight, symbol)) = symbols.get(next) else {
            return false;
        };
        let Some(repeat) = value.checked_div(*weight) else {
            return false;
        };
        value %= weight;
        written += repeat as usize;
        if written > MAX_SYMBOLS || !(0..repeat).all(|_| push(Some(symbol))) {
            return false;
        }
    }
    true
}
