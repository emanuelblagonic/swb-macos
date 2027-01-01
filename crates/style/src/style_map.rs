//! The result of style computation for a document: one computed style per
//! element, plus styles for generated pseudo-elements.

use std::sync::Arc;

use foldhash::{HashMap, HashMapExt, HashSet, HashSetExt};
use swb_dom::NodeId;

use crate::ComputedStyle;
use crate::container::ContainerLog;
use crate::content::content_text;
use crate::counter_style::{CounterStyles, ListStyleType};
use crate::custom::{CustomPool, CustomProperties};
use crate::values::{Content, Image, MaskImage};

/// A pseudo-element that generates a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PseudoKind {
    /// `::before`
    Before,
    /// `::after`
    After,
    /// `::marker`
    Marker,
    /// `::placeholder` of a text field (`input` or `textarea` with a
    /// `placeholder` attribute). Layout uses its style for the placeholder
    /// text.
    Placeholder,
    /// The default summary of a `details` element without a `summary`
    /// child (a list item with the text "Details" and a disclosure
    /// marker). The marker has the `Marker` style of the `details`
    /// element and its list item ordinal is 0.
    DetailsSummary,
    /// `::details-content`: the box around the children of a `details`
    /// element other than its summary. Layout builds it for every
    /// `details` that has such children. Page style sheets cannot style
    /// it.
    DetailsContent,
    /// `::backdrop` of an element in the top layer (CSS Position 4 §3.2):
    /// styled only for elements with the top-layer flag, inheriting from
    /// the element; layout builds its box as a child of the initial
    /// containing block, right before the element's box (ADR 0037
    /// section 8).
    Backdrop,
    /// `::-webkit-inner-spin-button`: the arrows of a number field. This kind and
    /// those below are the boxes in the fields of [`crate::FIELD_PARTS`] (ADR
    /// 0195). Every such field has their styles; layout builds the boxes.
    SpinButton,
    /// `::-webkit-calendar-picker-indicator`: the icon of a date or time field.
    PickerIndicator,
    /// `::-webkit-color-swatch-wrapper`: the box around the color of a color field.
    SwatchWrapper,
    /// `::-webkit-color-swatch`: the color of a color field.
    Swatch,
    /// `::file-selector-button`: the button of a file field.
    FileButton,
}

impl PseudoKind {
    /// All kinds.
    pub const ALL: [PseudoKind; 12] = [
        PseudoKind::Before,
        PseudoKind::After,
        PseudoKind::Marker,
        PseudoKind::Placeholder,
        PseudoKind::DetailsSummary,
        PseudoKind::DetailsContent,
        PseudoKind::Backdrop,
        PseudoKind::SpinButton,
        PseudoKind::PickerIndicator,
        PseudoKind::SwatchWrapper,
        PseudoKind::Swatch,
        PseudoKind::FileButton,
    ];
}

/// The pseudo-element styles of one element, indexed by [`PseudoKind`].
pub(crate) type PseudoStyles = [Option<Arc<ComputedStyle>>; PseudoKind::ALL.len()];

/// The index of `kind` in [`PseudoStyles`].
fn slot(kind: PseudoKind) -> usize {
    kind as usize
}

/// Computed styles for the elements of a document.
#[derive(Clone, Debug, Default)]
pub struct StyleMap {
    /// Indexed by `NodeId::index()`. `None` for non-elements and for
    /// elements in `display: none` subtrees (which have no style).
    elements: Vec<Option<Arc<ComputedStyle>>>,
    /// The pseudo-element styles of each element that has one, by
    /// [`PseudoKind`] (one lookup per element).
    pseudos: HashMap<NodeId, PseudoStyles>,
    /// The ordinal value of each list item (see `counters.rs`).
    ordinals: HashMap<NodeId, i32>,
    /// The `@counter-style` rules of the document, which the markers of list items use.
    counter_styles: Arc<CounterStyles>,
    /// The instance trees of SVG `use` elements (`use_instances.rs`).
    instances: Vec<UseInstance>,
    /// The instances of the `use` elements of the document tree and of the shadow
    /// trees.
    root_uses: HashMap<NodeId, InstanceId>,
    /// What the styles read of query containers (ADR 0038); empty if they
    /// read none.
    container_log: ContainerLog,
    /// True if a stored style skips its contents (set when the cascade
    /// stores it, so that layout does not scan the styles).
    hidden_contents: bool,
    /// The elements whose style or pseudo-element styles read a query
    /// container (ADR 0041 section 2).
    container_readers: HashSet<NodeId>,
    /// True if `counters::resolve` wrote the text of a counter into a
    /// pseudo-element's content (ADR 0041 section 2). It can stay true
    /// after a targeted restyle removed that content.
    counter_text: bool,
    /// True if `counters::resolve` reached the limit of counter text.
    counter_limit: bool,
    /// True if the document had `use` elements when the instance trees
    /// were made (ADR 0042 section 4: a change of an ID or of the tree can
    /// change them).
    use_elements: bool,
}

/// The identity of the instance tree of one SVG `use` element (SVG 2 §5.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InstanceId(u32);

/// The instance tree of a `use` element: the computed styles of the
/// referenced element and its descendants as the `use` element's
/// inheritance gives them (the cascade matches the original elements, so
/// only the inherited values differ), and the instances of the `use`
/// elements inside.
#[derive(Clone, Debug)]
pub(crate) struct UseInstance {
    /// The referenced element.
    pub(crate) target: NodeId,
    pub(crate) styles: HashMap<NodeId, Arc<ComputedStyle>>,
    pub(crate) uses: HashMap<NodeId, InstanceId>,
}

impl StyleMap {
    /// The style of `node` in the instance tree `scope`, or in the
    /// document tree for `None`.
    pub fn style_in(&self, scope: Option<InstanceId>, node: NodeId) -> Option<&Arc<ComputedStyle>> {
        match scope {
            None => self.get(node),
            Some(InstanceId(i)) => self.instances.get(i as usize)?.styles.get(&node),
        }
    }

    /// The instance tree of the SVG `use` element `use_node` in the tree
    /// `scope` (the document tree for `None`); `None` if it has none (an
    /// invalid reference, a cycle, or a limit).
    pub fn use_instance(&self, scope: Option<InstanceId>, use_node: NodeId) -> Option<InstanceId> {
        match scope {
            None => self.root_uses.get(&use_node).copied(),
            Some(InstanceId(i)) => self.instances.get(i as usize)?.uses.get(&use_node).copied(),
        }
    }

    /// The number of styled elements in all instance trees.
    #[cfg(test)]
    pub(crate) fn instance_element_count(&self) -> usize {
        self.instances.iter().map(|i| i.styles.len()).sum()
    }

    /// The element that instance tree `id` copies.
    pub fn instance_target(&self, id: InstanceId) -> Option<NodeId> {
        self.instances.get(id.0 as usize).map(|i| i.target)
    }

    /// Adds an instance tree and returns its identity.
    pub(crate) fn add_instance(&mut self, instance: UseInstance) -> InstanceId {
        self.instances.push(instance);
        InstanceId(u32::try_from(self.instances.len() - 1).unwrap_or(u32::MAX))
    }

    /// The instance tree being built.
    pub(crate) fn instance_mut(&mut self, id: InstanceId) -> Option<&mut UseInstance> {
        self.instances.get_mut(id.0 as usize)
    }

    /// Records the instance of `use_node` in `scope`.
    pub(crate) fn set_use_instance(
        &mut self,
        scope: Option<InstanceId>,
        use_node: NodeId,
        id: InstanceId,
    ) {
        match scope {
            None => {
                self.root_uses.insert(use_node, id);
            }
            Some(s) => {
                if let Some(instance) = self.instance_mut(s) {
                    instance.uses.insert(use_node, id);
                }
            }
        }
    }

    /// Creates an empty map with room for `node_count` nodes.
    pub(crate) fn with_capacity(node_count: usize) -> Self {
        StyleMap {
            elements: vec![None; node_count],
            pseudos: HashMap::new(),
            ordinals: HashMap::new(),
            counter_styles: Arc::default(),
            instances: Vec::new(),
            root_uses: HashMap::new(),
            container_log: ContainerLog::default(),
            hidden_contents: false,
            container_readers: HashSet::new(),
            counter_text: false,
            counter_limit: false,
            use_elements: false,
        }
    }

    /// The number of elements with a style.
    pub(crate) fn styled_count(&self) -> usize {
        self.elements.iter().filter(|s| s.is_some()).count()
    }

    /// Makes room for the nodes of a document of `len` nodes, as a map that
    /// a full pass over that document makes.
    pub(crate) fn fit(&mut self, len: usize) {
        if self.elements.len() < len {
            self.elements.resize(len, None);
        }
    }

    /// Notes whether the document has `use` elements.
    pub(crate) fn set_use_elements(&mut self, any: bool) {
        self.use_elements = any;
    }

    /// True if the document had `use` elements at the last instance pass.
    pub(crate) fn has_use_elements(&self) -> bool {
        self.use_elements
    }

    /// Notes that the style of `node` or of its pseudo-elements read a
    /// query container.
    pub(crate) fn add_container_reader(&mut self, node: NodeId) {
        self.container_readers.insert(node);
    }

    /// Forgets that the style of `node` read a query container.
    pub(crate) fn remove_container_reader(&mut self, node: NodeId) {
        self.container_readers.remove(&node);
    }

    /// The elements whose styles or pseudo-element styles read a query
    /// container.
    pub(crate) fn container_readers(&self) -> &HashSet<NodeId> {
        &self.container_readers
    }

    /// Records what `counters::resolve` did: it wrote counter text, and it
    /// reached the limit of counter text (each flag stays set once set).
    pub(crate) fn note_counters(&mut self, text: bool, limit: bool) {
        self.counter_text |= text;
        self.counter_limit |= limit;
    }

    /// See [`StyleMap::note_counters`].
    pub(crate) fn counter_flags(&self) -> (bool, bool) {
        (self.counter_text, self.counter_limit)
    }

    /// The container log, for the targeted restyle.
    pub(crate) fn container_log_mut(&mut self) -> &mut ContainerLog {
        &mut self.container_log
    }

    /// Removes the style of `node` and of its pseudo-elements, its ordinal
    /// and its mark as a reader of query containers.
    pub(crate) fn clear_element(&mut self, node: NodeId) {
        if let Some(slot) = self.elements.get_mut(node.index()) {
            *slot = None;
        }
        self.remove_pseudos(node);
        self.ordinals.remove(&node);
        self.container_readers.remove(&node);
    }

    /// Removes what the map has for `node`, which leaves the arena: another node takes its
    /// place in the table.
    pub fn forget(&mut self, node: NodeId) {
        self.clear_element(node);
        self.root_uses.remove(&node);
    }

    /// Removes the pseudo-element styles of `node`.
    pub(crate) fn remove_pseudos(&mut self, node: NodeId) {
        self.pseudos.remove(&node);
    }

    /// The ordinals of the list items.
    pub(crate) fn ordinals(&self) -> &HashMap<NodeId, i32> {
        &self.ordinals
    }

    /// Keeps only the ordinals that the style walk sets (the default
    /// summaries of `details`, 0), before `counters::resolve` runs again.
    pub(crate) fn reset_ordinals(&mut self) {
        let pseudos = &self.pseudos;
        self.ordinals.retain(|&node, _| {
            pseudos
                .get(&node)
                .is_some_and(|p| p[slot(PseudoKind::DetailsSummary)].is_some())
        });
        for value in self.ordinals.values_mut() {
            *value = 0;
        }
    }

    /// True if the map has instance trees of `use` elements.
    pub(crate) fn has_instances(&self) -> bool {
        !self.instances.is_empty() || !self.root_uses.is_empty()
    }

    /// The `use` elements of `root_uses` and the elements that some
    /// instance tree copies.
    pub(crate) fn instance_nodes(&self) -> HashSet<NodeId> {
        let mut nodes: HashSet<NodeId> = self.root_uses.keys().copied().collect();
        for instance in &self.instances {
            nodes.extend(instance.styles.keys().copied());
            nodes.extend(instance.uses.keys().copied());
        }
        nodes
    }

    /// Removes the instance trees (before `expand_uses` runs again) and
    /// returns them.
    pub(crate) fn take_instances(&mut self) -> (Vec<UseInstance>, HashMap<NodeId, InstanceId>) {
        (
            std::mem::take(&mut self.instances),
            std::mem::take(&mut self.root_uses),
        )
    }

    /// True if the map's instance trees equal `instances` and `root_uses`.
    pub(crate) fn same_instances(
        &self,
        instances: &[UseInstance],
        root_uses: &HashMap<NodeId, InstanceId>,
    ) -> bool {
        let same = |a: &Arc<ComputedStyle>, b: &Arc<ComputedStyle>| Arc::ptr_eq(a, b) || a == b;
        self.root_uses == *root_uses
            && self.instances.len() == instances.len()
            && self.instances.iter().zip(instances).all(|(a, b)| {
                a.uses == b.uses
                    && a.styles.len() == b.styles.len()
                    && a.styles
                        .iter()
                        .all(|(k, x)| b.styles.get(k).is_some_and(|y| same(x, y)))
            })
    }

    /// Computes [`StyleMap::has_hidden_contents`] again from all styles.
    pub(crate) fn recompute_hidden_contents(&mut self) {
        let hidden = self
            .elements
            .iter()
            .flatten()
            .chain(self.pseudo_styles())
            .any(|s| s.skips_contents());
        self.hidden_contents = hidden;
    }

    /// The pseudo-element styles of `node`, if it has one.
    pub(crate) fn pseudo_styles_of(&self, node: NodeId) -> Option<&PseudoStyles> {
        self.pseudos.get(&node)
    }

    /// All pseudo-element styles.
    fn pseudo_styles(&self) -> impl Iterator<Item = &Arc<ComputedStyle>> {
        self.pseudos.values().flat_map(|p| p.iter().flatten())
    }

    /// The pseudo-element styles of `node`, by kind.
    pub(crate) fn pseudos_of(&self, node: NodeId) -> PseudoStyles {
        self.pseudos.get(&node).cloned().unwrap_or_default()
    }

    /// Replaces the pseudo-element styles of `node`.
    pub(crate) fn replace_pseudos(&mut self, node: NodeId, styles: PseudoStyles) {
        if styles.iter().all(Option::is_none) {
            self.pseudos.remove(&node);
            return;
        }
        self.hidden_contents |= styles.iter().flatten().any(|s| s.skips_contents());
        self.pseudos.insert(node, styles);
    }

    /// What differs between two maps, for the messages of tests: the first
    /// element or pseudo-element style, ordinal, or the other parts that
    /// [`StyleMap::same_result`] compares.
    #[doc(hidden)]
    pub fn first_difference(&self, other: &StyleMap) -> Option<String> {
        let same = |a: Option<&Arc<ComputedStyle>>, b: Option<&Arc<ComputedStyle>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
            (None, None) => true,
            _ => false,
        };
        let count = self.elements.len().max(other.elements.len());
        for index in 0..count {
            let a = self.elements.get(index).and_then(Option::as_ref);
            let b = other.elements.get(index).and_then(Option::as_ref);
            if !same(a, b) {
                return Some(format!(
                    "the style of node {index}: {}",
                    style_difference(a, b)
                ));
            }
        }
        for &node in self.pseudos.keys().chain(other.pseudos.keys()) {
            for kind in PseudoKind::ALL {
                let (a, b) = (self.pseudo(node, kind), other.pseudo(node, kind));
                if !same(a, b) {
                    return Some(format!(
                        "the pseudo-element {:?}: {}",
                        (node, kind),
                        style_difference(a, b)
                    ));
                }
            }
        }
        if self.ordinals != other.ordinals {
            return Some("the ordinals".to_owned());
        }
        if !self.same_counter_styles(other) {
            return Some("the counter styles".to_owned());
        }
        if !self.same_instances(&other.instances, &other.root_uses) {
            return Some(self.instance_difference(other));
        }
        if !self.container_log.same_or_wider(&other.container_log) {
            return Some(format!(
                "the container log: {:?} against {:?}",
                self.container_log, other.container_log
            ));
        }
        if self.hidden_contents != other.hidden_contents {
            return Some("the hidden contents flag".to_owned());
        }
        None
    }

    /// A description of the first difference of the `use` instances, for test
    /// messages.
    fn instance_difference(&self, other: &StyleMap) -> String {
        let of = |map: &StyleMap| (map.instances.len(), map.root_uses.len());
        if self.instances.len() != other.instances.len() || self.root_uses != other.root_uses {
            return format!("the use instances: {:?} against {:?}", of(self), of(other));
        }
        for (index, (a, b)) in self.instances.iter().zip(&other.instances).enumerate() {
            for node in a.styles.keys().chain(b.styles.keys()) {
                let (x, y) = (a.styles.get(node), b.styles.get(node));
                if x != y {
                    let difference = style_difference(x, y);
                    return format!("the use instance {index}, node {node:?}: {difference}");
                }
            }
        }
        "the use instances: their inner uses".to_owned()
    }

    /// True if both maps have the same `use` instances and styles
    /// ([`StyleMap::same_styles`]) and `self` has every container read of
    /// `other` ([`ContainerLog::same_or_wider`]; a targeted restyle may keep
    /// reads that an element no longer makes): for the tests that compare a
    /// targeted restyle (`self`) with a full one. The hidden contents flag
    /// must be equal too.
    pub fn same_result(&self, other: &StyleMap) -> bool {
        self.same_styles(other)
            && other.same_styles(self)
            && self.container_log.same_or_wider(&other.container_log)
            && self.hidden_contents == other.hidden_contents
    }

    /// What the styles read of query containers: the engine checks it
    /// against the sizes of the next layout (ADR 0038).
    pub fn container_log(&self) -> &ContainerLog {
        &self.container_log
    }

    /// Sets the container log of the style pass.
    pub(crate) fn set_container_log(&mut self, log: ContainerLog) {
        self.container_log = log;
    }

    /// The style of an element, if it has one.
    pub fn get(&self, id: NodeId) -> Option<&Arc<ComputedStyle>> {
        self.elements.get(id.index()).and_then(Option::as_ref)
    }

    /// The elements with a style, and their styles.
    pub fn elements(&self) -> impl Iterator<Item = (NodeId, &Arc<ComputedStyle>)> {
        self.elements
            .iter()
            .enumerate()
            .filter_map(|(i, style)| Some((NodeId::from_index(i)?, style.as_ref()?)))
    }

    /// The style of a pseudo-element of `id`, if it generates a box.
    pub fn pseudo(&self, id: NodeId, kind: PseudoKind) -> Option<&Arc<ComputedStyle>> {
        self.pseudos.get(&id)?[slot(kind)].as_ref()
    }

    /// The style of a pseudo-element of `id`, for changes.
    pub(crate) fn pseudo_mut(
        &mut self,
        id: NodeId,
        kind: PseudoKind,
    ) -> Option<&mut Arc<ComputedStyle>> {
        self.pseudos.get_mut(&id)?[slot(kind)].as_mut()
    }

    /// True if a style skips its contents
    /// ([`ComputedStyle::skips_contents`]): a closed `details` with a
    /// `::details-content` box, or an element with `content-visibility:
    /// hidden`.
    pub fn has_hidden_contents(&self) -> bool {
        self.hidden_contents
    }

    /// The ordinal value of list item `id` (an element with
    /// `display: list-item`): the number that its marker shows with
    /// `content: normal`.
    /// <https://html.spec.whatwg.org/multipage/grouping-content.html#ordinal-value>
    pub fn list_item_ordinal(&self, id: NodeId) -> Option<i32> {
        self.ordinals.get(&id).copied()
    }

    /// The text of the marker of list item `id`, whose style is `style`:
    /// the `content` of its `::marker` (with counters resolved), or for
    /// `content: normal` its ordinal value in its `list-style-type`. `None`
    /// if `id` is not a list item (also a replaced element or form control
    /// with `display: list-item`) or if the marker has no box:
    /// `content: none`, or `content: normal` with `list-style-type: none`
    /// and no `list-style-image`. A style with a long string gives `limit` bytes of it.
    pub fn list_marker_text(
        &self,
        id: NodeId,
        style: &ComputedStyle,
        limit: usize,
    ) -> Option<String> {
        let ordinal = self.list_item_ordinal(id)?;
        let marker = self.pseudo(id, PseudoKind::Marker)?;
        match &marker.content {
            Content::None => None,
            Content::Items(_) => content_text(marker),
            Content::Normal => {
                if style.list_style_type == ListStyleType::None && style.list_style_image.is_none()
                {
                    return None;
                }
                let styles = self.counter_styles();
                Some(styles.marker_text(&style.list_style_type, ordinal, limit))
            }
        }
    }

    /// The `@counter-style` rules of the document.
    pub(crate) fn counter_styles(&self) -> &Arc<CounterStyles> {
        &self.counter_styles
    }

    /// Sets the `@counter-style` rules of the document (before the counter pass).
    pub(crate) fn set_counter_styles(&mut self, styles: Arc<CounterStyles>) {
        self.counter_styles = styles;
    }

    fn same_counter_styles(&self, other: &StyleMap) -> bool {
        Arc::ptr_eq(&self.counter_styles, &other.counter_styles)
            || self.counter_styles == other.counter_styles
    }

    /// Stores the ordinal value of a list item.
    pub(crate) fn set_list_item_ordinal(&mut self, id: NodeId, value: i32) {
        self.ordinals.insert(id, value);
    }

    /// Stores the style of an element.
    pub(crate) fn set(&mut self, id: NodeId, style: Arc<ComputedStyle>) {
        let index = id.index();
        if index >= self.elements.len() {
            self.elements.resize(index + 1, None);
        }
        self.hidden_contents |= style.skips_contents();
        self.elements[index] = Some(style);
    }

    /// Puts the style objects of `old`, the styles before a restyle of the
    /// whole document, in place of the equal ones here. Layout knows a box
    /// that did not change by its style object (ADR 0190).
    pub fn keep_equal(&mut self, old: &StyleMap) {
        let keep = |new: &mut Arc<ComputedStyle>, old: &Arc<ComputedStyle>| {
            if !Arc::ptr_eq(new, old) && *new == *old {
                *new = Arc::clone(old);
            }
        };
        for pair in self.elements.iter_mut().zip(&old.elements) {
            if let (Some(new), Some(old)) = pair {
                keep(new, old);
            }
        }
        for (node, styles) in &mut self.pseudos {
            let Some(old) = old.pseudos.get(node) else {
                continue;
            };
            for pair in styles.iter_mut().zip(old) {
                if let (Some(new), Some(old)) = pair {
                    keep(new, old);
                }
            }
        }
        for (instance, old) in self.instances.iter_mut().zip(&old.instances) {
            for (node, new) in &mut instance.styles {
                if let Some(old) = old.styles.get(node) {
                    keep(new, old);
                }
            }
        }
    }

    /// True if both maps have equal styles for all elements and
    /// pseudo-elements, and equal list item ordinals.
    pub fn same_styles(&self, other: &StyleMap) -> bool {
        let same = |a: &Arc<ComputedStyle>, b: &Arc<ComputedStyle>| Arc::ptr_eq(a, b) || a == b;
        self.elements.len() == other.elements.len()
            && self
                .elements
                .iter()
                .zip(&other.elements)
                .all(|pair| match pair {
                    (Some(a), Some(b)) => same(a, b),
                    (None, None) => true,
                    _ => false,
                })
            && self.pseudos.len() == other.pseudos.len()
            && self.pseudos.iter().all(|(node, a)| {
                other.pseudos.get(node).is_some_and(|b| {
                    a.iter().zip(b).all(|pair| match pair {
                        (Some(x), Some(y)) => same(x, y),
                        (None, None) => true,
                        _ => false,
                    })
                })
            })
            && self.ordinals == other.ordinals
            && self.same_counter_styles(other)
            && self.root_uses == other.root_uses
            && self.instances.len() == other.instances.len()
            && self.instances.iter().zip(&other.instances).all(|(a, b)| {
                a.uses == b.uses
                    && a.styles.len() == b.styles.len()
                    && a.styles
                        .iter()
                        .all(|(k, x)| b.styles.get(k).is_some_and(|y| same(x, y)))
            })
    }

    /// Adds the custom-property maps of all styles to `pool`, each map
    /// once (the elements that inherit a map share its `Arc`).
    pub(crate) fn seed_custom_pool(&self, pool: &CustomPool) {
        let mut last: Option<&Arc<CustomProperties>> = None;
        let mut seen: HashSet<*const CustomProperties> = HashSet::new();
        let styles = self.elements.iter().flatten().chain(self.pseudo_styles());
        for style in styles {
            let Some(map) = &style.custom_properties else {
                continue;
            };
            if last.is_some_and(|l| Arc::ptr_eq(l, map)) || !seen.insert(Arc::as_ptr(map)) {
                continue;
            }
            last = Some(map);
            pool.seed(map);
        }
    }

    /// Stores the style of a pseudo-element.
    pub(crate) fn set_pseudo(&mut self, id: NodeId, kind: PseudoKind, style: Arc<ComputedStyle>) {
        self.hidden_contents |= style.skips_contents();
        self.pseudos.entry(id).or_default()[slot(kind)] = Some(style);
    }

    /// The absolute URLs of all `background-image`, `mask-image`, `list-style-image` and
    /// `border-image-source` `url()` values, without duplicates: those of
    /// element styles in document order, then those of pseudo-element
    /// styles (in no particular order).
    pub fn image_urls(&self) -> Vec<Arc<str>> {
        image_urls_of(self.elements.iter().flatten().chain(self.pseudo_styles()))
    }
}

/// A short description of how two styles differ, for test messages.
fn style_difference(a: Option<&Arc<ComputedStyle>>, b: Option<&Arc<ComputedStyle>>) -> String {
    match (a, b) {
        (Some(a), Some(b)) => {
            // The text of equal maps can differ (the order of their entries).
            let same_custom = a.custom_properties == b.custom_properties;
            let text = |style: &ComputedStyle| {
                let mut style = style.clone();
                if same_custom {
                    style.custom_properties = None;
                }
                format!("{style:?}")
            };
            let (a, b) = (text(a), text(b));
            let start = a
                .bytes()
                .zip(b.bytes())
                .position(|(x, y)| x != y)
                .unwrap_or(0);
            let start = a.floor_char_boundary(start.saturating_sub(80));
            let end_a = a.ceil_char_boundary((start + 240).min(a.len()));
            let end_b = b.ceil_char_boundary((start + 240).min(b.len()));
            format!(
                "...{} against ...{}",
                a.get(start..end_a).unwrap_or(""),
                b.get(start..end_b).unwrap_or("")
            )
        }
        (a, b) => format!("{:?} against {:?}", a.is_some(), b.is_some()),
    }
}

/// The absolute URLs of the `background-image`, `mask-image`, `list-style-image` and
/// `border-image-source` `url()` values of `styles`, without duplicates, in
/// order.
pub(crate) fn image_urls_of<'a>(
    styles: impl Iterator<Item = &'a Arc<ComputedStyle>>,
) -> Vec<Arc<str>> {
    let mut seen: HashSet<Arc<str>> = HashSet::new();
    let mut urls = Vec::new();
    let mut visited: HashSet<*const ComputedStyle> = HashSet::new();
    for style in styles {
        if !visited.insert(Arc::as_ptr(style)) {
            continue;
        }
        let masks = style.mask_image.iter().filter_map(|m| match m {
            MaskImage::Image(image) => Some(image),
            _ => None,
        });
        let images = style
            .background_image
            .iter()
            .flatten()
            .chain(masks)
            .chain(style.list_style_image.as_ref())
            .chain(style.rare().border_image_source.as_ref());
        for image in images {
            if let Image::Url(url) = image
                && seen.insert(Arc::clone(url))
            {
                urls.push(Arc::clone(url));
            }
        }
    }
    urls
}
