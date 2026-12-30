//! The registry of mutation observers (DOM §4.3,
//! <https://dom.spec.whatwg.org/#mutation-observers>; ADR 0028 sections 3
//! and 13): the registered observers of the nodes, the transient registered
//! observers of removed nodes, and the records that wait for their delivery.
//!
//! It holds only Rust data (node ids, names, old values), so a document
//! can keep it as its mutation sink ([`Sink`]) while the document is lent
//! to a script runtime. The JavaScript objects (`MutationObserver`,
//! `MutationRecord`) are made at delivery (`mutation_observer.rs`).
//!
//! The registry belongs to the agent (HTML has one mutation observer microtask
//! per agent), so an observer can have nodes of several documents of the
//! runtime; a node is its document and its id ([`Place`]).
//!
//! The sink of a document is installed at the first `observe()` of one of its
//! nodes: until then the document reports nothing and a parse costs nothing
//! extra.
//!
//! Limits (ADR 0028 section 16): [`MAX_RECORDS`] records and
//! [`MAX_RECORD_BYTES`] bytes of record data wait at most; later records are
//! dropped with one warning, so a script that changes the tree in a loop
//! without yielding cannot fill the memory. At most [`MAX_TRANSIENTS`]
//! transient registered observers exist; later ones are not made (with one
//! warning). The work of the sink (nodes visited, registrations made) is
//! counted ([`Registry::take_overdue`]): the host charges it to the time
//! limit of the task, because native work does not tick the countdown of
//! the VM.

use crate::page_budget::{ByteCount, ByteShare};
use crate::state::Place;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use swb_dom::{Change, Document, MutationSink, NodeId, QualName};

/// The most records that wait for delivery, over all observers. The
/// delivery of a full queue makes the JavaScript objects of every record
/// and must fit in the heap of the runtime with room for the callback.
/// Measured with a heap of 256 MiB (a callback that reads `type`,
/// `target`, `addedNodes` and the first added node of every record):
/// 150,000 records are delivered and 200,000 reach the heap limit, so a
/// record costs about 1.4 KB with the objects of its node lists. The heap
/// is 512 MiB since M20 step 3a; the bound was not raised, so it leaves
/// more room. The bound is [`MAX_RECORD_BYTES`] over [`RECORD_COST`].
pub(crate) const MAX_RECORDS: usize = 131_072;

/// The most bytes that the waiting records hold (old values, names, node
/// lists, and a fixed cost per record), over all observers: in the top level's
/// runtime, and in the runtimes of the page's frames together.
pub(crate) const MAX_RECORD_BYTES: usize = 128 << 20;

/// The fixed cost of a record in [`MAX_RECORD_BYTES`]: the Rust record and
/// the `MutationRecord` object with its data that the delivery makes, with
/// room for the two node lists that a callback may read.
const RECORD_COST: usize = 1024;

/// The most transient registered observers that exist at once.
pub(crate) const MAX_TRANSIENTS: usize = 500_000;

/// The work units (nodes visited, registrations made) after which the host
/// checks the time limit of the task.
const WORK_PER_CHECK: usize = 4096;

/// The kind of a record (`MutationRecord.type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    ChildList,
    Attributes,
    CharacterData,
}

impl Kind {
    /// The value of `MutationRecord.type`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::ChildList => "childList",
            Kind::Attributes => "attributes",
            Kind::CharacterData => "characterData",
        }
    }
}

/// The options of a registration (`MutationObserverInit` after the
/// defaults of `observe()`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) child_list: bool,
    pub(crate) attributes: bool,
    pub(crate) character_data: bool,
    pub(crate) subtree: bool,
    pub(crate) attribute_old_value: bool,
    pub(crate) character_data_old_value: bool,
    pub(crate) attribute_filter: Option<Vec<String>>,
}

/// A mutation record, as Rust data.
#[derive(Clone, Debug)]
pub(crate) struct Record {
    /// The document of the nodes of the record, when it was queued.
    pub(crate) document: u32,
    pub(crate) kind: Kind,
    pub(crate) target: NodeId,
    pub(crate) added: Vec<NodeId>,
    pub(crate) removed: Vec<NodeId>,
    pub(crate) previous_sibling: Option<NodeId>,
    pub(crate) next_sibling: Option<NodeId>,
    pub(crate) attribute_name: Option<String>,
    pub(crate) attribute_namespace: Option<String>,
    pub(crate) old_value: Option<String>,
}

impl Record {
    /// What the record costs in [`MAX_RECORD_BYTES`].
    fn cost(&self) -> usize {
        RECORD_COST
            + size_of::<NodeId>() * (self.added.len() + self.removed.len())
            + self.attribute_name.as_ref().map_or(0, String::len)
            + self.attribute_namespace.as_ref().map_or(0, String::len)
            + self.old_value.as_ref().map_or(0, String::len)
    }
}

/// A registered observer in the list of a node: a regular one, made by
/// `observe()`, or a transient one (`source` is the node of the regular
/// registration it came from).
#[derive(Clone, Debug)]
struct Registration {
    observer: u32,
    options: Rc<Options>,
    source: Option<Place>,
}

/// What the registry knows about one observer.
#[derive(Debug, Default)]
struct Entry {
    /// The queue of records.
    records: Vec<Record>,
    /// The nodes with a regular registration of the observer (the
    /// observer's "node list").
    nodes: HashSet<Place>,
    /// The nodes with a transient registered observer of it.
    transient_nodes: HashSet<Place>,
}

/// The registered observers of all nodes and the queues of all observers.
#[derive(Debug, Default)]
pub(crate) struct Registry {
    nodes: HashMap<Place, Vec<Registration>>,
    /// The observers that have registrations, by number (creation order).
    entries: BTreeMap<u32, Entry>,
    /// The observers with records or transient registrations: the ones
    /// that "notify mutation observers" visits, in creation order.
    notify: BTreeSet<u32>,
    waiting: usize,
    waiting_bytes: ByteShare,
    /// The transient registered observers that exist.
    transients: usize,
    /// True when the runtime stopped or went: a document's sink outlives it, and no
    /// script can read a record any more.
    closed: bool,
    warned: bool,
    warned_transients: bool,
    /// Work units since the host last charged them.
    work: usize,
    /// A record was queued: the host queues the mutation observer
    /// microtask (DOM "queue a mutation observer microtask").
    microtask_wanted: bool,
    /// Set when the host must look at the registry after the current call:
    /// a record was queued or the work is overdue.
    request: Rc<Cell<bool>>,
}

/// The registry as the document's sink and the binding state share it.
pub(crate) type Shared = Rc<RefCell<Registry>>;

/// The mutation sink of a document: a dispatcher. It reports each change to
/// the registry of mutation observers (which returns at once while no node is
/// observed) and to the custom element reactions of the agent (which act
/// only while the agent has a definition and the arena has held an element
/// with a custom element name). ADR 0035 section 7.
pub(crate) struct Sink {
    /// The registry of the agent.
    pub(crate) registry: Shared,
    /// The custom element reactions of the agent.
    pub(crate) reactions: Rc<RefCell<crate::custom_elements::Reactions>>,
    /// The key of the document.
    pub(crate) document: u32,
    /// The cell that asks the host to look at the registry and the
    /// reactions after the current call.
    pub(crate) request: Rc<Cell<bool>>,
}

impl MutationSink for Sink {
    fn change(&mut self, doc: &Document, change: &Change<'_>) {
        self.registry
            .borrow_mut()
            .change(self.document, doc, change);
        let mut reactions = self.reactions.borrow_mut();
        if !reactions.has_definitions() {
            return;
        }
        let attention = match *change {
            Change::Children {
                parent,
                added,
                removed,
                ..
            } => reactions.on_children(self.document, doc, parent, added, removed),
            Change::Attribute {
                element,
                name,
                old_value,
            } => reactions.on_attribute(self.document, doc, element, name, old_value),
            // The sink never gets these (`swb_dom::Change::TopLayer`).
            Change::Text { .. } | Change::TopLayer { .. } => false,
        };
        if attention {
            self.request.set(true);
        }
        if reactions.take_parser_wanted() {
            // A change of the parser (ADR 0035 section 8): its reactions run
            // before the next token.
            doc.request_parser_pause();
        }
    }

    fn adopted(&mut self, doc: &Document, node: NodeId, old_document: NodeId) {
        let mut reactions = self.reactions.borrow_mut();
        if reactions.has_definitions()
            && reactions.on_adopted(self.document, doc, node, old_document)
        {
            self.request.set(true);
        }
        if reactions.take_parser_wanted() {
            doc.request_parser_pause();
        }
    }
}

impl Registry {
    /// A registry that sets `request` when a record is queued.
    pub(crate) fn new(request: Rc<Cell<bool>>) -> Registry {
        Registry {
            request,
            ..Registry::default()
        }
    }

    /// The cell that asks the host to look at the registry (and, for the
    /// document's sink, at the custom element reactions) after the call.
    pub(crate) fn request(&self) -> Rc<Cell<bool>> {
        Rc::clone(&self.request)
    }

    /// The bytes of the waiting records count in `page`, the count of a group of runtimes.
    /// For a registry without records.
    pub(crate) fn join_page(&mut self, page: &ByteCount) {
        self.waiting_bytes = ByteShare::new(page);
    }

    /// No script can read records any more: those that wait go, and no more come.
    pub(crate) fn close(&mut self) {
        self.closed = true;
        for entry in self.entries.values_mut() {
            entry.records.clear();
        }
        self.notify.clear();
        self.waiting = 0;
        self.waiting_bytes.clear();
    }

    /// The `observe()` algorithm of DOM §4.3.2, after the checks of its
    /// arguments: registers observer `observer` at `node`, or replaces the
    /// options of its registration there.
    pub(crate) fn observe(&mut self, observer: u32, node: Place, options: Options) {
        let options = Rc::new(options);
        self.entries.entry(observer).or_default();
        let existing = self.nodes.get_mut(&node).and_then(|list| {
            list.iter_mut()
                .find(|r| r.observer == observer && r.source.is_none())
        });
        if let Some(existing) = existing {
            existing.options = options;
            self.remove_transients(observer, node);
            return;
        }
        self.nodes.entry(node).or_default().push(Registration {
            observer,
            options,
            source: None,
        });
        if let Some(entry) = self.entries.get_mut(&observer) {
            entry.nodes.insert(node);
        }
    }

    /// Removes the transient registered observers of `observer` whose
    /// source is the registration at `source`.
    fn remove_transients(&mut self, observer: u32, source: Place) {
        let Some(entry) = self.entries.get_mut(&observer) else {
            return;
        };
        let transient_nodes = std::mem::take(&mut entry.transient_nodes);
        let mut kept = HashSet::new();
        for transient in transient_nodes {
            let Some(list) = self.nodes.get_mut(&transient) else {
                continue;
            };
            let before = list.len();
            list.retain(|r| !(r.observer == observer && r.source == Some(source)));
            self.transients -= before - list.len();
            self.work += 1;
            if list.iter().any(|r| r.observer == observer) {
                kept.insert(transient);
            }
            if list.is_empty() {
                self.nodes.remove(&transient);
            }
        }
        self.check_work();
        if let Some(entry) = self.entries.get_mut(&observer) {
            entry.transient_nodes = kept;
        }
    }

    /// `disconnect()`: removes all registrations of the observer and
    /// empties its queue.
    pub(crate) fn disconnect(&mut self, observer: u32) {
        let Some(entry) = self.entries.remove(&observer) else {
            return;
        };
        for node in entry.nodes.iter().chain(&entry.transient_nodes) {
            if let Some(list) = self.nodes.get_mut(node) {
                let transient =
                    |list: &[Registration]| list.iter().filter(|r| r.source.is_some()).count();
                let before = transient(list);
                list.retain(|r| r.observer != observer);
                self.transients -= before - transient(list);
                if list.is_empty() {
                    self.nodes.remove(node);
                }
            }
        }
        for record in &entry.records {
            self.waiting -= 1;
            self.waiting_bytes.remove(record.cost() as u64);
        }
        self.notify.remove(&observer);
    }

    /// True if the observer has registrations.
    #[cfg(test)]
    pub(crate) fn is_registered(&self, observer: u32) -> bool {
        self.entries
            .get(&observer)
            .is_some_and(|entry| !entry.nodes.is_empty())
    }

    /// `takeRecords()`: empties the queue and returns its records.
    pub(crate) fn take_records(&mut self, observer: u32) -> Vec<Record> {
        let Some(entry) = self.entries.get_mut(&observer) else {
            return Vec::new();
        };
        let records = std::mem::take(&mut entry.records);
        for record in &records {
            self.waiting -= 1;
            self.waiting_bytes.remove(record.cost() as u64);
        }
        if entry.transient_nodes.is_empty() {
            self.notify.remove(&observer);
        }
        records
    }

    /// The start of "notify mutation observers": the observers with records
    /// or transient registrations, in creation order. A record that a
    /// callback queues for an observer of the set is delivered in that
    /// observer's turn (measured: `o2` gets the record that the callback of
    /// `o1` caused, together with its own).
    pub(crate) fn take_notify_set(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.notify).into_iter().collect()
    }

    /// The turn of one observer of the notify set: empties its queue (the
    /// callbacks of the observers before it may have added records), removes
    /// its transient registered observers, and returns the records.
    pub(crate) fn take_for_notification(&mut self, observer: u32) -> Vec<Record> {
        let Some(entry) = self.entries.get_mut(&observer) else {
            return Vec::new();
        };
        let records = std::mem::take(&mut entry.records);
        let transient_nodes = std::mem::take(&mut entry.transient_nodes);
        for record in &records {
            self.waiting -= 1;
            self.waiting_bytes.remove(record.cost() as u64);
        }
        for node in transient_nodes {
            if let Some(list) = self.nodes.get_mut(&node) {
                let before = list.len();
                list.retain(|r| !(r.observer == observer && r.source.is_some()));
                self.transients -= before - list.len();
                if list.is_empty() {
                    self.nodes.remove(&node);
                }
            }
        }
        self.work += 1;
        records
    }

    /// Puts observers back into the notify set: a termination ended the
    /// delivery before their turn. The records stay queued and the next
    /// delivery takes them.
    pub(crate) fn restore_notify(&mut self, observers: &[u32]) {
        for observer in observers {
            if self.entries.contains_key(observer) {
                self.notify.insert(*observer);
            }
        }
    }

    /// Asks for the mutation observer microtask (if records wait).
    pub(crate) fn want_microtask(&mut self) {
        if !self.notify.is_empty() {
            self.microtask_wanted = true;
            self.request.set(true);
        }
    }

    /// What the host must do after the current call: whether to queue the
    /// mutation observer microtask, and whether the work of the registry
    /// since the last charge is large enough to check the time limit.
    pub(crate) fn take_signals(&mut self) -> (bool, bool) {
        self.request.set(false);
        let microtask = std::mem::take(&mut self.microtask_wanted);
        let overdue = self.work >= WORK_PER_CHECK;
        if overdue {
            self.work = 0;
        }
        (microtask, overdue)
    }

    /// Counts work; asks the host to check the time limit when it is large.
    fn check_work(&mut self) {
        if self.work >= WORK_PER_CHECK {
            self.request.set(true);
        }
    }

    /// True if a record or a transient registration waits for the
    /// notification.
    #[cfg(test)]
    pub(crate) fn has_notifications(&self) -> bool {
        !self.notify.is_empty()
    }

    /// The number of records that wait.
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.waiting
    }

    /// The nodes of `pairs` (old id, new id) went from the document `from` to
    /// the document `to`: their registrations go with them (measured). True if
    /// one of them has one, so that the new document needs its sink.
    pub(crate) fn move_nodes(&mut self, from: u32, to: u32, pairs: &[(NodeId, NodeId)]) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let mut any = false;
        let mut sources: HashMap<(u32, Place), Place> = HashMap::new();
        for &(old, new) in pairs {
            let (before, after) = (Place::new(from, old), Place::new(to, new));
            let Some(list) = self.nodes.remove(&before) else {
                continue;
            };
            any = true;
            for registration in &list {
                let observer = registration.observer;
                let Some(entry) = self.entries.get_mut(&observer) else {
                    continue;
                };
                if registration.source.is_none() {
                    if entry.nodes.remove(&before) {
                        entry.nodes.insert(after);
                    }
                    sources.insert((observer, before), after);
                } else if entry.transient_nodes.remove(&before) {
                    entry.transient_nodes.insert(after);
                }
            }
            self.nodes.insert(after, list);
        }
        self.sources_moved(&sources);
        any
    }

    /// The observers without a record whose registrations are all on nodes of the document
    /// `document`, with these nodes.
    pub(crate) fn observers_in(&self, document: u32) -> Vec<(u32, Vec<NodeId>)> {
        let quiet = self.entries.iter().filter(|(_, e)| e.records.is_empty());
        quiet
            .filter_map(|(id, entry)| {
                let places = entry.nodes.iter().chain(&entry.transient_nodes);
                let nodes = places.map(|place| (place.key == document).then_some(place.node));
                Some((*id, nodes.collect::<Option<Vec<_>>>()?))
            })
            .collect()
    }

    /// Adds the nodes of the document `document` that the waiting records name.
    pub(crate) fn waiting_nodes(&self, document: u32, nodes: &mut HashSet<NodeId>) {
        let records = self.entries.values().flat_map(|entry| &entry.records);
        for record in records.filter(|record| record.document == document) {
            nodes.insert(record.target);
            nodes.extend(record.added.iter().chain(&record.removed));
            nodes.extend(record.previous_sibling.iter().chain(&record.next_sibling));
        }
    }

    /// Ends the registrations of the nodes of the document `document` that left its arena
    /// `dom`. Returns the observers that have none left; they are gone.
    pub(crate) fn drop_gone(&mut self, document: u32, dom: &Document) -> Vec<u32> {
        let gone = |place: &&Place| place.key == document && !dom.has(place.node);
        let gone: Vec<Place> = self.nodes.keys().filter(gone).copied().collect();
        let mut touched = BTreeSet::new();
        for place in gone {
            for registration in self.nodes.remove(&place).into_iter().flatten() {
                touched.insert(registration.observer);
                let transient = registration.source.is_some();
                self.transients -= usize::from(transient);
                if let Some(entry) = self.entries.get_mut(&registration.observer) {
                    let nodes = if transient {
                        &mut entry.transient_nodes
                    } else {
                        &mut entry.nodes
                    };
                    nodes.remove(&place);
                }
            }
        }
        let is_empty = |observer: &u32| {
            self.entries.get(observer).is_some_and(|entry| {
                entry.nodes.is_empty()
                    && entry.transient_nodes.is_empty()
                    && entry.records.is_empty()
            })
        };
        let ended: Vec<u32> = touched.into_iter().filter(is_empty).collect();
        for &observer in &ended {
            self.disconnect(observer);
        }
        ended
    }

    /// Regular registrations moved (`sources`: the observer and the place before,
    /// and the place now): the transient registrations of those observers name
    /// the new places. One walk over each observer's transients, so the cost
    /// follows the transients and not the moved nodes times the transients.
    fn sources_moved(&mut self, sources: &HashMap<(u32, Place), Place>) {
        let observers: HashSet<u32> = sources.keys().map(|&(observer, _)| observer).collect();
        for observer in observers {
            let Some(entry) = self.entries.get(&observer) else {
                continue;
            };
            for place in &entry.transient_nodes {
                for registration in self.nodes.get_mut(place).into_iter().flatten() {
                    if registration.observer == observer
                        && let Some(source) = registration.source
                        && let Some(&now) = sources.get(&(observer, source))
                    {
                        registration.source = Some(now);
                    }
                }
            }
        }
    }

    /// One change of a document (DOM "queue a mutation record" and, for
    /// removed nodes, the transient registered observers of "remove").
    fn change(&mut self, document: u32, doc: &Document, change: &Change<'_>) {
        if self.nodes.is_empty() {
            return;
        }
        match *change {
            Change::Children {
                parent,
                added,
                removed,
                prev_sibling,
                next_sibling,
            } => {
                if !removed.is_empty() {
                    self.add_transients(document, doc, parent, removed);
                }
                self.queue(document, doc, Kind::ChildList, parent, None, |record| {
                    record.added = added.to_vec();
                    record.removed = removed.to_vec();
                    record.previous_sibling = prev_sibling;
                    record.next_sibling = next_sibling;
                });
            }
            Change::Attribute {
                element,
                name,
                old_value,
            } => self.queue(
                document,
                doc,
                Kind::Attributes,
                element,
                Some(name),
                |record| {
                    record.attribute_name = Some(name.local.to_string());
                    record.attribute_namespace = namespace_of(name);
                    record.old_value = old_value.map(str::to_owned);
                },
            ),
            Change::Text { node, old_value } => {
                self.queue(document, doc, Kind::CharacterData, node, None, |record| {
                    record.old_value = old_value.map(str::to_owned);
                });
            }
            // No mutation record: no attribute or child changed.
            Change::TopLayer { .. } => {}
        }
    }

    /// "Queue a mutation record" of `kind` for `target`: finds the
    /// interested observers on the inclusive ancestors and queues a record
    /// (made by `fill`) at each.
    fn queue(
        &mut self,
        document: u32,
        doc: &Document,
        kind: Kind,
        target: NodeId,
        attribute: Option<&QualName>,
        fill: impl Fn(&mut Record),
    ) {
        // (observer, whether its record gets the old value)
        let mut interested: Vec<(u32, bool)> = Vec::new();
        let mut node = Some(target);
        let mut visited = 0;
        while let Some(current) = node {
            visited += 1;
            if let Some(list) = self.nodes.get(&Place::new(document, current)) {
                visited += list.len();
                for registration in list {
                    if wants(&registration.options, kind, current == target, attribute) {
                        let old = match kind {
                            Kind::Attributes => registration.options.attribute_old_value,
                            Kind::CharacterData => registration.options.character_data_old_value,
                            Kind::ChildList => false,
                        };
                        interested.push((registration.observer, old));
                    }
                }
            }
            node = doc.parent(current);
        }
        self.work += visited;
        self.check_work();
        if interested.is_empty() {
            return;
        }
        // One record for an observer that registered more than once on the
        // chain; it gets the old value if any of its registrations asks.
        interested.sort_unstable_by_key(|&(observer, _)| observer);
        interested.dedup_by(|next, kept| {
            let same = next.0 == kept.0;
            if same {
                kept.1 |= next.1;
            }
            same
        });
        let mut proto = Record {
            document,
            kind,
            target,
            added: Vec::new(),
            removed: Vec::new(),
            previous_sibling: None,
            next_sibling: None,
            attribute_name: None,
            attribute_namespace: None,
            old_value: None,
        };
        fill(&mut proto);
        let full_cost = proto.cost();
        let old_bytes = proto.old_value.as_ref().map_or(0, String::len);
        for (observer, old) in interested {
            // Check the limits before the copy: with a full queue, a change
            // seen by many observers must not copy a long old value for each.
            let cost = if old {
                full_cost
            } else {
                full_cost - old_bytes
            };
            if !self.take_room(cost) {
                continue;
            }
            let mut record = proto.clone();
            if !old {
                record.old_value = None;
            }
            self.push(observer, record, cost);
        }
    }

    /// Takes room for a record of `cost` in the limits; else warns once.
    fn take_room(&mut self, cost: usize) -> bool {
        if self.closed {
            return false;
        }
        if self.waiting < MAX_RECORDS
            && self
                .waiting_bytes
                .try_add(cost as u64, MAX_RECORD_BYTES as u64)
        {
            self.waiting += 1;
            return true;
        }
        if !self.warned {
            self.warned = true;
            log::warn!(
                "{} mutation records wait for delivery; further records are dropped",
                self.waiting
            );
        }
        false
    }

    /// Appends a record to the queue of an observer. Its `cost` has its room
    /// ([`Registry::take_room`]).
    fn push(&mut self, observer: u32, record: Record, cost: usize) {
        let Some(entry) = self.entries.get_mut(&observer) else {
            self.waiting -= 1;
            self.waiting_bytes.remove(cost as u64);
            return;
        };
        entry.records.push(record);
        self.notify.insert(observer);
        self.microtask_wanted = true;
        self.request.set(true);
    }

    /// The transient registered observers of "remove": each removed node
    /// gets one for each registered observer with `subtree` on the
    /// inclusive ancestors of `parent`.
    fn add_transients(
        &mut self,
        document: u32,
        doc: &Document,
        parent: NodeId,
        removed: &[NodeId],
    ) {
        if self.transients >= MAX_TRANSIENTS {
            return;
        }
        let mut sources: Vec<Registration> = Vec::new();
        let mut node = Some(parent);
        let mut visited = 0;
        while let Some(current) = node {
            visited += 1;
            if let Some(list) = self.nodes.get(&Place::new(document, current)) {
                visited += list.len();
                for registration in list.iter().filter(|r| r.options.subtree) {
                    sources.push(Registration {
                        observer: registration.observer,
                        options: registration.options.clone(),
                        source: Some(registration.source.unwrap_or(Place::new(document, current))),
                    });
                }
            }
            node = doc.parent(current);
        }
        self.work += visited;
        for source in sources {
            self.work += removed.len();
            self.check_work();
            for &gone in removed {
                if self.transients >= MAX_TRANSIENTS {
                    if !self.warned_transients {
                        self.warned_transients = true;
                        log::warn!(
                            "{} transient registered observers exist; further ones are not made",
                            self.transients
                        );
                    }
                    return;
                }
                let list = self.nodes.entry(Place::new(document, gone)).or_default();
                let duplicate = list.iter().any(|r| {
                    r.observer == source.observer
                        && r.source == source.source
                        && r.options == source.options
                });
                if duplicate {
                    continue;
                }
                list.push(source.clone());
                self.transients += 1;
                if let Some(entry) = self.entries.get_mut(&source.observer) {
                    entry.transient_nodes.insert(Place::new(document, gone));
                    self.notify.insert(source.observer);
                }
            }
        }
    }
}

/// True if an observer with `options` is interested in a record of `kind`
/// whose target is the registration's node (`at_target`) or a descendant.
fn wants(options: &Options, kind: Kind, at_target: bool, attribute: Option<&QualName>) -> bool {
    if !at_target && !options.subtree {
        return false;
    }
    match kind {
        Kind::ChildList => options.child_list,
        Kind::CharacterData => options.character_data,
        Kind::Attributes => {
            if !options.attributes {
                return false;
            }
            match (&options.attribute_filter, attribute) {
                (Some(filter), Some(name)) => {
                    namespace_of(name).is_none() && filter.iter().any(|f| **f == *name.local)
                }
                _ => true,
            }
        }
    }
}

/// `MutationRecord.attributeNamespace`: the namespace URL, or none.
fn namespace_of(name: &QualName) -> Option<String> {
    let ns: &str = &name.ns;
    (!ns.is_empty()).then(|| ns.to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering::Relaxed;

    use super::*;

    fn options(child_list: bool, subtree: bool) -> Options {
        Options {
            child_list,
            subtree,
            ..Options::default()
        }
    }

    #[test]
    fn a_registration_is_replaced_by_a_second_observe() {
        let mut registry = Registry::new(Rc::new(Cell::new(false)));
        let node = Place::new(0, NodeId::DOCUMENT);
        registry.observe(1, node, options(true, false));
        registry.observe(1, node, options(true, true));
        assert_eq!(registry.nodes[&node].len(), 1);
        assert!(registry.nodes[&node][0].options.subtree);
        registry.disconnect(1);
        assert!(registry.nodes.is_empty());
        assert!(!registry.is_registered(1));
    }

    #[test]
    fn waiting_records_are_bounded() {
        let request = Rc::new(Cell::new(false));
        let mut registry = Registry::new(request.clone());
        let doc = Document::new();
        registry.observe(
            1,
            Place::new(0, NodeId::DOCUMENT),
            Options {
                character_data: true,
                character_data_old_value: true,
                ..Options::default()
            },
        );
        let change = Change::Text {
            node: NodeId::DOCUMENT,
            old_value: None,
        };
        for _ in 0..MAX_RECORDS + 10 {
            registry.change(0, &doc, &change);
        }
        assert_eq!(registry.waiting(), MAX_RECORDS);
        assert!(request.get());
        assert_eq!(registry.take_records(1).len(), MAX_RECORDS);
        assert_eq!(registry.waiting(), 0);
        // The byte budget: records with a long old value.
        let long = "y".repeat(1 << 20);
        let change = Change::Text {
            node: NodeId::DOCUMENT,
            old_value: Some(&long),
        };
        for _ in 0..200 {
            registry.change(0, &doc, &change);
        }
        assert!(registry.waiting() <= MAX_RECORD_BYTES / (1 << 20));
        assert!(registry.waiting() >= 100);
    }

    #[test]
    fn transient_registrations_are_bounded_and_released() {
        let mut registry = Registry::new(Rc::new(Cell::new(false)));
        let doc = Document::new();
        registry.observe(1, Place::new(0, NodeId::DOCUMENT), options(true, true));
        let gone: Vec<NodeId> = (1..=MAX_TRANSIENTS + 10)
            .filter_map(NodeId::from_index)
            .collect();
        registry.change(
            0,
            &doc,
            &Change::Children {
                parent: NodeId::DOCUMENT,
                added: &[],
                removed: &gone,
                prev_sibling: None,
                next_sibling: None,
            },
        );
        assert_eq!(registry.transients, MAX_TRANSIENTS);
        // Work was counted: the host is asked to check the time limit once.
        assert!(registry.take_signals().1);
        assert!(!registry.take_signals().1);
        let records = registry.take_for_notification(1);
        assert_eq!(records.len(), 1);
        assert_eq!(registry.transients, 0);
        registry.disconnect(1);
        assert!(registry.nodes.is_empty());
    }

    #[test]
    fn restore_notify_keeps_the_observers_that_did_not_get_their_turn() {
        let mut registry = Registry::new(Rc::new(Cell::new(false)));
        let doc = Document::new();
        for observer in [1, 2] {
            registry.observe(
                observer,
                Place::new(0, NodeId::DOCUMENT),
                options(true, false),
            );
        }
        registry.change(
            0,
            &doc,
            &Change::Children {
                parent: NodeId::DOCUMENT,
                added: &[],
                removed: &[],
                prev_sibling: None,
                next_sibling: None,
            },
        );
        let set = registry.take_notify_set();
        assert_eq!(set, vec![1, 2]);
        assert_eq!(registry.take_for_notification(1).len(), 1);
        registry.restore_notify(&set[1..]);
        assert_eq!(registry.take_notify_set(), vec![2]);
        assert_eq!(registry.take_for_notification(2).len(), 1);
    }

    #[test]
    fn disconnect_drops_the_queue() {
        let mut registry = Registry::new(Rc::new(Cell::new(false)));
        let doc = Document::new();
        registry.observe(
            1,
            Place::new(0, NodeId::DOCUMENT),
            Options {
                character_data: true,
                ..Options::default()
            },
        );
        registry.change(
            0,
            &doc,
            &Change::Text {
                node: NodeId::DOCUMENT,
                old_value: None,
            },
        );
        assert_eq!(registry.waiting(), 1);
        assert!(registry.has_notifications());
        registry.disconnect(1);
        assert_eq!(registry.waiting(), 0);
        assert_eq!(registry.waiting_bytes.mine(), 0);
        assert_eq!(registry.take_notify_set(), Vec::<u32>::new());
    }

    /// A document's sink outlives its runtime: the records of a runtime that stopped or
    /// went must not stay in the budget of the page's frames.
    #[test]
    fn a_closed_registry_gives_its_bytes_back_and_takes_no_more() {
        let page = ByteCount::default();
        let mut registry = Registry::default();
        registry.join_page(&page);
        let doc = Document::new();
        registry.observe(
            1,
            Place::new(0, NodeId::DOCUMENT),
            Options {
                character_data: true,
                ..Options::default()
            },
        );
        let change = Change::Text {
            node: NodeId::DOCUMENT,
            old_value: None,
        };
        registry.change(0, &doc, &change);
        assert_eq!(registry.waiting(), 1);
        assert!(page.load(Relaxed) > 0);
        registry.close();
        assert_eq!((registry.waiting(), page.load(Relaxed)), (0, 0));
        assert_eq!(registry.take_notify_set(), Vec::<u32>::new());
        registry.change(0, &doc, &change);
        assert_eq!((registry.waiting(), page.load(Relaxed)), (0, 0));
    }

    #[test]
    fn wants_follows_the_options() {
        let o = options(true, false);
        assert!(wants(&o, Kind::ChildList, true, None));
        assert!(!wants(&o, Kind::ChildList, false, None));
        assert!(!wants(&o, Kind::Attributes, true, None));
        let filtered = Options {
            attributes: true,
            attribute_filter: Some(vec!["id".to_owned()]),
            ..Options::default()
        };
        let id = QualName::new(None, swb_dom::ns!(), swb_dom::LocalName::from("id"));
        let title = QualName::new(None, swb_dom::ns!(), swb_dom::LocalName::from("title"));
        let xlink_id = QualName::new(None, swb_dom::ns!(xlink), swb_dom::LocalName::from("id"));
        assert!(wants(&filtered, Kind::Attributes, true, Some(&id)));
        assert!(!wants(&filtered, Kind::Attributes, true, Some(&title)));
        assert!(!wants(&filtered, Kind::Attributes, true, Some(&xlink_id)));
    }
}
