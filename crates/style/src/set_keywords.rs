//! The set values of the properties that swb does not support, for
//! `getComputedStyle` only (M26 step 1, ADR 0067 amendment).
//!
//! `cssom/resolved/initial.rs` gives the initial value of 103 properties that
//! swb does not parse. A page that sets one of them (`html { scroll-behavior:
//! smooth }`) reads the value that it set in Chromium. This module keeps
//! the value for the properties whose value is one keyword of the grammar
//! (and for the CSS-wide keywords): the declaration goes through the cascade
//! as [`PropertyDeclaration::Keyword`] (origins, layers, specificity,
//! `!important`, `revert`, `revert-layer`, `all`), and the computed style
//! holds the result in [`SetKeywords`], inherited by the properties that
//! inherit. Layout and paint read none of it.
//!
//! What stays as it was (departures, listed in ADR 0067):
//!
//! - A value that is not one keyword (a length, a color, a string, a list, a
//!   function, two keywords, `var()`) keeps the initial value: the property
//!   is reset to it. A value of a property that has only the keywords of
//!   this table in its grammar is dropped when it is not one of them, as
//!   any invalid declaration is; a property that also takes other values
//!   (`open` in the table) counts a value that is not one identifier as
//!   valid, which is a guess without the grammar of those values.
//! - `CSS.supports()`, `@supports` and the CSSOM (`element.style`,
//!   `getPropertyValue()`, `setProperty()`, `cssText`) still say that swb does
//!   not know the property (the callers of `parse_declaration` see no
//!   change).
//! - `-webkit-line-break` is not linked with `line-break`.
//!
//! The keyword lists, the serialization of the resolved value and the
//! inheritance are Chromium 148's (`tools/probes/computed-set-keywords.json`).
//! Specifications: CSS Cascade 5 (<https://drafts.csswg.org/css-cascade-5/>) for
//! the cascade, each property's module for the grammar.

use std::sync::Arc;

use swb_css::{ComponentValue, trim_whitespace};

use crate::ComputedStyle;
use crate::properties::{CssWideKeyword, PropertyDeclaration, has_references};

/// The slot of the `all` declaration: it is not a property of the table.
pub(crate) const ALL: u8 = u8::MAX;

/// The value of a declaration of a property of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeywordValue {
    /// A keyword of the property: its index in the row's `keywords`.
    Keyword(u8),
    /// A CSS-wide keyword. A value that swb does not keep (the property
    /// reads its initial value) is `CssWide(Initial)`.
    CssWide(CssWideKeyword),
}

/// The computed values of the properties of the table that are not initial,
/// sorted by slot: (slot, index of the keyword). `ComputedStyle` holds them
/// in one optional shared record, so that an element without any pays one
/// pointer, and an element that inherits only inherited ones shares its
/// parent's record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetKeywords {
    entries: Vec<(u8, u8)>,
}

impl SetKeywords {
    /// The keyword index of `slot`, if it is not initial.
    fn get(&self, slot: u8) -> Option<u8> {
        self.entries
            .binary_search_by_key(&slot, |e| e.0)
            .ok()
            .map(|i| self.entries[i].1)
    }
}

/// A property of the table.
struct Row {
    /// The CSS name.
    name: &'static str,
    /// Inherited by default.
    inherited: bool,
    /// The grammar has values that are not one keyword.
    open: bool,
    /// The initial keyword.
    initial: &'static str,
    /// The keywords and their resolved values (empty: the keyword itself).
    /// A keyword with the same resolved value as an earlier one is the same
    /// value: the canonical spelling comes first.
    keywords: &'static [(&'static str, &'static str)],
}

/// A prefixed name of a property of the table, with its own spelling of
/// some keywords.
struct Alias {
    name: &'static str,
    of: &'static str,
    /// (keyword of the alias, keyword of the property); empty: the same
    /// keywords as the property.
    keywords: &'static [(&'static str, &'static str)],
}

macro_rules! kw {
    ($($k:literal),+) => { &[$(($k, "")),+] };
}

const AUTO_NONE: &[(&str, &str)] = kw!["auto", "none"];
const BREAK_BETWEEN: &[(&str, &str)] = kw![
    "auto",
    "avoid",
    "avoid-column",
    "avoid-page",
    "column",
    "left",
    "page",
    "recto",
    "right",
    "verso"
];
const BORDER_STYLES: &[(&str, &str)] = kw![
    "none", "dashed", "dotted", "double", "groove", "hidden", "inset", "outset", "ridge", "solid"
];
const BOXES: &[(&str, &str)] = kw![
    "border-box",
    "content-box",
    "fill-box",
    "stroke-box",
    "view-box"
];

/// Sorted by name (the unit test checks it). The index of a row is its slot.
#[rustfmt::skip]
static ROWS: &[Row] = &[
    row("-webkit-box-align", false, false, "stretch", kw!["baseline", "center", "end", "start", "stretch"]),
    row("-webkit-box-direction", false, false, "normal", kw!["normal", "reverse"]),
    row("-webkit-box-pack", false, false, "start", kw!["center", "end", "justify", "start"]),
    row("-webkit-line-break", true, false, "auto", kw!["after-white-space", "auto", "loose", "normal", "strict"]),
    row("-webkit-mask-box-image-repeat", false, true, "stretch", kw!["repeat", "round", "space", "stretch"]),
    row("-webkit-text-security", true, false, "none", kw!["circle", "disc", "none", "square"]),
    row("-webkit-user-drag", false, false, "auto", kw!["auto", "element", "none"]),
    row("backface-visibility", false, false, "visible", kw!["hidden", "visible"]),
    row("background-blend-mode", false, true, "normal", kw!["normal", "color", "color-burn", "color-dodge", "darken", "difference", "exclusion", "hard-light", "hue", "lighten", "luminosity", "multiply", "overlay", "saturation", "screen", "soft-light"]),
    row("baseline-source", false, false, "auto", kw!["auto", "first", "last"]),
    row("box-decoration-break", false, false, "slice", kw!["clone", "slice"]),
    row("break-after", false, false, "auto", BREAK_BETWEEN),
    row("break-before", false, false, "auto", BREAK_BETWEEN),
    row("break-inside", false, false, "auto", kw!["auto", "avoid", "avoid-column", "avoid-page"]),
    row("caret-animation", true, false, "auto", kw!["auto", "manual"]),
    row("caret-shape", true, false, "auto", kw!["auto", "bar", "block", "underscore"]),
    row("column-fill", false, false, "balance", kw!["auto", "balance"]),
    row("column-rule-style", false, false, "none", BORDER_STYLES),
    row("column-rule-width", false, true, "medium", &[("medium", "3px"), ("thin", "1px"), ("thick", "5px")]),
    row("column-span", false, false, "none", kw!["all", "none"]),
    row("font-kerning", true, false, "auto", kw!["auto", "none", "normal"]),
    row("font-optical-sizing", true, false, "auto", AUTO_NONE),
    row("font-palette", true, true, "normal", kw!["dark", "light", "normal"]),
    row("font-synthesis-small-caps", true, false, "auto", AUTO_NONE),
    row("font-synthesis-style", true, false, "auto", AUTO_NONE),
    row("font-synthesis-weight", true, false, "auto", AUTO_NONE),
    row("font-variant-alternates", true, true, "normal", kw!["historical-forms", "normal"]),
    row("font-variant-east-asian", true, true, "normal", kw!["full-width", "jis04", "jis78", "jis83", "jis90", "normal", "proportional-width", "ruby", "simplified", "traditional"]),
    row("font-variant-emoji", true, false, "normal", kw!["emoji", "normal", "text", "unicode"]),
    row("font-variant-position", true, false, "normal", kw!["normal", "sub", "super"]),
    row("forced-color-adjust", true, false, "auto", AUTO_NONE),
    row("image-orientation", true, true, "from-image", kw!["from-image", "none"]),
    row("math-shift", true, false, "normal", kw!["compact", "normal"]),
    row("math-style", true, false, "normal", kw!["compact", "normal"]),
    row("offset-path", false, true, "none", kw!["border-box", "content-box", "fill-box", "none", "padding-box", "stroke-box", "view-box"]),
    row("offset-position", false, true, "normal", &[("normal", ""), ("auto", ""), ("bottom", "50% 100%"), ("center", "50% 50%"), ("left", "0% 50%"), ("right", "100% 50%"), ("top", "50% 0%")]),
    row("offset-rotate", false, true, "auto", &[("auto", "auto 0deg"), ("reverse", "auto 180deg")]),
    row("overflow-clip-margin", false, true, "padding-box", &[("padding-box", "0px"), ("border-box", ""), ("content-box", "")]),
    row("print-color-adjust", true, false, "economy", kw!["economy", "exact"]),
    row("quotes", true, true, "auto", AUTO_NONE),
    row("ruby-align", true, false, "space-around", kw!["center", "space-around", "space-between", "start"]),
    row("ruby-position", true, false, "over", kw!["over", "under"]),
    row("scroll-behavior", false, false, "auto", kw!["auto", "smooth"]),
    row("scroll-snap-align", false, true, "none", kw!["center", "end", "none", "start"]),
    row("scroll-snap-stop", false, false, "normal", kw!["always", "normal"]),
    row("scroll-snap-type", false, true, "none", kw!["block", "both", "inline", "none", "x", "y"]),
    row("scrollbar-gutter", false, true, "auto", kw!["auto", "stable"]),
    row("shape-outside", false, true, "none", kw!["border-box", "content-box", "margin-box", "none", "padding-box"]),
    row("text-align-last", true, false, "auto", kw!["auto", "center", "end", "justify", "left", "right", "start"]),
    row("text-autospace", true, true, "no-autospace", kw!["no-autospace", "normal"]),
    row("text-combine-upright", true, true, "none", kw!["all", "none"]),
    row("text-emphasis-position", true, true, "over", kw!["over", "under"]),
    row("text-emphasis-style", true, true, "none", &[("none", ""), ("circle", ""), ("dot", ""), ("double-circle", ""), ("sesame", ""), ("triangle", ""), ("filled", "dot"), ("open", "open dot")]),
    row("text-justify", true, false, "auto", &[("auto", ""), ("inter-character", ""), ("inter-word", ""), ("none", ""), ("distribute", "inter-character")]),
    row("text-orientation", true, false, "mixed", &[("mixed", ""), ("sideways", ""), ("upright", ""), ("sideways-right", "sideways")]),
    row("text-rendering", true, false, "auto", kw!["auto", "geometricprecision", "optimizelegibility", "optimizespeed"]),
    row("text-spacing-trim", true, false, "normal", kw!["normal", "space-all", "space-first", "trim-start"]),
    row("transform-box", false, false, "view-box", BOXES),
    row("transform-style", false, false, "flat", kw!["flat", "preserve-3d"]),
    row("writing-mode", true, false, "horizontal-tb", &[("horizontal-tb", ""), ("sideways-lr", ""), ("sideways-rl", ""), ("vertical-lr", ""), ("vertical-rl", ""), ("lr", "horizontal-tb"), ("lr-tb", "horizontal-tb"), ("rl", "horizontal-tb"), ("rl-tb", "horizontal-tb"), ("tb", "vertical-rl"), ("tb-rl", "vertical-rl")]),
];

/// Sorted by name.
#[rustfmt::skip]
static ALIASES: &[Alias] = &[
    Alias { name: "-webkit-box-decoration-break", of: "box-decoration-break", keywords: &[] },
    Alias { name: "-webkit-ruby-position", of: "ruby-position", keywords: &[("before", "over"), ("after", "under")] },
    Alias { name: "-webkit-shape-outside", of: "shape-outside", keywords: &[] },
    Alias { name: "-webkit-text-combine", of: "text-combine-upright", keywords: &[("none", "none"), ("horizontal", "all")] },
    Alias { name: "-webkit-text-emphasis-position", of: "text-emphasis-position", keywords: &[] },
    Alias { name: "-webkit-text-emphasis-style", of: "text-emphasis-style", keywords: &[] },
    Alias { name: "-webkit-text-orientation", of: "text-orientation", keywords: &[("vertical-right", "mixed"), ("sideways", "sideways"), ("sideways-right", "sideways"), ("upright", "upright")] },
    Alias { name: "-webkit-writing-mode", of: "writing-mode", keywords: &[("horizontal-tb", "horizontal-tb"), ("vertical-lr", "vertical-lr"), ("vertical-rl", "vertical-rl")] },
];

/// The shorthands of the table: `font-synthesis` and `text-emphasis` (with
/// its prefixed alias).
const FONT_SYNTHESIS: &str = "font-synthesis";
const FONT_SYNTHESIS_PARTS: [&str; 3] = [
    "font-synthesis-weight",
    "font-synthesis-style",
    "font-synthesis-small-caps",
];
const FONT_SYNTHESIS_WORDS: [&str; 3] = ["weight", "style", "small-caps"];

const fn row(
    name: &'static str,
    inherited: bool,
    open: bool,
    initial: &'static str,
    keywords: &'static [(&'static str, &'static str)],
) -> Row {
    Row {
        name,
        inherited,
        open,
        initial,
        keywords,
    }
}

impl Row {
    /// The resolved value of keyword `index`.
    fn text(&self, index: u8) -> &'static str {
        self.keywords
            .get(usize::from(index))
            .map_or(
                "",
                |&(keyword, text)| {
                    if text.is_empty() { keyword } else { text }
                },
            )
    }

    /// The first keyword with the same resolved value as keyword `index`:
    /// the value is stored in this form.
    fn canonical(&self, index: u8) -> u8 {
        let text = self.text(index);
        (0..=index).find(|&i| self.text(i) == text).unwrap_or(index)
    }

    /// The canonical index of the initial keyword.
    fn initial_index(&self) -> u8 {
        let position = self
            .keywords
            .iter()
            .position(|&(keyword, _)| keyword == self.initial)
            .unwrap_or(0);
        self.canonical(u8::try_from(position).unwrap_or(0))
    }
}

fn row_of(name: &str) -> Option<(u8, &'static Row)> {
    let index = ROWS.binary_search_by_key(&name, |r| r.name).ok()?;
    Some((u8::try_from(index).ok()?, &ROWS[index]))
}

fn alias_of(name: &str) -> Option<&'static Alias> {
    let index = ALIASES.binary_search_by_key(&name, |a| a.name).ok()?;
    Some(&ALIASES[index])
}

/// True if `name` (lower case) is a name that this module handles: a
/// property of the table, an alias, one of the two shorthands.
pub(crate) fn handles(name: &str) -> bool {
    row_of(name).is_some() || alias_of(name).is_some() || shorthand_of(name).is_some()
}

/// The number of declarations that one declaration of `name` adds to a
/// block (for the memory estimate of rules made by scripts): 0 for a name
/// that is not in the table.
pub(crate) fn entries_of(name: &str) -> usize {
    if name == "all" {
        1
    } else if name == FONT_SYNTHESIS {
        FONT_SYNTHESIS_PARTS.len()
    } else {
        usize::from(handles(name))
    }
}

/// The shorthands that the table handles.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shorthand {
    FontSynthesis,
    TextEmphasis,
}

fn shorthand_of(name: &str) -> Option<Shorthand> {
    match name {
        FONT_SYNTHESIS => Some(Shorthand::FontSynthesis),
        "text-emphasis" | "-webkit-text-emphasis" => Some(Shorthand::TextEmphasis),
        _ => None,
    }
}

/// Parses the declaration `name: value` (`name` in lower case) of a property
/// of the table, or `all` with a CSS-wide keyword, and appends the
/// declarations to `out`. False if the name is not in the table or the value
/// is invalid (nothing is appended).
pub(crate) fn parse(
    name: &str,
    value: &[ComponentValue],
    out: &mut Vec<PropertyDeclaration>,
) -> bool {
    if name == "all" {
        let Some(keyword) = CssWideKeyword::from_value(value) else {
            return false;
        };
        out.push(PropertyDeclaration::Keyword(
            ALL,
            KeywordValue::CssWide(keyword),
        ));
        return true;
    }
    if let Some(shorthand) = shorthand_of(name) {
        return parse_shorthand(shorthand, value, out);
    }
    let Some(slot_value) = parse_longhand(name, value) else {
        return false;
    };
    let slot = slot_of(name);
    out.push(PropertyDeclaration::Keyword(slot, slot_value));
    true
}

/// The slot of a property or alias of the table.
fn slot_of(name: &str) -> u8 {
    let property = alias_of(name).map_or(name, |a| a.of);
    row_of(property).map_or(0, |(slot, _)| slot)
}

/// The value of a longhand declaration, `None` if it is invalid.
fn parse_longhand(name: &str, value: &[ComponentValue]) -> Option<KeywordValue> {
    let alias = alias_of(name);
    let (_, row) = row_of(alias.map_or(name, |a| a.of))?;
    if let Some(keyword) = CssWideKeyword::from_value(value) {
        return Some(KeywordValue::CssWide(keyword));
    }
    // A value that swb cannot keep reads the initial value.
    let other = Some(KeywordValue::CssWide(CssWideKeyword::Initial));
    if has_references(value) {
        return other;
    }
    let trimmed = trim_whitespace(value);
    let [ComponentValue::Ident(ident)] = trimmed else {
        return if row.open && !trimmed.is_empty() {
            other
        } else {
            None
        };
    };
    let word = match alias {
        Some(a) if !a.keywords.is_empty() => {
            a.keywords
                .iter()
                .find(|(k, _)| ident.eq_ignore_ascii_case(k))?
                .1
        }
        _ => ident,
    };
    match row
        .keywords
        .iter()
        .position(|(k, _)| word.eq_ignore_ascii_case(k))
    {
        Some(i) => Some(KeywordValue::Keyword(row.canonical(u8::try_from(i).ok()?))),
        None if row.open && ident.starts_with("--") => other,
        None => None,
    }
}

fn parse_shorthand(
    shorthand: Shorthand,
    value: &[ComponentValue],
    out: &mut Vec<PropertyDeclaration>,
) -> bool {
    let push = |name: &str, value: KeywordValue, out: &mut Vec<PropertyDeclaration>| {
        out.push(PropertyDeclaration::Keyword(slot_of(name), value));
    };
    let wide = CssWideKeyword::from_value(value).map(KeywordValue::CssWide);
    let initial = KeywordValue::CssWide(CssWideKeyword::Initial);
    match shorthand {
        Shorthand::TextEmphasis => {
            // The color is not kept: only the style is. A value without a
            // style keyword resets the style; one identifier is valid only
            // as a color keyword (`text-emphasis: red`).
            let longhand = parse_longhand("text-emphasis-style", value).or_else(|| {
                let trimmed = trim_whitespace(value);
                let valid = match trimmed {
                    [] => false,
                    [ComponentValue::Ident(name)] => {
                        crate::parse::color::color_keyword(name).is_some()
                    }
                    _ => true,
                };
                valid.then_some(initial)
            });
            let Some(style) = longhand else {
                return false;
            };
            push("text-emphasis-style", style, out);
            true
        }
        Shorthand::FontSynthesis => {
            if let Some(wide) = wide {
                for part in FONT_SYNTHESIS_PARTS {
                    push(part, wide, out);
                }
                return true;
            }
            if has_references(value) {
                for part in FONT_SYNTHESIS_PARTS {
                    push(part, initial, out);
                }
                return true;
            }
            let Some(enabled) = font_synthesis_words(value) else {
                return false;
            };
            for (part, on) in FONT_SYNTHESIS_PARTS.iter().zip(enabled) {
                let word = if on { "auto" } else { "none" };
                match parse_longhand(part, &[ComponentValue::Ident(word.into())]) {
                    Some(v) => push(part, v, out),
                    None => return false,
                }
            }
            true
        }
    }
}

/// `none | [weight || style || small-caps]`: which of the three are on.
fn font_synthesis_words(value: &[ComponentValue]) -> Option<[bool; 3]> {
    let mut on = [false; 3];
    let mut seen = 0;
    let mut none = false;
    for token in trim_whitespace(value) {
        match token {
            ComponentValue::Whitespace => {}
            ComponentValue::Ident(ident) => {
                seen += 1;
                if ident.eq_ignore_ascii_case("none") {
                    none = true;
                } else {
                    let i = FONT_SYNTHESIS_WORDS
                        .iter()
                        .position(|w| ident.eq_ignore_ascii_case(w))?;
                    if std::mem::replace(&mut on[i], true) {
                        return None;
                    }
                }
            }
            _ => return None,
        }
    }
    // `none` stands alone.
    if seen == 0 || (none && seen > 1) {
        return None;
    }
    Some(on)
}

/// Where the keyword declarations of one element stand in the cascade: the
/// winner of each property that a declaration named. Made when the first
/// declaration of the table is met, so that an element without any pays
/// nothing.
#[derive(Default)]
pub(crate) struct Winners<'d> {
    slots: Vec<Slot<'d>>,
}

/// The cascade state of one property.
struct Slot<'d> {
    id: u8,
    winner: Option<&'d KeywordValue>,
    /// An author-level `revert` won: the lower author declarations drop.
    reverted: bool,
    /// The positions of the `revert-layer` declarations that won, one per
    /// cascade context.
    floors: Vec<u64>,
}

impl<'d> Winners<'d> {
    /// Adds a declaration of lower precedence than all added so far
    /// (`author`: from the author origin; `position`: its place in the
    /// layer order, [`crate::cascade`]).
    /// `all` is a declaration of every property of the table, so that
    /// `revert`, `revert-layer` and the floors of the property decide over
    /// it as over any other declaration of the property.
    pub(crate) fn add(&mut self, slot: u8, value: &'d KeywordValue, author: bool, position: u64) {
        if slot != ALL {
            self.add_one(slot, value, author, position);
            return;
        }
        if !matches!(value, KeywordValue::CssWide(_)) {
            return;
        }
        for slot in 0..ROWS.len() {
            let Ok(slot) = u8::try_from(slot) else {
                break;
            };
            self.add_one(slot, value, author, position);
        }
    }

    fn add_one(&mut self, slot: u8, value: &'d KeywordValue, author: bool, position: u64) {
        let index = self
            .slots
            .iter()
            .position(|s| s.id == slot)
            .unwrap_or_else(|| {
                self.slots.push(Slot {
                    id: slot,
                    winner: None,
                    reverted: false,
                    floors: Vec::new(),
                });
                self.slots.len() - 1
            });
        let s = &mut self.slots[index];
        if s.winner.is_some()
            || (author
                && (s.reverted
                    || s.floors
                        .iter()
                        .any(|&f| crate::cascade::reverted_by_layer(position, f))))
        {
            return;
        }
        match value {
            KeywordValue::CssWide(CssWideKeyword::Revert) if author => s.reverted = true,
            KeywordValue::CssWide(CssWideKeyword::RevertLayer) if author => {
                match s.floors.iter_mut().find(|f| {
                    crate::cascade::context_of(**f) == crate::cascade::context_of(position)
                }) {
                    Some(floor) => *floor = position.min(*floor),
                    None => s.floors.push(position),
                }
            }
            _ => s.winner = Some(value),
        }
    }
}

/// The `Unset` of a CSS-wide keyword that acts as it in the user-agent
/// origin or in `all`.
fn effective(keyword: CssWideKeyword) -> CssWideKeyword {
    match keyword {
        CssWideKeyword::Revert | CssWideKeyword::RevertLayer => CssWideKeyword::Unset,
        other => other,
    }
}

impl SetKeywords {
    /// The record of a child: the entries of `parent` of the properties that
    /// inherit. The parent's own record when all of them do; otherwise each
    /// child allocates a record (at most 60 pairs), which `apply` may copy
    /// once more. The cost is per element and only below a parent with a
    /// record that mixes inherited and other entries.
    pub(crate) fn inherited(parent: Option<&Arc<SetKeywords>>) -> Option<Arc<SetKeywords>> {
        let set = parent?;
        if set
            .entries
            .iter()
            .all(|&(slot, _)| ROWS[usize::from(slot)].inherited)
        {
            return Some(Arc::clone(set));
        }
        let entries: Vec<(u8, u8)> = set
            .entries
            .iter()
            .copied()
            .filter(|&(slot, _)| ROWS[usize::from(slot)].inherited)
            .collect();
        (!entries.is_empty()).then(|| Arc::new(SetKeywords { entries }))
    }
}

/// Applies the winners of the cascade to `style`, which has the inherited
/// entries of `parent` already.
pub(crate) fn apply(
    winners: Option<&Winners<'_>>,
    parent: &ComputedStyle,
    style: &mut ComputedStyle,
) {
    let Some(winners) = winners else {
        return;
    };
    let base = style.set_keywords.clone();
    let mut entries: Vec<(u8, u8)> = base.as_ref().map_or_else(Vec::new, |s| s.entries.clone());
    let mut inherits_reset = false;
    let mut decide = |slot: u8, value: &KeywordValue, entries: &mut Vec<(u8, u8)>| {
        let row = &ROWS[usize::from(slot)];
        let target: Option<u8> = match value {
            KeywordValue::Keyword(i) => Some(*i),
            KeywordValue::CssWide(keyword) => match effective(*keyword) {
                CssWideKeyword::Initial => None,
                CssWideKeyword::Inherit => {
                    inherits_reset |= !row.inherited;
                    parent.set_keywords.as_ref().and_then(|s| s.get(slot))
                }
                _ if row.inherited => parent.set_keywords.as_ref().and_then(|s| s.get(slot)),
                _ => None,
            },
        };
        let target = target.filter(|&i| i != row.initial_index());
        match (entries.binary_search_by_key(&slot, |e| e.0), target) {
            (Ok(at), Some(i)) => entries[at].1 = i,
            (Ok(at), None) => {
                entries.remove(at);
            }
            (Err(at), Some(i)) => entries.insert(at, (slot, i)),
            (Err(_), None) => {}
        }
    };
    for s in &winners.slots {
        match s.winner {
            Some(value) => decide(s.id, value, &mut entries),
            None if s.reverted => {
                decide(
                    s.id,
                    &KeywordValue::CssWide(CssWideKeyword::Unset),
                    &mut entries,
                );
            }
            None => {}
        }
    }
    if inherits_reset {
        style.inherits_reset = true;
    }
    style.set_keywords = if entries.is_empty() {
        None
    } else if base.as_ref().is_some_and(|b| b.entries == entries) {
        base
    } else {
        Some(Arc::new(SetKeywords { entries }))
    };
}

/// The resolved value of `name` (lower case) in `style` if the property is
/// one of the table and the style has a set value for it. `color` is the
/// serialized color of the element (for `text-emphasis`).
pub(crate) fn resolved(name: &str, style: &ComputedStyle, color: &str) -> Option<String> {
    let set = style.set_keywords.as_ref()?;
    if let Some(shorthand) = shorthand_of(name) {
        return match shorthand {
            Shorthand::FontSynthesis => font_synthesis_text(set),
            Shorthand::TextEmphasis => {
                let (slot, row) = row_of("text-emphasis-style")?;
                let index = set.get(slot)?;
                Some(format!("{} {color}", row.text(index)))
            }
        };
    }
    let alias = alias_of(name);
    let (slot, row) = row_of(alias.map_or(name, |a| a.of))?;
    let index = set.get(slot)?;
    let canonical = row.keywords.get(usize::from(index))?.0;
    if let Some(a) = alias
        && !a.keywords.is_empty()
    {
        // The alias spells the keyword as it does; the first match is the
        // spelling.
        let spelling = a.keywords.iter().find(|(_, of)| *of == canonical)?.0;
        return Some(spelling.to_owned());
    }
    Some(row.text(index).to_owned())
}

/// The value of the `font-synthesis` shorthand when one of its longhands is
/// set.
fn font_synthesis_text(set: &SetKeywords) -> Option<String> {
    let mut words = Vec::new();
    let mut any = false;
    for (part, word) in FONT_SYNTHESIS_PARTS.iter().zip(FONT_SYNTHESIS_WORDS) {
        let (slot, _) = row_of(part)?;
        any |= set.get(slot).is_some();
        // Index 1 is `none`; an absent entry is `auto`.
        if set.get(slot).is_none() {
            words.push(word);
        }
    }
    if !any {
        return None;
    }
    Some(if words.is_empty() {
        "none".to_owned()
    } else {
        words.join(" ")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_sorted_and_consistent() {
        assert!(ROWS.is_sorted_by(|a, b| a.name < b.name));
        assert!(ALIASES.is_sorted_by(|a, b| a.name < b.name));
        assert!(ROWS.len() < usize::from(ALL));
        for r in ROWS {
            assert!(
                r.keywords.iter().any(|(k, _)| *k == r.initial),
                "{}: the initial keyword is a keyword",
                r.name
            );
            assert!(r.keywords.len() < usize::from(u8::MAX));
            assert!(
                crate::cssom::resolved::initial::knows(r.name),
                "{} is in the initial-value table",
                r.name
            );
        }
        for a in ALIASES {
            assert!(row_of(a.of).is_some(), "{}", a.name);
            assert!(crate::cssom::resolved::initial::knows(a.name), "{}", a.name);
            for (_, of) in a.keywords {
                let (_, row) = row_of(a.of).expect("checked above");
                assert!(
                    row.keywords.iter().any(|(k, _)| k == of),
                    "{}: {of}",
                    a.name
                );
            }
        }
    }

    /// True if the declaration is invalid: it makes no declaration.
    fn nothing(name: &str, css: &str) -> bool {
        values(name, css).is_empty()
    }

    fn values(name: &str, css: &str) -> Vec<PropertyDeclaration> {
        let tokens = swb_css::parse_component_values(css);
        let mut out = Vec::new();
        parse(name, &tokens, &mut out);
        out
    }

    #[test]
    fn a_keyword_parses_in_any_case_and_other_values_follow_the_table() {
        let (slot, row) = row_of("scroll-behavior").expect("row");
        let smooth = u8::try_from(
            row.keywords
                .iter()
                .position(|k| k.0 == "smooth")
                .expect("kw"),
        )
        .expect("fits");
        assert_eq!(
            values("scroll-behavior", " SMOOTH "),
            [PropertyDeclaration::Keyword(
                slot,
                KeywordValue::Keyword(smooth)
            )]
        );
        // Not a keyword of a closed property: invalid.
        assert!(nothing("scroll-behavior", "foo"));
        assert!(nothing("scroll-behavior", "10px"));
        // Other values of an open property: kept as the initial value.
        let (slot, _) = row_of("scroll-snap-type").expect("row");
        assert_eq!(
            values("scroll-snap-type", "x mandatory"),
            [PropertyDeclaration::Keyword(
                slot,
                KeywordValue::CssWide(CssWideKeyword::Initial)
            )]
        );
        assert!(nothing("scroll-snap-type", "foo"));
        // `var()` is valid for every property.
        assert_eq!(values("scroll-behavior", "var(--x)").len(), 1);
    }

    #[test]
    fn a_color_alone_in_text_emphasis_resets_the_style() {
        let (slot, _) = row_of("text-emphasis-style").expect("row");
        let reset = [PropertyDeclaration::Keyword(
            slot,
            KeywordValue::CssWide(CssWideKeyword::Initial),
        )];
        assert_eq!(values("text-emphasis", "red"), reset);
        assert_eq!(values("text-emphasis", "currentColor"), reset);
        assert_eq!(values("text-emphasis", "transparent"), reset);
        assert_eq!(values("text-emphasis", "rgb(1 2 3)"), reset);
        assert!(nothing("text-emphasis", "foo"));
    }

    #[test]
    fn the_font_synthesis_shorthand_sets_three_slots() {
        assert_eq!(values("font-synthesis", "none").len(), 3);
        assert_eq!(values("font-synthesis", "weight style").len(), 3);
        assert!(nothing("font-synthesis", "weight weight"));
        assert!(nothing("font-synthesis", "none weight"));
        assert!(nothing("font-synthesis", "bold"));
        assert_eq!(
            font_synthesis_words(&swb_css::parse_component_values("small-caps weight")),
            Some([true, false, true])
        );
    }
}
