//! Selectors Level 4: parsing, specificity and matching.
//!
//! <https://www.w3.org/TR/selectors-4/>
//!
//! A [`Selector`] stores its simple selectors and combinators in one slice,
//! right to left, because matching starts at the subject (the rightmost
//! compound selector). The pseudo-element, if any, is stored separately:
//! matching checks the originating element, and the style crate applies the
//! rule to the pseudo-element.
//!
//! Shadow trees (CSS Scoping 1, CSS Shadow Parts 1): `::slotted()` and
//! `::part()` are stored apart from the components too, since they cross a
//! tree boundary: the components match the slot or the shadow host, and the
//! pseudo-element's argument matches the element of the other tree. `:host`,
//! `:host()` and `:host-context()` match the featureless host when the rules
//! of its shadow tree are matched ([`matches_in_tree()`]).
//!
//! Namespaces: `@namespace` is not supported, so every namespace prefix is
//! undeclared and makes a selector invalid, as the specification requires.
//! `*|E` is the same as `E` (any namespace). `|E` (no namespace) is
//! rejected. In attribute selectors, `[|a]` is the same as `[a]`, and
//! `[*|a]` is treated as `[a]` (an approximation: it ignores namespaced
//! attributes).

mod anb;
mod display;
mod matching;
mod nesting;
mod parse;
mod reach;
mod scope;
mod specificity;

pub use anb::AnB;
pub use matching::{
    CaseSensitivity, Element, ElementState, MATCH_BUDGET, MatchingContext, QuirksMode, matches,
    matches_any, matches_in_tree, matches_part, matches_slotted, matches_with_scope,
};
pub use nesting::NestingParent;
pub use reach::{DependencyKey, DependencyView, StateReach};
pub use scope::ScopeSuperset;
pub use specificity::Specificity;

use crate::cursor::ParseError;
use crate::values::ComponentValue;

/// A comma-separated list of complex selectors.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectorList {
    selectors: Vec<Selector>,
}

impl SelectorList {
    /// Parses a selector list, for example the prelude of a style rule.
    /// Fails if any selector in the list is invalid.
    pub fn parse(input: &[ComponentValue]) -> Result<SelectorList, ParseError> {
        parse::parse_selector_list(input)
    }

    /// Parses a selector list from text, for example for `querySelector`.
    pub fn parse_str(css: &str) -> Result<SelectorList, ParseError> {
        Self::parse(&crate::parse_component_values(css))
    }

    /// Parses the selector list of a style rule inside another one: a selector can start
    /// with a combinator, and one without `&` is below the parent rule's elements. The
    /// list shows the `&` that this implies; [`SelectorList::nested_in`] resolves it.
    pub fn parse_nested(input: &[ComponentValue]) -> Result<SelectorList, ParseError> {
        parse::parse_nested_list(input)
    }

    /// Parses the selector list of a style rule in `@scope`, or of the end of the scope:
    /// a selector can start with a combinator, and `&` means the scoping root. The list
    /// is as written, for CSSOM; match with [`SelectorList::implied_in_scope`].
    pub fn parse_scoped(input: &[ComponentValue]) -> Result<SelectorList, ParseError> {
        parse::parse_scoped_list(input)
    }

    /// The selectors.
    pub fn selectors(&self) -> &[Selector] {
        &self.selectors
    }

    /// An iterator over the selectors.
    pub fn iter(&self) -> std::slice::Iter<'_, Selector> {
        self.selectors.iter()
    }

    /// The number of selectors.
    pub fn len(&self) -> usize {
        self.selectors.len()
    }

    /// True if the list is empty. Only a forgiving list (inside `:is()` or
    /// `:where()`) can be empty.
    pub fn is_empty(&self) -> bool {
        self.selectors.is_empty()
    }

    /// The number of simple selectors and combinators of all selectors
    /// (the size of the parsed list, for memory estimates).
    pub fn component_count(&self) -> usize {
        self.selectors.iter().map(|s| s.components.len()).sum()
    }
}

impl FromIterator<Selector> for SelectorList {
    fn from_iter<I: IntoIterator<Item = Selector>>(selectors: I) -> Self {
        let selectors = selectors.into_iter().collect();
        SelectorList { selectors }
    }
}

impl<'a> IntoIterator for &'a SelectorList {
    type Item = &'a Selector;
    type IntoIter = std::slice::Iter<'a, Selector>;

    fn into_iter(self) -> Self::IntoIter {
        self.selectors.iter()
    }
}

/// A complex selector, for example `nav > a.active:hover::before`.
#[derive(Clone, Debug, PartialEq)]
pub struct Selector {
    /// Simple selectors and combinators, right to left. Compound selectors
    /// are separated by [`Component::Combinator`]; inside a compound, the
    /// order is as written. A compound can be empty only before a
    /// pseudo-element (`::before`: no implicit `*` is stored). With
    /// [`Selector::shadow`], they match the slot (`::slotted()`) or the
    /// shadow host (`::part()`), not the subject.
    components: Box<[Component]>,
    /// `::slotted()` or `::part()`, which cross a shadow boundary.
    shadow: Option<Box<ShadowPseudo>>,
    pseudo_element: Option<PseudoElement>,
    specificity: Specificity,
}

impl Selector {
    pub(crate) fn new(
        components: Vec<Component>,
        shadow: Option<ShadowPseudo>,
        pseudo_element: Option<PseudoElement>,
    ) -> Self {
        let specificity =
            specificity::compute(&components, shadow.as_ref(), pseudo_element.is_some());
        Selector {
            components: components.into_boxed_slice(),
            shadow: shadow.map(Box::new),
            pseudo_element,
            specificity,
        }
    }

    /// Which shadow pseudo-element (`::slotted()` or `::part()`) the
    /// selector has, if any. Such a selector matches an element of another
    /// tree than its rule (see [`matches_slotted()`] and [`matches_part()`]);
    /// [`matches()`] and [`matches_in_tree()`] never match it.
    pub fn shadow_pseudo(&self) -> Option<ShadowPseudoKind> {
        self.shadow.as_deref().map(|s| match s {
            ShadowPseudo::Slotted(_) => ShadowPseudoKind::Slotted,
            ShadowPseudo::Part { .. } => ShadowPseudoKind::Part,
        })
    }

    /// How the subject compound relates to the shadow host, for a rule of
    /// a shadow tree (CSS Scoping 1 §3.2: the host is featureless in its
    /// tree and matches only `:host`, `:host()` and `:host-context()`).
    pub fn host_relation(&self) -> HostRelation {
        if self.shadow.is_some() {
            return HostRelation::Never;
        }
        let subject = matching::split_compound(&self.components).0;
        if subject.iter().any(|c| {
            matches!(
                c,
                Component::PseudoClass(PseudoClass::Host(_) | PseudoClass::HostContext(_))
            )
        }) {
            HostRelation::Only
        } else if subject.iter().any(mentions_host) {
            HostRelation::Also
        } else {
            HostRelation::Never
        }
    }

    /// The specificity.
    /// <https://www.w3.org/TR/selectors-4/#specificity-rules>
    pub fn specificity(&self) -> Specificity {
        self.specificity
    }

    /// The pseudo-element at the end of the selector, if any. Matching
    /// ignores it and checks the originating element.
    pub fn pseudo_element(&self) -> Option<PseudoElement> {
        self.pseudo_element
    }

    /// A key for rule lookup tables, from the rightmost compound selector:
    /// its first ID selector, else its first class selector, else its type
    /// selector, else [`BucketKey::Universal`]. `:is()` and `:where()`
    /// arguments are ignored.
    ///
    /// An element can match the selector only if it has the ID, the class,
    /// or the local name of the key. In quirks mode, IDs and classes match
    /// ASCII case-insensitively, so look them up in lowercase there.
    pub fn bucket_key(&self) -> BucketKey<'_> {
        let Some(subject) = self.subject_compound() else {
            return BucketKey::Universal;
        };
        let mut class = None;
        let mut local_name = None;
        for component in subject {
            match component {
                Component::Id(id) => return BucketKey::Id(id),
                Component::Class(c) if class.is_none() => class = Some(&**c),
                Component::LocalName(name) if local_name.is_none() => local_name = Some(name),
                _ => {}
            }
        }
        if let Some(class) = class {
            BucketKey::Class(class)
        } else if let Some(name) = local_name {
            BucketKey::LocalName {
                name: &name.name,
                lower_name: name.lower(),
            }
        } else {
            BucketKey::Universal
        }
    }

    /// The class selectors of the compound that [`Selector::bucket_key`]
    /// describes. An element can match the selector only if it has all of
    /// them.
    pub fn subject_classes(&self) -> impl Iterator<Item = &str> {
        let subject = self.subject_compound().unwrap_or_default();
        subject.iter().filter_map(|component| match component {
            Component::Class(class) => Some(&**class),
            _ => None,
        })
    }

    /// The keys for a rule lookup table: an element that matches the
    /// selector has one of them; empty for any element. The one of
    /// [`Selector::bucket_key`], else those of the subject's `:is()` or
    /// `:where()`, else the name of its first attribute selector (the keys
    /// of [`Selector::subject_keys`]).
    pub fn bucket_keys(&self) -> BucketKeys<'_> {
        match self.bucket_key() {
            BucketKey::Universal => self.subject_keys(),
            key => smallvec::smallvec![key],
        }
    }

    /// The keys of the subject for style invalidation (ADR 0042, the
    /// amendment of M20 step 7b; ADR 0197): an element that matches the
    /// selector has one of them; empty for any element.
    pub fn subject_keys(&self) -> BucketKeys<'_> {
        self.subject_compound()
            .map(reach::compound_keys)
            .unwrap_or_default()
    }

    /// The compound whose element the keys describe: the subject
    /// compound, or the argument of `::slotted()`; `None` for `::part()`.
    fn subject_compound(&self) -> Option<&[Component]> {
        match self.shadow.as_deref() {
            Some(ShadowPseudo::Slotted(argument)) => Some(&argument[..]),
            Some(ShadowPseudo::Part { .. }) => None,
            None => Some(matching::split_compound(&self.components).0),
        }
    }

    /// The ID, class and type selectors that some ancestor of the subject
    /// must match, for an ancestor Bloom filter. They come from each
    /// compound selector that has a descendant or child combinator to its
    /// right, from left to right, each compound in source order.
    /// Compounds with a sibling combinator to their right match siblings
    /// and are skipped; selector arguments (`:is()`, `:not()`, ...) are
    /// ignored. The keys are never [`BucketKey::Universal`].
    pub fn ancestor_keys(&self) -> Vec<BucketKey<'_>> {
        // Right to left: the subject compound, then a combinator and a
        // compound at a time. A compound before a descendant or child
        // combinator matches an ancestor of the subject, also when sibling
        // combinators come between (siblings share the parent).
        let mut ancestors = Vec::new();
        let (subject, mut rest) = matching::split_compound(&self.components);
        // With `::slotted()` or `::part()`, the subject compound matches the
        // slot or the host: a flat ancestor of the element.
        if self.shadow.is_some() {
            ancestors.push(subject);
        }
        while let Some((Component::Combinator(combinator), after)) = rest.split_first() {
            let (compound, next) = matching::split_compound(after);
            if matches!(combinator, Combinator::Descendant | Combinator::Child) {
                ancestors.push(compound);
            }
            rest = next;
        }
        ancestors
            .iter()
            .rev()
            .flat_map(|compound| compound.iter())
            .filter_map(|component| match component {
                Component::Id(id) => Some(BucketKey::Id(id)),
                Component::Class(class) => Some(BucketKey::Class(class)),
                Component::LocalName(name) => Some(BucketKey::LocalName {
                    name: &name.name,
                    lower_name: name.lower(),
                }),
                _ => None,
            })
            .collect()
    }

    /// The element state flags that the selector depends on, including
    /// inside `:is()`, `:not()`, `:has()` and `:nth-child(... of S)`.
    /// `:link` and `:visited` add [`ElementState::VISITED`]. The style crate
    /// can skip restyling when other flags change.
    pub fn state_dependencies(&self) -> ElementState {
        let shadow = match self.shadow.as_deref() {
            Some(ShadowPseudo::Slotted(argument)) => state_dependencies(argument),
            Some(ShadowPseudo::Part { after, .. }) => state_dependencies(after),
            None => ElementState::empty(),
        };
        state_dependencies(&self.components) | shadow
    }

    /// True if the selector matches `element`. See [`matches()`].
    pub fn matches<E: Element>(&self, element: &E, context: &mut MatchingContext) -> bool {
        matches(self, element, context)
    }
}

/// True if the component is or contains `:host`, `:host()` or
/// `:host-context()` in its subject compound (also inside `:is()` and
/// `:where()`, which can match the featureless host).
fn mentions_host(component: &Component) -> bool {
    match component {
        Component::PseudoClass(PseudoClass::Host(_) | PseudoClass::HostContext(_)) => true,
        Component::PseudoClass(PseudoClass::Is(list) | PseudoClass::Where(list)) => {
            list.iter().any(|s| {
                s.shadow.is_none()
                    && matching::split_compound(&s.components)
                        .0
                        .iter()
                        .any(mentions_host)
            })
        }
        _ => false,
    }
}

/// The attribute key of a compound: the name of its first attribute
/// selector, which every element that matches the compound has (the matcher
/// reads the attribute without a namespace, by the lowercase name on HTML
/// elements and by the name as written on others). `[*|a]` gives no key: it
/// stands for an attribute in any namespace, which the matcher approximates.
/// Arguments (`:not([a])`, `:is([a])`) are not looked at.
pub(crate) fn compound_attribute_key(compound: &[Component]) -> Option<BucketKey<'_>> {
    compound.iter().find_map(|component| match component {
        Component::Attribute(a) if !a.any_namespace => Some(BucketKey::Attribute {
            name: &a.name.name,
            lower_name: a.name.lower(),
        }),
        _ => None,
    })
}

fn state_dependencies(components: &[Component]) -> ElementState {
    let of_list = |list: &SelectorList| {
        list.iter()
            .fold(ElementState::empty(), |acc, s| acc | s.state_dependencies())
    };
    components
        .iter()
        .fold(ElementState::empty(), |acc, component| {
            let Component::PseudoClass(pc) = component else {
                return acc;
            };
            acc | match pc {
                PseudoClass::State(state) => *state,
                PseudoClass::Link | PseudoClass::Visited => ElementState::VISITED,
                PseudoClass::Not(list) | PseudoClass::Is(list) | PseudoClass::Where(list) => {
                    of_list(list)
                }
                PseudoClass::NthChild(nth) | PseudoClass::NthLastChild(nth) => {
                    nth.of.as_ref().map_or(ElementState::empty(), of_list)
                }
                PseudoClass::Has(relative) => {
                    relative.iter().fold(ElementState::empty(), |acc, r| {
                        acc | r.selector.state_dependencies()
                    })
                }
                PseudoClass::Host(Some(argument)) | PseudoClass::HostContext(argument) => {
                    argument.state_dependencies()
                }
                _ => ElementState::empty(),
            }
        })
}

/// Keys of which an element has one; empty for any element.
pub type BucketKeys<'a> = smallvec::SmallVec<[BucketKey<'a>; 2]>;

/// A rule lookup key (see [`Selector::bucket_key`]), or a key of the
/// ancestor Bloom filter (see [`Selector::ancestor_keys`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BucketKey<'a> {
    /// An ID, as written.
    Id(&'a str),
    /// A class name, as written.
    Class(&'a str),
    /// A local name.
    LocalName {
        /// The name as written. It applies to non-HTML elements.
        name: &'a str,
        /// The name in ASCII lowercase. It applies to HTML elements.
        lower_name: &'a str,
    },
    /// An attribute name: the element has an attribute without a namespace
    /// of this name. [`Selector::bucket_key`] and
    /// [`Selector::ancestor_keys`] never give one.
    Attribute {
        /// The name as written. It applies to non-HTML elements.
        name: &'a str,
        /// The name in ASCII lowercase. It applies to HTML elements.
        lower_name: &'a str,
    },
    /// No key: the selector can match any element.
    Universal,
}

/// The kind of a shadow pseudo-element (see [`Selector::shadow_pseudo`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShadowPseudoKind {
    /// `::slotted(<compound-selector>)`.
    /// <https://drafts.csswg.org/css-scoping/#slotted-pseudo>
    Slotted,
    /// `::part(<ident>+)`. <https://drafts.csswg.org/css-shadow-parts/#part>
    Part,
}

/// Whether a selector of a shadow tree's rule can match the tree's host
/// (see [`Selector::host_relation`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostRelation {
    /// The subject compound has no `:host*`: it never matches the host.
    Never,
    /// The subject compound has `:host`, `:host()` or `:host-context()`: it
    /// matches only the featureless host.
    Only,
    /// The subject compound has `:host*` inside `:is()` or `:where()` only:
    /// it can match the host and other elements.
    Also,
}

/// `::slotted()` or `::part()` with its arguments.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ShadowPseudo {
    /// `::slotted(<compound-selector>)`: the compound, in written order.
    Slotted(Box<[Component]>),
    /// `::part(<ident>+)` and the pseudo-classes after it (written order).
    Part {
        names: Box<[Box<str>]>,
        after: Box<[Component]>,
    },
}

/// A combinator between two compound selectors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Combinator {
    /// Whitespace: `a b`.
    Descendant,
    /// `a > b`.
    Child,
    /// `a + b`.
    NextSibling,
    /// `a ~ b`.
    SubsequentSibling,
}

/// A pseudo-element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PseudoElement {
    /// `::before`.
    Before,
    /// `::after`.
    After,
    /// `::marker`.
    Marker,
    /// `::first-line`.
    FirstLine,
    /// `::first-letter`.
    FirstLetter,
    /// `::placeholder`.
    Placeholder,
    /// `::selection`.
    Selection,
    /// `::backdrop`.
    Backdrop,
    /// `::file-selector-button`.
    FileSelectorButton,
    /// `::target-text`.
    TargetText,
    /// `::spelling-error`.
    SpellingError,
    /// `::grammar-error`.
    GrammarError,
    /// `::-webkit-input-placeholder`: another name of `::placeholder`.
    InputPlaceholder,
    /// `::-webkit-inner-spin-button`: the arrows of a number field.
    SpinButton,
    /// `::-webkit-calendar-picker-indicator`: the icon of a date or time field.
    PickerIndicator,
    /// `::-webkit-color-swatch-wrapper`: the box around the color of a color field.
    SwatchWrapper,
    /// `::-webkit-color-swatch`: the color of a color field.
    Swatch,
    /// Another `::-webkit-` pseudo-element, or one with pseudo-classes after it. Such
    /// a selector is valid and matches nothing
    /// (<https://www.w3.org/TR/selectors-4/#compat>); its name is a component
    /// ([`Component::VendorPseudo`]).
    Vendor,
}

impl PseudoElement {
    const ALL: [(&'static str, PseudoElement); 17] = [
        ("before", PseudoElement::Before),
        ("after", PseudoElement::After),
        ("marker", PseudoElement::Marker),
        ("first-line", PseudoElement::FirstLine),
        ("first-letter", PseudoElement::FirstLetter),
        ("placeholder", PseudoElement::Placeholder),
        ("selection", PseudoElement::Selection),
        ("backdrop", PseudoElement::Backdrop),
        ("file-selector-button", PseudoElement::FileSelectorButton),
        ("target-text", PseudoElement::TargetText),
        ("spelling-error", PseudoElement::SpellingError),
        ("grammar-error", PseudoElement::GrammarError),
        ("-webkit-input-placeholder", PseudoElement::InputPlaceholder),
        ("-webkit-inner-spin-button", PseudoElement::SpinButton),
        (
            "-webkit-calendar-picker-indicator",
            PseudoElement::PickerIndicator,
        ),
        ("-webkit-color-swatch-wrapper", PseudoElement::SwatchWrapper),
        ("-webkit-color-swatch", PseudoElement::Swatch),
    ];

    /// Looks up a pseudo-element by name (without `::`), ASCII
    /// case-insensitively.
    pub fn from_name(name: &str) -> Option<PseudoElement> {
        Self::ALL
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|&(_, pe)| pe)
    }

    /// The name, without `::`; empty for [`PseudoElement::Vendor`].
    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|&&(_, pe)| pe == self)
            .map_or("", |&(n, _)| n)
    }

    /// True for the pseudo-elements that start with `-webkit-`.
    pub(crate) fn is_vendor(self) -> bool {
        self == PseudoElement::Vendor || self.name().starts_with(VENDOR_PREFIX)
    }

    /// True for the pseudo-elements that also have a legacy single-colon
    /// form (`:before`, `:after`, `:first-line`, `:first-letter`).
    pub(crate) fn has_legacy_syntax(self) -> bool {
        matches!(
            self,
            PseudoElement::Before
                | PseudoElement::After
                | PseudoElement::FirstLine
                | PseudoElement::FirstLetter
        )
    }
}

/// The start of the names of vendor pseudo-elements.
pub(crate) const VENDOR_PREFIX: &str = "-webkit-";

/// One part of a selector.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Component {
    Combinator(Combinator),
    /// `*`.
    Universal,
    /// `&`, not resolved (`nesting.rs`).
    Nesting,
    LocalName(LocalName),
    Id(Box<str>),
    Class(ClassName),
    Attribute(Box<AttributeSelector>),
    PseudoClass(PseudoClass),
    /// A `::-webkit-` pseudo-element that matches nothing, in lowercase
    /// ([`PseudoElement::Vendor`]).
    VendorPseudo(Box<str>),
}

/// The name of a class selector.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassName {
    name: Box<str>,
    hash: ClassHash,
}

impl ClassName {
    pub(crate) fn new(name: Box<str>) -> Self {
        let hash = ClassHash::of(&name);
        ClassName { name, hash }
    }

    /// The name, as written.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The hash of the name.
    pub fn hash(&self) -> ClassHash {
        self.hash
    }
}

impl std::ops::Deref for ClassName {
    type Target = str;

    fn deref(&self) -> &str {
        &self.name
    }
}

/// The hash of a class name, the same for names that differ only in ASCII
/// case. The classes of an element are often as long as each other and begin
/// with the same letters, so a comparison of the names is slow to fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassHash(u32);

impl ClassHash {
    /// The hash of `name`.
    pub fn of(name: &str) -> Self {
        // FNV-1a.
        ClassHash(name.bytes().fold(0x811c_9dc5, |h, b| {
            (h ^ u32::from(b.to_ascii_lowercase())).wrapping_mul(0x0100_0193)
        }))
    }

    /// One of 128 bits. An element without the bit in the union of the masks
    /// of its classes does not have the class: most class selectors that are
    /// tried on an element fail, and this decides almost all of them at once
    /// (ADR 0197).
    pub fn mask(self) -> u128 {
        // (The upper bits are the better mixed ones.)
        1 << (self.0 >> 25)
    }
}

/// A type selector's name.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LocalName {
    /// As written.
    pub(crate) name: Box<str>,
    /// The ASCII-lowercase form, if it differs from `name`.
    pub(crate) lower_name: Option<Box<str>>,
}

impl LocalName {
    pub(crate) fn new(name: &str) -> Self {
        LocalName {
            name: name.into(),
            lower_name: lowercase_if_needed(name),
        }
    }

    pub(crate) fn lower(&self) -> &str {
        self.lower_name.as_deref().unwrap_or(&self.name)
    }
}

fn lowercase_if_needed(s: &str) -> Option<Box<str>> {
    s.bytes()
        .any(|b| b.is_ascii_uppercase())
        .then(|| s.to_ascii_lowercase().into_boxed_str())
}

/// An attribute selector.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AttributeSelector {
    pub(crate) name: LocalName,
    pub(crate) operation: Option<(AttrOperator, Box<str>)>,
    pub(crate) case: AttrCase,
    /// True if the HTML specification lists this attribute as matching
    /// ASCII case-insensitively on HTML elements.
    pub(crate) html_case_insensitive: bool,
    /// True for `[*|a]` (any namespace; matched as `[a]`).
    pub(crate) any_namespace: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttrOperator {
    /// `=`.
    Equals,
    /// `~=`.
    Includes,
    /// `|=`.
    DashMatch,
    /// `^=`.
    Prefix,
    /// `$=`.
    Suffix,
    /// `*=`.
    Substring,
}

/// The case-sensitivity modifier of an attribute selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttrCase {
    /// No modifier: the document language decides.
    Default,
    /// `i`.
    Insensitive,
    /// `s`.
    Sensitive,
}

/// A pseudo-class.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PseudoClass {
    Link,
    Visited,
    AnyLink,
    Root,
    Empty,
    Scope,
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    /// A pseudo-class that depends only on [`ElementState`] flags.
    State(ElementState),
    NthChild(Box<Nth>),
    NthLastChild(Box<Nth>),
    NthOfType(AnB),
    NthLastOfType(AnB),
    Not(SelectorList),
    Is(SelectorList),
    Where(SelectorList),
    Has(Box<[RelativeSelector]>),
    Lang(Box<[Box<str>]>),
    Dir(Direction),
    /// `:state(<ident>)`: a custom state of a custom element.
    /// <https://drafts.csswg.org/selectors-5/#state>
    CustomState(Box<str>),
    /// `:host` and `:host(<compound-selector>)`: the shadow host, in the
    /// context of its shadow tree.
    /// <https://drafts.csswg.org/css-scoping/#host-selector>
    Host(Option<Box<Selector>>),
    /// `:host-context(<compound-selector>)`: the shadow host if it or a
    /// flat tree ancestor matches the argument (measured in Chromium 148).
    HostContext(Box<Selector>),
}

/// The argument of `:nth-child()` and `:nth-last-child()`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Nth {
    pub(crate) anb: AnB,
    /// The `of S` selector list.
    pub(crate) of: Option<SelectorList>,
}

/// A relative selector in `:has()`, for example `> img`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RelativeSelector {
    /// The combinator between the `:has()` element and the selector.
    pub(crate) combinator: Combinator,
    pub(crate) selector: Selector,
}

/// The argument of `:dir()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Ltr,
    Rtl,
}

/// Pseudo-classes that depend only on element state.
pub(crate) const STATE_PSEUDO_CLASSES: &[(&str, ElementState)] = &[
    ("hover", ElementState::HOVER),
    ("active", ElementState::ACTIVE),
    ("focus", ElementState::FOCUS),
    ("focus-visible", ElementState::FOCUS_VISIBLE),
    ("focus-within", ElementState::FOCUS_WITHIN),
    ("target", ElementState::TARGET),
    ("checked", ElementState::CHECKED),
    ("disabled", ElementState::DISABLED),
    ("enabled", ElementState::ENABLED),
    ("indeterminate", ElementState::INDETERMINATE),
    ("required", ElementState::REQUIRED),
    ("optional", ElementState::OPTIONAL),
    ("read-only", ElementState::READ_ONLY),
    ("read-write", ElementState::READ_WRITE),
    ("placeholder-shown", ElementState::PLACEHOLDER_SHOWN),
    ("default", ElementState::DEFAULT),
    ("defined", ElementState::DEFINED),
    ("valid", ElementState::VALID),
    ("invalid", ElementState::INVALID),
    ("user-valid", ElementState::USER_VALID),
    ("user-invalid", ElementState::USER_INVALID),
    ("in-range", ElementState::IN_RANGE),
    ("out-of-range", ElementState::OUT_OF_RANGE),
    ("autofill", ElementState::AUTOFILL),
    ("open", ElementState::OPEN),
    ("modal", ElementState::MODAL),
    ("fullscreen", ElementState::FULLSCREEN),
    // Chromium's prefixed name of `:fullscreen` (measured: matches the same
    // elements).
    ("-webkit-full-screen", ElementState::FULLSCREEN),
    ("popover-open", ElementState::POPOVER_OPEN),
];
