//! The animations of scripts that nothing can observe any more (ADR 0076,
//! "Objects and memory").
//!
//! An animation with a fill or without an end stays in effect, so its record
//! and its wrapper stay while a script can come back to its target. When the
//! target left the document and no script can reach it, nobody can see the
//! animation again. The node wrappers do not tell: they live as long as the
//! document. So now and then ([`crate::EngineHost::animation_search_due`])
//! one collection answers the question:
//!
//! 1. The bindings hold back the objects of the detached trees with such
//!    animations: the wrappers of the nodes and of the animations, the
//!    objects of the nodes (`style`, `classList`) and the listeners of the
//!    nodes ([`Search::holds_back`]).
//! 2. The collector marks everything that the rest of the roots reaches.
//! 3. In the late phase ([`Search::trace_late`]) each object of a tree keeps
//!    the whole tree, because the DOM leads from each node of a tree to all
//!    others. An object that names a node without a handle of its wrapper (an
//!    item of a static `NodeList`) notes the node ([`Tracer::note_word`]).
//! 4. The trees that nothing marked are unreachable; their animations go.
//!    Everything held back is then marked, so this collection frees none of
//!    it; the next one frees the wrappers of the animations.
//!
//! In doubt a tree counts as reachable: with a node that a live range or an
//! observer names, in the contents of a template, or with an element whose
//! events come from outside (a load) and that has a listener. A `WeakRef` does
//! not count.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use swb_dom::{Document, NodeId};
use swb_js::{Gc, Object, Runtime, Tracer, VmResult};

use crate::AnimationCommand;
use crate::bindings as b;
use crate::state::{DocKey, DocState, WebState, engine, engine_mut, state, state_mut};

/// The fewest candidates for which a collection is worth its time: a search
/// walks the animations and the node objects, so below this the records that
/// it could free cost less than the walk (a choice, not measured; the record
/// limit of ADR 0044 section 11 bounds the records in any case).
const FEWEST: usize = 500;

/// The elements that get events from outside the scripts of their tree.
const LOADERS: [&str; 14] = [
    "audio", "embed", "frame", "iframe", "image", "img", "input", "link", "object", "script",
    "source", "style", "track", "video",
];

/// The key of [`node_word`]: no document has it.
const ANY_DOCUMENT: DocKey = DocKey::MAX;

/// The word of a node of an object that does not know its document.
pub(super) fn node_word(node: NodeId) -> u64 {
    b::word_of(ANY_DOCUMENT, node)
}

/// A search during one collection.
pub(crate) struct Search {
    /// The document of the trees.
    key: DocKey,
    /// The number of the tree of each node that is held back.
    tree_of: HashMap<NodeId, usize>,
    trees: Vec<Tree>,
    progress: RefCell<Progress>,
}

/// A detached tree (shadow-including) with animations that change no more.
struct Tree {
    /// The wrapper of its first animation, which stands for the tree.
    first: Gc<Object>,
    animations: Vec<(u64, Gc<Object>)>,
}

/// How far the late phase is.
#[derive(Default)]
struct Progress {
    linked: bool,
    done: bool,
    /// The animations of the trees that nothing reaches.
    unreached: Vec<u64>,
}

impl Search {
    /// A search for the animations among `candidates` (with their targets),
    /// or `None` if there are too few.
    fn new(state: &WebState, dom: &Document, candidates: &[(u64, NodeId)]) -> Option<Search> {
        let doc = &state.doc;
        let held = Held::new(state, dom);
        let mut search = Search {
            key: doc.key,
            tree_of: HashMap::new(),
            trees: Vec::new(),
            progress: RefCell::default(),
        };
        // The nodes of the trees that count as reachable.
        let mut reachable = HashSet::new();
        for &(id, target) in candidates {
            let Some(&wrapper) = doc.animations.wrappers.get(&id) else {
                continue;
            };
            if reachable.contains(&target) {
                continue;
            }
            if let Some(tree) = search
                .tree_of
                .get(&target)
                .and_then(|&i| search.trees.get_mut(i))
            {
                tree.animations.push((id, wrapper));
                continue;
            }
            let root = dom.shadow_including_root(target);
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
                first: wrapper,
                animations: vec![(id, wrapper)],
            });
        }
        let found: usize = search.trees.iter().map(|t| t.animations.len()).sum();
        (found >= FEWEST).then_some(search)
    }

    /// True if the objects of `node` are held back.
    pub(crate) fn holds_back(&self, node: NodeId) -> bool {
        self.tree_of.contains_key(&node)
    }

    /// The animation wrappers that are held back, by id.
    fn animations(&self) -> HashSet<u64> {
        let trees = self.trees.iter();
        trees
            .flat_map(|t| t.animations.iter().map(|(id, _)| *id))
            .collect()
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
        for tree in &self.trees {
            if !tracer.is_marked(tree.first) {
                let ids = tree.animations.iter().map(|(id, _)| *id);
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
            for &(_, animation) in &tree.animations {
                tracer.when_marked(animation, tree.first);
                tracer.when_marked(tree.first, animation);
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
                .chain(doc.ro.nodes())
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

/// Drops the animations that nothing can observe, if a search is due. Runs
/// between two tasks.
pub(super) fn free_unreachable(rt: &mut Runtime) -> VmResult<()> {
    if !engine(rt)?.animation_search_due() {
        return Ok(());
    }
    let candidates = engine_mut(rt)?.unobserved_candidates();
    if candidates.len() >= FEWEST {
        let search = Search::new(state(rt)?, engine(rt)?.dom(), &candidates);
        for id in search.map_or(Ok(Vec::new()), |search| run(rt, search))? {
            let objects = &mut state_mut(rt)?.doc.animations;
            objects.wrappers.remove(&id);
            objects.waiting.remove(&id);
            // Never an error for this command.
            let _ = engine_mut(rt)?.animation_command(id, AnimationCommand::Forget);
        }
    }
    engine_mut(rt)?.animations_searched();
    Ok(())
}

/// Collects with `search`: the ids of the animations that nothing reaches.
fn run(rt: &mut Runtime, search: Search) -> VmResult<Vec<u64>> {
    let held_back = search.animations();
    let objects = &mut state_mut(rt)?.doc.animations;
    objects.search = Some((search, held_back));
    rt.collect();
    let search = state_mut(rt)?.doc.animations.search.take();
    Ok(search.map_or(Vec::new(), |(s, _)| s.progress.into_inner().unreached))
}
