//! The nodes that left the document and that nothing reaches any more: their memory comes
//! back (ADR 0196).
//!
//! An arena keeps every node until someone frees it, because everything names nodes by id
//! (ADR 0028 section 3). So between two tasks, when enough nodes were made, one collection
//! asks which detached trees a script can still reach ([`crate::reach`]). The nodes of the
//! others go, with everything that the bindings and the engine keep for them.
//!
//! What names a node in Rust data and needs the node later holds its tree ([`held_nodes`],
//! [`crate::EngineHost::nodes_in_use`]). An id that is left somewhere else is harmless: it
//! names nothing after its node went, also when a new node took the slot
//! ([`swb_dom::NodeId`]).

use std::collections::{HashMap, HashSet};

use swb_dom::{DetachedTree, Document, NodeId};
use swb_js::{Runtime, VmResult};

use crate::reach::{self, Candidate, Search};
use crate::state::{DocKey, WebState, engine, engine_mut, state, state_mut};

/// The nodes that Rust data of the bindings names and needs again.
fn held_nodes(state: &WebState, dom: &Document) -> HashSet<NodeId> {
    let doc = &state.doc;
    let key = doc.key;
    let mut held: HashSet<NodeId> = dom
        .live_range_nodes()
        .chain(doc.io.waiting_nodes())
        .chain(doc.ro.waiting_nodes(key))
        // A node that came from another document has its old id there.
        .chain(state.docs_iter().flat_map(|d| d.nodes_moved_to(key)))
        .chain(state.docs_iter().flat_map(|d| d.ro.waiting_nodes(key)))
        .chain(doc.scripts.waiting_nodes())
        .chain(state.event_loop.tasks.nodes(key))
        .chain(doc.decodes.keys().copied())
        .chain(doc.plays.keys().copied())
        .chain(doc.selection_events.nodes())
        .chain(doc.composition)
        .chain(doc.constructing_forms.iter().copied())
        .collect();
    doc.text_tracks.waiting_nodes(&mut held);
    state.mutation.waiting_nodes(key, &mut held);
    held
}

/// True if no step is under way that has nodes in its local variables.
fn is_between_tasks(rt: &Runtime) -> VmResult<bool> {
    let state = state(rt)?;
    Ok(rt.stack_depths().0 == 0
        && !state.event_loop.performing_checkpoint
        && !state.custom.reactions.borrow().is_busy())
}

/// Frees the nodes of the current document that left it and that nothing reaches. Returns
/// how many.
///
/// Runs between two tasks, with the changes of the DOM processed.
pub(crate) fn run(rt: &mut Runtime) -> VmResult<usize> {
    if !is_between_tasks(rt)? {
        return Ok(0);
    }
    let host = engine_mut(rt)?;
    let mut held = HashSet::new();
    host.nodes_in_use(&mut held);
    let mut links = Vec::new();
    host.node_links(&mut links);
    let mut animations = Vec::new();
    let resting: HashMap<u64, NodeId> = host.unobserved_candidates().into_iter().collect();
    for (id, node) in host.animation_targets() {
        if resting.contains_key(&id) {
            animations.push((id, node));
        } else {
            // It still has events to come.
            held.insert(node);
        }
    }
    let dom = engine(rt)?.dom();
    let state = state(rt)?;
    held.extend(held_nodes(state, dom));
    let trees = free_candidates(dom.detached_trees(), held, &links);
    if trees.is_empty() {
        return Ok(0);
    }
    let parts: Vec<(&[NodeId], Vec<usize>)> = trees
        .iter()
        .map(|(tree, leads)| (tree.nodes.as_slice(), leads.clone()))
        .collect();
    let wrappers = &state.doc.animations;
    let animations: Vec<Candidate> = animations
        .into_iter()
        .filter_map(|(id, node)| {
            let object = wrappers.wrapper(id)?;
            Some(Candidate { id, node, object })
        })
        .collect();
    let search = Search::of_trees(state, dom, &parts, &animations);
    let (search, unreached) = reach::run_trees(rt, search)?;
    let Some(search) = search else {
        return Ok(0);
    };
    for id in search.candidates_of(&unreached) {
        crate::animations::forget(rt, id)?;
    }
    let mut trees: Vec<_> = trees.into_iter().map(|(tree, _)| Some(tree)).collect();
    let gone: Vec<DetachedTree> = unreached
        .into_iter()
        .filter_map(|number| trees.get_mut(number)?.take())
        .collect();
    free(rt, &gone)
}

/// The trees of `trees` that can go, each with the numbers of those that it leads to: not
/// those with a node of `held`, and not what these lead to. A tree leads to its document and
/// along `links`; a link from a node of the document counts as held.
fn free_candidates(
    trees: Vec<DetachedTree>,
    mut held: HashSet<NodeId>,
    links: &[(NodeId, NodeId)],
) -> Vec<(DetachedTree, Vec<usize>)> {
    let mut tree_of: HashMap<NodeId, usize> = HashMap::new();
    for (number, tree) in trees.iter().enumerate() {
        // The nodes only if something asks for them.
        let nodes = if links.is_empty() {
            &tree.roots
        } else {
            &tree.nodes
        };
        tree_of.extend(nodes.iter().map(|node| (*node, number)));
    }
    let mut leads: Vec<Vec<usize>> = trees
        .iter()
        .map(|tree| {
            let document = tree.document.and_then(|d| tree_of.get(&d));
            document.copied().into_iter().collect()
        })
        .collect();
    for (from, to) in links {
        match (tree_of.get(from), tree_of.get(to)) {
            (Some(from), Some(to)) => {
                if let Some(leads) = leads.get_mut(*from) {
                    leads.push(*to);
                }
            }
            (None, Some(_)) => {
                held.insert(*to);
            }
            (_, None) => {}
        }
    }
    let is_held = |tree: &DetachedTree| tree.nodes.iter().any(|node| held.contains(node));
    let mut next: Vec<usize> = (0..trees.len())
        .filter(|&number| trees.get(number).is_some_and(is_held))
        .collect();
    let mut stays = vec![false; trees.len()];
    while let Some(number) = next.pop() {
        if let Some(stays) = stays.get_mut(number)
            && !std::mem::replace(stays, true)
        {
            next.extend(leads.get(number).into_iter().flatten());
        }
    }
    // The numbers among those that can go.
    let mut count = 0;
    let numbers: Vec<Option<usize>> = stays
        .iter()
        .map(|stays| {
            let number = count;
            count += usize::from(!stays);
            (!stays).then_some(number)
        })
        .collect();
    let number_of = |old: &usize| numbers.get(*old).copied().flatten();
    trees
        .into_iter()
        .zip(leads)
        .zip(&numbers)
        .filter(|(_, number)| number.is_some())
        .map(|((tree, leads), _)| (tree, leads.iter().filter_map(number_of).collect()))
        .collect()
}

/// Frees `trees` and what the bindings and the engine have for their nodes.
fn free(rt: &mut Runtime, trees: &[DetachedTree]) -> VmResult<usize> {
    let nodes: usize = trees.iter().map(|tree| tree.nodes.len()).sum();
    if nodes == 0 {
        return Ok(0);
    }
    engine_mut(rt)?.free_nodes(trees);
    let Some(host) = state_mut(rt)?.doc.host.take() else {
        return Ok(nodes);
    };
    let result = state_mut(rt).map(|state| forget(state, host.dom(), trees));
    state_mut(rt)?.doc.host = Some(host);
    result?;
    Ok(nodes)
}

/// Drops what the bindings keep for nodes that left the arena.
fn forget(state: &mut WebState, dom: &Document, trees: &[DetachedTree]) {
    let doc = &mut state.doc;
    let key: DocKey = doc.key;
    for node in trees.iter().flat_map(|tree| &tree.nodes) {
        doc.take_wrapper(*node);
    }
    doc.side.retain(|(node, _), _| dom.has(*node));
    doc.attr_objects.retain(|(node, ..), _| dom.has(*node));
    let mut listeners = 0;
    doc.listeners.retain(|node, list| {
        let stays = dom.has(*node);
        if !stays {
            listeners += list.count();
        }
        stays
    });
    doc.listener_count = doc.listener_count.saturating_sub(listeners);
    doc.handlers.drop_gone(dom);
    doc.parsed_documents.retain(|node| dom.has(*node));
    doc.indeterminate.retain(|node| dom.has(*node));
    doc.output_defaults.retain(|node, _| dom.has(*node));
    doc.adopted.drop_gone(dom);
    doc.style_blocks.drop_gone(dom);
    doc.io.drop_gone(dom);
    doc.ro.drop_gone(key, dom);
    doc.scripts.elements.retain(|node, _| dom.has(*node));
    doc.text_tracks.drop_gone(dom);
    doc.placeholders.drop_gone(dom);
    doc.moved.retain(|node, _| dom.has(*node));
    doc.explicit_targets
        .retain(|(invoker, _), target| dom.has(*invoker) && dom.has(*target));
    for other in state.docs.iter_mut().flatten() {
        other.ro.drop_gone(key, dom);
    }
    state.mutation.drop_gone(key, dom);
    state.custom.reactions.borrow_mut().drop_gone(key, dom);
}
