//! Cascade contexts of shadow trees (CSS Scoping 1, CSS Cascade 5 §6.1; ADR
//! 0036 section 5): the matching of the rules of the stylists of an element's
//! own shadow tree, of the slots it is assigned to, of the `:host` rules of
//! its shadow root and of the `::part()` rules of the tree around its host,
//! each with the number that orders its cascade context. The rest of the
//! cascade is in `cascade.rs`.

use swb_css::Selector;

use super::{
    Arc, DomElement, ElementData, MatchingContext, NodeId, RuleSet, RuleTarget, RuleTree,
    ScopeIndex, Styler, Stylist,
};

/// The evaluated `@media` conditions and the layer ranks of a scoped
/// stylist.
pub(super) struct ScopeCascade {
    pub(super) media: Vec<bool>,
    pub(super) ranks: Arc<[u32]>,
}

/// The stylist of a [`ScopedMatch`] that is the document's.
pub(super) const DOCUMENT_STYLIST: ScopeIndex = ScopeIndex::MAX;

/// The most slots, each assigned to the next, whose `::slotted()` rules an
/// element gets: the first slots of the chain. A chain of N slots passed on
/// through N nested trees would otherwise cost O(N²) in a style pass
/// (hostile case `shadow-slotted-passthrough-10000`); the bound equals the
/// box tree's depth limit (`MAX_BOX_DEPTH`), below which such content is
/// flattened anyway.
const MAX_SLOT_CHAIN: usize = 256;

/// A matched author rule of a shadow tree's stylist, or a `::part()` rule of
/// the document's, with its cascade context (CSS Cascade 5 §6.1; ADR 0036
/// section 5): a number that orders the contexts of one element by
/// shadow-including tree order of their roots (CSS Scoping 1 §3.1), so that
/// a smaller one is an outer context: the tree around the element's own
/// (`::part()` rules), its own tree, then the trees of the slots that it is
/// assigned to, its assigned slot's first (each later one is nested in the
/// one before), then its own shadow tree (`:host` rules).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ScopedMatch {
    pub(super) context: u32,
    pub(super) stylist: ScopeIndex,
    pub(super) rule: u32,
    /// The rank of the rule's layer in its stylist.
    pub(super) rank: u32,
    /// The distance to the scoping root of a rule in `@scope`
    /// ([`crate::stylist::Rule::order_key`]).
    pub(super) distance: u32,
}

impl<'a> Styler<'a> {
    /// The nesting depth of the tree scope `scope`: 0 for the document (and
    /// for the root of a detached tree), 1 for the shadow root of a host in
    /// the document, and so on. Memoized, so that a walk down nested trees
    /// costs linear time.
    pub(super) fn depth(&mut self, scope: NodeId) -> u32 {
        let doc = self.doc;
        let mut chain = Vec::new();
        let mut current = scope;
        let base = loop {
            if current == NodeId::DOCUMENT {
                break 0;
            }
            if let Some(&depth) = self.depths.get(&current) {
                break depth;
            }
            match doc.shadow_host(current) {
                Some(host) => {
                    chain.push(current);
                    current = doc.root(host);
                }
                None => break 0,
            }
        };
        let mut depth = base;
        for &root in chain.iter().rev() {
            depth = depth.saturating_add(1);
            self.depths.insert(root, depth);
        }
        depth
    }

    /// Makes the evaluated media and layer ranks of the scoped stylist
    /// `index` at its first use.
    pub(super) fn ensure_scope_cascade(&mut self, index: ScopeIndex) {
        let Some(stylist) = self.cx.stylist.scope(index) else {
            return;
        };
        let slot = index as usize;
        if self.scope_cascades.len() <= slot {
            self.scope_cascades.resize_with(slot + 1, || None);
        }
        if let Some(entry) = self.scope_cascades.get_mut(slot)
            && entry.is_none()
        {
            let media = stylist.evaluate_media(self.cx.env);
            let ranks = stylist.layer_ranks(&media);
            *entry = Some(ScopeCascade { media, ranks });
        }
    }

    /// Appends to `out` the rules of `set` of the stylist `index`, whose
    /// tree is `tree`, that match, by `test` (which gets the selector and its
    /// scoping root), with the cascade context `context`. `key` is the
    /// element whose keys the rules' buckets are looked up by.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn collect_scoped(
        &mut self,
        index: ScopeIndex,
        set: RuleSet,
        target: RuleTarget,
        key: &DomElement<'a>,
        tree: RuleTree<'_, 'a>,
        context: u32,
        test: impl FnMut(&Selector, Option<&DomElement<'a>>, &mut MatchingContext) -> bool,
        out: &mut Vec<ScopedMatch>,
    ) {
        let (stylist, media, ranks): (&Stylist, &[bool], &[u32]) = if index == DOCUMENT_STYLIST {
            (self.cx.stylist, &self.media, &self.cx.layer_ranks)
        } else {
            self.ensure_scope_cascade(index);
            match (
                self.cx.stylist.scope(index),
                self.scope_cascades
                    .get(index as usize)
                    .and_then(Option::as_ref),
            ) {
                (Some(stylist), Some(c)) => (stylist, &c.media, &c.ranks),
                _ => return,
            }
        };
        self.found.clear();
        stylist.collect(
            set,
            target,
            key,
            media,
            self.filter.as_ref(),
            &mut self.scratch,
            tree,
            test,
            &mut self.matching,
            &mut self.scope_roots,
            &mut self.containers,
            &mut self.found,
        );
        out.extend(self.found.iter().map(|&(rule, distance)| {
            ScopedMatch {
                context,
                stylist: index,
                rule,
                rank: ranks
                    .get(stylist.rule(rule).layer as usize)
                    .copied()
                    .unwrap_or(0),
                distance,
            }
        }));
    }

    /// The step of [`Self::match_scoped`] for an element with parts in the tree of `host`:
    /// `::part()` rules of the tree around the host, and `:host::part()` rules of the
    /// element's own tree.
    fn match_parts(
        &mut self,
        el: &DomElement<'a>,
        target: RuleTarget,
        host: &DomElement<'a>,
        out: &mut Vec<ScopedMatch>,
    ) {
        let doc = self.doc;
        let stylist = self.cx.stylist;
        let own = self.depth(self.scope);
        let outer = doc.root(host.node_id());
        let outer_host = doc.shadow_host(outer);
        let outer_host = outer_host.and_then(|id| DomElement::new(doc, id, self.states));
        let outer_host = outer_host.as_ref();
        let outer_index = if outer == NodeId::DOCUMENT {
            Some(DOCUMENT_STYLIST)
        } else {
            stylist.scope_of(outer)
        };
        let own_index = stylist.scope_of(self.scope);
        let trees = [
            (outer_index, outer_host, own.saturating_sub(1)),
            (own_index, Some(host), own),
        ];
        for (index, tree_host, context) in trees {
            let Some(index) = index else { continue };
            self.collect_scoped(
                index,
                RuleSet::Part,
                target,
                el,
                RuleTree {
                    host: tree_host,
                    subject: host,
                },
                context,
                |s, root, cx| swb_css::matches_part(s, el, host, tree_host, root, cx),
                out,
            );
        }
    }

    /// Appends to `out` the rules of shadow trees, and the document's
    /// `::part()` rules, that match `el` (the element being styled, of the
    /// tree scope `self.scope`) or its pseudo-element `target`: steps 2 to 5
    /// of ADR 0036 section 5. The element's own tree's rules for an element
    /// of the document are the document stylist's (step 1).
    pub(super) fn match_scoped(
        &mut self,
        el: &DomElement<'a>,
        target: RuleTarget,
        out: &mut Vec<ScopedMatch>,
    ) {
        let doc = self.doc;
        let states = self.states;
        let stylist = self.cx.stylist;
        let scope = self.scope;
        let own = self.depth(scope);
        let node = el.node_id();
        let handle = |id: Option<NodeId>| id.and_then(|id| DomElement::new(doc, id, states));
        let host = handle(doc.shadow_host(scope));
        if let Some(host) = &host {
            // The rules of the element's own shadow tree.
            if let Some(index) = stylist.scope_of(scope) {
                self.collect_scoped(
                    index,
                    RuleSet::Tree,
                    target,
                    el,
                    RuleTree {
                        host: Some(host),
                        subject: el,
                    },
                    own,
                    |s, root, cx| swb_css::matches_in_tree(s, el, Some(host), root, cx),
                    out,
                );
            }
            if el.data().has_attr("part") {
                self.match_parts(el, target, host, out);
            }
        }
        let mut context = own.saturating_add(1);
        // `::slotted()` rules of the trees of the slots that the element is
        // assigned to: its slot, the slot that slot is assigned to, and so on
        // (measured: a nested slot's rules match, `slotted-nested-cascade`).
        // A slot of a shadow tree is no such element: the ones assigned to it
        // are ("find flattened slottables", measured in Chrome 159).
        // <https://drafts.csswg.org/css-scoping-1/#slotted-pseudo>
        let mut current = node;
        let passed_on = doc.is_slot(node) && doc.in_shadow_tree(node);
        for _ in 0..if passed_on { 0 } else { MAX_SLOT_CHAIN } {
            let assigned = doc
                .parent_element(current)
                .and_then(|p| doc.element(p))
                .is_some_and(ElementData::is_shadow_host);
            let Some(slot) = assigned.then(|| doc.assigned_slot(current)).flatten() else {
                break;
            };
            let root = doc.root(slot);
            if let (Some(index), Some(slot_el)) = (stylist.scope_of(root), handle(Some(slot))) {
                let slot_host = handle(doc.shadow_host(root));
                let slot_host = slot_host.as_ref();
                self.collect_scoped(
                    index,
                    RuleSet::Slotted,
                    target,
                    el,
                    RuleTree {
                        host: slot_host,
                        subject: &slot_el,
                    },
                    context,
                    |s, root, cx| swb_css::matches_slotted(s, el, &slot_el, slot_host, root, cx),
                    out,
                );
            }
            context = context.saturating_add(1);
            current = slot;
        }
        // `:host` rules of the element's own shadow tree.
        if el.data().is_shadow_host()
            && let Some(root) = doc.shadow_root(node)
            && let Some(index) = stylist.scope_of(root)
        {
            self.collect_scoped(
                index,
                RuleSet::Host,
                target,
                el,
                RuleTree {
                    host: Some(el),
                    subject: el,
                },
                context,
                |s, root, cx| swb_css::matches_in_tree(s, el, Some(el), root, cx),
                out,
            );
        }
    }
}
