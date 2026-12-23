//! Declarative shadow roots of `setHTMLUnsafe()` and
//! `Document.parseHTMLUnsafe()` (HTML "attempt to attach a declarative
//! shadow root", <https://html.spec.whatwg.org/multipage/parsing.html#parsing-main-inhead>;
//! ADR 0073).
//!
//! The parser makes ordinary `template` elements; a pass over the parsed
//! tree then turns those with `shadowrootmode` into the shadow roots of
//! their parents. The parser of the page's own document has no such pass.

use std::collections::HashSet;

use super::{AttachError, ShadowRootInit};
use crate::mutation::DomError;
use crate::tree::{Document, ElementData, NodeData, NodeId, ShadowRootMode, SlotAssignment};

/// The shadow root that the attributes of a `template` ask for.
fn root_options(template: &ElementData) -> Option<ShadowRootInit> {
    let is = |name: &str, value: &str| {
        let attribute = template.attr(name);
        attribute.is_some_and(|v| v.eq_ignore_ascii_case(value))
    };
    let mode = if is("shadowrootmode", "open") {
        ShadowRootMode::Open
    } else if is("shadowrootmode", "closed") {
        ShadowRootMode::Closed
    } else {
        return None;
    };
    Some(ShadowRootInit {
        mode,
        slot_assignment: if is("shadowrootslotassignment", "manual") {
            SlotAssignment::Manual
        } else {
            SlotAssignment::Named
        },
        delegates_focus: template.attr("shadowrootdelegatesfocus").is_some(),
        clonable: template.attr("shadowrootclonable").is_some(),
        serializable: template.attr("shadowrootserializable").is_some(),
    })
}

impl Document {
    /// Attaches the declarative shadow roots below `top` (a fragment or a
    /// document that the parser has just made), those in template contents
    /// and in the new roots too. A `template` that is a child of `top`
    /// itself, or whose parent cannot have a shadow root, stays.
    ///
    /// # Errors
    ///
    /// The node limit.
    pub fn attach_declarative_roots(&mut self, top: NodeId) -> Result<(), DomError> {
        // The first template of each host, an outer one before those in
        // its contents.
        let mut found = Vec::new();
        let mut hosts = HashSet::new();
        let mut trees = vec![top];
        while let Some(tree) = trees.pop() {
            for node in self.descendants(tree) {
                let Some(element) = self.element(node) else {
                    continue;
                };
                let Some(contents) = element.template_contents else {
                    continue;
                };
                trees.push(contents);
                if let Some(host) = self.parent(node).filter(|&host| host != tree)
                    && let Some(init) = root_options(element)
                    && hosts.insert(host)
                {
                    found.push((host, node, contents, init));
                }
            }
        }
        // The inner ones first, among the nodes of the inert document: a
        // root that moves to another document takes all roots in it along,
        // once.
        for (host, template, contents, init) in found.into_iter().rev() {
            let root = match self.attach_shadow(host, init, false) {
                Ok(root) => root,
                Err(AttachError::Limit(error)) => return Err(error),
                Err(_) => continue,
            };
            self.set_declarative(root, true);
            self.remove_node(template, true);
            self.insert(contents, root, None, true);
        }
        Ok(())
    }

    /// The root of `host` if it is declarative and has the mode of `init`:
    /// `attachShadow` empties it and uses it again (DOM "attach a shadow
    /// root" step 4). `None` for a host without a declarative root.
    ///
    /// # Errors
    ///
    /// [`AttachError::Mode`] for the other mode.
    pub(super) fn reuse_declarative(
        &mut self,
        host: NodeId,
        mode: ShadowRootMode,
    ) -> Result<Option<NodeId>, AttachError> {
        let root = self.shadow_root(host);
        let Some((root, data)) = root.and_then(|root| Some((root, self.shadow_root_data(root)?)))
        else {
            return Ok(None);
        };
        if !data.declarative {
            return Ok(None);
        }
        if data.mode != mode {
            return Err(AttachError::Mode);
        }
        self.set_declarative(root, false);
        while let Some(child) = self.children(root).next() {
            self.remove(child);
        }
        Ok(Some(root))
    }

    fn set_declarative(&mut self, root: NodeId, declarative: bool) {
        if let NodeData::ShadowRoot(data) = &mut self.node_mut(root).data {
            data.declarative = declarative;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{NodeId, parse_document, parse_html};

    /// Many and deep declarative roots: an iterative pass.
    #[test]
    fn deep() {
        let mut doc = parse_html("");
        let depth = 20_000;
        let markup = "<div><template shadowrootmode=open>".repeat(depth);
        let parsed = parse_document(&mut doc, &markup).expect("document");
        doc.attach_declarative_roots(parsed).expect("roots");
        let mut roots = 0;
        let mut at: NodeId = doc
            .descendants(parsed)
            .find(|&n| doc.element(n).is_some_and(|e| &**e.local_name() == "body"))
            .expect("body");
        while let Some(host) = doc.children(at).next() {
            let Some(root) = doc.shadow_root(host) else {
                break;
            };
            roots += 1;
            at = root;
        }
        assert!(roots > 100, "{roots}");
    }
}
