//! The nodes that nothing can reach any more leave the arena (ADR 0196).
//!
//! A removed node stays in the arena, because a script or the engine can hold it.
//! The host finds out now and then which detached trees nobody holds: it asks for
//! them here ([`Document::detached_trees`]) and gives back the unreachable ones
//! ([`Document::free_trees`]). Their slots take new nodes. A [`NodeId`] has the
//! generation of its slot, so an id of a freed node never names the node that
//! came after it: it reads as an empty detached comment, like the id of a node
//! that a transplant took (`transplant.rs`).

use std::collections::HashMap;

use crate::tree::{Document, NodeData, NodeId};

/// Nodes that live and die together: a detached tree with its template contents and
/// shadow roots. A document that a script made is one too, with the inert document of
/// its templates.
#[derive(Clone, Debug, Default)]
pub struct DetachedTree {
    /// The roots (one, or a document and its inert document).
    pub roots: Vec<NodeId>,
    /// All nodes, with the roots.
    pub nodes: Vec<NodeId>,
    /// The document that a script made and that is the node document of the tree:
    /// `ownerDocument` leads from the tree to it. The way back does not exist.
    pub document: Option<NodeId>,
}

impl Document {
    /// The detached trees of the arena. The document of [`NodeId::DOCUMENT`] and the
    /// inert document of its templates stay.
    pub fn detached_trees(&self) -> Vec<DetachedTree> {
        // The document that a template contents owner belongs to.
        let owners: HashMap<NodeId, NodeId> = self
            .template_owners
            .iter()
            .map(|(document, inert)| (*inert, *document))
            .filter(|(inert, document)| inert != document)
            .collect();
        let mut trees: Vec<DetachedTree> = Vec::new();
        // The trees of the documents.
        let mut documents: HashMap<NodeId, usize> = HashMap::new();
        for root in self.node_ids() {
            let node = self.node(root);
            if root == NodeId::DOCUMENT
                || node.parent.is_some()
                || self.template_hosts.contains_key(&root)
                || self.shadow_host(root).is_some()
            {
                continue;
            }
            let document = owners.get(&node.owner).copied().unwrap_or(node.owner);
            if !matches!(node.data, NodeData::Document) {
                trees.push(DetachedTree {
                    roots: vec![root],
                    nodes: self.whole_subtree(root),
                    document: (document != NodeId::DOCUMENT).then_some(document),
                });
                continue;
            }
            if document == NodeId::DOCUMENT {
                // Its inert document.
                continue;
            }
            let number = *documents.entry(document).or_insert_with(|| {
                trees.push(DetachedTree::default());
                trees.len() - 1
            });
            if let Some(tree) = trees.get_mut(number) {
                tree.roots.push(root);
                tree.nodes.extend(self.whole_subtree(root));
            }
        }
        trees
    }

    /// The number of nodes in the detached trees.
    pub fn detached_count(&self) -> usize {
        self.detached_trees().iter().map(|t| t.nodes.len()).sum()
    }

    /// Frees the nodes of `trees`, which nothing reaches: their data goes, and new nodes
    /// take their slots. The generation of the document stays: what the document shows
    /// does not change.
    pub fn free_trees(&mut self, trees: &[DetachedTree]) {
        for tree in trees {
            for &root in &tree.roots {
                debug_assert!(self.parent(root).is_none(), "a detached tree");
                if matches!(self.node(root).data, NodeData::Document) {
                    // The index has the ids of all documents.
                    self.unindex_ids(root);
                    self.forget_document(root);
                }
                drop(self.take_nodes(root));
            }
            for &node in &tree.nodes {
                self.free_slot(node);
            }
        }
        self.sort_free_slots();
        self.scratch_fragment = self.scratch_fragment.filter(|&node| self.has(node));
        self.scratch_body = self.scratch_body.filter(|&node| self.has(node));
    }

    /// The document node `document` leaves the arena.
    fn forget_document(&mut self, document: NodeId) {
        self.template_owners.remove(&document);
        self.xml_documents.remove(&document);
        self.xml_declarations.remove(&document);
        self.set_other_quirks_mode(document, crate::QuirksMode::NoQuirks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DomError, Limits, parse_fragment, parse_html};

    fn element(doc: &mut Document, name: &str) -> NodeId {
        let name = crate::QualName::new(None, crate::ns!(html), crate::LocalName::from(name));
        doc.create_element(name, Vec::new()).unwrap()
    }

    #[test]
    fn a_freed_node_reads_as_an_empty_comment_and_its_slot_comes_back() {
        let mut doc = parse_html("<body><p id=a>text<b>x</b></p>");
        let body = doc.body().unwrap();
        let p = doc.children(body).next().unwrap();
        let text = doc.children(p).next().unwrap();
        doc.remove(p);
        let (slots, bytes) = (doc.len(), doc.text_bytes());
        let trees = doc.detached_trees();
        assert_eq!(trees.len(), 1);
        assert_eq!(trees[0].roots, [p]);
        assert_eq!(trees[0].nodes.len(), 4);
        let generation = doc.generation();
        doc.free_trees(&trees);
        assert_eq!(doc.generation(), generation);
        assert_eq!((doc.len(), doc.node_count()), (slots, slots - 4));
        assert!(doc.text_bytes() < bytes);
        assert!(doc.detached_trees().is_empty());
        for gone in [p, text] {
            assert!(!doc.has(gone));
            assert!(matches!(&doc.node(gone).data, NodeData::Comment(t) if t.is_empty()));
            assert_eq!((doc.parent(gone), doc.child_count(gone)), (None, 0));
        }

        let new: Vec<NodeId> = (0..4).map(|_| element(&mut doc, "i")).collect();
        assert_eq!((doc.len(), doc.node_count()), (slots, slots));
        assert!(new.iter().any(|n| n.index() == p.index() && *n != p));
        for node in new {
            assert!(doc.has(node));
            assert!(doc.element(node).is_some());
            assert_eq!(NodeId::from_bits(node.bits()), Some(node));
            doc.append_child(body, node).unwrap();
        }
        assert_eq!(doc.element_child_count(body), 4);
        assert!(doc.element(p).is_none(), "the old id does not name it");
    }

    #[test]
    fn a_change_of_a_freed_node_changes_nothing() {
        let mut doc = parse_html("<body>");
        let node = element(&mut doc, "p");
        let trees = doc.detached_trees();
        doc.free_trees(&trees);
        let new = element(&mut doc, "p");
        assert_eq!(new.index(), node.index());
        let body = doc.body().unwrap();
        assert!(doc.append_child(node, body).is_err());
        assert!(doc.append_child(body, node).is_err());
        doc.remove(node);
        assert_eq!(doc.child_count(body), 0);
        assert!(doc.element(new).is_some());
    }

    #[test]
    fn contents_and_documents_go_with_what_leads_to_them() {
        let mut doc = parse_html(
            "<body><template><i>kept</i></template><div><template><b>x</b></template></div>",
        );
        let body = doc.body().unwrap();
        assert!(doc.detached_trees().is_empty(), "the contents have a host");
        let div = doc.children(body).nth(1).unwrap();
        doc.remove(div);
        let trees = doc.detached_trees();
        assert_eq!((trees.len(), trees[0].roots.len()), (1, 1));
        // `div`, `template`, its contents, `b`, the text.
        assert_eq!(trees[0].nodes.len(), 5);

        // A document of a script, and a detached node that it owns.
        let other = doc.create_document().unwrap();
        let name = crate::QualName::new(None, crate::ns!(html), crate::local_name!("template"));
        let data = NodeData::Element(crate::ElementData::new(name, Vec::new()));
        let owned = doc.create_node_in(other, data).unwrap();
        let trees = doc.detached_trees();
        assert_eq!(trees.len(), 3);
        // The document and its inert document.
        let tree = trees.iter().find(|t| t.roots.contains(&other)).unwrap();
        assert_eq!((tree.nodes.len(), tree.roots.len()), (2, 2));
        assert_eq!(tree.document, None);
        // The template and its contents.
        let tree = trees.iter().find(|t| t.roots == [owned]).unwrap();
        assert_eq!((tree.nodes.len(), tree.document), (2, Some(other)));
        doc.free_trees(&trees);
        assert!(doc.detached_trees().is_empty());
        let template = doc.children(body).next().unwrap();
        let contents = doc.element(template).unwrap().template_contents.unwrap();
        assert_eq!(doc.child_count(contents), 1);
    }

    #[test]
    fn the_node_limit_counts_the_nodes_that_live() {
        let limits = Limits {
            max_nodes: 100,
            ..Limits::default()
        };
        let mut doc = Document::with_limits(limits);
        for _ in 0..50 {
            for _ in 0..90 {
                element(&mut doc, "p");
            }
            let trees = doc.detached_trees();
            assert_eq!(trees.len(), 90);
            doc.free_trees(&trees);
        }
        assert_eq!((doc.len(), doc.node_count()), (91, 1));
        while !doc.at_limit() {
            element(&mut doc, "p");
        }
        assert_eq!(doc.create_text("x"), Err(DomError::NodeLimit(100)));
    }

    #[test]
    fn a_slot_whose_generations_are_used_up_takes_no_more_nodes() {
        let mut doc = Document::new();
        let first = element(&mut doc, "p").index();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..5000 {
            let trees = doc.detached_trees();
            doc.free_trees(&trees);
            assert!(seen.insert(element(&mut doc, "p")), "an id came twice");
        }
        assert!(doc.len() > 2, "slot {first} is full");
        assert_eq!(doc.node_count(), 2);
    }

    #[test]
    fn the_stand_ins_of_the_fragment_parser_can_go() {
        let mut doc = parse_html("<body><p>x");
        for _ in 0..3 {
            let body = doc.body().unwrap();
            let fragment = parse_fragment(&mut doc, body, "<i>a</i>").unwrap();
            let child = doc.children(fragment).next().unwrap();
            doc.append_child(body, child).unwrap();
            doc.recycle_fragment(fragment);
            doc.scratch_body(NodeId::DOCUMENT).unwrap();
            let trees = doc.detached_trees();
            doc.free_trees(&trees);
            assert_eq!(doc.node_count(), doc.node_ids().count());
        }
        let body = doc.body().unwrap();
        assert_eq!(doc.child_count(body), 4);
    }

    #[test]
    fn the_ids_of_a_document_go_with_it() {
        let mut doc = parse_html("<body><p id=x>");
        let p = doc.get_element_by_id(NodeId::DOCUMENT, "x");
        assert!(p.is_some());
        for _ in 0..5 {
            let other = doc.create_document().unwrap();
            let root = element(&mut doc, "p");
            doc.set_attr(root, "id", "x").unwrap();
            doc.append_child(other, root).unwrap();
            assert_eq!(doc.get_element_by_id(other, "x"), Some(root));
            assert_eq!(doc.ids_with("x"), 2);
            let trees = doc.detached_trees();
            doc.free_trees(&trees);
            assert_eq!(doc.ids_with("x"), 1);
        }
        assert_eq!(doc.get_element_by_id(NodeId::DOCUMENT, "x"), p);
    }

    #[test]
    fn nodes_in_old_slots_have_their_ids_in_the_order_of_creation() {
        let mut doc = parse_html("<body>");
        for _ in 0..200 {
            element(&mut doc, "p");
        }
        let trees = doc.detached_trees();
        doc.free_trees(&trees);
        let new: Vec<NodeId> = (0..200).map(|_| element(&mut doc, "i")).collect();
        assert!(new.is_sorted());
    }

    #[test]
    fn a_refusal_counts() {
        let limits = Limits {
            max_nodes: 2,
            ..Limits::default()
        };
        let mut doc = Document::with_limits(limits);
        doc.create_text("x").unwrap();
        assert_eq!(doc.refusals(), 0);
        doc.create_text("x").unwrap_err();
        assert_eq!(doc.refusals(), 1);
    }
}
