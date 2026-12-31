//! The selectors of `@scope` (CSS Cascade 6): the implied `:scope` of the selectors
//! inside, and selectors without `:scope` that match at least the same elements.
//!
//! <https://drafts.csswg.org/css-cascade-6/#scoped-rules> (ADR 0201)
//!
//! In a scoped rule, `:scope` and `&` mean the scoping root; `&` adds no specificity.
//! Matching with a root takes a root, which depends on the element. The lookup tables,
//! the ancestor filter and the invalidation index of the style crate work without one:
//! they get [`ScopeSuperset`]s, where the selectors of the scope's start take the place
//! of the root.

use super::nesting::{contains_scope, count_components};
use super::{
    Combinator, Component, NestingParent, PseudoClass, Selector, SelectorList, ShadowPseudo,
    matching,
};

/// Selectors that match at least what the selectors of a scoped rule match with any
/// scoping root ([`SelectorList::scope_superset`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeSuperset {
    /// One selector for each of the rule, in the same order.
    pub selectors: SelectorList,
    /// For each selector, true if it lacks a part of the rule's selector: one where more
    /// roots mean fewer elements, such as `:not(:scope)`.
    pub reduced: Vec<bool>,
}

impl SelectorList {
    /// The list with the scoping root that each selector implies: before its leading
    /// combinator, or as the ancestor if the selector has no `:scope` and no `&`.
    /// <https://drafts.csswg.org/css-cascade-6/#scoped-selectors>
    #[must_use]
    pub fn implied_in_scope(&self) -> SelectorList {
        let selectors = self.iter().map(Selector::implied_in_scope).collect();
        SelectorList { selectors }
    }

    /// The selector `&`, which declarations directly in `@scope` have.
    pub fn scoping_root() -> SelectorList {
        SelectorList {
            selectors: vec![Selector::new(vec![Component::Nesting], None, None)],
        }
    }

    /// Selectors without `:scope` and `&` that match all elements that the list matches
    /// with one of `roots`, the selectors of the start of the scope, as the scoping root.
    /// `None` if they are too large ([`SelectorList::nested_in`]).
    pub fn scope_superset(&self, roots: &NestingParent) -> Option<ScopeSuperset> {
        let mut reduced = Vec::with_capacity(self.len());
        let selectors = self
            .iter()
            .map(|selector| {
                let mut lacks = false;
                let positive = positive_selector(selector, &mut lacks);
                reduced.push(lacks);
                positive
            })
            .collect();
        let selectors = SelectorList { selectors }.nested_in(roots)?;
        Some(ScopeSuperset { selectors, reduced })
    }
}

impl Selector {
    fn implied_in_scope(&self) -> Selector {
        let mut components = self.components.to_vec();
        match components.last() {
            Some(Component::Combinator(_)) => components.push(Component::Nesting),
            _ if contains_scope(&components, self.shadow.as_deref()) => {}
            _ => {
                components.push(Component::Combinator(Combinator::Descendant));
                components.push(Component::Nesting);
            }
        }
        Selector::new(
            components,
            self.shadow.as_deref().cloned(),
            self.pseudo_element,
        )
    }

    /// True if a compound of the selector, not an argument in one, is or has `:scope` or
    /// `&`: every match then has the scoping root as an element of the selector.
    pub fn requires_scoping_root(&self) -> bool {
        self.components.iter().any(is_scope)
    }

    /// True if the selector says of the scoping root only that a match is below it, as an
    /// implied `:scope` does: if it matches with one root, it matches with each root
    /// above that one.
    pub fn is_below_scoping_root(&self) -> bool {
        let [
            rest @ ..,
            Component::Combinator(Combinator::Descendant),
            root,
        ] = &*self.components
        else {
            return false;
        };
        is_scope(root) && !contains_scope(rest, self.shadow.as_deref())
    }

    /// The selector of the subjects of `self` that are below an element that `outer`
    /// (a selector without pseudo-elements) matches: the subject compound of `self` (the
    /// slot's or the host's with `::slotted()` and `::part()`) below `outer`.
    #[must_use]
    pub fn subject_below(&self, outer: &Selector) -> Selector {
        let mut components = matching::split_compound(&self.components).0.to_vec();
        components.push(Component::Combinator(Combinator::Descendant));
        components.extend(outer.components.iter().cloned());
        Selector::new(
            components,
            self.shadow.as_deref().cloned(),
            self.pseudo_element,
        )
    }
}

/// True for `:scope` and `&`.
pub(super) fn is_scope(component: &Component) -> bool {
    matches!(
        component,
        Component::Nesting | Component::PseudoClass(PseudoClass::Scope)
    )
}

/// `selector` with `&` for each `:scope`, and without the parts that can match fewer
/// elements when more elements are roots; `lacks` tells if there was one.
fn positive_selector(selector: &Selector, lacks: &mut bool) -> Selector {
    let shadow = selector.shadow.as_deref().map(|shadow| match shadow {
        ShadowPseudo::Slotted(argument) => ShadowPseudo::Slotted(positive(argument, lacks).into()),
        part @ ShadowPseudo::Part { .. } => part.clone(),
    });
    let components = positive(&selector.components, lacks);
    Selector::new(components, shadow, selector.pseudo_element)
}

fn positive(components: &[Component], lacks: &mut bool) -> Vec<Component> {
    let mut out = Vec::with_capacity(components.len());
    for component in components {
        if is_scope(component) {
            out.push(Component::Nesting);
            continue;
        }
        let Component::PseudoClass(pc) = component else {
            out.push(component.clone());
            continue;
        };
        if count_components(std::slice::from_ref(component), &is_scope) == 0 {
            out.push(component.clone());
            continue;
        }
        let mut inside = |list: &SelectorList| SelectorList {
            selectors: list.iter().map(|s| positive_selector(s, lacks)).collect(),
        };
        let kept = match pc {
            PseudoClass::Is(list) => Some(PseudoClass::Is(inside(list))),
            PseudoClass::Where(list) => Some(PseudoClass::Where(inside(list))),
            // In the argument, the host is an ordinary element, which the start's `:host`
            // does not match.
            PseudoClass::Host(_) | PseudoClass::HostContext(_) => {
                *lacks = true;
                Some(PseudoClass::Host(None))
            }
            // `:not()` and `:nth-child(of)` can match fewer elements. `:has()` loses the
            // roots that the start finds with a `:has()`.
            _ => {
                *lacks = true;
                None
            }
        };
        out.extend(kept.map(Component::PseudoClass));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scoped(css: &str) -> SelectorList {
        SelectorList::parse_scoped(&crate::parse_component_values(css)).unwrap()
    }

    #[test]
    fn scoped_selectors_show_as_written_and_imply_the_root() {
        for (css, text, implied, specificity) in [
            ("p", "p", "& p", "(0, 0, 1)"),
            (">p", "> p", "& > p", "(0, 0, 1)"),
            ("+ p, ~ .b i", "+ p, ~ .b i", "& + p, & ~ .b i", "(0, 0, 1)"),
            ("&", "&", "&", "(0, 0, 0)"),
            (":scope", ":scope", ":scope", "(0, 1, 0)"),
            (
                "html :scope p",
                "html :scope p",
                "html :scope p",
                "(0, 1, 2)",
            ),
            (":not(:scope)", ":not(:scope)", ":not(:scope)", "(0, 1, 0)"),
            (":is(&, p) i", ":is(&, p) i", ":is(&, p) i", "(0, 0, 2)"),
            ("> & p", "> & p", "& > & p", "(0, 0, 1)"),
            ("::before", "::before", "& ::before", "(0, 0, 1)"),
            ("> ::before", "> ::before", "& > ::before", "(0, 0, 1)"),
            (
                "::slotted(p)",
                "::slotted(p)",
                "& ::slotted(p)",
                "(0, 0, 2)",
            ),
        ] {
            let list = scoped(css);
            assert_eq!(list.to_string(), text, "{css}");
            let implied_list = list.implied_in_scope();
            assert_eq!(implied_list.to_string(), implied, "{css}");
            let first = implied_list.selectors()[0].specificity().to_string();
            assert_eq!(first, specificity, "{css}");
        }
        for invalid in ["> > p", ">", "", "p,", "p, %"] {
            let values = crate::parse_component_values(invalid);
            assert!(SelectorList::parse_scoped(&values).is_err(), "{invalid}");
        }
    }

    #[test]
    fn supersets_take_the_start_for_the_root() {
        let one = NestingParent::new(SelectorList::parse_str("nav .a").unwrap());
        let two = NestingParent::new(SelectorList::parse_str(".a:has(b), .c").unwrap());
        for (css, with_one, with_two, reduced) in [
            ("p", "nav .a p", ":is(.a:has(b), .c) p", false),
            (":scope", "nav .a", ":is(.a:has(b), .c)", false),
            (
                ".x &.y",
                ".x :is(nav .a).y",
                ".x :is(.a:has(b), .c).y",
                false,
            ),
            ("p:not(:scope, i)", "p", "p", true),
            (
                "p:not(i)",
                "nav .a p:not(i)",
                ":is(.a:has(b), .c) p:not(i)",
                false,
            ),
            (":is(p, i:has(&))", ":is(p, i)", ":is(p, i)", true),
            ("i:nth-child(2 of &) b", "i b", "i b", true),
            (":host(&) b", ":host b", ":host b", true),
        ] {
            let list = scoped(css).implied_in_scope();
            for (roots, expected) in [(&one, with_one), (&two, with_two)] {
                let superset = list.scope_superset(roots).unwrap();
                assert_eq!(superset.selectors.to_string(), expected, "{css}");
                assert_eq!(superset.reduced, [reduced], "{css}");
            }
        }
    }

    #[test]
    fn subjects_below_another_selector() {
        let list = scoped("b > .x:hover, .s::slotted(i), .p::part(q)::before");
        let outer = SelectorList::parse_str("nav > .e").unwrap();
        let outer = &outer.selectors()[0];
        let below = list.iter().map(|s| s.subject_below(outer).to_string());
        assert_eq!(
            below.collect::<Vec<_>>(),
            [
                "nav > .e .x:hover",
                "nav > .e .s::slotted(i)",
                "nav > .e .p::part(q)::before",
            ]
        );
    }
}
