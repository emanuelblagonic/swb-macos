//! Editable content: `contenteditable`, `document.designMode` and the
//! commands of `document.execCommand` (ADR 0073).
//!
//! An edit is one call of [`DocumentState::edit`]: it brings the styles
//! up to date, reads the paragraphs around the selection from the DOM and the
//! styles ([`flow`]), changes the DOM through the change functions of
//! `swb_dom` with a record for undo ([`edits`], [`undo`]), and sets the
//! selection. The edits are in [`insert`], [`delete`], [`style`], [`block`] and
//! [`html`] (markup that a command inserts; a paste goes through [`clean`]
//! first), on the context [`cx::Cx`]. The caret in the layout is in [`lines`],
//! its movement in [`motion`].
//!
//! The behavior follows the draft
//! <https://w3c.github.io/editing/docs/execCommand/> where Chromium 148 does,
//! else Chromium (measured with local pages); the departures are in the ADR.
//!
//! [`DocumentState::edit`]: crate::document::DocumentState::edit

mod block;
mod clean;
mod commands;
mod controls;
mod cx;
mod delete;
mod edits;
mod flow;
mod html;
mod insert;
mod lines;
mod motion;
mod style;
mod undo;

use std::collections::HashSet;

use swb_dom::{Boundary, Document, NodeId};

use cx::Typing;
use undo::{Ends, History};

/// The state of the editor of a document.
#[derive(Debug, Default)]
pub(crate) struct Editor {
    history: History,
    /// The style of the next typed text, while the caret is at the point.
    typing: Option<(Boundary, Typing)>,
    /// The generation of the DOM when `typing` was set: a change of the
    /// document (by a script) ends the style of the next text.
    typing_at: u64,
    /// `styleWithCSS`.
    css: bool,
    /// `defaultParagraphSeparator` is `p`.
    separate_with_p: bool,
    /// The horizontal position that up and down keep, while the focus of the
    /// selection is at the point.
    column: Option<(Boundary, f32)>,
    /// The text of the running composition.
    composition: Option<Ends>,
    /// The text that the last edit typed.
    typed: Option<Ends>,
}

impl Editor {
    /// Adds the editing hosts, each with a node that an undo or a redo in it puts back.
    pub(crate) fn add_links(&self, links: &mut Vec<(NodeId, NodeId)>) {
        self.history.add_links(links);
    }

    /// Adds the nodes that the editor names.
    pub(crate) fn add_nodes(&self, nodes: &mut HashSet<NodeId>) {
        for (anchor, focus) in [self.composition, self.typed].into_iter().flatten() {
            nodes.extend([anchor.node, focus.node]);
        }
    }

    /// Forgets the editing hosts that left the arena `dom`.
    pub(crate) fn drop_gone(&mut self, dom: &Document) {
        self.history.drop_gone(dom);
    }
}

/// The place of the caret of editable content, for painting: the editing
/// host and the boundary point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CaretPoint {
    pub(crate) host: NodeId,
    pub(crate) at: Boundary,
}
