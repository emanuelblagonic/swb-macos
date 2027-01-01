//! The DOM element handle that selectors match against, the dynamic
//! element states (hover, focus, ...), the disabled state of form
//! controls, and `querySelectorAll` (the queries of scripts are in
//! `query.rs`).
//!
//! [`DomElement`] implements [`swb_css::Element`] for elements of a
//! [`swb_dom::Document`]. Form-control pseudo-classes come from attributes,
//! except the states in [`CONTROL_STATES`], which the page passes in
//! [`ElementStates::controls`] for the controls whose state it knows.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use swb_css::{CaseSensitivity, ClassHash, ClassName, Element, ElementState};
use swb_dom::{Document, ElementData, NodeData, NodeId, local_name};

/// The form-control states that depend on the current state of a control
/// (its checkedness, its value) and not only on its attributes: `:checked`,
/// `:placeholder-shown`, `:valid`, `:invalid`, `:user-valid`,
/// `:user-invalid` and `:indeterminate` (which only the `indeterminate`
/// property of a checkbox sets).
pub const CONTROL_STATES: ElementState = ElementState::CHECKED
    .union(ElementState::INDETERMINATE)
    .union(ElementState::PLACEHOLDER_SHOWN)
    .union(ElementState::VALID)
    .union(ElementState::INVALID)
    .union(ElementState::USER_VALID)
    .union(ElementState::USER_INVALID);

/// The state of a document that styles depend on and that is not in its
/// DOM: which elements are hovered, active, focused, or the target of the
/// URL fragment; the current state of form controls; the selected sources
/// of images.
///
/// `:hover` and `:active` also match the ancestors of the node. Links
/// never match `:visited` (swb keeps no history for styling).
#[derive(Default, Clone, Debug)]
pub struct ElementStates {
    /// The element under the pointer.
    pub hover: Option<NodeId>,
    /// The element being activated (mouse button down).
    pub active: Option<NodeId>,
    /// The focused element.
    pub focus: Option<NodeId>,
    /// True if the focused element matches `:focus-visible` (the focus
    /// moved with the keyboard).
    pub focus_visible: bool,
    /// The target of the URL fragment (`:target`).
    pub target: Option<NodeId>,
    /// The [`CONTROL_STATES`] of form controls (and `option` elements),
    /// from their current state. Elements without an entry get these
    /// states from their attributes. Shared, so that a copy is cheap.
    pub controls: Arc<HashMap<NodeId, ElementState>>,
    /// For `<img>` elements in a `<picture>`: the selected `<source>`
    /// element whose `width` and `height` attributes replace the image's
    /// own as presentational hints (HTML's "dimension attribute source").
    /// A change needs a full restyle: [`ElementStates::changes`] does not
    /// report it. Shared, so that a copy is cheap.
    pub dimension_sources: Arc<HashMap<NodeId, NodeId>>,
}

impl ElementStates {
    /// The state flags that differ between `self` and `other`, for
    /// [`crate::Stylist::state_dependencies`].
    pub fn changes(&self, other: &ElementStates) -> ElementState {
        let mut changed = ElementState::empty();
        if self.hover != other.hover {
            changed |= ElementState::HOVER;
        }
        if self.active != other.active {
            changed |= ElementState::ACTIVE;
        }
        if self.focus != other.focus {
            changed |= ElementState::FOCUS | ElementState::FOCUS_WITHIN;
        }
        if self.focus != other.focus || self.focus_visible != other.focus_visible {
            changed |= ElementState::FOCUS_VISIBLE;
        }
        if self.target != other.target {
            changed |= ElementState::TARGET;
        }
        if !Arc::ptr_eq(&self.controls, &other.controls) {
            changed |= control_changes(&self.controls, &other.controls);
        }
        changed
    }
}

/// The control states that differ between two maps. An element with an
/// entry in only one map may change all of [`CONTROL_STATES`].
fn control_changes(
    a: &HashMap<NodeId, ElementState>,
    b: &HashMap<NodeId, ElementState>,
) -> ElementState {
    let mut changed = ElementState::empty();
    for (node, state) in a {
        changed |= match b.get(node) {
            Some(other) => (*state ^ *other) & CONTROL_STATES,
            None => CONTROL_STATES,
        };
    }
    if b.keys().any(|node| !a.contains_key(node)) {
        changed |= CONTROL_STATES;
    }
    changed
}

/// True if the element is a disabled form control, a disabled `fieldset`,
/// `optgroup` or `option`: its `disabled` attribute, or for controls and
/// fieldsets a disabled `fieldset` ancestor (outside that fieldset's first
/// `legend`), or for an `option` a disabled parent `optgroup`. For many
/// elements, [`DisabledElements`] is faster.
/// <https://html.spec.whatwg.org/multipage/semantics-other.html#concept-element-disabled>
pub fn is_actually_disabled(doc: &Document, node: NodeId) -> bool {
    doc.element(node)
        .is_some_and(|e| is_disabled_with(doc, node, e, || in_disabled_fieldset(doc, node)))
}

/// [`is_actually_disabled`] for element `e` (`node`), where
/// `in_disabled_fieldset` tells whether the element is inside a disabled
/// fieldset, outside its first legend.
fn is_disabled_with(
    doc: &Document,
    node: NodeId,
    e: &ElementData,
    in_disabled_fieldset: impl FnOnce() -> bool,
) -> bool {
    if !e.is_html() {
        return false;
    }
    match &**e.local_name() {
        "optgroup" => e.has_attr("disabled"),
        "option" => {
            e.has_attr("disabled")
                || doc.parent(node).is_some_and(|p| {
                    doc.element(p).is_some_and(|e| {
                        e.is_html_named(&local_name!("optgroup")) && e.has_attr("disabled")
                    })
                })
        }
        "button" | "input" | "select" | "textarea" | "fieldset" => {
            e.has_attr("disabled") || in_disabled_fieldset()
        }
        _ if e.is_form_associated() => e.has_attr("disabled") || in_disabled_fieldset(),
        _ => false,
    }
}

/// True if `node` is a descendant of a `fieldset` with a `disabled`
/// attribute and not inside that fieldset's first `legend` child. Only a
/// `legend` child can be the first legend, so the siblings are searched
/// only for those.
fn in_disabled_fieldset(doc: &Document, node: NodeId) -> bool {
    // The child of each ancestor on the path from the node.
    let mut child = node;
    for ancestor in doc.ancestors(node) {
        if is_disabled_fieldset(doc, ancestor) {
            let is_legend = |n: NodeId| doc.is_html_element(n, &local_name!("legend"));
            let first_legend = is_legend(child)
                && std::iter::successors(doc.prev_sibling_element(child), |&n| {
                    doc.prev_sibling_element(n)
                })
                .all(|n| !is_legend(n));
            if !first_legend {
                return true;
            }
        }
        child = ancestor;
    }
    false
}

/// True for a `fieldset` element with a `disabled` attribute.
fn is_disabled_fieldset(doc: &Document, node: NodeId) -> bool {
    doc.element(node)
        .is_some_and(|e| e.is_html_named(&local_name!("fieldset")) && e.has_attr("disabled"))
}

/// The disabled elements of a document ([`is_actually_disabled`] for every
/// element), computed in one pass over the tree.
#[derive(Clone, Debug, Default)]
pub struct DisabledElements {
    /// Indexed by `NodeId::index()`.
    disabled: Vec<bool>,
}

impl DisabledElements {
    /// Computes the disabled elements of `doc`.
    pub fn new(doc: &Document) -> Self {
        // True for the nodes inside a fieldset with a `disabled` attribute
        // and outside that fieldset's first legend.
        let mut in_fieldset = vec![false; doc.len()];
        let mut disabled = vec![false; doc.len()];
        // Parents come before their children in shadow-including tree order.
        for node in doc.shadow_including_descendants(NodeId::DOCUMENT) {
            let Some(e) = doc.element(node) else {
                continue;
            };
            let inside = in_fieldset.get(node.index()).copied().unwrap_or(false);
            if let Some(slot) = disabled.get_mut(node.index()) {
                *slot = is_disabled_with(doc, node, e, || inside);
            }
            let disables = is_disabled_fieldset(doc, node);
            let first_legend = disables
                .then(|| {
                    doc.element_children(node)
                        .find(|&c| doc.is_html_element(c, &local_name!("legend")))
                })
                .flatten();
            for child in doc.children(node) {
                if let Some(slot) = in_fieldset.get_mut(child.index()) {
                    *slot = if disables && Some(child) != first_legend {
                        true
                    } else {
                        inside
                    };
                }
            }
        }
        DisabledElements { disabled }
    }

    /// True if the element is disabled.
    pub fn contains(&self, node: NodeId) -> bool {
        self.disabled.get(node.index()).copied().unwrap_or(false)
    }
}

/// The elements of `doc` that match the selector list `selectors`, in
/// tree order (as `querySelectorAll`), or `None` if the selector list is
/// invalid. Template contents are not searched. Selectors with a
/// pseudo-element match nothing (they select pseudo-elements, not
/// elements).
pub fn query_selector_all(
    doc: &Document,
    selectors: &str,
    states: &ElementStates,
) -> Option<Vec<NodeId>> {
    let list = swb_css::SelectorList::parse_str(selectors).ok()?;
    let states = StateSet::new(doc, states);
    let quirks = match doc.quirks_mode {
        swb_dom::QuirksMode::Quirks => swb_css::QuirksMode::Quirks,
        _ => swb_css::QuirksMode::NoQuirks,
    };
    let mut context = swb_css::MatchingContext::new(quirks);
    let selectors: Vec<_> = list
        .iter()
        .filter(|s| s.pseudo_element().is_none())
        .collect();
    Some(
        doc.descendants(NodeId::DOCUMENT)
            .filter(|&id| {
                DomElement::new(doc, id, &states)
                    .is_some_and(|e| selectors.iter().any(|s| s.matches(&e, &mut context)))
            })
            .collect(),
    )
}

/// Per-document data for matching: the hover, active and focus chains,
/// and the class lists of all elements (split once, because descendant
/// selectors test the classes of ancestors many times).
#[derive(Clone, Debug)]
pub(crate) struct StateSet<'a> {
    doc: &'a Document,
    /// False for the set of one query ([`StateSet::lazy`]): it has no class
    /// lists and computes the disabled state of an element when asked.
    full: bool,
    /// The hovered, active and focused elements and their flat ancestor
    /// elements, sorted (a binary search per element: a chain can be as
    /// deep as the tree).
    hover_chain: Vec<NodeId>,
    active_chain: Vec<NodeId>,
    focus_chain: Vec<NodeId>,
    /// The hosts whose shadow tree holds the focused element: they match
    /// `:focus` (CSS Scoping; measured, ADR 0036 section 8).
    focus_hosts: Vec<NodeId>,
    focus: Option<NodeId>,
    focus_visible: bool,
    target: Option<NodeId>,
    controls: Arc<HashMap<NodeId, ElementState>>,
    dimension_sources: Arc<HashMap<NodeId, NodeId>>,
    disabled: DisabledElements,
    /// The class names of all elements, concatenated.
    classes: Vec<ElementClass<'a>>,
    /// For each node index, its classes in `classes`.
    class_ranges: Vec<ClassRange>,
    /// The classes of the elements that a lazy set was asked for last.
    known_classes: ClassCache,
    /// For each node index, whether the node is in an editing host
    /// (`isContentEditable`); empty if no element has a `contenteditable`
    /// attribute and the document is not in design mode. `None` for a lazy
    /// set, which uses `editable_memo`.
    editable: Option<Vec<bool>>,
    /// The lazy set's answers of [`editing_host_state`] by node index,
    /// allocated at the first `:read-write` or `:read-only` match, so that
    /// a query over a deep tree walks each chain of ancestors once.
    editable_memo: RefCell<Vec<u8>>,
}

/// The classes of an element in the list of a full [`StateSet`].
#[derive(Clone, Copy, Debug, Default)]
struct ClassRange {
    start: u32,
    end: u32,
    /// The union of the [`ClassHash::mask`]s of the classes.
    mask: u128,
}

/// A class of an element.
#[derive(Clone, Copy, Debug)]
struct ElementClass<'a> {
    hash: ClassHash,
    name: &'a str,
}

/// Adds the classes of `data` to `out`; returns the union of their masks.
fn collect_classes<'a>(data: &'a ElementData, out: &mut Vec<ElementClass<'a>>) -> u128 {
    data.classes().fold(0, |mask, name| {
        let hash = ClassHash::of(name);
        out.push(ElementClass { hash, name });
        mask | hash.mask()
    })
}

/// True if `class` is one of `classes`.
fn contains_class(classes: &[ElementClass<'_>], class: &ClassName, case: CaseSensitivity) -> bool {
    let hash = class.hash();
    classes
        .iter()
        .any(|c| c.hash == hash && case.eq(c.name, class))
}

/// The number of elements that a [`ClassCache`] holds, a power of two: more than the elements on
/// the way from an element to the root of most pages.
const CACHED_ELEMENTS: usize = 64;

/// The classes of the elements that were asked for last, each at one place that its
/// index selects. A targeted restyle and a query of a script look at few elements, but at each
/// (and at its ancestors) once per rule: without the cache, each look split the `class`
/// attribute again. Allocated at the first look.
#[derive(Clone, Debug, Default)]
struct ClassCache(RefCell<Vec<KnownClasses>>);

/// An element, the union of the masks of its classes, and the classes: the
/// hash of each and its place in the `class` attribute.
#[derive(Clone, Debug, Default)]
struct KnownClasses {
    element: Option<NodeId>,
    mask: u128,
    classes: Vec<(ClassHash, std::ops::Range<usize>)>,
}

impl KnownClasses {
    /// Takes the classes of the element `id` with `data`.
    fn fill(&mut self, id: NodeId, data: &ElementData) {
        self.element = Some(id);
        self.mask = 0;
        self.classes.clear();
        let text = data.attr("class").unwrap_or_default();
        let mut start = 0;
        // (The names of `ElementData::classes`, with their places.)
        for name in text.split(|c: char| c.is_ascii_whitespace()) {
            if !name.is_empty() {
                let hash = ClassHash::of(name);
                self.mask |= hash.mask();
                self.classes.push((hash, start..start + name.len()));
            }
            start += name.len() + 1;
        }
    }
}

impl ClassCache {
    /// True if the element `id` with `data` has the class `class`.
    fn has(
        &self,
        id: NodeId,
        data: &ElementData,
        class: &ClassName,
        case: CaseSensitivity,
    ) -> bool {
        let mut slots = self.0.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(CACHED_ELEMENTS, KnownClasses::default);
        }
        let Some(known) = slots.get_mut(id.index() % CACHED_ELEMENTS) else {
            return false;
        };
        if known.element != Some(id) {
            known.fill(id, data);
        }
        let hash = class.hash();
        if known.mask & hash.mask() == 0 {
            return false;
        }
        let text = data.attr("class").unwrap_or_default();
        known.classes.iter().any(|(h, range)| {
            *h == hash
                && text
                    .get(range.clone())
                    .is_some_and(|name| case.eq(name, class))
        })
    }
}

/// Whether `node` is in an editing host: the state of the nearest
/// inclusive ancestor with a `contenteditable` attribute. `known` holds the
/// answers by node index (0: unknown, 1: not editable, 2: editable); the
/// walk stops at a known node and records its answer for the nodes it
/// passed. In design mode (`document.designMode` is `on`) every node is
/// editable, also under `contenteditable=false` (Chromium 148, measured in
/// `tools/probes/editing-design.json`).
fn editing_host_state(doc: &Document, known: &mut [u8], node: NodeId) -> bool {
    if doc.design_mode() {
        return true;
    }
    let mut path = Vec::new();
    let mut current = Some(node);
    let mut result = false;
    while let Some(node) = current {
        match known.get(node.index()).copied().unwrap_or(1) {
            0 => {}
            state => {
                result = state == 2;
                break;
            }
        }
        path.push(node);
        if let Some(own) = doc.own_content_editable(node) {
            result = own;
            break;
        }
        current = doc.parent(node);
    }
    for node in path {
        if let Some(slot) = known.get_mut(node.index()) {
            *slot = if result { 2 } else { 1 };
        }
    }
    result
}

/// Whether each node is in an editing host, by node index, computed in
/// one pass.
fn editing_hosts(doc: &Document) -> Vec<bool> {
    if doc.design_mode() {
        return vec![true; doc.len()];
    }
    let mut known = vec![0_u8; doc.len()];
    for node in doc.node_ids() {
        editing_host_state(doc, &mut known, node);
    }
    known.into_iter().map(|k| k == 2).collect()
}

impl<'a> StateSet<'a> {
    /// Prepares the states of `doc`.
    pub(crate) fn new(doc: &'a Document, states: &ElementStates) -> Self {
        Self::new_with(doc, states, true)
    }

    /// [`StateSet::new`], with the per-document tables only if `tables`.
    fn new_with(doc: &'a Document, states: &ElementStates, tables: bool) -> Self {
        // The chains follow the flat tree: a host and the slots of a slotted
        // element match too (measured in Chromium 148, ADR 0036 section 4).
        let chain = |node: Option<NodeId>| -> Vec<NodeId> {
            let Some(node) = node.filter(|&n| doc.get(n).is_some()) else {
                return Vec::new();
            };
            let mut chain: Vec<NodeId> = std::iter::once(node)
                .chain(doc.flat_ancestors(node))
                .filter(|&n| doc.node(n).is_element())
                .collect();
            chain.sort_unstable();
            chain
        };
        let mut classes = Vec::new();
        let mut any_editable = false;
        let mut class_ranges = if tables {
            vec![ClassRange::default(); doc.len()]
        } else {
            Vec::new()
        };
        for (index, range) in class_ranges.iter_mut().enumerate() {
            let Some(e) = doc.node_in_slot(index).and_then(|id| doc.element(id)) else {
                continue;
            };
            any_editable |= e.has_attr("contenteditable");
            let start = classes.len() as u32;
            let mask = collect_classes(e, &mut classes);
            *range = ClassRange {
                start,
                end: classes.len() as u32,
                mask,
            };
        }
        StateSet {
            doc,
            full: true,
            hover_chain: chain(states.hover),
            active_chain: chain(states.active),
            focus_chain: chain(states.focus),
            focus_hosts: {
                let mut hosts: Vec<NodeId> = states
                    .focus
                    .filter(|&n| doc.get(n).is_some())
                    .map(|n| {
                        // The host of the root of the tree of the element,
                        // then of the host's tree, and so on.
                        let mut hosts = Vec::new();
                        let mut at = n;
                        while let Some(host) = doc.shadow_host(doc.root(at)) {
                            hosts.push(host);
                            at = host;
                        }
                        hosts
                    })
                    .unwrap_or_default();
                hosts.sort_unstable();
                hosts
            },
            focus: states.focus,
            focus_visible: states.focus_visible,
            target: states.target,
            controls: Arc::clone(&states.controls),
            dimension_sources: Arc::clone(&states.dimension_sources),
            disabled: if tables {
                DisabledElements::new(doc)
            } else {
                DisabledElements::default()
            },
            classes,
            class_ranges,
            known_classes: ClassCache::default(),
            editable: tables.then(|| {
                if any_editable || doc.design_mode() {
                    editing_hosts(doc)
                } else {
                    Vec::new()
                }
            }),
            editable_memo: RefCell::new(Vec::new()),
        }
    }

    /// A set that costs no pass over the document, for a few matches (the
    /// queries of scripts): the class names are read from the elements and
    /// the disabled state of an element from its ancestors.
    pub(crate) fn lazy(doc: &'a Document, states: &ElementStates) -> Self {
        let mut set = StateSet::new_with(doc, states, false);
        set.full = false;
        set
    }

    /// True if the element is disabled ([`is_actually_disabled`]).
    fn is_disabled(&self, id: NodeId) -> bool {
        if self.full {
            self.disabled.contains(id)
        } else {
            is_actually_disabled(self.doc, id)
        }
    }

    /// The element whose dimension attributes apply to the image `id`, if
    /// it is not the image itself (see [`ElementStates::dimension_sources`]).
    pub(crate) fn dimension_source(&self, id: NodeId) -> Option<NodeId> {
        self.dimension_sources.get(&id).copied()
    }

    /// True if the element `id` with `data` has the class `class`.
    fn has_class(
        &self,
        id: NodeId,
        data: &ElementData,
        class: &ClassName,
        case: CaseSensitivity,
    ) -> bool {
        let Some(range) = self.class_ranges.get(id.index()) else {
            return self.known_classes.has(id, data, class, case);
        };
        range.mask & class.hash().mask() != 0
            && self
                .classes
                .get(range.start as usize..range.end as usize)
                .is_some_and(|classes| contains_class(classes, class, case))
    }

    /// True if the element is in an editing host (`isContentEditable`).
    fn is_editable(&self, id: NodeId) -> bool {
        if let Some(table) = &self.editable {
            return table.get(id.index()).copied().unwrap_or(false);
        }
        let mut memo = self.editable_memo.borrow_mut();
        if memo.is_empty() {
            *memo = vec![0; self.doc.len()];
        }
        editing_host_state(self.doc, &mut memo, id)
    }

    /// True for an element that takes text input, which matches
    /// `:focus-visible` whenever it has the focus (HTML "focus-visible"
    /// heuristics; Chromium 148, measured in `tools/probes/web-small-gaps.json`
    /// case `fv-types-mouse`): a text field (an `input` of a type that
    /// takes text, also a read-only one), a `textarea`, a `select` and an
    /// editing host. A button, a checkbox, a radio button, a color, range
    /// or file input, a link, a `summary` and an element with `tabindex`
    /// match only after keyboard focus.
    fn takes_text_input(&self, id: NodeId) -> bool {
        let Some(element) = self.doc.element(id).filter(|e| e.is_html()) else {
            return false;
        };
        match &**element.local_name() {
            "textarea" | "select" => true,
            "input" => {
                let kind = element.attr("type").unwrap_or("text").to_ascii_lowercase();
                !matches!(
                    kind.as_str(),
                    "hidden"
                        | "checkbox"
                        | "radio"
                        | "range"
                        | "color"
                        | "file"
                        | "submit"
                        | "reset"
                        | "button"
                        | "image"
                )
            }
            _ => self.is_editable(id),
        }
    }

    /// The states of an element that do not depend on its attributes.
    fn interaction_state(&self, id: NodeId) -> ElementState {
        // HTML "defined" (ADR 0035 section 1): not an element with a custom
        // element name before its upgrade, also with JavaScript off.
        let mut state = if self.doc.element(id).is_none_or(ElementData::is_defined) {
            ElementState::DEFINED
        } else {
            ElementState::empty()
        };
        if self.hover_chain.binary_search(&id).is_ok() {
            state |= ElementState::HOVER;
        }
        if self.active_chain.binary_search(&id).is_ok() {
            state |= ElementState::ACTIVE;
        }
        if self.focus_chain.binary_search(&id).is_ok() {
            state |= ElementState::FOCUS_WITHIN;
        }
        if !self.focus_hosts.is_empty() && self.focus_hosts.binary_search(&id).is_ok() {
            state |= ElementState::FOCUS;
        }
        if self.focus == Some(id) && !self.is_iframe(id) {
            state |= ElementState::FOCUS;
            if self.focus_visible || self.takes_text_input(id) {
                state |= ElementState::FOCUS_VISIBLE;
            }
        }
        if self.target == Some(id) {
            state |= ElementState::TARGET;
        }
        state
    }

    /// True for an `iframe`: the focus that it gets goes into its frame, so it
    /// matches `:focus-within` and neither `:focus` nor `:focus-visible` (measured:
    /// after `focus()` by script, with and without a key before it, case
    /// `focus-iframe-then-inner`).
    fn is_iframe(&self, id: NodeId) -> bool {
        self.doc
            .element(id)
            .is_some_and(|e| e.is_html_named(&local_name!("iframe")))
    }
}

/// A handle to an element of a document, for selector matching.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DomElement<'a> {
    doc: &'a Document,
    id: NodeId,
    data: &'a ElementData,
    states: &'a StateSet<'a>,
}

impl<'a> DomElement<'a> {
    /// A handle for `id`, if it is an element.
    pub(crate) fn new(doc: &'a Document, id: NodeId, states: &'a StateSet<'a>) -> Option<Self> {
        let data = doc.element(id)?;
        Some(DomElement {
            doc,
            id,
            data,
            states,
        })
    }

    /// The node ID.
    pub(crate) fn node_id(&self) -> NodeId {
        self.id
    }

    /// The element data.
    pub(crate) fn data(&self) -> &'a ElementData {
        self.data
    }

    fn handle(&self, id: Option<NodeId>) -> Option<Self> {
        DomElement::new(self.doc, id?, self.states)
    }

    /// The element `id` of the same document.
    pub(crate) fn at(&self, id: NodeId) -> Option<Self> {
        self.handle(Some(id))
    }

    /// Form-control states from attributes, and the [`CONTROL_STATES`]
    /// from the page if it knows them.
    /// <https://html.spec.whatwg.org/multipage/semantics-other.html#pseudo-classes>
    fn form_state(&self) -> ElementState {
        let state = self.attribute_form_state();
        match self.states.controls.get(&self.id) {
            Some(&dynamic) => (state - CONTROL_STATES) | (dynamic & CONTROL_STATES),
            None => state,
        }
    }

    /// Form-control states from attributes.
    fn attribute_form_state(&self) -> ElementState {
        if !self.data.is_html() {
            return ElementState::empty();
        }
        let e = self.data;
        let name = &**e.local_name();
        let mut state = ElementState::empty();
        let disableable = matches!(
            name,
            "button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset"
        ) || e.is_form_associated();
        let disabled = disableable && self.states.is_disabled(self.id);
        if disableable {
            state |= if disabled {
                ElementState::DISABLED
            } else {
                ElementState::ENABLED
            };
        }
        match name {
            "input" => state |= input_state(e, disabled),
            "textarea" => {
                state |= required_state(e, true);
                // A control in a disabled fieldset is disabled too.
                if e.has_attr("readonly") || disabled {
                    state |= ElementState::READ_ONLY;
                } else {
                    state |= ElementState::READ_WRITE;
                }
                let empty = self.doc.text_content(self.id).is_empty();
                if e.has_attr("placeholder") && empty {
                    state |= ElementState::PLACEHOLDER_SHOWN;
                }
                state |= if e.has_attr("required") && empty {
                    ElementState::INVALID
                } else {
                    ElementState::VALID
                };
            }
            "select" => {
                state |= required_state(e, true) | ElementState::VALID | self.editing_state();
            }
            "option" => {
                if e.has_attr("selected") {
                    state |= ElementState::CHECKED | ElementState::DEFAULT;
                }
                state |= self.editing_state();
            }
            "details" | "dialog" => {
                if e.has_attr("open") {
                    state |= ElementState::OPEN;
                }
                state |= self.editing_state();
            }
            _ => state |= self.editing_state(),
        }
        if e.is_form_associated() && !disabled && !e.has_attr("readonly") {
            let invalid = self.doc.internals(self.id).is_some_and(|i| i.validity != 0);
            state |= if invalid {
                ElementState::INVALID
            } else {
                ElementState::VALID
            };
        }
        state
    }

    /// `:read-write` for an element in an editing host (an element that
    /// `isContentEditable` is true for), else `:read-only`. Measured in
    /// Chromium 148: this holds for every HTML element except `input` and
    /// `textarea`, which follow their own attributes (a `readonly` or
    /// disabled one is read-only inside a host too, a text field in a
    /// `contenteditable=false` island is still read-write).
    fn editing_state(&self) -> ElementState {
        if self.states.is_editable(self.id) {
            ElementState::READ_WRITE
        } else {
            ElementState::READ_ONLY
        }
    }
}

/// The states of an `input` element from its attributes; `disabled` tells
/// whether it is disabled (also through a fieldset).
fn input_state(e: &ElementData, disabled: bool) -> ElementState {
    let mut state = ElementState::empty();
    let t = e.attr("type").unwrap_or("text").to_ascii_lowercase();

    let checkable = t == "checkbox" || t == "radio";
    if checkable && e.has_attr("checked") {
        state |= ElementState::CHECKED | ElementState::DEFAULT;
    }
    let text_like = matches!(
        t.as_str(),
        "text"
            | "search"
            | "url"
            | "tel"
            | "email"
            | "password"
            | "number"
            | "date"
            | "month"
            | "week"
            | "time"
            | "datetime-local"
    );
    state |= required_state(
        e,
        !matches!(
            t.as_str(),
            "hidden" | "button" | "submit" | "reset" | "image"
        ),
    );
    if text_like && !e.has_attr("readonly") && !disabled {
        state |= ElementState::READ_WRITE;
    } else {
        state |= ElementState::READ_ONLY;
    }
    if text_like && e.has_attr("placeholder") && e.attr("value").is_none_or(str::is_empty) {
        state |= ElementState::PLACEHOLDER_SHOWN;
    }
    if text_like || checkable {
        let empty = if checkable {
            !e.has_attr("checked")
        } else {
            e.attr("value").is_none_or(str::is_empty)
        };
        state |= if e.has_attr("required") && empty {
            ElementState::INVALID
        } else {
            ElementState::VALID
        };
    }
    state
}

fn required_state(e: &ElementData, applies: bool) -> ElementState {
    if !applies {
        return ElementState::empty();
    }
    if e.has_attr("required") {
        ElementState::REQUIRED
    } else {
        ElementState::OPTIONAL
    }
}

impl Element for DomElement<'_> {
    fn has_custom_state(&self, name: &str) -> bool {
        self.doc.has_custom_state(self.id, name)
    }

    fn parent_element(&self) -> Option<Self> {
        self.handle(self.doc.parent_element(self.id))
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        self.handle(self.doc.prev_sibling_element(self.id))
    }

    fn next_sibling_element(&self) -> Option<Self> {
        self.handle(self.doc.next_sibling_element(self.id))
    }

    fn first_child_element(&self) -> Option<Self> {
        self.handle(self.doc.first_element_child(self.id))
    }

    fn local_name(&self) -> &str {
        self.data.local_name()
    }

    fn is_html_element(&self) -> bool {
        self.data.is_html()
    }

    fn id(&self) -> Option<&str> {
        self.data.id()
    }

    fn has_class(&self, class: &ClassName, case: CaseSensitivity) -> bool {
        self.states.has_class(self.id, self.data, class, case)
    }

    fn attribute(&self, local_name: &str) -> Option<&str> {
        self.data.attr(local_name)
    }

    /// The element child of a document node (also of the other documents
    /// of the arena).
    fn is_root(&self) -> bool {
        self.doc
            .parent(self.id)
            .is_some_and(|p| matches!(self.doc.node(p).data, NodeData::Document))
    }

    /// `a` and `area` elements with `href` (HTML: "all a elements that have
    /// an href attribute, and all area elements that have an href
    /// attribute"), and the SVG `a` elements with `href` or `xlink:href`. None in an SVG image.
    fn is_link(&self) -> bool {
        if self.doc.without_links {
            return false;
        }
        let html = (self.data.is_html_named(&local_name!("a"))
            || self.data.is_html_named(&local_name!("area")))
            && self.data.has_attr("href");
        let svg = self.data.name.ns == swb_dom::ns!(svg)
            && *self.data.local_name() == local_name!("a")
            && self.data.svg_href().is_some();
        html || svg
    }

    fn has_children(&self) -> bool {
        self.doc
            .children(self.id)
            .any(|c| match &self.doc.node(c).data {
                NodeData::Element(_) => true,
                NodeData::Text(t) => !t.is_empty(),
                _ => false,
            })
    }

    fn state(&self) -> ElementState {
        let mut state = self.states.interaction_state(self.id) | self.form_state();
        // `:popover-open` and `:modal` from the element's flag byte (ADR 0037
        // section 8).
        if self.data.is_popover_showing() {
            state |= ElementState::POPOVER_OPEN;
        }
        if self.data.is_modal() {
            state |= ElementState::MODAL;
        }
        // `:fullscreen` (the fullscreen stack, `swb_dom::Document::fullscreen_push`).
        if self.data.is_fullscreen() {
            state |= ElementState::FULLSCREEN;
        }
        state
    }

    fn same_element(&self, other: &Self) -> bool {
        self.id == other.id
    }

    fn cache_key(&self) -> Option<usize> {
        Some(self.id.index())
    }

    fn flat_parent_element(&self) -> Option<Self> {
        self.handle(self.doc.flat_parent_element(self.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_css::{MatchingContext, QuirksMode, SelectorList, matches_any};
    use swb_dom::parse_html;

    fn find(doc: &Document, id: &str) -> NodeId {
        doc.element_by_id(id).expect("element exists")
    }

    fn matches(doc: &Document, states: &StateSet<'_>, id: &str, selector: &str) -> bool {
        let el = DomElement::new(doc, find(doc, id), states).expect("element");
        let list = SelectorList::parse_str(selector).expect("valid selector");
        matches_any(&list, &el, &mut MatchingContext::new(QuirksMode::NoQuirks))
    }

    #[test]
    fn structure_and_links() {
        let doc = parse_html(
            "<div id=d class='a b'><a id=l href=x>x</a><a id=n>y</a><p id=e></p><p id=t>t</p></div>",
        );
        let s = StateSet::new(&doc, &ElementStates::default());
        assert!(matches(&doc, &s, "d", "div.a.b"));
        assert!(matches(&doc, &s, "l", ":link"));
        assert!(matches(&doc, &s, "l", "a:any-link"));
        assert!(!matches(&doc, &s, "l", ":visited"));
        assert!(!matches(&doc, &s, "n", ":link"));
        assert!(matches(&doc, &s, "e", "p:empty"));
        assert!(!matches(&doc, &s, "t", "p:empty"));
        assert!(matches(&doc, &s, "t", "div > p:last-child"));
        assert!(matches(&doc, &s, "l", ":defined"));
        assert!(matches(&doc, &s, "d", "div:has(> a:link)"));
    }

    /// A host of the popover algorithms without events.
    struct Quiet<'a>(&'a mut Document);

    impl swb_dom::TopLayerHost for Quiet<'_> {
        fn doc(&mut self) -> &mut Document {
            self.0
        }

        fn fire_beforetoggle(
            &mut self,
            _: NodeId,
            _: swb_dom::ToggleState,
            _: swb_dom::ToggleState,
            _: bool,
            _: Option<NodeId>,
        ) -> Option<bool> {
            Some(true)
        }

        fn queue_toggle_task(&mut self, _: NodeId, _: u64) {}
    }

    #[test]
    fn popover_open_follows_the_flag() {
        let mut doc = parse_html("<div id=p popover>x</div><div id=q>y</div>");
        let p = find(&doc, "p");
        let closed = StateSet::new(&doc, &ElementStates::default());
        assert!(!matches(&doc, &closed, "p", ":popover-open"));
        assert!(matches(&doc, &closed, "p", "[popover]:not(:popover-open)"));
        swb_dom::show_popover(&mut Quiet(&mut doc), p, true, None).expect("shows");
        let open = StateSet::new(&doc, &ElementStates::default());
        assert!(matches(&doc, &open, "p", ":popover-open"));
        assert!(!matches(&doc, &open, "q", ":popover-open"));
        assert!(!matches(&doc, &open, "p", ":modal"));
    }

    #[test]
    fn svg_a_elements_with_href_are_links() {
        let doc = parse_html("<svg><a id=a href=x></a><a id=b xlink:href=y></a><a id=c></a></svg>");
        let s = StateSet::new(&doc, &ElementStates::default());
        assert!(matches(&doc, &s, "a", ":any-link"));
        assert!(matches(&doc, &s, "b", "a:link"));
        assert!(!matches(&doc, &s, "c", ":any-link"));
    }

    #[test]
    fn query_selector_all_in_tree_order() {
        let doc = parse_html("<p id=a class=x></p><div><p id=b></p></div><p id=c class=x></p>");
        let ids = |selector: &str| {
            query_selector_all(&doc, selector, &ElementStates::default()).map(|nodes| {
                nodes
                    .into_iter()
                    .filter_map(|n| doc.element(n)?.attr("id").map(str::to_owned))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(ids("p"), Some(vec!["a".into(), "b".into(), "c".into()]));
        assert_eq!(
            ids(".x, div p"),
            Some(vec!["a".into(), "b".into(), "c".into()])
        );
        assert_eq!(ids("div > p"), Some(vec!["b".into()]));
        assert_eq!(ids("p::before"), Some(vec![]));
        assert_eq!(ids("p::before, div > p"), Some(vec!["b".into()]));
        assert_eq!(ids("p["), None);
    }

    #[test]
    fn hover_chain_and_focus() {
        let doc = parse_html("<div id=outer><span id=inner>x</span></div><p id=other>");
        let inner = find(&doc, "inner");
        let states = ElementStates {
            hover: Some(inner),
            focus: Some(inner),
            ..ElementStates::default()
        };
        let s = StateSet::new(&doc, &states);
        assert!(matches(&doc, &s, "inner", ":hover"));
        assert!(matches(&doc, &s, "outer", "div:hover"));
        assert!(!matches(&doc, &s, "other", "p:hover"));
        assert!(matches(&doc, &s, "inner", ":focus"));
        assert!(matches(&doc, &s, "outer", ":focus-within"));
        assert!(!matches(&doc, &s, "outer", ":focus"));
        assert!(!matches(&doc, &s, "inner", ":focus-visible"));
        let states = ElementStates {
            focus: Some(inner),
            focus_visible: true,
            ..ElementStates::default()
        };
        let s = StateSet::new(&doc, &states);
        assert!(matches(&doc, &s, "inner", ":focus-visible"));
        assert!(!matches(&doc, &s, "outer", ":focus-visible"));
    }

    /// `:focus` matches the focused element and every host whose shadow
    /// tree holds it; `:focus-within` the flat ancestors (a host, a slot);
    /// `:focus-visible` the focused element only (measured, case
    /// `focus-shadow`).
    #[test]
    fn hosts_match_focus_of_their_tree() {
        use swb_dom::{ShadowRootInit, ShadowRootMode, SlotAssignment};
        let mut doc =
            parse_html("<div id=o><div id=h><input id=l slot=x></div></div><div id=other></div>");
        let (h, l) = (find(&doc, "h"), find(&doc, "l"));
        let init = ShadowRootInit {
            mode: ShadowRootMode::Open,
            slot_assignment: SlotAssignment::Named,
            delegates_focus: false,
            clonable: false,
            serializable: false,
        };
        let root = doc.attach_shadow(h, init, false).expect("root");
        let qual = |n: &str| swb_dom::QualName::new(None, swb_dom::ns!(html), n.into());
        let wrap = doc.create_element(qual("div"), Vec::new()).expect("div");
        let slot = doc.create_element(qual("slot"), Vec::new()).expect("slot");
        doc.set_attr(slot, "name", "x").expect("name");
        let inner = doc
            .create_element(qual("input"), Vec::new())
            .expect("input");
        doc.append_child(root, wrap).expect("append");
        doc.append_child(wrap, slot).expect("append");
        doc.append_child(wrap, inner).expect("append");
        let state = |focus| ElementStates {
            focus: Some(focus),
            focus_visible: true,
            ..ElementStates::default()
        };
        let check = |s: &StateSet<'_>, n: NodeId, selector: &str| {
            let el = DomElement::new(&doc, n, s).expect("element");
            let list = SelectorList::parse_str(selector).expect("valid selector");
            matches_any(&list, &el, &mut MatchingContext::new(QuirksMode::NoQuirks))
        };
        // Focus inside the tree: the host matches `:focus` and
        // `:focus-within`, the document's ancestors of the host only
        // `:focus-within`, `:focus-visible` is the input's.
        let s = StateSet::new(&doc, &state(inner));
        assert!(check(&s, inner, ":focus"));
        assert!(check(&s, h, ":focus"));
        assert!(check(&s, h, ":focus-within"));
        assert!(!check(&s, h, ":focus-visible"));
        assert!(check(&s, wrap, ":focus-within"));
        assert!(!check(&s, wrap, ":focus"));
        let o = find(&doc, "o");
        assert!(check(&s, o, ":focus-within"));
        assert!(!check(&s, o, ":focus"));
        assert!(!check(&s, find(&doc, "other"), ":focus"));
        // A slotted light element: its slot and the host match
        // `:focus-within`. The host does not match `:focus`: its shadow tree
        // does not hold the element, which is in the light tree.
        let s = StateSet::new(&doc, &state(l));
        assert!(check(&s, slot, ":focus-within"));
        assert!(check(&s, h, ":focus-within"));
        assert!(!check(&s, h, ":focus"));
    }

    #[test]
    fn editing_hosts_match_read_write() {
        let doc = parse_html(
            "<div id=h contenteditable><p id=p><b id=b>x</b></p>\
             <div id=f contenteditable=false><i id=i>y</i><input id=in></div>\
             <input id=ro readonly></div><p id=out>z</p><svg id=s></svg>",
        );
        let s = StateSet::new(&doc, &ElementStates::default());
        for id in ["h", "p", "b", "in"] {
            assert!(matches(&doc, &s, id, ":read-write"), "{id}");
        }
        for id in ["f", "i", "ro", "out"] {
            assert!(matches(&doc, &s, id, ":read-only"), "{id}");
        }
        assert!(!matches(&doc, &s, "s", ":read-only"));
        // The lazy set asks the document and agrees.
        let lazy = StateSet::lazy(&doc, &ElementStates::default());
        assert!(matches(&doc, &lazy, "b", ":read-write"));
        assert!(matches(&doc, &lazy, "i", ":read-only"));
    }

    #[test]
    fn design_mode_makes_everything_read_write() {
        let mut doc = parse_html(
            "<p id=p><b id=b>x</b></p><div id=f contenteditable=false><i id=i>y</i></div>\
             <input id=ro readonly><svg id=s></svg>",
        );
        let all = |doc: &Document, state: &str, ids: &[&str]| {
            let s = StateSet::new(doc, &ElementStates::default());
            let lazy = StateSet::lazy(doc, &ElementStates::default());
            ids.iter()
                .all(|id| matches(doc, &s, id, state) && matches(doc, &lazy, id, state))
        };
        assert!(all(&doc, ":read-only", &["p", "b", "f", "i"]));
        doc.set_design_mode(true);
        assert!(all(&doc, ":read-write", &["p", "b", "f", "i"]));
        assert!(!all(&doc, ":read-only", &["p"]));
        assert!(all(&doc, ":read-only", &["ro"]));
        doc.set_design_mode(false);
        assert!(all(&doc, ":read-only", &["p", "b", "f", "i"]));
    }

    #[test]
    fn form_controls() {
        let doc = parse_html(
            "<input id=t placeholder=p required><input id=c type=checkbox checked>\
             <input id=d disabled><textarea id=ta readonly></textarea>\
             <select id=s><option id=o selected>a</option></select>",
        );
        let s = StateSet::new(&doc, &ElementStates::default());
        assert!(matches(&doc, &s, "t", ":placeholder-shown"));
        assert!(matches(&doc, &s, "t", ":required"));
        assert!(matches(&doc, &s, "t", ":invalid"));
        assert!(matches(&doc, &s, "t", ":read-write"));
        assert!(matches(&doc, &s, "t", ":enabled"));
        assert!(matches(&doc, &s, "c", ":checked"));
        assert!(matches(&doc, &s, "c", ":optional"));
        assert!(matches(&doc, &s, "d", ":disabled"));
        assert!(matches(&doc, &s, "d", ":read-only"));
        assert!(matches(&doc, &s, "ta", ":read-only"));
        assert!(matches(&doc, &s, "o", ":checked"));
        assert!(matches(&doc, &s, "o", ":default"));
        assert!(matches(&doc, &s, "s", ":enabled"));
    }

    #[test]
    fn control_states_from_the_page_replace_attributes() {
        let doc = parse_html("<input id=c type=checkbox checked><input id=t placeholder=p>");
        let (c, t) = (find(&doc, "c"), find(&doc, "t"));
        let controls = HashMap::from([(c, ElementState::empty()), (t, ElementState::VALID)]);
        let states = ElementStates {
            controls: Arc::new(controls),
            ..ElementStates::default()
        };
        let s = StateSet::new(&doc, &states);
        assert!(!matches(&doc, &s, "c", ":checked"));
        assert!(matches(&doc, &s, "c", ":default"));
        assert!(!matches(&doc, &s, "t", ":placeholder-shown"));
        let changed = states.changes(&ElementStates::default());
        assert_eq!(changed, CONTROL_STATES);
        assert!(states.changes(&states.clone()).is_empty());
    }

    #[test]
    fn disabled_fieldsets_and_optgroups() {
        let doc = parse_html(
            "<fieldset disabled><legend><input id=l></legend><input id=f>\
             <textarea id=t></textarea>\
             <select id=s><option id=o1>a</option></select></fieldset>\
             <select><optgroup disabled><option id=o2>b</option></optgroup></select>",
        );
        let s = StateSet::new(&doc, &ElementStates::default());
        assert!(matches(&doc, &s, "l", ":enabled"));
        assert!(matches(&doc, &s, "f", ":disabled"));
        // Fields in a disabled fieldset are read-only (as in Chromium).
        assert!(matches(&doc, &s, "l", ":read-write"));
        assert!(matches(&doc, &s, "f", ":read-only"));
        assert!(matches(&doc, &s, "t", ":read-only"));
        assert!(matches(&doc, &s, "s", ":disabled"));
        // The fieldset disables the select, not its options.
        assert!(matches(&doc, &s, "o1", ":enabled"));
        assert!(matches(&doc, &s, "o2", ":disabled"));
    }

    #[test]
    fn disabled_elements_agree_with_the_single_element_test() {
        let doc = parse_html(
            "<fieldset disabled><legend><input><fieldset><input></fieldset></legend>\
             <legend><input></legend><input><button></button></fieldset>\
             <fieldset disabled><div><legend><input></legend></div></fieldset>\
             <select><optgroup disabled><option>a</option></optgroup><option disabled>b</option>\
             <option>c</option></select><input disabled><textarea></textarea>",
        );
        let set = DisabledElements::new(&doc);
        let mut disabled = 0;
        for node in doc.descendants(NodeId::DOCUMENT) {
            assert_eq!(
                set.contains(node),
                is_actually_disabled(&doc, node),
                "{node:?}"
            );
            disabled += usize::from(set.contains(node));
        }
        assert_eq!(disabled, 10);
    }

    #[test]
    fn many_controls_in_a_disabled_fieldset_cost_linear_time() {
        let mut html = String::from("<fieldset disabled>");
        for _ in 0..20_000 {
            html.push_str("<input>");
        }
        let doc = parse_html(&html);
        let started = std::time::Instant::now();
        let set = DisabledElements::new(&doc);
        let all = doc
            .descendants(NodeId::DOCUMENT)
            .filter(|&n| is_actually_disabled(&doc, n))
            .count();
        assert_eq!(all, 20_001);
        let in_set = doc
            .descendants(NodeId::DOCUMENT)
            .filter(|&n| set.contains(n))
            .count();
        assert_eq!(in_set, all);
        // A check that is quadratic in the number of controls takes much
        // longer.
        assert!(
            started.elapsed() < std::time::Duration::from_millis(500),
            "{:?}",
            started.elapsed()
        );
    }
}
