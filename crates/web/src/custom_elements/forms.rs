//! Form-associated custom elements (HTML §4.13.7.3,
//! <https://html.spec.whatwg.org/multipage/custom-elements.html#form-associated-custom-elements>;
//! ADR 0173): `formAssociatedCallback`, `formDisabledCallback` and
//! `formResetCallback`.
//!
//! The mutation sink keeps the form owner and the disabled state that each
//! element last had ([`FormElements`]) and computes them again after a
//! change of the tree or of an attribute that can change them (`form`,
//! `disabled`, `id`), only for the elements that the change can concern: a
//! page can have ten thousands of them. The callbacks tell the differences, in Chromium's
//! order (measured in 159): before `connectedCallback` and
//! `disconnectedCallback`, after `attributeChangedCallback`, and the form
//! before the disabled state.

use std::collections::hash_map::{DefaultHasher, Entry};
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

use swb_dom::{CustomElementState, Document, NodeId, QualName, ns};
use swb_js::{Runtime, VmResult};

use super::Callback;
use super::reactions::{self, Args, Reactions};
use crate::state::{DocKey, Place, dom, state};

/// What the callbacks of an element last told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Known {
    owner: Option<NodeId>,
    disabled: bool,
}

/// The form-associated custom elements of one document.
///
/// The element data tell which elements these are ([`is_control`]), so that
/// an insertion or a removal looks only at its own nodes. The tables have the
/// two things that they do not tell; an element that left the document and
/// has no form and is not disabled is in neither.
#[derive(Debug, Default)]
struct DocumentForms {
    /// What the callbacks last told, except "no form, not disabled".
    told: HashMap<NodeId, Known>,
    /// The connected elements with a `form` attribute by the hash of its
    /// value: the ones that an element with that id can concern. Two values
    /// with one hash cost a comparison and change nothing.
    named: HashMap<u64, BTreeSet<NodeId>>,
    /// The hash under which `named` has an element.
    names: HashMap<NodeId, u64>,
}

/// The form-associated custom elements of the documents that have (or had)
/// one.
#[derive(Debug, Default)]
pub(super) struct FormElements {
    documents: HashMap<DocKey, DocumentForms>,
}

/// True for an upgraded form-associated custom element.
fn is_control(doc: &Document, node: NodeId) -> bool {
    doc.element(node).is_some_and(|e| {
        e.is_form_associated() && e.custom_element_state() == CustomElementState::Custom
    })
}

fn hash(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl DocumentForms {
    /// Follows the `form` attribute of `node` and whether it is connected.
    fn index(&mut self, doc: &Document, node: NodeId) {
        let value = doc.element(node).and_then(|e| e.attr("form"));
        let name = value.filter(|_| doc.is_connected(node)).map(hash);
        self.set_name(node, name);
    }

    fn set_name(&mut self, node: NodeId, name: Option<u64>) {
        let before = match name {
            Some(name) => self.names.insert(node, name),
            None => self.names.remove(&node),
        };
        if before == name {
            return;
        }
        if let Some(before) = before
            && let Entry::Occupied(mut entry) = self.named.entry(before)
        {
            entry.get_mut().remove(&node);
            if entry.get().is_empty() {
                entry.remove();
            }
        }
        if let Some(name) = name {
            self.named.entry(name).or_default().insert(node);
        }
    }

    /// The elements whose `form` attribute is `id`, in the order of their
    /// creation.
    fn named(&self, id: &str) -> impl Iterator<Item = NodeId> {
        let nodes = (!self.named.is_empty()).then(|| self.named.get(&hash(id)));
        nodes.flatten().into_iter().flatten().copied()
    }
}

impl FormElements {
    /// Elements went to another arena; their owners did not come along
    /// unless they moved too.
    pub(super) fn rekey(&mut self, from: DocKey, to: DocKey, pairs: &[(NodeId, NodeId)]) {
        let Some(old) = self.documents.get_mut(&from) else {
            return;
        };
        let mut moved: Vec<(NodeId, Known)> = Vec::new();
        if !old.told.is_empty() || !old.names.is_empty() {
            let index: HashMap<NodeId, NodeId> = pairs.iter().copied().collect();
            for &(before, after) in pairs {
                old.set_name(before, None);
                if let Some(mut known) = old.told.remove(&before) {
                    known.owner = known.owner.and_then(|form| index.get(&form).copied());
                    moved.push((after, known));
                }
            }
        }
        // Also without a moved control in the tables: they can be inserted.
        self.documents.entry(to).or_default().told.extend(moved);
    }
}

impl Reactions {
    /// The callbacks of the elements below the nodes that came or went, and
    /// of the elements whose `form` attribute names an element that came or
    /// went.
    pub(super) fn form_children(
        &mut self,
        key: DocKey,
        doc: &Document,
        added: &[NodeId],
        removed: &[NodeId],
    ) -> bool {
        let Some(forms) = self.forms.documents.get_mut(&key) else {
            return false;
        };
        let mut nodes = Vec::new();
        // One look for each id: an insertion can have thousands with the same.
        let mut ids = BTreeSet::new();
        let mut visited = 0;
        for &root in removed.iter().chain(added) {
            for node in doc.shadow_including_descendants(root) {
                visited += 1;
                if is_control(doc, node) {
                    forms.index(doc, node);
                    nodes.push(node);
                }
                if let Some(id) = doc.element(node).and_then(|e| e.attr("id")) {
                    ids.insert(id);
                }
            }
        }
        let mut others: Vec<NodeId> = ids.iter().flat_map(|id| forms.named(id)).collect();
        self.work += visited + nodes.len() + others.len();
        others.sort_unstable();
        others.dedup();
        nodes.append(&mut others);
        self.update_forms(key, doc, &nodes)
    }

    /// The callbacks of a change of the attribute `name` of `element`.
    pub(super) fn form_attribute(
        &mut self,
        key: DocKey,
        doc: &Document,
        element: NodeId,
        name: &QualName,
        old_value: Option<&str>,
    ) -> bool {
        if name.ns != ns!() || !matches!(&*name.local, "disabled" | "form" | "id") {
            return false;
        }
        let Some(forms) = self.forms.documents.get_mut(&key) else {
            return false;
        };
        let Some(data) = doc.element(element) else {
            return false;
        };
        let mut nodes: Vec<NodeId> = match &*name.local {
            "id" => {
                let ids = old_value.into_iter().chain(data.attr("id"));
                ids.flat_map(|id| forms.named(id)).collect()
            }
            _ if is_control(doc, element) => {
                forms.index(doc, element);
                vec![element]
            }
            "disabled" if &**data.local_name() == "fieldset" => {
                let below = doc.descendants(element);
                below
                    .inspect(|_| self.work += 1)
                    .filter(|&n| is_control(doc, n))
                    .collect()
            }
            _ => return false,
        };
        // The callbacks of several elements come in the order of their
        // creation.
        nodes.sort_unstable();
        nodes.dedup();
        self.work += nodes.len();
        self.update_forms(key, doc, &nodes)
    }

    /// Computes the owners and the disabled states of `nodes` and enqueues
    /// the callbacks of the changes.
    fn update_forms(&mut self, key: DocKey, doc: &Document, nodes: &[NodeId]) -> bool {
        let mut attention = false;
        for &node in nodes {
            let now = Known {
                owner: crate::html::form_owner(doc, node),
                disabled: swb_style::is_actually_disabled(doc, node),
            };
            let Some(forms) = self.forms.documents.get_mut(&key) else {
                break;
            };
            let before = if now == Known::default() {
                forms.told.remove(&node)
            } else {
                forms.told.insert(node, now)
            };
            let before = before.unwrap_or_default();
            let (_, number) = doc.custom_element_state(node);
            let place = Place::new(key, node);
            if before.owner != now.owner {
                let args = Args::Form(now.owner.map(|form| Place::new(key, form)));
                if let Some(reaction) = self.callback_of(number, Callback::FormAssociated, args) {
                    attention |= self.sink_enqueue(place, reaction);
                }
            }
            if before.disabled != now.disabled {
                let args = Args::Disabled(now.disabled);
                if let Some(reaction) = self.callback_of(number, Callback::FormDisabled, args) {
                    attention |= self.sink_enqueue(place, reaction);
                }
            }
        }
        attention
    }
}

/// "Upgrade an element" step 10 for the element at `place`, whose
/// constructor returned: a form-associated custom element learns its form
/// and whether it is disabled.
pub(super) fn upgraded(rt: &mut Runtime, place: Place) -> VmResult<()> {
    let doc = dom(rt)?;
    if !doc
        .element(place.node)
        .is_some_and(swb_dom::ElementData::is_form_associated)
    {
        return Ok(());
    }
    let attention = {
        let mut reactions = state(rt)?.custom.reactions.borrow_mut();
        let documents = &mut reactions.forms.documents;
        documents
            .entry(place.key)
            .or_default()
            .index(doc, place.node);
        reactions.update_forms(place.key, doc, &[place.node])
    };
    reactions::after_sink(rt, attention)
}

/// The reset algorithm of `form` for its form-associated custom elements:
/// `formResetCallback`, in tree order.
pub(crate) fn reset(rt: &mut Runtime, form: NodeId) -> VmResult<()> {
    if !super::any_definitions(rt) {
        return Ok(());
    }
    let key = crate::state::document_key(rt)?;
    let doc = dom(rt)?;
    let elements: Vec<NodeId> = doc
        .shadow_including_descendants(doc.shadow_including_root(form))
        .filter(|&n| {
            doc.element(n)
                .is_some_and(swb_dom::ElementData::is_form_associated)
                && crate::html::form_owner(doc, n) == Some(form)
        })
        .collect();
    reactions::push_queue(rt);
    for node in elements {
        let (_, number) = dom(rt)?.custom_element_state(node);
        if number != 0 {
            let place = Place { key, node };
            super::upgrade::enqueue_callback(rt, place, number, Callback::FormReset, Args::None)?;
        }
    }
    reactions::pop_and_invoke(rt)
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use swb_dom::{ElementData, LocalName, NodeData};

    use super::super::sink::DefInfo;
    use super::*;

    const KEY: DocKey = 0;

    fn element(doc: &mut Document, name: &str) -> NodeId {
        let name = QualName::new(None, ns!(html), LocalName::from(name));
        let data = ElementData::new(name, Vec::new());
        doc.create_node(NodeData::Element(data)).unwrap()
    }

    /// An upgraded form-associated element with the definition 1.
    fn control(doc: &mut Document) -> NodeId {
        let node = element(doc, "x-a");
        doc.set_form_associated(node, true);
        doc.set_custom_element_state(node, CustomElementState::Custom, Some(1));
        node
    }

    fn setup() -> (Document, Reactions) {
        let mut reactions = Reactions::default();
        let info = DefInfo {
            callbacks: u16::MAX,
            observed: Rc::default(),
        };
        reactions.add_definition(KEY, LocalName::from("x-a"), None, 1, info);
        reactions.forms.documents.entry(KEY).or_default();
        reactions.push();
        (Document::new(), reactions)
    }

    /// Inserts `node` as the last child of `parent`.
    fn insert(doc: &mut Document, r: &mut Reactions, parent: NodeId, node: NodeId) {
        doc.append_child(parent, node).unwrap();
        r.form_children(KEY, doc, &[node], &[]);
    }

    fn remove(doc: &mut Document, r: &mut Reactions, node: NodeId) {
        doc.remove(node);
        r.form_children(KEY, doc, &[], &[node]);
    }

    fn set(doc: &mut Document, r: &mut Reactions, node: NodeId, name: &str, value: &str) {
        let old = doc
            .element(node)
            .and_then(|e| e.attr(name))
            .map(str::to_owned);
        doc.set_attr(node, name, value).unwrap();
        let name = QualName::new(None, ns!(), LocalName::from(name));
        r.form_attribute(KEY, doc, node, &name, old.as_deref());
    }

    fn told(r: &Reactions, node: NodeId) -> Known {
        let forms = r.forms.documents.get(&KEY).unwrap();
        forms.told.get(&node).copied().unwrap_or_default()
    }

    /// The work of an insertion does not grow with the number of the
    /// elements, and the removed ones leave the tables.
    #[test]
    fn many_controls_are_linear() {
        let (mut doc, mut r) = setup();
        let form = element(&mut doc, "form");
        insert(&mut doc, &mut r, NodeId::DOCUMENT, form);
        set(&mut doc, &mut r, form, "id", "f");
        r.work = 0;
        let mut controls = Vec::new();
        for i in 0..5000 {
            let node = control(&mut doc);
            if i % 2 == 0 {
                set(&mut doc, &mut r, node, "form", "f");
            }
            insert(&mut doc, &mut r, form, node);
            controls.push(node);
        }
        assert!(r.work <= 5 * controls.len(), "{}", r.work);
        assert!(controls.iter().all(|&n| told(&r, n).owner == Some(form)));
        // An insertion, an id and a fieldset that concern none of them.
        r.work = 0;
        let other = element(&mut doc, "fieldset");
        insert(&mut doc, &mut r, form, other);
        set(&mut doc, &mut r, other, "id", "g");
        set(&mut doc, &mut r, other, "disabled", "");
        assert!(r.work <= 5, "{}", r.work);
        for &node in &controls {
            remove(&mut doc, &mut r, node);
        }
        let forms = r.forms.documents.get(&KEY).unwrap();
        assert!(forms.told.is_empty() && forms.named.is_empty() && forms.names.is_empty());
    }

    /// The elements with a `form` attribute follow the element with that
    /// id: when it comes and goes, and when an id changes.
    #[test]
    fn the_form_attribute_follows_the_id() {
        let (mut doc, mut r) = setup();
        let root = element(&mut doc, "div");
        insert(&mut doc, &mut r, NodeId::DOCUMENT, root);
        let node = control(&mut doc);
        set(&mut doc, &mut r, node, "form", "f");
        insert(&mut doc, &mut r, root, node);
        assert_eq!(told(&r, node).owner, None);
        let form = element(&mut doc, "form");
        set(&mut doc, &mut r, form, "id", "f");
        insert(&mut doc, &mut r, root, form);
        assert_eq!(told(&r, node).owner, Some(form));
        set(&mut doc, &mut r, form, "id", "g");
        assert_eq!(told(&r, node).owner, None);
        set(&mut doc, &mut r, node, "form", "g");
        assert_eq!(told(&r, node).owner, Some(form));
        remove(&mut doc, &mut r, form);
        assert_eq!(told(&r, node).owner, None);
        // Inserted again, with the element that was outside the document.
        remove(&mut doc, &mut r, node);
        insert(&mut doc, &mut r, root, form);
        insert(&mut doc, &mut r, root, node);
        assert_eq!(told(&r, node).owner, Some(form));
    }

    /// Many elements with one id in one insertion look for its controls once.
    #[test]
    fn the_same_id_many_times_is_one_look() {
        let (mut doc, mut r) = setup();
        let root = element(&mut doc, "div");
        insert(&mut doc, &mut r, NodeId::DOCUMENT, root);
        for _ in 0..300 {
            let node = control(&mut doc);
            set(&mut doc, &mut r, node, "form", "f");
            insert(&mut doc, &mut r, root, node);
        }
        let many = element(&mut doc, "div");
        for _ in 0..300 {
            let node = element(&mut doc, "p");
            set(&mut doc, &mut r, node, "id", "f");
            doc.append_child(many, node).unwrap();
        }
        r.work = 0;
        insert(&mut doc, &mut r, root, many);
        assert!(r.work < 2000, "{}", r.work);
    }

    /// The disabled state follows the fieldsets around the element.
    #[test]
    fn a_fieldset_disables_its_controls() {
        let (mut doc, mut r) = setup();
        let fieldset = element(&mut doc, "fieldset");
        insert(&mut doc, &mut r, NodeId::DOCUMENT, fieldset);
        let (inside, outside) = (control(&mut doc), control(&mut doc));
        insert(&mut doc, &mut r, fieldset, inside);
        set(&mut doc, &mut r, fieldset, "disabled", "");
        assert!(told(&r, inside).disabled && !told(&r, outside).disabled);
        remove(&mut doc, &mut r, inside);
        assert!(!told(&r, inside).disabled);
        // Another arena: the tables of the old one lose the element.
        insert(&mut doc, &mut r, fieldset, inside);
        r.rekey(KEY, 7, &[(inside, outside)]);
        assert!(r.forms.documents.get(&KEY).unwrap().told.is_empty());
        let there = r.forms.documents.get(&7).unwrap();
        assert!(there.told.get(&outside).is_some_and(|k| k.disabled));
    }
}
