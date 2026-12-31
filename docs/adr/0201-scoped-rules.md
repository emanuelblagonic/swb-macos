# ADR 0201: `@scope`

- Status: accepted
- Date: 2026-12-31
- Continues: ADR 0074 (CSS nesting), ADR 0036 section 5 (styles of shadow trees), ADR 0042 and ADR 0197
  (restyles)

## Context

swb dropped `@scope` rules. A large shop puts the variables of its design in `@scope (:root) { :scope { … } }`,
so its pages had no colors, sizes or spaces. Browsers have had the rule since 2023, and the tools that write
style sheets use it now.

The specification (CSS Cascade 6) names the parts, but not all cases: what a scope inside a scope may start
at, whether a selector with `:scope` in an argument is relative, what a sheet in a shadow tree or an adopted
sheet starts at without a selector. These were measured in Chrome 159.

## Decision

### Two selectors for each rule

A scoped rule matches an element if its selector matches with one of the scoping roots above the element as
`:scope`. swb finds rules by the class, id or name in their subject, tests a filter of ancestors, and finds
what a change of the document can reach from the parts of the selectors (ADR 0042). All of this needs a selector that has a
meaning by itself, without a root.

So each scoped rule has two selectors:

- *The superset* (`css/src/selector/scope.rs`, `scope_superset`): `:scope` and `&` are replaced by the selectors of the scope's start, as
  a nested rule takes those of its parent. A part that can match less when more elements are roots, like
  `:not(:scope)`, is left out. This one is in the lookup tables, the filter and the index of changes. It matches at least the elements that
  the rule matches.
- *The selector itself* is tested on the elements that the superset matches, with one root after the other, the nearest first
  (`style/src/at_scope.rs`, `ScopeRoots::distance`). The first root that fits gives the number of steps for the cascade.

The alternative, to walk up from each element and collect the scopes that it is in before the lookup, costs
time on each element of a page, also for scopes that have nothing to do with it.

### The roots of an element

`ScopeRoots` keeps for each scope and element that was asked for the list of the roots of the scopes that the element is in. It
follows from the list of the parent: the element itself is added if the start matches it, and a root goes
if the end matches the element with that root. The list of the parent is shared if nothing changes. The two supersets, of the start and of the
end, are tested first, once, so the tests with each root run only where one can succeed. A list has at most 256 roots, the nearest
ones, and all lists together 2,097,152 nodes; then those that were not used of late go.

The superset names all starts of the scope, so with many starts its test takes longer than to look up the roots of the element, which
all rules of the scope have in common. From 32 parts on, the roots come first and the superset is not tested.

A root of an inner scope stays on the way down as long as one of the outer roots that it had is left. Only the roots at or below the
farthest outer root that went away are tested again. On a chain of 4,000 elements, each a root in two scopes in each other, the first version took
37 seconds.

### Which elements

- A selector without `:scope` or `&` is relative to the root (`:where(:scope) p`), and so is one that begins with a
  combinator. With `:scope` in it, also in an argument, it is not. The subject must be in the scope, which includes the root.
- `&` is the root with specificity 0, `:scope` has that of a class.
- The selectors of the end are relative in the same way. An element that one of them matches is out of the scope, with all below it.
- A scope in a scope starts at elements in the outer one, and an element is in the inner scope only while it is in the
  outer one *with a root under which the inner root is a root*. In a style rule, the start is a nested selector.
- Without a selector, the root is the parent of the `<style>` or `<link>` element. For a child of a shadow root and a sheet that a
  shadow root adopts it is the host. A sheet that the document adopts has none.
- Declarations directly in `@scope` belong to the root, with specificity 0. They are dropped in `@media` and the like inside it.

### Which rule wins

The steps up to the root count after the specificity and before the order of the rules; fewer steps win,
and rules without a scope come last. With scopes in each other only the inner one counts. The order is part of the
sort of the matching rules of an element, not of the order that the stylist computes ahead, so pages without
`@scope` do the same work as before.

### Changes of the document

An element that becomes a root or an end changes what is below it, and itself. The superset of a selector with `:scope` names the start already, as
a part that the subject is below. For the ends, for the starts that a selector without `:scope` does not name, and for the conditions that a
superset leaves out (`:not(:scope)`), each rule adds selectors to the index of changes only (`ScopedSelector::reach`): its subject below what
changes, for each scope around it.

These are as many as the selectors of the rule times those of its scopes. A rule list for which they have more than 256 parts gets a shared
list in their place (`SharedReach`): "any element below what changes", once for each scope. A change of a root then restyles all elements below it, not only the
subjects. The parts of all scoped rules of a stylist are limited to 1,048,576, and once half of them are used, all rules share. The rules in
`@scope` after that limit are ignored, with one warning. With 2,000 ends and 2,000 selectors this takes a few MB in place of 2 GB.

Sheets that differ in their implicit root have different rules (ADR 0198), and
shadow trees with the same sheets share a stylist only if they also agree in it (ADR 0036).

### Interface

`CSSScopeRule` with `start` and `end`, `insertRule` with the rules that are valid there, the `cssText` of Chrome, `@supports
at-rule(@scope)`.

## Departures

- In a shadow tree with the host as root, `::slotted(p)` and `& > p` match. Chrome 159 matches neither; it does match `::slotted(p)` in
  `@scope (.a)` and `> p` in place of `& > p`. The specification has no such exception.
- `@namespace` in `insertRule()` gives a `SyntaxError` in place of a `HierarchyRequestError`, as in all groups in swb.
- Chrome's own answer depends on what it styled before in about 2 % of random pages with scopes in scopes:
  a page parsed anew gives another result than the same page after a change. swb gives the result of the page that is parsed anew. The same holds for an
  end beside a changed element (`@scope (.a) to (.x ~ p)`): when an element gets the class `x`, Chrome keeps the old style of the `p`.

## Verification

- 103 cases with the values of Chrome, and 1,500 random documents against the definition written down without
  shortcuts (`style/src/cascade/at_scope_tests.rs`). 480 random pages gave the results of that definition in swb; Chrome differed in two.
- Random changes of documents and sheets with scopes against a full computation (`random_tests.rs`, `random_sheet_tests.rs`,
  `engine/tests/shadow_sheets.rs`, `document_sheets.rs`). The first version of these tests passed with parts of the code taken out: their
  selectors were too rare to match. They now have short selectors for scopes. Seven parts of `at_scope.rs` were taken out one after the other: some
  were still not missed by the random tests, so tests of their own cover the conditions on an outer root, the ends beside an element and the shared lists.
- The interface and the recovery from errors: `engine/tests/css_scope.rs`.
- Hostile pages: `tools/swbtools/hostile_cases/css_scope.py`.

## Consequences

- Outside of style rules a rule in `@media` or `@layer` does not end at `;` any more: in `@media all { a {}; b {} }`,
  `b` is lost, as in Chrome.
- Sheets on Linux act in the same way; the original drops `@scope`.
- `@starting-style` is still missing.
