//! The changes of the DOM that an edit makes, and their record for undo.
//!
//! Each change goes through the public change functions of
//! [`Document`]: they feed the mutation observers, the reactions of
//! custom elements, the live ranges and the journal of the style system.
//! The editor has no other way to change the tree (ADR 0073).
//!
//! [`Edits`] keeps an [`Op`] for each change. An op has the old and the new
//! state, so that undo and redo can apply it backward and forward, and can
//! tell that a script changed the place since: such an op is left out
//! ([`Edits::revert`], [`Edits::replay`]).

use std::collections::HashMap;

use swb_dom::{Attribute, Document, LocalName, NodeId, QualName, ns};

/// One recorded change.
#[derive(Clone, Debug)]
pub(crate) enum Op {
    /// `node` came into `parent` before `next`.
    Insert {
        node: NodeId,
        parent: NodeId,
        next: Option<NodeId>,
    },
    /// `node` left `parent`, where it was before `next`.
    Remove {
        node: NodeId,
        parent: NodeId,
        next: Option<NodeId>,
    },
    /// The bytes `old` at `offset` of a text node became `new`.
    Data {
        node: NodeId,
        offset: usize,
        old: String,
        new: String,
    },
    /// An attribute without a namespace changed.
    Attr {
        node: NodeId,
        name: String,
        old: Option<String>,
        new: Option<String>,
    },
}

impl Op {
    /// The nodes that the op needs.
    pub(crate) fn nodes(&self) -> impl Iterator<Item = NodeId> {
        let (node, parent, next) = match self {
            Op::Insert { node, parent, next } | Op::Remove { node, parent, next } => {
                (*node, Some(*parent), *next)
            }
            Op::Data { node, .. } | Op::Attr { node, .. } => (*node, None, None),
        };
        std::iter::once(node).chain(parent).chain(next)
    }

    /// The memory that the op takes, about.
    pub(crate) fn bytes(&self) -> usize {
        let text = match self {
            Op::Insert { .. } | Op::Remove { .. } => 0,
            Op::Data { old, new, .. } => old.len() + new.len(),
            Op::Attr { name, old, new, .. } => {
                name.len()
                    + old.as_ref().map_or(0, String::len)
                    + new.as_ref().map_or(0, String::len)
            }
        };
        size_of::<Op>() + text
    }
}

/// The DOM during an edit.
pub(crate) struct Edits<'a> {
    dom: &'a mut Document,
    ops: Vec<Op>,
    copies: HashMap<NodeId, NodeId>,
}

impl<'a> Edits<'a> {
    /// An edit of `dom` without changes yet.
    pub(crate) fn new(dom: &'a mut Document) -> Edits<'a> {
        Edits {
            dom,
            ops: Vec::new(),
            copies: HashMap::new(),
        }
    }

    /// The DOM.
    pub(crate) fn dom(&self) -> &Document {
        self.dom
    }

    /// The elements of [`Edits::clone_shallow`], each with the element from
    /// before the edit that it is a copy of: a copy has no computed style yet.
    pub(crate) fn copies(&self) -> &HashMap<NodeId, NodeId> {
        &self.copies
    }

    /// [`Document::park_selection`].
    pub(crate) fn park_selection(&mut self) -> bool {
        self.dom.park_selection()
    }

    /// The recorded changes.
    pub(crate) fn into_ops(self) -> Vec<Op> {
        self.ops
    }

    fn note<E: std::fmt::Display>(what: &str, result: Result<(), E>) -> bool {
        match result {
            Ok(()) => true,
            Err(error) => {
                log::warn!("an edit cannot {what}: {error}");
                false
            }
        }
    }

    /// Puts `node` into `parent` before `next` (at the end without); a node
    /// that is somewhere else leaves its place.
    pub(crate) fn insert(&mut self, parent: NodeId, node: NodeId, next: Option<NodeId>) {
        let next = if next == Some(node) {
            self.dom.node(node).next_sibling()
        } else {
            next
        };
        if self.dom.parent(node) == Some(parent) && self.dom.node(node).next_sibling() == next {
            return;
        }
        self.remove(node);
        if Self::note("insert a node", self.dom.insert_before(parent, node, next)) {
            self.ops.push(Op::Insert { node, parent, next });
        }
    }

    /// Puts `node` right after `reference`.
    pub(crate) fn insert_after(&mut self, reference: NodeId, node: NodeId) {
        if reference != node
            && let Some(parent) = self.dom.parent(reference)
        {
            let next = self.dom.node(reference).next_sibling();
            self.insert(parent, node, next);
        }
    }

    /// Puts `node` right before `reference`.
    pub(crate) fn insert_before(&mut self, reference: NodeId, node: NodeId) {
        if reference != node
            && let Some(parent) = self.dom.parent(reference)
        {
            self.insert(parent, node, Some(reference));
        }
    }

    /// Takes `node` out of the tree.
    pub(crate) fn remove(&mut self, node: NodeId) {
        let Some(parent) = self.dom.parent(node) else {
            return;
        };
        let next = self.dom.node(node).next_sibling();
        self.dom.remove(node);
        self.ops.push(Op::Remove { node, parent, next });
    }

    /// Replaces `count` bytes at `offset` of the text node `node`.
    pub(crate) fn replace_text(&mut self, node: NodeId, offset: usize, count: usize, new: &str) {
        let Some(text) = self.dom.char_data(node) else {
            return;
        };
        let Some(old) = text.get(offset..offset.saturating_add(count)) else {
            return;
        };
        if old == new {
            return;
        }
        let old = old.to_owned();
        if Self::note(
            "change a text",
            self.dom.replace_data(node, offset, count, new),
        ) {
            self.ops.push(Op::Data {
                node,
                offset,
                old,
                new: new.to_owned(),
            });
        }
    }

    /// Splits the text node `node` at `offset`: the new node with the rest
    /// of the text follows it. `None` at the limits of the document.
    pub(crate) fn split_text(&mut self, node: NodeId, offset: usize) -> Option<NodeId> {
        let rest = self.dom.char_data(node)?.get(offset..)?.to_owned();
        let parent = self.dom.parent(node)?;
        let next = self.dom.node(node).next_sibling();
        match self.dom.split_text(node, offset) {
            Ok(new) => {
                self.ops.push(Op::Data {
                    node,
                    offset,
                    old: rest,
                    new: String::new(),
                });
                self.ops.push(Op::Insert {
                    node: new,
                    parent,
                    next,
                });
                Some(new)
            }
            Err(error) => {
                log::warn!("an edit cannot split a text: {error}");
                None
            }
        }
    }

    /// Sets (or with `None` removes) an attribute without a namespace.
    pub(crate) fn set_attr(&mut self, node: NodeId, name: &str, value: Option<&str>) {
        let Some(element) = self.dom.element(node) else {
            return;
        };
        let old = element.attr(name).map(str::to_owned);
        if old.as_deref() == value {
            return;
        }
        let done = match value {
            Some(value) => Self::note("set an attribute", self.dom.set_attr(node, name, value)),
            None => self.dom.remove_attr(node, name),
        };
        if done {
            self.ops.push(Op::Attr {
                node,
                name: name.to_owned(),
                old,
                new: value.map(str::to_owned),
            });
        }
    }

    /// A new HTML element without a parent. `None` at the limits of the
    /// document.
    pub(crate) fn element(&mut self, name: &str) -> Option<NodeId> {
        self.element_with(name, Vec::new())
    }

    /// [`Edits::element`] with attributes.
    fn element_with(&mut self, name: &str, attrs: Vec<Attribute>) -> Option<NodeId> {
        let name = QualName::new(None, ns!(html), LocalName::from(name));
        self.dom
            .create_element(name, attrs)
            .map_err(|error| log::warn!("an edit cannot create an element: {error}"))
            .ok()
    }

    /// A new text node without a parent.
    pub(crate) fn text(&mut self, text: &str) -> Option<NodeId> {
        self.dom
            .create_text(text)
            .map_err(|error| log::warn!("an edit cannot create a text: {error}"))
            .ok()
    }

    /// A copy of the element `node` with its attributes, without its
    /// children.
    pub(crate) fn clone_shallow(&mut self, node: NodeId) -> Option<NodeId> {
        let element = self.dom.element(node)?;
        let (name, attrs) = (element.name.clone(), element.attributes().to_vec());
        let copy = self
            .dom
            .create_element(name, attrs)
            .map_err(|error| log::warn!("an edit cannot copy an element: {error}"))
            .ok()?;
        let original = self.copies.get(&node).copied().unwrap_or(node);
        self.copies.insert(copy, original);
        Some(copy)
    }

    /// Moves the children of `from`, from `first` on, to the end of `to`.
    pub(crate) fn move_children(&mut self, from: NodeId, first: Option<NodeId>, to: NodeId) {
        let mut next = first;
        while let Some(child) = next {
            next = self.dom.node(child).next_sibling();
            if self.dom.parent(child) != Some(from) {
                return;
            }
            self.insert(to, child, None);
        }
    }

    /// Replaces the element `node` with its children. Returns the first and
    /// the last of them.
    pub(crate) fn unwrap(&mut self, node: NodeId) -> Option<(NodeId, NodeId)> {
        let (first, last) = (
            self.dom.node(node).first_child(),
            self.dom.node(node).last_child(),
        );
        let mut next = first;
        while let Some(child) = next {
            next = self.dom.node(child).next_sibling();
            self.insert_before(node, child);
        }
        self.remove(node);
        first.zip(last)
    }

    /// Puts the siblings `first..=last` into `wrapper`, which takes their
    /// place.
    pub(crate) fn wrap(&mut self, first: NodeId, last: NodeId, wrapper: NodeId) {
        self.insert_before(first, wrapper);
        let mut next = Some(first);
        while let Some(child) = next {
            next = self.dom.node(child).next_sibling();
            self.insert(wrapper, child, None);
            if child == last {
                return;
            }
        }
    }

    /// Replaces the element `node` with a new one of the type `name`, with
    /// the same children, and the same attributes if `keep`. Returns the
    /// new element.
    pub(crate) fn rename(&mut self, node: NodeId, name: &str, keep: bool) -> Option<NodeId> {
        let attrs = if keep {
            self.dom.element(node)?.attributes().to_vec()
        } else {
            Vec::new()
        };
        let new = self.element_with(name, attrs)?;
        self.insert_before(node, new);
        self.move_children(node, self.dom.node(node).first_child(), new);
        self.remove(node);
        Some(new)
    }

    /// Splits the element `node` before its child `at` (at the end without):
    /// a copy with the children from `at` on follows it. Returns the copy.
    pub(crate) fn split_element(&mut self, node: NodeId, at: Option<NodeId>) -> Option<NodeId> {
        let copy = self.clone_shallow(node)?;
        self.insert_after(node, copy);
        self.move_children(node, at, copy);
        Some(copy)
    }

    /// Splits the element `node` before its child `at`, and returns the part
    /// from `at` on. It is a copy ([`Edits::split_element`]), except if it is
    /// long and the part before `at` is shorter: then that is the copy. So a
    /// command that cuts one line after the other from a long element does
    /// not move the rest each time.
    pub(crate) fn split_short(&mut self, node: NodeId, at: NodeId) -> Option<NodeId> {
        const LONG: usize = 32;
        let mut before = self.dom.node(at).prev_sibling();
        let mut rest = Some(at);
        let mut count = 0;
        while let (Some(b), Some(r)) = (before, rest) {
            before = self.dom.node(b).prev_sibling();
            rest = self.dom.node(r).next_sibling();
            count += 1;
        }
        let long = std::iter::successors(rest, |&n| self.dom.node(n).next_sibling())
            .take(LONG)
            .count()
            + count
            > LONG;
        if rest.is_none() || !long {
            return self.split_element(node, Some(at));
        }
        let copy = self.clone_shallow(node)?;
        self.insert_before(node, copy);
        while let Some(child) = self.dom.node(node).first_child().filter(|&c| c != at) {
            self.insert(copy, child, None);
        }
        Some(node)
    }

    /// Takes the ops back, the last one first. An op whose place a script
    /// changed is left out.
    pub(crate) fn revert(dom: &mut Document, ops: &[Op]) {
        for op in ops.iter().rev() {
            let result = match op {
                Op::Insert { node, parent, .. } => {
                    if dom.parent(*node) == Some(*parent) {
                        dom.remove(*node);
                    }
                    Ok(())
                }
                Op::Remove { node, parent, next } => put_back(dom, *node, *parent, *next),
                Op::Data {
                    node,
                    offset,
                    old,
                    new,
                } => swap_text(dom, *node, *offset, new, old),
                Op::Attr {
                    node,
                    name,
                    old,
                    new,
                } => swap_attr(dom, *node, name, new.as_deref(), old.as_deref()),
            };
            Self::note("undo a change", result);
        }
    }

    /// Makes the ops again.
    pub(crate) fn replay(dom: &mut Document, ops: &[Op]) {
        for op in ops {
            let result = match op {
                Op::Insert { node, parent, next } => put_back(dom, *node, *parent, *next),
                Op::Remove { node, parent, .. } => {
                    if dom.parent(*node) == Some(*parent) {
                        dom.remove(*node);
                    }
                    Ok(())
                }
                Op::Data {
                    node,
                    offset,
                    old,
                    new,
                } => swap_text(dom, *node, *offset, old, new),
                Op::Attr {
                    node,
                    name,
                    old,
                    new,
                } => swap_attr(dom, *node, name, old.as_deref(), new.as_deref()),
            };
            Self::note("redo a change", result);
        }
    }
}

/// Puts a detached `node` into `parent` before `next`; at the end if `next`
/// left. A node that a script put somewhere stays there.
fn put_back(
    dom: &mut Document,
    node: NodeId,
    parent: NodeId,
    next: Option<NodeId>,
) -> Result<(), swb_dom::DomError> {
    if dom.parent(node).is_some() {
        return Ok(());
    }
    let next = next.filter(|&n| dom.parent(n) == Some(parent));
    dom.insert_before(parent, node, next)
}

/// Replaces `from` at `offset` of a text node with `to`, if it is still
/// there.
fn swap_text(
    dom: &mut Document,
    node: NodeId,
    offset: usize,
    from: &str,
    to: &str,
) -> Result<(), swb_dom::DomError> {
    let same = dom
        .char_data(node)
        .and_then(|t| t.get(offset..offset + from.len()))
        .is_some_and(|t| t == from);
    if !same {
        return Ok(());
    }
    dom.replace_data(node, offset, from.len(), to)
}

/// Sets an attribute from `from` to `to`, if it still has the value `from`.
fn swap_attr(
    dom: &mut Document,
    node: NodeId,
    name: &str,
    from: Option<&str>,
    to: Option<&str>,
) -> Result<(), swb_dom::DomError> {
    if dom.element(node).map(|e| e.attr(name)) != Some(from) {
        return Ok(());
    }
    if let Some(value) = to {
        return dom.set_attr(node, name, value);
    }
    dom.remove_attr(node, name);
    Ok(())
}
