//! The sheets of the document in its stylist (ADR 0198). A sheet that comes,
//! goes or changes keeps the rules of the others
//! ([`swb_style::Stylist::update_sheets`]), and the next restyle computes the
//! elements that the changed rules match.

use swb_css::{MediaEnvironment, MediaQueryList};
use swb_dom::{NodeId, QuirksMode};
use swb_net::Url;
use swb_style::cssom::sheet::SheetRef;
use swb_style::{ImplicitScope, SheetPart, Stylist};

use super::DocumentState;

/// A sheet that applies to the document.
struct Applying {
    sheet: SheetRef,
    base_url: Url,
    /// The scoping root of its `@scope` rules without one.
    implicit: ImplicitScope,
}

/// A sheet whose rules the stylist has.
#[derive(Debug)]
pub(super) struct StyledSheet {
    /// The number of its state and what it imports
    /// ([`swb_style::cssom::sheet::StyleSheet::version`]).
    state: (u64, Option<u64>),
    base_url: Url,
    implicit: ImplicitScope,
    part: SheetPart,
}

impl StyledSheet {
    fn new(from: &Applying, part: SheetPart) -> Self {
        StyledSheet {
            state: state(from),
            base_url: from.base_url.clone(),
            implicit: from.implicit,
            part,
        }
    }

    /// True if the rules of `from` are those that the stylist has of this sheet.
    fn is_of(&self, from: &Applying) -> bool {
        self.state == state(from)
            && self.base_url == from.base_url
            && self.implicit == from.implicit
    }
}

fn state(of: &Applying) -> (u64, Option<u64>) {
    let sheet = of.sheet.borrow();
    (sheet.version(), sheet.imports_key())
}

impl DocumentState {
    /// The rules of the document's own sheets are dirty: the stylist stays, and
    /// the next style computation gives it the changes and restyles what they
    /// reach.
    pub(super) fn invalidate_document_sheets(&mut self) {
        if self.stylist.is_none() {
            self.invalidate_style();
            return;
        }
        self.sheets_dirty = true;
        self.invalidate_styles_for_dom();
    }

    /// The sheets that apply to the document in `env`, in the order of the
    /// cascade.
    fn applying_sheets(&mut self, env: &MediaEnvironment) -> Vec<Applying> {
        let mut applying = Vec::new();
        for index in 0..self.sheets.len() {
            // The sheets of shadow trees go to their trees' stylists.
            if self
                .sheets
                .get(index)
                .is_some_and(|slot| slot.scope != NodeId::DOCUMENT)
            {
                continue;
            }
            // A sheet that was not made and does not apply (its `media`
            // attribute does not match) stays unparsed, as before the CSSOM
            // (a script that reads it makes it). A disabled sheet exists
            // already: `disabled` is a property of the sheet object.
            if let Some(slot) = self.sheets.get(index)
                && !slot.has_sheet()
                && slot
                    .media
                    .as_deref()
                    .is_some_and(|m| !MediaQueryList::parse_str(m).matches(env))
            {
                continue;
            }
            if self.sheets.get(index).is_none_or(|s| !s.is_settled()) {
                continue;
            }
            let Some(sheet) = self.cssom_sheet(index) else {
                continue;
            };
            let applies = !sheet.borrow().disabled && sheet.borrow().media.matches(env);
            if applies && let Some(slot) = self.sheets.get(index) {
                applying.push(Applying {
                    implicit: self.implicit_scope(slot),
                    sheet,
                    base_url: slot.base_url.clone(),
                });
            }
        }
        // The document's adopted sheets come after its other sheets and
        // join their layer order (measured in feature 1 and 5c-2).
        for sheet in self.adopted.document_sheets(env) {
            let base_url = sheet.borrow().constructed_base_url().cloned();
            applying.extend(base_url.map(|base_url| Applying {
                sheet,
                base_url,
                implicit: ImplicitScope::None,
            }));
        }
        applying
    }

    /// A new stylist of the sheets that apply to the document in `env`,
    /// without the scoped stylists of shadow trees.
    pub(super) fn build_document_stylist(&mut self, env: &MediaEnvironment) -> Stylist {
        let mut stylist = Stylist::new(self.dom.quirks_mode);
        stylist.set_animations(self.animations_enabled);
        stylist.share_registry(&self.last_registry);
        let applying = self.applying_sheets(env);
        self.styled_sheets = applying
            .iter()
            .map(|from| {
                let sheet = from.sheet.borrow();
                let part = stylist.add_cssom_sheet(&sheet, &from.base_url, from.implicit);
                StyledSheet::new(from, part)
            })
            .collect();
        stylist
    }

    /// Gives `stylist` the changes of the document's sheets, and notes in
    /// `dom_changes` what they reach. False if the stylist must be built again.
    pub(super) fn update_document_stylist(
        &mut self,
        stylist: &mut Stylist,
        env: &MediaEnvironment,
    ) -> bool {
        if stylist.is_quirks() != (self.dom.quirks_mode == QuirksMode::Quirks) {
            return false;
        }
        let applying = self.applying_sheets(env);
        let old = std::mem::take(&mut self.styled_sheets);
        // Each sheet that is as before, in its place among the others.
        let mut next = 0;
        let mut kept: Vec<Option<usize>> = Vec::with_capacity(applying.len());
        for from in &applying {
            let found = old
                .iter()
                .skip(next)
                .position(|o| o.is_of(from))
                .map(|at| next + at);
            next = found.map_or(next, |at| at + 1);
            kept.push(found);
        }
        // Between two of them, the new ones take the places of the old ones in
        // their order: most often the same sheet with other rules.
        let mut update = stylist.update_sheets(env);
        let mut place = 0;
        let mut styled = Vec::with_capacity(applying.len());
        for (i, (from, found)) in applying.iter().zip(&kept).enumerate() {
            if let Some(o) = found.and_then(|at| old.get(at)) {
                update.keep(o.part);
                place = found.map_or(place, |at| at + 1);
                styled.push(StyledSheet::new(from, o.part));
                continue;
            }
            let end = kept
                .iter()
                .skip(i)
                .find_map(|found| *found)
                .unwrap_or(old.len());
            let sheet = from.sheet.borrow();
            let part = match old.get(place).filter(|_| place < end) {
                Some(o) => {
                    place += 1;
                    update.replace(o.part, &sheet, &from.base_url, from.implicit)
                }
                None => update.add(&sheet, &from.base_url, from.implicit),
            };
            styled.push(StyledSheet::new(from, part));
        }
        self.styled_sheets = styled;
        let Some(changes) = update.finish() else {
            return false;
        };
        if changes.font_faces {
            self.web_fonts.env = None;
        }
        self.dom_changes.record_rules(changes);
        true
    }
}
