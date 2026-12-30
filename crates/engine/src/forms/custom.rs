//! Form-associated custom elements in forms (HTML §4.13.7.3,
//! <https://html.spec.whatwg.org/multipage/custom-elements.html#form-associated-custom-elements>;
//! the ADR 0035 amendment): their submission values, their entries in the entry list, and
//! their part of constraint validation. The validity flags and the message
//! are in the DOM (`swb_dom::ElementInternals`).

use std::collections::HashMap;
use std::rc::Rc;

use swb_dom::{Document, NodeId};
use swb_web::{FormDataEntry, SubmissionValue};

use super::encode::Entry;
use super::entry_of;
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

impl CustomControls {
    /// Forgets the elements that left the arena `dom`.
    pub(super) fn drop_gone(&mut self, dom: &Document) {
        self.owners.retain(|node, _| dom.has(*node));
        let gone = |node: &&NodeId| !dom.has(**node);
        let gone: Vec<NodeId> = self.values.map.keys().filter(gone).copied().collect();
        if !gone.is_empty() {
            let values = Rc::make_mut(&mut self.values);
            for node in gone {
                values.remove(node);
            }
        }
    }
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
                    let entry = FormDataEntry {
                        name: name.to_owned(),
                        value: value.clone(),
                    };
                    entries.push(entry_of(entry));
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use swb_dom::{ElementData, LocalName, NodeData, QualName, ns};
    use swb_web::{FormDataEntry, FormDataValue};

    use super::*;

    fn text(length: usize) -> SubmissionValue {
        SubmissionValue::Value(FormDataValue::Text("x".repeat(length)))
    }

    /// The entry list of a form has the submission values of its custom elements in tree
    /// order: a string or a file under the name of the element, the entries of a `FormData` as
    /// they are; no entry without a name or a value, for a disabled element or for an element
    /// of another form.
    #[test]
    fn the_entry_list_has_the_values_of_custom_elements() {
        use crate::forms::{FormContext, Submitter, form_entries};

        let html = "<form id=f><x-a id=a name=a></x-a><input name=z value=1>\
            <fieldset id=fs><x-a id=b name=b></x-a></fieldset><x-a id=c></x-a>\
            <x-a id=d name=d></x-a></form><form id=g><x-a id=e name=e></x-a></form>\
            <x-a id=o form=f name=o></x-a>";
        let mut doc = swb_dom::parse_html(html);
        let id = |doc: &Document, id: &str| doc.element_by_id(id).unwrap();
        for name in ["a", "b", "c", "d", "e", "o"] {
            let node = id(&doc, name);
            doc.set_form_associated(node, true);
        }
        let mut forms = Forms::new(&doc);
        let value = |text: &str| Some(SubmissionValue::Value(FormDataValue::Text(text.to_owned())));
        let list = SubmissionValue::Entries(vec![
            FormDataEntry {
                name: "p".to_owned(),
                value: FormDataValue::Text("1".to_owned()),
            },
            FormDataEntry {
                name: "q".to_owned(),
                value: FormDataValue::Text("2".to_owned()),
            },
        ]);
        for (name, value) in [("a", value("A")), ("b", value("B")), ("c", value("C"))] {
            assert!(forms.set_custom_value(&doc, id(&doc, name), value));
        }
        assert!(forms.set_custom_value(&doc, id(&doc, "d"), Some(list)));
        assert!(forms.set_custom_value(&doc, id(&doc, "e"), value("E")));
        assert!(forms.set_custom_value(&doc, id(&doc, "o"), value("O")));
        let url = swb_net::Url::parse("https://example.test/").unwrap();
        let entries = |forms: &Forms, doc: &Document| {
            let cx = FormContext {
                doc,
                forms,
                base_url: &url,
                document_url: &url,
                encoding: encoding_rs::UTF_8,
            };
            let form = id(doc, "f");
            let list = form_entries(&cx, form, Submitter::Form);
            let text = |e: &Entry| match &e.value {
                super::super::encode::EntryValue::Text(t) => t.clone(),
                other @ super::super::encode::EntryValue::File { .. } => format!("{other:?}"),
            };
            list.iter()
                .map(|e| format!("{}={}", e.name, text(e)))
                .collect::<Vec<_>>()
                .join("&")
        };
        assert_eq!(entries(&forms, &doc), "a=A&z=1&b=B&p=1&q=2&o=O");
        // A disabled fieldset leaves the element out.
        doc.set_attr(id(&doc, "fs"), "disabled", "").unwrap();
        let forms = Forms::rebuild(&forms, &doc, &crate::forms::Seeds::default());
        assert_eq!(entries(&forms, &doc), "a=A&z=1&p=1&q=2&o=O");
        // The state of a custom element that fails validation.
        let a = id(&doc, "a");
        assert!(!custom_is_invalid(&doc, a));
        assert!(doc.change_internals(a, true, |i| i.validity = 1));
        assert!(custom_is_invalid(&doc, a));
        assert!(forms.is_invalid_custom(&doc, a, id(&doc, "f")));
        assert!(!forms.is_invalid_custom(&doc, a, id(&doc, "g")));
        doc.set_attr(a, "readonly", "").unwrap();
        assert!(!custom_is_invalid(&doc, a));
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
