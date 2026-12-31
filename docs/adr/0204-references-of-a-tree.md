# ADR 0204: references to SVG elements belong to a tree

Status: accepted (2026-12-31), amends ADR 0194

## Context

`fill`, `stroke`, `clip-path` and `mask` refer to an SVG element with `url(#id)`, and a
`use` element or a gradient does so with `href`. swb looked every `id` up in the document
(ADR 0194). Many sites build their pages from web components: each has a shadow tree with
its own icon, and the gradient, the mask or the symbol of the icon is in that tree. swb did
not find them. An icon with a mask was a white square, one with a gradient was invisible, and
a `use` element drew nothing. If the document had an element with the same `id`, swb took it.

The specification says that a reference with an `id` belongs to the tree of its declaration
([CSS Shadow 1, tree-scoped references](https://drafts.csswg.org/css-shadow-1/#shadow-names)),
but leaves open what each property does. We measured Chrome 159: 29 kinds of reference in a
shadow tree without the definitions, in one with them, and in one inside another.

## Decision

1. **A reference in a computed style has its tree** (`swb_style::TreeReference`): the text of
   the `url()` and the root of the tree, the document or a shadow root. The tree is that of the
   element on which the property is declared, wherever the rule is: a sheet of the shadow tree,
   the `style` attribute, a presentation attribute, `::before`. For `:host` and `::slotted()` it
   is the tree of the host and of the slotted element, for `::part()` the tree of the part.
   This is what Chrome does; the specification asks for the tree of the rule.
2. **An element that inherits a reference inherits its tree.** The cascade gives a tree only to
   references that have none (`ComputedStyle::enter_tree`), and inherited ones have one. So
   `fill: url(#g)` on a host paints the shapes in its shadow tree with the gradient of the
   document.
3. **There is no second lookup in the document.** A missing element is missing also if the
   document has one with that `id`.
4. **Styles with a reference are not shared** between elements through the cache of the cascade:
   its key does not have the tree, and components with the same sheet have equal rules.
5. **`use` elements in shadow trees have copies.** The pass that makes them goes through the
   shadow trees too, and looks up the `id` and matches the rules in the tree of the `use`
   element. The `href` of a gradient or a pattern refers to the tree of that element.
6. **Layout and paint use the reference with its tree as the key** of the definitions that they
   read. The `id`s of a tree are read once in a layout, when the first reference needs them, so
   the work is linear in the size of the trees.

## Consequences

- Icons in web components show as in Chrome.
- The `id`s of the document cannot reach into a component any more, and a component does not
  reach out, as for scripts and selectors.
- `getComputedStyle` gives the text of the reference as before.
- Left for later (backlog): `marker`, which swb does not have in inline SVG, and references with
  the full address of the page (`url(https://…/page#id)`).
