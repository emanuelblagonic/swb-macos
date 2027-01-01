//! Changes of the sheets of a document's stylist (ADR 0198): a page that loads
//! its sheets one by one, or that inserts rules from scripts, changes a few of
//! many rules at a time. [`Stylist::update_sheets`] keeps the rules that stay,
//! and [`RuleChanges`] holds what came and went, so that a restyle computes
//! the elements that those rules match and no others.
//!
//! An element that matches none of the changed rules has the same matched
//! rules in the same order as before: the sheets that stay keep their order,
//! and so do the rules of a sheet that stay when others change (they are
//! compared by value from both ends). What a rule change can reach in another
//! way (the order of the cascade layers, the registered properties) restyles the
//! document.

use std::sync::{Arc, OnceLock, PoisonError};

use foldhash::HashSet;
use smallvec::SmallVec;
use swb_css::{
    MatchingContext, MediaEnvironment, QuirksMode, Selector, ShadowPseudoKind, matches,
    matches_part,
};
use swb_dom::{Document, NodeId};
use url::Url;

use super::parts::Part;
use super::{GONE, KeyframesEntry, Rule, RuleMap, SheetPart, Stylist, indexed_selectors};
use crate::at_scope::ImplicitScope;
use crate::bloom::{AncestorFilter, MAX_ANCESTOR_HASHES, ancestor_hashes};
use crate::cssom::sheet::StyleSheet;
use crate::element::{DomElement, StateSet};
use crate::registered::Registry;
use crate::style_map::StyleMap;
use crate::values::Display;

/// The rules that are gone and still have a place in the stylist: more than
/// this and than the others, and the stylist is built again.
const MAX_GONE: usize = 1000;

/// As [`MAX_GONE`], of the `@media` and `@container` conditions: those that no
/// rule has any more stay too.
const MAX_CONDITIONS: usize = 5000;

/// As [`MAX_GONE`], of the text of what is gone and stays ([`Stylist::kept_text`]):
/// a few selectors or conditions can be many megabytes.
const MAX_KEPT_TEXT: usize = 16 << 20;

/// The most changed rules that a restyle looks up one by one.
const MAX_CHANGED: usize = 100_000;

/// The work of the lookup of the changed rules, in candidate rules and
/// visited elements: beyond this, the document is restyled. A full restyle
/// costs about as much for each element.
const WORK_PER_ELEMENT: u64 = 200;
const MIN_WORK: u64 = 200_000;

/// The rules that came and went since the styles were computed.
#[derive(Clone, Debug, Default)]
pub struct RuleChanges {
    /// The selectors of the style rules that apply now and did not, or the
    /// other way round.
    selectors: Vec<Selector>,
    /// The names of the `@keyframes` rules that came or went.
    keyframes: HashSet<String>,
    /// True if every element must be restyled.
    everything: bool,
    /// True if a `@font-face` rule came or went. (No style depends on them.)
    pub font_faces: bool,
}

impl RuleChanges {
    /// True if no style can be another one.
    pub fn is_empty(&self) -> bool {
        self.selectors.is_empty() && self.keyframes.is_empty() && !self.everything
    }

    /// True if every element must be restyled.
    pub(crate) fn is_everything(&self) -> bool {
        self.everything
    }

    /// Adds the changes `later`, which came after these.
    pub(crate) fn add(&mut self, later: RuleChanges) {
        self.selectors.extend(later.selectors);
        self.keyframes.extend(later.keyframes);
        self.everything |= later.everything || self.selectors.len() > MAX_CHANGED;
        self.font_faces |= later.font_faces;
    }

    /// Notes that a rule with `selector` applies now, or did.
    fn note(&mut self, selector: &Selector) {
        if self.selectors.len() >= MAX_CHANGED {
            self.everything = true;
        } else if !self.everything {
            self.selectors.push(selector.clone());
        }
    }

    fn note_keyframes(&mut self, entries: &[KeyframesEntry]) {
        self.keyframes
            .extend(entries.iter().map(|e| e.rule.name.clone()));
    }

    /// True if `style` names keyframes that changed.
    pub(crate) fn has_keyframes_of(&self, style: &crate::ComputedStyle) -> bool {
        !self.keyframes.is_empty()
            && crate::animation::AnimationStyle::of(style)
                .names
                .iter()
                .filter_map(crate::animation::AnimationName::keyframes_name)
                .any(|name| self.keyframes.contains(name))
    }

    /// True if [`Self::has_keyframes_of`] can answer true.
    pub(crate) fn has_keyframes(&self) -> bool {
        !self.keyframes.is_empty()
    }
}

/// A change of the sheets of a stylist: every sheet of the new list, in
/// document order, as one that stays, changed or is new; the others go.
#[derive(Debug)]
pub struct SheetsUpdate<'a> {
    stylist: &'a mut Stylist,
    env: &'a MediaEnvironment,
    /// The sheets before the change; those that the new list has are taken.
    old: Vec<Option<Part>>,
    /// The place of the next sheet of `old` that can stay where it is.
    next: usize,
    /// The `@media` chains that matched before the change.
    media: Vec<bool>,
    /// The order of the cascade layers before it.
    layers: Vec<u32>,
    /// The registered properties before it.
    registry: Option<Arc<Registry>>,
    /// The new rules.
    placed: Vec<u32>,
    /// True if an older rule comes after a new one.
    reorder: bool,
    /// True if the stylist cannot take the change.
    failed: bool,
    changes: RuleChanges,
    /// The number of `@media` and `@container` conditions before the change.
    conditions: usize,
    /// [`Stylist::kept_text`] before the change.
    kept_text: usize,
}

impl Stylist {
    /// Begins a change of the author sheets for the environment `env`, which
    /// must be that of the computed styles.
    pub fn update_sheets<'a>(&'a mut self, env: &'a MediaEnvironment) -> SheetsUpdate<'a> {
        let media = self.evaluate_media(env);
        // The user-agent sheets of a document's stylist stay.
        let first = usize::from(!self.scoped).min(self.parts.len());
        SheetsUpdate {
            env,
            old: self.parts.split_off(first).into_iter().map(Some).collect(),
            next: 0,
            layers: self.layers.order(&media),
            // `registry` needs the parts, which are gone: see below.
            registry: None,
            media,
            placed: Vec::new(),
            reorder: false,
            failed: false,
            changes: RuleChanges::default(),
            conditions: self.conditions(),
            kept_text: self.kept_text,
            stylist: self,
        }
        .with_registry()
    }
}

impl SheetsUpdate<'_> {
    /// Notes the registered properties of the sheets before the change.
    fn with_registry(mut self) -> Self {
        let old = self.old.iter().flatten();
        let registrations = old.flat_map(|part| &part.registrations);
        self.registry = self.stylist.registry_of(registrations, &self.media);
        self
    }

    /// Takes the sheet `id` out of the old ones. Sheets come in their old
    /// order; one that another one passed has a new place for its rules.
    fn take(&mut self, id: SheetPart) -> Option<Part> {
        let is = |part: &Option<Part>| part.as_ref().is_some_and(|p| p.id == id);
        let after = self.old.get(self.next..).unwrap_or_default();
        if let Some(i) = after.iter().position(is) {
            self.next += i + 1;
            return self.old.get_mut(self.next - 1)?.take();
        }
        self.changes.everything = true;
        self.old.iter_mut().find(|part| is(part))?.take()
    }

    /// The sheet `id` stays as it is.
    pub fn keep(&mut self, id: SheetPart) {
        match self.take(id) {
            Some(part) => {
                self.reorder |= !self.placed.is_empty() || self.changes.everything;
                self.stylist.parts.push(part);
            }
            None => self.failed = true,
        }
    }

    /// `sheet` is new ([`Stylist::add_cssom_sheet`]).
    pub fn add(
        &mut self,
        sheet: &StyleSheet,
        base_url: &Url,
        implicit: ImplicitScope,
    ) -> SheetPart {
        let first = self.stylist.rules.len();
        let id = self.stylist.add_cssom_sheet(sheet, base_url, implicit);
        self.placed
            .extend((first..self.stylist.rules.len()).map(|i| i as u32));
        if let Some(part) = self.stylist.parts.last() {
            self.changes.font_faces |= !part.font_faces.is_empty();
            self.changes.note_keyframes(&part.keyframes);
            self.changes.everything |= !part.counter_styles.is_empty();
        }
        id
    }

    /// `sheet` takes the place of the sheet `id`: the same one with other
    /// rules, or one that shares rules with it.
    pub fn replace(
        &mut self,
        id: SheetPart,
        sheet: &StyleSheet,
        base_url: &Url,
        implicit: ImplicitScope,
    ) -> SheetPart {
        let Some(old) = self.take(id) else {
            return self.add(sheet, base_url, implicit);
        };
        // The values with `var()` resolve their URLs later.
        if old.base_url.as_deref() != Some(base_url) {
            self.remove(old);
            return self.add(sheet, base_url, implicit);
        }
        self.stylist.forget_counts(&old);
        self.stylist.collected = Some(Vec::new());
        let id = self.stylist.add_cssom_sheet(sheet, base_url, implicit);
        let rules = self.stylist.collected.take().unwrap_or_default();
        let Some(mut part) = self.stylist.parts.pop() else {
            return id;
        };
        if old.font_faces != part.font_faces {
            self.changes.font_faces = true;
        }
        // The texts of counters are in the styles of pseudo-elements.
        self.changes.everything |= old.counter_styles != part.counter_styles;
        if old.keyframes != part.keyframes {
            self.changes.note_keyframes(&old.keyframes);
            self.changes.note_keyframes(&part.keyframes);
        }
        self.merge_rules(&old.rules, rules, &mut part);
        self.stylist.parts.push(part);
        id
    }

    /// Gives `part` the rules `new`: those that are as in `old` at its start
    /// and at its end stay, the others of `old` go.
    fn merge_rules(&mut self, old: &[u32], new: Vec<Rule>, part: &mut Part) {
        let same = |stylist: &Stylist, index: u32, rule: &Rule| {
            stylist
                .rules
                .get(index as usize)
                .is_some_and(|old| old.is_same(rule))
        };
        let start = old
            .iter()
            .zip(&new)
            .take_while(|&(&index, rule)| same(self.stylist, index, rule))
            .count();
        let end = old
            .iter()
            .skip(start)
            .rev()
            .zip(new.iter().skip(start).rev())
            .take_while(|&(&index, rule)| same(self.stylist, index, rule))
            .count();
        let (old_middle, new_middle) = (old.len() - end, new.len() - end);
        for &index in old.iter().take(old_middle).skip(start) {
            self.remove_rule(index);
        }
        part.rules.extend(old.iter().take(start));
        // A sheet before this one can have new rules too.
        self.reorder |= start > 0 && !self.placed.is_empty();
        for rule in new.into_iter().take(new_middle).skip(start) {
            let index = self.stylist.place_rule(rule);
            self.placed.push(index);
            part.rules.push(index);
        }
        part.rules.extend(old.iter().skip(old_middle));
        self.reorder |= end > 0 && !self.placed.is_empty();
    }

    /// The sheet of `part` is gone.
    fn remove(&mut self, part: Part) {
        self.stylist.forget_counts(&part);
        self.changes.font_faces |= !part.font_faces.is_empty();
        self.changes.note_keyframes(&part.keyframes);
        self.changes.everything |= !part.counter_styles.is_empty();
        for index in part.rules {
            self.remove_rule(index);
        }
    }

    fn remove_rule(&mut self, index: u32) {
        let Some(rule) = self.stylist.rules.get_mut(index as usize) else {
            return;
        };
        let media = rule.media.replace(GONE);
        // The declarations can be large, and nothing reads them any more.
        rule.block = Arc::default();
        self.stylist.gone += 1;
        self.stylist.kept_text += rule.selector.to_string().len();
        if applies(media, &self.media) {
            self.changes.note(&rule.selector);
        }
    }

    /// Ends the change: the old sheets that the new list does not have go.
    /// `None` if the stylist cannot be used any more: a limit on the whole of
    /// the sheets was met, or too many rules are gone. Then it must be built
    /// again.
    pub fn finish(mut self) -> Option<RuleChanges> {
        for part in std::mem::take(&mut self.old).into_iter().flatten() {
            self.remove(part);
        }
        let stylist = self.stylist;
        // Which rules a full limit leaves out depends on all sheets.
        let limited =
            stylist.nested_warned || stylist.font_faces_truncated || stylist.layers.is_limited();
        let live = stylist.rules.len().saturating_sub(stylist.gone);
        let conditions = stylist.conditions();
        let many_conditions = conditions > self.conditions && conditions > live.max(MAX_CONDITIONS);
        let much_text = stylist.kept_text > self.kept_text && stylist.kept_text > MAX_KEPT_TEXT;
        let many_gone = stylist.gone > live.max(MAX_GONE);
        if self.failed || limited || many_conditions || much_text || many_gone {
            return None;
        }
        let layers = stylist.parts.iter().flat_map(|part| &part.layers);
        stylist.layers.declare_again(layers.copied());
        stylist.keyframes.by_name = OnceLock::new();
        stylist.registry_cache = OnceLock::new();
        let kept: HashSet<SheetPart> = stylist.parts.iter().map(|part| part.id).collect();
        stylist
            .keyframes
            .sets
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(part, _), _| kept.contains(part));
        // The index keeps the selectors of the rules that are gone: a DOM
        // change of before can have ended their match.
        if let Some(index) = stylist.invalidation_index.get_mut() {
            let new = self.placed.iter();
            let new = new.filter_map(|&i| stylist.rules.get(i as usize));
            index.extend(indexed_selectors(new), stylist.quirks);
        }
        if self.reorder {
            stylist.number_rules();
        }
        let mut changes = self.changes;
        let media = stylist.evaluate_media(self.env);
        for &index in &self.placed {
            if let Some(rule) = stylist.rules.get(index as usize)
                && applies(rule.media, &media)
            {
                changes.note(&rule.selector);
            }
        }
        let registry = stylist.registry(&media);
        let same_registry = match (&self.registry, &registry) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
            (None, None) => true,
            _ => false,
        };
        changes.everything |=
            !same_registry || !same_order(&self.layers, &stylist.layers.order(&media));
        Some(changes)
    }
}

/// True if a rule in the `@media` chain `chain` applies.
fn applies(chain: Option<u32>, media: &[bool]) -> bool {
    chain.is_none_or(|c| media.get(c as usize).copied().unwrap_or(false))
}

/// True if the layers that both `old` and `new` have come in the same order.
fn same_order(old: &[u32], new: &[u32]) -> bool {
    if old == new {
        return true;
    }
    let (in_old, in_new): (HashSet<u32>, HashSet<u32>) =
        (old.iter().copied().collect(), new.iter().copied().collect());
    old.iter()
        .filter(|layer| in_new.contains(layer))
        .eq(new.iter().filter(|layer| in_old.contains(layer)))
}

impl Stylist {
    /// The number of chains of `@media` and `@container` conditions and of `@scope`
    /// rules.
    fn conditions(&self) -> usize {
        self.media_chains.len() + self.container_chains.len() + self.at_scopes.len()
    }

    /// Takes the counts of `part`, which goes, out of those of the stylist.
    fn forget_counts(&mut self, part: &Part) {
        self.font_faces = self.font_faces.saturating_sub(part.font_faces.len());
        self.nested_components = self
            .nested_components
            .saturating_sub(part.nested_components);
        self.scoped_components = self
            .scoped_components
            .saturating_sub(part.scoped_components);
    }

    /// Numbers the rules in the order of the sheets.
    fn number_rules(&mut self) {
        let mut order = 0;
        for &index in self.parts.iter().flat_map(|part| &part.rules) {
            if let Some(rule) = self.rules.get_mut(index as usize) {
                rule.set_order(order);
                order += 1;
            }
        }
        self.next_order = order;
    }
}

/// The selectors of changed rules, for the lookup of the elements that they
/// match.
pub(crate) struct ChangedRules<'a> {
    rules: Vec<(&'a Selector, SmallVec<[u32; MAX_ANCESTOR_HASHES]>)>,
    map: RuleMap,
    /// The selectors with `::part()`, which match in the shadow trees of the
    /// elements of the document's tree.
    parts: Vec<&'a Selector>,
    quirks: bool,
}

impl<'a> ChangedRules<'a> {
    pub(crate) fn new(changes: &'a RuleChanges, quirks: bool) -> Self {
        let mut map = RuleMap::default();
        let mut rules = Vec::with_capacity(changes.selectors.len());
        let mut parts = Vec::new();
        for selector in &changes.selectors {
            if selector.shadow_pseudo() == Some(ShadowPseudoKind::Part) {
                parts.push(selector);
                continue;
            }
            map.insert_selector(selector, rules.len() as u32, quirks);
            let hashes = ancestor_hashes(selector, quirks).into_iter().collect();
            rules.push((selector, hashes));
        }
        ChangedRules {
            rules,
            map,
            parts,
            quirks,
        }
    }

    /// Calls `found` with every element of the document's tree, and every
    /// element with a `part` attribute in the shadow trees of those, that has
    /// a style in `styles` and that one of the rules matches, also for a
    /// pseudo-element. (An element without a style is new or not rendered: it
    /// is styled when that changes.) False if this is more work than a full
    /// restyle; then some elements are missing.
    pub(crate) fn each_match(
        &self,
        doc: &Document,
        states: &StateSet<'_>,
        styles: &StyleMap,
        mut found: impl FnMut(NodeId),
    ) -> bool {
        if self.rules.is_empty() && self.parts.is_empty() {
            return true;
        }
        let mut context = MatchingContext::new(if self.quirks {
            QuirksMode::Quirks
        } else {
            QuirksMode::NoQuirks
        });
        let budget = (doc.len() as u64)
            .saturating_mul(WORK_PER_ELEMENT)
            .max(MIN_WORK);
        let mut candidates = 0;
        let mut filter = AncestorFilter::new();
        let mut scratch = Vec::new();
        let mut path: Vec<NodeId> = Vec::new();
        let mut children = Vec::new();
        let mut stack: Vec<(NodeId, usize)> = Vec::new();
        stack.extend(doc.document_element().map(|root| (root, 0)));
        while let Some((node, depth)) = stack.pop() {
            while path.len() > depth {
                if let Some(e) = path.pop().and_then(|ancestor| doc.element(ancestor)) {
                    filter.pop_element(e, self.quirks);
                }
            }
            let (Some(el), Some(style)) = (DomElement::new(doc, node, states), styles.get(node))
            else {
                continue;
            };
            scratch.clear();
            self.map.candidates(&el, self.quirks, &mut scratch);
            candidates += scratch.len() as u64;
            if candidates.saturating_add(context.steps) > budget {
                return false;
            }
            let matched = scratch.iter().any(|&index| {
                self.rules
                    .get(index as usize)
                    .is_some_and(|(selector, hashes)| {
                        hashes.iter().all(|&h| filter.might_contain(h))
                            && matches(selector, &el, &mut context)
                    })
            });
            if matched {
                found(node);
            }
            if !self.parts.is_empty()
                && let Some(root) = doc.shadow_root(node)
            {
                for part in doc.descendants(root) {
                    candidates += 1;
                    let Some(names) = doc.element(part).and_then(|data| data.attr("part")) else {
                        continue;
                    };
                    let Some(part_el) = DomElement::new(doc, part, states) else {
                        continue;
                    };
                    if styles.get(part).is_none() {
                        continue;
                    }
                    // Each selector looks through the names.
                    let steps = 1 + names.len() as u64 / 32;
                    candidates += steps.saturating_mul(self.parts.len() as u64);
                    if candidates.saturating_add(context.steps) > budget {
                        return false;
                    }
                    let matches = |selector: &&Selector| {
                        matches_part(selector, &part_el, &el, None, None, &mut context)
                    };
                    if self.parts.iter().any(matches) {
                        found(part);
                    }
                }
            }
            if style.display == Display::None {
                continue;
            }
            children.clear();
            children.extend(doc.children(node).filter(|&c| doc.element(c).is_some()));
            if !children.is_empty() {
                filter.push_element(el.data(), self.quirks);
                path.push(node);
                stack.extend(children.iter().rev().map(|&child| (child, depth + 1)));
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cssom::sheet::StyleMemory;

    fn base() -> Url {
        Url::parse("https://example.com/").expect("valid URL")
    }

    /// The rules that stay in a changed sheet keep their place, and what goes
    /// again and again does not stay for ever.
    #[test]
    fn a_sheet_that_changes_all_the_time() {
        let env = MediaEnvironment::default();
        let mut stylist = Stylist::new(swb_dom::QuirksMode::NoQuirks);
        let user_agent = stylist.rules.len();
        let sheet = |css: &str| StyleSheet::parse_in(css, false, &StyleMemory::default(), false);
        let first = sheet(".a { top: 1px } .b { top: 2px } .c { top: 3px }");
        let none = ImplicitScope::None;
        let mut part = stylist.add_cssom_sheet(&first.borrow(), &base(), none);
        let mut builds = 0;
        for i in 0..12_000 {
            // One rule in the middle, in a condition of its own; then none.
            let middle = if i % 2 == 0 {
                format!(".b {{ top: {i}px }}")
            } else {
                String::new()
            };
            let css = format!(
                ".a {{ top: 1px }} @media (min-width: {i}px) {{ {middle} }} .c {{ top: 3px }}"
            );
            let next = sheet(&css);
            let mut update = stylist.update_sheets(&env);
            part = update.replace(part, &next.borrow(), &base(), none);
            if let Some(changes) = update.finish() {
                assert!(changes.selectors.len() <= 2, "{:?}", changes.selectors);
                assert!(!changes.is_everything());
            } else {
                builds += 1;
                stylist = Stylist::new(swb_dom::QuirksMode::NoQuirks);
                part = stylist.add_cssom_sheet(&next.borrow(), &base(), none);
            }
            assert!(stylist.rules.len() <= user_agent * 2 + 2 * MAX_GONE);
            assert!(stylist.conditions() <= 2 * MAX_CONDITIONS);
        }
        assert!((1..20).contains(&builds), "{builds} builds");
    }

    /// Large declarations go with their rule, and a few large selectors or conditions are
    /// enough for a new stylist.
    #[test]
    fn large_rules_do_not_stay() {
        let none = ImplicitScope::None;
        let env = MediaEnvironment::default();
        let long = "a".repeat(1 << 20);
        let changes: [fn(usize, &str) -> String; 3] = [
            |i, long| format!(".a {{ --x: {i}{long} }}"),
            |i, long| format!(".a{i}{long} {{ top: 0 }}"),
            |i, long| format!("@container {long}{i} (width > 1px) {{ .a {{ top: 0 }} }}"),
        ];
        for (kind, css) in changes.into_iter().enumerate() {
            let mut stylist = Stylist::new(swb_dom::QuirksMode::NoQuirks);
            let mut part = None;
            let mut builds = 0;
            for i in 0..40 {
                let next =
                    StyleSheet::parse_in(&css(i, &long), false, &StyleMemory::default(), false);
                let mut update = stylist.update_sheets(&env);
                part = Some(match part {
                    Some(part) => update.replace(part, &next.borrow(), &base(), none),
                    None => update.add(&next.borrow(), &base(), none),
                });
                if update.finish().is_none() {
                    builds += 1;
                    stylist = Stylist::new(swb_dom::QuirksMode::NoQuirks);
                    part = Some(stylist.add_cssom_sheet(&next.borrow(), &base(), none));
                }
                let blocks = stylist.rules.iter().filter(|r| r.media == Some(GONE));
                assert!(blocks.into_iter().all(|r| r.block.normal.is_empty()));
                assert!(stylist.kept_text <= 2 * MAX_KEPT_TEXT);
            }
            assert_eq!(builds, if kind == 0 { 0 } else { 2 }, "kind {kind}");
        }
    }
}
