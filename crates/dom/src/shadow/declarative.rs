//! Declarative shadow roots (HTML "attempt to attach a declarative shadow root",
//! <https://html.spec.whatwg.org/multipage/parsing.html#parsing-main-inhead>;
//! ADR 0036 section 10, ADR 0205): a `template` with `shadowrootmode` becomes the shadow
//! root of its parent.
//!
//! The parser of a page does it at the start tag of the template
//! ([`Document::attach_parser_root`]): what follows goes into the root, and scripts in it
//! run. `setHTMLUnsafe()` and `Document.parseHTMLUnsafe()` do it in a pass over the parsed
//! tree ([`Document::attach_declarative_roots`]). `innerHTML`, `insertAdjacentHTML()`,
//! `DOMParser` and documents of `XMLHttpRequest` keep the template (measured).
//!
//! Departures, as in Chromium 148 (`tools/probes/dom-view-members.json`): the attributes
//! `shadowrootslotassignment`, `shadowrootcustomelementregistry` and
//! `shadowrootreferencetarget` mean nothing (Chrome 159 knows them), and an `attachShadow()`
//! that uses a declarative root again keeps the flags of the template.

use std::collections::HashSet;

use super::{AttachError, ShadowRootInit};
use crate::mutation::DomError;
use crate::parser::MAX_TREE_DEPTH;
use crate::tree::{Document, NodeData, NodeId, ShadowRootMode, SlotAssignment};

/// The shadow root that the attributes of a `template` ask for; `attr` gives the value of
/// one. The values of `shadowrootmode` are ASCII case-insensitive and not trimmed; the flags
/// are boolean attributes (their value does not matter).
pub(crate) fn root_options<'a>(attr: impl Fn(&str) -> Option<&'a str>) -> Option<ShadowRootInit> {
    let mode = attr("shadowrootmode")?;
    let mode = if mode.eq_ignore_ascii_case("open") {
        ShadowRootMode::Open
    } else if mode.eq_ignore_ascii_case("closed") {
        ShadowRootMode::Closed
    } else {
        return None;
    };
    Some(ShadowRootInit {
        mode,
        slot_assignment: SlotAssignment::Named,
        delegates_focus: attr("shadowrootdelegatesfocus").is_some(),
        clonable: attr("shadowrootclonable").is_some(),
        serializable: attr("shadowrootserializable").is_some(),
    })
}

/// A template that becomes a shadow root.
struct Found {
    host: NodeId,
    template: NodeId,
    contents: NodeId,
    init: ShadowRootInit,
}

impl Document {
    /// The shadow root that the parser of a page makes for `host` at the start tag of a
    /// template with `init`. `None` if the template stays an ordinary one: `host` cannot
    /// have a root, has one already (also a declarative one), or its definition disables
    /// roots.
    ///
    /// Roots stop at a depth of twice [`MAX_TREE_DEPTH`], counted through the hosts, as the
    /// elements of one tree do: each root starts a tree of its own, and a page could nest
    /// 100,000 of them. Chromium has no such limit and does not finish such a page.
    pub(crate) fn attach_parser_root(
        &mut self,
        host: NodeId,
        init: ShadowRootInit,
    ) -> Option<NodeId> {
        if self.element(host)?.is_shadow_host()
            || self
                .shadow_including_ancestors(host)
                .nth(2 * MAX_TREE_DEPTH)
                .is_some()
        {
            return None;
        }
        let root = self
            .attach_shadow(host, init, self.disables_shadow(host))
            .ok()?;
        self.set_declarative(root, true);
        Some(root)
    }

    /// Attaches the declarative shadow roots below `top` (a fragment or a
    /// document that the parser has just made), those in template contents
    /// and in the new roots too. A `template` that is a child of `top`
    /// itself (or of the contents of another template), or whose parent
    /// cannot have a shadow root, stays. Of the templates of one host the
    /// first with a valid mode wins; the others stay.
    ///
    /// The walk is iterative and each node is visited once: a script can
    /// nest 100,000 templates.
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
                // The host is taken before `attach_shadow` is tried: the
                // first declarative template of a host decides, also when
                // its root cannot be attached (the checks of the host do not
                // depend on the template).
                if let Some(host) = self.parent(node).filter(|&host| host != tree)
                    && let Some(init) = root_options(|name| element.attr(name))
                    && hosts.insert(host)
                {
                    found.push(Found {
                        host,
                        template: node,
                        contents,
                        init,
                    });
                }
            }
        }
        // The inner ones first, among the nodes of the inert document: a
        // root that moves to another document takes all roots in it along,
        // once.
        for Found {
            host,
            template,
            contents,
            init,
        } in found.into_iter().rev()
        {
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

    /// The root of `host` if it is declarative and has the mode of `mode`:
    /// `attachShadow` empties it and uses it again (DOM "attach a shadow
    /// root", step 4). The flags stay those of the template (Chromium).
    /// `None` for a host without a declarative root.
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
    use super::{AttachError, ShadowRootInit};
    use crate::tree::{ShadowRootMode, SlotAssignment};
    use crate::{Document, NodeId, ShadowOptions, html_with_roots, parse_document, parse_html};

    /// A document that the parser made from `markup`, with the declarative
    /// roots attached; and the first element with the local name `name`.
    fn page(markup: &str) -> (Document, NodeId) {
        let mut doc = parse_html("");
        let parsed = parse_document(&mut doc, markup).expect("document");
        doc.attach_declarative_roots(parsed).expect("roots");
        (doc, parsed)
    }

    fn find(doc: &Document, top: NodeId, name: &str) -> NodeId {
        doc.descendants(top)
            .find(|&n| doc.element(n).is_some_and(|e| &**e.local_name() == name))
            .expect("the element")
    }

    fn init(mode: ShadowRootMode) -> ShadowRootInit {
        ShadowRootInit {
            mode,
            slot_assignment: SlotAssignment::Named,
            delegates_focus: false,
            clonable: false,
            serializable: false,
        }
    }

    /// Many and deep declarative roots: an iterative pass.
    #[test]
    fn deep() {
        let mut doc = parse_html("");
        let depth = 20_000;
        let markup = "<div><template shadowrootmode=open>".repeat(depth);
        let parsed = parse_document(&mut doc, &markup).expect("document");
        doc.attach_declarative_roots(parsed).expect("roots");
        let mut roots = 0;
        let mut at: NodeId = find(&doc, parsed, "body");
        while let Some(host) = doc.children(at).next() {
            let Some(root) = doc.shadow_root(host) else {
                break;
            };
            roots += 1;
            at = root;
        }
        assert!(roots > 100, "{roots}");
    }

    #[test]
    fn the_first_template_with_a_mode_wins() {
        let (doc, top) = page(
            "<p><template shadowrootmode=x>a</template><template shadowrootmode=OPEN>b</template>\
             <template shadowrootmode=closed>c</template></p>",
        );
        let p = find(&doc, top, "p");
        let root = doc.shadow_root(p).expect("a root");
        let data = doc.shadow_root_data(root).expect("data");
        assert_eq!(data.mode, ShadowRootMode::Open);
        assert!(data.declarative);
        assert_eq!(crate::inner_html(&doc, root), "b");
        // The other two stay: the invalid one and the closed one.
        assert_eq!(doc.children(p).count(), 2);
    }

    #[test]
    fn flags_are_boolean_attributes_and_slot_assignment_is_ignored() {
        let (doc, top) = page(
            "<p><template shadowrootmode=open shadowrootdelegatesfocus=false \
             shadowrootclonable shadowrootslotassignment=manual>a</template></p>",
        );
        let root = doc.shadow_root(find(&doc, top, "p")).expect("a root");
        let data = doc.shadow_root_data(root).expect("data");
        assert!(data.delegates_focus && data.clonable && !data.serializable);
        assert_eq!(data.slot_assignment, SlotAssignment::Named);
    }

    #[test]
    fn a_template_that_cannot_make_a_root_stays() {
        let (doc, top) = page(
            "<a><template shadowrootmode=open>x</template></a><template shadowrootmode=open>y</template>\
             <div><template>z<p><template shadowrootmode=open>in</template></p></template></div>",
        );
        // `a` cannot have a root: its template stays.
        let a = find(&doc, top, "a");
        assert!(doc.shadow_root(a).is_none());
        assert_eq!(doc.children(a).count(), 1);
        // The template of the body (a document's `body` can have a root) becomes its root.
        let body = find(&doc, top, "body");
        let root = doc.shadow_root(body).expect("the root of the body");
        assert_eq!(crate::inner_html(&doc, root), "y");
        assert_eq!(doc.children(body).count(), 2);
        // The root in the contents of an ordinary template.
        let ordinary = find(&doc, top, "div");
        let template = doc.children(ordinary).next().expect("the template");
        let contents = doc
            .element(template)
            .and_then(|e| e.template_contents)
            .expect("its contents");
        assert!(
            doc.descendants(contents)
                .any(|n| doc.shadow_root(n).is_some())
        );
    }

    #[test]
    fn attach_shadow_uses_a_declarative_root_of_its_mode_again() {
        let (mut doc, top) =
            page("<p><template shadowrootmode=open shadowrootserializable>a</template></p>");
        let p = find(&doc, top, "p");
        let root = doc.shadow_root(p).expect("a root");
        assert_eq!(
            doc.attach_shadow(p, init(ShadowRootMode::Closed), false),
            Err(AttachError::Mode)
        );
        assert_eq!(
            doc.attach_shadow(p, init(ShadowRootMode::Open), false),
            Ok(root)
        );
        // Emptied, no longer declarative, with the flags of the template.
        assert_eq!(doc.children(root).count(), 0);
        let data = doc.shadow_root_data(root).expect("data");
        assert!(!data.declarative && data.serializable);
        assert_eq!(
            doc.attach_shadow(p, init(ShadowRootMode::Open), false),
            Err(AttachError::Exists)
        );
    }

    #[test]
    fn get_html_writes_the_roots_that_the_options_name() {
        let (doc, top) = page(
            "<div id=h><template shadowrootmode=closed shadowrootclonable shadowrootserializable \
             shadowrootdelegatesfocus><b>x</b></template>t</div><br>",
        );
        let h = find(&doc, top, "div");
        let root = doc.shadow_root(h);
        // A closed root has no `shadowRoot`, but the arena knows it.
        let root = root.expect("a root");
        let none = ShadowOptions::default();
        assert_eq!(html_with_roots(&doc, h, &none), "t");
        let serializable = ShadowOptions {
            serializable: true,
            ..ShadowOptions::default()
        };
        let want = "<template shadowrootmode=\"closed\" shadowrootdelegatesfocus=\"\" \
                    shadowrootserializable=\"\" shadowrootclonable=\"\"><b>x</b></template>t";
        assert_eq!(html_with_roots(&doc, h, &serializable), want);
        let named = ShadowOptions {
            serializable: false,
            roots: [root].into(),
        };
        assert_eq!(html_with_roots(&doc, h, &named), want);
        // The children of a root: its own root is not written.
        assert_eq!(html_with_roots(&doc, root, &named), "<b>x</b>");
        assert_eq!(html_with_roots(&doc, find(&doc, top, "br"), &named), "");
    }
}
