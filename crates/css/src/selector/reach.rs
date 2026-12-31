//! Which elements a change of an element state or of the DOM can restyle
//! (ADR 0041 section 1, ADR 0042 section 1): for each simple selector whose
//! result can change, the position of the elements whose match can change
//! relative to the element E where the change happened, and the keys that E
//! and those elements must have.
//!
//! Derived from Selectors 4: the combinators
//! (<https://www.w3.org/TR/selectors-4/#combinators>), the logical
//! combinations (<https://www.w3.org/TR/selectors-4/#logical-combination>),
//! attribute selectors (§6), the structural pseudo-classes (§14) and
//! `:has()` (<https://www.w3.org/TR/selectors-4/#relational>); from CSS
//! Scoping 1 for `:host()`, `:host-context()` and `::slotted()`, and CSS
//! Shadow Parts 1 for `::part()`. The result may name more elements than a
//! change can affect, never fewer.

use bitflags::bitflags;
use smallvec::SmallVec;

use super::matching::split_compound;
use super::{
    BucketKey, BucketKeys as Keys, Combinator, Component, ElementState, PseudoClass, Selector,
    SelectorList, ShadowPseudo, compound_attribute_key,
};

bitflags! {
    /// Where the elements are whose match can change when something
    /// changes on an element E. A dependency has exactly one flag.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct StateReach: u16 {
        /// E itself (and its pseudo-elements).
        const SELF = 1 << 0;
        /// E's element children, in the DOM and in the flat tree.
        const CHILDREN = 1 << 1;
        /// E's descendants in the flat tree.
        const DESCENDANTS = 1 << 2;
        /// E's following sibling elements.
        const FOLLOWING_SIBLINGS = 1 << 3;
        /// The flat descendants of E's following siblings.
        const FOLLOWING_SIBLING_DESCENDANTS = 1 << 4;
        /// `:has()` anchors: E's proper ancestors.
        const HAS_ANCESTORS = 1 << 5;
        /// `:has()` anchors: E's preceding siblings.
        const HAS_PRECEDING_SIBLINGS = 1 << 6;
        /// `:has()` anchors: the preceding siblings of E and of its
        /// ancestors.
        const HAS_PRECEDING_SIBLINGS_OF_ANCESTORS = 1 << 7;
        /// A shape that the analysis does not handle: any element.
        const EVERYTHING = 1 << 8;
        /// All element children of E's parent, E among them (`:nth-child(n
        /// of S)`: the index of each depends on all).
        const SIBLINGS = 1 << 9;
        /// The flat descendants of the elements of `SIBLINGS`.
        const SIBLING_DESCENDANTS = 1 << 10;
    }
}

/// What a simple selector depends on (ADR 0042 section 1, the table).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DependencyKey<'a> {
    /// A state flag (a state pseudo-class).
    State(ElementState),
    /// A class name, as written.
    Class(&'a str),
    /// An ID, as written.
    Id(&'a str),
    /// An attribute, by local name as written and in ASCII lowercase (HTML
    /// elements match the lowercase name). `:link`, `:any-link` and
    /// `:visited` depend on `href`, `:lang()` on `lang`, `:dir()` on `dir`.
    Attr {
        /// The name as written.
        name: &'a str,
        /// The lowercase name.
        lower: &'a str,
    },
    /// `:empty`: E is the element whose children changed.
    Empty,
    /// The structural pseudo-classes: E is an element child of the parent
    /// whose children changed.
    Structural,
    /// Any compound: E was inserted or removed.
    Presence,
}

/// The `:has()` anchors of a dependency: the elements found from E by
/// `kind` (one of the `HAS_*` flags) that have one of `keys` (any element
/// if empty) are the starting points of the dependency's reach. For the
/// tests only: production code reads [`DependencyView`].
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Anchor<'a> {
    /// One `HAS_*` flag.
    kind: StateReach,
    /// The keys of the compound that holds `:has()`.
    keys: Vec<BucketKey<'a>>,
}

/// One dependency of a selector: a change of `key` on an element E that has
/// one of `element_keys` (any element if empty) can change the match of
/// the elements at `reach` from E (or, with an anchor, from each anchor)
/// that have one of `subject_keys`. For the tests only: production code reads
/// [`DependencyView`].
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Dependency<'a> {
    /// What changed.
    key: DependencyKey<'a>,
    /// One flag: a position flag or [`StateReach::EVERYTHING`].
    reach: StateReach,
    /// The `:has()` anchors between E and the reach, if any.
    anchor: Option<Anchor<'a>>,
    /// E has one of these keys; empty means any element.
    element_keys: Vec<BucketKey<'a>>,
    /// The keys of the selector's subject (empty for any element).
    subject_keys: Vec<BucketKey<'a>>,
}

/// A dependency as [`Selector::for_each_dependency`] lends it: the keys
/// are borrowed.
#[derive(Clone, Copy, Debug)]
pub struct DependencyView<'s, 'a> {
    /// What changed.
    pub key: DependencyKey<'a>,
    /// One flag: a position flag or [`StateReach::EVERYTHING`].
    pub reach: StateReach,
    /// The `:has()` anchors: their kind (one `HAS_*` flag) and keys.
    pub anchor: Option<(StateReach, &'s [BucketKey<'a>])>,
    /// E has one of these keys; empty means any element.
    pub element_keys: &'s [BucketKey<'a>],
}

/// An occurrence: the dependency, its reach (relative to the subject of the
/// components it was found in), the keys of E and the anchor (kind and
/// keys).
#[derive(Clone, Debug)]
struct Occurrence<'a> {
    key: DependencyKey<'a>,
    reach: StateReach,
    keys: Keys<'a>,
    anchor: Option<(StateReach, Keys<'a>)>,
}

/// The reaches that start at E: those of combinator positions (the first
/// five flags) and those of `:nth-child(n of S)`.
const POSITIONS: StateReach = StateReach::SELF
    .union(StateReach::CHILDREN)
    .union(StateReach::DESCENDANTS)
    .union(StateReach::FOLLOWING_SIBLINGS)
    .union(StateReach::FOLLOWING_SIBLING_DESCENDANTS)
    .union(StateReach::SIBLINGS)
    .union(StateReach::SIBLING_DESCENDANTS);

impl Selector {
    /// All dependencies of the selector (ADR 0042 section 1), one per
    /// dependency, reach, anchor and keys, without duplicates. For the
    /// tests.
    #[cfg(test)]
    fn dependencies(&self) -> Vec<Dependency<'_>> {
        let mut out: Vec<Dependency<'_>> = Vec::new();
        let subject_keys = self.subject_keys().to_vec();
        self.for_each_dependency(|d| {
            let dependency = Dependency {
                key: d.key,
                reach: d.reach,
                anchor: d.anchor.map(|(kind, keys)| Anchor {
                    kind,
                    keys: keys.to_vec(),
                }),
                element_keys: d.element_keys.to_vec(),
                subject_keys: subject_keys.clone(),
            };
            if !out.contains(&dependency) {
                out.push(dependency);
            }
        });
        out
    }

    /// Calls `f` with each dependency of the selector (the subject's keys are
    /// [`Selector::subject_keys`]); the same one can come more than once.
    /// Without the allocations of [`Selector::dependencies`], for indexes of
    /// many selectors.
    pub fn for_each_dependency<'a>(&'a self, mut f: impl FnMut(DependencyView<'_, 'a>)) {
        let mut found = Vec::new();
        match self.shadow.as_deref() {
            None => occurrences(&self.components, &mut found),
            Some(ShadowPseudo::Slotted(argument)) => {
                occurrences(argument, &mut found);
                // The other compounds match the slot (or a slot that it is
                // assigned to, further up the flat tree) and its tree.
                let mut outer = Vec::new();
                occurrences(&self.components, &mut outer);
                found.extend(
                    outer
                        .into_iter()
                        .map(|o| compose(o, StateReach::DESCENDANTS)),
                );
            }
            Some(ShadowPseudo::Part { after, .. }) => {
                occurrences(after, &mut found);
                // The other compounds match the host of the part's tree.
                let mut outer = Vec::new();
                occurrences(&self.components, &mut outer);
                found.extend(
                    outer
                        .into_iter()
                        .map(|o| compose(o, StateReach::DESCENDANTS)),
                );
            }
        }
        for occurrence in &found {
            for flag in occurrence.reach.iter() {
                // An inserted or removed element restyles its own subtree
                // anyway: only the presence dependencies that reach outside
                // it count. Those at all siblings come from an
                // `:nth-child(n of S)` whose element has the same parent as
                // the inserted or removed element: its structural dependency
                // covers them.
                if occurrence.key == DependencyKey::Presence
                    && occurrence.anchor.is_none()
                    && !matches!(
                        flag,
                        StateReach::FOLLOWING_SIBLINGS
                            | StateReach::FOLLOWING_SIBLING_DESCENDANTS
                            | StateReach::EVERYTHING
                    )
                {
                    continue;
                }
                f(DependencyView {
                    key: occurrence.key,
                    reach: flag,
                    anchor: occurrence
                        .anchor
                        .as_ref()
                        .map(|(kind, keys)| (*kind, &keys[..])),
                    element_keys: &occurrence.keys,
                });
            }
        }
    }
}

/// True for the combinators that move to a parent.
fn is_down(combinator: Combinator) -> bool {
    matches!(combinator, Combinator::Descendant | Combinator::Child)
}

/// The reach of a compound from the subject: `combinators` are those to
/// its right, the nearest last.
fn position(combinators: &[Combinator]) -> StateReach {
    let Some((&nearest, rest)) = combinators.split_last() else {
        return StateReach::SELF;
    };
    let later_down = rest.iter().any(|&c| is_down(c));
    match (is_down(nearest), later_down) {
        // Sibling steps after a step down stay below E.
        (true, false) if nearest == Combinator::Child => StateReach::CHILDREN,
        (true, _) => StateReach::DESCENDANTS,
        (false, false) => StateReach::FOLLOWING_SIBLINGS,
        (false, true) => StateReach::FOLLOWING_SIBLING_DESCENDANTS,
    }
}

/// The reach of `first` (from E to an element Y) followed by `second`
/// (from Y to the subject X), for one flag each.
fn then_one(first: StateReach, second: StateReach) -> StateReach {
    use StateReach as R;
    if first == R::EVERYTHING || second == R::EVERYTHING {
        return R::EVERYTHING;
    }
    if first == R::SELF {
        return second;
    }
    if second == R::SELF {
        return first;
    }
    if !POSITIONS.contains(first) || !POSITIONS.contains(second) {
        return R::EVERYTHING;
    }
    match first {
        // Siblings of a child are children; everything else below a child
        // is below E.
        R::CHILDREN if second == R::FOLLOWING_SIBLINGS || second == R::SIBLINGS => R::CHILDREN,
        R::CHILDREN | R::DESCENDANTS => R::DESCENDANTS,
        R::FOLLOWING_SIBLINGS if second == R::FOLLOWING_SIBLINGS => R::FOLLOWING_SIBLINGS,
        R::FOLLOWING_SIBLINGS if second == R::SIBLINGS => R::SIBLINGS,
        R::FOLLOWING_SIBLINGS if second == R::SIBLING_DESCENDANTS => R::SIBLING_DESCENDANTS,
        R::FOLLOWING_SIBLINGS | R::FOLLOWING_SIBLING_DESCENDANTS => {
            R::FOLLOWING_SIBLING_DESCENDANTS
        }
        R::SIBLINGS if second == R::FOLLOWING_SIBLINGS || second == R::SIBLINGS => R::SIBLINGS,
        _ => R::SIBLING_DESCENDANTS,
    }
}

/// [`then_one`] for every pair of flags.
fn then(first: StateReach, second: StateReach) -> StateReach {
    let mut out = StateReach::empty();
    for a in first.iter() {
        for b in second.iter() {
            out |= then_one(a, b);
        }
    }
    out
}

/// `occurrence` followed by the reach `second`: an anchored occurrence
/// keeps its anchor and composes the reach after it.
fn compose(occurrence: Occurrence<'_>, second: StateReach) -> Occurrence<'_> {
    Occurrence {
        reach: then(occurrence.reach, second),
        ..occurrence
    }
}

/// The most keys of a compound: more of them say as little as none.
const MAX_KEYS: usize = 32;

/// The keys that an element matching `compound` has one of (empty: any):
/// the first ID, else the longest class name (a page can put a short one like
/// `dir` on every element, `.dir.x1` and `.dir.x2`; the element has all the
/// classes, so each of them is a key), else the type; else, for an `:is()` or
/// `:where()` whose arguments all have keys ([`Selector::subject_keys`]),
/// those keys; else the name of the first attribute selector (ADR 0042, the
/// amendment of M20 step 7b; ADR 0197). The depth of the recursion is that of
/// the selector, which the parser bounds.
pub(super) fn compound_keys(compound: &[Component]) -> Keys<'_> {
    let mut class: Option<&str> = None;
    let mut local_name = None;
    for component in compound {
        match component {
            Component::Id(id) => return smallvec::smallvec![BucketKey::Id(id)],
            Component::Class(c) if class.is_none_or(|k| k.len() < c.len()) => class = Some(c),
            Component::LocalName(name) if local_name.is_none() => {
                local_name = Some(BucketKey::LocalName {
                    name: &name.name,
                    lower_name: name.lower(),
                });
            }
            _ => {}
        }
    }
    if let Some(class) = class {
        return smallvec::smallvec![BucketKey::Class(class)];
    }
    if let Some(key) = local_name {
        return smallvec::smallvec![key];
    }
    for component in compound {
        if let Component::PseudoClass(PseudoClass::Is(list) | PseudoClass::Where(list)) = component
        {
            let keys = keys_of_list(list);
            if !keys.is_empty() {
                return keys;
            }
        }
    }
    compound_attribute_key(compound).into_iter().collect()
}

/// The subject keys of all selectors of `list` together; empty if one of
/// them has none, or for more than [`MAX_KEYS`].
fn keys_of_list(list: &SelectorList) -> Keys<'_> {
    let mut all = Keys::new();
    for selector in list {
        let keys = selector.subject_keys();
        if keys.is_empty() || all.len() + keys.len() > MAX_KEYS {
            return Keys::new();
        }
        for key in keys {
            if !all.contains(&key) {
                all.push(key);
            }
        }
    }
    all
}

/// Appends the occurrences in the right-to-left `components`, with reaches
/// relative to their subject.
fn occurrences<'a>(components: &'a [Component], out: &mut Vec<Occurrence<'a>>) {
    let (mut compound, mut rest) = split_compound(components);
    let mut combinators: Vec<Combinator> = Vec::new();
    loop {
        let here = position(&combinators);
        let keys: Keys<'a> = compound_keys(compound);
        // An element inserted or removed above the element Y of the next
        // compound brings or takes Y with it: Y's own dependency covers it.
        if !combinators.last().is_some_and(|&c| is_down(c)) {
            plain(out, DependencyKey::Presence, here, keys.clone());
        }
        // An element inserted or removed between this compound's element
        // and the next sibling changes `+`, whatever it matches.
        if combinators.last() == Some(&Combinator::NextSibling) {
            plain(out, DependencyKey::Presence, here, no_keys());
        }
        for component in compound {
            match component {
                // The changed name is the key of the index: E has it (or
                // had it); the index does not look at the element keys.
                Component::Class(c) => plain(out, DependencyKey::Class(c), here, keys.clone()),
                Component::Id(id) => plain(out, DependencyKey::Id(id), here, keys.clone()),
                Component::Attribute(a) => plain(
                    out,
                    DependencyKey::Attr {
                        name: &a.name.name,
                        lower: a.name.lower(),
                    },
                    here,
                    keys.clone(),
                ),
                Component::PseudoClass(pc) => pseudo_class(pc, here, &keys, out),
                _ => {}
            }
        }
        match rest.split_first() {
            Some((Component::Combinator(c), after)) => {
                combinators.push(*c);
                (compound, rest) = split_compound(after);
            }
            _ => break,
        }
    }
}

/// No keys: any element.
fn no_keys<'a>() -> Keys<'a> {
    SmallVec::new()
}

/// Appends an occurrence without an anchor.
fn plain<'a>(
    out: &mut Vec<Occurrence<'a>>,
    key: DependencyKey<'a>,
    reach: StateReach,
    keys: Keys<'a>,
) {
    out.push(Occurrence {
        key,
        reach,
        keys,
        anchor: None,
    });
}

/// The attribute key of a pseudo-class that reads an attribute.
fn attribute_key(name: &'static str) -> DependencyKey<'static> {
    DependencyKey::Attr { name, lower: name }
}

/// The occurrences of one pseudo-class of a compound at position `here`
/// whose element has `keys`.
fn pseudo_class<'a>(
    pc: &'a PseudoClass,
    here: StateReach,
    keys: &Keys<'a>,
    out: &mut Vec<Occurrence<'a>>,
) {
    // The nearest `lang` or `dir` of an ancestor-or-self decides: E is the
    // element or one of its ancestors.
    let inherited = then(StateReach::SELF | StateReach::DESCENDANTS, here);
    match pc {
        // A change of the custom states restyles the document, as a change of
        // `:defined` does.
        PseudoClass::CustomState(_) => {
            plain(
                out,
                DependencyKey::State(ElementState::DEFINED),
                here,
                keys.clone(),
            );
        }
        PseudoClass::State(s) => plain(out, DependencyKey::State(*s), here, keys.clone()),
        PseudoClass::Link | PseudoClass::Visited | PseudoClass::AnyLink => {
            plain(out, attribute_key("href"), here, keys.clone());
        }
        PseudoClass::Lang(_) => plain(out, attribute_key("lang"), inherited, no_keys()),
        PseudoClass::Dir(_) => plain(out, attribute_key("dir"), inherited, no_keys()),
        PseudoClass::Empty => plain(out, DependencyKey::Empty, here, keys.clone()),
        PseudoClass::FirstChild
        | PseudoClass::LastChild
        | PseudoClass::OnlyChild
        | PseudoClass::FirstOfType
        | PseudoClass::LastOfType
        | PseudoClass::OnlyOfType
        | PseudoClass::NthOfType(_)
        | PseudoClass::NthLastOfType(_) => {
            plain(out, DependencyKey::Structural, here, keys.clone());
        }
        PseudoClass::NthChild(nth) | PseudoClass::NthLastChild(nth) => {
            plain(out, DependencyKey::Structural, here, keys.clone());
            // An element that starts or stops to match S changes the index
            // of its siblings in both directions.
            for selector in nth.of.iter().flatten() {
                let mut inner = Vec::new();
                occurrences(&selector.components, &mut inner);
                out.extend(
                    inner
                        .into_iter()
                        .map(|o| compose(compose(o, StateReach::SIBLINGS), here)),
                );
            }
        }
        PseudoClass::Is(list) | PseudoClass::Where(list) | PseudoClass::Not(list) => {
            for selector in list {
                argument(selector, here, keys, out);
            }
        }
        PseudoClass::Host(Some(selector)) => argument(selector, here, keys, out),
        PseudoClass::HostContext(selector) => {
            // E is the host or one of its flat ancestors.
            let mut inner = Vec::new();
            occurrences(&selector.components, &mut inner);
            for o in inner {
                let reach = if o.reach == StateReach::SELF && o.anchor.is_none() {
                    then(StateReach::SELF | StateReach::DESCENDANTS, here)
                } else {
                    StateReach::EVERYTHING
                };
                out.push(Occurrence {
                    key: o.key,
                    reach,
                    keys: o.keys,
                    anchor: None,
                });
            }
        }
        PseudoClass::Has(relatives) => {
            for relative in relatives {
                has(
                    relative.combinator,
                    &relative.selector.components,
                    here,
                    keys,
                    out,
                );
            }
        }
        PseudoClass::Root | PseudoClass::Scope | PseudoClass::Host(None) => {}
    }
}

/// The occurrences of an argument selector, whose subject matches the
/// compound's element: at the argument's subject, E (or the anchor of a
/// `:has()` there) is that element, so the compound's keys apply too.
fn argument<'a>(
    selector: &'a Selector,
    here: StateReach,
    keys: &Keys<'a>,
    out: &mut Vec<Occurrence<'a>>,
) {
    let mut inner = Vec::new();
    occurrences(&selector.components, &mut inner);
    for o in inner {
        let mut o = o;
        if o.reach == StateReach::SELF {
            let at_subject = match &mut o.anchor {
                Some((_, anchor_keys)) => anchor_keys,
                None => &mut o.keys,
            };
            if at_subject.is_empty() {
                at_subject.clone_from(keys);
            }
        }
        out.push(compose(o, here));
    }
}

/// The occurrences inside `:has(leading components)` of a compound at
/// position `here` with keys `keys` (ADR 0042 section 1, "`:has()`,
/// revised"). Each chain element is below the anchor (a down step first) or
/// below or at a following sibling of it (a sibling step first), whatever
/// compound of the relative selector it matches; so a dependency directly
/// in a compound has anchors among E's ancestors or among the preceding
/// siblings of E's inclusive ancestors. A dependency inside an argument at
/// another position (`:has(:is(.e .y))`) can also be on the anchor or above
/// it: [`anchors_from`] gives those anchors.
fn has<'a>(
    leading: Combinator,
    components: &'a [Component],
    here: StateReach,
    keys: &Keys<'a>,
    out: &mut Vec<Occurrence<'a>>,
) {
    let all_siblings = !is_down(leading)
        && !components
            .iter()
            .any(|c| matches!(c, Component::Combinator(c) if is_down(*c)));
    // An element inserted or removed next to a chain element changes a
    // `+` step, whatever it matches.
    let adjacent = leading == Combinator::NextSibling
        || components
            .iter()
            .any(|c| matches!(c, Component::Combinator(Combinator::NextSibling)));
    if adjacent {
        out.push(Occurrence {
            key: DependencyKey::Presence,
            reach: here,
            keys: no_keys(),
            anchor: Some((
                if is_down(leading) {
                    StateReach::HAS_ANCESTORS
                } else {
                    StateReach::HAS_PRECEDING_SIBLINGS_OF_ANCESTORS
                },
                keys.clone(),
            )),
        });
    }
    let (mut compound, mut rest) = split_compound(components);
    let mut subject = true;
    // The combinator to the right of the compound.
    let mut right = None;
    loop {
        let mut inner = Vec::new();
        occurrences(compound, &mut inner);
        // As in `occurrences`: the next compound's element comes with this
        // one.
        if right.is_some_and(is_down) {
            inner.retain(|o| o.key != DependencyKey::Presence || o.reach != StateReach::SELF);
        }
        let kind = if is_down(leading) {
            StateReach::HAS_ANCESTORS
        } else if subject && all_siblings {
            StateReach::HAS_PRECEDING_SIBLINGS
        } else {
            StateReach::HAS_PRECEDING_SIBLINGS_OF_ANCESTORS
        };
        for o in inner {
            if o.anchor.is_some() {
                out.push(Occurrence {
                    key: o.key,
                    reach: StateReach::EVERYTHING,
                    keys: o.keys,
                    anchor: None,
                });
                continue;
            }
            let kind = if o.reach == StateReach::SELF {
                kind
            } else {
                let reach = then(anchors_from(o.reach, is_down(leading)), here);
                if !reach.is_empty() {
                    plain(out, o.key, reach, o.keys.clone());
                }
                if is_down(leading) {
                    StateReach::HAS_ANCESTORS
                } else {
                    StateReach::HAS_PRECEDING_SIBLINGS_OF_ANCESTORS
                }
            };
            out.push(Occurrence {
                key: o.key,
                reach: here,
                keys: o.keys,
                anchor: Some((kind, keys.clone())),
            });
        }
        subject = false;
        match rest.split_first() {
            Some((Component::Combinator(c), after)) => {
                right = Some(*c);
                (compound, rest) = split_compound(after);
            }
            _ => break,
        }
    }
}

/// The anchors of a `:has()` that are not among E's ancestors (or, for a
/// sibling step first, among the preceding siblings of E and of its
/// ancestors), relative to E, when the element Y of the chain is at `reach`
/// from E. With a step down first (`down`), the anchor is a proper ancestor
/// of Y; else it is a preceding sibling of Y or of an ancestor of Y.
fn anchors_from(reach: StateReach, down: bool) -> StateReach {
    use StateReach as R;
    let mut out = R::empty();
    for flag in reach.iter() {
        out |= match (flag, down) {
            (R::CHILDREN, true) => R::SELF,
            (R::DESCENDANTS, true) => R::SELF | R::DESCENDANTS,
            (R::FOLLOWING_SIBLING_DESCENDANTS, true) => {
                R::FOLLOWING_SIBLINGS | R::FOLLOWING_SIBLING_DESCENDANTS
            }
            (R::SIBLING_DESCENDANTS, _) => R::SIBLINGS | R::SIBLING_DESCENDANTS,
            // The parent of a sibling of E is E's parent.
            (R::SELF, _) | (R::FOLLOWING_SIBLINGS | R::SIBLINGS, true) => R::empty(),
            // A sibling step first.
            (R::CHILDREN | R::DESCENDANTS | R::SIBLINGS, false) => flag,
            (R::FOLLOWING_SIBLINGS, false) => R::SELF | R::FOLLOWING_SIBLINGS,
            (R::FOLLOWING_SIBLING_DESCENDANTS, false) => {
                R::SELF | R::FOLLOWING_SIBLINGS | R::FOLLOWING_SIBLING_DESCENDANTS
            }
            _ => R::EVERYTHING,
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selector::SelectorList;

    type R = StateReach;

    fn key(k: &BucketKey<'_>) -> String {
        match k {
            BucketKey::Id(id) => format!("#{id}"),
            BucketKey::Class(c) => format!(".{c}"),
            BucketKey::LocalName { lower_name, .. } => (*lower_name).to_owned(),
            BucketKey::Attribute { name, .. } => format!("[{name}]"),
            BucketKey::Universal => "*".to_owned(),
        }
    }

    /// The keys of a subject: `*` for none, more than one with commas.
    fn subject(keys: &[BucketKey<'_>]) -> String {
        if keys.is_empty() {
            return "*".to_owned();
        }
        keys.iter().map(key).collect::<Vec<_>>().join(",")
    }

    /// The dependencies of the first selector of `css` on `on`, as (reach,
    /// element keys, subject keys) with keys written as `#id`, `.class`,
    /// `name` or `*`; an anchored dependency's reach is written as the
    /// anchor kind for a reach of the anchor itself, else as its reach
    /// after the anchor (see `anchored`).
    fn deps_on(css: &str, on: DependencyKey<'_>) -> Vec<(R, Vec<String>, String)> {
        let list = SelectorList::parse_str(css).expect("valid selector");
        let selector = &list.selectors()[0];
        selector
            .dependencies()
            .iter()
            .filter(|d| d.key == on)
            .map(|d| {
                let reach = match &d.anchor {
                    Some(a) if d.reach == R::SELF => a.kind,
                    _ => d.reach,
                };
                (
                    reach,
                    d.element_keys.iter().map(key).collect(),
                    subject(&d.subject_keys),
                )
            })
            .collect()
    }

    fn deps(css: &str) -> Vec<(R, Vec<String>, String)> {
        deps_on(css, DependencyKey::State(ElementState::HOVER))
    }

    /// The anchored dependencies on `on`: (anchor kind, anchor keys, reach
    /// after the anchors, subject key).
    fn anchored(css: &str, on: DependencyKey<'_>) -> Vec<(R, Vec<String>, R, String)> {
        let list = SelectorList::parse_str(css).expect("valid selector");
        list.selectors()[0]
            .dependencies()
            .iter()
            .filter(|d| d.key == on)
            .filter_map(|d| {
                let a = d.anchor.as_ref()?;
                Some((
                    a.kind,
                    a.keys.iter().map(key).collect(),
                    d.reach,
                    subject(&d.subject_keys),
                ))
            })
            .collect()
    }

    fn one(reach: R, keys: &[&str], subject: &str) -> Vec<(R, Vec<String>, String)> {
        vec![(
            reach,
            keys.iter().map(|k| (*k).to_owned()).collect(),
            subject.to_owned(),
        )]
    }

    #[test]
    fn positions_of_the_combinators() {
        assert_eq!(deps("a.x:hover"), one(R::SELF, &[".x"], ".x"));
        assert_eq!(deps(":hover"), one(R::SELF, &[], "*"));
        assert_eq!(deps(".a:hover > .b"), one(R::CHILDREN, &[".a"], ".b"));
        assert_eq!(deps(".a:hover .b"), one(R::DESCENDANTS, &[".a"], ".b"));
        assert_eq!(
            deps(".a:hover > .b > .c"),
            one(R::DESCENDANTS, &[".a"], ".c")
        );
        assert_eq!(deps(".a:hover > .b ~ .c"), one(R::CHILDREN, &[".a"], ".c"));
        assert_eq!(deps(".a:hover .b + .c"), one(R::DESCENDANTS, &[".a"], ".c"));
        assert_eq!(
            deps("#a:hover + .b"),
            one(R::FOLLOWING_SIBLINGS, &["#a"], ".b")
        );
        assert_eq!(
            deps(".a:hover ~ .b + .c"),
            one(R::FOLLOWING_SIBLINGS, &[".a"], ".c")
        );
        assert_eq!(
            deps(".a:hover ~ .b .c"),
            one(R::FOLLOWING_SIBLING_DESCENDANTS, &[".a"], ".c")
        );
        assert_eq!(
            deps(".a:hover ~ .b > .c ~ .d"),
            one(R::FOLLOWING_SIBLING_DESCENDANTS, &[".a"], ".d")
        );
        assert_eq!(deps("li:hover::before"), one(R::SELF, &["li"], "li"));
        assert_eq!(deps(".a:focus .b"), vec![]);
    }

    #[test]
    fn nested_arguments_compose() {
        assert_eq!(deps(".a:is(:hover)"), one(R::SELF, &[".a"], ".a"));
        assert_eq!(deps(".a:not(.b:hover)"), one(R::SELF, &[".b"], ".a"));
        assert_eq!(
            deps(".x:where(:not(:hover)) .y"),
            one(R::DESCENDANTS, &[".x"], ".y")
        );
        // Inside the argument: E is an ancestor of the argument's subject.
        assert_eq!(
            deps(".x:is(.a:hover .b)"),
            one(R::DESCENDANTS, &[".a"], ".x")
        );
        // Siblings, then children: the children of following siblings.
        assert_eq!(
            deps(":is(.a:hover ~ .b) > .c"),
            one(R::FOLLOWING_SIBLING_DESCENDANTS, &[".a"], ".c")
        );
        // Children, then siblings: still children.
        assert_eq!(
            deps(":is(.a:hover > .b) ~ .c"),
            one(R::CHILDREN, &[".a"], ".c")
        );
        // Two levels deep.
        assert_eq!(
            deps(":is(:where(.a:hover + .b) + .c)"),
            one(R::FOLLOWING_SIBLINGS, &[".a"], ".c")
        );
        // The keys of the arguments of `:is()`.
        assert_eq!(
            deps(":is(.l1, .l2):hover .c"),
            one(R::DESCENDANTS, &[".l1", ".l2"], ".c")
        );
        assert_eq!(
            deps(":is(.l1, div):hover"),
            one(R::SELF, &[".l1", "div"], ".l1,div")
        );
        assert_eq!(deps(":is(.l1, *):hover"), one(R::SELF, &[], "*"));
    }

    #[test]
    fn has_shapes() {
        assert_eq!(deps(".a:has(:hover)"), one(R::HAS_ANCESTORS, &[], ".a"));
        assert_eq!(
            deps(".a:has(> .b:hover)"),
            one(R::HAS_ANCESTORS, &[".b"], ".a")
        );
        assert_eq!(
            deps(".a:has(.c ~ .b:hover)"),
            one(R::HAS_ANCESTORS, &[".b"], ".a")
        );
        assert_eq!(
            deps(".a:has(+ .b:hover)"),
            one(R::HAS_PRECEDING_SIBLINGS, &[".b"], ".a")
        );
        assert_eq!(
            deps(".a:has(~ .c .b:hover)"),
            one(R::HAS_PRECEDING_SIBLINGS_OF_ANCESTORS, &[".b"], ".a")
        );
        assert_eq!(
            deps(":is(.a:has(:hover))"),
            one(R::HAS_ANCESTORS, &[], ".a")
        );
        // The keys of the compound are those of an anchor in an argument.
        assert_eq!(
            anchored(
                ".a:not(.c .b:has(:hover)):is(:focus, :has(:hover)) .d",
                DependencyKey::State(ElementState::HOVER)
            ),
            vec![
                (
                    R::HAS_ANCESTORS,
                    vec![".b".to_owned()],
                    R::DESCENDANTS,
                    ".d".to_owned()
                ),
                (
                    R::HAS_ANCESTORS,
                    vec![".a".to_owned()],
                    R::DESCENDANTS,
                    ".d".to_owned()
                ),
            ]
        );
        // The anchor above the argument's subject has other keys.
        assert_eq!(
            anchored(
                ".a:is(:has(:hover) .b)",
                DependencyKey::State(ElementState::HOVER)
            ),
            vec![(R::HAS_ANCESTORS, vec![], R::DESCENDANTS, ".a".to_owned())]
        );
        // ADR 0042: a dependency in any compound of the relative selector
        // has its anchors among E's ancestors (a down step first)...
        assert_eq!(
            deps(".a:has(.c:hover .b)"),
            one(R::HAS_ANCESTORS, &[".c"], ".a")
        );
        // ...or among the preceding siblings of E's inclusive ancestors (a
        // sibling step first, not at the subject or not only siblings).
        assert_eq!(
            deps(".a:has(+ .c:hover + .b)"),
            one(R::HAS_PRECEDING_SIBLINGS_OF_ANCESTORS, &[".c"], ".a")
        );
        // `:has()` in a compound that is not the subject: the anchors with
        // the anchor key start the compound's position.
        assert_eq!(
            anchored(
                ".a:has(:hover) .d",
                DependencyKey::State(ElementState::HOVER)
            ),
            vec![(
                R::HAS_ANCESTORS,
                vec![".a".to_owned()],
                R::DESCENDANTS,
                ".d".to_owned()
            )]
        );
        assert_eq!(
            anchored(
                ".a:has(:hover) > .d",
                DependencyKey::State(ElementState::HOVER)
            ),
            vec![(
                R::HAS_ANCESTORS,
                vec![".a".to_owned()],
                R::CHILDREN,
                ".d".to_owned()
            )]
        );
        assert_eq!(
            anchored(
                ".a:has(+ .b:hover) ~ .d",
                DependencyKey::State(ElementState::HOVER)
            ),
            vec![(
                R::HAS_PRECEDING_SIBLINGS,
                vec![".a".to_owned()],
                R::FOLLOWING_SIBLINGS,
                ".d".to_owned()
            )]
        );
    }

    /// The reaches of the hover dependencies of `css`: those without an
    /// anchor (together) and the anchor kinds.
    fn hover_reaches(css: &str) -> (R, R) {
        let list = SelectorList::parse_str(css).expect("valid selector");
        let (mut plain, mut kinds) = (R::empty(), R::empty());
        for d in list.selectors()[0].dependencies() {
            if d.key == DependencyKey::State(ElementState::HOVER) {
                match d.anchor {
                    Some(a) => kinds |= a.kind,
                    None => plain |= d.reach,
                }
            }
        }
        (plain, kinds)
    }

    /// A dependency inside an argument with a combinator can be on the
    /// anchor, above it or beside it.
    #[test]
    fn has_with_a_position_inside_an_argument() {
        let all = R::SELF | R::DESCENDANTS;
        for (css, plain) in [
            (".a:has(:is(.c:hover .b))", all),
            (".a:has(:not(.c:hover *))", all),
            (".a:has(:is(.c:hover > .b))", R::SELF),
            (".a:has(:is(.c:hover + .b))", R::empty()),
            (
                ".a:has(:is(.c:hover ~ .d .b))",
                R::FOLLOWING_SIBLINGS | R::FOLLOWING_SIBLING_DESCENDANTS,
            ),
            (".a:has(:nth-child(2 of .c:hover))", R::empty()),
            (".a:has(:is(.c:hover > .b)) .z", R::DESCENDANTS),
        ] {
            assert_eq!(hover_reaches(css), (plain, R::HAS_ANCESTORS), "{css}");
        }
        for (css, plain) in [
            (".a:has(+ :is(.c:hover .b))", R::DESCENDANTS),
            (".a:has(+ :is(.c:hover > .b))", R::CHILDREN),
            (
                ".a:has(~ :is(.c:hover + .b))",
                R::SELF | R::FOLLOWING_SIBLINGS,
            ),
            (
                ".a:has(~ .z :is(.c:hover ~ .d .b))",
                all.difference(R::DESCENDANTS)
                    | R::FOLLOWING_SIBLINGS
                    | R::FOLLOWING_SIBLING_DESCENDANTS,
            ),
            (".a:has(+ :nth-child(2 of .c:hover))", R::SIBLINGS),
        ] {
            assert_eq!(
                hover_reaches(css),
                (plain, R::HAS_PRECEDING_SIBLINGS_OF_ANCESTORS),
                "{css}"
            );
        }
    }

    #[test]
    fn nth_child_of_a_state_reaches_all_siblings() {
        assert_eq!(
            deps("li:nth-child(2 of .x:hover)"),
            one(R::SIBLINGS, &[".x"], "li")
        );
        assert_eq!(deps("li:nth-child(2 of .x)"), vec![]);
        assert_eq!(
            deps(".x:nth-last-child(2 of :hover) .y"),
            one(R::SIBLING_DESCENDANTS, &[], ".y")
        );
        assert_eq!(
            deps(".x:nth-child(2 of :hover .z) > .y"),
            one(R::DESCENDANTS, &[], ".y")
        );
        assert_eq!(
            deps(".x:nth-child(2 of :hover > .z) + .y"),
            one(R::CHILDREN, &[], ".y")
        );
        assert_eq!(
            deps(".x:nth-child(2 of :hover ~ .z) ~ .y"),
            one(R::SIBLINGS, &[], ".y")
        );
        // An inserted element counts through the structural dependency.
        let presence = deps_on(".x:nth-child(2 of .z)", DependencyKey::Presence);
        assert_eq!(presence, vec![]);
        assert_eq!(
            deps_on(".x:nth-child(2 of .z)", DependencyKey::Structural),
            one(R::SELF, &[".x"], ".x")
        );
        assert_eq!(
            deps_on(".x:nth-child(2 of .z ~ .w p)", DependencyKey::Presence),
            one(R::FOLLOWING_SIBLING_DESCENDANTS, &[".z"], ".x")
        );
    }

    #[test]
    fn shadow_selectors() {
        assert_eq!(deps(":host(.h:hover)"), one(R::SELF, &[".h"], "*"));
        assert_eq!(deps(":host(:hover) .b"), one(R::DESCENDANTS, &[], ".b"));
        assert_eq!(
            deps(":host-context(.t:hover) .b"),
            one(R::DESCENDANTS, &[".t"], ".b")
        );
        assert_eq!(
            deps(":host-context(.t:hover)"),
            vec![
                (R::SELF, vec![".t".to_owned()], "*".to_owned()),
                (R::DESCENDANTS, vec![".t".to_owned()], "*".to_owned()),
            ]
        );
        assert_eq!(deps("::slotted(.s:hover)"), one(R::SELF, &[".s"], ".s"));
        assert_eq!(
            deps("slot:hover::slotted(.s)"),
            one(R::DESCENDANTS, &["slot"], ".s")
        );
        assert_eq!(deps("::part(p):hover"), one(R::SELF, &[], "*"));
        assert_eq!(
            deps("x-a:hover::part(p)"),
            one(R::DESCENDANTS, &["x-a"], "*")
        );
    }

    #[test]
    fn other_states() {
        let on = |s| DependencyKey::State(s);
        assert_eq!(
            deps_on(".a:focus-visible .b", on(ElementState::FOCUS_VISIBLE)),
            one(R::DESCENDANTS, &[".a"], ".b")
        );
        assert_eq!(
            deps_on(".a:focus-visible .b", on(ElementState::FOCUS)),
            vec![]
        );
        assert_eq!(
            deps_on(".c:focus-within", on(ElementState::FOCUS_WITHIN)),
            one(R::SELF, &[".c"], ".c")
        );
        assert_eq!(
            deps_on("input:checked + label", on(ElementState::CHECKED)),
            one(R::FOLLOWING_SIBLINGS, &["input"], "label")
        );
    }

    #[test]
    fn classes_ids_and_attributes() {
        // The element keys of a class or ID are the compound's (the index
        // does not use them: the name itself is the key).
        assert_eq!(
            deps_on(".a .b", DependencyKey::Class("a")),
            one(R::DESCENDANTS, &[".a"], ".b")
        );
        assert_eq!(
            deps_on(".a .b", DependencyKey::Class("b")),
            one(R::SELF, &[".b"], ".b")
        );
        assert_eq!(
            deps_on("#x ~ p", DependencyKey::Id("x")),
            one(R::FOLLOWING_SIBLINGS, &["#x"], "p")
        );
        let attr = |name| DependencyKey::Attr { name, lower: name };
        assert_eq!(
            deps_on("button[aria-expanded=true] > .m", attr("aria-expanded")),
            one(R::CHILDREN, &["button"], ".m")
        );
        assert_eq!(
            deps_on("a:link .i", attr("href")),
            one(R::DESCENDANTS, &["a"], ".i")
        );
        // `:lang()` and `:dir()` read the nearest attribute up the tree.
        assert_eq!(
            deps_on("p:lang(en)", attr("lang")),
            vec![
                (R::SELF, vec![], "p".to_owned()),
                (R::DESCENDANTS, vec![], "p".to_owned()),
            ]
        );
        assert_eq!(
            deps_on(":dir(rtl) > .x", attr("dir")),
            vec![
                (R::CHILDREN, vec![], ".x".to_owned()),
                (R::DESCENDANTS, vec![], ".x".to_owned()),
            ]
        );
        // The name as written and in lowercase.
        let list = SelectorList::parse_str("[Data-X]").expect("valid");
        assert!(list.selectors()[0].dependencies().iter().any(|d| d.key
            == DependencyKey::Attr {
                name: "Data-X",
                lower: "data-x"
            }));
    }

    /// ADR 0042, amendment of M20 step 7b: a compound with no ID, class or
    /// type selector has the key of its first attribute selector, as the
    /// element key, the subject key and the anchor key.
    #[test]
    fn attribute_keys() {
        let attr = |name| DependencyKey::Attr { name, lower: name };
        assert_eq!(
            deps_on("[role=dialog] > .x", attr("role")),
            one(R::CHILDREN, &["[role]"], ".x")
        );
        assert_eq!(
            deps(".a:hover [dialog]:not(.b)"),
            one(R::DESCENDANTS, &[".a"], "[dialog]")
        );
        assert_eq!(
            deps("[data-a][data-b]:hover ~ [data-c]"),
            one(R::FOLLOWING_SIBLINGS, &["[data-a]"], "[data-c]")
        );
        // An ID, class or type wins; arguments give no attribute key, and
        // `[*|a]` (any namespace) none at all.
        assert_eq!(deps("div[x]:hover"), one(R::SELF, &["div"], "div"));
        assert_eq!(deps("[x].c:hover"), one(R::SELF, &[".c"], ".c"));
        assert_eq!(deps(":not([x]):hover"), one(R::SELF, &[], "*"));
        assert_eq!(deps("[*|x]:hover"), one(R::SELF, &[], "*"));
        // The arguments of `:is()` give their attribute keys.
        assert_eq!(
            deps(":is([a], [b]):hover .c"),
            one(R::DESCENDANTS, &["[a]", "[b]"], ".c")
        );
        // The keys of the compounds of a relative selector, and the subject
        // key after the anchors (the shape of M20 step 7: the anchor
        // compound has no key, the others have attribute keys). An inserted
        // or removed `[role]` brings or takes the `.h` below it with it.
        assert_eq!(
            deps_on(
                ":has(> [role=dialog]:not([aria-hidden=true]) .h) [dialog]",
                DependencyKey::Presence
            ),
            one(R::DESCENDANTS, &[".h"], "[dialog]")
        );
        // Not the elements beside it.
        assert_eq!(
            deps_on(":has([role] + .g > .h) [dialog]", DependencyKey::Presence),
            vec![
                (R::DESCENDANTS, vec![], "[dialog]".to_owned()),
                (R::DESCENDANTS, vec![".h".to_owned()], "[dialog]".to_owned()),
                (
                    R::DESCENDANTS,
                    vec!["[role]".to_owned()],
                    "[dialog]".to_owned()
                ),
            ]
        );
        // An attribute anchor key.
        assert_eq!(
            anchored("[open]:has(.x) .y", DependencyKey::Presence),
            vec![(
                R::HAS_ANCESTORS,
                vec!["[open]".to_owned()],
                R::DESCENDANTS,
                ".y".to_owned()
            )]
        );
        // The name as written and in lowercase, also for the rule buckets.
        let list = SelectorList::parse_str("[DIALOG]").expect("valid");
        let selector = &list.selectors()[0];
        let key = BucketKey::Attribute {
            name: "DIALOG",
            lower_name: "dialog",
        };
        assert_eq!(selector.subject_keys()[..], [key]);
        assert_eq!(selector.bucket_keys()[..], [key]);
        assert_eq!(selector.bucket_key(), BucketKey::Universal);
        assert!(
            selector
                .dependencies()
                .iter()
                .all(|d| d.element_keys == [key] && d.subject_keys == [key])
        );
    }

    /// The keys of a subject (ADR 0197): the longest class, or those of all
    /// arguments of an `:is()`.
    #[test]
    fn subject_keys() {
        let of = |css: &str| {
            let list = SelectorList::parse_str(css).expect("valid selector");
            subject(&list.selectors()[0].subject_keys())
        };
        assert_eq!(of(".dir.x-large.y"), ".x-large");
        assert_eq!(
            of(":is(.a, #b, p) :where(.c .d, #e, :is(p, [x]))"),
            ".d,#e,p,[x]"
        );
        assert_eq!(of(":is(.a, .a.b, .c)"), ".a,.c");
        assert_eq!(of(".g:is(.a, .b)"), ".g");
        // An argument without a key, and `:not()`.
        assert_eq!(of(":is(.a, :hover)[x]"), "[x]");
        assert_eq!(of(":is(.a, :host):not(.b)"), "*");
        let many: Vec<String> = (0..=MAX_KEYS).map(|i| format!(".c{i}")).collect();
        assert_eq!(of(&format!(":is({})", many.join(","))), "*");
    }

    #[test]
    fn structure_and_presence() {
        assert_eq!(
            deps_on("li:nth-child(2n) .x", DependencyKey::Structural),
            one(R::DESCENDANTS, &["li"], ".x")
        );
        assert_eq!(
            deps_on(".a:first-child", DependencyKey::Structural),
            one(R::SELF, &[".a"], ".a")
        );
        assert_eq!(
            deps_on("p:empty", DependencyKey::Empty),
            one(R::SELF, &["p"], "p")
        );
        // Each compound is a presence dependency at its position.
        assert_eq!(
            deps_on(".a + .b", DependencyKey::Presence),
            // Only the positions outside the inserted subtree; any element
            // between them changes `+`.
            vec![
                (
                    R::FOLLOWING_SIBLINGS,
                    vec![".a".to_owned()],
                    ".b".to_owned()
                ),
                (R::FOLLOWING_SIBLINGS, vec![], ".b".to_owned()),
            ]
        );
        // The compounds of a relative selector anchor at the ancestors.
        assert_eq!(
            anchored(
                "html:has(link[rel=canonical]) #o .t",
                DependencyKey::Presence
            ),
            vec![(
                R::HAS_ANCESTORS,
                vec!["html".to_owned()],
                R::DESCENDANTS,
                ".t".to_owned()
            )]
        );
    }

    #[test]
    fn composition_table() {
        use StateReach as R;
        let all = [
            R::SELF,
            R::CHILDREN,
            R::DESCENDANTS,
            R::FOLLOWING_SIBLINGS,
            R::FOLLOWING_SIBLING_DESCENDANTS,
        ];
        for a in all {
            assert_eq!(then(R::SELF, a), a);
            assert_eq!(then(a, R::SELF), a);
            assert_eq!(then(R::EVERYTHING, a), R::EVERYTHING);
        }
        assert_eq!(then(R::CHILDREN, R::CHILDREN), R::DESCENDANTS);
        assert_eq!(
            then(R::FOLLOWING_SIBLINGS, R::DESCENDANTS),
            R::FOLLOWING_SIBLING_DESCENDANTS
        );
        assert_eq!(
            then(R::DESCENDANTS, R::FOLLOWING_SIBLING_DESCENDANTS),
            R::DESCENDANTS
        );
        assert_eq!(
            then(R::FOLLOWING_SIBLING_DESCENDANTS, R::FOLLOWING_SIBLINGS),
            R::FOLLOWING_SIBLING_DESCENDANTS
        );
    }
}
