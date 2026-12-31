//! The style sheets of `@import` rules (CSS Cascade 5 section 2,
//! <https://www.w3.org/TR/css-cascade-5/#at-import>; CSSOM §6.4.4 "The
//! `CSSImportRule` Interface"; ADR 0193).
//!
//! An `@import` rule owns its sheet: a [`StyleSheet`] like any other, which knows
//! its rule and the URL that its `url()` values resolve against. The stylist
//! takes the rules of the sheet at the place of the `@import` rule. The engine
//! loads the text: it asks for the rules that have none yet
//! ([`take_new_imports`]) and hands the text over ([`set_imported`]). The text is
//! parsed at its first use (a stylist or a script), so that the shadow trees
//! with the same sheets, which share one stylist, do not parse it once for each.

use std::any::Any;
use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use url::Url;

use super::{Rule, RuleKind, RuleRef, SheetRef, StyleSheet, estimate_style_bytes};
use crate::properties::is_supported;

/// The sheet of an `@import` rule.
#[derive(Debug, Default)]
pub enum ImportedSheet {
    /// Nobody asked for it yet.
    #[default]
    New,
    /// The engine loads it, or never will (a false `supports()`, a cycle).
    Missing,
    /// Loaded, not parsed yet.
    Text(Box<ImportedText>),
    /// The sheet.
    Sheet(SheetRef),
}

/// The text of a style sheet with a hash of it, so that the sheets of many shadow trees can
/// be compared often.
#[derive(Clone, Debug, Default)]
pub struct ImportedCss {
    text: Arc<str>,
    hash: u64,
    may_import: bool,
    style_bytes: usize,
}

impl ImportedCss {
    /// The text `css`.
    pub fn new(css: Arc<str>) -> Self {
        let mut hasher = DefaultHasher::new();
        css.hash(&mut hasher);
        ImportedCss {
            hash: hasher.finish(),
            may_import: may_import(&css),
            style_bytes: estimate_style_bytes(&css),
            text: css,
        }
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// [`may_import`] of the text.
    pub fn may_import(&self) -> bool {
        self.may_import
    }

    /// [`estimate_style_bytes`] of the text.
    pub fn style_bytes(&self) -> usize {
        self.style_bytes
    }
}

/// The loaded text of an imported sheet.
#[derive(Clone, Debug)]
pub struct ImportedText {
    /// The text; empty after a failed load.
    pub css: ImportedCss,
    /// The URL that the rule asked for (`href`).
    pub url: Url,
    /// The URL of the response: relative URLs in the sheet resolve against it.
    pub base_url: Url,
    /// See [`StyleSheet::origin_clean`].
    pub origin_clean: bool,
    /// True in a quirks mode document.
    pub quirks: bool,
    /// True if the parsed rules count in the document's style memory.
    pub counted: bool,
    /// What the engine keeps as long as the sheet is there: its share of the limits.
    pub held: Vec<Arc<dyn Any>>,
}

/// What a sheet knows of the `@import` rule that owns it.
#[derive(Debug)]
pub(super) struct Imported {
    rule: Weak<RefCell<Rule>>,
    url: Url,
    base_url: Arc<Url>,
    /// [`ImportedText::key`].
    key: u64,
    /// [`ImportedText::held`].
    _held: Vec<Arc<dyn Any>>,
}

/// An `@import` rule whose sheet nobody asked for before.
#[derive(Debug)]
pub struct NewImport {
    /// The rule, for [`set_imported`].
    pub rule: RuleRef,
    /// The URL as written.
    pub url: String,
    /// The imported sheets around the rule, the inner one first: the URL that was asked
    /// for and that of the response. Empty for a rule of the root sheet.
    pub chain: Vec<(Url, Arc<Url>)>,
}

impl ImportedText {
    /// Other texts, and other URLs that `url()` resolves against, have another key.
    fn key(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        (self.css.hash, self.base_url.as_str()).hash(&mut hasher);
        hasher.finish()
    }
}

impl StyleSheet {
    /// The `@import` rules, which come before all rules but `@layer` statements.
    fn import_rules(&self) -> impl Iterator<Item = &RuleRef> {
        self.rules
            .iter()
            .take_while(|rule| {
                let kind = &rule.borrow().kind;
                matches!(
                    kind,
                    RuleKind::Import { .. } | RuleKind::LayerStatement { .. }
                )
            })
            .filter(|rule| matches!(rule.borrow().kind, RuleKind::Import { .. }))
    }

    /// Calls `f` with each imported sheet that was parsed, the nested ones too.
    fn each_imported(&self, f: &mut impl FnMut(&StyleSheet)) {
        for rule in self.import_rules() {
            if let RuleKind::Import {
                sheet: ImportedSheet::Sheet(sheet),
                ..
            } = &rule.borrow().kind
            {
                let sheet = sheet.borrow();
                f(&sheet);
                sheet.each_imported(f);
            }
        }
    }

    /// True if a script changed the rules of an imported sheet.
    pub(super) fn has_modified_import(&self) -> bool {
        let mut modified = false;
        self.each_imported(&mut |sheet| modified |= sheet.modified);
        modified
    }

    /// True if the sheet has `@import` rules.
    pub(super) fn imports_others(&self) -> bool {
        self.import_rules().next().is_some()
    }

    /// Two sheets of the same text that no script changed have the same rules if this is
    /// the same: it tells which imported sheets have loaded, their texts, and the
    /// changes that scripts made in them. `None` without `@import` rules.
    pub fn imports_key(&self) -> Option<u64> {
        self.imports_others().then(|| {
            let mut hasher = DefaultHasher::new();
            self.hash_imports(&mut hasher);
            hasher.finish()
        })
    }

    fn hash_imports(&self, hasher: &mut DefaultHasher) {
        for rule in self.import_rules() {
            let RuleKind::Import { sheet, .. } = &rule.borrow().kind else {
                continue;
            };
            match sheet {
                ImportedSheet::New | ImportedSheet::Missing => None::<u64>.hash(hasher),
                ImportedSheet::Text(text) => Some(text.key()).hash(hasher),
                ImportedSheet::Sheet(sheet) => {
                    let sheet = sheet.borrow();
                    sheet.imported.as_ref().map(|i| i.key).hash(hasher);
                    sheet.changed.then_some(sheet.version).hash(hasher);
                    sheet.hash_imports(hasher);
                }
            }
        }
    }

    /// The `@import` rule of an imported sheet, also after a script removed the rule.
    pub fn import_rule(&self) -> Option<RuleRef> {
        self.imported.as_ref()?.rule.upgrade()
    }

    /// The `@import` rule of an imported sheet (`ownerRule`); `None` after a script removed
    /// the rule from its sheet.
    pub fn owner_rule(&self) -> Option<RuleRef> {
        self.import_rule()
            .filter(|rule| rule.borrow().sheet.upgrade().is_some())
    }

    /// The URL that the `url()` values of an imported sheet resolve against.
    pub(crate) fn imported_base_url(&self) -> Option<&Arc<Url>> {
        self.imported.as_ref().map(|i| &i.base_url)
    }
}

impl Rule {
    /// The sheet of this `@import` rule (`this` is the reference to it), once it loaded:
    /// parsed at its first use.
    pub(crate) fn imported_sheet(&mut self, this: &RuleRef) -> Option<SheetRef> {
        let RuleKind::Import { sheet, .. } = &mut self.kind else {
            return None;
        };
        if let ImportedSheet::Text(text) = sheet {
            let made =
                StyleSheet::parse_in(text.css.text(), text.quirks, &self.memory, text.counted);
            {
                let mut made = made.borrow_mut();
                made.href = Some(text.url.to_string());
                made.origin_clean = text.origin_clean;
                made.imported = Some(Imported {
                    rule: Rc::downgrade(this),
                    key: text.key(),
                    url: text.url.clone(),
                    base_url: Arc::new(text.base_url.clone()),
                    _held: std::mem::take(&mut text.held),
                });
            }
            *sheet = ImportedSheet::Sheet(made);
        }
        match sheet {
            ImportedSheet::Sheet(sheet) => Some(Rc::clone(sheet)),
            _ => None,
        }
    }
}

/// The outermost sheet around an imported sheet; `sheet` itself for others.
pub fn root_sheet(sheet: &SheetRef) -> SheetRef {
    let mut current = Rc::clone(sheet);
    while let Some(outer) = outer_sheet(&current) {
        current = outer;
    }
    current
}

/// The sheet with the `@import` rule of `sheet` (`parentStyleSheet`).
pub fn outer_sheet(sheet: &SheetRef) -> Option<SheetRef> {
    let rule = sheet.borrow().import_rule()?;
    rule.borrow().sheet.upgrade()
}

/// Takes the `@import` rules of `sheet`, not those of the sheets that it imports, whose
/// sheets nobody asked for before. A rule with a false `supports()` loads nothing.
pub fn take_new_imports(sheet: &SheetRef) -> Vec<NewImport> {
    let mut rules = Vec::new();
    for rule in sheet.borrow().import_rules() {
        let mut guard = rule.borrow_mut();
        let RuleKind::Import {
            rule: import,
            sheet: state @ ImportedSheet::New,
        } = &mut guard.kind
        else {
            continue;
        };
        *state = ImportedSheet::Missing;
        let supports = import.supports.as_ref();
        if supports.is_none_or(|c| c.evaluate(&is_supported)) {
            rules.push((Rc::clone(rule), import.url.clone()));
        }
    }
    if rules.is_empty() {
        return Vec::new();
    }
    let chain = import_chain(sheet);
    let new = |(rule, url)| NewImport {
        rule,
        url,
        chain: chain.clone(),
    };
    rules.into_iter().map(new).collect()
}

fn import_chain(sheet: &SheetRef) -> Vec<(Url, Arc<Url>)> {
    let mut chain = Vec::new();
    let mut current = Some(Rc::clone(sheet));
    while let Some(sheet) = current {
        if let Some(imported) = &sheet.borrow().imported {
            chain.push((imported.url.clone(), Arc::clone(&imported.base_url)));
        }
        current = outer_sheet(&sheet);
    }
    chain
}

/// Gives the `@import` rule `rule` the text of its sheet.
pub fn set_imported(rule: &RuleRef, text: ImportedText) {
    if let RuleKind::Import { sheet, .. } = &mut rule.borrow_mut().kind {
        *sheet = ImportedSheet::Text(Box::new(text));
    }
}

/// The sheet of the `@import` rule `rule` (`styleSheet`), once it loaded.
pub fn imported_sheet(rule: &RuleRef) -> Option<SheetRef> {
    rule.borrow_mut().imported_sheet(rule)
}

/// True if the style sheet `css` has an `@import` rule. It parses `css`, but only if
/// [`may_import`] is true.
pub fn has_imports(css: &str) -> bool {
    may_import(css)
        && swb_css::parse_stylesheet(css)
            .rules
            .iter()
            .any(|rule| matches!(rule, swb_css::CssRule::Import(_)))
}

/// False if the style sheet `css` has no `@import` rule. (True can be wrong.)
pub fn may_import(css: &str) -> bool {
    let after_at = css.as_bytes().split(|byte| *byte == b'@').skip(1);
    after_at
        .map(|rest| rest.get(..b"import".len()).unwrap_or(rest))
        .any(|word| word.eq_ignore_ascii_case(b"import") || word.contains(&b'\\'))
}
