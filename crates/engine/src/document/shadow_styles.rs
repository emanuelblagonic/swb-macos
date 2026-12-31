//! The stylists of the sheets of shadow trees (ADR 0036 section 5): the
//! `<style>` and `<link rel=stylesheet>` elements of a connected shadow
//! tree, and then the root's adopted sheets (section 6), apply to that tree
//! only. Each shadow root that has sheets gets a
//! scoped stylist ([`Stylist::new_scoped`]) inside the document's stylist;
//! roots with the same list of sheets share one, so that a page that puts
//! the same `<style>` into every root, or adopts the same sheet in every
//! root (GitHub's popover polyfill), builds
//! one. A sheet is the same as another when no script changed its rules and
//! it has the same text and base URL; a sheet that a script changed, and an
//! adopted sheet, is only the same as itself.
//!
//! The scoped stylists live inside the document's stylist. A change of the
//! document's sheets drops all; a change that is confined to the sheets of
//! shadow trees keeps the stylist and the scoped stylists whose sheets are
//! the same (ADR 0197): [`ShadowScopes`] finds them by their sheets. Their
//! estimated bytes count in the document's style memory (ADR 0028 section
//! 16, ADR 0036 section 12), as do the parsed sheets of shadow trees
//! (`SheetSlot::sheet`): past the budget, sheets are not parsed and stylists
//! not built, with one warning.

use std::collections::HashMap;

use swb_css::MediaEnvironment;
use swb_dom::NodeId;
use swb_style::cssom::sheet::SheetRef;
use swb_style::{ImplicitScope, Stylist};

use super::DocumentState;
use crate::resources::{SheetSlot, text_key};

/// What makes two sheets of shadow trees give the same rules, now or at a
/// later look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SheetKey {
    /// A sheet whose rules are the parse of its text: the text, the base URL
    /// of its `url()` values ([`text_key`] of both), what it imports, and the
    /// scoping root of its `@scope` rules without one, if it can have some.
    Text(u128, u128, Option<u64>, ImplicitScope),
    /// A sheet that a script changed, or an adopted sheet: the number of its
    /// state ([`swb_style::cssom::sheet::StyleSheet::version`]), what it
    /// imports, and the scoping root as above.
    Object(u64, Option<u64>, ImplicitScope),
}

/// The scoped stylists of the document's stylist, by the list of sheets that
/// each is of: their index, or `None` for a list without rules.
#[derive(Debug, Default)]
pub(super) struct ShadowScopes(HashMap<Vec<SheetKey>, Option<u32>>);

impl ShadowScopes {
    /// True if a shadow tree has sheets.
    #[cfg(debug_assertions)]
    pub(super) fn any(&self) -> bool {
        !self.0.is_empty()
    }
}

/// The estimated bytes of a scoped stylist do not fit in the document's style
/// memory.
struct NoMemory;

/// A sheet that applies to a shadow root.
#[derive(Clone, Debug)]
enum ScopeSheet {
    /// The sheet of the slot at this index (an element of the tree).
    Slot(usize),
    /// An adopted sheet that applies.
    Adopted(SheetRef),
}

impl DocumentState {
    /// Gives each shadow root of the document that has sheets that apply its
    /// scoped stylist in `stylist` (the sheets of its tree's elements in tree
    /// order, then the adopted ones), and returns the roots whose scoped
    /// stylist is another one than before. A scoped stylist of the same sheets
    /// is used again, also from before the change; those that no root has any
    /// more go.
    pub(super) fn assign_shadow_scopes(
        &mut self,
        stylist: &mut Stylist,
        env: &MediaEnvironment,
    ) -> Vec<NodeId> {
        // The distinct lists of sheets, and the roots of each.
        let mut lists: Vec<(Vec<SheetKey>, Vec<ScopeSheet>, Vec<NodeId>)> = Vec::new();
        let mut by_key: HashMap<Vec<SheetKey>, usize> = HashMap::new();
        for (root, sheets) in self.shadow_sheets(env) {
            let key: Vec<SheetKey> = sheets.iter().filter_map(|s| self.sheet_key(s)).collect();
            if let Some((_, _, roots)) = by_key.get(&key).and_then(|&i| lists.get_mut(i)) {
                roots.push(root);
            } else {
                by_key.insert(key.clone(), lists.len());
                lists.push((key, sheets, vec![root]));
            }
        }
        // What nothing uses any more goes first: its bytes are free then.
        self.shadow_scopes
            .0
            .retain(|key, _| by_key.contains_key(key));
        let used: Vec<u32> = self.shadow_scopes.0.values().copied().flatten().collect();
        let mut changed = stylist.retain_scopes(&used);
        let mut assigned: Vec<(NodeId, u32)> = Vec::new();
        for (key, sheets, roots) in lists {
            let index = match self.shadow_scopes.0.get(&key) {
                Some(index) => *index,
                None => match self.build_scope(stylist, &sheets, env) {
                    Ok(index) => {
                        self.shadow_scopes.0.insert(key, index);
                        index
                    }
                    // Not kept: the next change may find the memory.
                    Err(NoMemory) => None,
                },
            };
            if let Some(index) = index {
                assigned.extend(roots.into_iter().map(|root| (root, index)));
            }
        }
        changed.extend(stylist.set_root_scopes(&assigned));
        changed
    }

    /// The shadow roots of the document that have sheets that apply in `env`,
    /// with those sheets.
    fn shadow_sheets(&mut self, env: &MediaEnvironment) -> Vec<(NodeId, Vec<ScopeSheet>)> {
        let adopted = self.adopted.root_sheets(&self.dom, env);
        let mut roots: Vec<(NodeId, Vec<ScopeSheet>)> = Vec::new();
        let mut root_index: HashMap<NodeId, usize> = HashMap::new();
        let mut add = |root: NodeId, sheets: &mut dyn Iterator<Item = ScopeSheet>| {
            let i = *root_index.entry(root).or_insert_with(|| {
                roots.push((root, Vec::new()));
                roots.len() - 1
            });
            if let Some((_, list)) = roots.get_mut(i) {
                list.extend(sheets);
            }
        };
        for (index, slot) in self.sheets.iter().enumerate() {
            if slot.scope != NodeId::DOCUMENT && self.shadow_sheet_applies(index, env) {
                add(slot.scope, &mut std::iter::once(ScopeSheet::Slot(index)));
            }
        }
        // A root's adopted sheets come after its elements' sheets.
        for (root, sheets) in adopted {
            add(root, &mut sheets.into_iter().map(ScopeSheet::Adopted));
        }
        roots
    }

    /// True if the sheet at `index` applies: not disabled, and its media
    /// match (the `media` attribute, or the CSSOM sheet's media once it was
    /// made).
    fn shadow_sheet_applies(&self, index: usize, env: &MediaEnvironment) -> bool {
        let Some(slot) = self.sheets.get(index) else {
            return false;
        };
        if !slot.is_settled() {
            return false;
        }
        match slot.existing_sheet() {
            Some(sheet) => {
                let sheet = sheet.borrow();
                !sheet.disabled && sheet.media.matches(env)
            }
            None => slot
                .media
                .as_deref()
                .is_none_or(|m| swb_css::MediaQueryList::parse_str(m).matches(env)),
        }
    }

    /// The scoping root of the `@scope` rules without one in the sheet of `slot`:
    /// the parent of its element, or the host for a child of the shadow root
    /// (measured in Chromium 159, also for a `link`).
    pub(super) fn implicit_scope(&self, slot: &SheetSlot) -> ImplicitScope {
        match self.dom.parent(slot.owner) {
            Some(root) if root == slot.scope && root != NodeId::DOCUMENT => ImplicitScope::Host,
            Some(parent) if self.dom.element(parent).is_some() => ImplicitScope::Element(parent),
            _ => ImplicitScope::None,
        }
    }

    /// The key of `sheet` (see [`SheetKey`]).
    fn sheet_key(&self, sheet: &ScopeSheet) -> Option<SheetKey> {
        let object = |sheet: &SheetRef, implicit| {
            let sheet = sheet.borrow();
            SheetKey::Object(sheet.version(), sheet.imports_key(), implicit)
        };
        let index = match sheet {
            ScopeSheet::Slot(index) => *index,
            ScopeSheet::Adopted(sheet) => return Some(object(sheet, ImplicitScope::Host)),
        };
        let slot = self.sheets.get(index)?;
        let implicit = self.implicit_scope(slot);
        // A sheet that was not made yet has no imports.
        let mut imports = None;
        if let Some(sheet) = slot.existing_sheet() {
            if sheet.borrow().is_modified() {
                return Some(object(sheet, implicit));
            }
            imports = sheet.borrow().imports_key();
        }
        let base = text_key(slot.base_url.as_str());
        let implicit = if slot.may_scope() {
            implicit
        } else {
            ImplicitScope::None
        };
        Some(SheetKey::Text(slot.text_key(), base, imports, implicit))
    }

    /// Builds the scoped stylist of the sheets of `list` and adds it to
    /// `stylist`; `None` if it has no rules.
    fn build_scope(
        &mut self,
        stylist: &mut Stylist,
        list: &[ScopeSheet],
        env: &MediaEnvironment,
    ) -> Result<Option<u32>, NoMemory> {
        let mut scoped = Stylist::new_scoped(self.dom.quirks_mode);
        for entry in list {
            match entry {
                ScopeSheet::Slot(index) => {
                    let Some(sheet) = self.cssom_sheet(*index) else {
                        continue;
                    };
                    let sheet = sheet.borrow();
                    if sheet.disabled || !sheet.media.matches(env) {
                        continue;
                    }
                    if let Some(slot) = self.sheets.get(*index) {
                        let implicit = self.implicit_scope(slot);
                        scoped.add_cssom_sheet(&sheet, &slot.base_url, implicit);
                    }
                }
                ScopeSheet::Adopted(sheet) => {
                    let sheet = sheet.borrow();
                    if let Some(base) = sheet.constructed_base_url() {
                        scoped.add_cssom_sheet(&sheet, base, ImplicitScope::Host);
                    }
                }
            }
        }
        if scoped.is_empty() {
            return Ok(None);
        }
        let bytes = swb_style::SCOPE_BYTES
            .saturating_add(scoped.len().saturating_mul(swb_style::SCOPE_RULE_BYTES));
        let hold = self
            .style_memory
            .reserve(bytes, "the style rules of a shadow tree")
            .ok_or(NoMemory)?;
        Ok(Some(stylist.add_scope(scoped, hold)))
    }
}
