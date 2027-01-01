//! The CSSOM model of style sheets and rules (CSSOM §6.1 "CSS Style
//! Sheets" and §6.4 "CSS Rules", <https://drafts.csswg.org/cssom/>, ADR 0028
//! section 10).
//!
//! A [`StyleSheet`] is the parsed form of a `style` element's text or of a
//! `link` element's response, or a sheet that `new CSSStyleSheet()` made
//! (a constructed sheet, for `adoptedStyleSheets`; ADR 0036 section 6), and
//! at the same time the object behind a
//! script's `CSSStyleSheet`: the engine builds the stylist from its rules,
//! and the bindings read and change them. Both hold it through a
//! [`SheetRef`]; each rule is a [`RuleRef`], so that a rule keeps its
//! identity while rules before it come and go, and a removed rule or sheet
//! keeps its data for the script that holds it (CSSOM: a removed rule keeps
//! its text, its parent pointers become null). A rule points to its parent
//! rule and a top-level rule to its sheet with weak references: the
//! structure owns downwards only.
//!
//! The parser parses the text once; `insertRule` parses only the new rule.
//! A style rule keeps its parsed declaration block for the cascade
//! ([`StyleRule::cascade_block`]), so a rebuild of the stylist after a
//! change parses no declarations of the other rules again. The block of
//! `CSSStyleRule.style` ([`StyleDeclarations`]) is built at its first use.
//!
//! An `@import` rule owns the sheet that it imports ([`imports`]).
//!
//! The rules are those of the stylesheet parser: style rules, `@media`,
//! `@supports`, `@import`, `@font-face`, `@keyframes`, `@scope` and the cascade layer
//! rules (`@layer` blocks, which hold rules, and `@layer` statements). Rules
//! that the parser drops (`@page`, `@namespace`, ...) are not in the lists
//! (a departure from Chromium, which has an object for each).

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use swb_css::{
    ComponentValue, ContainerCondition, CssRule, Declaration, FontFaceRule, ImportLayer,
    ImportRule, KeyframesRule, LayerName, MediaQueryList, PropertyRule, SelectorList,
    SupportsCondition, parse_component_values, parse_nested_rule, parse_rule, parse_scoped_rule,
    parse_stylesheet, serialize_component_values, serialize_identifier, serialize_string,
    trim_whitespace,
};
use swb_dom::NodeId;
use url::Url;

pub use super::memory::{
    Hold, MAX_SCRIPT_STYLE_BYTES, StyleMemory, WriteBudget, estimate_style_bytes,
};
use super::memory::{declarations_bytes, rule_bytes, rules_bytes, selectors_bytes};
use super::{StyleDeclarations, format_number};
use crate::counter_style::CounterStyleRule;
use crate::parse::ParserContext;
use crate::properties::DeclarationBlock;
use crate::registered::Registration;
use imports::Imported;
pub use imports::{
    ImportedCss, ImportedSheet, ImportedText, NewImport, has_imports, imported_sheet, may_import,
    outer_sheet, root_sheet, set_imported, take_new_imports,
};

mod imports;

/// A shared style sheet.
pub type SheetRef = Rc<RefCell<StyleSheet>>;

/// A shared rule.
pub type RuleRef = Rc<RefCell<Rule>>;

/// A CSS style sheet (CSSOM §6.1).
#[derive(Debug)]
pub struct StyleSheet {
    /// The top-level rules.
    rules: Vec<RuleRef>,
    /// The media of the sheet (`media`): the `media` attribute of its owner,
    /// or what a script set. The sheet applies only where it matches.
    pub media: MediaQueryList,
    /// The disabled flag (`disabled`): a disabled sheet does not apply.
    pub disabled: bool,
    /// The owner node (`ownerNode`): the `style` or `link` element, or
    /// `None` once the sheet left it.
    pub owner: Option<NodeId>,
    /// The location (`href`) of the sheet of a `link` element or an `@import` rule.
    pub href: Option<String>,
    /// The title (`title`) from the owner's `title` attribute; `None` when
    /// it is missing or empty.
    pub title: Option<String>,
    /// The origin-clean flag: false for a sheet of another origin, whose
    /// rules scripts cannot read or change (`SecurityError`).
    pub origin_clean: bool,
    /// True in a quirks mode document (the unitless length quirk of the
    /// declaration blocks).
    quirks: bool,
    /// True after a script changed the rules (an insertion, a deletion, a
    /// selector or a declaration of a rule).
    modified: bool,
    /// A number that no other sheet has, and a new one after each change by
    /// a script (also of the media or the disabled flag).
    version: u64,
    /// True if `version` is not the first one.
    changed: bool,
    /// The memory of the document's style data, shared with the rules.
    memory: StyleMemory,
    /// The estimated bytes of the rules of a sheet that a script made,
    /// without the declarations of their style rules (those hold their own);
    /// the page's own sheets hold none.
    hold: Option<Hold>,
    /// The data of a sheet that `new CSSStyleSheet()` made (CSSOM "constructed
    /// flag"); `None` for the sheets of `style` and `link` elements.
    constructed: Option<Constructed>,
    /// The data of the sheet of an `@import` rule; `None` for other sheets.
    imported: Option<Imported>,
}

/// The data of a constructed sheet.
#[derive(Debug)]
struct Constructed {
    /// The URL that relative `url()` values resolve against: the document
    /// base URL at the construction (Chromium 148 ignores the `baseURL`
    /// option, measured; case `constructed-sheet-options`).
    base_url: Url,
    /// The estimated bytes of the sheet object itself, if they fitted.
    _hold: Option<Hold>,
}

/// The next [`StyleSheet::version`].
fn next_version() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The estimated bytes of a constructed sheet without its rules (the sheet
/// object and its wrapper's data), charged to the document's style memory
/// (ADR 0036 section 12).
pub const CONSTRUCTED_SHEET_BYTES: usize = 512;

/// A CSS rule (CSSOM §6.4).
#[derive(Debug)]
pub struct Rule {
    /// The kind of rule and its data.
    pub kind: RuleKind,
    /// The parent rule (`parentRule`) of a rule inside a grouping rule.
    parent: Weak<RefCell<Rule>>,
    /// The sheet of a top-level rule; empty for nested and removed rules.
    sheet: Weak<RefCell<StyleSheet>>,
    /// The memory of the document's style data, shared with the sheet.
    memory: StyleMemory,
    /// The estimated bytes of a rule that a script inserted, with the rules
    /// inside it but without the declarations of its style rules (those hold
    /// their own, [`StyleRule::decl_hold`]).
    hold: Option<Hold>,
}

/// The kinds of rules and their data.
#[derive(Debug)]
pub enum RuleKind {
    /// A style rule (`CSSStyleRule`).
    Style(StyleRule),
    /// `@media` (`CSSMediaRule`).
    Media {
        /// The media query list.
        media: MediaQueryList,
        /// The rules inside.
        rules: Vec<RuleRef>,
    },
    /// `@supports` (`CSSSupportsRule`).
    Supports {
        /// The condition.
        condition: SupportsCondition,
        /// The condition as written (`conditionText`).
        text: String,
        /// The rules inside.
        rules: Vec<RuleRef>,
    },
    /// `@import` (`CSSImportRule`).
    Import {
        /// The rule.
        rule: ImportRule,
        /// Its sheet.
        sheet: ImportedSheet,
    },
    /// `@font-face` (`CSSFontFaceRule`).
    FontFace(FontFaceRule),
    /// `@property` (`CSSPropertyRule`); only valid rules are kept.
    Property(PropertyRule),
    /// `@keyframes` (`CSSKeyframesRule`). swb runs no animations.
    Keyframes(Arc<KeyframesRule>),
    /// `@counter-style`.
    CounterStyle(Arc<CounterStyleRule>),
    /// `@layer name { ... }` and `@layer { ... }` (`CSSLayerBlockRule`).
    LayerBlock {
        /// The name; `None` for an anonymous layer.
        name: Option<LayerName>,
        /// The rules inside.
        rules: Vec<RuleRef>,
    },
    /// `@layer a, b;` (`CSSLayerStatementRule`).
    LayerStatement {
        /// The names, in source order.
        names: Vec<LayerName>,
    },
    /// `@container` (`CSSContainerRule`, ADR 0038).
    Container {
        /// The container name and query.
        condition: ContainerCondition,
        /// The rules inside.
        rules: Vec<RuleRef>,
    },
    /// Declarations of a style rule after or inside a nested rule
    /// (`CSSNestedDeclarations`): a style rule whose own selectors are
    /// empty, because it has those of the style rule around it.
    NestedDeclarations(StyleRule),
    /// `@starting-style` (`CSSStartingStyleRule`, ADR 0211).
    StartingStyle {
        /// The rules inside.
        rules: Vec<RuleRef>,
    },
    /// `@scope` (`CSSScopeRule`, ADR 0201).
    Scope {
        /// The selectors of the scoping root, as written.
        start: Option<SelectorList>,
        /// The selectors of the scope's end, as written.
        end: Option<SelectorList>,
        /// The rules inside.
        rules: Vec<RuleRef>,
    },
}

/// A style rule.
#[derive(Debug)]
pub struct StyleRule {
    /// The selectors; `&` is not resolved.
    selectors: SelectorList,
    /// The nested rules (CSS Nesting).
    rules: Vec<RuleRef>,
    /// The declarations, as parsed. Empty and `stale` after a script wrote
    /// the block of `CSSStyleRule.style`: the stylist makes them from that
    /// block at its next use.
    declarations: Vec<Declaration>,
    /// True if the declarations are those of `cssom`, to be made.
    stale: bool,
    /// The block of the cascade with the base URL it was parsed for.
    block: Option<(Arc<Url>, Arc<DeclarationBlock>)>,
    /// The block of `CSSStyleRule.style`, built at its first use.
    cssom: Option<StyleDeclarations>,
    /// The estimated bytes of the declarations of a rule that scripts made
    /// or wrote: as parsed with the cascade's entries, and after a write,
    /// as the block is then (not the sum of the writes).
    decl_hold: Option<Hold>,
    /// The estimated bytes of the selectors that a script set
    /// (`selectorText`), as the list is now (not the sum of the writes).
    selector_hold: Option<Hold>,
}

/// Why a change of a rule list failed. The bindings word the messages
/// (they differ between sheets and grouping rules).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleError {
    /// The index is larger than the list allows (`IndexSizeError`); the
    /// length of the list.
    Index {
        /// The length of the list.
        length: usize,
    },
    /// The text is not exactly one rule that swb keeps (`SyntaxError`).
    Syntax,
    /// The rule may not be at that place (`HierarchyRequestError`):
    /// `@import` after other rules, or a rule before an `@import`.
    Hierarchy,
    /// `@import` inside a grouping rule (`HierarchyRequestError`).
    ImportInGroup,
    /// A rule that cannot be inside a style rule (`HierarchyRequestError`).
    NotNested,
    /// A grouping rule nested [`MAX_GROUP_DEPTH`] deep gets no more rules
    /// (swb's bound, `HierarchyRequestError`).
    TooDeep,
    /// `@import` into a constructed sheet (`SyntaxError`, CSSOM "insert a
    /// CSS rule" step 4).
    ImportInConstructed,
    /// The style data that scripts made would exceed
    /// [`MAX_SCRIPT_STYLE_BYTES`] (swb's bound, `QuotaExceededError`).
    Memory,
}

/// The most grouping rules around a grouping rule that `insertRule` adds
/// to. The parser keeps at most 64 levels of blocks, so without this bound
/// only scripts (`insertRule` into the innermost rule in a loop) could nest
/// rules deeper, and the serialization and the stylist recurse along the
/// nesting (swb's bound; Chromium has none).
pub const MAX_GROUP_DEPTH: usize = 64;

/// The type constants of `CSSRule.type`.
pub mod rule_type {
    /// `STYLE_RULE`.
    pub const STYLE: u16 = 1;
    /// `IMPORT_RULE`.
    pub const IMPORT: u16 = 3;
    /// `MEDIA_RULE`.
    pub const MEDIA: u16 = 4;
    /// `FONT_FACE_RULE`.
    pub const FONT_FACE: u16 = 5;
    /// `KEYFRAMES_RULE`.
    pub const KEYFRAMES: u16 = 7;
    /// The type of the rules that have no legacy constant (`CSSLayerBlockRule`
    /// and `CSSLayerStatementRule`; Chromium 148 gives 0).
    pub const NONE: u16 = 0;
    /// `SUPPORTS_RULE`.
    pub const SUPPORTS: u16 = 12;
    /// `COUNTER_STYLE_RULE`.
    pub const COUNTER_STYLE: u16 = 11;
}

impl StyleSheet {
    /// A sheet of the rules of `css`, without an owner, for a document of
    /// its own memory.
    #[cfg(test)]
    pub(crate) fn parse(css: &str, quirks: bool) -> SheetRef {
        Self::parse_in(css, quirks, &StyleMemory::default(), false)
    }

    /// A sheet of the rules of `css`, without an owner. `script` is true
    /// for the text of a sheet that a script made or changed: the text must
    /// pass the check of [`estimate_style_bytes`] before the parse, the
    /// estimated bytes of the parsed rules count in `memory`, and a text
    /// that does not fit gives a sheet without rules.
    pub fn parse_in(css: &str, quirks: bool, memory: &StyleMemory, script: bool) -> SheetRef {
        let sheet = Rc::new(RefCell::new(Self::empty(quirks, memory, None)));
        if let Some((rules, hold)) = parse_rules(&sheet, css, memory, script, false) {
            let mut this = sheet.borrow_mut();
            this.rules = rules;
            this.hold = hold;
        }
        sheet
    }

    /// A sheet without rules and owner.
    fn empty(quirks: bool, memory: &StyleMemory, constructed: Option<Constructed>) -> StyleSheet {
        StyleSheet {
            rules: Vec::new(),
            media: MediaQueryList::default(),
            disabled: false,
            owner: None,
            href: None,
            title: None,
            origin_clean: true,
            quirks,
            modified: false,
            version: next_version(),
            changed: false,
            memory: memory.clone(),
            hold: None,
            constructed,
            imported: None,
        }
    }

    /// `new CSSStyleSheet(options)` (CSSOM §6.1.2 "create a constructed
    /// `CSSStyleSheet`"): an empty sheet with the constructed flag, whose
    /// relative `url()` values resolve against `base_url`, with `media` and
    /// `disabled` of the options. The sheet object counts
    /// [`CONSTRUCTED_SHEET_BYTES`] in `memory` while they fit: past the
    /// limit the sheet is still made (its rules cannot be parsed then; the
    /// script heap's limit bounds the number of sheet objects).
    pub fn construct(
        memory: &StyleMemory,
        quirks: bool,
        base_url: Url,
        media: MediaQueryList,
        disabled: bool,
    ) -> SheetRef {
        let constructed = Constructed {
            base_url,
            _hold: memory.reserve(CONSTRUCTED_SHEET_BYTES, "new CSSStyleSheet()"),
        };
        let mut sheet = Self::empty(quirks, memory, Some(constructed));
        sheet.media = media;
        sheet.disabled = disabled;
        Rc::new(RefCell::new(sheet))
    }

    /// True for a sheet that `new CSSStyleSheet()` made (the constructed
    /// flag).
    pub fn is_constructed(&self) -> bool {
        self.constructed.is_some()
    }

    /// The base URL of a constructed sheet's `url()` values; `None` for the
    /// sheets of elements (their slot has it).
    pub fn constructed_base_url(&self) -> Option<&Url> {
        self.constructed.as_ref().map(|c| &c.base_url)
    }

    /// `replaceSync(text)` and the parse of `replace(text)` (CSSOM §6.1.3):
    /// the rules of `css` replace the rules of the sheet, without `@import`
    /// rules (dropped, as Chromium 148 drops them; a `debug!` line). The
    /// parsed rules count in the document's style memory like the text of
    /// any sheet that a script made: a text that does not fit leaves the
    /// sheet without rules (one warning per document). The old rules keep
    /// their data for the scripts that hold them; their parent sheet
    /// becomes null.
    pub fn replace_rules(sheet: &SheetRef, css: &str) {
        // The old rules go first, so that their bytes are free for the new
        // ones (unless a script still holds them).
        let (memory, old) = {
            let mut this = sheet.borrow_mut();
            this.hold = None;
            this.rules_changed();
            (this.memory.clone(), std::mem::take(&mut this.rules))
        };
        for rule in old {
            rule.borrow_mut().sheet = Weak::new();
        }
        let (rules, hold) = parse_rules(sheet, css, &memory, true, true).unwrap_or_default();
        let mut this = sheet.borrow_mut();
        this.rules = rules;
        this.hold = hold;
    }

    /// The top-level rules (`cssRules`).
    pub fn rules(&self) -> &[RuleRef] {
        &self.rules
    }

    /// The estimated bytes that the sheet's rules hold in the document's
    /// style memory (0 for a sheet of the page's own text), without the
    /// declarations of its style rules.
    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        self.hold.as_ref().map_or(0, Hold::bytes)
    }

    /// True after a script changed the rules or those of an imported sheet: they may
    /// differ from the parse of the text.
    pub fn is_modified(&self) -> bool {
        self.modified || self.has_modified_import()
    }

    /// Records that a script changed the sheet (its rules, its media or its
    /// disabled flag).
    pub fn note_change(&mut self) {
        self.version = next_version();
        self.changed = true;
    }

    /// Records that a script changed the rules.
    fn rules_changed(&mut self) {
        self.modified = true;
        self.note_change();
    }

    /// The number of the sheet's state: no other sheet has the same one, and
    /// the sheet gets a new one with each change by a script. The changes of
    /// the sheets that it imports are in [`StyleSheet::imports_key`].
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Benchmarks only (`restart_pipeline`): parses `css` again into the
    /// rules of a sheet that no script changed; returns false for a changed
    /// one and for one that imports others. A benchmark cannot make the sheet again
    /// instead: the sheet may hold rules that scripts inserted, which the timed runs must
    /// keep.
    pub fn reparse(sheet: &SheetRef, css: &str) -> bool {
        if sheet.borrow().modified || sheet.borrow().imports_others() {
            return false;
        }
        let memory = sheet.borrow().memory.clone();
        let rules = convert(
            parse_stylesheet(css).rules,
            &Weak::new(),
            &Rc::downgrade(sheet),
            &memory,
            &mut None,
        );
        let old = std::mem::replace(&mut sheet.borrow_mut().rules, rules);
        for rule in old {
            rule.borrow_mut().sheet = Weak::new();
        }
        true
    }

    /// Benchmarks only (`restart_pipeline`): drops the declaration blocks
    /// that the cascade parsed, so that the next stylist build parses them
    /// again (for a sheet that [`StyleSheet::reparse`] cannot parse again).
    pub fn clear_cascade_blocks(&self) {
        fn clear(rules: &[RuleRef]) {
            for rule in rules {
                let mut rule = rule.borrow_mut();
                match &mut rule.kind {
                    RuleKind::Style(style) => {
                        style.block = None;
                        clear(&style.rules);
                    }
                    RuleKind::NestedDeclarations(style) => style.block = None,
                    RuleKind::Media { rules, .. }
                    | RuleKind::Supports { rules, .. }
                    | RuleKind::Container { rules, .. }
                    | RuleKind::Scope { rules, .. }
                    | RuleKind::StartingStyle { rules }
                    | RuleKind::LayerBlock { rules, .. } => {
                        clear(rules);
                    }
                    RuleKind::Import {
                        sheet: ImportedSheet::Sheet(sheet),
                        ..
                    } => clear(&sheet.borrow().rules),
                    _ => {}
                }
            }
        }
        clear(&self.rules);
    }

    /// `insertRule(rule, index)` (CSSOM "insert a CSS rule" on the sheet's
    /// list): parses `text` as one rule and inserts it at `index`. Returns
    /// the index.
    pub fn insert_rule(sheet: &SheetRef, text: &str, index: u32) -> Result<u32, RuleError> {
        let length = sheet.borrow().rules.len();
        let at = usize::try_from(index).unwrap_or(usize::MAX);
        if at > length {
            return Err(RuleError::Index { length });
        }
        let memory = sheet.borrow().memory.clone();
        if !memory.fits(estimate_style_bytes(text), "insertRule") {
            return Err(RuleError::Memory);
        }
        let parsed = parse_rule(text).map_err(|_| RuleError::Syntax)?;
        {
            // The `@import` rules are a prefix of the list (this check keeps
            // it so), so the rules at `at - 1` and `at` decide.
            let this = sheet.borrow();
            if this.constructed.is_some() && matches!(parsed, CssRule::Import(_)) {
                return Err(RuleError::ImportInConstructed);
            }
            let is_import = |r: Option<&RuleRef>| {
                r.is_some_and(|r| matches!(r.borrow().kind, RuleKind::Import { .. }))
            };
            let allowed = if matches!(parsed, CssRule::Import(_)) {
                at == 0 || is_import(this.rules.get(at - 1))
            } else {
                !is_import(this.rules.get(at))
            };
            if !allowed {
                return Err(RuleError::Hierarchy);
            }
        }
        let rule = convert_inserted(parsed, &Weak::new(), &Rc::downgrade(sheet), &memory)?;
        let mut this = sheet.borrow_mut();
        this.rules.insert(at, rule);
        this.rules_changed();
        Ok(index)
    }

    /// `deleteRule(index)` (CSSOM "remove a CSS rule"): removes the rule at
    /// `index`; it keeps its data, its parent sheet becomes null. Returns
    /// the removed rule.
    pub fn delete_rule(sheet: &SheetRef, index: u32) -> Result<RuleRef, RuleError> {
        let mut this = sheet.borrow_mut();
        let length = this.rules.len();
        let at = usize::try_from(index).unwrap_or(usize::MAX);
        if at >= length {
            return Err(RuleError::Index { length });
        }
        let rule = this.rules.remove(at);
        this.rules_changed();
        drop(this);
        rule.borrow_mut().sheet = Weak::new();
        Ok(rule)
    }
}

/// What a `CSSPropertyRule` reports (CSS Properties and Values API 1,
/// section 3.1).
#[derive(Clone, Debug, PartialEq)]
pub struct PropertyInfo {
    /// `name`.
    pub name: String,
    /// `syntax`, as written.
    pub syntax: String,
    /// `inherits`.
    pub inherits: bool,
    /// `initialValue`; `None` (null) if the descriptor is missing.
    pub initial_value: Option<String>,
}

impl Rule {
    /// The members of a `CSSPropertyRule`; `None` for other rules.
    pub fn property_info(&self) -> Option<PropertyInfo> {
        let RuleKind::Property(rule) = &self.kind else {
            return None;
        };
        let registration = Registration::from_rule(rule)?;
        Some(PropertyInfo {
            name: registration.name.to_string(),
            syntax: registration.syntax_text.clone(),
            inherits: registration.inherits,
            initial_value: registration
                .initial_text
                .as_ref()
                .map(|t| serialize_component_values(trim_whitespace(t))),
        })
    }

    /// The `CSSRule.type` constant of the rule.
    pub fn type_number(&self) -> u16 {
        match self.kind {
            RuleKind::Style(_) => rule_type::STYLE,
            RuleKind::Media { .. } => rule_type::MEDIA,
            RuleKind::Supports { .. } => rule_type::SUPPORTS,
            RuleKind::Import { .. } => rule_type::IMPORT,
            RuleKind::FontFace(_) => rule_type::FONT_FACE,
            RuleKind::Keyframes(_) => rule_type::KEYFRAMES,
            RuleKind::CounterStyle(_) => rule_type::COUNTER_STYLE,
            RuleKind::Property(_)
            | RuleKind::LayerBlock { .. }
            | RuleKind::LayerStatement { .. }
            | RuleKind::Container { .. }
            | RuleKind::Scope { .. }
            | RuleKind::StartingStyle { .. }
            | RuleKind::NestedDeclarations(_) => rule_type::NONE,
        }
    }

    /// The parent rule (`parentRule`).
    pub fn parent_rule(&self) -> Option<RuleRef> {
        self.parent.upgrade()
    }

    /// The rules inside a grouping rule (`@media`, `@supports`) or a style rule.
    pub fn child_rules(&self) -> Option<&[RuleRef]> {
        match &self.kind {
            RuleKind::Media { rules, .. }
            | RuleKind::Supports { rules, .. }
            | RuleKind::Container { rules, .. }
            | RuleKind::Scope { rules, .. }
            | RuleKind::StartingStyle { rules }
            | RuleKind::LayerBlock { rules, .. } => Some(rules),
            RuleKind::Style(style) => Some(&style.rules),
            _ => None,
        }
    }

    /// The list of [`Rule::child_rules`].
    fn child_list(&mut self) -> Option<&mut Vec<RuleRef>> {
        match &mut self.kind {
            RuleKind::Media { rules, .. }
            | RuleKind::Supports { rules, .. }
            | RuleKind::Container { rules, .. }
            | RuleKind::Scope { rules, .. }
            | RuleKind::StartingStyle { rules }
            | RuleKind::LayerBlock { rules, .. } => Some(rules),
            RuleKind::Style(style) => Some(&mut style.rules),
            _ => None,
        }
    }

    /// The declarations of a rule that has a `style` (`CSSStyleRule`,
    /// `CSSNestedDeclarations`).
    pub fn styled(&mut self) -> Option<&mut StyleRule> {
        match &mut self.kind {
            RuleKind::Style(style) | RuleKind::NestedDeclarations(style) => Some(style),
            _ => None,
        }
    }

    /// What a write of the declarations of this style rule (`setProperty`
    /// and the property setters) may add to the style data of the document
    /// (without a limit for other rules). A rule that has no charge yet
    /// (a rule of the page's own sheets) counts its block in what the write
    /// adds.
    pub fn write_budget(&mut self, quirks: bool) -> WriteBudget {
        let Rule { kind, memory, .. } = self;
        let (RuleKind::Style(style) | RuleKind::NestedDeclarations(style)) = kind else {
            return WriteBudget::unlimited();
        };
        let existing = if style.decl_hold.is_some() {
            0
        } else {
            style.declarations_block(quirks).retained_bytes()
        };
        memory.budget(existing)
    }

    /// A script wrote the block of `CSSStyleRule.style` of this rule: the
    /// stylist takes its declarations at its next use, and the rule's charge
    /// for its declarations becomes that of the block as it is now.
    pub fn declarations_written(&mut self) {
        let Rule { kind, memory, .. } = self;
        if let RuleKind::Style(style) | RuleKind::NestedDeclarations(style) = kind {
            style.written(memory);
        }
    }

    /// `cssText` (CSSOM "serialize a CSS rule"), as Chromium writes it.
    pub fn css_text(&mut self, quirks: bool) -> String {
        match &mut self.kind {
            RuleKind::Style(style) => {
                let selectors = style.selectors.cssom_text();
                let block = style.declarations_block(quirks).css_text();
                if !style.rules.is_empty() {
                    grouping_block(&selectors, &block, &style.rules, quirks)
                } else if block.is_empty() {
                    format!("{selectors} {{ }}")
                } else {
                    format!("{selectors} {{ {block} }}")
                }
            }
            RuleKind::NestedDeclarations(style) => style.declarations_block(quirks).css_text(),
            RuleKind::Media { media, rules } => {
                grouping_text("@media", &media.to_string(), rules, quirks)
            }
            RuleKind::Supports { text, rules, .. } => {
                grouping_text("@supports", text, rules, quirks)
            }
            RuleKind::Container { condition, rules } => {
                grouping_text("@container", &condition.to_string(), rules, quirks)
            }
            RuleKind::Import { rule: import, .. } => {
                let mut out = String::from("@import url(");
                serialize_string(&import.url, &mut out);
                out.push(')');
                match &import.layer {
                    Some(ImportLayer::Anonymous) => out.push_str(" layer"),
                    Some(ImportLayer::Named(name)) => {
                        let _ = write!(out, " layer({name})");
                    }
                    None => {}
                }
                if let Some(text) = &import.supports_text {
                    let _ = write!(out, " supports({text})");
                }
                if !import.media.is_empty() {
                    let _ = write!(out, " {}", import.media);
                }
                out.push(';');
                out
            }
            RuleKind::LayerBlock { name, rules } => {
                let keyword = name
                    .as_ref()
                    .map_or_else(|| "@layer".to_owned(), |n| format!("@layer {n}"));
                grouping_block(&keyword, "", rules, quirks)
            }
            RuleKind::StartingStyle { rules } => {
                grouping_block("@starting-style", "", rules, quirks)
            }
            RuleKind::Scope { start, end, rules } => {
                let mut prelude = "@scope".to_owned();
                if let Some(start) = start {
                    let _ = write!(prelude, " ({})", start.cssom_text());
                }
                if let Some(end) = end {
                    let _ = write!(prelude, " to ({})", end.cssom_text());
                }
                grouping_block(&prelude, "", rules, quirks)
            }
            RuleKind::LayerStatement { names } => {
                let names: Vec<String> = names.iter().map(ToString::to_string).collect();
                format!("@layer {};", names.join(", "))
            }
            RuleKind::FontFace(face) => {
                let descriptors: Vec<String> = face
                    .declarations
                    .iter()
                    .map(|d| format!("{}: {};", d.name, descriptor_value(&d.value)))
                    .collect();
                if descriptors.is_empty() {
                    "@font-face { }".to_owned()
                } else {
                    format!("@font-face {{ {} }}", descriptors.join(" "))
                }
            }
            RuleKind::Keyframes(keyframes) => keyframes_text(keyframes, quirks),
            RuleKind::CounterStyle(rule) => rule.css_text(),
            RuleKind::Property(rule) => Registration::from_rule(rule)
                .map(|r| r.css_text())
                .unwrap_or_default(),
        }
    }
}

/// The parent sheet (`parentStyleSheet`) of `rule`: the sheet of its
/// top-level ancestor, or `None` if that rule was removed.
pub fn parent_sheet(rule: &RuleRef) -> Option<SheetRef> {
    let mut current = Rc::clone(rule);
    loop {
        let parent = current.borrow().parent.upgrade();
        match parent {
            Some(parent) => current = parent,
            None => return current.borrow().sheet.upgrade(),
        }
    }
}

/// True in a quirks mode document, for the rule's sheet (false when it
/// has none).
pub fn rule_quirks(rule: &RuleRef) -> bool {
    parent_sheet(rule).is_some_and(|s| s.borrow().quirks)
}

/// What a rule is in: this decides how its text is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Inside {
    /// Only grouping rules, or nothing.
    Sheet,
    /// The nearest style or `@scope` rule is a style rule.
    Style,
    /// The nearest one is an `@scope` rule, `nested` in a style rule or not.
    Scope { nested: bool },
}

/// What the rules in `rule` (or with `None` in the sheet) are in.
fn inside(rule: Option<RuleRef>) -> Inside {
    let mut place = Inside::Sheet;
    let mut ancestor = rule;
    while let Some(rule) = ancestor {
        match (&rule.borrow().kind, place) {
            (RuleKind::Style(_), Inside::Sheet) => return Inside::Style,
            (RuleKind::Style(_), _) => return Inside::Scope { nested: true },
            (RuleKind::Scope { .. }, _) => place = Inside::Scope { nested: false },
            _ => {}
        }
        ancestor = rule.borrow().parent_rule();
    }
    place
}

/// Parses `text` as one rule for a place inside a style rule. The errors are those of
/// Chromium 148: other kinds of rules may not be there, an `@layer` statement is no rule,
/// and `insertRule` refuses an `@layer` block here (the parser takes it in a style sheet).
fn parse_for_style_rule(text: &str) -> Result<CssRule, RuleError> {
    match parse_nested_rule(text) {
        Ok(CssRule::LayerBlock(_)) => Err(RuleError::NotNested),
        Ok(rule) => Ok(rule),
        Err(_) => Err(match parse_rule(text) {
            Ok(CssRule::Import(_)) => RuleError::ImportInGroup,
            Ok(
                CssRule::FontFace(_)
                | CssRule::Keyframes(_)
                | CssRule::Property(_)
                | CssRule::CounterStyle(_),
            ) => RuleError::NotNested,
            _ => RuleError::Syntax,
        }),
    }
}

/// Parses `text` as one rule for a place inside an `@scope` rule, `nested` in a style rule
/// or not. The errors are those of Chromium 159.
fn parse_for_scope_rule(text: &str, nested: bool) -> Result<CssRule, RuleError> {
    let parsed = parse_scoped_rule(text, nested);
    let other = match &parsed {
        Ok(CssRule::LayerBlock(_)) if nested => return Err(RuleError::NotNested),
        Ok(_) => return parsed.map_err(|_| RuleError::Syntax),
        Err(_) => parse_rule(text),
    };
    Err(match other {
        Ok(CssRule::Import(_)) => RuleError::ImportInGroup,
        Ok(
            CssRule::FontFace(_)
            | CssRule::Keyframes(_)
            | CssRule::CounterStyle(_)
            | CssRule::Property(_)
            | CssRule::LayerStatement(_),
        ) => RuleError::NotNested,
        _ => RuleError::Syntax,
    })
}

/// `insertRule(rule, index)` of a grouping rule (CSSOM §6.4.4) or of a style
/// rule (CSS Nesting 1): parses `text` as one rule and inserts it into the
/// rules of `group` at `index`.
pub fn insert_into_group(group: &RuleRef, text: &str, index: u32) -> Result<u32, RuleError> {
    let length = group.borrow().child_rules().map_or(0, <[RuleRef]>::len);
    let at = usize::try_from(index).unwrap_or(usize::MAX);
    if at > length {
        return Err(RuleError::Index { length });
    }
    let memory = group.borrow().memory.clone();
    if !memory.fits(estimate_style_bytes(text), "insertRule") {
        return Err(RuleError::Memory);
    }
    let parsed = match inside(Some(Rc::clone(group))) {
        Inside::Style => parse_for_style_rule(text)?,
        Inside::Scope { nested } => parse_for_scope_rule(text, nested)?,
        Inside::Sheet => parse_rule(text).map_err(|_| RuleError::Syntax)?,
    };
    if matches!(parsed, CssRule::Import(_)) {
        return Err(RuleError::ImportInGroup);
    }
    let mut depth = 0;
    let mut ancestor = group.borrow().parent_rule();
    while let Some(rule) = ancestor {
        depth += 1;
        if depth >= MAX_GROUP_DEPTH {
            log::warn!("insertRule: grouping rules nested {MAX_GROUP_DEPTH} deep; rule refused");
            return Err(RuleError::TooDeep);
        }
        ancestor = rule.borrow().parent_rule();
    }
    let rule = convert_inserted(parsed, &Rc::downgrade(group), &Weak::new(), &memory)?;
    let mut this = group.borrow_mut();
    if let Some(rules) = this.child_list() {
        rules.insert(at, rule);
    }
    drop(this);
    mark_modified(group);
    Ok(index)
}

/// `deleteRule(index)` of a grouping rule: removes the rule at `index`.
pub fn delete_from_group(group: &RuleRef, index: u32) -> Result<RuleRef, RuleError> {
    let mut this = group.borrow_mut();
    let Some(rules) = this.child_list() else {
        return Err(RuleError::Index { length: 0 });
    };
    let at = usize::try_from(index).unwrap_or(usize::MAX);
    if at >= rules.len() {
        return Err(RuleError::Index {
            length: rules.len(),
        });
    }
    let rule = rules.remove(at);
    drop(this);
    rule.borrow_mut().parent = Weak::new();
    mark_modified(group);
    Ok(rule)
}

/// `rule.style.cssText = text` for the style rule `rule`: replaces the
/// declarations with those of `text`. The text must pass the check of
/// [`estimate_style_bytes`] before the parse, and the estimated bytes of the
/// new block must fit (the old ones return). Returns false, and changes
/// nothing, if they do not ([`MAX_SCRIPT_STYLE_BYTES`]).
pub fn set_declarations_text(rule: &RuleRef, text: &str, quirks: bool) -> bool {
    let (memory, old) = {
        let guard = rule.borrow();
        let (RuleKind::Style(style) | RuleKind::NestedDeclarations(style)) = &guard.kind else {
            return false;
        };
        let old = style.decl_hold.as_ref().map_or(0, Hold::bytes);
        (guard.memory.clone(), old)
    };
    // The old declarations go, so their bytes are free for the new ones.
    let what = "rule.style.cssText";
    if !memory.fits(estimate_style_bytes(text).saturating_sub(old), what) {
        return false;
    }
    let block = StyleDeclarations::parse(text, quirks);
    if !memory.fits(block.retained_bytes().saturating_sub(old), what) {
        return false;
    }
    let mut guard = rule.borrow_mut();
    let Rule { kind, memory, .. } = &mut *guard;
    let (RuleKind::Style(style) | RuleKind::NestedDeclarations(style)) = kind else {
        return false;
    };
    style.cssom = Some(block);
    style.written(memory);
    true
}

/// `rule.selectorText = text` for the style rule `rule`: an invalid list,
/// or one whose estimated bytes do not fit ([`MAX_SCRIPT_STYLE_BYTES`]),
/// changes nothing. Returns true if the selectors changed; false for a rule
/// of another kind.
pub fn set_selector_text(rule: &RuleRef, text: &str) -> bool {
    let place = inside(rule.borrow().parent_rule());
    let mut guard = rule.borrow_mut();
    let Rule { kind, memory, .. } = &mut *guard;
    match kind {
        RuleKind::Style(style) => style.set_selectors(text, place, memory),
        _ => false,
    }
}

/// Records that a script changed `rule` (in its sheet, if it has one).
pub fn mark_modified(rule: &RuleRef) {
    if let Some(sheet) = parent_sheet(rule) {
        sheet.borrow_mut().rules_changed();
    }
}

impl StyleRule {
    /// The nested rules.
    pub(crate) fn rules(&self) -> &[RuleRef] {
        &self.rules
    }

    /// The selectors (`selectorText` is their CSSOM serialization).
    pub fn selectors(&self) -> &SelectorList {
        &self.selectors
    }

    /// Sets the selectors from `text` (the `selectorText` setter) of a rule
    /// that is in `place`. An invalid list changes nothing, and
    /// so does a list whose estimated bytes do not fit in `memory` (ADR 0028
    /// section 16; the text is checked before the parse). The bytes of the
    /// selectors that a script set before return. Returns true if it
    /// changed.
    fn set_selectors(&mut self, text: &str, place: Inside, memory: &StyleMemory) -> bool {
        let old = self.selector_hold.as_ref().map_or(0, Hold::bytes);
        let what = "selectorText";
        if !memory.fits(estimate_style_bytes(text).saturating_sub(old), what) {
            return false;
        }
        let values = parse_component_values(text);
        let parsed = match place {
            Inside::Style => SelectorList::parse_nested(&values),
            Inside::Scope { .. } => SelectorList::parse_scoped(&values),
            Inside::Sheet => SelectorList::parse(&values),
        };
        let Ok(list) = parsed else {
            return false;
        };
        let bytes = selectors_bytes(&list);
        if !memory.fits(bytes.saturating_sub(old), what) {
            return false;
        }
        self.selectors = list;
        memory.resize(&mut self.selector_hold, bytes);
        true
    }

    /// The block of `CSSStyleRule.style`, built from the declarations at
    /// the first use.
    pub fn declarations_block(&mut self, quirks: bool) -> &mut StyleDeclarations {
        let declarations = &self.declarations;
        self.cssom
            .get_or_insert_with(|| StyleDeclarations::from_declarations(declarations, quirks))
    }

    /// The block of `CSSStyleRule.style` was written (or replaced): its
    /// declarations become those of the cascade at the next use, and the
    /// rule's charge is that of the block as it is now.
    fn written(&mut self, memory: &StyleMemory) {
        let Some(block) = &self.cssom else {
            return;
        };
        self.declarations = Vec::new();
        self.stale = true;
        self.block = None;
        memory.resize(&mut self.decl_hold, block.retained_bytes());
    }

    /// The declaration block of the cascade for `cx`, parsed at the first
    /// use with this base URL and kept.
    pub(crate) fn cascade_block(&mut self, cx: &ParserContext) -> Arc<DeclarationBlock> {
        if std::mem::take(&mut self.stale)
            && let Some(block) = &self.cssom
        {
            self.declarations = swb_css::parse_style_attribute(&block.css_text());
        }
        if let (Some((url, block)), Some(base)) = (&self.block, &cx.base_url)
            && (Arc::ptr_eq(url, base) || url == base)
        {
            return Arc::clone(block);
        }
        let block = Arc::new(DeclarationBlock::parse(&self.declarations, cx));
        if let Some(base) = &cx.base_url {
            self.block = Some((Arc::clone(base), Arc::clone(&block)));
        }
        block
    }
}

/// Parses `css` into the rules of `sheet` (which must not be borrowed).
/// With `script`, the text must pass the check of [`estimate_style_bytes`]
/// and the parsed rules must fit in `memory`; they hold their bytes in the
/// returned [`Hold`]. `None` if they do not fit. With `no_imports`, the
/// `@import` rules are dropped (a constructed sheet).
fn parse_rules(
    sheet: &SheetRef,
    css: &str,
    memory: &StyleMemory,
    script: bool,
    no_imports: bool,
) -> Option<(Vec<RuleRef>, Option<Hold>)> {
    if script && !memory.fits(estimate_style_bytes(css), "style sheet text") {
        return None;
    }
    let mut parsed = parse_stylesheet(css).rules;
    if no_imports {
        let before = parsed.len();
        parsed.retain(|r| !matches!(r, CssRule::Import(_)));
        if parsed.len() < before {
            log::debug!(
                "a constructed style sheet ignores {} @import rules",
                before - parsed.len()
            );
        }
    }
    let mut budget = None;
    if script {
        budget = Some(memory.reserve(rules_bytes(&parsed), "style sheet text")?);
    }
    let rules = convert(
        parsed,
        &Weak::new(),
        &Rc::downgrade(sheet),
        memory,
        &mut budget,
    );
    Some((rules, budget))
}

/// Converts a rule that a script inserts: reserves the estimated bytes of
/// the parsed rule (it fails with [`RuleError::Memory`] if they do not
/// fit) and makes the rule hold them.
fn convert_inserted(
    rule: CssRule,
    parent_rule: &Weak<RefCell<Rule>>,
    parent_sheet: &Weak<RefCell<StyleSheet>>,
    memory: &StyleMemory,
) -> Result<RuleRef, RuleError> {
    if is_invalid_property_rule(&rule) {
        return Err(RuleError::Syntax);
    }
    let mut budget = Some(
        memory
            .reserve(rule_bytes(&rule), "insertRule")
            .ok_or(RuleError::Memory)?,
    );
    let rule = convert_one(rule, parent_rule, parent_sheet, memory, &mut budget);
    rule.borrow_mut().hold = budget;
    Ok(rule)
}

/// Converts parsed rules into shared rules with the given parents. The
/// style rules take the bytes of their declarations from `budget` (the
/// bytes of a script-made sheet or rule), if there is one.
fn convert(
    rules: Vec<CssRule>,
    parent_rule: &Weak<RefCell<Rule>>,
    parent_sheet: &Weak<RefCell<StyleSheet>>,
    memory: &StyleMemory,
    budget: &mut Option<Hold>,
) -> Vec<RuleRef> {
    rules
        .into_iter()
        .filter(|r| !is_invalid_property_rule(r) && !has_no_declarations(r))
        .map(|r| convert_one(r, parent_rule, parent_sheet, memory, budget))
        .collect()
}

/// True for an `@property` rule whose descriptors are not valid: it is
/// not in the CSSOM (and `insertRule` throws).
fn is_invalid_property_rule(rule: &CssRule) -> bool {
    matches!(rule, CssRule::Property(p) if Registration::from_rule(p).is_none())
}

/// True for nested declarations that are all invalid: they are not in the CSSOM (as in
/// Chromium).
fn has_no_declarations(rule: &CssRule) -> bool {
    let CssRule::NestedDeclarations(rule) = rule else {
        return false;
    };
    // The cascade has properties that the CSSOM has not.
    let declarations = &rule.declarations;
    let mut names = declarations.iter().map(|d| &*d.name);
    names.all(|name| crate::set_keywords::entries_of(name) == 0)
        && StyleDeclarations::from_declarations(declarations, true).is_empty()
}

/// Converts one parsed rule (and the rules inside it).
fn convert_one(
    rule: CssRule,
    parent_rule: &Weak<RefCell<Rule>>,
    parent_sheet: &Weak<RefCell<StyleSheet>>,
    memory: &StyleMemory,
    budget: &mut Option<Hold>,
) -> RuleRef {
    let mut style_rule = |selectors, declarations: Vec<Declaration>| StyleRule {
        selectors,
        rules: Vec::new(),
        decl_hold: budget
            .as_mut()
            .map(|b| b.split(declarations_bytes(&declarations))),
        declarations,
        stale: false,
        block: None,
        cssom: None,
        selector_hold: None,
    };
    let (kind, children) = match rule {
        CssRule::Style(style) => (
            RuleKind::Style(style_rule(style.selectors, style.declarations)),
            Some(style.rules),
        ),
        CssRule::NestedDeclarations(rule) => (
            RuleKind::NestedDeclarations(style_rule(SelectorList::default(), rule.declarations)),
            None,
        ),
        CssRule::Media(media) => (
            RuleKind::Media {
                media: media.media,
                rules: Vec::new(),
            },
            Some(media.rules),
        ),
        CssRule::Supports(supports) => (
            RuleKind::Supports {
                condition: supports.condition,
                text: supports.text,
                rules: Vec::new(),
            },
            Some(supports.rules),
        ),
        CssRule::Import(rule) => {
            let sheet = ImportedSheet::New;
            (RuleKind::Import { rule, sheet }, None)
        }
        CssRule::FontFace(face) => (RuleKind::FontFace(face), None),
        CssRule::Property(rule) => (RuleKind::Property(rule), None),
        CssRule::Keyframes(keyframes) => (RuleKind::Keyframes(keyframes), None),
        CssRule::CounterStyle(rule) => {
            let rule = Arc::new(CounterStyleRule::new(&rule));
            (RuleKind::CounterStyle(rule), None)
        }
        CssRule::LayerBlock(layer) => (
            RuleKind::LayerBlock {
                name: layer.name,
                rules: Vec::new(),
            },
            Some(layer.rules),
        ),
        CssRule::LayerStatement(layer) => (RuleKind::LayerStatement { names: layer.names }, None),
        CssRule::Container(container) => (
            RuleKind::Container {
                condition: container.condition,
                rules: Vec::new(),
            },
            Some(container.rules),
        ),
        CssRule::StartingStyle(starting) => (
            RuleKind::StartingStyle { rules: Vec::new() },
            Some(starting.rules),
        ),
        CssRule::Scope(scope) => (
            RuleKind::Scope {
                start: scope.start,
                end: scope.end,
                rules: Vec::new(),
            },
            Some(scope.rules),
        ),
    };
    let rule = Rc::new(RefCell::new(Rule {
        kind,
        parent: parent_rule.clone(),
        sheet: parent_sheet.clone(),
        memory: memory.clone(),
        hold: None,
    }));
    if let Some(children) = children {
        let converted = convert(
            children,
            &Rc::downgrade(&rule),
            &Weak::new(),
            memory,
            budget,
        );
        if let Some(rules) = rule.borrow_mut().child_list() {
            *rules = converted;
        }
    }
    rule
}

/// The text of a grouping rule: Chromium writes each rule on its own line,
/// indented by two spaces (the lines of a nested rule keep their own
/// indentation), and the closing brace on a line of its own.
fn grouping_text(keyword: &str, condition: &str, rules: &[RuleRef], quirks: bool) -> String {
    grouping_block(&format!("{keyword} {condition}"), "", rules, quirks)
}

/// [`grouping_text`] with the whole prelude given, and with the text of the declarations
/// that a style rule has before its rules.
fn grouping_block(prelude: &str, declarations: &str, rules: &[RuleRef], quirks: bool) -> String {
    let mut out = format!("{prelude} {{\n");
    if !declarations.is_empty() {
        let _ = writeln!(out, "  {declarations}");
    }
    for rule in rules {
        let _ = writeln!(out, "  {}", rule.borrow_mut().css_text(quirks));
    }
    out.push('}');
    out
}

/// The text of an `@keyframes` rule, as Chromium writes it: the prefix
/// of `@-webkit-keyframes` kept, a space after the opening brace, each
/// keyframe on its own line with its offsets in percent.
fn keyframes_text(rule: &KeyframesRule, quirks: bool) -> String {
    let mut out = String::from(if rule.webkit_prefixed {
        "@-webkit-keyframes "
    } else {
        "@keyframes "
    });
    serialize_identifier(&rule.name, &mut out);
    out.push_str(" { \n");
    for keyframe in &rule.keyframes {
        let keys: Vec<String> = keyframe
            .keys
            .iter()
            .map(|k| {
                let range = k
                    .range
                    .map_or(String::new(), |r| format!("{} ", r.as_str()));
                format!("{range}{}%", format_number(k.percent))
            })
            .collect();
        let block = StyleDeclarations::from_declarations(&keyframe.declarations, quirks).css_text();
        if block.is_empty() {
            let _ = writeln!(out, "  {} {{ }}", keys.join(", "));
        } else {
            let _ = writeln!(out, "  {} {{ {block} }}", keys.join(", "));
        }
    }
    out.push('}');
    out
}

/// The value of an `@font-face` descriptor: its component values, with
/// an unquoted `url()` written with a quoted string (Chromium:
/// `url("x.woff2")`).
fn descriptor_value(values: &[ComponentValue]) -> String {
    let mut out = String::new();
    for value in values {
        match value {
            ComponentValue::Url(url) => {
                out.push_str("url(");
                serialize_string(url, &mut out);
                out.push(')');
            }
            other => out.push_str(&serialize_component_values(std::slice::from_ref(other))),
        }
    }
    out
}

#[cfg(test)]
mod tests;
