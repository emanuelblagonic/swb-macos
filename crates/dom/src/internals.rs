//! What `ElementInternals` keeps of a custom element (HTML §4.13.7,
//! <https://html.spec.whatwg.org/multipage/custom-elements.html#element-internals>;
//! the ADR 0035 amendment): its custom states (`:state()`), the validity that it gave
//! itself, and the ARIA values. The style system, the form code and the
//! bindings all read them, so they are beside the DOM.
//!
//! The arena keeps them in a table beside the nodes: few elements have any.
//! A change on a connected element sets the flag of
//! [`Document::take_defined_changed`], so that the engine restyles.

use std::collections::HashMap;

use crate::tree::{Document, ElementData, NodeId, flags};

/// The most custom states of one element, and the most bytes of the texts
/// (states, message, ARIA values) of one element and of all elements of an
/// arena. More are dropped with a warning.
const MAX_STATES: usize = 4096;
const MAX_BYTES: usize = 1 << 20;
const MAX_ARENA_BYTES: usize = 64 << 20;
/// The bytes of the entry of a text beside its characters.
const ENTRY_BYTES: usize = 32;

/// The internals of the elements of an arena, with the sum of their bytes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Internals {
    map: HashMap<NodeId, ElementInternals>,
    bytes: usize,
}

/// The internals of one element.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ElementInternals {
    /// HTML "attached internals": `attachInternals()` ran.
    pub attached: bool,
    /// The custom state set, in the order of insertion.
    pub states: Vec<String>,
    /// The validity flags: bit `i` is the member `i` of `ValidityStateFlags`
    /// (`valueMissing` is 0, `customError` is 9).
    pub validity: u16,
    /// The validation message.
    pub message: String,
    /// The ARIA values that were set, by the name of the member.
    pub aria: Vec<(&'static str, String)>,
}

impl ElementInternals {
    fn bytes(&self) -> usize {
        let states: usize = self.states.iter().map(|s| s.len() + ENTRY_BYTES).sum();
        let aria: usize = self.aria.iter().map(|(_, v)| v.len() + ENTRY_BYTES).sum();
        states + aria + self.message.len()
    }
}

impl ElementData {
    /// True for a form-associated custom element.
    /// <https://html.spec.whatwg.org/multipage/custom-elements.html#form-associated-custom-element>
    #[inline]
    pub fn is_form_associated(&self) -> bool {
        self.flags & flags::FORM_ASSOCIATED != 0
    }

    /// Makes the element a form-associated custom element, or not.
    pub fn set_form_associated(&mut self, on: bool) {
        if on {
            self.flags |= flags::FORM_ASSOCIATED;
        } else {
            self.flags &= !flags::FORM_ASSOCIATED;
        }
    }
}

impl Document {
    /// Makes `element` a form-associated custom element, or not (before the
    /// constructor of its upgrade runs, and when that fails).
    pub fn set_form_associated(&mut self, element: NodeId, on: bool) {
        if let Some(e) = self.element_mut(element)
            && e.is_form_associated() != on
        {
            e.set_form_associated(on);
            self.internals_changed(element);
        }
    }

    /// The internals of `element`, if they hold something.
    pub fn internals(&self, element: NodeId) -> Option<&ElementInternals> {
        self.internals.as_ref()?.map.get(&element)
    }

    /// True if `element` has the custom state `state`.
    pub fn has_custom_state(&self, element: NodeId, state: &str) -> bool {
        self.internals(element)
            .is_some_and(|i| i.states.iter().any(|s| s == state))
    }

    /// Changes the internals of `element` with `change`. False, without a
    /// change, if they would become too large. `styles` tells that selectors
    /// can match differently afterwards.
    pub fn change_internals(
        &mut self,
        element: NodeId,
        styles: bool,
        change: impl FnOnce(&mut ElementInternals),
    ) -> bool {
        // In place: a clone of 4,096 states per change would be quadratic.
        // A change that is too large only appends states and replaces the
        // message and the ARIA values, so the undo keeps the length of the
        // states and copies the two small ones.
        let all = self.internals.get_or_insert_default();
        let arena_before = all.bytes;
        let existed = all.map.contains_key(&element);
        let entry = all.map.entry(element).or_default();
        let before = entry.bytes();
        let (states, message, aria) = (
            entry.states.len(),
            entry.message.clone(),
            entry.aria.clone(),
        );
        change(entry);
        let bytes = entry.bytes();
        // A change that frees something always succeeds.
        let too_large = entry.states.len() > MAX_STATES
            || bytes > MAX_BYTES
            || arena_before - before + bytes > MAX_ARENA_BYTES;
        if bytes > before && too_large {
            log::warn!("the internals of a custom element are too large: a change is dropped");
            entry.states.truncate(states);
            (entry.message, entry.aria) = (message, aria);
            if !existed {
                all.map.remove(&element);
            }
            return false;
        }
        all.bytes = arena_before - before + bytes;
        if styles {
            self.internals_changed(element);
        }
        true
    }

    /// The bytes of the texts of all internals of the arena.
    fn internals_bytes(&self) -> usize {
        self.internals.as_ref().map_or(0, |all| all.bytes)
    }

    fn insert_internals(&mut self, element: NodeId, internals: ElementInternals) {
        let all = self.internals.get_or_insert_default();
        all.bytes += internals.bytes();
        if let Some(old) = all.map.insert(element, internals) {
            all.bytes -= old.bytes();
        }
    }

    /// Gives a node the internals that it had in another arena; without their
    /// texts, if this arena has too many.
    pub(crate) fn set_internals(&mut self, element: NodeId, mut internals: ElementInternals) {
        if self.internals_bytes() + internals.bytes() > MAX_ARENA_BYTES {
            log::warn!("the internals of a document are too large: a moved element loses its own");
            internals.states = Vec::new();
            internals.aria = Vec::new();
            internals.message = String::new();
        }
        self.insert_internals(element, internals);
    }

    /// Takes the internals of an element that leaves the arena.
    pub(crate) fn take_internals(&mut self, element: NodeId) -> Option<ElementInternals> {
        let all = self.internals.as_mut()?;
        let internals = all.map.remove(&element)?;
        all.bytes -= internals.bytes();
        Some(internals)
    }

    fn internals_changed(&mut self, element: NodeId) {
        if self.is_connected(element) {
            self.generation += 1;
            self.defined_changed.note(element);
        }
    }
}

#[cfg(test)]
mod tests {
    use html5ever::{LocalName, QualName, ns};

    use super::*;
    use crate::NodeData;

    #[test]
    fn internals_restyle_and_have_a_limit() {
        let mut doc = Document::new();
        let name = QualName::new(None, ns!(html), LocalName::from("x-a"));
        let data = ElementData::new(name, Vec::new());
        let x = doc.create_node(NodeData::Element(data)).unwrap();
        assert!(doc.change_internals(x, true, |i| i.states.push("a".to_owned())));
        assert!(doc.has_custom_state(x, "a") && !doc.has_custom_state(x, "b"));
        assert!(doc.take_defined_changed().is_empty(), "it is not connected");
        doc.append_child(NodeId::DOCUMENT, x).unwrap();
        doc.set_form_associated(x, true);
        assert_eq!(doc.take_defined_changed().nodes(), Some(&[x][..]));
        assert!(!doc.change_internals(x, true, |i| i.message = "x".repeat(MAX_BYTES + 1)));
        assert_eq!(doc.internals(x).unwrap().message, "");
    }

    /// The texts of all elements of an arena have one limit, also for the
    /// elements that arrive from another arena.
    #[test]
    fn an_arena_has_a_limit() {
        let mut doc = Document::new();
        let big = "x".repeat(MAX_BYTES - 100);
        let count = MAX_ARENA_BYTES / big.len();
        let mut elements = Vec::new();
        for _ in 0..=count {
            let name = QualName::new(None, ns!(html), LocalName::from("x-a"));
            let data = ElementData::new(name, Vec::new());
            elements.push(doc.create_node(NodeData::Element(data)).unwrap());
        }
        let (&last, others) = elements.split_last().unwrap();
        let set = |doc: &mut Document, element, value: &str| {
            let value = value.to_owned();
            doc.change_internals(element, false, |i| i.aria = vec![("ariaLabel", value)])
        };
        for &element in others {
            // Twice: the old value does not count.
            assert!(set(&mut doc, element, &big) && set(&mut doc, element, &big));
        }
        assert!(!set(&mut doc, last, &big));
        assert!(doc.internals(last).is_none());
        let first = others[0];
        let moved = doc.take_internals(first).unwrap();
        assert!(set(&mut doc, last, &big));
        doc.set_internals(first, moved);
        assert_eq!(doc.internals(first).unwrap().aria, vec![]);
        assert!(set(&mut doc, last, "a") && set(&mut doc, first, &big));
    }
}
