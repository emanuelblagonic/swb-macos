//! The nodes that left the document for good (ADR 0196): what the engine still needs of
//! them, and what goes with them.
//!
//! The bindings find out which detached trees no script reaches
//! ([`swb_web::ScriptRuntime::reclaim_nodes`]). This module names the nodes that the engine
//! works for although they can be outside the document, and drops the entries of its tables
//! when nodes go. Most tables have the id of a node as their key; an id never comes back
//! ([`NodeId`]), so an entry that is left behind only costs memory. The styles are the
//! exception: they are indexed by the slot of the node, which the next node takes.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use swb_dom::{DetachedTree, NodeId};

use super::DocumentState;
use crate::resources::ScriptTarget;

/// New nodes before the first search, and at least between two.
const MIN_NODES: usize = 10_000;

/// New bytes of texts and attributes before a search.
const MIN_BYTES: usize = 16 << 20;

/// When the document last looked for nodes that nothing reaches.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReclaimState {
    /// The nodes and the bytes of the arena after the last search.
    nodes: usize,
    bytes: usize,
    /// How often a limit had refused a node then.
    refusals: u64,
    /// When the last search ended, and how long it took.
    last: Option<(Instant, Duration)>,
    /// The nodes that the page needs, for the search that runs now.
    held: Vec<NodeId>,
}

/// Whether a search pays off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReclaimNeed {
    /// Few new nodes.
    None,
    /// The page can do it when it has nothing else to do.
    WhenIdle,
    /// It is time, also in a busy page.
    Now,
}

impl ReclaimState {
    /// True if the last search left so little room that the next one comes after few nodes,
    /// and a quarter of this room is still there.
    fn can_wait(&self, nodes: usize, bytes: usize, limits: swb_dom::Limits) -> bool {
        let waits = |last: usize, now: usize, limit: usize, min: usize| {
            let room = limit.saturating_sub(last);
            (room < 4 * min, now.saturating_sub(last) < room / 4 * 3)
        };
        let (few_nodes, nodes_left) = waits(self.nodes, nodes, limits.max_nodes, MIN_NODES);
        let (few_bytes, bytes_left) = waits(self.bytes, bytes, limits.max_text_bytes, MIN_BYTES);
        (few_nodes || few_bytes) && nodes_left && bytes_left
    }

    /// True if the page had `times` as much time as the last search took since then.
    fn is_rested(&self, times: u32) -> bool {
        self.last
            .is_none_or(|(ended, cost)| ended.elapsed() >= times * cost)
    }

    /// What the arena with `nodes` nodes and `bytes` bytes needs, if it holds at most
    /// `limit` nodes and `byte_limit` bytes.
    fn need(&self, nodes: usize, bytes: usize, limit: usize, byte_limit: usize) -> ReclaimNeed {
        // A search costs as much as the document is large, so a large one waits for more
        // nodes; but not until there is no room for new ones.
        let step = |last: usize, limit: usize, min: usize| {
            let room = limit.saturating_sub(last) / 4;
            (last / 2).max(min).min(room).max(1)
        };
        let fresh = nodes.saturating_sub(self.nodes);
        let fresh_bytes = bytes.saturating_sub(self.bytes);
        let nodes_step = step(self.nodes, limit, MIN_NODES);
        let bytes_step = step(self.bytes, byte_limit, MIN_BYTES);
        if fresh >= 2 * nodes_step || fresh_bytes >= 2 * bytes_step {
            ReclaimNeed::Now
        } else if fresh >= nodes_step || fresh_bytes >= bytes_step {
            ReclaimNeed::WhenIdle
        } else {
            ReclaimNeed::None
        }
    }
}

/// True in a build with debug assertions if `SWB_RECLAIM_STRESS` is set: every turn of the
/// event loop frees what it can, so that a table or a queue that names a node which it did
/// not hold shows in the tests (docs/testing.md).
fn stress() -> bool {
    static STRESS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(debug_assertions)
        && *STRESS.get_or_init(|| std::env::var_os("SWB_RECLAIM_STRESS").is_some())
}

impl DocumentState {
    /// Whether the document made enough nodes for a search. A document whose parser runs
    /// waits: the parser names open elements.
    pub(crate) fn reclaim_need(&self) -> ReclaimNeed {
        if self.parser.is_some() || self.retired {
            return ReclaimNeed::None;
        }
        if stress() {
            return ReclaimNeed::Now;
        }
        let limits = self.dom.limits();
        let (nodes, bytes) = (self.dom.node_count(), self.dom.text_bytes());
        let need = self
            .reclaim
            .need(nodes, bytes, limits.max_nodes, limits.max_text_bytes);
        let refused = self.dom.refusals() != self.reclaim.refusals;
        // A search for a script that got no node can find nothing, again and again. In a
        // document that is nearly full a search comes after few nodes.
        let times = match need {
            ReclaimNeed::None => 20,
            _ if self.reclaim.can_wait(nodes, bytes, limits) => 1,
            _ => 0,
        };
        if !self.reclaim.is_rested(times) {
            return ReclaimNeed::None;
        }
        if refused { ReclaimNeed::Now } else { need }
    }

    /// The document is about to be searched: its changes are processed, so that no queue
    /// has nodes of the last task. `held`: the nodes that the page needs. False if so few nodes are outside the document that the
    /// search is not worth it.
    pub(crate) fn prepare_reclaim(&mut self, held: Vec<NodeId>) -> bool {
        self.process_changes();
        let started = Instant::now();
        let fresh = self.dom.node_count().saturating_sub(self.reclaim.nodes);
        let fresh_bytes = self.dom.text_bytes().saturating_sub(self.reclaim.bytes);
        let detached = self.dom.detached_count();
        self.note_reclaimed(started.elapsed());
        self.reclaim.held = held;
        if stress() {
            return detached > 0;
        }
        detached > 0 && (detached >= fresh / 4 || fresh_bytes >= MIN_BYTES)
    }

    /// The search is over after `cost`: the next one waits for new nodes.
    pub(crate) fn note_reclaimed(&mut self, cost: Duration) {
        self.reclaim = ReclaimState {
            nodes: self.dom.node_count(),
            bytes: self.dom.text_bytes(),
            refusals: self.dom.refusals(),
            last: Some((Instant::now(), cost)),
            held: Vec::new(),
        };
    }

    /// Adds the nodes that the engine needs again although they can be outside the
    /// document.
    pub(crate) fn add_nodes_in_use(&self, nodes: &mut HashSet<NodeId>) {
        self.element_events.add_waiting(nodes);
        self.preloads.add_waiting(nodes);
        self.media.add_busy(nodes);
        self.scroll_animations.add_waiting(nodes);
        nodes.extend(self.animations.borrow().nodes_of_events());
        nodes.extend(&self.reclaim.held);
        self.editor.add_nodes(nodes);
        self.fullscreen.add_nodes(nodes);
        self.pointer_lock.add_nodes(nodes);
        let scripts = self.script_fetches.queued.iter().map(|fetch| fetch.target);
        let arrived = self
            .script_fetches
            .arrived
            .iter()
            .map(|(target, _)| *target);
        for target in scripts.chain(arrived) {
            if let ScriptTarget::Element(node) = target {
                nodes.insert(node);
            }
        }
        nodes.extend(self.parser_links.iter().copied());
        let states = &self.states;
        nodes.extend(
            [states.hover, states.active, states.focus, states.target]
                .into_iter()
                .flatten(),
        );
        nodes.extend(self.frame_focus);
        nodes.extend(self.commit_baseline.as_ref().map(|(node, _)| *node));
    }

    /// Adds pairs of nodes: as long as the first one stays, the engine needs the second one.
    pub(crate) fn add_node_links(&self, links: &mut Vec<(NodeId, NodeId)>) {
        self.editor.add_links(links);
    }

    /// Frees the nodes of `trees` with what the engine keeps for them.
    pub(crate) fn free_detached(&mut self, trees: &[DetachedTree]) {
        for styles in [&mut self.styles, &mut self.stale_styles]
            .into_iter()
            .flatten()
        {
            for node in trees.iter().flat_map(|tree| &tree.nodes) {
                styles.forget(*node);
            }
        }
        self.dom.free_trees(trees);
        let dom = &self.dom;
        self.element_styles.retain(|node, _| dom.has(*node));
        self.queried_styles.retain(|node, _| dom.has(*node));
        self.pseudo_styles.retain(|(node, _), _| dom.has(*node));
        self.indeterminate.retain(|node| dom.has(*node));
        self.owed_marks.retain(|node| dom.has(*node));
        self.images.drop_gone(dom);
        self.lazy.drop_gone(dom);
        self.scrollers.drop_gone(dom);
        self.scroll_animations.drop_gone(dom);
        self.forms.value_mut().drop_gone(dom);
        self.seeds.drop_gone(dom);
        self.validity.drop_gone(dom);
        self.canvases.drop_gone(dom);
        self.element_events.drop_gone(dom);
        self.preloads.drop_gone(dom);
        self.adopted.drop_gone(dom);
        self.media.drop_gone(dom);
        self.editor.drop_gone(dom);
        self.animations.get_mut().smil_mut().drop_gone(dom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_waits_for_new_nodes_and_not_for_the_limit() {
        let limit = swb_dom::MAX_NODES;
        let bytes = 256 << 20;
        let need = |last: usize, now: usize| {
            let state = ReclaimState {
                nodes: last,
                ..ReclaimState::default()
            };
            state.need(now, 0, limit, bytes)
        };
        assert_eq!(need(0, 9_999), ReclaimNeed::None);
        assert_eq!(need(0, 10_000), ReclaimNeed::WhenIdle);
        assert_eq!(need(0, 20_000), ReclaimNeed::Now);
        // Half as many new ones in a larger document.
        assert_eq!(need(100_000, 149_000), ReclaimNeed::None);
        assert_eq!(need(100_000, 150_000), ReclaimNeed::WhenIdle);
        // Fewer near the limit.
        assert_eq!(need(limit - 48_000, limit - 36_000), ReclaimNeed::WhenIdle);
        assert_eq!(need(limit - 48_000, limit - 24_000), ReclaimNeed::Now);
        // Also when there is no room for `MIN_NODES`.
        assert_eq!(need(limit - 8_000, limit - 6_001), ReclaimNeed::None);
        assert_eq!(need(limit - 8_000, limit - 6_000), ReclaimNeed::WhenIdle);
        assert_eq!(need(limit - 2, limit), ReclaimNeed::Now);
        assert_eq!(need(limit, limit), ReclaimNeed::None);
        let limits = swb_dom::Limits::default();
        let mut state = ReclaimState {
            nodes: limits.max_nodes - 50_000,
            last: Some((Instant::now(), Duration::from_secs(60))),
            ..ReclaimState::default()
        };
        let can_wait = |state: &ReclaimState, fresh| state.can_wait(state.nodes + fresh, 0, limits);
        assert!(!can_wait(&state, 9000) && !state.is_rested(1));
        state.nodes = limits.max_nodes - 8000;
        assert!(can_wait(&state, 5999) && !can_wait(&state, 6000));
        state.last = Some((Instant::now(), Duration::ZERO));
        assert!(state.is_rested(20));
        // The nodes became fewer.
        assert_eq!(need(100_000, 50_000), ReclaimNeed::None);
        let texts = ReclaimState::default();
        assert_eq!(
            texts.need(100, 16 << 20, limit, bytes),
            ReclaimNeed::WhenIdle
        );
        assert_eq!(texts.need(100, 32 << 20, limit, bytes), ReclaimNeed::Now);
    }
}
