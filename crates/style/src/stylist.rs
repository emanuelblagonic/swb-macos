//! The stylist: all style rules of a document (user-agent, presentational
//! hints and author), indexed for fast lookup.
//!
//! Each selector of a style rule becomes one [`Rule`]. Rules are put in
//! buckets by the key of their rightmost compound selector
//! ([`swb_css::Selector::bucket_key`]): ID, class, local name, or
//! universal. A class rule goes under the first class of its subject; once
//! that class holds 16 rules ([`SMALL_BUCKET`]), under the rarest class of
//! the subject so far (`RuleMap::rarest_class`, M25 step 4, ADR 0067), because
//! an element that matches has all the classes. To find the rules that can
//! match an element, the cascade looks up the element's ID, classes and local
//! name, plus the universal bucket. Rules for `::before`, `::after`, `::marker`
//! and `::placeholder` have their own maps; rules for other pseudo-elements
//! are dropped. The
//! pseudo-elements of `details` get their styles in `style_details_pseudos`
//! (in the cascade), without rules.
//!
//! `@media` conditions are evaluated when styles are computed (the
//! environment can change); `@supports` conditions are evaluated when a
//! sheet is added. `@import` loads nothing here, but an `@import ... layer`
//! declares its layer. `@font-face` rules are kept with their `@media`
//! conditions ([`Stylist::font_faces`]).
//!
//! Cascade layers: every rule has the node of its layer in the
//! [`LayerTree`] of the author origin (one tree for all sheets, in document
//! order). The tree keeps the declarations of the layers; the ranks that
//! order the layers are computed with the `@media` evaluation
//! ([`Stylist::layer_ranks`]), and [`Stylist::matching_rules`] sorts by
//! origin, layer rank, specificity and source order. The cascade reverses
//! the layer order for `!important` declarations.
//!
//! `@scope` (ADR 0201): a scoped rule is in the maps with selectors that stand
//! for its scoping root; the selector of the rule is tested with each root
//! ([`crate::at_scope`]).
//!
//! Shadow trees (ADR 0036 section 5): the sheets of a shadow tree go into a
//! scoped stylist ([`Stylist::new_scoped`]: author rules only, its own layer
//! tree, no `@font-face`), which the document's stylist holds
//! ([`Stylist::add_scope`]); shadow roots with the same sheets share one
//! ([`Stylist::set_root_scopes`]). When the sheets of shadow trees change, the
//! document's stylist stays: the engine drops the scoped stylists that no
//! root has any more and adds the new ones (ADR 0197). Each stylist sorts its rules into
//! [`RuleSet`]s: the rules of its own tree, those whose subject is the
//! featureless host (`:host`, `:host()`, `:host-context()`), `::slotted()`
//! rules and `::part()` rules. The document's stylist keeps no `:host` and
//! `::slotted()` rules: they match nothing there.

mod parts;
mod update;

use std::borrow::Cow;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};

use foldhash::{HashMap, HashMapExt, HashSet};
use log::{debug, trace, warn};
use swb_css::{
    BucketKey, ContainerCondition, CssRule, ElementState, FontFaceRule, HostRelation, ImportLayer,
    LayerName, MatchingContext, MediaEnvironment, MediaQueryList, NestingParent, PseudoElement,
    Selector, SelectorList, ShadowPseudoKind, Stylesheet, matches, matches_with_scope,
    parse_stylesheet,
};
use url::Url;

use smallvec::SmallVec;

use crate::animation::KeyframeSet;
use crate::at_scope::{
    AtScope, ImplicitScope, ScopeRoots, ScopeTree, ScopedSelector, scoped_selectors,
};
use crate::bloom::{AncestorFilter, MAX_ANCESTOR_HASHES, ancestor_hashes};
use crate::container::Containers;
use crate::counter_style::{CounterStyleRule, CounterStyles};
use crate::cssom::sheet::{Hold, RuleKind, RuleRef, StyleSheet};
use crate::element::DomElement;
use crate::font_face::FontFace;
use crate::invalidation::InvalidationIndex;
use crate::layers::{LayerTree, UNLAYERED};
use crate::parse::ParserContext;
use crate::properties::{DeclarationBlock, is_supported};
use crate::registered::{LastRegistry, Registration, Registry};
use crate::style_map::PseudoKind;
pub use parts::SheetPart;
use parts::{CounterStyleEntry, Part};
pub(crate) use update::ChangedRules;
pub use update::{RuleChanges, SheetsUpdate};

/// The most components of the resolved selectors of all nested rules of a stylist (CSS
/// Nesting): each `&` stands for the selectors of the parent rule, so that a short sheet can
/// describe very long lists.
const MAX_NESTED_COMPONENTS: usize = 1 << 18;

/// The most components of the selectors that `@scope` rules and the rules in them add. The
/// first half has room for some 25,000 rules in a scope of one class with an end of one;
/// those after it are smaller ([`scoped_selectors`]), some 100,000 more.
const MAX_SCOPED_COMPONENTS: usize = 1 << 20;

/// The selectors that the invalidation index has of `rules`.
fn indexed_selectors<'a>(
    rules: impl Iterator<Item = &'a Rule>,
) -> impl Iterator<Item = &'a Selector> {
    let mut seen = HashSet::default();
    rules.flat_map(move |rule| {
        let scoped = rule.scoped.as_deref();
        let shared = scoped.map(|scoped| scoped.shared_reach(&mut seen));
        let own = scoped.map(|scoped| &scoped.reach);
        let reach = own.into_iter().chain(shared.into_iter().flatten());
        std::iter::once(&rule.selector).chain(reach.flat_map(SelectorList::iter))
    })
}

/// The user-agent stylesheet.
static UA_SHEET: LazyLock<Stylesheet> = LazyLock::new(|| parse_stylesheet(UA_CSS));

#[cfg(not(target_os = "macos"))]
const UA_CSS: &str = include_str!("ua.css");
#[cfg(target_os = "macos")]
const UA_CSS: &str = concat!(include_str!("ua.css"), "\n", include_str!("ua-macos.css"));

/// User-agent rules that apply only in quirks mode.
static UA_QUIRKS_SHEET: LazyLock<Stylesheet> =
    LazyLock::new(|| parse_stylesheet(include_str!("ua-quirks.css")));

/// Presentational hints that the HTML specification gives as CSS rules.
static HINTS_SHEET: LazyLock<Stylesheet> =
    LazyLock::new(|| parse_stylesheet(include_str!("hints.css")));

/// The cascade origin of a rule, in increasing precedence for normal
/// declarations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum CascadeOrigin {
    /// The user-agent stylesheet.
    UserAgent = 0,
    /// Presentational hints (author level, specificity zero).
    PresentationalHint = 1,
    /// Author stylesheets.
    Author = 2,
}

/// Where rules are added: inside which `@media` chain, which layer, which
/// `@container` chain and which `@scope`.
#[derive(Clone, Copy, Debug)]
struct Scope {
    /// The index of the `@media` condition chain.
    media: Option<u32>,
    /// The node of the layer in the layer tree.
    layer: u32,
    /// The index of the `@container` condition chain.
    container: Option<u32>,
    /// The index of the `@scope` rule.
    within: Option<u32>,
    /// True inside `@starting-style`.
    starting: bool,
}

impl Scope {
    /// The scope inside an `@starting-style` rule, `nested` in a style rule or not. One directly
    /// in another has no effect outside style rules (measured in Chrome 159).
    fn in_starting_style(self, nested: bool) -> Option<Scope> {
        (nested || !self.starting).then_some(Scope {
            starting: true,
            ..self
        })
    }
}

impl Default for Scope {
    fn default() -> Self {
        Scope {
            media: None,
            layer: UNLAYERED,
            container: None,
            within: None,
            starting: false,
        }
    }
}

/// One selector of a style rule and the rule's declarations.
#[derive(Debug)]
pub(crate) struct Rule {
    /// The selector; for a rule in `@scope` one without `:scope`, which matches at
    /// least what `scoped` matches.
    pub(crate) selector: Selector,
    /// The selector of a rule in `@scope`, with its scope.
    scoped: Option<Box<ScopedSelector>>,
    pub(crate) block: Arc<DeclarationBlock>,
    pub(crate) origin: CascadeOrigin,
    /// Cascade order within the origin and the layer: specificity, then
    /// source order.
    pub(crate) sort_key: u64,
    /// The node of the rule's layer in the layer tree ([`UNLAYERED`] for
    /// the rules that are in no layer, and for the user-agent rules).
    pub(crate) layer: u32,
    /// The index of the `@media` condition chain, if the rule is inside
    /// `@media`.
    media: Option<u32>,
    /// The index of the `@container` condition chain, if the rule is inside
    /// `@container` (ADR 0038).
    pub(crate) container: Option<u32>,
    /// Hashes for the ancestor Bloom filter.
    ancestor_hashes: SmallVec<[u32; MAX_ANCESTOR_HASHES]>,
    /// True if the computed values can depend on the element itself, not
    /// only on the declarations and the parent style: the rule sets
    /// `content`, which can use `attr()`. Styles from such rules are not
    /// shared between elements.
    pub(crate) uses_element_data: bool,
    /// True if a declaration of the rule can set `content`: `content`
    /// itself, or `all` (which expands to every longhand, `content`
    /// included). Without such a rule, the `::before` and `::after` of an
    /// element have `content: normal` and no box, and the cascade skips
    /// them (ADR 0007, "The `content` flag").
    pub(crate) sets_content: bool,
    /// True if a declaration of the rule sets a `transition-*` longhand.
    sets_transitions: bool,
    /// True for a rule in `@starting-style`: it counts only for the style that the transitions
    /// of an element without a before-change style start from (ADR 0211).
    pub(crate) starting: bool,
}

/// The `@media` chain of a rule that is gone ([`Stylist::remove_rule`]): no
/// environment matches it.
const GONE: u32 = u32::MAX;

impl Rule {
    /// Sets the place of the rule in the source order.
    fn set_order(&mut self, order: u32) {
        self.sort_key = (self.sort_key & !u64::from(u32::MAX)) | u64::from(order);
    }

    /// True if both rules match the same elements and give them the same
    /// declarations with the same precedence, but for the source order.
    fn is_same(&self, other: &Rule) -> bool {
        self.layer == other.layer
            && self.media == other.media
            && self.container == other.container
            && self.origin == other.origin
            && self.starting == other.starting
            && (Arc::ptr_eq(&self.block, &other.block) || self.block == other.block)
            && self.selector == other.selector
            && match (&self.scoped, &other.scoped) {
                (None, None) => true,
                (Some(a), Some(b)) => a.is_same(b),
                _ => false,
            }
    }

    /// The states that the elements that the rule matches depend on.
    fn state_dependencies(&self) -> ElementState {
        let scoped = self.scoped.as_ref();
        let scoped = scoped.map_or(ElementState::empty(), |s| s.state_dependencies());
        self.selector.state_dependencies() | scoped
    }

    /// True if a test of [`Rule::selector`] comes before that of the scoping roots.
    fn tests_selector_first(&self) -> bool {
        !self
            .scoped
            .as_ref()
            .is_some_and(|scoped| scoped.many_starts)
    }

    /// The order of the rule among those of its layer: specificity, then the nearer
    /// scoping root (`distance`: the steps up to it, [`UNSCOPED`] without one), then
    /// source order. <https://drafts.csswg.org/css-cascade-6/#cascade-proximity>
    pub(crate) fn order_key(&self, distance: u32) -> (u32, u32, u32) {
        let specificity = (self.sort_key >> 32) as u32;
        (specificity, UNSCOPED - distance, self.sort_key as u32)
    }

    /// The cascade sort key of normal declarations of a rule outside `@scope`: origin,
    /// layer rank (`ranks` from [`Stylist::layer_ranks`]), specificity, source order.
    fn cascade_key(&self, ranks: &[u32]) -> (CascadeOrigin, u32, u64) {
        debug_assert!(
            (self.layer as usize) < ranks.len(),
            "every rule's layer node has a rank"
        );
        let rank = ranks.get(self.layer as usize).copied().unwrap_or(0);
        (self.origin, rank, self.sort_key)
    }
}

/// The distance to the scoping root of a rule that is not in `@scope`: farther than all.
pub(crate) const UNSCOPED: u32 = u32::MAX;

/// The size below which a class keeps the rules whose selectors name it first
/// ([`RuleMap::rarest_class`]).
const SMALL_BUCKET: usize = 16;

/// Rules bucketed by the rightmost compound selector.
#[derive(Debug, Default)]
struct RuleMap {
    ids: HashMap<Box<str>, Vec<u32>>,
    classes: HashMap<Box<str>, Vec<u32>>,
    html_names: HashMap<Box<str>, Vec<u32>>,
    other_names: HashMap<Box<str>, Vec<u32>>,
    /// By lowercase attribute name, for all elements (a superset for the
    /// elements of other namespaces, whose names match as written).
    attributes: HashMap<Box<str>, Vec<u32>>,
    universal: Vec<u32>,
    len: usize,
}

impl RuleMap {
    /// Puts the rule `index` under the keys of the subject of `selector`.
    fn insert_selector(&mut self, selector: &Selector, index: u32, quirks: bool) {
        match selector.bucket_key() {
            BucketKey::Class(first) => {
                let class = self.rarest_class(first, selector.subject_classes(), quirks);
                self.insert(BucketKey::Class(class), index, quirks);
            }
            _ => self.insert_all(&selector.bucket_keys(), index, quirks),
        }
    }

    /// Puts the rule `index` under each of `keys` (of which an element that
    /// matches has one), or under those for all elements if there are none.
    fn insert_all(&mut self, keys: &[BucketKey<'_>], index: u32, quirks: bool) {
        if keys.is_empty() {
            self.insert(BucketKey::Universal, index, quirks);
        }
        for &key in keys {
            self.insert(key, index, quirks);
        }
    }

    fn insert(&mut self, key: BucketKey<'_>, index: u32, quirks: bool) {
        let fold = |s: &str| -> Box<str> {
            if quirks {
                s.to_ascii_lowercase().into_boxed_str()
            } else {
                s.into()
            }
        };
        match key {
            BucketKey::Id(id) => self.ids.entry(fold(id)).or_default().push(index),
            BucketKey::Class(c) => self.classes.entry(fold(c)).or_default().push(index),
            BucketKey::LocalName { name, lower_name } => {
                self.html_names
                    .entry(lower_name.into())
                    .or_default()
                    .push(index);
                self.other_names.entry(name.into()).or_default().push(index);
            }
            BucketKey::Attribute { lower_name, .. } => {
                let rules = self.attributes.entry(lower_name.into()).or_default();
                rules.push(index);
            }
            BucketKey::Universal => self.universal.push(index),
        }
        self.len += 1;
    }

    /// The class of a selector's subject with the fewest rules so far, or
    /// `first` while it has few. Some sites put the same class on every
    /// element and in most selectors (`.dir.x1`, `.dir.x2`): under `dir`,
    /// each element would try all those rules. An element that matches the
    /// selector has all its classes, so any of them finds the rule.
    fn rarest_class<'c>(
        &self,
        first: &'c str,
        classes: impl Iterator<Item = &'c str>,
        quirks: bool,
    ) -> &'c str {
        let rules = |class: &str| {
            let found = if quirks {
                self.classes.get(class.to_ascii_lowercase().as_str())
            } else {
                self.classes.get(class)
            };
            found.map_or(0, Vec::len)
        };
        if rules(first) < SMALL_BUCKET {
            return first;
        }
        // The first of the classes with the fewest rules.
        classes.min_by_key(|class| rules(class)).unwrap_or(first)
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Appends the indices of the rules that may match `el`; one with
    /// several keys can come more than once.
    fn candidates(&self, el: &DomElement<'_>, quirks: bool, out: &mut Vec<u32>) {
        let data = el.data();
        let lower = |s: &str| -> String { s.to_ascii_lowercase() };
        if let Some(id) = data.id() {
            let found = if quirks {
                self.ids.get(lower(id).as_str())
            } else {
                self.ids.get(id)
            };
            out.extend(found.into_iter().flatten());
        }
        if !self.classes.is_empty() {
            let mut seen: Vec<&str> = Vec::new();
            for class in data.classes() {
                if seen.contains(&class) {
                    continue;
                }
                seen.push(class);
                let found = if quirks {
                    self.classes.get(lower(class).as_str())
                } else {
                    self.classes.get(class)
                };
                out.extend(found.into_iter().flatten());
            }
        }
        let names = if data.is_html() {
            &self.html_names
        } else {
            &self.other_names
        };
        out.extend(names.get(&**data.local_name()).into_iter().flatten());
        if !self.attributes.is_empty() {
            for name in crate::invalidation::attribute_names(data) {
                let name = crate::invalidation::lowercase(name);
                out.extend(self.attributes.get(&*name).into_iter().flatten());
            }
        }
        out.extend(&self.universal);
    }
}

/// What a rule lookup is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleTarget {
    /// The element itself.
    Element,
    /// A pseudo-element of the element.
    Pseudo(PseudoKind),
}

impl RuleTarget {
    /// The index of the target in [`ShadowMaps`]; `None` for the
    /// pseudo-elements without rules.
    fn index(self) -> Option<usize> {
        match self {
            RuleTarget::Element => Some(0),
            RuleTarget::Pseudo(PseudoKind::Before) => Some(1),
            RuleTarget::Pseudo(PseudoKind::After) => Some(2),
            RuleTarget::Pseudo(PseudoKind::Marker) => Some(3),
            RuleTarget::Pseudo(PseudoKind::Placeholder) => Some(4),
            RuleTarget::Pseudo(PseudoKind::Backdrop) => Some(5),
            RuleTarget::Pseudo(PseudoKind::SpinButton) => Some(6),
            RuleTarget::Pseudo(PseudoKind::PickerIndicator) => Some(7),
            RuleTarget::Pseudo(PseudoKind::SwatchWrapper) => Some(8),
            RuleTarget::Pseudo(PseudoKind::Swatch) => Some(9),
            RuleTarget::Pseudo(PseudoKind::FileButton) => Some(10),
            RuleTarget::Pseudo(PseudoKind::DetailsSummary | PseudoKind::DetailsContent) => None,
        }
    }

    /// The target of the rules of a selector's pseudo-element, if the
    /// stylist keeps them.
    fn of(pseudo: Option<PseudoElement>) -> Option<RuleTarget> {
        Some(match pseudo {
            None => RuleTarget::Element,
            Some(PseudoElement::Before) => RuleTarget::Pseudo(PseudoKind::Before),
            Some(PseudoElement::After) => RuleTarget::Pseudo(PseudoKind::After),
            Some(PseudoElement::Marker) => RuleTarget::Pseudo(PseudoKind::Marker),
            Some(PseudoElement::Placeholder | PseudoElement::InputPlaceholder) => {
                RuleTarget::Pseudo(PseudoKind::Placeholder)
            }
            Some(PseudoElement::SpinButton) => RuleTarget::Pseudo(PseudoKind::SpinButton),
            Some(PseudoElement::PickerIndicator) => RuleTarget::Pseudo(PseudoKind::PickerIndicator),
            Some(PseudoElement::SwatchWrapper) => RuleTarget::Pseudo(PseudoKind::SwatchWrapper),
            Some(PseudoElement::Swatch) => RuleTarget::Pseudo(PseudoKind::Swatch),
            Some(PseudoElement::FileSelectorButton) => RuleTarget::Pseudo(PseudoKind::FileButton),
            Some(PseudoElement::Backdrop) => RuleTarget::Pseudo(PseudoKind::Backdrop),
            Some(_) => return None,
        })
    }
}

/// The number of the pseudo-elements that are boxes in fields.
const FIELD_PART_KINDS: usize = 5;

/// The number of [`RuleTarget`]s that have rules.
const TARGETS: usize = 11;

/// The tree of rules that are matched, and the element that is in their scopes or not.
#[derive(Clone, Copy)]
pub(crate) struct RuleTree<'x, 'd> {
    /// The shadow host of the tree (`None` for the document).
    pub(crate) host: Option<&'x DomElement<'d>>,
    /// The element itself; the slot for `::slotted()`, the host for `::part()`.
    pub(crate) subject: &'x DomElement<'d>,
}

/// The sets of rules of a stylist that match across a shadow boundary (ADR
/// 0036 section 5): rules whose subject is the featureless host (`:host`,
/// `:host()`, `:host-context()`), `::slotted()` rules and `::part()` rules.
/// The document's author rules are [`RuleSet::Tree`] rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleSet {
    /// Rules that match elements of the stylist's own tree (all rules of
    /// the user-agent sheets and of the document).
    Tree,
    /// Rules of a shadow tree that match its host.
    Host,
    /// `::slotted()` rules of a shadow tree.
    Slotted,
    /// `::part()` rules, which match parts of the shadow trees of the
    /// stylist's tree.
    Part,
}

/// The maps of the [`RuleSet`]s other than [`RuleSet::Tree`], by target;
/// a map exists once it has a rule.
#[derive(Debug, Default)]
struct ShadowMaps {
    host: [Option<Box<RuleMap>>; TARGETS],
    slotted: [Option<Box<RuleMap>>; TARGETS],
    part: [Option<Box<RuleMap>>; TARGETS],
}

impl ShadowMaps {
    fn set(&self, set: RuleSet) -> Option<&[Option<Box<RuleMap>>; TARGETS]> {
        match set {
            RuleSet::Tree => None,
            RuleSet::Host => Some(&self.host),
            RuleSet::Slotted => Some(&self.slotted),
            RuleSet::Part => Some(&self.part),
        }
    }

    fn set_mut(&mut self, set: RuleSet) -> Option<&mut [Option<Box<RuleMap>>; TARGETS]> {
        match set {
            RuleSet::Tree => None,
            RuleSet::Host => Some(&mut self.host),
            RuleSet::Slotted => Some(&mut self.slotted),
            RuleSet::Part => Some(&mut self.part),
        }
    }
}

/// The index of a scoped stylist ([`Stylist::scope`]).
pub(crate) type ScopeIndex = u32;

/// The style rules of a document.
#[derive(Debug)]
pub struct Stylist {
    quirks: bool,
    /// False for `--animations off` (ADR 0044 section 10): the
    /// `animation-*` and `transition-*` longhands compute to their initial
    /// values.
    animations: bool,
    /// The components of the resolved selectors of the nested rules
    /// ([`MAX_NESTED_COMPONENTS`]).
    nested_components: usize,
    /// The components that the rules in `@scope` add ([`MAX_SCOPED_COMPONENTS`]).
    scoped_components: usize,
    /// True once the stylist has warned about nested rules that it ignores.
    nested_warned: bool,
    /// True once rules in `@scope` were ignored for [`MAX_SCOPED_COMPONENTS`]: the later
    /// ones are too. (A stylist with a warning is not updated, but built again.)
    scoped_full: bool,
    /// The rules, in the order in which they were added. One of a sheet that
    /// is gone stays, in the `@media` chain [`GONE`].
    rules: Vec<Rule>,
    /// The number of rules that are gone.
    gone: usize,
    /// The length of the text of their selectors and of all `@media` and
    /// `@container` conditions, which stay: about their memory.
    kept_text: usize,
    /// What the stylist has of each sheet, in cascade order: first the
    /// user-agent sheets (one part, not in a scoped stylist).
    parts: Vec<Part>,
    /// The part of the sheet that is being added.
    part: Part,
    /// The number of the next part.
    next_part: u32,
    /// `Some` while the rules of a sheet are only collected, to compare them
    /// with those that its part has ([`SheetsUpdate::replace`]).
    collected: Option<Vec<Rule>>,
    element_rules: RuleMap,
    before_rules: RuleMap,
    after_rules: RuleMap,
    marker_rules: RuleMap,
    placeholder_rules: RuleMap,
    backdrop_rules: RuleMap,
    /// The rules of the boxes in fields, from `PseudoKind::SpinButton` on.
    field_part_rules: [RuleMap; FIELD_PART_KINDS],
    /// No rules: the pseudo-elements of `details` have no rules.
    no_rules: RuleMap,
    /// All media query lists that rules depend on.
    media_lists: Vec<MediaQueryList>,
    /// Chains of media query lists (nested `@media`); each rule refers to
    /// one chain.
    media_chains: Vec<Vec<u32>>,
    /// The chains by their parent chain and the text of their last list: equal
    /// `@media` rules share one, in all sheets.
    media_index: HashMap<(Option<u32>, String), u32>,
    /// Chains of `@container` conditions (nested `@container`); each rule
    /// inside `@container` refers to one chain (ADR 0038).
    container_chains: Vec<Arc<[Arc<ContainerCondition>]>>,
    /// As [`Stylist::media_index`], of the `@container` chains.
    container_index: HashMap<(Option<u32>, String), u32>,
    /// The `@scope` rules.
    at_scopes: Vec<AtScope>,
    /// As [`Stylist::media_index`], of the `@scope` rules.
    at_scope_index: HashMap<(Option<u32>, String), u32>,
    /// The scoping root of the `@scope` rules without selectors of the root, in the sheet
    /// that is being added.
    implicit_scope: ImplicitScope,
    /// True if some rule's declarations use container query units.
    container_units: bool,
    /// True if a rule for a pseudo-element sets a `transition-*` longhand.
    pseudo_transitions: bool,
    /// True if a rule is in `@starting-style`.
    starting_rules: bool,
    /// The cascade layers of the author origin.
    layers: LayerTree,
    next_order: u32,
    /// The element states that any selector depends on.
    state_dependencies: ElementState,
    /// The number of `@font-face` rules of all parts.
    font_faces: usize,
    /// True if `@font-face` rules beyond [`MAX_FONT_FACES`] were ignored.
    font_faces_truncated: bool,
    /// [`Stylist::registry`] when no registration depends on `@media`.
    registry_cache: OnceLock<Option<Arc<Registry>>>,
    /// See [`Stylist::share_registry`].
    last_registry: LastRegistry,
    /// See [`Stylist::set_dark_canvas_text`].
    dark_canvas_text: bool,
    /// True for the stylist of a shadow tree's sheets ([`Stylist::new_scoped`]).
    scoped: bool,
    /// The rules that match across a shadow boundary.
    shadow_maps: Option<Box<ShadowMaps>>,
    /// The stylists of the sheets of shadow trees (document stylist only):
    /// one per distinct list of sheets (ADR 0036 section 5). `None` for one
    /// that no root has any more ([`Stylist::retain_scopes`]).
    scopes: Vec<Option<Scoped>>,
    /// The indices of `scopes` that are `None`, for the next ones.
    free_scopes: Vec<ScopeIndex>,
    /// The stylist of each shadow root that has sheets.
    scope_of_root: HashMap<swb_dom::NodeId, ScopeIndex>,
    /// The pseudo-element targets that some scoped stylist has (or had)
    /// rules for (bits by [`RuleTarget::index`]).
    scoped_targets: u16,
    /// The dependencies of the selectors on the element states and the
    /// DOM (ADR 0041, ADR 0042), built at the first targeted restyle.
    invalidation_index: OnceLock<InvalidationIndex>,
    /// The scoped stylists whose selectors are not in the built index yet.
    unindexed_scopes: Vec<ScopeIndex>,
    /// The number of rules in the built index whose scoped stylists are
    /// gone: their entries restyle more than needed, until the index is
    /// built again.
    gone_rules: usize,
    /// The lookup of the `@keyframes` rules (ADR 0044, M13 feature 3a).
    keyframes: Keyframes,
}

/// A scoped stylist inside the document's stylist.
#[derive(Debug)]
struct Scoped {
    stylist: Stylist,
    /// What it holds of the document's style memory.
    _hold: Hold,
}

/// The index of a part and the index of a `@keyframes` rule in it.
type RulePlace = (usize, usize);

/// The `@keyframes` rules of a stylist by name and their resolved sets.
#[derive(Debug, Default)]
struct Keyframes {
    /// The rules of each name, in document order, as the index of the part and
    /// the index in it; built at the first lookup.
    by_name: OnceLock<HashMap<Arc<str>, Vec<RulePlace>>>,
    /// The resolved set of each rule that a lookup chose (by its part and the
    /// index in it); built at the first lookup of the rule.
    sets: Mutex<HashMap<(SheetPart, usize), Arc<KeyframeSet>>>,
}

/// One `@keyframes` rule and where it is.
#[derive(Clone, Debug, PartialEq)]
struct KeyframesEntry {
    rule: Arc<swb_css::KeyframesRule>,
    /// The context to parse its declarations with (the sheet's base URL).
    cx: ParserContext,
    /// The node of its layer.
    layer: u32,
    /// Its `@media` chain.
    media: Option<u32>,
}

/// The estimated bytes of a scoped stylist without its rules, for the
/// document's style memory: the stylist and its maps.
pub const SCOPE_BYTES: usize = 4096;

/// The estimated bytes of one rule (selector) of a scoped stylist: the
/// rule, its selector and its entries in the maps.
pub const SCOPE_RULE_BYTES: usize = 256;

/// The most `@font-face` rules that a document can have; later rules are
/// ignored. Real pages have up to a few thousand (families split into
/// `unicode-range` subsets for many weights); the limit bounds the work of
/// font matching on hostile pages (ADR 0022).
pub(crate) const MAX_FONT_FACES: usize = 10_000;

impl Stylist {
    /// True if the initial `color` is the `CanvasText` of the dark color
    /// scheme.
    pub fn dark_canvas_text(&self) -> bool {
        self.dark_canvas_text
    }

    /// Sets the initial `color` to the `CanvasText` of the dark color scheme
    /// (white, measured in a frame with `color-scheme: dark`), or back to
    /// black. The engine sets it for frame documents whose root has the dark
    /// used color scheme (ADR 0031 section 4).
    pub fn set_dark_canvas_text(&mut self, dark: bool) {
        self.dark_canvas_text = dark;
    }

    /// Creates a stylist with the user-agent stylesheet (and, in quirks
    /// mode, the quirks-mode user-agent rules) and the presentational hint
    /// rules.
    pub fn new(quirks: swb_dom::QuirksMode) -> Self {
        let mut stylist = Self::new_scoped(quirks);
        stylist.scoped = false;
        let ua = ParserContext::user_agent();
        stylist.add_rules(
            &UA_SHEET.rules,
            &ua,
            CascadeOrigin::UserAgent,
            Scope::default(),
            None,
        );
        if stylist.quirks {
            stylist.add_rules(
                &UA_QUIRKS_SHEET.rules,
                &ua,
                CascadeOrigin::UserAgent,
                Scope::default(),
                None,
            );
        }
        stylist.add_rules(
            &HINTS_SHEET.rules,
            &ua,
            CascadeOrigin::PresentationalHint,
            Scope::default(),
            None,
        );
        stylist.close_part(None);
        stylist
    }

    /// Creates the stylist of the sheets of a shadow tree (ADR 0036 section
    /// 5): only author rules, with their own cascade layers. Add it to the
    /// document's stylist with [`Stylist::add_scope`]. `@font-face` rules of
    /// shadow trees are ignored.
    pub fn new_scoped(quirks: swb_dom::QuirksMode) -> Self {
        Stylist {
            quirks: quirks == swb_dom::QuirksMode::Quirks,
            animations: true,
            rules: Vec::new(),
            gone: 0,
            kept_text: 0,
            parts: Vec::new(),
            part: Part::default(),
            next_part: 0,
            collected: None,
            element_rules: RuleMap::default(),
            before_rules: RuleMap::default(),
            after_rules: RuleMap::default(),
            marker_rules: RuleMap::default(),
            placeholder_rules: RuleMap::default(),
            backdrop_rules: RuleMap::default(),
            field_part_rules: Default::default(),
            no_rules: RuleMap::default(),
            media_lists: Vec::new(),
            media_chains: Vec::new(),
            media_index: HashMap::new(),
            container_chains: Vec::new(),
            container_index: HashMap::new(),
            at_scopes: Vec::new(),
            at_scope_index: HashMap::new(),
            implicit_scope: ImplicitScope::None,
            container_units: false,
            pseudo_transitions: false,
            starting_rules: false,
            nested_components: 0,
            scoped_components: 0,
            nested_warned: false,
            scoped_full: false,
            layers: LayerTree::default(),
            next_order: 0,
            state_dependencies: ElementState::empty(),
            font_faces: 0,
            font_faces_truncated: false,
            registry_cache: OnceLock::new(),
            last_registry: LastRegistry::default(),
            dark_canvas_text: false,
            scoped: true,
            shadow_maps: None,
            scopes: Vec::new(),
            free_scopes: Vec::new(),
            scope_of_root: HashMap::new(),
            scoped_targets: 0,
            invalidation_index: OnceLock::new(),
            unindexed_scopes: Vec::new(),
            gone_rules: 0,
            keyframes: Keyframes::default(),
        }
    }

    /// Adds the stylist of a shadow tree's sheets ([`Stylist::new_scoped`])
    /// and returns its index for [`Stylist::set_root_scopes`]. `hold` is
    /// what it holds of the document's style memory; it returns with the
    /// stylist.
    pub fn add_scope(&mut self, scope: Stylist, hold: Hold) -> u32 {
        debug_assert!(scope.scoped, "a scope is made with Stylist::new_scoped");
        self.state_dependencies |= scope.state_dependencies;
        for target in [
            PseudoKind::Before,
            PseudoKind::After,
            PseudoKind::Marker,
            PseudoKind::Placeholder,
            PseudoKind::Backdrop,
            PseudoKind::SpinButton,
            PseudoKind::PickerIndicator,
            PseudoKind::SwatchWrapper,
            PseudoKind::Swatch,
            PseudoKind::FileButton,
        ] {
            let target = RuleTarget::Pseudo(target);
            if scope.has_rules(target)
                && let Some(i) = target.index()
            {
                self.scoped_targets |= 1 << i;
            }
        }
        let scoped = Some(Scoped {
            stylist: scope,
            _hold: hold,
        });
        let index = self.free_scopes.pop().unwrap_or(self.scopes.len() as u32);
        match self.scopes.get_mut(index as usize) {
            Some(slot) => *slot = scoped,
            None => self.scopes.push(scoped),
        }
        self.unindexed_scopes.push(index);
        index
    }

    /// Drops the scoped stylists that are not in `used`, with what they hold
    /// of the style memory, and returns the shadow roots that had them.
    pub fn retain_scopes(&mut self, used: &[u32]) -> Vec<swb_dom::NodeId> {
        let used: HashSet<ScopeIndex> = used.iter().copied().collect();
        for (index, scope) in self.scopes.iter_mut().enumerate() {
            let index = index as ScopeIndex;
            if !used.contains(&index)
                && let Some(gone) = scope.take()
            {
                self.gone_rules += gone.stylist.rules.len();
                self.free_scopes.push(index);
            }
        }
        if self.gone_rules > self.all_rules().count() {
            self.invalidation_index = OnceLock::new();
            self.gone_rules = 0;
        }
        self.unindexed_scopes.retain(|index| used.contains(index));
        let mut roots = Vec::new();
        self.scope_of_root.retain(|&root, index| {
            let stays = used.contains(index);
            if !stays {
                roots.push(root);
            }
            stays
        });
        roots
    }

    /// Gives each shadow root of `roots` the scoped stylist with the index
    /// beside it, and every other root none; returns the roots for which
    /// that is a change.
    pub fn set_root_scopes(&mut self, roots: &[(swb_dom::NodeId, u32)]) -> Vec<swb_dom::NodeId> {
        let new: HashMap<swb_dom::NodeId, ScopeIndex> = roots
            .iter()
            .copied()
            .filter(|&(_, index)| self.scope(index).is_some())
            .collect();
        let mut changed: Vec<swb_dom::NodeId> = new
            .iter()
            .filter(|&(root, index)| self.scope_of_root.get(root) != Some(index))
            .map(|(&root, _)| root)
            .collect();
        changed.extend(
            self.scope_of_root
                .keys()
                .filter(|root| !new.contains_key(root)),
        );
        self.scope_of_root = new;
        self.index_new_scopes();
        changed
    }

    /// Adds the selectors of the scoped stylists that are new to the
    /// invalidation index, if it was built.
    fn index_new_scopes(&mut self) {
        let new = std::mem::take(&mut self.unindexed_scopes);
        let Some(index) = self.invalidation_index.get_mut() else {
            return;
        };
        if new.is_empty() {
            return;
        }
        let selectors = new
            .iter()
            .filter_map(|&i| self.scopes.get(i as usize)?.as_ref())
            .flat_map(|scope| scope.stylist.rules.iter());
        index.extend(indexed_selectors(selectors), self.quirks);
    }

    /// The rules of the stylist and of its scoped stylists.
    fn all_rules(&self) -> impl Iterator<Item = &Rule> {
        let scoped = self.scoped_stylists().flat_map(|s| s.rules.iter());
        self.rules.iter().chain(scoped)
    }

    /// The scoped stylists.
    fn scoped_stylists(&self) -> impl Iterator<Item = &Stylist> {
        self.scopes.iter().flatten().map(|scope| &scope.stylist)
    }

    /// The number of scoped stylists.
    pub fn scope_count(&self) -> usize {
        self.scoped_stylists().count()
    }

    /// True if an `@media` condition of the stylist's rules tests
    /// `display-mode`: entering or leaving fullscreen can change which of
    /// its rules apply, so the styles are computed again (a document without
    /// such a condition restyles only what the fullscreen state selects).
    pub fn uses_display_mode(&self) -> bool {
        self.media_lists
            .iter()
            .any(MediaQueryList::uses_display_mode)
    }

    /// The number of rules (one per selector), for memory estimates.
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// True if the stylist has no rules.
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The scoped stylist of the shadow root `root`, if it has sheets.
    pub(crate) fn scope_of(&self, root: swb_dom::NodeId) -> Option<ScopeIndex> {
        if self.scope_of_root.is_empty() {
            return None;
        }
        self.scope_of_root.get(&root).copied()
    }

    /// The scoped stylist `index`.
    pub(crate) fn scope(&self, index: ScopeIndex) -> Option<&Stylist> {
        Some(&self.scopes.get(index as usize)?.as_ref()?.stylist)
    }

    /// True if styles may need the rules of shadow trees: some shadow root
    /// has sheets, or the document has `::part()` rules.
    pub(crate) fn has_shadow_rules(&self) -> bool {
        !self.scope_of_root.is_empty() || self.shadow_maps.is_some()
    }

    /// Adds an author stylesheet. Relative `url()` values resolve against
    /// `base_url`. Sheets must be added in document order.
    pub fn add_author_sheet(&mut self, sheet: &Stylesheet, base_url: &Url) -> SheetPart {
        let cx = ParserContext::author(Some(Arc::new(base_url.clone())), self.quirks);
        self.add_rules(
            &sheet.rules,
            &cx,
            CascadeOrigin::Author,
            Scope::default(),
            None,
        );
        self.close_part(cx.base_url)
    }

    /// Adds rules of the browser: their `!important` declarations win over all others.
    pub fn add_user_agent_sheet(&mut self, sheet: &Stylesheet) -> SheetPart {
        let cx = ParserContext::user_agent();
        let origin = CascadeOrigin::UserAgent;
        self.add_rules(&sheet.rules, &cx, origin, Scope::default(), None);
        self.close_part(cx.base_url)
    }

    /// The element states that some selector depends on. When other
    /// states change, styles stay the same.
    pub fn state_dependencies(&self) -> ElementState {
        self.state_dependencies
    }

    /// The dependencies of all selectors (of the scoped stylists too) on
    /// the element states and the DOM (ADR 0041, ADR 0042), built at the
    /// first call.
    pub(crate) fn invalidation_index(&self) -> &InvalidationIndex {
        self.invalidation_index.get_or_init(|| {
            let selectors = indexed_selectors(self.all_rules());
            let started = std::time::Instant::now();
            let index = InvalidationIndex::new(selectors, self.quirks);
            log::debug!(
                "style: invalidation index of {} rules in {:?} ({} entries)",
                self.rules.len(),
                started.elapsed(),
                index.len()
            );
            index
        })
    }

    /// True in quirks mode.
    pub(crate) fn quirks(&self) -> bool {
        self.quirks
    }

    /// Turns the document's animations and transitions on or off
    /// (`--animations`, ADR 0044 section 10). Off, the `animation-*` and
    /// `transition-*` longhands of every element and pseudo-element compute
    /// to their initial values.
    pub fn set_animations(&mut self, enabled: bool) {
        self.animations = enabled;
    }

    /// False if the document's animations are off ([`Stylist::set_animations`]).
    pub fn animations_enabled(&self) -> bool {
        self.animations
    }

    /// The components of the selectors that `@scope` adds ([`MAX_SCOPED_COMPONENTS`]).
    #[cfg(test)]
    pub(crate) fn scoped_components(&self) -> usize {
        self.scoped_components
    }

    /// The number of rules (one per selector).
    #[cfg(test)]
    fn rule_count(&self) -> usize {
        self.rules.len()
    }

    /// A rule by index.
    pub(crate) fn rule(&self, index: u32) -> &Rule {
        &self.rules[index as usize]
    }

    fn add_rules(
        &mut self,
        rules: &[CssRule],
        cx: &ParserContext,
        origin: CascadeOrigin,
        scope: Scope,
        parent: Option<&NestingParent>,
    ) {
        for rule in rules {
            match rule {
                CssRule::Style(style) => {
                    let selectors = self.resolve_nested(&style.selectors, scope, parent);
                    let Some(selectors) = selectors else {
                        continue;
                    };
                    let block = DeclarationBlock::parse(&style.declarations, cx);
                    self.add_style_rule(&selectors, &Arc::new(block), origin, scope);
                    if !style.rules.is_empty() {
                        let parent = NestingParent::new(selectors.into_owned());
                        self.add_rules(&style.rules, cx, origin, scope, Some(&parent));
                    }
                }
                CssRule::NestedDeclarations(rule) => {
                    if let Some(selectors) = self.outer_selectors(scope, parent) {
                        let block = DeclarationBlock::parse(&rule.declarations, cx);
                        self.add_style_rule(&selectors, &Arc::new(block), origin, scope);
                    }
                }
                CssRule::Media(m) => {
                    let chain = self.push_media(&m.media, scope.media);
                    let inner = Scope {
                        media: Some(chain),
                        ..scope
                    };
                    self.add_rules(&m.rules, cx, origin, inner, parent);
                }
                CssRule::Supports(s) => {
                    if s.condition.evaluate(&is_supported) {
                        self.add_rules(&s.rules, cx, origin, scope, parent);
                    }
                }
                CssRule::LayerBlock(b) => {
                    if let Some(layer) = self.enter_layer(b.name.as_ref(), scope) {
                        let inner = Scope { layer, ..scope };
                        self.add_rules(&b.rules, cx, origin, inner, parent);
                    }
                }
                CssRule::LayerStatement(s) => self.declare_layers(&s.names, scope),
                CssRule::FontFace(rule) => self.add_font_face(rule, cx, scope),
                CssRule::Property(rule) => self.add_registration(rule, scope),
                // Only the CSSOM sheets have the sheets of their imports.
                CssRule::Import(import) => {
                    self.enter_import(import, scope);
                }
                CssRule::Keyframes(k) => self.add_keyframes(k, cx, scope),
                CssRule::CounterStyle(rule) => {
                    self.add_counter_style(Arc::new(CounterStyleRule::new(rule)), scope);
                }
                CssRule::Container(c) => {
                    let inner = Scope {
                        container: Some(self.push_container(&c.condition, scope.container)),
                        ..scope
                    };
                    self.add_rules(&c.rules, cx, origin, inner, parent);
                }
                CssRule::StartingStyle(s) => {
                    if let Some(inner) = scope.in_starting_style(parent.is_some()) {
                        self.add_rules(&s.rules, cx, origin, inner, parent);
                    }
                }
                CssRule::Scope(s) => {
                    let (start, end) = (s.start.as_ref(), s.end.as_ref());
                    if let Some(inner) = self.enter_at_scope(start, end, scope, parent) {
                        self.add_rules(&s.rules, cx, origin, inner, None);
                    }
                }
            }
        }
    }

    /// The place of the rules in an `@scope` rule in `scope`, inside the style rule
    /// `parent`. `None` if its selectors are too large.
    fn enter_at_scope(
        &mut self,
        start: Option<&SelectorList>,
        end: Option<&SelectorList>,
        scope: Scope,
        parent: Option<&NestingParent>,
    ) -> Option<Scope> {
        if self.scoped_full {
            return None;
        }
        let start = match start {
            Some(start) => Some(self.resolve_nested(start, scope, parent)?.into_owned()),
            None => None,
        };
        let outer = scope.within;
        let outer = outer.and_then(|i| Some((i, self.at_scopes.get(i as usize)?)));
        let Some(new) = AtScope::new(outer, start, self.implicit_scope, end) else {
            self.warn_nested("an @scope rule has selectors that are too large and is ignored");
            return None;
        };
        let key = new.key();
        let known = self.at_scope_index.get(&key).copied();
        let same = known.filter(|&i| {
            let known = self.at_scopes.get(i as usize);
            known.is_some_and(|known| known.is_same(&new))
        });
        let index = if let Some(same) = same {
            same
        } else {
            // The scope stays when its sheet goes, and so does its part of the limit; a
            // stylist that reaches it is built again.
            if !self.charge_scoped(new.components()) {
                return None;
            }
            self.kept_text += key.1.len();
            let index = self.at_scopes.len() as u32;
            self.at_scopes.push(new);
            self.at_scope_index.insert(key, index);
            index
        };
        Some(Scope {
            within: Some(index),
            ..scope
        })
    }

    /// The selectors of declarations that are not directly in a style rule: those of the
    /// style rule `parent` around them, or the scoping root in `@scope`.
    fn outer_selectors<'a>(
        &mut self,
        scope: Scope,
        parent: Option<&'a NestingParent>,
    ) -> Option<Cow<'a, SelectorList>> {
        let Some(selectors) = parent.map(NestingParent::selectors) else {
            let in_scope = scope.within.is_some();
            return in_scope.then(|| Cow::Owned(SelectorList::scoping_root()));
        };
        let fits = self.charge_nested(selectors);
        fits.then_some(Cow::Borrowed(selectors))
    }

    /// The selectors that a style rule with the list `selectors` has in `scope`, inside
    /// the rule `parent` (CSS Nesting 1). `None` if the list is too large or all lists
    /// together are.
    fn resolve_nested<'a>(
        &mut self,
        selectors: &'a SelectorList,
        scope: Scope,
        parent: Option<&NestingParent>,
    ) -> Option<Cow<'a, SelectorList>> {
        let Some(parent) = parent else {
            return Some(match scope.within {
                Some(_) => Cow::Owned(selectors.implied_in_scope()),
                None => Cow::Borrowed(selectors),
            });
        };
        if self.nested_components > MAX_NESTED_COMPONENTS {
            return None;
        }
        let resolved = selectors.nested_in(parent);
        if resolved.is_none() {
            debug!("CSS nesting: the selectors `{selectors}` get too large; rule ignored");
            self.warn_nested("a nested rule has selectors that are too large and is ignored");
        }
        resolved
            .filter(|list| self.charge_nested(list))
            .map(Cow::Owned)
    }

    /// Counts the resolved selectors `list` of a nested rule. False, with one warning, if
    /// the stylist has too many of them; it ignores the rule and all nested rules after it.
    /// The list is counted before the check, so the total can pass
    /// [`MAX_NESTED_COMPONENTS`] by one list (at most 2^14 components, the cap of a list).
    fn charge_nested(&mut self, list: &SelectorList) -> bool {
        if self.nested_components > MAX_NESTED_COMPONENTS {
            return false;
        }
        let components = list.total_components();
        self.nested_components += components;
        self.part.nested_components += components;
        let fits = self.nested_components <= MAX_NESTED_COMPONENTS;
        if !fits {
            self.warn_nested("too many selectors; the nested rules from here on are ignored");
        }
        fits
    }

    /// Counts `components` of selectors of `@scope`. False, with one warning, if the stylist
    /// has too many of them: it ignores what they belong to.
    fn charge_scoped(&mut self, components: usize) -> bool {
        let fits = self.scoped_components + components <= MAX_SCOPED_COMPONENTS;
        if fits {
            self.scoped_components += components;
        } else {
            self.scoped_full = true;
            self.warn_nested("too many selectors; the rules in @scope from here on are ignored");
        }
        fits
    }

    /// Logs `what` as a warning, once for each stylist.
    fn warn_nested(&mut self, what: &str) {
        if !std::mem::replace(&mut self.nested_warned, true) {
            warn!("CSS nesting: {what}");
        }
    }

    /// The node of the layer that a block opens inside `scope`, declared at
    /// this place. `None` if the tree is full.
    fn enter_layer(&mut self, name: Option<&LayerName>, scope: Scope) -> Option<u32> {
        let node = match name {
            Some(name) => self.layers.node(scope.layer, name),
            None => self.layers.anonymous(scope.layer),
        }?;
        // Layers inside `@container` are declared whatever the condition:
        // a condition of each element cannot order the layers.
        self.declare_layer(node, scope.media);
        Some(node)
    }

    /// Declares the layers of an `@layer` statement.
    fn declare_layers(&mut self, names: &[LayerName], scope: Scope) {
        for name in names {
            if let Some(node) = self.layers.node(scope.layer, name) {
                self.declare_layer(node, scope.media);
            }
        }
    }

    /// Declares the layer `node` at this place of the sheet.
    fn declare_layer(&mut self, node: u32, media: Option<u32>) {
        self.layers.declare(node, media);
        if self.part.layers.last() != Some(&(node, media)) {
            self.part.layers.push((node, media));
        }
    }

    /// The scope of the rules of an imported sheet: its media and its layer, which counts as
    /// declared at the rule, also when the sheet does not load. `None` if they never apply:
    /// `supports()` is false, or there are too many layers. (Measured in Chromium 148: such
    /// an import declares no layer, and one whose media do not match neither.)
    fn enter_import(&mut self, import: &swb_css::ImportRule, scope: Scope) -> Option<Scope> {
        let supports = import.supports.as_ref();
        if supports.is_some_and(|c| !c.evaluate(&is_supported)) {
            return None;
        }
        let media = if import.media.is_empty() {
            scope.media
        } else {
            Some(self.push_media(&import.media, scope.media))
        };
        let scope = Scope { media, ..scope };
        let layer = match &import.layer {
            None => scope.layer,
            Some(ImportLayer::Anonymous) => self.enter_layer(None, scope)?,
            Some(ImportLayer::Named(name)) => self.enter_layer(Some(name), scope)?,
        };
        Some(Scope { layer, ..scope })
    }

    fn add_imported_sheet(&mut self, sheet: &StyleSheet, scope: Scope) {
        let base_url = sheet.imported_base_url().map(Arc::clone);
        let cx = ParserContext::author(base_url, self.quirks);
        self.add_cssom_rules(sheet.rules(), &cx, scope, None);
    }

    /// Adds an author stylesheet from its CSSOM rules (ADR 0028 section
    /// 10): the declaration blocks that an earlier build parsed are reused,
    /// so a rebuild after a change of the rules parses nothing again but
    /// the changed rules. Relative `url()` values resolve against
    /// `base_url`; `implicit` is the scoping root of the `@scope` rules without
    /// one. Sheets must be added in document order; later changes go
    /// through [`Stylist::update_sheets`], which names the sheet by the result.
    pub fn add_cssom_sheet(
        &mut self,
        sheet: &StyleSheet,
        base_url: &Url,
        implicit: ImplicitScope,
    ) -> SheetPart {
        let cx = ParserContext::author(Some(Arc::new(base_url.clone())), self.quirks);
        self.implicit_scope = implicit;
        self.add_cssom_rules(sheet.rules(), &cx, Scope::default(), None);
        self.implicit_scope = ImplicitScope::None;
        self.close_part(cx.base_url)
    }

    fn add_cssom_rules(
        &mut self,
        rules: &[RuleRef],
        cx: &ParserContext,
        scope: Scope,
        parent: Option<&NestingParent>,
    ) {
        for rule in rules {
            let this = rule;
            let mut rule = this.borrow_mut();
            let imported = rule.imported_sheet(this);
            match &mut rule.kind {
                RuleKind::Style(style) => {
                    let block = style.cascade_block(cx);
                    let selectors = self.resolve_nested(style.selectors(), scope, parent);
                    let Some(selectors) = selectors else {
                        continue;
                    };
                    self.add_style_rule(&selectors, &block, CascadeOrigin::Author, scope);
                    if !style.rules().is_empty() {
                        let parent = NestingParent::new(selectors.into_owned());
                        self.add_cssom_rules(style.rules(), cx, scope, Some(&parent));
                    }
                }
                RuleKind::NestedDeclarations(style) => {
                    if let Some(selectors) = self.outer_selectors(scope, parent) {
                        let block = style.cascade_block(cx);
                        self.add_style_rule(&selectors, &block, CascadeOrigin::Author, scope);
                    }
                }
                RuleKind::Media { media: list, rules } => {
                    let chain = self.push_media(list, scope.media);
                    let inner = Scope {
                        media: Some(chain),
                        ..scope
                    };
                    self.add_cssom_rules(rules, cx, inner, parent);
                }
                RuleKind::Supports {
                    condition, rules, ..
                } => {
                    if condition.evaluate(&is_supported) {
                        self.add_cssom_rules(rules, cx, scope, parent);
                    }
                }
                RuleKind::LayerBlock { name, rules } => {
                    if let Some(layer) = self.enter_layer(name.as_ref(), scope) {
                        let inner = Scope { layer, ..scope };
                        self.add_cssom_rules(rules, cx, inner, parent);
                    }
                }
                RuleKind::LayerStatement { names } => self.declare_layers(names, scope),
                RuleKind::FontFace(face) => self.add_font_face(face, cx, scope),
                RuleKind::Property(rule) => self.add_registration(rule, scope),
                RuleKind::Import { rule, .. } => {
                    if let Some(scope) = self.enter_import(rule, scope)
                        && let Some(sheet) = imported
                    {
                        self.add_imported_sheet(&sheet.borrow(), scope);
                    }
                }
                RuleKind::Keyframes(k) => self.add_keyframes(k, cx, scope),
                RuleKind::CounterStyle(rule) => self.add_counter_style(Arc::clone(rule), scope),
                RuleKind::Container { condition, rules } => {
                    let inner = Scope {
                        container: Some(self.push_container(condition, scope.container)),
                        ..scope
                    };
                    self.add_cssom_rules(rules, cx, inner, parent);
                }
                RuleKind::StartingStyle { rules } => {
                    if let Some(inner) = scope.in_starting_style(parent.is_some()) {
                        self.add_cssom_rules(rules, cx, inner, parent);
                    }
                }
                RuleKind::Scope { start, end, rules } => {
                    let (start, end) = (start.as_ref(), end.as_ref());
                    if let Some(inner) = self.enter_at_scope(start, end, scope, parent) {
                        self.add_cssom_rules(rules, cx, inner, None);
                    }
                }
            }
        }
    }

    /// Adds a `@keyframes` rule (CSS Animations 1 §4), shared with the
    /// sheet. A rule inside `@container` counts whatever the condition
    /// (Chromium 148, `keyframes-conditions` of
    /// `tools/probes/css-animations-3a.json`: a name cannot depend on an
    /// element).
    fn add_keyframes(
        &mut self,
        rule: &Arc<swb_css::KeyframesRule>,
        cx: &ParserContext,
        scope: Scope,
    ) {
        self.part.keyframes.push(KeyframesEntry {
            rule: Arc::clone(rule),
            cx: cx.clone(),
            layer: scope.layer,
            media: scope.media,
        });
    }

    /// Adds an `@counter-style` rule. Rules in a shadow tree's sheet are ignored. A rule inside
    /// `@container` counts whatever the condition (Chrome 159), like `@keyframes`.
    fn add_counter_style(&mut self, rule: Arc<CounterStyleRule>, scope: Scope) {
        if self.scoped {
            trace!("ignored @counter-style in a shadow tree");
            return;
        }
        self.part.counter_styles.push(CounterStyleEntry {
            rule,
            layer: scope.layer,
            media: scope.media,
        });
    }

    /// The counter styles of the rules that apply for the evaluated `@media` conditions
    /// `media` and the layer ranks `ranks` ([`Stylist::evaluate_media`],
    /// [`Stylist::layer_ranks`]): of two rules with one name, that of the higher layer counts,
    /// then the later one.
    pub(crate) fn counter_styles(&self, media: &[bool], ranks: &[u32]) -> Arc<CounterStyles> {
        let entries = self.parts.iter().flat_map(|part| &part.counter_styles);
        let mut entries: Vec<&CounterStyleEntry> = entries
            .filter(|e| {
                e.media
                    .is_none_or(|c| media.get(c as usize).copied().unwrap_or(false))
            })
            .collect();
        entries.sort_by_key(|e| ranks.get(e.layer as usize).copied().unwrap_or(0));
        Arc::new(CounterStyles::new(entries.into_iter().map(|e| &e.rule)))
    }

    /// The keyframe set of the animation name `name` for the evaluated
    /// `@media` conditions `media` and the layer ranks `ranks`
    /// ([`Stylist::evaluate_media`], [`Stylist::layer_ranks`]): the set of
    /// the rule that wins by layer and then by order. `None` if no rule
    /// has the name.
    pub(crate) fn keyframes(
        &self,
        name: &str,
        media: &[bool],
        ranks: &[u32],
    ) -> Option<Arc<KeyframeSet>> {
        let k = &self.keyframes;
        let by_name = k.by_name.get_or_init(|| {
            let mut map: HashMap<Arc<str>, Vec<(usize, usize)>> = HashMap::new();
            for (p, part) in self.parts.iter().enumerate() {
                for (i, entry) in part.keyframes.iter().enumerate() {
                    map.entry(Arc::from(entry.rule.name.as_str()))
                        .or_default()
                        .push((p, i));
                }
            }
            map
        });
        let entry = |(p, i): (usize, usize)| self.parts.get(p)?.keyframes.get(i);
        let applies = |e: &KeyframesEntry| {
            e.media
                .is_none_or(|c| media.get(c as usize).copied().unwrap_or(false))
        };
        // An `@keyframes` rule beats every `@-webkit-keyframes` rule, then
        // the highest layer rank wins, then the last rule (Chromium 148,
        // `keyframes-conditions`: also a layered `@keyframes` against an
        // unlayered `@-webkit-keyframes`).
        let key = |e: &KeyframesEntry, i: (usize, usize)| {
            let rank = ranks.get(e.layer as usize).copied().unwrap_or(0);
            (!e.rule.webkit_prefixed, rank, i)
        };
        let winner = by_name
            .get(name)?
            .iter()
            .filter_map(|&i| entry(i).filter(|e| applies(e)).map(|e| key(e, i)))
            .max()?
            .2;
        let kept = (self.parts.get(winner.0)?.id, winner.1);
        let mut sets = k.sets.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(set) = sets.get(&kept) {
            return Some(Arc::clone(set));
        }
        let entry = entry(winner)?;
        let set = Arc::new(KeyframeSet::new(&entry.rule, &entry.cx));
        sets.insert(kept, Arc::clone(&set));
        Some(set)
    }

    /// True if the stylist has an `@keyframes` rule (a style computation
    /// can create animations).
    pub fn has_keyframes(&self) -> bool {
        self.parts.iter().any(|part| !part.keyframes.is_empty())
    }

    /// The keyframe set of the animation name `name` in the environment
    /// `env` (see [`Stylist::keyframes`]).
    pub fn keyframes_in(&self, name: &str, env: &MediaEnvironment) -> Option<Arc<KeyframeSet>> {
        let media = self.evaluate_media(env);
        let ranks = self.layer_ranks(&media);
        self.keyframes(name, &media, &ranks)
    }

    /// The chain of the media query list of an `@media` rule inside the chain
    /// `parent`: that of an equal rule, or a new one.
    fn push_media(&mut self, list: &MediaQueryList, parent: Option<u32>) -> u32 {
        let key = (parent, list.to_string());
        if let Some(&chain) = self.media_index.get(&key)
            && let Some(&last) = self.media_chains.get(chain as usize).and_then(|c| c.last())
            && self.media_lists.get(last as usize) == Some(list)
        {
            return chain;
        }
        self.kept_text += key.1.len();
        let list_index = self.media_lists.len() as u32;
        self.media_lists.push(list.clone());
        let mut chain = parent
            .map(|c| self.media_chains[c as usize].clone())
            .unwrap_or_default();
        chain.push(list_index);
        let chain_index = self.media_chains.len() as u32;
        self.media_chains.push(chain);
        self.media_index.insert(key, chain_index);
        chain_index
    }

    /// The chain of the condition of an `@container` rule inside the chain
    /// `parent`: that of an equal rule, or a new one.
    fn push_container(&mut self, condition: &ContainerCondition, parent: Option<u32>) -> u32 {
        let key = (parent, condition.to_string());
        if let Some(&chain) = self.container_index.get(&key)
            && self
                .container_chain(chain)
                .last()
                .is_some_and(|c| **c == *condition)
        {
            return chain;
        }
        self.kept_text += key.1.len();
        let mut chain: Vec<Arc<ContainerCondition>> = parent
            .and_then(|c| self.container_chains.get(c as usize))
            .map(|c| c.to_vec())
            .unwrap_or_default();
        chain.push(Arc::new(condition.clone()));
        let index = self.container_chains.len() as u32;
        self.container_chains.push(chain.into());
        self.container_index.insert(key, index);
        index
    }

    /// The conditions of the `@container` chain `index`.
    pub(crate) fn container_chain(&self, index: u32) -> &[Arc<ContainerCondition>] {
        self.container_chains
            .get(index as usize)
            .map_or(&[], |c| &**c)
    }

    /// True if styles depend on query containers: some rule is inside
    /// `@container` or uses container query units (also in a shadow tree's
    /// stylist).
    pub fn has_container_dependence(&self) -> bool {
        !self.container_chains.is_empty()
            || self.container_units
            || self
                .scoped_stylists()
                .any(Stylist::has_container_dependence)
    }

    /// True if some rule's declarations use container query units (also in
    /// a shadow tree's stylist).
    pub(crate) fn has_container_units(&self) -> bool {
        self.container_units || self.scoped_stylists().any(Stylist::has_container_units)
    }

    /// True if a rule for a pseudo-element sets a `transition-*` longhand
    /// (also in a shadow tree's stylist): only then can a pseudo-element
    /// have transitions.
    pub(crate) fn has_pseudo_transitions(&self) -> bool {
        self.pseudo_transitions || self.scoped_stylists().any(Stylist::has_pseudo_transitions)
    }

    /// True if a rule of the document or of a shadow tree is in `@starting-style` (ADR 0211).
    pub fn has_starting_rules(&self) -> bool {
        self.starting_rules || self.scoped_stylists().any(Stylist::has_starting_rules)
    }

    /// Adds the registration of a valid `@property` rule. Rules in a
    /// shadow tree's sheet and inside `@container` are ignored.
    fn add_registration(&mut self, rule: &swb_css::PropertyRule, scope: Scope) {
        if self.scoped || scope.container.is_some() {
            trace!("ignored @property in a shadow tree or inside @container");
            return;
        }
        if let Some(registration) = Registration::from_rule(rule) {
            self.part.registrations.push((registration, scope.media));
        }
    }

    /// True if the stylist is for a document in quirks mode.
    pub fn is_quirks(&self) -> bool {
        self.quirks
    }

    /// Takes the registry of the document's last stylist, `last`, if its own
    /// is equal. Call it before the first style computation.
    pub fn share_registry(&mut self, last: &LastRegistry) {
        self.last_registry = last.clone();
    }

    /// The registered custom properties for the evaluated `@media`
    /// conditions `media` ([`Stylist::evaluate_media`]); `None` without
    /// registrations.
    pub(crate) fn registry(&self, media: &[bool]) -> Option<Arc<Registry>> {
        let registrations = || self.parts.iter().flat_map(|part| &part.registrations);
        if registrations().all(|(_, chain)| chain.is_none()) {
            let cache = &self.registry_cache;
            return cache
                .get_or_init(|| self.registry_of(registrations(), media))
                .clone();
        }
        self.registry_of(registrations(), media)
    }

    /// The registry of `registrations`; `None` if none applies.
    fn registry_of<'r>(
        &self,
        registrations: impl Iterator<Item = &'r (Registration, Option<u32>)>,
        media: &[bool],
    ) -> Option<Arc<Registry>> {
        let applies = |chain: Option<u32>| {
            chain.is_none_or(|c| media.get(c as usize).copied().unwrap_or(false))
        };
        let mut regs = registrations
            .filter(|(_, chain)| applies(*chain))
            .map(|(r, _)| r)
            .peekable();
        regs.peek()?;
        let registry = Registry::new(regs);
        (!registry.is_empty()).then(|| self.last_registry.same_or(registry))
    }

    /// Adds a valid `@font-face` rule, up to [`MAX_FONT_FACES`]. Rules
    /// inside `@container` are ignored (a face cannot depend on an
    /// element).
    fn add_font_face(&mut self, rule: &FontFaceRule, cx: &ParserContext, scope: Scope) {
        let media = scope.media;
        if self.scoped {
            trace!("ignored @font-face in a shadow tree's sheet");
            return;
        }
        if scope.container.is_some() {
            trace!("ignored @font-face inside @container");
            return;
        }
        let Some(face) = FontFace::parse(rule, cx) else {
            return;
        };
        if self.font_faces < MAX_FONT_FACES {
            self.font_faces += 1;
            self.part.font_faces.push((face, media));
        } else if !self.font_faces_truncated {
            log::warn!("more than {MAX_FONT_FACES} @font-face rules; ignoring the rest");
            self.font_faces_truncated = true;
        }
    }

    fn add_style_rule(
        &mut self,
        selectors: &SelectorList,
        block: &Arc<DeclarationBlock>,
        origin: CascadeOrigin,
        scope: Scope,
    ) {
        if block.is_empty() {
            return;
        }
        // `all` is stored as one declaration per longhand, so it shows as
        // `content` here.
        let uses_element_data = block
            .normal
            .iter()
            .chain(&block.important)
            .any(|d| d.longhand() == Some(crate::properties::LonghandId::Content));
        let sets_content = uses_element_data;
        let sets_transitions = block.normal.iter().chain(&block.important).any(|d| {
            use crate::properties::LonghandId as L;
            matches!(
                d.longhand(),
                Some(
                    L::TransitionProperty
                        | L::TransitionDuration
                        | L::TransitionDelay
                        | L::TransitionTimingFunction
                        | L::TransitionBehavior
                )
            )
        });
        let Some(selectors) = self.scoped_rules(selectors, scope.within) else {
            return;
        };
        for (selector, scoped) in selectors {
            if RuleTarget::of(selector.pseudo_element()).is_none() {
                if let Some(other) = selector.pseudo_element() {
                    trace!(
                        "ignored rule for unsupported pseudo-element ::{}",
                        other.name()
                    );
                }
                continue;
            }
            if self.rule_sets(&selector).is_empty() {
                continue;
            }
            let specificity = if origin == CascadeOrigin::PresentationalHint {
                0
            } else {
                let own = scoped.as_ref().map_or(&*selector, |s| &s.selector);
                own.specificity().value()
            };
            let rule = Rule {
                ancestor_hashes: ancestor_hashes(&selector, self.quirks)
                    .into_iter()
                    .collect(),
                selector: selector.into_owned(),
                scoped: scoped.map(Box::new),
                block: Arc::clone(block),
                origin,
                sort_key: u64::from(specificity) << 32,
                layer: scope.layer,
                media: scope.media,
                container: scope.container,
                uses_element_data,
                sets_content,
                sets_transitions,
                starting: scope.starting,
            };
            if let Some(rules) = &mut self.collected {
                rules.push(rule);
            } else {
                let index = self.place_rule(rule);
                self.part.rules.push(index);
            }
        }
    }

    /// The selectors of the rules of a style rule with the list `selectors` in the
    /// `@scope` rule `at_scope`: for the maps, and in the scope. `None` if they are too
    /// large.
    fn scoped_rules<'a>(
        &mut self,
        selectors: &'a SelectorList,
        at_scope: Option<u32>,
    ) -> Option<Vec<(Cow<'a, Selector>, Option<ScopedSelector>)>> {
        let Some(at_scope) = at_scope else {
            let plain = selectors.iter().map(|s| (Cow::Borrowed(s), None));
            return Some(plain.collect());
        };
        if self.scoped_full {
            return None;
        }
        let share = self.scoped_components > MAX_SCOPED_COMPONENTS / 2;
        let Some(rules) = scoped_selectors(&self.at_scopes, at_scope, selectors, share) else {
            self.warn_nested("a rule in @scope has selectors that are too large and is ignored");
            return None;
        };
        let size = |(wide, scoped): &(Selector, ScopedSelector)| {
            wide.total_components() + scoped.reach.total_components()
        };
        let components = rules.iter().map(size).sum();
        if !self.charge_scoped(components) {
            return None;
        }
        self.part.scoped_components += components;
        let owned = rules
            .into_iter()
            .map(|(s, scoped)| (Cow::Owned(s), Some(scoped)));
        Some(owned.collect())
    }

    /// Puts `rule` after all others and into the maps; returns its index.
    fn place_rule(&mut self, mut rule: Rule) -> u32 {
        let index = self.rules.len() as u32;
        let selector = &rule.selector;
        let quirks = self.quirks;
        if let Some(target) = RuleTarget::of(selector.pseudo_element()) {
            for set in self.rule_sets(selector) {
                self.map_mut(set, target)
                    .insert_selector(selector, index, quirks);
            }
            self.pseudo_transitions |= rule.sets_transitions && target != RuleTarget::Element;
            self.starting_rules |= rule.starting;
        }
        self.state_dependencies |= rule.state_dependencies();
        self.container_units |= rule.block.uses_container_units;
        rule.set_order(self.next_order);
        self.next_order += 1;
        self.rules.push(rule);
        index
    }

    /// The rule sets that a selector goes into (CSS Scoping 1 §3). In the
    /// document's stylist, `:host` and `::slotted()` rules match nothing
    /// (measured in Chromium 148, `host-featureless`), so they are not kept.
    fn rule_sets(&self, selector: &Selector) -> SmallVec<[RuleSet; 2]> {
        let mut sets = SmallVec::new();
        match (selector.shadow_pseudo(), self.scoped) {
            (Some(ShadowPseudoKind::Part), _) => sets.push(RuleSet::Part),
            (Some(ShadowPseudoKind::Slotted), true) => sets.push(RuleSet::Slotted),
            (Some(ShadowPseudoKind::Slotted), false) => {}
            (None, scoped) => match selector.host_relation() {
                HostRelation::Never => sets.push(RuleSet::Tree),
                HostRelation::Only if scoped => sets.push(RuleSet::Host),
                HostRelation::Only => {}
                HostRelation::Also => {
                    sets.push(RuleSet::Tree);
                    if scoped {
                        sets.push(RuleSet::Host);
                    }
                }
            },
        }
        sets
    }

    /// The map of `set` for `target`, made if needed.
    fn map_mut(&mut self, set: RuleSet, target: RuleTarget) -> &mut RuleMap {
        let Some(i) = target.index() else {
            return &mut self.no_rules;
        };
        if set == RuleSet::Tree {
            return match target {
                RuleTarget::Element => &mut self.element_rules,
                RuleTarget::Pseudo(PseudoKind::Before) => &mut self.before_rules,
                RuleTarget::Pseudo(PseudoKind::After) => &mut self.after_rules,
                RuleTarget::Pseudo(PseudoKind::Marker) => &mut self.marker_rules,
                RuleTarget::Pseudo(PseudoKind::Backdrop) => &mut self.backdrop_rules,
                RuleTarget::Pseudo(PseudoKind::SpinButton) => &mut self.field_part_rules[0],
                RuleTarget::Pseudo(PseudoKind::PickerIndicator) => &mut self.field_part_rules[1],
                RuleTarget::Pseudo(PseudoKind::SwatchWrapper) => &mut self.field_part_rules[2],
                RuleTarget::Pseudo(PseudoKind::Swatch) => &mut self.field_part_rules[3],
                RuleTarget::Pseudo(PseudoKind::FileButton) => &mut self.field_part_rules[4],
                RuleTarget::Pseudo(_) => &mut self.placeholder_rules,
            };
        }
        let maps = self.shadow_maps.get_or_insert_with(Box::default);
        match maps.set_mut(set) {
            Some(maps) => maps[i].get_or_insert_with(Box::default),
            None => &mut self.no_rules,
        }
    }

    /// The map of `set` for `target`, if it has rules.
    fn set_map(&self, set: RuleSet, target: RuleTarget) -> Option<&RuleMap> {
        if set == RuleSet::Tree {
            return Some(self.map(target));
        }
        self.shadow_maps.as_ref()?.set(set)?[target.index()?].as_deref()
    }

    /// True if the stylist has rules for `target` in any set.
    fn has_rules(&self, target: RuleTarget) -> bool {
        !self.map(target).is_empty()
            || [RuleSet::Host, RuleSet::Slotted, RuleSet::Part]
                .into_iter()
                .any(|set| self.set_map(set, target).is_some())
    }

    /// Appends the rules of `set` for `target` that match: candidates by
    /// the keys of `el` (the element whose key the rule's subject has: the
    /// element, also for `::slotted()`; the host for `:host`), whose `@media`
    /// chain matches (`media`), whose ancestor keys `filter` (the flat
    /// ancestors of the styled element) may hold, for which `test` answers
    /// true, and whose `@container` chain matches (`containers`). `test` gets the
    /// scoping root of the selector. Each rule has the distance to it. Unsorted.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn collect<'d>(
        &self,
        set: RuleSet,
        target: RuleTarget,
        el: &DomElement<'_>,
        media: &[bool],
        filter: Option<&AncestorFilter>,
        scratch: &mut Vec<u32>,
        tree: RuleTree<'_, 'd>,
        mut test: impl FnMut(&Selector, Option<&DomElement<'d>>, &mut MatchingContext) -> bool,
        context: &mut MatchingContext,
        scope_roots: &mut ScopeRoots,
        containers: &mut Containers<'_>,
        out: &mut Vec<(u32, u32)>,
    ) {
        let Some(map) = self.set_map(set, target) else {
            return;
        };
        scratch.clear();
        map.candidates(el, self.quirks, scratch);
        let start = out.len();
        for &index in scratch.iter() {
            let rule = &self.rules[index as usize];
            if let Some(chain) = rule.media
                && !media.get(chain as usize).copied().unwrap_or(false)
            {
                continue;
            }
            if let Some(filter) = filter
                && !rule
                    .ancestor_hashes
                    .iter()
                    .all(|&h| filter.might_contain(h))
            {
                continue;
            }
            if rule.tests_selector_first() && !test(&rule.selector, None, context) {
                continue;
            }
            let distance = match &rule.scoped {
                None => UNSCOPED,
                Some(scoped) => {
                    let RuleTree { host, subject } = tree;
                    let scopes = &self.at_scopes;
                    let found = scope_roots.distance(
                        ScopeTree { scopes, host },
                        scoped,
                        subject,
                        context,
                        |root, cx| test(&scoped.selector, Some(root), cx),
                    );
                    match found {
                        Some(distance) => distance,
                        None => continue,
                    }
                }
            };
            if rule
                .container
                .is_none_or(|c| containers.chain_matches(self.container_chain(c)))
            {
                out.push((index, distance));
            }
        }
        // A rule can be under several keys of the element, and in quirks mode
        // two classes that differ only in case look up the same bucket.
        if out.len() > start + 1 {
            let mut found = out.split_off(start);
            found.sort_unstable();
            found.dedup();
            out.append(&mut found);
        }
    }

    /// Evaluates the media conditions for an environment. The result is
    /// indexed by media chain.
    pub(crate) fn evaluate_media(&self, env: &MediaEnvironment) -> Vec<bool> {
        let lists: Vec<bool> = self.media_lists.iter().map(|m| m.matches(env)).collect();
        self.media_chains
            .iter()
            .map(|chain| chain.iter().all(|&i| lists[i as usize]))
            .collect()
    }

    /// The rank of each layer node for the evaluated `@media` conditions
    /// `media` (from [`Stylist::evaluate_media`]): see
    /// [`LayerTree::ranks`]. Index it with [`Rule::layer`].
    pub(crate) fn layer_ranks(&self, media: &[bool]) -> Arc<[u32]> {
        self.layers.ranks(media)
    }

    /// The `@font-face` rules whose `@media` conditions match `env`, in
    /// document order.
    pub fn font_faces(&self, env: &MediaEnvironment) -> Vec<&FontFace> {
        let media = self.evaluate_media(env);
        self.parts
            .iter()
            .flat_map(|part| &part.font_faces)
            .filter(|(_, chain)| {
                chain.is_none_or(|c| media.get(c as usize).copied().unwrap_or(false))
            })
            .map(|(face, _)| face)
            .collect()
    }

    /// True if any rule targets the pseudo-element (also a rule of a
    /// shadow tree).
    pub(crate) fn has_pseudo_rules(&self, kind: PseudoKind) -> bool {
        let target = RuleTarget::Pseudo(kind);
        !self.map(target).is_empty()
            || target
                .index()
                .is_some_and(|i| self.scoped_targets & (1 << i) != 0)
            || self.set_map(RuleSet::Part, target).is_some()
    }

    fn map(&self, target: RuleTarget) -> &RuleMap {
        match target {
            RuleTarget::Element => &self.element_rules,
            RuleTarget::Pseudo(PseudoKind::Before) => &self.before_rules,
            RuleTarget::Pseudo(PseudoKind::After) => &self.after_rules,
            RuleTarget::Pseudo(PseudoKind::Marker) => &self.marker_rules,
            RuleTarget::Pseudo(PseudoKind::Placeholder) => &self.placeholder_rules,
            RuleTarget::Pseudo(PseudoKind::Backdrop) => &self.backdrop_rules,
            RuleTarget::Pseudo(PseudoKind::SpinButton) => &self.field_part_rules[0],
            RuleTarget::Pseudo(PseudoKind::PickerIndicator) => &self.field_part_rules[1],
            RuleTarget::Pseudo(PseudoKind::SwatchWrapper) => &self.field_part_rules[2],
            RuleTarget::Pseudo(PseudoKind::Swatch) => &self.field_part_rules[3],
            RuleTarget::Pseudo(PseudoKind::FileButton) => &self.field_part_rules[4],
            RuleTarget::Pseudo(PseudoKind::DetailsSummary | PseudoKind::DetailsContent) => {
                &self.no_rules
            }
        }
    }

    /// Finds the rules that match `el` (or its pseudo-element), sorted by
    /// the cascade order of normal declarations (origin, layer rank,
    /// specificity, distance to the scoping root, source order). `layer_ranks`
    /// is from
    /// [`Stylist::layer_ranks`]. `filter`, if given, must hold exactly the
    /// ancestors of `el`. `scope_roots` finds the scoping roots of rules in
    /// `@scope`, `containers` evaluates the `@container` chains of
    /// rules whose selector matches. `scratch` is a reusable buffer.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn matching_rules(
        &self,
        el: &DomElement<'_>,
        target: RuleTarget,
        media: &[bool],
        layer_ranks: &[u32],
        filter: Option<&AncestorFilter>,
        author: bool,
        context: &mut MatchingContext,
        scope_roots: &mut ScopeRoots,
        containers: &mut Containers<'_>,
        scratch: &mut Vec<u32>,
        out: &mut Vec<u32>,
    ) {
        scratch.clear();
        self.map(target).candidates(el, self.quirks, scratch);
        if !author {
            // An element outside the document's tree scope (ADR 0036
            // section 5): the document's author rules do not match it.
            scratch.retain(|&i| self.rules[i as usize].origin != CascadeOrigin::Author);
        }
        context.steps += scratch.len() as u64;
        // The distances to the scoping roots of the rules in `@scope`.
        let mut distances: Vec<(u32, u32)> = Vec::new();
        for &index in scratch.iter() {
            let rule = &self.rules[index as usize];
            if let Some(chain) = rule.media
                && !media.get(chain as usize).copied().unwrap_or(false)
            {
                continue;
            }
            if let Some(filter) = filter
                && !rule
                    .ancestor_hashes
                    .iter()
                    .all(|&h| filter.might_contain(h))
            {
                continue;
            }
            if rule.tests_selector_first() && !matches(&rule.selector, el, context) {
                continue;
            }
            if let Some(scoped) = &rule.scoped {
                let tree = ScopeTree {
                    scopes: &self.at_scopes,
                    host: None,
                };
                let found = scope_roots.distance(tree, scoped, el, context, |root, cx| {
                    matches_with_scope(&scoped.selector, el, Some(root), cx)
                });
                let Some(distance) = found else {
                    continue;
                };
                distances.push((index, distance));
            }
            if rule
                .container
                .is_none_or(|c| containers.chain_matches(self.container_chain(c)))
            {
                out.push(index);
            }
        }
        if distances.is_empty() {
            out.sort_unstable_by_key(|&i| self.rules[i as usize].cascade_key(layer_ranks));
        } else {
            distances.sort_unstable();
            out.sort_unstable_by_key(|&i| {
                let distance = distances
                    .binary_search_by_key(&i, |&(rule, _)| rule)
                    .ok()
                    .and_then(|at| distances.get(at))
                    .map_or(UNSCOPED, |&(_, distance)| distance);
                let rule = &self.rules[i as usize];
                let (origin, rank, _) = rule.cascade_key(layer_ranks);
                (origin, rank, rule.order_key(distance))
            });
        }
        // A rule can be under several keys of the element, and in quirks mode
        // two classes that differ only in case look up the same bucket.
        out.dedup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_css::StyleRule;

    #[test]
    fn a_class_of_all_selectors_does_not_hold_all_rules() {
        for quirks in [swb_dom::QuirksMode::NoQuirks, swb_dom::QuirksMode::Quirks] {
            let mut stylist = Stylist::new(quirks);
            let mut css = String::new();
            for i in 0..500 {
                let rules = format!(".Dir.x{i}{{left:{i}px}}p .Dir.x{i}:hover{{top:0}}");
                css.push_str(&rules);
            }
            let base = Url::parse("https://example.com/").expect("url");
            stylist.add_author_sheet(&parse_stylesheet(&css), &base);
            let classes = &stylist.element_rules.classes;
            let largest = classes.values().map(Vec::len).max();
            assert_eq!(largest, Some(SMALL_BUCKET));
            assert_eq!(classes.values().map(Vec::len).sum::<usize>(), 1000);
        }
    }

    /// A stylist that registers the same properties has the registry of the
    /// one before, so that equal styles count as equal.
    #[test]
    fn the_registry_stays_while_it_is_the_same() {
        let last = LastRegistry::default();
        let registry = |css: &str| {
            let mut stylist = Stylist::new(swb_dom::QuirksMode::NoQuirks);
            stylist.share_registry(&last);
            let base = Url::parse("https://example.com/").expect("url");
            stylist.add_author_sheet(&parse_stylesheet(css), &base);
            let media = stylist.evaluate_media(&MediaEnvironment::default());
            stylist.registry(&media)
        };
        let property = "@property --a { syntax: '<length>'; inherits: false; initial-value: 1px }";
        let first = registry(property).expect("registry");
        let screen = format!("p {{ top: 0 }} @media all {{ {property} }}");
        let same = |css: &str| Arc::ptr_eq(&first, &registry(css).expect("registry"));
        assert!(same(&screen));
        assert!(!same(&property.replace("1px", "2px")));
        assert!(registry("p { top: 0 }").is_none());
    }

    /// One rule for each selector of each nested rule and one for the declarations after them.
    #[test]
    fn nested_rules_are_resolved_in_the_stylist() {
        let mut stylist = Stylist::new(swb_dom::QuirksMode::NoQuirks);
        let base = Url::parse("https://example.com/").unwrap();
        let before = stylist.rule_count();
        let css = ".a { .b, .c { top: 0 } & .d { top: 1px } left: 2px }";
        stylist.add_author_sheet(&parse_stylesheet(css), &base);
        // `.a .b`, `.a .c`, `.a .d` and the declarations after the nested rules (`.a` has
        // no declarations of its own and gives no rule).
        assert_eq!(stylist.rule_count() - before, 4);
    }

    /// The resolved selectors of all nested rules have a bound; the stylist keeps what comes
    /// before it and ignores the rest, and logs one warning.
    #[test]
    fn nested_selectors_are_bounded() {
        let mut stylist = Stylist::new(swb_dom::QuirksMode::NoQuirks);
        let base = Url::parse("https://example.com/").unwrap();
        let inner = ".b{top:0}".repeat(100_000);
        let css = format!(".a{{{inner}}} p {{ top: 1px }}");
        stylist.add_author_sheet(&parse_stylesheet(&css), &base);
        assert!(stylist.nested_warned);
        assert!(stylist.nested_components <= MAX_NESTED_COMPONENTS + 4);
        assert!(stylist.rule_count() < 100_000);
        assert!(stylist.rule_count() > 1000);
    }

    #[test]
    fn font_faces_follow_media_and_supports() {
        let mut stylist = Stylist::new(swb_dom::QuirksMode::NoQuirks);
        let css = "@font-face{font-family:A;src:url(a.woff2)}\
                   @media (max-width:100px){@font-face{font-family:B;src:url(b.woff2)}}\
                   @media (min-width:100px){@font-face{font-family:C;src:url(c.woff2)}}\
                   @supports (display:grid){@font-face{font-family:D;src:url(d.woff2)}}\
                   @supports (display:bogus){@font-face{font-family:E;src:url(e.woff2)}}\
                   @font-face{font-family:F}";
        let base = Url::parse("https://example.com/s/x.css").unwrap();
        stylist.add_author_sheet(&parse_stylesheet(css), &base);
        let env = MediaEnvironment {
            viewport_width: 800.0,
            ..MediaEnvironment::default()
        };
        let families: Vec<&str> = stylist
            .font_faces(&env)
            .iter()
            .map(|f| &*f.family)
            .collect();
        assert_eq!(families, ["A", "C", "D"]);
    }

    #[test]
    fn font_faces_are_limited() {
        let mut stylist = Stylist::new(swb_dom::QuirksMode::NoQuirks);
        let css = "@font-face{font-family:A;src:url(a)}".repeat(MAX_FONT_FACES + 5);
        let base = Url::parse("https://example.com/").unwrap();
        stylist.add_author_sheet(&parse_stylesheet(&css), &base);
        assert_eq!(
            stylist.font_faces(&MediaEnvironment::default()).len(),
            MAX_FONT_FACES
        );
    }

    #[test]
    fn ua_sheets_parse_and_are_all_used() {
        let stylist = Stylist::new(swb_dom::QuirksMode::Quirks);
        assert!(stylist.rule_count() > 100);
        // Every UA declaration must be valid: an invalid one would be
        // silently dropped.
        for sheet in [&*UA_SHEET, &*UA_QUIRKS_SHEET, &*HINTS_SHEET] {
            let cx = ParserContext::user_agent();
            let mut rules = Vec::new();
            collect_style_rules(&sheet.rules, &mut rules);
            for rule in rules {
                for d in &rule.declarations {
                    let mut out = Vec::new();
                    assert!(
                        crate::properties::parse_declaration(&d.name, &d.value, &cx, &mut out),
                        "invalid UA declaration `{}` in `{}`",
                        d.name,
                        rule.selectors
                    );
                }
            }
        }
    }

    /// Counts the rule blocks (`{`) in CSS source without comments.
    fn count_blocks(css: &str) -> usize {
        let mut count = 0;
        let mut rest = css;
        while let Some(start) = rest.find("/*") {
            count += rest[..start].matches('{').count();
            rest = rest[start..]
                .find("*/")
                .map_or("", |end| &rest[start + end + 2..]);
        }
        count + rest.matches('{').count()
    }

    #[test]
    fn every_ua_selector_parses() {
        // A selector that the css crate rejects drops its whole rule.
        for (source, sheet) in [
            (UA_CSS, &*UA_SHEET),
            (include_str!("ua-quirks.css"), &*UA_QUIRKS_SHEET),
            (include_str!("hints.css"), &*HINTS_SHEET),
        ] {
            let mut rules = Vec::new();
            collect_style_rules(&sheet.rules, &mut rules);
            assert_eq!(rules.len(), count_blocks(source));
        }
    }

    fn collect_style_rules<'a>(rules: &'a [CssRule], out: &mut Vec<&'a StyleRule>) {
        for rule in rules {
            match rule {
                CssRule::Style(s) => out.push(s),
                CssRule::Media(m) => collect_style_rules(&m.rules, out),
                CssRule::Supports(s) => collect_style_rules(&s.rules, out),
                _ => {}
            }
        }
    }

    #[test]
    fn media_chains() {
        let mut stylist = Stylist::new(swb_dom::QuirksMode::NoQuirks);
        let sheet = parse_stylesheet(
            "@media (min-width: 500px) { a { color: red } @media (max-width: 900px) { b { color: red } } }",
        );
        stylist.add_author_sheet(&sheet, &Url::parse("https://example.com/").expect("url"));
        let narrow = MediaEnvironment {
            viewport_width: 400.0,
            ..MediaEnvironment::default()
        };
        let medium = MediaEnvironment::default();
        let wide = MediaEnvironment {
            viewport_width: 1000.0,
            ..MediaEnvironment::default()
        };
        assert_eq!(stylist.evaluate_media(&narrow), vec![false, false]);
        assert_eq!(stylist.evaluate_media(&medium), vec![true, true]);
        assert_eq!(stylist.evaluate_media(&wide), vec![true, false]);
    }
}
