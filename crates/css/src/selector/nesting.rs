//! The nesting selector `&` (CSS Nesting 1): the implied `&` of a nested rule, and the
//! selectors that a nested rule stands for.
//!
//! <https://drafts.csswg.org/css-nesting-1/>
//!
//! A parsed list keeps `&` as [`Component::Nesting`], because CSSOM shows it and the
//! selectors of the parent rule can change. [`SelectorList::nested_in`] gives the list to
//! match with. Unresolved (a rule that is not nested, or one in `@scope`), `&` matches what
//! `:scope` matches and adds no specificity.

use super::parse::selector_match_depth;
use super::scope::is_scope;
use super::{
    Combinator, Component, Nth, PseudoClass, RelativeSelector, Selector, SelectorList,
    ShadowPseudo, matching,
};
use crate::selector::parse::MAX_MATCH_DEPTH;

/// The most simple selectors and combinators of a resolved list, with those of the
/// arguments. Each `&` stands for the whole list of the parent rule, so that the size can
/// grow exponentially with the depth; real lists stay far below.
const MAX_RESOLVED_COMPONENTS: usize = 1 << 14;

/// The resolved selectors of a rule that has rules inside it.
#[derive(Clone, Debug)]
pub struct NestingParent {
    selectors: SelectorList,
    /// The selectors that `&` stands for: those without a pseudo-element.
    elements: SelectorList,
    /// The components of `elements`, counted once for all rules inside.
    size: usize,
}

impl NestingParent {
    /// The parent with the resolved list `selectors`.
    pub fn new(selectors: SelectorList) -> NestingParent {
        let elements = SelectorList {
            selectors: selectors
                .iter()
                .filter(|s| s.shadow.is_none() && s.pseudo_element.is_none())
                .cloned()
                .collect(),
        };
        NestingParent {
            size: elements.total_components(),
            selectors,
            elements,
        }
    }

    /// The selectors of the rule, which declarations after or inside its rules have.
    pub fn selectors(&self) -> &SelectorList {
        &self.selectors
    }
}

impl SelectorList {
    /// The selectors of a rule with this list inside the rule `parent`: `&` means the
    /// parent's elements (`:is(parent)`; pseudo-elements are not elements). `None` if the
    /// result is too large or too deep.
    ///
    /// <https://drafts.csswg.org/css-nesting-1/#nest-selector>
    pub fn nested_in(&self, parent: &NestingParent) -> Option<SelectorList> {
        let size = nestings_in_list(self)
            .saturating_mul(parent.size.saturating_add(1))
            .saturating_add(self.total_components());
        if size > MAX_RESOLVED_COMPONENTS {
            return None;
        }
        let resolved = resolve_list(self, &parent.elements);
        let shallow = |s: &Selector| selector_match_depth(s) <= MAX_MATCH_DEPTH;
        resolved.iter().all(shallow).then_some(resolved)
    }

    /// The simple selectors and combinators of all selectors and, unlike
    /// [`SelectorList::component_count`], of their arguments.
    pub fn total_components(&self) -> usize {
        self.iter().map(Selector::total_components).sum()
    }
}

impl Selector {
    /// The simple selectors and combinators, with those of the arguments.
    pub fn total_components(&self) -> usize {
        count(self, &|_| true)
    }
}

/// True if `&` occurs in the selector, also in an argument.
fn contains_nesting(components: &[Component], shadow: Option<&ShadowPseudo>) -> bool {
    contains(components, shadow, &is_nesting)
}

/// True if `:scope` or `&` occurs in the selector, also in an argument.
pub(super) fn contains_scope(components: &[Component], shadow: Option<&ShadowPseudo>) -> bool {
    contains(components, shadow, &is_scope)
}

fn contains(
    components: &[Component],
    shadow: Option<&ShadowPseudo>,
    accepts: &dyn Fn(&Component) -> bool,
) -> bool {
    let slotted = match shadow {
        Some(ShadowPseudo::Slotted(argument)) => count_components(argument, accepts),
        _ => 0,
    };
    slotted + count_components(components, accepts) > 0
}

fn is_nesting(component: &Component) -> bool {
    matches!(component, Component::Nesting)
}

fn nestings_in_list(list: &SelectorList) -> usize {
    list.iter().map(|s| count(s, &is_nesting)).sum()
}

/// The number of components of `selector` and its arguments that `counts` accepts.
fn count(selector: &Selector, counts: &dyn Fn(&Component) -> bool) -> usize {
    let shadow = match selector.shadow.as_deref() {
        Some(ShadowPseudo::Slotted(argument)) => count_components(argument, counts),
        Some(ShadowPseudo::Part { after, .. }) => count_components(after, counts),
        None => 0,
    };
    shadow + count_components(&selector.components, counts)
}

/// The number of `components` and components in their arguments that `counts` accepts.
pub(super) fn count_components(
    components: &[Component],
    counts: &dyn Fn(&Component) -> bool,
) -> usize {
    let of_list = |list: &SelectorList| list.iter().map(|s| count(s, counts)).sum::<usize>();
    components
        .iter()
        .map(|component| {
            let inside = match component {
                Component::PseudoClass(pc) => match pc {
                    PseudoClass::Not(list) | PseudoClass::Is(list) | PseudoClass::Where(list) => {
                        of_list(list)
                    }
                    PseudoClass::NthChild(nth) | PseudoClass::NthLastChild(nth) => {
                        nth.of.as_ref().map_or(0, of_list)
                    }
                    PseudoClass::Has(relative) => {
                        relative.iter().map(|r| count(&r.selector, counts)).sum()
                    }
                    PseudoClass::Host(Some(argument)) | PseudoClass::HostContext(argument) => {
                        count(argument, counts)
                    }
                    _ => 0,
                },
                _ => 0,
            };
            inside + usize::from(counts(component))
        })
        .sum()
}

fn resolve_list(list: &SelectorList, parent: &SelectorList) -> SelectorList {
    let selectors = list.iter().map(|s| resolve(s, parent, true)).collect();
    SelectorList { selectors }
}

/// `selector` with the parent's elements for each `&`. With `splice`, an `&` in the
/// leftmost compound becomes the compounds of a parent that has one selector:
/// `:is(A B) C` matches the elements of `A B C`, which the lookup tables, the ancestor
/// filter and the invalidation index know better. Not in `:has()`, where all compounds of
/// the argument are inside the anchor.
fn resolve(selector: &Selector, parent: &SelectorList, splice: bool) -> Selector {
    let shadow = selector.shadow.as_deref().map(|shadow| match shadow {
        ShadowPseudo::Slotted(argument) => ShadowPseudo::Slotted(
            argument
                .iter()
                .map(|c| resolve_component(c, parent))
                .collect(),
        ),
        part @ ShadowPseudo::Part { .. } => part.clone(),
    });
    let mut components = Vec::with_capacity(selector.components.len());
    let leftmost = selector
        .components
        .iter()
        .rposition(|c| matches!(c, Component::Combinator(_)))
        .map_or(0, |i| i + 1);
    let (right, left) = selector.components.split_at(leftmost);
    components.extend(right.iter().map(|c| resolve_component(c, parent)));
    let mut others = left.iter();
    match (parent.selectors(), left.iter().position(is_nesting)) {
        ([only], Some(at)) if splice => {
            let (subject, rest) = matching::split_compound(&only.components);
            components.extend(subject.iter().cloned());
            components.extend(
                others
                    .by_ref()
                    .take(at)
                    .map(|c| resolve_component(c, parent)),
            );
            others.next();
            components.extend(others.map(|c| resolve_component(c, parent)));
            components.extend(rest.iter().cloned());
        }
        _ => components.extend(others.map(|c| resolve_component(c, parent))),
    }
    Selector::new(components, shadow, selector.pseudo_element)
}

fn resolve_component(component: &Component, parent: &SelectorList) -> Component {
    let argument = |selector: &Selector| Box::new(resolve(selector, parent, false));
    let nth = |nth: &Nth| {
        Box::new(Nth {
            anb: nth.anb,
            of: nth.of.as_ref().map(|list| resolve_list(list, parent)),
        })
    };
    let pc = match component {
        Component::Nesting => PseudoClass::Is(parent.clone()),
        Component::PseudoClass(pc) => match pc {
            PseudoClass::Not(list) => PseudoClass::Not(resolve_list(list, parent)),
            PseudoClass::Is(list) => PseudoClass::Is(resolve_list(list, parent)),
            PseudoClass::Where(list) => PseudoClass::Where(resolve_list(list, parent)),
            PseudoClass::NthChild(n) => PseudoClass::NthChild(nth(n)),
            PseudoClass::NthLastChild(n) => PseudoClass::NthLastChild(nth(n)),
            PseudoClass::Has(relative) => {
                // `:has()` in `:has()` matches nothing, also through `&` (Chromium 148).
                let is_has =
                    |c: &Component| matches!(c, Component::PseudoClass(PseudoClass::Has(_)));
                let mut parent = parent.clone();
                parent.selectors.retain(|s| count(s, &is_has) == 0);
                let inside = |r: &RelativeSelector| RelativeSelector {
                    combinator: r.combinator,
                    selector: resolve(&r.selector, &parent, false),
                };
                PseudoClass::Has(relative.iter().map(inside).collect())
            }
            PseudoClass::Host(Some(a)) => PseudoClass::Host(Some(argument(a))),
            PseudoClass::HostContext(a) => PseudoClass::HostContext(argument(a)),
            other => other.clone(),
        },
        other => return other.clone(),
    };
    Component::PseudoClass(pc)
}

/// Adds the `&` that a selector of a nested rule starts with: before its leading
/// combinator, or as the ancestor if the selector has no `&`.
///
/// <https://drafts.csswg.org/css-nesting-1/#syntax>
pub(super) fn imply_nesting(
    components: &mut Vec<Component>,
    shadow: Option<&ShadowPseudo>,
    leading: Option<Combinator>,
) {
    if leading.is_some() || !contains_nesting(components, shadow) {
        let combinator = leading.unwrap_or(Combinator::Descendant);
        components.push(Component::Combinator(combinator));
        components.push(Component::Nesting);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested(css: &str) -> SelectorList {
        SelectorList::parse_nested(&crate::parse_component_values(css)).unwrap()
    }

    fn resolved(parent: &str, css: &str) -> (String, String) {
        let parent = NestingParent::new(SelectorList::parse_str(parent).unwrap());
        let list = nested(css).nested_in(&parent);
        let list = list.unwrap();
        let specificity: Vec<String> = list.iter().map(|s| s.specificity().to_string()).collect();
        (list.to_string(), specificity.join(" "))
    }

    #[test]
    fn the_implied_nesting_selector() {
        for (css, expected) in [
            (".b", "& .b"),
            ("> .b", "& > .b"),
            ("+ .b, .c &, &", "& + .b, .c &, &"),
            ("div&", "div&"),
            ("&&", "&&"),
            (":is(.b, &)", ":is(.b, &)"),
            ("::before", "& ::before"),
            ("> & .c", "& > & .c"),
            (":has(> &)", ":has(> &)"),
        ] {
            assert_eq!(nested(css).to_string(), expected, "{css}");
        }
        for invalid in ["&div", "& >", "", ">", "&.b, %"] {
            let values = crate::parse_component_values(invalid);
            assert!(SelectorList::parse_nested(&values).is_err(), "{invalid}");
        }
        // Outside a nested rule, a leading combinator is not valid.
        assert!(SelectorList::parse_str("> a").is_err());
        assert_eq!(
            SelectorList::parse_str("& > a").unwrap().to_string(),
            "& > a"
        );
    }

    #[test]
    fn the_parent_replaces_the_nesting_selector() {
        for (parent, css, expected, specificity) in [
            (".a", ".b", ".a .b", "(0, 2, 0)"),
            ("nav > .a", "&:hover", "nav > .a:hover", "(0, 2, 1)"),
            ("nav .a", "&& + b", "nav .a:is(nav .a) + b", "(0, 2, 3)"),
            ("nav .a", ".c &", ".c :is(nav .a)", "(0, 2, 1)"),
            ("#a, .b", "& i", ":is(#a, .b) i", "(1, 0, 1)"),
            ("nav .a", ":not(&)", ":not(nav .a)", "(0, 1, 1)"),
            (
                "nav .a",
                "&:has(> &)",
                "nav .a:has(> :is(nav .a))",
                "(0, 2, 2)",
            ),
            (".a:has(b)", ".c:has(&)", ".c:has(:is())", "(0, 1, 0)"),
            ("p::before, .b", "&:hover", ".b:hover", "(0, 2, 0)"),
            ("p::before", "&:hover", ":is():hover", "(0, 1, 0)"),
        ] {
            let expected = (expected.to_owned(), specificity.to_owned());
            assert_eq!(resolved(parent, css), expected, "{parent} {{ {css} }}");
        }
    }

    #[test]
    fn the_growth_is_bounded() {
        let mut list = SelectorList::parse_str(".a, .b").unwrap();
        let child = nested("& &, &");
        let mut levels = 0;
        while let Some(next) = child.nested_in(&NestingParent::new(list.clone())) {
            list = next;
            levels += 1;
            assert!(levels < 64);
        }
        assert!(levels >= 5, "{levels}");
        assert!(list.total_components() <= MAX_RESOLVED_COMPONENTS);
    }
}
