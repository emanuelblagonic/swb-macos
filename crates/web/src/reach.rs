//! The search for detached trees that no script can reach any more: for the
//! memory of their nodes (ADR 0196, `reclaim.rs`), and before that is due for
//! their animations (ADR 0044 section 24, "Objects and memory") and for the
//! bitmaps and drawing buffers of their canvases (ADR 0051 section 7, ADR 0060
//! section 6).
//!
//! The wrappers of the nodes do not tell: the binding state holds them as long
//! as the node is in the arena, and so it does with the objects of the nodes (a
//! `style`, a context). An animation with a fill or without an end stays in
//! effect, and a canvas keeps its pixels, also when its element left the
//! document and no script can come back to it. So now and then one collection
//! answers the question:
//!
//! 1. The bindings hold back the objects of the detached trees with such
//!    animations or canvases: the wrappers of the nodes and of the
//!    animations, the objects of the nodes (`style`, `classList`, the
//!    contexts) and the listeners of the nodes ([`Search::holds_back`]).
//! 2. The collector marks everything that the rest of the roots reaches.
//! 3. In the late phase ([`Search::trace_late`]) each object of a tree keeps
//!    the whole tree, because the DOM leads from each node of a tree to all
//!    others. An object that names a node without a handle of its wrapper (an
//!    item of a static `NodeList`) notes the node ([`Tracer::note_word`]).
//! 4. The trees that nothing marked are unreachable; their animations or
//!    canvases go. Everything held back is then marked, so this collection
//!    frees none of it; the next one frees what the caller let go.
//!
//! In doubt a tree counts as reachable (in the search of `reclaim.rs`, which
//! frees the nodes too, the caller says which trees those are): with a node that a live range or an
//! observer names, in the contents of a template, or with an element whose
//! events come from outside (a load) and that has a listener. A `WeakRef` does
//! not count: it forgets the objects of an unreachable tree in this collection,
//! and a `FinalizationRegistry` runs its cleanup for them
//! ([`Tracer::settle_weak_targets`]).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use swb_dom::{Document, NodeId};
use swb_js::{Gc, Object, Runtime, Tracer, VmResult};

use crate::bindings as b;
use crate::state::{
    DocKey, DocState, Slot, WebState, engine, engine_mut, existing_wrapper, remove_side_object,
    side_objects, state, state_mut,
};

/// The elements that get events from outside the scripts of their tree.
const LOADERS: [&str; 14] = [
    "audio", "embed", "frame", "iframe", "image", "img", "input", "link", "object", "script",
    "source", "style", "track", "video",
];

/// The key of [`node_word`]: no document has it.
const ANY_DOCUMENT: DocKey = DocKey::MAX;

/// The word of a node of an object that does not know its document.
pub(crate) fn node_word(node: NodeId) -> u64 {
    b::word_of(ANY_DOCUMENT, node)
}

/// What a search asks about.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Candidate {
    /// The caller's number of it, which the search returns.
    pub(crate) id: u64,
    /// The node whose tree decides.
    pub(crate) node: NodeId,
    /// An object that a script can reach it by: it is held back, and the
    /// caller does not report it either ([`Search::holds_candidate`]).
    pub(crate) object: Gc<Object>,
}

/// The number of a tree that a slot without one has.
const NO_TREE: u32 = u32::MAX;

/// A search during one collection.
pub(crate) struct Search {
    /// The document of the trees.
    key: DocKey,
    /// The number of the tree of the node in each slot of the arena, for the nodes that are
    /// held back.
    tree_of: Vec<u32>,
    trees: Vec<Tree>,
    /// The numbers of the candidates in the trees.
    held: HashSet<u64>,
    /// The observers that observe only nodes of the trees, with the numbers of these trees:
    /// a node leads to its observers, and nothing else holds an observer.
    observers: HashMap<Gc<Object>, Vec<usize>>,
    progress: RefCell<Progress>,
}

/// A detached tree (shadow-including).
#[derive(Default)]
struct Tree {
    /// The object that stands for the tree: the one of its first candidate, or the first
    /// object of its nodes. A tree that no script has seen has none.
    first: Option<Gc<Object>>,
    candidates: Vec<(u64, Gc<Object>)>,
    /// The functions of its nodes (listeners, handlers), if no object stands for it.
    loose: Vec<Gc<Object>>,
    /// The trees that it leads to: the one of its node document, and what the engine needs as
    /// long as it stays.
    leads: Vec<usize>,
}

/// How far the late phase is.
#[derive(Default)]
struct Progress {
    linked: bool,
    done: bool,
    /// The trees that a word reached. The marks of the objects tell about the others.
    reached: Vec<bool>,
    /// The numbers of the trees that nothing reaches.
    unreached: Vec<usize>,
}

impl Search {
    /// A search for `candidates`, or `None` if fewer than `fewest` are in
    /// trees that can be unreachable: a collection is not worth its time.
    pub(crate) fn new(
        state: &WebState,
        dom: &Document,
        candidates: &[Candidate],
        fewest: usize,
    ) -> Option<Search> {
        let doc = &state.doc;
        let held = Held::new(state, dom);
        let mut search = Search::empty(doc.key, dom);
        // The nodes of the trees that count as reachable.
        let mut reachable = HashSet::new();
        for &Candidate { id, node, object } in candidates {
            if reachable.contains(&node) {
                continue;
            }
            if let Some(tree) = search.number_of(node).and_then(|i| search.trees.get_mut(i)) {
                tree.candidates.push((id, object));
                search.held.insert(id);
                continue;
            }
            let root = dom.shadow_including_root(node);
            let nodes: Vec<NodeId> = dom.shadow_including_descendants(root).collect();
            if dom.is_template_contents(root)
                || nodes.iter().any(|&node| held.holds(doc, dom, node))
            {
                reachable.extend(nodes);
                continue;
            }
            search.add_tree(&nodes);
            if let Some(tree) = search.trees.last_mut() {
                tree.first = Some(object);
                tree.candidates.push((id, object));
            }
            search.held.insert(id);
        }
        (search.held.len() >= fewest.max(1)).then_some(search)
    }

    /// A search for the trees `trees`, each with the numbers of the trees in the list that it
    /// leads to. The objects of the animations `animations` belong to
    /// the trees of their targets.
    pub(crate) fn of_trees(
        state: &WebState,
        dom: &Document,
        trees: &[(&[NodeId], Vec<usize>)],
        animations: &[Candidate],
    ) -> Search {
        let doc = &state.doc;
        let mut search = Search::empty(doc.key, dom);
        for (nodes, leads) in trees {
            search.add_tree(nodes);
            if let Some(tree) = search.trees.last_mut() {
                tree.leads.clone_from(leads);
            }
        }
        for &Candidate { id, node, object } in animations {
            if let Some(tree) = search.number_of(node).and_then(|i| search.trees.get_mut(i)) {
                tree.first.get_or_insert(object);
                tree.candidates.push((id, object));
                search.held.insert(id);
            }
        }
        for (node, object) in doc.node_objects() {
            if let Some(tree) = search.number_of(node).and_then(|i| search.trees.get_mut(i)) {
                tree.first.get_or_insert(object);
            }
        }
        for (node, callback) in doc.node_callbacks() {
            if let Some(tree) = search.number_of(node).and_then(|i| search.trees.get_mut(i))
                && tree.first.is_none()
            {
                tree.loose.push(callback);
            }
        }
        let observers = [
            state.mutation.observers_in(doc.key),
            doc.io.observers_with_targets(),
            doc.ro.observers_in(doc.key),
        ];
        for (observer, nodes) in observers.into_iter().flatten() {
            search.add_observer(observer, &nodes);
        }
        search
    }

    /// Holds the observer `observer` of `nodes` back, if all of them are held back.
    fn add_observer(&mut self, observer: Gc<Object>, nodes: &[NodeId]) {
        let numbers = nodes.iter().map(|&node| self.number_of(node));
        let Some(mut numbers) = numbers.collect::<Option<Vec<usize>>>() else {
            return;
        };
        numbers.sort_unstable();
        numbers.dedup();
        for tree in &numbers {
            if let Some(tree) = self.trees.get_mut(*tree)
                && tree.first.is_none()
            {
                tree.loose.push(observer);
            }
        }
        if !numbers.is_empty() {
            self.observers.insert(observer, numbers);
        }
    }

    fn empty(key: DocKey, dom: &Document) -> Search {
        Search {
            key,
            tree_of: vec![NO_TREE; dom.len()],
            trees: Vec::new(),
            held: HashSet::new(),
            observers: HashMap::new(),
            progress: RefCell::default(),
        }
    }

    fn add_tree(&mut self, nodes: &[NodeId]) {
        // An arena has fewer slots than `u32` has numbers.
        let number = u32::try_from(self.trees.len()).unwrap_or(NO_TREE);
        for node in nodes {
            if let Some(slot) = self.tree_of.get_mut(node.index()) {
                *slot = number;
            }
        }
        self.trees.push(Tree::default());
    }

    /// The number of the tree of `node`, if it is held back.
    fn number_of(&self, node: NodeId) -> Option<usize> {
        let number = *self.tree_of.get(node.index())?;
        (number != NO_TREE).then_some(number as usize)
    }

    /// True if the objects of `node` are held back.
    pub(crate) fn holds_back(&self, node: NodeId) -> bool {
        self.number_of(node).is_some()
    }

    /// True if the object of the candidate `id` is held back.
    pub(crate) fn holds_candidate(&self, id: u64) -> bool {
        self.held.contains(&id)
    }

    /// True if the observer `observer` is held back.
    pub(crate) fn holds_observer(&self, observer: Gc<Object>) -> bool {
        self.observers.contains_key(&observer)
    }

    /// The object that stands for the tree of `node`, if it is held back.
    fn first_of(&self, node: NodeId) -> Option<Gc<Object>> {
        self.trees.get(self.number_of(node)?)?.first
    }

    /// The tree `number` is reached: marks its objects, and those of the trees that it leads
    /// to. True if the tree was not reached before.
    fn reach(&self, number: usize, reached: &mut [bool], tracer: &mut Tracer<'_>) -> bool {
        let mut next = vec![number];
        let mut new = false;
        while let Some(number) = next.pop() {
            let (Some(tree), Some(seen)) = (self.trees.get(number), reached.get_mut(number)) else {
                continue;
            };
            if std::mem::replace(seen, true) {
                continue;
            }
            new = true;
            for object in tree.first.iter().chain(&tree.loose) {
                tracer.object(*object);
            }
            next.extend(&tree.leads);
        }
        new
    }

    /// One step of the late phase (`swb_js::HostState::trace_late`).
    pub(crate) fn trace_late(&self, doc: &DocState, tracer: &mut Tracer<'_>) -> bool {
        let mut progress = self.progress.borrow_mut();
        let Progress {
            linked,
            done,
            reached,
            unreached,
        } = &mut *progress;
        if *done {
            return false;
        }
        let mut more = false;
        if !*linked {
            *linked = true;
            reached.resize(self.trees.len(), false);
            self.link(doc, tracer);
            more = true;
        }
        for word in tracer.take_words() {
            if let Some((key, node)) = b::word_parts(word)
                && (key == self.key || key == ANY_DOCUMENT)
                && let Some(number) = self.number_of(node)
            {
                more |= self.reach(number, reached, tracer);
            }
        }
        if more {
            return true;
        }
        // Nothing marks any more. A tree is reached if its object is marked; a tree without
        // one is reached by a word, or from a reached tree.
        for (number, tree) in self.trees.iter().enumerate() {
            if tree.first.is_some_and(|first| tracer.is_marked(first)) {
                more |= self.reach(number, reached, tracer);
            }
        }
        if more {
            return true;
        }
        unreached.extend((0..self.trees.len()).filter(|&i| reached.get(i) == Some(&false)));
        if !unreached.is_empty() {
            // Before the trees are marked again: a `WeakRef` to an object
            // of an unreachable tree, or to one that only such a tree
            // reaches, must not give it back without its canvas.
            tracer.settle_weak_targets();
        }
        for tree in unreached.iter().filter_map(|&i| self.trees.get(i)) {
            // The links mark the rest of the tree.
            for object in tree.first.iter().chain(&tree.loose) {
                tracer.object(*object);
            }
        }
        for list in &doc.list_registry {
            tracer.generic(*list);
        }
        *done = true;
        true
    }

    /// Links the objects of each tree: one that is marked marks all.
    fn link(&self, doc: &DocState, tracer: &mut Tracer<'_>) {
        for tree in &self.trees {
            let Some(first) = tree.first else {
                continue;
            };
            for &(_, object) in &tree.candidates {
                tracer.when_marked(object, first);
                tracer.when_marked(first, object);
            }
        }
        for (node, object) in doc.node_objects() {
            if let Some(first) = self.first_of(node) {
                tracer.when_marked(object, first);
                tracer.when_marked(first, object);
            }
        }
        for (node, callback) in doc.node_callbacks() {
            if let Some(first) = self.first_of(node) {
                tracer.when_marked(first, callback);
            }
        }
        for (&observer, numbers) in &self.observers {
            for tree in numbers.iter().filter_map(|&i| self.trees.get(i)) {
                if let Some(first) = tree.first {
                    tracer.when_marked(first, observer);
                }
            }
        }
    }

    /// The candidates of the trees `numbers`.
    pub(crate) fn candidates_of(&self, numbers: &[usize]) -> Vec<u64> {
        let trees = numbers.iter().filter_map(|&i| self.trees.get(i));
        trees
            .flat_map(|tree| tree.candidates.iter().map(|(id, _)| *id))
            .collect()
    }
}

/// The nodes whose trees count as reachable.
struct Held {
    /// The nodes that something names without a word for the collector: live
    /// ranges, observers, and the nodes that came from other documents (a
    /// list of such a document finds them under their old ids).
    named: HashSet<NodeId>,
    /// The nodes with a listener or a handler.
    listening: HashSet<NodeId>,
}

impl Held {
    fn new(state: &WebState, dom: &Document) -> Held {
        let doc = &state.doc;
        let came = state.docs_iter().flat_map(|d| d.nodes_moved_to(doc.key));
        Held {
            named: dom
                .live_range_nodes()
                .chain(doc.io.nodes())
                .chain(doc.ro.nodes(doc.key))
                .chain(state.docs_iter().flat_map(|d| d.ro.nodes(doc.key)))
                .chain(came)
                .collect(),
            listening: doc.node_callbacks().map(|(node, _)| node).collect(),
        }
    }

    /// True if the tree of `node` counts as reachable because of `node`.
    fn holds(&self, doc: &DocState, dom: &Document, node: NodeId) -> bool {
        let loader = || {
            dom.element(node)
                .is_some_and(|e| LOADERS.contains(&e.local_name().as_ref()))
        };
        self.named.contains(&node)
            || doc.toggle_tasks.contains_key(&node)
            || doc.dialog_toggle_tasks.contains_key(&node)
            || (self.listening.contains(&node) && loader())
    }
}

/// Collects with `search`: the numbers of the candidates that nothing
/// reaches.
pub(crate) fn run(rt: &mut Runtime, search: Search) -> VmResult<Vec<u64>> {
    let (search, unreached) = run_trees(rt, search)?;
    Ok(search.map_or(Vec::new(), |search| search.candidates_of(&unreached)))
}

/// Collects with `search`: the numbers of the trees that nothing reaches.
pub(crate) fn run_trees(
    rt: &mut Runtime,
    search: Search,
) -> VmResult<(Option<Search>, Vec<usize>)> {
    state_mut(rt)?.doc.search = Some(search);
    rt.collect();
    let search = state_mut(rt)?.doc.search.take();
    let unreached = search.as_ref().map_or(Vec::new(), |search| {
        std::mem::take(&mut search.progress.borrow_mut().unreached)
    });
    Ok((search, unreached))
}

/// Runs a collection that also frees the canvases of the current document
/// whose elements left it and that no script can reach: their contexts, with
/// the memory of the GPU process, their bitmaps, and the last frames of those
/// that transferred their control.
///
/// The caller must hold no object that only its Rust locals reach. A canvas
/// that it names by its node alone counts as unreachable.
pub(crate) fn collect_canvases(rt: &mut Runtime) -> VmResult<()> {
    let slots = [
        Slot::Canvas2d,
        #[cfg(feature = "webgl")]
        Slot::WebGl,
    ];
    let mut candidates = Vec::new();
    for slot in slots {
        let dom = engine(rt)?.dom();
        let detached = side_objects(rt, slot)?
            .into_iter()
            .filter(|(node, _)| !dom.is_connected(*node));
        candidates.extend(detached.map(|(node, object)| Candidate {
            id: node.index() as u64,
            node,
            object,
        }));
    }
    // The elements that transferred their control: they keep their last frame.
    // A script needs the wrapper of the element for that call.
    for node in state(rt)?.doc.placeholders.nodes().collect::<Vec<_>>() {
        if !engine(rt)?.dom().is_connected(node)
            && let Some(object) = existing_wrapper(rt, node)?
        {
            let id = node.index() as u64;
            candidates.push(Candidate { id, node, object });
        }
    }
    // The table has no order; the first candidate stands for its tree.
    candidates.sort_unstable_by_key(|candidate| candidate.id);
    let Some(search) = Search::new(state(rt)?, engine(rt)?.dom(), &candidates, 1) else {
        rt.collect();
        return Ok(());
    };
    let unreached: HashSet<u64> = run(rt, search)?.into_iter().collect();
    if unreached.is_empty() {
        return Ok(());
    }
    for candidate in candidates {
        if unreached.contains(&candidate.id) {
            for slot in slots {
                remove_side_object(rt, candidate.node, slot)?;
            }
            state_mut(rt)?.doc.placeholders.forget(candidate.node);
            engine_mut(rt)?.forget_canvas(candidate.node);
        }
    }
    // The contexts hold the bitmaps and the memory: this frees them.
    rt.collect();
    Ok(())
}
