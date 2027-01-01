# ADR 0211: transitions of elements that enter and leave, and inert elements

- Status: accepted
- Date: 2026-12-31
- Continues: ADR 0044 (CSS animations), ADR 0037 (the top layer; it answers its open question 5)

## Context

A dialog that fades in needs a style to start from, because an element without a style before has no transition. A dialog that fades out has to stay in the top layer
until the transition ends. Pages do both with `@starting-style`, `transition-behavior: allow-discrete` and `overlay`. swb dropped the rule and took a closed dialog out of the top layer at
once, so dialogs, menus and popovers appeared and went without their animations.

An element that leaves is still on the screen and must not take clicks. In Chrome it is inert. swb had a flag for this (ADR 0037 section 7), but only modal dialogs set it; the `inert` attribute
did nothing, so a page behind a menu that the page itself made inert took clicks and the Tab key.

## Decision

1. **`@starting-style`** is a group rule with its interface `CSSStartingStyleRule`. The cascade gives an element two sets of winners when such a rule matches it: with and without these rules.
   The starting style is computed only when the element had no style, or was `display: none`, and has transitions. It inherits from the style that the parent has after the change.
2. **An element leaves the top layer in two steps.** A close or a hide takes it out of `TopLayerState::layer` at once: for scripts, `:modal`, the Escape key and inertness it is gone. It stays in
   `TopLayerState::drawn`, which the layout reads, as long as its computed `overlay` is `auto`. After each restyle the engine ends the removals of the others. An element that leaves the document goes at once.
   Only the browser sets `overlay`: declarations of a page are parsed and have no effect.
3. **A transition of `display` keeps the transitions of its element**, also while the value at the start is `none`. A style with `display: none` cancels the others, as before.
4. **The first style in a query container** starts nothing. A container gets its size from the layout, so its descendants are styled again after it, and that is not a change. The
   records know which elements got their first style in the update (`first_styles`).
5. **An element that leaves the document and comes back starts anew**, also in one task: its CSS animations begin again and its transitions are cancelled. Before, swb compared only the ends and saw no change.
   A script sees the end of the animations of a removed element at once, and `playState`, `pending` and `getTiming()` bring the styles up to date first, as in Chrome.
6. **`interactivity`** is an inherited property, and the `inert` attribute sets it to `inert` in the user-agent sheet, with `!important`, for all elements but those of SVG and MathML (the HTML in a
   `foreignObject` counts). `ComputedStyle::is_inert` is the state that hit tests, the
   focus and the selection read. It is set by a modal dialog, by `interactivity: inert`, and by the next point; only a modal dialog ends it for its descendants.
7. **An element that only a transition or an animation shows is inert**: its style without animations has `display: none`. This holds for all elements, not only for dialogs.
8. **A CSS animation of `display` does not show an element that was hidden before.** It starts only on an element that has a style. Animations of scripts do show it.
9. **The close of a dialog clears the focus if nothing had it before the dialog.** The standard gives the focus back only when there was one; Chrome clears it at once.

## An older error

A script that took an open modal dialog out of the document left the page without clicks: the change was not recorded, because the dialog was not in the document any more when the record was
read, and the root element kept its inert style until the next full restyle. The original has this error too. The record counts for elements outside of the document now.

## Measured

Chrome 159, headless, 800x600 (`crates/engine/tests/css_starting_style.rs`, `interactivity.rs`):

| Data (`crates/engine/tests/data/`) | What | Lines | Agree |
|---|---|---|---|
| `starting-style.txt`, `starting-style-more.txt` | which transitions start, from which values; rule objects | 106 | 101 |
| `transitions-in-containers.txt`, `animations-of-moved-elements.txt` | points 4 and 5 | 21 | 21 |
| `animation-state-reads.txt` | what each getter of an animation sees after a change | 120 | 112 |
| `dialogs-leaving.txt`, `dialogs-leaving-styles.txt` | boxes, `overlay`, backdrop, hit test, focus of dialogs and popovers | 34 | 33 |
| `hidden-shown-by-transition.txt`, `hidden-with-animation.txt` | points 7 and 8 | 22 | 21 |
| `inert.txt`, `inert-cascade.txt` | the attribute and the property | 46 | 46 |
| `overlay-and-inert.txt` | who sets `overlay`; `inert` on elements of SVG and MathML | 13 | 11 |
| `dialog-removed.txt`, `dialog-removed-queries.txt` | the older error | 41 | 41 |
| `focus-after-close.txt`, `focus-of-hidden.txt`, `focus-of-dialogs.txt` | `focus()` and the focus of hidden elements and dialogs | 81 | 79 |

## Departures

- Chrome takes the end value of a keyframe without that property from the starting style. swb takes it from the style after the change.
- swb does not lay out the HTML in a `foreignObject`, so a hit test finds the shape below it (until ADR 0225); elements of MathML have no `focus()`.
- `interpolate-size` is missing, so a height does not animate to `auto`.
- Contents that `content-visibility` skips have styles in swb, so their transitions start.
- Chrome keeps `user-select: text` of a modal dialog while the dialog leaves.
- `innerText` gives the contents of a closed `<details>` that a transition shows.
- The effect of a cancelled CSS animation has default times; in Chrome it keeps its own. Promises of animations that end in one update settle in the order of creation.
- A disabled element loses the focus at once (measured in Chromium 148). Chrome 159 takes it at the next frame.
