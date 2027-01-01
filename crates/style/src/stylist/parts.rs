//! What a stylist has of each sheet (ADR 0198): the parts, in the order of the
//! sheets, of which one can go, change or come ([`super::update`]).

use std::sync::{Arc, OnceLock};

use url::Url;

use super::{KeyframesEntry, Stylist};
use crate::counter_style::CounterStyleRule;
use crate::font_face::FontFace;
use crate::registered::Registration;

/// Names what a stylist has of one sheet and the sheets that it imports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SheetPart(u32);

/// A `@counter-style` rule with its cascade layer and its `@media` chain.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CounterStyleEntry {
    pub(super) rule: Arc<CounterStyleRule>,
    pub(super) layer: u32,
    pub(super) media: Option<u32>,
}

/// What a stylist has of one sheet, in source order.
#[derive(Debug, Default)]
pub(super) struct Part {
    pub(super) id: SheetPart,
    /// The base URL of the sheet's `url()` values.
    pub(super) base_url: Option<Arc<Url>>,
    /// The indices of the rules, one for each selector.
    pub(super) rules: Vec<u32>,
    /// The valid `@font-face` rules with their `@media` chain.
    pub(super) font_faces: Vec<(FontFace, Option<u32>)>,
    /// The valid `@property` rules with their `@media` chain (ADR 0038,
    /// section "7b"). Rules of shadow trees' sheets and inside `@container` do
    /// not register.
    pub(super) registrations: Vec<(Registration, Option<u32>)>,
    /// The `@keyframes` rules.
    pub(super) keyframes: Vec<KeyframesEntry>,
    /// The `@counter-style` rules. Those of shadow trees' sheets and inside `@container` do not
    /// count.
    pub(super) counter_styles: Vec<CounterStyleEntry>,
    /// The declarations of cascade layers, with their `@media` chain.
    pub(super) layers: Vec<(u32, Option<u32>)>,
    /// The components of the resolved selectors of the nested rules.
    pub(super) nested_components: usize,
    /// The components that its rules in `@scope` add to the index of changes.
    pub(super) scoped_components: usize,
}

impl Stylist {
    /// Ends the part of the sheet whose rules were added, after the others.
    pub(super) fn close_part(&mut self, base_url: Option<Arc<Url>>) -> SheetPart {
        let id = SheetPart(self.next_part);
        self.next_part = self.next_part.wrapping_add(1);
        self.parts.push(Part {
            id,
            base_url,
            ..std::mem::take(&mut self.part)
        });
        // Lookups that were built without the sheet.
        self.keyframes.by_name = OnceLock::new();
        self.registry_cache = OnceLock::new();
        id
    }
}
