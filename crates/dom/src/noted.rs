//! The nodes with a change that the journal does not hold (a new variant of
//! [`Change`](crate::Change) made every recorded change dearer), for the
//! engine's restyle: elements that became defined or undefined
//! ([`Document::take_defined_changed`]), and nodes with another parent in the
//! flat tree ([`Document::take_flat_changes`]).
//!
//! [`Document::take_defined_changed`]: crate::Document::take_defined_changed
//! [`Document::take_flat_changes`]: crate::Document::take_flat_changes

use crate::tree::NodeId;

/// More nodes than this are not listed.
const MAX_NODES: usize = 10_000;

/// Some nodes, in the order of their changes; a node can be there more than
/// once.
#[derive(Clone, Debug, Default)]
pub struct NotedNodes {
    nodes: Vec<NodeId>,
    too_many: bool,
}

impl NotedNodes {
    pub(crate) fn note(&mut self, node: NodeId) {
        if self.too_many || self.nodes.last() == Some(&node) {
            return;
        }
        if self.nodes.len() == MAX_NODES {
            self.nodes = Vec::new();
            self.too_many = true;
        } else {
            self.nodes.push(node);
        }
    }

    /// How many more nodes can be listed.
    pub(crate) fn room(&self) -> usize {
        if self.too_many {
            0
        } else {
            MAX_NODES - self.nodes.len()
        }
    }

    /// True if no node changed.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && !self.too_many
    }

    /// The nodes; `None` if they were too many to list.
    pub fn nodes(&self) -> Option<&[NodeId]> {
        (!self.too_many).then_some(&*self.nodes)
    }
}

/// The changes of the flat tree that the journal does not hold (a new shadow
/// root, and the assigned nodes of slots).
#[derive(Clone, Debug, Default)]
pub struct FlatChanges {
    /// The nodes that have another flat parent, or none any more: the light
    /// children of a new host, the nodes that a slot got or lost, and the
    /// fallback content of a slot that got its first node or lost its last
    /// one. A node that was itself inserted or removed can be missing.
    pub moved: NotedNodes,
    /// The hosts and slots whose flat children changed.
    pub parents: NotedNodes,
}

impl FlatChanges {
    /// True if nothing changed.
    pub fn is_empty(&self) -> bool {
        self.moved.is_empty() && self.parents.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_nodes_are_not_listed() {
        let mut noted = NotedNodes::default();
        assert!(noted.is_empty());
        for _ in 0..3 {
            noted.note(NodeId::DOCUMENT);
        }
        assert_eq!(noted.nodes(), Some(&[NodeId::DOCUMENT][..]));
        let mut doc = crate::Document::new();
        for _ in 0..MAX_NODES {
            let text = doc.create_text("").expect("room");
            noted.note(text);
        }
        assert!(!noted.is_empty() && noted.nodes().is_none());
    }
}
