# ADR 0074: CSS nesting

- Status: accepted (M28 step 1)
- Date: 2026-12-29
- Applies to: `crates/css/src/parser.rs`, `crates/css/src/stylesheet.rs`,
  `crates/css/src/selector/` (`nesting.rs`, `parse.rs`, `matching.rs`, `specificity.rs`,
  `display.rs`), `crates/style/src/stylist.rs`, `crates/style/src/cssom/`,
  `crates/web/idl/cssom.idl`, `crates/web/src/cssom_sheets.rs`
- Source of the design: the swb-macos fork (CONTRIBUTORS.md), commit `d790de38` (without its Fetch
  Metadata part), as at `71049cec`. The values are those of Chromium 148 on Linux.

## Context

[CSS Nesting 1](https://drafts.csswg.org/css-nesting-1/) is in all current browsers. New sheets of
sites and of CSS frameworks use it, and a browser that drops nested rules loses most of the styles
of such a sheet (jsfiddle.net, the fork's reason). swb parsed nested rules for error recovery and
dropped them.

The values below come from the probe file `tools/probes/css-nesting.json` (216 cases with 439
rows: the rule trees of 56 sheets and the serialization of 36 more, with `selectorText` and
`cssText`; 118 cases of computed styles (the cascade, specificity, error recovery, top-level `&`,
layers, containers); the changes of rules by scripts; `querySelector` and `CSS.supports`) and the case `css-nesting` of
`github-css.json`, run in Chromium 148 (three equal runs).
`crates/engine/tests/css_nesting.rs` checks every row against `crates/engine/tests/data/`.

## Decision

### 1. The model

- `StyleRule` has `rules: Vec<CssRule>`: the rules inside it, in source order. They are style
  rules, `@media`, `@supports`, `@container` and `@layer` blocks. Other at-rules inside a style
  rule are dropped.
- Declarations before the first nested rule belong to the rule. Declarations after a nested rule
  go to a `CssRule::NestedDeclarations` in `rules` (CSSOM `CSSNestedDeclarations`), so that the
  source order of the cascade holds. The same holds inside a conditional or layer rule that is in
  a style rule: its declarations are `NestedDeclarations` too (they apply to the parent's
  selectors).
- The parser keeps the selectors of a nested rule as written, with `&` as `Component::Nesting`.
  A nested selector that starts with a combinator or has no `&` gets an implied `& ` before it
  (`> .b` is `& > .b`, `.b` is `& .b`; `selectorText` shows `&`, as Chromium does).
- Error recovery is that of the declaration-first block parser (CSS Syntax): a rule that is not
  valid is dropped to its end, and the declarations around it stay. A `%{}` or an unknown pseudo
  class in a nested selector drops that rule only; an unclosed `@media (` takes the rest of the
  block, as in Chromium.
- The depth of blocks has the existing parser limit (`MAX_NESTING_DEPTH`): deeper blocks are
  skipped.

### 2. `&`

- Unresolved (a rule that is not nested), `&` matches what `:scope` matches (in a document: the
  root element) and adds no specificity. Chromium 148 gives the same for `&{...}`, `& .a`, `:is(&)`
  at the top level; the probe cases `style-top-amp-*` show that `html { }` beats `& { }`.
- Resolved, `&` is `:is(<parent selectors>)`, so its specificity is the largest in the list
  (probes `style-spec-*`). The parent's selectors without a pseudo-element take part: `&` in a
  rule inside `.a::before` matches nothing (probe `style-pseudo-element-amp-after`).
- `:has()` inside `:has()` matches nothing, also through `&`.

### 3. Resolution

The parser keeps `&`; the stylist resolves it when it collects the rules
(`SelectorList::nested_in(&NestingParent)`), so that a change of the parent's `selectorText`
reaches the rules inside. When `&` is in the leftmost compound and the parent has one selector,
the compounds of the parent take its place (`.a .b { &:hover {} }` becomes `.a .b:hover`); the
lookup tables, the ancestor filter and the invalidation index know that form. Otherwise `&`
becomes `:is(<parent list>)`.

### 4. The cap

A resolved list has at most 2^14 components (simple selectors and combinators, with the
arguments of `:is()`, `:not()`, `:has()`), checked before it is built from the count of `&` and
the size of the parent. All resolved lists of one stylist together have at most 2^18 components
(`MAX_NESTED_COMPONENTS`). Past a cap, the rule and the nested rules after it are dropped, with one
`warn!` for each stylist. A short sheet can describe exponentially large selectors (`& &, &` at
30 levels); the hostile cases `css-nesting-*` (`tools/swbtools/hostile_cases/css_nesting.py`) cover
this.

### 5. The CSSOM

- `CSSStyleRule` has `cssRules`, `insertRule()` and `deleteRule()` as own members (Chromium 148:
  its prototype is `CSSRule.prototype`, not `CSSGroupingRule.prototype`); `CSSNestedDeclarations`
  has `style`.
- `selectorText` and `cssText` of nested rules show `&` as Chromium does; the `cssText` of a
  style rule with nested rules lists its declarations and then its rules, each on its own line.
- `insertRule()` on a style rule or on a group in one parses the text as one rule for that place:
  a style rule (also with a leading combinator), a conditional rule, or declarations without braces
  (they become a `CSSNestedDeclarations`). The errors are those of Chromium 148:
  `SyntaxError` for a text that is no rule (and for `@layer x;`), `HierarchyRequestError` for
  `@import`, `@font-face`, `@keyframes`, `@property` and for an `@layer` block (the parser takes
  an `@layer` block in a sheet, `insertRule` refuses it).
- A script that changes a rule reaches the stylist at the next style update, through the
  existing journal of CSSOM changes. The nested rules follow a change of the parent's selectors.
- `CSS.supports('selector(&)')`, `selector(& a)` and `selector(a &)` are true;
  `selector(> a)` is false. `querySelector`, `matches` and `closest` take `&` (the scope
  element, or the root element for `document`).

### 6. Not in this step

`@scope` (since ADR 0201) and `@starting-style` (swb does not have it). The `@nest` rule of the first drafts is
not valid in Chromium 148 and is dropped.

## Departures

- `insertRule('a{top:0}} b{')` and `insertRule('a{top:0} }')` on a style rule: Chromium takes the
  first rule and ignores the rest; swb answers `SyntaxError` (probe `script-insert-delete`,
  `DEPARTURES` of `css_nesting.rs`).
- `getComputedStyle(e, '::first-line')` and `'::selection'` give the element's own style in swb;
  Chromium gives the style of the pseudo-element. This is not a nesting departure (the probe has
  controls without nesting); it is listed so that the rows do not look like one.

## Consequences

- Pages that use nesting get their styles. The four boxes of the case `css-nesting` of
  `github-css.json`, three of which differed (the backlog item of M10), now match.
- CSS parse time of a page without nesting grew by about 2 % (GitHub fixture, stylesheets
  stage 85.6 to 87.6 ms): the parser looks for a nested rule after each declaration block item.
  Style time is the same within 1 %.
- A sheet can describe much more than it contains; the caps of section 4 bound the work.
