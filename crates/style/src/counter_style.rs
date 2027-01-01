//! Counter styles: the text of a counter value, for `counter()`, `counters()` and the
//! markers of list items.
//!
//! A style is a predefined one ([`predefined`]), one that an `@counter-style` rule of the
//! page defines ([`rule`]), or a `symbols()` function (CSS Counter Styles 3,
//! <https://www.w3.org/TR/css-counter-styles-3/>). [`CounterStyles`] holds the rules that
//! apply to a document and makes the texts.
//!
//! Measured in Chrome 159 where the specification leaves a choice, or where Chrome departs
//! from it:
//!
//! - A name that no rule defines acts as `decimal`, and so does one whose rules have no
//!   symbols to count with. Such a rule does not hide an earlier one, or a predefined style.
//! - Rules can define every predefined name again but `decimal`, `disc`, `circle`, `square`,
//!   `disclosure-open` and `disclosure-closed`.
//! - A text that would repeat a symbol more than [`MAX_SYMBOLS`] times, or a `pad` to more
//!   characters, gives way to the fallback style.
//! - A fallback gives its text with its sign and its `pad`, but without its prefix and suffix.

mod predefined;
mod rule;

use std::collections::HashMap;
use std::sync::Arc;

use smallvec::SmallVec;
use swb_css::serialize_string;

use self::predefined::{Algorithm, Predefined};
pub use self::rule::{CounterStyleDescriptor, CounterStyleRule};
use self::rule::{Range, Symbol, System};

/// The most symbols that a style writes for one value, as in Chrome 159.
const MAX_SYMBOLS: usize = 120;

/// The most bytes that a rule's symbols, its sign and its `pad` each add to one text: a page with
/// a long symbol and many values would otherwise make gigabytes. Chrome has no such limit.
const MAX_TEXT: usize = 4 << 10;

/// The most styles that are tried for one value (`fallback`).
const MAX_STEPS: usize = 32;

/// The computed `list-style-type`, and the style of `counter()` and `counters()`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ListStyleType {
    /// `disc`
    #[default]
    Disc,
    /// `circle`
    Circle,
    /// `square`
    Square,
    /// `decimal`
    Decimal,
    /// `disclosure-open`
    DisclosureOpen,
    /// `disclosure-closed`
    DisclosureClosed,
    /// `none`
    None,
    /// Another style: a predefined one (in lower case) or one that an `@counter-style` rule
    /// can define.
    Name(Arc<str>),
    /// `symbols()`
    Symbols(Arc<Symbols>),
    /// A string: the marker itself. Not for `counter()`.
    String(Arc<str>),
}

/// The styles that no rule can define again, with their names.
const FIXED_NAMES: [(&str, ListStyleType); 6] = [
    ("disc", ListStyleType::Disc),
    ("circle", ListStyleType::Circle),
    ("square", ListStyleType::Square),
    ("decimal", ListStyleType::Decimal),
    ("disclosure-open", ListStyleType::DisclosureOpen),
    ("disclosure-closed", ListStyleType::DisclosureClosed),
];

impl ListStyleType {
    /// The style with the name `name` (not `none`, which is no style name).
    pub(crate) fn from_name(name: &str) -> ListStyleType {
        FIXED_NAMES
            .iter()
            .find(|(fixed, _)| name.eq_ignore_ascii_case(fixed))
            .map_or_else(
                || ListStyleType::Name(canonical_name(name)),
                |(_, style)| style.clone(),
            )
    }

    /// The name of the style; `None` for a string and `symbols()`.
    fn name(&self) -> Option<&str> {
        match self {
            ListStyleType::Name(name) => Some(name),
            ListStyleType::None => Some("none"),
            ListStyleType::Symbols(_) | ListStyleType::String(_) => None,
            fixed => FIXED_NAMES
                .iter()
                .find(|(_, style)| style == fixed)
                .map(|(name, _)| *name),
        }
    }

    /// The CSS text.
    pub fn to_css(&self) -> String {
        let mut out = String::new();
        match self {
            ListStyleType::Name(name) => swb_css::serialize_identifier(name, &mut out),
            ListStyleType::String(text) => serialize_string(text, &mut out),
            ListStyleType::Symbols(symbols) => symbols.write_css(&mut out),
            other => out.push_str(other.name().unwrap_or_default()),
        }
        out
    }
}

/// `name`, in lower case if it is the name of a predefined style.
fn canonical_name(name: &str) -> Arc<str> {
    let lower = name.to_ascii_lowercase();
    if predefined::find(&lower).is_some() {
        Arc::from(lower)
    } else {
        Arc::from(name)
    }
}

/// True if an `@counter-style` rule can have the name `name`.
fn can_be_defined(name: &str) -> bool {
    !name.eq_ignore_ascii_case("none")
        && !FIXED_NAMES
            .iter()
            .any(|(fixed, _)| name.eq_ignore_ascii_case(fixed))
}

/// A `symbols()` function.
/// <https://www.w3.org/TR/css-counter-styles-3/#symbols-function>
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbols {
    system: System,
    symbols: Box<[Symbol]>,
}

impl Symbols {
    /// A function of `system` with the strings `symbols`; `None` if they are too few for it.
    pub(crate) fn new(system: Option<&str>, symbols: &[&str]) -> Option<Symbols> {
        let system = match system.map(str::to_ascii_lowercase).as_deref() {
            None | Some("symbolic") => System::Symbolic,
            Some("cyclic") => System::Cyclic,
            Some("numeric") => System::Numeric,
            Some("alphabetic") => System::Alphabetic,
            Some("fixed") => System::Fixed(1),
            Some(_) => return None,
        };
        (symbols.len() >= system.least_symbols()).then(|| Symbols {
            system,
            symbols: symbols.iter().map(|s| Symbol::string(s)).collect(),
        })
    }

    fn write_css(&self, out: &mut String) {
        out.push_str("symbols(");
        let system = match self.system {
            System::Symbolic => None,
            System::Fixed(_) => Some("fixed"),
            ref other => Some(other.name()),
        };
        let words = system.map(str::to_owned).into_iter();
        let words = words.chain(self.symbols.iter().map(|symbol| {
            let mut text = String::new();
            symbol.write_css(&mut text);
            text
        }));
        out.push_str(&words.collect::<Vec<_>>().join(" "));
        out.push(')');
    }
}

/// How a style makes the text of a value without its sign.
#[derive(Clone, Debug, PartialEq)]
enum Base {
    Predefined(&'static Predefined),
    /// The system and the symbols of a rule (not [`System::Extends`]).
    Rule(Arc<CounterStyleRule>),
}

/// A style with every descriptor, from its own rule or from the style that it extends.
#[derive(Clone, Debug, PartialEq)]
struct Resolved {
    base: Base,
    negative: (Arc<str>, Arc<str>),
    prefix: Arc<str>,
    suffix: Arc<str>,
    /// The ranges in ascending order, without overlaps. `None`: those of `base`.
    range: Option<Arc<[(i32, i32)]>>,
    pad: Option<(u32, Arc<str>)>,
    fallback: Arc<str>,
}

/// The `@counter-style` rules that apply to a document, by name.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct CounterStyles {
    styles: HashMap<Arc<str>, Resolved>,
}

/// What makes a text: a resolved rule, a predefined style or a `symbols()` function.
#[derive(Clone, Copy)]
enum Maker<'a> {
    Predefined(&'static Predefined),
    Rule(&'a Resolved),
    Symbols(&'a Symbols),
}

impl CounterStyles {
    /// The styles of `rules`: of two with the same name, the later one counts.
    pub(crate) fn new<'r>(rules: impl Iterator<Item = &'r Arc<CounterStyleRule>>) -> Self {
        let rules: HashMap<&str, &Arc<CounterStyleRule>> = rules
            .filter(|rule| rule.is_complete())
            .map(|rule| (rule.name(), rule))
            .collect();
        let mut styles = HashMap::new();
        for rule in rules.values() {
            resolve(rule, &rules, &mut styles);
        }
        CounterStyles { styles }
    }

    fn maker(&self, name: &str) -> Maker<'_> {
        self.styles.get(name).map_or_else(
            || Maker::Predefined(predefined::find(name).unwrap_or(&predefined::DECIMAL)),
            Maker::Rule,
        )
    }

    fn maker_of<'a>(&'a self, style: &'a ListStyleType) -> Maker<'a> {
        match style {
            ListStyleType::Symbols(symbols) => Maker::Symbols(symbols),
            other => self.maker(other.name().unwrap_or("decimal")),
        }
    }

    /// The text of a list item marker with `content: normal`: the text of `value` in `style`
    /// with its prefix and suffix. Empty for `none`. A longer text than `limit` bytes can be
    /// cut there.
    /// <https://www.w3.org/TR/css-lists-3/#text-markers>
    pub(crate) fn marker_text(&self, style: &ListStyleType, value: i32, limit: usize) -> String {
        let mut text = String::new();
        let push = |text: &mut String, part: &str| {
            let end = part.floor_char_boundary(limit.saturating_sub(text.len()));
            text.push_str(part.get(..end).unwrap_or_default());
        };
        match style {
            ListStyleType::None => {}
            ListStyleType::String(string) => push(&mut text, string),
            _ => {
                let maker = self.maker_of(style);
                let (prefix, suffix) = maker.affixes();
                push(&mut text, prefix);
                self.write(maker, value, &mut text);
                push(&mut text, suffix);
            }
        }
        text
    }

    /// Appends the text of `counter(name, style)` for a counter with the value `value`.
    pub(crate) fn counter_text(&self, style: &ListStyleType, value: i32, out: &mut String) {
        if !matches!(style, ListStyleType::None | ListStyleType::String(_)) {
            self.write(self.maker_of(style), value, out);
        }
    }

    /// Appends the text of `value`, in the first style from `maker` on that has one.
    /// <https://www.w3.org/TR/css-counter-styles-3/#generate-a-counter>
    fn write<'a>(&'a self, mut maker: Maker<'a>, value: i32, out: &mut String) {
        let start = out.len();
        for _ in 0..MAX_STEPS {
            if maker.has(value) && maker.write(value, out) {
                return;
            }
            out.truncate(start);
            maker = self.maker(maker.fallback());
        }
        let _ = Maker::Predefined(&predefined::DECIMAL).write(value, out);
    }
}

/// Adds the style of `rule` to `styles`, with those that it extends. Rules that extend each
/// other in a circle all extend `decimal`.
/// <https://www.w3.org/TR/css-counter-styles-3/#extends-system>
fn resolve(
    rule: &Arc<CounterStyleRule>,
    rules: &HashMap<&str, &Arc<CounterStyleRule>>,
    styles: &mut HashMap<Arc<str>, Resolved>,
) {
    // The rules of the chain that have no style yet, from `rule` on, and their places.
    let mut chain: Vec<&Arc<CounterStyleRule>> = Vec::new();
    let mut places: HashMap<&str, usize> = HashMap::new();
    let mut next = Some(rule);
    let mut base = None;
    while let Some(rule) = next {
        if let Some(done) = styles.get(rule.name()) {
            base = Some(done.clone());
            break;
        }
        if let Some(&first) = places.get(rule.name()) {
            for rule in chain.drain(first..) {
                let style = Resolved::predefined(&predefined::DECIMAL).with(rule);
                styles.insert(Arc::from(rule.name()), style);
            }
            base = styles.get(rule.name()).cloned();
            break;
        }
        places.insert(rule.name(), chain.len());
        chain.push(rule);
        let Some(extended) = rule.extends() else {
            base = Some(Resolved::own(rule));
            break;
        };
        next = rules.get(extended).copied();
        if next.is_none() {
            base = predefined::find(extended).map(Resolved::predefined);
        }
    }
    let mut style = base.unwrap_or_else(|| Resolved::predefined(&predefined::DECIMAL));
    for rule in chain.into_iter().rev() {
        style = style.with(rule);
        styles.insert(Arc::from(rule.name()), style.clone());
    }
}

impl Resolved {
    /// What a rule starts from that extends `style`.
    fn predefined(style: &'static Predefined) -> Resolved {
        Resolved {
            base: Base::Predefined(style),
            negative: (Arc::from(style.negative), Arc::default()),
            prefix: Arc::default(),
            suffix: Arc::from(style.suffix),
            range: None,
            pad: (style.pad > 0).then(|| (style.pad, Arc::from("0"))),
            fallback: Arc::from(style.fallback),
        }
    }

    /// What a rule starts from that extends no style.
    fn own(rule: &Arc<CounterStyleRule>) -> Resolved {
        Resolved {
            base: Base::Rule(Arc::clone(rule)),
            ..Resolved::predefined(&predefined::DECIMAL)
        }
    }

    /// The style with the descriptors that `rule` has.
    fn with(mut self, rule: &CounterStyleRule) -> Resolved {
        if let Some((before, after)) = &rule.negative {
            let after = after.as_ref().map(|s| Arc::clone(&s.text));
            self.negative = (Arc::clone(&before.text), after.unwrap_or_default());
        }
        if let Some(prefix) = &rule.prefix {
            self.prefix = Arc::clone(&prefix.text);
        }
        if let Some(suffix) = &rule.suffix {
            self.suffix = Arc::clone(&suffix.text);
        }
        match &rule.range {
            Some(Range::Auto) => self.range = None,
            Some(Range::List(list)) => self.range = Some(merged(list)),
            None => {}
        }
        if let Some((length, symbol)) = &rule.pad {
            self.pad = Some((*length, Arc::clone(&symbol.text)));
        }
        if let Some(fallback) = &rule.fallback {
            self.fallback = Arc::clone(fallback);
        }
        self
    }
}

/// The ranges `list` in ascending order, without overlaps.
fn merged(list: &[(i32, i32)]) -> Arc<[(i32, i32)]> {
    let mut list = list.to_vec();
    list.sort_unstable();
    let mut out: Vec<(i32, i32)> = Vec::with_capacity(list.len());
    for (low, high) in list {
        match out.last_mut() {
            Some(last) if low <= last.1 => last.1 = last.1.max(high),
            _ => out.push((low, high)),
        }
    }
    Arc::from(out)
}

impl<'a> Maker<'a> {
    /// The prefix and the suffix of a marker.
    fn affixes(self) -> (&'a str, &'a str) {
        match self {
            Maker::Predefined(style) => ("", style.suffix),
            Maker::Rule(style) => (&style.prefix, &style.suffix),
            Maker::Symbols(_) => ("", " "),
        }
    }

    fn fallback(self) -> &'a str {
        match self {
            Maker::Predefined(style) => style.fallback,
            Maker::Rule(style) => &style.fallback,
            Maker::Symbols(_) => "decimal",
        }
    }

    /// True if `value` is in the range of the style.
    fn has(self, value: i32) -> bool {
        let within = |(low, high): (i32, i32)| (low..=high).contains(&value);
        match self {
            Maker::Predefined(style) => within(style.range),
            Maker::Symbols(symbols) => within(symbols.system.range()),
            Maker::Rule(style) => match (&style.range, &style.base) {
                (Some(ranges), _) => {
                    let after = ranges.partition_point(|&(low, _)| low <= value);
                    after > 0 && ranges.get(after - 1).copied().is_some_and(within)
                }
                (None, Base::Predefined(base)) => within(base.range),
                (None, Base::Rule(base)) => within(base.system().range()),
            },
        }
    }

    /// Appends the text of `value`, with its sign and its padding. False if the style has
    /// none; then `out` can have a part of one.
    fn write(self, value: i32, out: &mut String) -> bool {
        let (sign, pad): ((&str, &str), Option<(u32, &str)>) = match self {
            Maker::Predefined(style) => (
                (style.negative, ""),
                (style.pad > 0).then_some((style.pad, "0")),
            ),
            Maker::Rule(style) => (
                (&style.negative.0, &style.negative.1),
                style
                    .pad
                    .as_ref()
                    .map(|(length, symbol)| (*length, &**symbol)),
            ),
            Maker::Symbols(_) => (("-", ""), None),
        };
        // `cyclic` and `fixed` count through the negative values.
        let signed = value < 0 && self.has_sign();
        if signed && sign.0.len() + sign.1.len() > MAX_TEXT
            || pad.is_some_and(|(length, _)| length as usize > MAX_SYMBOLS)
        {
            return false;
        }
        if signed {
            out.push_str(sign.0);
        }
        let start = out.len();
        if !self.write_value(value, out) {
            return false;
        }
        if let Some((length, symbol)) = pad {
            let text = out.get(start..).unwrap_or_default();
            let signs = if signed {
                count(sign.0) + count(sign.1)
            } else {
                0
            };
            let missing = (length as usize).saturating_sub(count(text) + signs);
            if missing.saturating_mul(symbol.len()) > MAX_TEXT {
                return false;
            }
            out.insert_str(start, &symbol.repeat(missing));
        }
        if signed {
            out.push_str(sign.1);
        }
        true
    }

    /// The predefined style whose texts the maker writes; `None` for its own symbols.
    fn predefined(self) -> Option<&'static Predefined> {
        match self {
            Maker::Predefined(style) => Some(style),
            Maker::Rule(style) => match &style.base {
                Base::Predefined(style) => Some(style),
                Base::Rule(_) => None,
            },
            Maker::Symbols(_) => None,
        }
    }

    fn has_sign(self) -> bool {
        if let Some(style) = self.predefined() {
            return !matches!(style.algorithm, Algorithm::Symbol(_) | Algorithm::Fixed(_));
        }
        match self {
            Maker::Rule(Resolved {
                base: Base::Rule(rule),
                ..
            }) => rule.system().has_sign(),
            Maker::Symbols(symbols) => symbols.system.has_sign(),
            _ => true,
        }
    }

    fn write_value(self, value: i32, out: &mut String) -> bool {
        if let Some(style) = self.predefined() {
            let counted = value >= 0 || !matches!(style.algorithm, Algorithm::Fixed(_));
            return counted && style.algorithm.write(value.unsigned_abs(), out);
        }
        match self {
            Maker::Rule(Resolved {
                base: Base::Rule(rule),
                ..
            }) => rule.write(value, out),
            Maker::Symbols(symbols) => {
                rule::write(&symbols.system, &symbols.symbols, &[], value, out)
            }
            _ => false,
        }
    }
}

/// The number of characters that `pad` counts.
fn count(text: &str) -> usize {
    text.chars().count()
}

/// The digits of a value as indices of symbols, from the highest.
type Digits = SmallVec<[usize; 32]>;

/// The digits of `value` in the positional system with `base` digits (at least two).
fn numeric(mut value: u32, base: usize) -> Digits {
    let base = u32::try_from(base).unwrap_or(u32::MAX).max(2);
    let mut digits = Digits::new();
    loop {
        digits.push((value % base) as usize);
        value /= base;
        if value == 0 {
            break;
        }
    }
    digits.reverse();
    digits
}

/// The digits of `value` in the alphabetic system: 1 is the first of `count` symbols (at
/// least two), and after the last one come two symbols. No digits for 0.
fn alphabetic(mut value: u32, count: usize) -> Digits {
    let base = u32::try_from(count).unwrap_or(u32::MAX).max(2);
    let mut digits = Digits::new();
    while value > 0 {
        value -= 1;
        digits.push((value % base) as usize);
        value /= base;
    }
    digits.reverse();
    digits
}

#[cfg(test)]
mod tests;
