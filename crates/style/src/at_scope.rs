//! `@scope` (CSS Cascade 6, <https://drafts.csswg.org/css-cascade-6/#scoped-styles>;
//! ADR 0201): the scopes of a stylist and the scoping roots of elements.
//!
//! A scoped rule has two selectors. The one in the lookup tables, the ancestor filter
//! and the invalidation index has no `:scope`: the selectors of the scope's start take
//! its place, so it matches at least what the rule matches
//! ([`SelectorList::scope_superset`]). An element that it matches is then tested with
//! the selector of the rule and each scoping root that the element is below, the nearest
//! first ([`ScopeRoots::distance`]).

use std::sync::{Arc, OnceLock};

use foldhash::{HashMap, HashSet};
use swb_css::{
    Element, ElementState, MatchingContext, NestingParent, Selector, SelectorList, matches_in_tree,
};
use swb_dom::NodeId;

use crate::element::DomElement;

/// The scoping root of an `@scope` rule without selectors of the root: the parent of
/// the `style` element ([`crate::Stylist::add_cssom_sheet`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImplicitScope {
    /// No root: such rules match nothing (an adopted sheet of the document).
    #[default]
    None,
    /// The shadow host (a `style` element that is a child of the shadow root, or an
    /// adopted sheet of it).
    Host,
    /// This element.
    Element(NodeId),
}

/// Selectors that are tested with one scoping root after the other, in two parts.
#[derive(Clone, Debug)]
struct RootTests {
    /// Those that match with each root above one that they match with
    /// ([`Selector::is_below_scoping_root`]): a search finds the first root.
    below: SelectorList,
    /// The others.
    other: SelectorList,
}

impl RootTests {
    fn new(list: &SelectorList) -> RootTests {
        let part = |below: bool| {
            let selectors = list.iter().filter(|s| s.is_below_scoping_root() == below);
            selectors.cloned().collect()
        };
        RootTests {
            below: part(true),
            other: part(false),
        }
    }
}

/// What makes an element a scoping root.
#[derive(Clone, Debug, PartialEq)]
enum Start {
    /// One of these selectors, with the root of the outer scope as `:scope`.
    Selectors(SelectorList),
    Implicit(ImplicitScope),
}

/// An `@scope` rule inside those around it.
#[derive(Clone, Debug)]
pub(crate) struct AtScope {
    /// The index of the scope around it.
    outer: Option<u32>,
    start: Start,
    /// The selectors of `start`, to test an element with many outer roots.
    start_tests: RootTests,
    /// The elements that end the scope, with the root as `:scope`.
    end: Option<SelectorList>,
    end_tests: RootTests,
    /// Selectors without `:scope` that match all elements that start the scope, and those
    /// that end it: an element that they do not match needs no test with each root.
    start_superset: SelectorList,
    end_superset: SelectorList,
    /// What stands for the root in the selectors of the lookup tables: selectors
    /// without `:scope` that match all roots.
    roots: NestingParent,
    /// The selectors of `start`, and of `end`, of which the superset lacks a part.
    start_partial: SelectorList,
    end_partial: SelectorList,
    /// True if every match of the start has an outer root as an element of the
    /// selector.
    start_requires_outer: bool,
    /// The changes of the starts and the ends ([`AtScope::changes`]) for the rules that
    /// have none of their own, once there is such a rule.
    shared: OnceLock<Arc<SharedReach>>,
}

impl AtScope {
    /// The scope of an `@scope` rule inside `outer` (its index and the scope). `start`:
    /// the selectors of the root, resolved in the style rule around it, with the implied
    /// outer root; without them, the root is `implicit`. `end` as written. `None` if the
    /// selectors are too large.
    pub(crate) fn new(
        outer: Option<(u32, &AtScope)>,
        start: Option<SelectorList>,
        implicit: ImplicitScope,
        end: Option<&SelectorList>,
    ) -> Option<AtScope> {
        // Outside of scopes, `:scope` is the root element.
        let document;
        let outer_roots = if let Some((_, outer)) = outer {
            &outer.roots
        } else {
            document = NestingParent::new(SelectorList::parse_str(":root").ok()?);
            &document
        };
        let (start, roots, start_partial, start_requires_outer) = if let Some(list) = start {
            let (superset, partial) = with_partial(&list, outer_roots)?;
            let requires = list.iter().all(Selector::requires_scoping_root);
            (Start::Selectors(list), superset, partial, requires)
        } else {
            let selectors = match implicit {
                ImplicitScope::None => SelectorList::default(),
                ImplicitScope::Host => SelectorList::parse_str(":host").ok()?,
                ImplicitScope::Element(_) => SelectorList::parse_str("*").ok()?,
            };
            (
                Start::Implicit(implicit),
                selectors,
                SelectorList::default(),
                false,
            )
        };
        let start_superset = roots.clone();
        let roots = NestingParent::new(roots);
        let end = end.map(SelectorList::implied_in_scope);
        let (end_superset, end_partial) = match &end {
            Some(end) => with_partial(end, &roots)?,
            None => Default::default(),
        };
        let none = SelectorList::default();
        let start_tests = RootTests::new(match &start {
            Start::Selectors(list) => list,
            Start::Implicit(_) => &none,
        });
        Some(AtScope {
            outer: outer.map(|(index, _)| index),
            start_tests,
            start,
            end_tests: RootTests::new(end.as_ref().unwrap_or(&none)),
            end,
            start_superset,
            end_superset,
            roots,
            start_partial,
            end_partial,
            start_requires_outer,
            shared: OnceLock::new(),
        })
    }

    /// The components of the selectors that the scope keeps, about.
    pub(crate) fn components(&self) -> usize {
        let changes = self.changes(true).map(Selector::total_components);
        2 * changes.sum::<usize>()
    }

    /// Selectors of the elements that a scope can end at, or (`starts`) start or end at,
    /// with the dependencies of all parts of the selectors of `@scope`.
    fn changes(&self, starts: bool) -> impl Iterator<Item = &Selector> {
        let starts = starts.then_some(&self.start_superset);
        starts
            .into_iter()
            .chain([&self.start_partial, &self.end_superset, &self.end_partial])
            .flat_map(SelectorList::iter)
    }

    /// True if `el`, which is in the scope of `outer` (the root of the scope around this
    /// one), starts a scope.
    fn starts_at<'d>(
        &self,
        tree: ScopeTree<'_, 'd>,
        el: &DomElement<'d>,
        outer: Option<&DomElement<'d>>,
        context: &mut MatchingContext,
    ) -> bool {
        match &self.start {
            Start::Implicit(ImplicitScope::None) => false,
            Start::Implicit(ImplicitScope::Host) => {
                tree.host.is_some_and(|host| host.same_element(el))
            }
            Start::Implicit(ImplicitScope::Element(node)) => el.node_id() == *node,
            Start::Selectors(list) => tree.matches(list, el, outer, context),
        }
    }

    /// True if `el` starts a scope with one of the roots `outer` of the scope around this
    /// one, the nearest first.
    fn starts_below<'d>(
        &self,
        tree: ScopeTree<'_, 'd>,
        el: &DomElement<'d>,
        outer: &[NodeId],
        context: &mut MatchingContext,
    ) -> bool {
        if matches!(self.start, Start::Implicit(_)) {
            return self.starts_at(tree, el, None, context);
        }
        let RootTests { below, other } = &self.start_tests;
        outer.last().is_some_and(|&root| {
            !below.is_empty() && tree.matches(below, el, el.at(root).as_ref(), context)
        }) || !other.is_empty()
            && outer
                .iter()
                .any(|&root| tree.matches(other, el, el.at(root).as_ref(), context))
    }

    /// [`AtScope::starts_below`] for an element that has started a scope with one of the
    /// roots `outer` or with another one.
    fn still_starts<'d>(
        &self,
        tree: ScopeTree<'_, 'd>,
        el: &DomElement<'d>,
        outer: &[NodeId],
        context: &mut MatchingContext,
    ) -> bool {
        // The nearest root above it answers for most elements, and with the shortest way.
        let mut above = outer.iter().filter(|&&root| root != el.node_id());
        let below = &self.start_tests.below;
        above.next().is_some_and(|&root| {
            !below.is_empty() && tree.matches(below, el, el.at(root).as_ref(), context)
        }) || self.starts_below(tree, el, outer, context)
    }

    /// The roots of `roots`, the nearest first, whose scope `el` does not end.
    fn without_ended<'d>(
        &self,
        tree: ScopeTree<'_, 'd>,
        el: &DomElement<'d>,
        roots: &mut Vec<NodeId>,
        context: &mut MatchingContext,
    ) {
        let RootTests { below, other } = &self.end_tests;
        if !below.is_empty() {
            let kept = roots
                .partition_point(|&root| !tree.matches(below, el, el.at(root).as_ref(), context));
            roots.truncate(kept);
        }
        if !other.is_empty() {
            roots.retain(|&root| !tree.matches(other, el, el.at(root).as_ref(), context));
        }
    }

    /// True if both rules make the same scopes.
    pub(crate) fn is_same(&self, other: &AtScope) -> bool {
        self.outer == other.outer && self.start == other.start && self.end == other.end
    }

    /// The text of the selectors, for a lookup of equal rules ([`AtScope::is_same`]).
    pub(crate) fn key(&self) -> (Option<u32>, String) {
        let start = match &self.start {
            Start::Selectors(list) => list.to_string(),
            Start::Implicit(implicit) => format!("{implicit:?}"),
        };
        let end = self.end.as_ref().map(ToString::to_string);
        (
            self.outer,
            format!("{start} to {}", end.unwrap_or_default()),
        )
    }
}

/// The superset of `list` for the scoping roots `roots`, and the selectors of `list` of
/// which it lacks a part.
fn with_partial(
    list: &SelectorList,
    roots: &NestingParent,
) -> Option<(SelectorList, SelectorList)> {
    let superset = list.scope_superset(roots)?;
    let reduced = list.iter().zip(&superset.reduced);
    let partial = reduced.filter(|(_, reduced)| **reduced);
    let partial = partial.map(|(selector, _)| selector.clone()).collect();
    Some((superset.selectors, partial))
}

/// What a change of a start or an end of a scope can restyle, for all rules in the scope:
/// any element at or below it.
#[derive(Debug)]
pub(crate) struct SharedReach {
    selectors: SelectorList,
    /// The states that these selectors and those of `outer` depend on.
    states: ElementState,
    /// That of the scope around it.
    outer: Option<Arc<SharedReach>>,
}

impl SharedReach {
    fn new(scope: &AtScope, outer: Option<Arc<SharedReach>>) -> SharedReach {
        let any = SelectorList::parse_str("*").unwrap_or_default();
        let selectors: SelectorList = scope
            .changes(true)
            .flat_map(|change| any.iter().map(|any| any.subject_below(change)))
            .collect();
        let mut states = outer.as_ref().map_or(ElementState::empty(), |o| o.states);
        for selector in &selectors {
            states |= selector.state_dependencies();
        }
        SharedReach {
            selectors,
            states,
            outer,
        }
    }

    /// That of the scope `index` of `scopes`.
    fn of(scopes: &[AtScope], index: u32) -> Option<Arc<SharedReach>> {
        let around: Vec<&AtScope> = around(scopes, index).collect();
        around.iter().rev().fold(None, |outer, scope| {
            let make = || Arc::new(SharedReach::new(scope, outer));
            Some(Arc::clone(scope.shared.get_or_init(make)))
        })
    }
}

/// The scope `index` of `scopes` and those around it, the innermost first.
fn around(scopes: &[AtScope], index: u32) -> impl Iterator<Item = &AtScope> {
    let scope = move |index: u32| scopes.get(index as usize);
    std::iter::successors(scope(index), move |s| s.outer.and_then(scope))
}

/// A rule's selector in a scope.
#[derive(Clone, Debug)]
pub(crate) struct ScopedSelector {
    /// The index of the scope ([`crate::Stylist`]).
    pub(crate) scope: u32,
    /// The selector, with the scoping root as `:scope` and `&`.
    pub(crate) selector: Selector,
    /// Selectors for the invalidation index beside that of the lookup tables: a change of
    /// what they match can change the elements that the rule matches.
    pub(crate) reach: SelectorList,
    /// In place of those for the starts and the ends of the scope, if they are too many.
    shared: Option<Arc<SharedReach>>,
    /// True if the scope has many starts. The selector of the lookup tables names all of
    /// them, and to test it takes longer than to find the roots, which are kept for all
    /// rules of the scope.
    pub(crate) many_starts: bool,
}

/// The components of the starts of a scope from which on [`ScopedSelector::many_starts`]
/// is true.
const MANY_STARTS: usize = 32;

impl ScopedSelector {
    /// True if both match the same elements.
    pub(crate) fn is_same(&self, other: &ScopedSelector) -> bool {
        self.scope == other.scope && self.selector == other.selector
    }

    /// The states that the scope and the selectors of `reach` depend on.
    pub(crate) fn state_dependencies(&self) -> ElementState {
        let shared = self.shared.as_ref().map(|shared| shared.states);
        let own = self.reach.iter().map(Selector::state_dependencies);
        own.chain(shared)
            .fold(ElementState::empty(), |all, one| all | one)
    }

    /// The lists that the rule shares with others and that are not in `seen` yet.
    pub(crate) fn shared_reach(
        &self,
        seen: &mut HashSet<*const SharedReach>,
    ) -> Vec<&SelectorList> {
        // With a scope, those around it are in `seen`.
        std::iter::successors(self.shared.as_ref(), |shared| shared.outer.as_ref())
            .take_while(|shared| seen.insert(Arc::as_ptr(shared)))
            .map(|shared| &shared.selectors)
            .collect()
    }
}

/// The most components of the selectors that the rules of one list get for the starts and
/// the ends of their scopes: beyond this, they get [`SharedReach`]. A scope with a start
/// and an end of one class adds some 8 for each selector of the list.
const MAX_OWN_REACH: usize = 256;

/// The scoped selectors of a rule with the list `selectors` in the scope `index` of
/// `scopes`, each with its selector for the lookup tables. `None` if they are too large.
/// `share`: without own selectors for the starts and the ends of the scopes.
pub(crate) fn scoped_selectors(
    scopes: &[AtScope],
    index: u32,
    selectors: &SelectorList,
    share: bool,
) -> Option<Vec<(Selector, ScopedSelector)>> {
    let scope = scopes.get(index as usize)?;
    let superset = selectors.scope_superset(&scope.roots)?;
    let changes = around(scopes, index).flat_map(|scope| scope.changes(true));
    // Each comes once for each selector, with its subject.
    let size: usize = changes.map(|change| change.total_components() + 2).sum();
    let share = share || size.saturating_mul(selectors.len()) > MAX_OWN_REACH;
    let shared = share.then(|| SharedReach::of(scopes, index)).flatten();
    let starts = scope.start_superset.iter().map(Selector::total_components);
    let many_starts = starts.sum::<usize>() >= MANY_STARTS;
    let rules = selectors.iter().zip(superset.selectors.iter());
    let scoped = rules
        .zip(superset.reduced)
        .map(|((selector, wide), reduced)| {
            let mut reach = Vec::new();
            reach.extend(reduced.then(|| selector.clone()));
            if !share {
                add_reach(scopes, index, selector, wide, &mut reach);
            }
            let scoped = ScopedSelector {
                scope: index,
                selector: selector.clone(),
                reach: reach.into_iter().collect(),
                shared: shared.clone(),
                many_starts,
            };
            (wide.clone(), scoped)
        });
    Some(scoped.collect())
}

/// Adds to `out` what the starts and the ends of the scope `index` of `scopes` mean for
/// `selector`, whose selector for the lookup tables is `wide`: an element that becomes or
/// stops being one changes the subjects below it, and itself. The invalidation index counts
/// an element as below itself (`Planner::root`).
fn add_reach(
    scopes: &[AtScope],
    index: u32,
    selector: &Selector,
    wide: &Selector,
    out: &mut Vec<Selector>,
) {
    // `wide` has the starts already where `selector` needs the root, but for the parts
    // that a superset lacks.
    let mut starts = !selector.requires_scoping_root();
    for scope in around(scopes, index) {
        for change in scope.changes(starts) {
            out.push(wide.subject_below(change));
        }
        starts = !scope.start_requires_outer;
    }
}

/// The most scoping roots that an element has: the nearest ones. (Real pages have a few
/// scopes in each other; `@scope (*)` makes every ancestor a root.)
const MAX_ROOTS: usize = 256;

/// The most nodes that [`ScopeRoots`] keeps.
const MAX_KEPT_NODES: usize = 1 << 21;

/// The scoping roots of an element in one scope, the nearest first; `None` for none.
type Roots = Option<Arc<[NodeId]>>;

/// The scoping roots of the elements of one style pass.
#[derive(Debug, Default)]
pub(crate) struct ScopeRoots {
    /// The roots of the scopes that an element is in.
    roots: HashMap<RootsKey, Roots>,
    /// The entries of `roots` before it was full the last time, without those that were
    /// used since. An element needs the lists of its parent and of the roots above it, so
    /// to drop all at once would compute them for all its ancestors again.
    older: HashMap<RootsKey, Roots>,
    /// The nodes in the lists of `roots`, and one for each entry.
    kept: usize,
}

/// The shadow host of the tree (the document node for the document, whose stylist it names
/// too), the scope and the element.
type RootsKey = (NodeId, u32, NodeId);

/// The tree of a scoped rule: where its elements are.
#[derive(Clone, Copy)]
pub(crate) struct ScopeTree<'x, 'd> {
    /// The scopes of the rule's stylist.
    pub(crate) scopes: &'x [AtScope],
    /// The shadow host of the tree (`None` for the document).
    pub(crate) host: Option<&'x DomElement<'d>>,
}

impl<'d> ScopeTree<'_, 'd> {
    /// The parent of `el` for the rules of the tree: the host for an element at the top
    /// of a shadow tree, and none for the host.
    fn parent(&self, el: &DomElement<'d>) -> Option<DomElement<'d>> {
        if self.host.is_some_and(|host| host.same_element(el)) {
            return None;
        }
        el.parent_element().or_else(|| self.host.copied())
    }

    fn matches(
        &self,
        list: &SelectorList,
        el: &DomElement<'d>,
        root: Option<&DomElement<'d>>,
        context: &mut MatchingContext,
    ) -> bool {
        list.iter()
            .any(|s| matches_in_tree(s, el, self.host, root, context))
    }
}

impl ScopeRoots {
    /// The number of steps from `el` up to the nearest scoping root of the scope of
    /// `scoped` with which `test`, a test of its selector, answers true; `None` if there
    /// is none.
    pub(crate) fn distance<'d>(
        &mut self,
        tree: ScopeTree<'_, 'd>,
        scoped: &ScopedSelector,
        el: &DomElement<'d>,
        context: &mut MatchingContext,
        mut test: impl FnMut(&DomElement<'d>, &mut MatchingContext) -> bool,
    ) -> Option<u32> {
        let roots = self.roots(tree, scoped.scope, el, context)?;
        let mut test = |root: &NodeId| el.at(*root).is_some_and(|root| test(&root, context));
        let (nearest, others) = roots.split_first()?;
        let root = if test(nearest) {
            nearest
        } else if scoped.selector.is_below_scoping_root() {
            let farthest = others.last().filter(|root| test(root))?;
            let first = others.partition_point(|root| !test(root));
            others.get(first).unwrap_or(farthest)
        } else {
            others.iter().find(|root| test(root))?
        };
        let mut steps = 0;
        let mut current = *el;
        while current.node_id() != *root {
            current = tree.parent(&current)?;
            steps += 1;
        }
        Some(steps)
    }

    /// The scoping roots of the scopes that `el` is in, the nearest first.
    fn roots<'d>(
        &mut self,
        tree: ScopeTree<'_, 'd>,
        scope: u32,
        el: &DomElement<'d>,
        context: &mut MatchingContext,
    ) -> Roots {
        let host = tree.host.map_or(NodeId::DOCUMENT, DomElement::node_id);
        let mut path = Vec::new();
        let mut roots = None;
        let mut current = Some(*el);
        while let Some(e) = current {
            if let Some(known) = self.known((host, scope, e.node_id())) {
                roots = known;
                break;
            }
            current = tree.parent(&e);
            path.push(e);
        }
        for e in path.iter().rev() {
            roots = self.step(tree, scope, e, roots, context);
            self.keep((host, scope, e.node_id()), roots.clone());
        }
        roots
    }

    /// The kept roots for `key`.
    fn known(&mut self, key: RootsKey) -> Option<Roots> {
        if let Some(roots) = self.roots.get(&key) {
            return Some(roots.clone());
        }
        let roots = self.older.remove(&key)?;
        self.keep(key, roots.clone());
        Some(roots)
    }

    fn keep(&mut self, key: RootsKey, roots: Roots) {
        let nodes = 1 + roots.as_ref().map_or(0, |list| list.len());
        if self.kept + nodes > MAX_KEPT_NODES / 2 {
            self.older = std::mem::take(&mut self.roots);
            self.kept = 0;
        }
        self.kept += nodes;
        self.roots.insert(key, roots);
    }

    /// The roots of `el` from those of its parent, `above`.
    fn step<'d>(
        &mut self,
        tree: ScopeTree<'_, 'd>,
        scope: u32,
        el: &DomElement<'d>,
        above: Roots,
        context: &mut MatchingContext,
    ) -> Roots {
        let at = tree.scopes.get(scope as usize)?;
        // An element outside the outer scope is in no scope inside it, and neither are
        // those below it with the roots above it (measured in Chromium 159).
        let outer = match at.outer {
            Some(outer) => Some(self.roots(tree, outer, el, context)?),
            None => None,
        };
        let is_root = tree.matches(&at.start_superset, el, None, context)
            && match &outer {
                None => at.starts_at(tree, el, None, context),
                Some(roots) => at.starts_below(tree, el, roots, context),
            };
        let above = match (above, at.outer.zip(outer)) {
            (Some(above), Some(outer)) => self.stay(tree, at, el, above, outer, context),
            (above, _) => above,
        };
        let ends = at.end.is_some() && tree.matches(&at.end_superset, el, None, context);
        if !is_root && !ends {
            return above;
        }
        let above = above.iter().flat_map(|above| above.iter().copied());
        let mut roots: Vec<NodeId> = is_root.then_some(el.node_id()).into_iter().collect();
        roots.extend(above);
        if ends {
            at.without_ended(tree, el, &mut roots, context);
        }
        roots.truncate(MAX_ROOTS);
        (!roots.is_empty()).then(|| roots.into())
    }

    /// The roots of `above` whose own outer root still has `el` in its scope. `outer`: the
    /// scope around `at`, and the roots of `el` in it.
    fn stay<'d>(
        &mut self,
        tree: ScopeTree<'_, 'd>,
        at: &AtScope,
        el: &DomElement<'d>,
        above: Arc<[NodeId]>,
        outer: (u32, Arc<[NodeId]>),
        context: &mut MatchingContext,
    ) -> Roots {
        let (scope, outer) = outer;
        let parent = tree.parent(el)?;
        let before = self.roots(tree, scope, &parent, context)?;
        if Arc::ptr_eq(&before, &outer) {
            return Some(above);
        }
        let places: HashMap<NodeId, usize> =
            outer.iter().enumerate().map(|(i, &o)| (o, i)).collect();
        // If no root went away, `el` has those of its parent, with itself before them if it
        // is one.
        let is_root = outer.first() == Some(&el.node_id());
        let mut stayed = before.iter().take(MAX_ROOTS - usize::from(is_root)).rev();
        let Some(farthest_gone) = stayed.find(|o| !places.contains_key(o)) else {
            return Some(above);
        };
        let mut roots = Vec::new();
        for (i, &node) in above.iter().enumerate() {
            let Some(root) = el.at(node) else {
                continue;
            };
            let own = self.roots(tree, scope, &root, context)?;
            if !own.contains(farthest_gone) {
                // All that went away are below `root`: nothing changes for it, and for those
                // above it.
                roots.extend(above.iter().skip(i));
                break;
            }
            // Of the outer roots of `root`, the nearest that is left. Those above it are left
            // too if `outer` has them: a list only loses roots on the way down.
            let nearest = own.iter().find_map(|o| places.get(o).copied());
            let left = nearest.and_then(|place| outer.get(place..));
            if left.is_some_and(|left| at.still_starts(tree, &root, left, context)) {
                roots.push(node);
            }
        }
        (!roots.is_empty()).then(|| roots.into())
    }
}
