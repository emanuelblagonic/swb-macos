//! The history of the edits, for undo and redo.
//!
//! A unit is what one undo takes back: one command, or a run of typed text or
//! of deletions. It has the changes of the DOM ([`Op`]) and the selections
//! before and after. A change by a script stays out of the history: undo
//! leaves out each op whose place such a change took away (ADR 0073). One
//! history serves all editing hosts of a document; a host takes back its own
//! units only.

use swb_dom::{Boundary, Document, NodeId};

use super::edits::{Edits, Op};

/// The most units of a document.
const MAX_UNITS: usize = 1000;

/// The most memory that the units of a document take, about.
const MAX_BYTES: usize = 8 << 20;

/// The anchor and the focus of a selection.
pub(crate) type Ends = (Boundary, Boundary);

/// What a unit did: edits of the same kind can join one unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnitKind {
    Typing,
    Backspace,
    ForwardDelete,
    /// A composition: its steps join.
    Composition,
    /// Joins nothing.
    Command,
}

/// What one undo takes back.
#[derive(Clone, Debug)]
pub(crate) struct Unit {
    pub(crate) host: NodeId,
    pub(crate) kind: UnitKind,
    pub(crate) ops: Vec<Op>,
    /// The selection that undo sets.
    pub(crate) before: Ends,
    /// The selection that redo sets.
    pub(crate) after: Ends,
}

impl Unit {
    fn bytes(&self) -> usize {
        size_of::<Unit>() + self.ops.iter().map(Op::bytes).sum::<usize>()
    }

    /// Takes the ops back.
    pub(crate) fn revert(&self, dom: &mut Document) {
        Edits::revert(dom, &self.ops);
    }

    /// Makes the ops again.
    pub(crate) fn replay(&self, dom: &mut Document) {
        Edits::replay(dom, &self.ops);
    }
}

/// The history of a document.
#[derive(Debug, Default)]
pub(crate) struct History {
    undo: Vec<(Unit, usize)>,
    redo: Vec<Unit>,
    /// The memory of the units in `undo`. Those in `redo` were there.
    bytes: usize,
}

impl History {
    /// Adds the editing hosts, each with a node that undo or redo needs.
    pub(crate) fn add_links(&self, links: &mut Vec<(NodeId, NodeId)>) {
        let units = self.undo.iter().map(|(unit, _)| unit).chain(&self.redo);
        for unit in units {
            let nodes = unit.ops.iter().flat_map(Op::nodes);
            links.extend(nodes.map(|node| (unit.host, node)));
        }
    }

    /// Drops the units of the hosts that left the arena `dom`.
    pub(crate) fn drop_gone(&mut self, dom: &Document) {
        self.undo.retain(|(unit, _)| dom.has(unit.host));
        self.redo.retain(|unit| dom.has(unit.host));
        self.bytes = self.undo.iter().map(|(_, size)| size).sum();
    }

    /// Notes an edit that began with the selection `began`. It joins the last
    /// unit if it goes on from there.
    pub(crate) fn push(&mut self, unit: Unit, began: Ends) {
        self.redo.clear();
        let bytes = unit.bytes();
        self.bytes += bytes;
        if let Some((last, size)) = self.undo.last_mut()
            && last.host == unit.host
            && last.kind == unit.kind
            && *size + bytes < MAX_BYTES / 4
            && match unit.kind {
                UnitKind::Command => false,
                UnitKind::Typing => began.0 == began.1 && last.after == began,
                UnitKind::Backspace | UnitKind::ForwardDelete => last.after == began,
                UnitKind::Composition => true,
            }
        {
            last.after = unit.after;
            if unit.kind == UnitKind::Backspace {
                last.before.1 = unit.before.1;
            }
            last.ops.extend(unit.ops);
            *size += bytes;
        } else {
            self.undo.push((unit, bytes));
        }
        let mut old = self.undo.len().saturating_sub(MAX_UNITS);
        let mut rest = self.bytes;
        for (i, (_, size)) in self.undo.iter().enumerate() {
            if i >= old && rest <= MAX_BYTES {
                break;
            }
            rest = rest.saturating_sub(*size);
            old = old.max(i + 1);
        }
        self.bytes = rest;
        self.undo.drain(..old);
    }

    /// Ends the run of the last unit: the next edit starts a new one.
    pub(crate) fn close(&mut self) {
        if let Some((last, _)) = self.undo.last_mut() {
            last.kind = UnitKind::Command;
        }
    }

    /// True if there is something to undo (or to redo) in `host`.
    pub(crate) fn has(&self, host: NodeId, redo: bool) -> bool {
        if redo {
            self.redo.iter().any(|u| u.host == host)
        } else {
            self.undo.iter().any(|(u, _)| u.host == host)
        }
    }

    /// The last unit of `host`, taken out.
    pub(crate) fn take(&mut self, host: NodeId, redo: bool) -> Option<Unit> {
        if redo {
            let i = self.redo.iter().rposition(|u| u.host == host)?;
            return Some(self.redo.remove(i));
        }
        let i = self.undo.iter().rposition(|(u, _)| u.host == host)?;
        let (unit, bytes) = self.undo.remove(i);
        self.bytes = self.bytes.saturating_sub(bytes);
        Some(unit)
    }

    /// Puts a unit back after its undo (then it can be redone) or its redo.
    pub(crate) fn put(&mut self, unit: Unit, undone: bool) {
        if undone {
            self.redo.push(unit);
        } else {
            let bytes = unit.bytes();
            self.bytes += bytes;
            self.undo.push((unit, bytes));
        }
    }
}

/// `b` if it is still a place in `host`: an offset past the end of its node
/// moves there.
pub(crate) fn valid(dom: &Document, host: NodeId, b: Boundary) -> Option<Boundary> {
    dom.get(b.node)?;
    let inside =
        dom.is_connected(b.node) && (b.node == host || dom.ancestors(b.node).any(|n| n == host));
    if !inside {
        return None;
    }
    let offset = match dom.char_data(b.node) {
        Some(text) => super::flow::to_u32(text.floor_char_boundary(b.offset as usize)),
        None => b.offset.min(super::flow::to_u32(dom.child_count(b.node))),
    };
    Some(Boundary::new(b.node, offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(node: NodeId, offset: u32) -> Ends {
        let b = Boundary::new(node, offset);
        (b, b)
    }

    fn typed(node: NodeId, offset: u32, text: &str) -> Unit {
        Unit {
            host: NodeId::DOCUMENT,
            kind: UnitKind::Typing,
            ops: vec![Op::Data {
                node,
                offset: offset as usize,
                old: String::new(),
                new: text.to_owned(),
            }],
            before: at(node, offset),
            after: at(node, offset + text.len() as u32),
        }
    }

    #[test]
    fn typing_joins_and_the_memory_is_bounded() {
        let node = NodeId::DOCUMENT;
        let mut history = History::default();
        history.push(typed(node, 0, "a"), at(node, 0));
        history.push(typed(node, 1, "b"), at(node, 1));
        assert_eq!(history.undo.len(), 1);
        // The caret moved: a new unit.
        history.push(typed(node, 7, "c"), at(node, 7));
        assert_eq!(history.undo.len(), 2);
        let big = "x".repeat(MAX_BYTES / 3);
        for i in 0..20 {
            history.push(typed(node, 100 * i, &big), at(node, 100 * i));
        }
        assert!(history.bytes <= MAX_BYTES && history.undo.len() <= 3);
        for i in 0..3000 {
            history.push(typed(node, 2 * i, "y"), at(node, 2 * i));
        }
        assert!(history.undo.len() <= MAX_UNITS);
        let sum: usize = history.undo.iter().map(|(_, b)| b).sum();
        assert_eq!(sum, history.bytes);
    }
}
