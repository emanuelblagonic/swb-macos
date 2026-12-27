//! The tree version of a document, for the iterators of `XPath` results.
//!
//! An iterator result of `document.evaluate()` is invalid after a change of
//! the tree of its document (DOM §8, <https://dom.spec.whatwg.org/#xpath>;
//! Chromium measured in `tools/probes/dom-xpath.json`, case `mutation`). The
//! version of a document grows with each change of a child list, of an
//! attribute or of character data of a node of that document, also of a
//! detached node, and not with a change of another document in the same
//! arena. A change of the `style` attribute that the CSSOM makes does not
//! count ([`Document::quiet_tree_versions`]).
//!
//! Counting starts with the first request of a version
//! ([`Document::tree_version`]): the versions of a program that never makes
//! an iterator cost nothing.

use std::cell::Cell;

use crate::journal::Change;
use crate::tree::{Document, NodeId};

/// The versions of the documents of an arena, and whether they are counted.
#[derive(Clone, Debug, Default)]
pub(crate) struct TreeVersions {
    watching: Cell<bool>,
    /// Above 0 while the CSSOM writes the `style` attribute.
    quiet: u32,
    /// The version of each document that had a change since counting began.
    versions: Vec<(NodeId, u64)>,
}

impl TreeVersions {
    pub(crate) fn is_watching(&self) -> bool {
        self.watching.get() && self.quiet == 0
    }
}

impl Document {
    /// The version of the document node `document`: a number that grows with
    /// each change of its tree. The first call starts the count.
    pub fn tree_version(&self, document: NodeId) -> u64 {
        self.tree_versions.watching.set(true);
        let found = self
            .tree_versions
            .versions
            .iter()
            .find(|(d, _)| *d == document);
        found.map_or(0, |&(_, version)| version)
    }

    /// While `quiet` is true, changes do not grow the versions. The CSSOM
    /// wraps its write of the `style` attribute in it.
    pub fn quiet_tree_versions(&mut self, quiet: bool) {
        let versions = &mut self.tree_versions;
        versions.quiet = if quiet {
            versions.quiet + 1
        } else {
            versions.quiet.saturating_sub(1)
        };
    }

    /// Grows the version of the document of the node that `change` is about.
    pub(crate) fn note_tree_version(&mut self, change: &Change<'_>) {
        let node = match change {
            Change::Children { parent, .. } => *parent,
            Change::Attribute { element, .. } => *element,
            Change::Text { node, .. } => *node,
            Change::TopLayer { .. } => return,
        };
        let document = self.node(node).owner;
        let versions = &mut self.tree_versions.versions;
        match versions.iter_mut().find(|(d, _)| *d == document) {
            Some((_, version)) => *version += 1,
            None => versions.push((document, 1)),
        }
    }
}
