//! Container queries in the cascade (ADR 0038): the query container lookup,
//! the evaluation of `@container` conditions, the sizes of the container
//! query units, and the log of what the styles read.
//!
//! The style walk keeps a stack of the flat tree ancestors that are query
//! containers ([`ComputedStyle::is_query_container`]). For a condition the
//! lookup walks the stack from the top (measured in Chromium 148,
//! `tools/probes/container-queries.json`): the nearest container that has
//! the condition's name (if any) and whose `container-type` supports every
//! axis that the query reads. A name alone matches any container with the
//! name. A query with a `<general-enclosed>` part finds none. The selected
//! container's content box comes from the last layout ([`ContainerSizes`]);
//! a container without one (no layout yet, or a box that size containment
//! does not apply to) gives unknown sizes, so its queries are false.
//!
//! The units take, per axis, the nearest container that supports the axis
//! and whose box size containment applies to; containers without such a
//! box are skipped (measured: `units-odd-containers`). Without one, the
//! viewport.
//!
//! The lookup is memoized per (stack entry, condition), and a stack entry
//! that does not match defers to the entry below it, so a walk down N
//! nested containers costs O(N) per condition, not O(N²). The evaluation is
//! memoized per (container, condition).
//!
//! [`ContainerLog`] records, for each container that a style pass read, the
//! size it used, the conditions it evaluated with their results, and
//! whether units read its size. The engine compares it with the sizes of
//! the next layout ([`ContainerLog::holds`]).

use std::sync::Arc;

use foldhash::{HashMap, HashMapExt, HashSet};
use swb_css::{ComponentValue, ContainerCondition, ContainerSize, MediaEnvironment};
use swb_dom::NodeId;

use crate::ComputedStyle;
use crate::font_units::FontUnits;
use crate::values::ContainerBasis;

/// The inputs of the cascade that layout gives: the content boxes of query
/// containers from a layout (width and height in px, for the containers
/// whose box size containment applies to), and the measures of the fonts
/// for `ex` and `ch` ([`FontUnits`], ADR 0053).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContainerSizes {
    sizes: HashMap<NodeId, (f32, f32)>,
    font_units: FontUnits,
}

impl ContainerSizes {
    /// No sizes (before the first layout).
    pub fn new() -> Self {
        ContainerSizes::default()
    }

    /// The same inputs with the sizes of `self` and the font measures of
    /// `fonts` (the sizes of a new layout keep the document's table).
    #[must_use]
    pub fn with_font_units(mut self, fonts: FontUnits) -> Self {
        self.font_units = fonts;
        self
    }

    /// The table of the font measures for `ex` and `ch`.
    pub fn font_units(&self) -> &FontUnits {
        &self.font_units
    }

    /// Sets the content box size of the container `node`.
    pub fn insert(&mut self, node: NodeId, width: f32, height: f32) {
        self.sizes.insert(node, (width, height));
    }

    /// The content box size of `node`, if layout gave it one.
    pub fn get(&self, node: NodeId) -> Option<(f32, f32)> {
        self.sizes.get(&node).copied()
    }

    /// The number of containers with a size.
    pub fn len(&self) -> usize {
        self.sizes.len()
    }

    /// True if no container has a size.
    pub fn is_empty(&self) -> bool {
        self.sizes.is_empty()
    }
}

/// What a style pass read of one container.
#[derive(Clone, Debug)]
struct LogEntry {
    /// The size used: `None` if unknown.
    size: Option<(f32, f32)>,
    /// The axes (inline, block) that the container's type supports.
    axes: (bool, bool),
    /// The container's font size and line height (for `em` and `lh` in its
    /// queries).
    fonts: Fonts,
    /// The conditions evaluated against it, with their results.
    conditions: Vec<(Arc<ContainerCondition>, bool)>,
    /// True if container units read its size.
    units: bool,
}

/// What a style pass read of query containers (see the module comment).
#[derive(Clone, Debug, Default)]
pub struct ContainerLog {
    entries: HashMap<NodeId, LogEntry>,
    root_font_size: f32,
    viewport: (f32, f32),
}

impl ContainerLog {
    /// True if the styles read no container.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The containers that the styles read.
    pub fn containers(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.entries.keys().copied()
    }

    /// True if the styles stay right with the container sizes `sizes` of a
    /// new layout: for each container whose size changed, no unit read its
    /// size and every logged condition gives the same result.
    pub fn holds(&self, sizes: &ContainerSizes) -> bool {
        self.entries
            .iter()
            .all(|(&node, entry)| self.entry_holds(node, entry, sizes))
    }

    /// [`ContainerLog::holds`] for the container `node`.
    fn entry_holds(&self, node: NodeId, entry: &LogEntry, sizes: &ContainerSizes) -> bool {
        let new = sizes.get(node);
        if new == entry.size {
            return true;
        }
        if entry.units {
            return false;
        }
        let size = self.container_size(new, entry);
        entry
            .conditions
            .iter()
            .all(|(condition, result)| condition.evaluate(&size) == *result)
    }

    /// The logged containers for which [`ContainerLog::holds`] is not true
    /// with `sizes`: what their readers got is out of date.
    pub(crate) fn outdated(&self, sizes: &ContainerSizes) -> HashSet<NodeId> {
        self.entries
            .iter()
            .filter(|&(&node, entry)| !self.entry_holds(node, entry, sizes))
            .map(|(&node, _)| node)
            .collect()
    }

    /// Takes out the entries of `containers`, which no element reads any more.
    pub(crate) fn forget(&mut self, containers: &HashSet<NodeId>) {
        self.entries.retain(|node, _| !containers.contains(node));
    }

    /// Brings the log up to date after a targeted restyle whose walk read
    /// `walk`. The entries of the containers of `renewed` go first: all
    /// their readers were restyled, so `walk` has all their reads. So do
    /// those of the nodes for which `is_container` is false now. The other
    /// entries get the new reads and keep what may no longer be read (a later
    /// size change then restyles more readers than needed).
    pub(crate) fn renew(
        &mut self,
        walk: &ContainerLog,
        renewed: &HashSet<NodeId>,
        is_container: impl Fn(NodeId) -> bool,
    ) {
        self.entries
            .retain(|node, _| !renewed.contains(node) && is_container(*node));
        for (&node, read) in &walk.entries {
            let Some(entry) = self.entries.get_mut(&node) else {
                self.entries.insert(node, read.clone());
                continue;
            };
            entry.units |= read.units;
            let known: HashSet<(*const ContainerCondition, bool)> = entry
                .conditions
                .iter()
                .map(|(c, result)| (Arc::as_ptr(c), *result))
                .collect();
            for read in &read.conditions {
                // (Equal ones can come from a stylist that was built again.)
                if !known.contains(&(Arc::as_ptr(&read.0), read.1))
                    && !entry.conditions.contains(read)
                {
                    entry.conditions.push(read.clone());
                }
            }
        }
    }

    /// Sets the size of each logged container to `size(container)`: what a
    /// new pass with the current sizes records (ADR 0041 section 2).
    pub(crate) fn refresh_sizes(&mut self, size: impl Fn(NodeId) -> Option<(f32, f32)>) {
        for (&node, entry) in &mut self.entries {
            entry.size = size(node);
        }
    }

    /// True if this log records every read of `other` (the container, a
    /// unit read if `other` has one, and each condition with its result),
    /// and perhaps more. The sizes are not compared. The conditions are
    /// compared by value: the logs may be those of two stylists.
    fn holds_reads_of(&self, other: &ContainerLog) -> bool {
        other.entries.iter().all(|(node, b)| {
            self.entries.get(node).is_some_and(|a| {
                (a.units || !b.units)
                    && a.axes == b.axes
                    && a.fonts == b.fonts
                    && b.conditions
                        .iter()
                        .all(|(c, r)| a.conditions.iter().any(|(x, s)| x == c && s == r))
            })
        })
    }

    /// True if this log has all the reads of `other` with the same sizes: what
    /// a targeted restyle may leave against a full one. For the tests that
    /// compare them.
    pub(crate) fn same_or_wider(&self, other: &ContainerLog) -> bool {
        self.root_font_size == other.root_font_size
            && self.viewport == other.viewport
            && self.holds_reads_of(other)
            && other
                .entries
                .iter()
                .all(|(node, b)| self.entries.get(node).is_some_and(|a| a.size == b.size))
    }

    fn container_size(&self, size: Option<(f32, f32)>, entry: &LogEntry) -> ContainerSize {
        query_size(
            size,
            entry.axes,
            entry.fonts,
            self.root_font_size,
            self.viewport,
        )
    }
}

/// The font size and line height of a container, in px.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fonts {
    size: f32,
    line_height: f32,
}

impl Fonts {
    /// `normal` line height is 1.2 times the font size here (departure:
    /// the style crate has no font metrics; only `lh` in a query reads it).
    fn of(style: &ComputedStyle) -> Fonts {
        Fonts {
            size: style.font_size,
            line_height: style
                .line_height
                .resolve(style.font_size)
                .unwrap_or(style.font_size * 1.2),
        }
    }
}

/// True if the change of an element's style from `old` (`None` for an element
/// that had none) to `new` changes what the elements below read of it as a
/// query container: whether it is one, its names, its axes, whether its box
/// has a size for queries, and the font of its `em` and `lh`.
pub(crate) fn container_changed(old: Option<&ComputedStyle>, new: &ComputedStyle) -> bool {
    let old = old.filter(|old| old.is_query_container());
    let new = Some(new).filter(|new| new.is_query_container());
    match (old, new) {
        (None, None) => false,
        (Some(old), Some(new)) => {
            old.size_container_axes() != new.size_container_axes()
                || old.container_name != new.container_name
                || old.size_containment_applies() != new.size_containment_applies()
                || Fonts::of(old) != Fonts::of(new)
        }
        _ => true,
    }
}

/// The [`ContainerSize`] of a container for its queries.
fn query_size(
    size: Option<(f32, f32)>,
    (inline, block): (bool, bool),
    fonts: Fonts,
    root_font_size: f32,
    (viewport_width, viewport_height): (f32, f32),
) -> ContainerSize {
    ContainerSize {
        width: size.filter(|_| inline).map(|s| s.0),
        height: size.filter(|_| block).map(|s| s.1),
        vertical: false,
        font_size: fonts.size,
        line_height: fonts.line_height,
        root_font_size,
        viewport_width,
        viewport_height,
    }
}

/// A query container on the walk's stack.
struct Entry {
    node: NodeId,
    style: Arc<ComputedStyle>,
}

/// The container state of one style walk.
pub(crate) struct Containers<'a> {
    sizes: &'a ContainerSizes,
    stack: Vec<Entry>,
    /// The result of the lookup per (stack entry node, condition address):
    /// the node of the container, or `None`.
    lookups: HashMap<(NodeId, usize), Option<NodeId>>,
    /// The results per (container, condition address).
    results: HashMap<(NodeId, usize), bool>,
    /// The unit sizes per nearest container (the top of the stack).
    bases: HashMap<NodeId, ContainerBasis>,
    log: ContainerLog,
    viewport: ContainerBasis,
    /// True once a condition or a container unit read a container, until
    /// [`Containers::take_read`] (ADR 0041: the readers of a style pass).
    read: bool,
}

impl<'a> Containers<'a> {
    /// The state of a walk with the container sizes of the last layout.
    pub(crate) fn new(sizes: &'a ContainerSizes, env: &MediaEnvironment) -> Self {
        Containers {
            sizes,
            stack: Vec::new(),
            lookups: HashMap::new(),
            results: HashMap::new(),
            bases: HashMap::new(),
            log: ContainerLog {
                entries: HashMap::new(),
                root_font_size: env.root_font_size,
                viewport: (env.viewport_width, env.viewport_height),
            },
            viewport: ContainerBasis {
                width: env.viewport_width,
                height: env.viewport_height,
            },
            read: false,
        }
    }

    /// True if a condition or a container unit read a query container
    /// since the last call.
    pub(crate) fn take_read(&mut self) -> bool {
        std::mem::take(&mut self.read)
    }

    /// True if something read a query container since the last
    /// [`Containers::take_read`].
    pub(crate) fn has_read(&self) -> bool {
        self.read
    }

    /// Notes a read that the log has already (of a style from the sharing
    /// cache).
    pub(crate) fn note_read(&mut self) {
        self.read = true;
    }

    /// Sets the root font size (for `rem` in queries) once the root is
    /// styled.
    pub(crate) fn set_root_font_size(&mut self, size: f32) {
        self.log.root_font_size = size;
    }

    /// Pushes `node` if its style makes it a query container. Returns true
    /// if it pushed (the caller pops with [`Containers::pop`]).
    pub(crate) fn push(&mut self, node: NodeId, style: &Arc<ComputedStyle>) -> bool {
        if !style.is_query_container() {
            return false;
        }
        self.stack.push(Entry {
            node,
            style: Arc::clone(style),
        });
        true
    }

    /// Pops the top container if it is `node`.
    pub(crate) fn pop_if(&mut self, node: NodeId) {
        if self.stack.last().is_some_and(|e| e.node == node) {
            self.stack.pop();
        }
    }

    /// Leaves all query containers, for elements outside the walk's path.
    pub(crate) fn leave_all(&mut self) {
        self.stack.clear();
    }

    /// The nearest query container (the top of the stack), for the style
    /// sharing key.
    pub(crate) fn nearest(&self) -> Option<NodeId> {
        self.stack.last().map(|e| e.node)
    }

    /// What the walk read so far.
    pub(crate) fn log(&self) -> &ContainerLog {
        &self.log
    }

    /// Takes the log of the walk.
    pub(crate) fn take_log(&mut self) -> ContainerLog {
        std::mem::take(&mut self.log)
    }

    /// True if all conditions of a rule's chain are true for the element
    /// whose ancestors are on the stack.
    pub(crate) fn chain_matches(&mut self, chain: &[Arc<ContainerCondition>]) -> bool {
        chain.iter().all(|c| self.condition_matches(c))
    }

    fn condition_matches(&mut self, condition: &Arc<ContainerCondition>) -> bool {
        if condition.has_unknown() {
            return false;
        }
        let Some(index) = self.lookup(condition) else {
            return false;
        };
        self.read = true;
        let Some(entry) = self.stack.get(index) else {
            return false;
        };
        let node = entry.node;
        let key = (node, Arc::as_ptr(condition) as usize);
        if let Some(&result) = self.results.get(&key) {
            return result;
        }
        let style = &entry.style;
        let size = style
            .size_containment_applies()
            .then(|| self.sizes.get(node))
            .flatten();
        let axes = style.size_container_axes();
        let fonts = Fonts::of(style);
        let query = query_size(
            size,
            axes,
            fonts,
            self.log.root_font_size,
            self.log.viewport,
        );
        let result = condition.evaluate(&query);
        self.results.insert(key, result);
        let log = self.log_entry(node, size, axes, fonts);
        log.conditions.push((Arc::clone(condition), result));
        result
    }

    fn log_entry(
        &mut self,
        node: NodeId,
        size: Option<(f32, f32)>,
        axes: (bool, bool),
        fonts: Fonts,
    ) -> &mut LogEntry {
        self.log.entries.entry(node).or_insert_with(|| LogEntry {
            size,
            axes,
            fonts,
            conditions: Vec::new(),
            units: false,
        })
    }

    /// The index in the stack of the query container of `condition`.
    fn lookup(&mut self, condition: &Arc<ContainerCondition>) -> Option<usize> {
        let address = Arc::as_ptr(condition) as usize;
        let axes = condition.axes();
        let name_only = !condition.has_query();
        let mut visited: Vec<NodeId> = Vec::new();
        let mut found = None;
        for entry in self.stack.iter().rev() {
            if let Some(&known) = self.lookups.get(&(entry.node, address)) {
                found = known;
                break;
            }
            visited.push(entry.node);
            let style = &entry.style;
            let named = condition.name().is_none_or(|n| style.has_container_name(n));
            let supported = if name_only {
                true
            } else {
                // Every size container supports the inline axis.
                let (inline, block) = style.size_container_axes();
                let (_, need_block) = axes.logical(false);
                inline && (block || !need_block)
            };
            if named && supported {
                found = Some(entry.node);
                break;
            }
        }
        for node in visited {
            self.lookups.insert((node, address), found);
        }
        let node = found?;
        self.stack.iter().rposition(|e| e.node == node)
    }

    /// The sizes of the container units for an element whose ancestors are
    /// on the stack (and, for a pseudo-element, its originating element).
    pub(crate) fn unit_basis(&mut self) -> ContainerBasis {
        let Some(top) = self.nearest() else {
            return self.viewport;
        };
        self.read = true;
        if let Some(&basis) = self.bases.get(&top) {
            return basis;
        }
        let mut width = None;
        let mut height = None;
        let mut read = Vec::new();
        for entry in self.stack.iter().rev() {
            if width.is_some() && height.is_some() {
                break;
            }
            let style = &entry.style;
            if !style.size_containment_applies() {
                continue;
            }
            let (inline, block) = style.size_container_axes();
            let size = self.sizes.get(entry.node);
            let mut used = false;
            if inline && width.is_none() {
                width = Some(size.map(|s| s.0));
                used = true;
            }
            if block && height.is_none() {
                height = Some(size.map(|s| s.1));
                used = true;
            }
            if used {
                read.push((entry.node, size, (inline, block), Fonts::of(style)));
            }
        }
        for (node, size, axes, fonts) in read {
            self.log_entry(node, size, axes, fonts).units = true;
        }
        // A container without a size yet (no layout): the viewport, until
        // the next pass (the log asks for it).
        let basis = ContainerBasis {
            width: width.flatten().unwrap_or(self.viewport.width),
            height: height.flatten().unwrap_or(self.viewport.height),
        };
        self.bases.insert(top, basis);
        basis
    }
}

/// True if the component values have a dimension with a container query
/// unit (`cqw`, `cqh`, `cqi`, `cqb`, `cqmin`, `cqmax`), also inside
/// functions and blocks. The nesting of values is bounded by the parser.
pub(crate) fn has_container_units(values: &[ComponentValue]) -> bool {
    values.iter().any(|v| match v {
        ComponentValue::Dimension { unit, .. } => {
            unit.len() >= 3
                && unit
                    .get(..2)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("cq"))
                && crate::values::LengthUnit::from_name(unit)
                    .is_some_and(crate::values::LengthUnit::is_container_relative)
        }
        ComponentValue::Function(f) => has_container_units(&f.arguments),
        ComponentValue::Block(b) => has_container_units(&b.contents),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_units_are_found_in_functions() {
        let has = |css: &str| has_container_units(&swb_css::parse_component_values(css));
        assert!(has("10cqw"));
        assert!(has("calc(1px + 2CQMIN)"));
        assert!(has("var(--x, 3cqb)"));
        assert!(!has("10vw 3px"));
        assert!(!has("10cq"));
        assert!(!has("cqw"));
    }

    #[test]
    fn the_log_holds_until_a_result_or_a_unit_changes() {
        let condition = Arc::new(ContainerCondition::parse_str("(width > 300px)").unwrap());
        let mut log = ContainerLog {
            entries: HashMap::new(),
            root_font_size: 16.0,
            viewport: (800.0, 600.0),
        };
        let a = NodeId::DOCUMENT;
        log.entries.insert(
            a,
            LogEntry {
                size: None,
                axes: (true, false),
                fonts: Fonts {
                    size: 16.0,
                    line_height: 19.0,
                },
                conditions: vec![(Arc::clone(&condition), false)],
                units: false,
            },
        );
        let mut sizes = ContainerSizes::new();
        assert!(log.holds(&sizes));
        sizes.insert(a, 200.0, 0.0);
        assert!(log.holds(&sizes), "still false at 200px");
        sizes.insert(a, 400.0, 0.0);
        assert!(!log.holds(&sizes), "true at 400px");
        if let Some(entry) = log.entries.get_mut(&a) {
            entry.conditions.clear();
            entry.units = true;
        }
        assert!(!log.holds(&sizes), "units read the size");
    }

    /// A log of one container `node` with `conditions` (and their results)
    /// and `units`, at `size`.
    fn log_of(
        node: NodeId,
        size: Option<(f32, f32)>,
        conditions: &[(&Arc<ContainerCondition>, bool)],
        units: bool,
    ) -> ContainerLog {
        let mut log = ContainerLog {
            entries: HashMap::new(),
            root_font_size: 16.0,
            viewport: (800.0, 600.0),
        };
        log.entries.insert(
            node,
            LogEntry {
                size,
                axes: (true, false),
                fonts: Fonts {
                    size: 16.0,
                    line_height: 19.0,
                },
                conditions: conditions
                    .iter()
                    .map(|(c, r)| (Arc::clone(c), *r))
                    .collect(),
                units,
            },
        );
        log
    }

    #[test]
    fn a_log_holds_the_reads_of_a_log_with_fewer_reads() {
        let wide = Arc::new(ContainerCondition::parse_str("(width > 300px)").unwrap());
        let narrow = Arc::new(ContainerCondition::parse_str("(width < 100px)").unwrap());
        let a = NodeId::DOCUMENT;
        let size = Some((200.0, 0.0));
        let both = log_of(a, size, &[(&wide, false), (&narrow, false)], true);
        let one = log_of(a, size, &[(&narrow, false)], false);
        assert!(
            both.holds_reads_of(&one),
            "a subset of the conditions, no units"
        );
        assert!(
            !one.holds_reads_of(&both),
            "a condition and the units are missing"
        );
        // A condition with the other result is not held; an equal condition of
        // another stylist is.
        let flipped = log_of(a, size, &[(&narrow, true)], false);
        assert!(!both.holds_reads_of(&flipped));
        let copy = Arc::new(ContainerCondition::parse_str("(width < 100px)").unwrap());
        let other_object = log_of(a, size, &[(&copy, false)], false);
        assert!(both.holds_reads_of(&other_object));
        // A unit read is held only by a log with a unit read.
        let units = log_of(a, size, &[], true);
        assert!(both.holds_reads_of(&units));
        assert!(!one.holds_reads_of(&units));
        // Another container is not held; the sizes are not compared.
        let b = NodeId::from_index(7).expect("a valid index");
        assert!(!both.holds_reads_of(&log_of(b, size, &[], false)));
        assert!(both.holds_reads_of(&log_of(a, Some((900.0, 0.0)), &[(&narrow, false)], false)));
    }

    #[test]
    fn a_log_holds_no_reads_of_a_container_with_other_axes_or_fonts() {
        let a = NodeId::DOCUMENT;
        let log = log_of(a, None, &[], false);
        let mut axes = log_of(a, None, &[], false);
        if let Some(entry) = axes.entries.get_mut(&a) {
            entry.axes = (true, true);
        }
        assert!(!log.holds_reads_of(&axes));
        let mut fonts = log_of(a, None, &[], false);
        if let Some(entry) = fonts.entries.get_mut(&a) {
            entry.fonts.size = 20.0;
        }
        assert!(!log.holds_reads_of(&fonts));
    }

    #[test]
    fn a_wider_log_has_the_reads_and_the_sizes_of_the_other() {
        let wide = Arc::new(ContainerCondition::parse_str("(width > 300px)").unwrap());
        let a = NodeId::DOCUMENT;
        let full = log_of(a, Some((200.0, 0.0)), &[], false);
        let targeted = log_of(a, Some((200.0, 0.0)), &[(&wide, false)], false);
        assert!(targeted.same_or_wider(&full));
        assert!(!full.same_or_wider(&targeted), "the condition is missing");
        let resized = log_of(a, Some((250.0, 0.0)), &[(&wide, false)], false);
        assert!(!resized.same_or_wider(&full), "another size");
        let mut viewport = targeted.clone();
        viewport.viewport = (1024.0, 768.0);
        assert!(!viewport.same_or_wider(&full), "another viewport");
        let mut root_font = targeted;
        root_font.root_font_size = 20.0;
        assert!(!root_font.same_or_wider(&full), "another root font size");
    }
}
