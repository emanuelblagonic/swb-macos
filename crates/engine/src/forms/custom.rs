//! Form-associated custom elements in forms (HTML §4.13.7.3,
//! <https://html.spec.whatwg.org/multipage/custom-elements.html#form-associated-custom-elements>;
//! ADR 0073): their submission values, their entries in the entry list, and
//! their part of constraint validation. The validity flags and the message
//! are in the DOM (`swb_dom::ElementInternals`).

use std::collections::HashMap;
use std::rc::Rc;

use swb_dom::{Document, NodeId};
use swb_web::SubmissionValue;

use super::encode::{Entry, EntryValue};
use super::submit::entry_of;
use super::{Forms, current_owner, in_datalist};

/// The most bytes of the submission values of a document. At the limit, the
/// elements outside the document lose theirs first.
const MAX_VALUE_BYTES: usize = 64 << 20;

/// The form-associated custom elements of a document.
#[derive(Debug, Default)]
pub(super) struct CustomControls {
    /// The connected ones with their form owners.
    pub(super) owners: HashMap<NodeId, Option<NodeId>>,
    values: Rc<Values>,
}

/// The submission values with the sum of their bytes.
#[derive(Clone, Debug, Default)]
struct Values {
    map: HashMap<NodeId, SubmissionValue>,
    bytes: usize,
}

impl Values {
    fn remove(&mut self, node: NodeId) -> Option<SubmissionValue> {
        let value = self.map.remove(&node)?;
        self.bytes -= value.bytes();
        Some(value)
    }

    fn insert(&mut self, node: NodeId, value: SubmissionValue) {
        self.remove(node);
        self.bytes += value.bytes();
        self.map.insert(node, value);
    }

    /// Frees the values of the elements outside the document.
    fn drop_disconnected(&mut self, doc: &Document) {
        self.map.retain(|&node, _| doc.is_connected(node));
        self.bytes = self.map.values().map(SubmissionValue::bytes).sum();
    }
}

/// True if `node` is barred from constraint validation (disabled,
/// `readonly`, or in a `datalist`).
fn is_barred(doc: &Document, node: NodeId) -> bool {
    swb_style::is_actually_disabled(doc, node)
        || doc.element(node).is_some_and(|e| e.has_attr("readonly"))
        || in_datalist(doc, node)
}

/// The validity flags of a form-associated custom element and whether it is
/// a candidate for constraint validation; `None` for another element.
pub(crate) fn custom_validity(doc: &Document, node: NodeId) -> Option<(u16, bool)> {
    doc.element(node).filter(|e| e.is_form_associated())?;
    let flags = doc.internals(node).map_or(0, |i| i.validity);
    Some((flags, !is_barred(doc, node)))
}

/// True for a form-associated custom element that fails validation.
pub(crate) fn custom_is_invalid(doc: &Document, node: NodeId) -> bool {
    custom_validity(doc, node).is_some_and(|(flags, candidate)| flags != 0 && candidate)
}

impl Forms {
    /// Notes the form-associated custom element `node` of the document.
    pub(super) fn add_custom(&mut self, doc: &Document, node: NodeId) {
        self.custom.owners.insert(node, current_owner(doc, node));
    }

    /// Takes the submission values of the states before a rebuild.
    pub(super) fn take_custom_values(&mut self, old: &Forms) {
        self.custom.values = Rc::clone(&old.custom.values);
    }

    /// `setFormValue(value)` of `node`; false if the values are too large
    /// (`node` has none then). The states of the controls need not be those
    /// of `doc` now: a rebuild keeps the values.
    pub(crate) fn set_custom_value(
        &mut self,
        doc: &Document,
        node: NodeId,
        value: Option<SubmissionValue>,
    ) -> bool {
        self.take_custom_value(node);
        let Some(value) = value else {
            return true;
        };
        let values = Rc::make_mut(&mut self.custom.values);
        let bytes = value.bytes();
        if values.bytes + bytes > MAX_VALUE_BYTES {
            values.drop_disconnected(doc);
        }
        if values.bytes + bytes > MAX_VALUE_BYTES {
            return false;
        }
        values.insert(node, value);
        true
    }

    /// Takes the submission value of `node`, which leaves the arena.
    pub(crate) fn take_custom_value(&mut self, node: NodeId) -> Option<SubmissionValue> {
        if !self.custom.values.map.contains_key(&node) {
            return None;
        }
        Rc::make_mut(&mut self.custom.values).remove(node)
    }

    /// Takes the submission values of the elements below `root` (inclusive),
    /// which leave the arena with their shadow trees.
    pub(crate) fn take_custom_values_below(
        &mut self,
        doc: &Document,
        root: NodeId,
    ) -> Vec<(NodeId, SubmissionValue)> {
        if self.custom.values.map.is_empty() {
            return Vec::new();
        }
        let below = doc.shadow_including_descendants(root);
        below
            .filter_map(|n| Some((n, self.take_custom_value(n)?)))
            .collect()
    }

    /// The invalid form-associated custom elements, of `form` if it is given.
    pub(super) fn is_invalid_custom(&self, doc: &Document, node: NodeId, form: NodeId) -> bool {
        self.custom.owners.get(&node) == Some(&Some(form)) && custom_is_invalid(doc, node)
    }

    /// Adds the entries of the custom element `node` for `form`: those of a
    /// `FormData` as they are, another value under the element's `name`.
    pub(super) fn custom_entries(
        &self,
        doc: &Document,
        node: NodeId,
        form: NodeId,
        entries: &mut Vec<Entry>,
    ) {
        if self.custom.owners.get(&node) != Some(&Some(form))
            || swb_style::is_actually_disabled(doc, node)
            || in_datalist(doc, node)
        {
            return;
        }
        match self.custom.values.map.get(&node) {
            Some(SubmissionValue::Entries(list)) => {
                entries.extend(list.iter().cloned().map(entry_of));
            }
            Some(SubmissionValue::Value(value)) => {
                let name = doc.element(node).and_then(|e| e.attr("name"));
                if let Some(name) = name.filter(|name| !name.is_empty()) {
                    entries.push(Entry {
                        name: name.to_owned(),
                        value: EntryValue::from(value.clone()),
                    });
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use swb_dom::{ElementData, LocalName, NodeData, QualName, ns};
    use swb_web::FormDataValue;

    use super::*;

    fn text(length: usize) -> SubmissionValue {
        SubmissionValue::Value(FormDataValue::Text("x".repeat(length)))
    }

    /// The bytes of the values are a running total, and the values of the
    /// elements outside the document go when the total is at its limit.
    #[test]
    fn submission_values_have_a_total() {
        let mut doc = Document::new();
        let mut nodes = Vec::new();
        for _ in 0..4 {
            let name = QualName::new(None, ns!(html), LocalName::from("x-a"));
            let element = NodeData::Element(ElementData::new(name, Vec::new()));
            nodes.push(doc.create_node(element).unwrap());
        }
        let &[a, b, c, d] = &*nodes else {
            panic!("four nodes");
        };
        doc.append_child(NodeId::DOCUMENT, a).unwrap();
        let mut forms = Forms::default();
        let part = MAX_VALUE_BYTES / 2;
        assert!(forms.set_custom_value(&doc, a, Some(text(10))));
        assert!(forms.set_custom_value(&doc, a, Some(text(part))));
        assert_eq!(forms.custom.values.bytes, part);
        assert!(forms.set_custom_value(&doc, b, Some(text(part))));
        assert_eq!(forms.custom.values.bytes, 2 * part);
        // `b` is not in the document.
        assert!(forms.set_custom_value(&doc, c, Some(text(part))));
        assert_eq!(forms.custom.values.bytes, 2 * part);
        assert_eq!(forms.take_custom_value(b), None);
        // Too large even without the others.
        assert!(!forms.set_custom_value(&doc, d, Some(text(part + 1))));
        assert_eq!(forms.custom.values.bytes, part);
        assert_eq!(forms.take_custom_value(a), Some(text(part)));
        assert!(forms.set_custom_value(&doc, a, None));
        assert_eq!(forms.custom.values.bytes, 0);
        assert!(forms.custom.values.map.is_empty());
    }
}
