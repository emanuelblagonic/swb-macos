//! The search for detached trees that no script can reach any more: for their
//! animations (ADR 0044 section 24, "Objects and memory") and for the bitmaps
//! and drawing buffers of their canvases (ADR 0051 section 7, ADR 0060
//! section 6).
//!
//! The wrappers of the nodes do not tell: they live as long as the document,
//! and so do the objects of the nodes (a `style`, a context). An animation
//! with a fill or without an end stays in effect, and a canvas keeps its
//! pixels, also when its element left the document and no script can come back
//! to it. So now and then one collection answers the question:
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
//! In doubt a tree counts as reachable: with a node that a live range or an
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

/// A search during one collection.
pub(crate) struct Search {
    /// The document of the trees.
    key: DocKey,
    /// The number of the tree of each node that is held back.
    tree_of: HashMap<NodeId, usize>,
    trees: Vec<Tree>,
    /// The numbers of the candidates in the trees.
    held: HashSet<u64>,
    progress: RefCell<Progress>,
}

/// A detached tree (shadow-including) with candidates.
struct Tree {
    /// The object of its first candidate, which stands for the tree.
    first: Gc<Object>,
    candidates: Vec<(u64, Gc<Object>)>,
}

/// How far the late phase is.
#[derive(Default)]
struct Progress {
    linked: bool,
    done: bool,
    /// The candidates in the trees that nothing reaches.
    unreached: Vec<u64>,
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
        let mut search = Search {
            key: doc.key,
            tree_of: HashMap::new(),
            trees: Vec::new(),
            held: HashSet::new(),
            progress: RefCell::default(),
        };
        // The nodes of the trees that count as reachable.
        let mut reachable = HashSet::new();
        for &Candidate { id, node, object } in candidates {
            if reachable.contains(&node) {
                continue;
            }
            if let Some(tree) = search
                .tree_of
                .get(&node)
                .and_then(|&i| search.trees.get_mut(i))
            {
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
            let number = search.trees.len();
            search
                .tree_of
                .extend(nodes.into_iter().map(|node| (node, number)));
            search.trees.push(Tree {
                first: object,
                candidates: vec![(id, object)],
            });
            search.held.insert(id);
        }
        (search.held.len() >= fewest.max(1)).then_some(search)
    }

    /// True if the objects of `node` are held back.
    pub(crate) fn holds_back(&self, node: NodeId) -> bool {
        self.tree_of.contains_key(&node)
    }

    /// True if the object of the candidate `id` is held back.
    pub(crate) fn holds_candidate(&self, id: u64) -> bool {
        self.held.contains(&id)
    }

    /// The object that stands for the tree of `node`, if it is held back.
    fn first_of(&self, node: NodeId) -> Option<Gc<Object>> {
        let &number = self.tree_of.get(&node)?;
        Some(self.trees.get(number)?.first)
    }

    /// One step of the late phase (`swb_js::HostState::trace_late`).
    pub(crate) fn trace_late(&self, doc: &DocState, tracer: &mut Tracer<'_>) -> bool {
        let mut progress = self.progress.borrow_mut();
        if progress.done {
            return false;
        }
        let mut more = false;
        if !progress.linked {
            progress.linked = true;
            self.link(doc, tracer);
            more = true;
        }
        for word in tracer.take_words() {
            if let Some((key, node)) = b::word_parts(word)
                && (key == self.key || key == ANY_DOCUMENT)
                && let Some(first) = self.first_of(node)
                && !tracer.is_marked(first)
            {
                tracer.object(first);
                more = true;
            }
        }
        if more {
            return true;
        }
        if self.trees.iter().any(|tree| !tracer.is_marked(tree.first)) {
            // Before the trees are marked again: a `WeakRef` to an object
            // of an unreachable tree, or to one that only such a tree
            // reaches, must not give it back without its canvas.
            tracer.settle_weak_targets();
        }
        for tree in &self.trees {
            if !tracer.is_marked(tree.first) {
                let ids = tree.candidates.iter().map(|(id, _)| *id);
                progress.unreached.extend(ids);
                // The links mark the rest of the tree.
                tracer.object(tree.first);
            }
        }
        for list in &doc.list_registry {
            tracer.generic(*list);
        }
        progress.done = true;
        true
    }

    /// Links the objects of each tree: one that is marked marks all.
    fn link(&self, doc: &DocState, tracer: &mut Tracer<'_>) {
        for tree in &self.trees {
            for &(_, object) in &tree.candidates {
                tracer.when_marked(object, tree.first);
                tracer.when_marked(tree.first, object);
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
    state_mut(rt)?.doc.search = Some(search);
    rt.collect();
    let search = state_mut(rt)?.doc.search.take();
    Ok(search.map_or(Vec::new(), |s| s.progress.into_inner().unreached))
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
