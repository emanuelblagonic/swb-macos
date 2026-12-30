# ADR 0194: Gradients, patterns and masks of inline SVG

Status: accepted (2026-12-30)

## Context

Inline SVG had no paint servers: `fill="url(#id)"` painted the fallback color,
or nothing. It had no `<mask>`, ignored `<text>` in a `<clipPath>`, and boxes of
HTML ignored `clip-path: url(#id)` and `mask: url(#id)`. Pages use all of these.
On the page of a payment company, the "Sign in" button was a white box: its
label is a gradient that text clips.

## Decision

1. **A definition is read once and resolved for each use**, as a clip path is
   (ADR 0023). `layout/src/svg/references.rs` reads a gradient, a pattern or a
   mask when the box tree is built. The drawing commands of an element resolve it,
   because its bounding box and matrix are known only then. The content of a
   pattern or a mask is an `SvgContent` of its own, so it has everything that inline
   SVG has: text, `use`, and references to other definitions.
2. **A paint is a color, a gradient or a pattern** (`DrawPaint`) in the display
   list. A gradient becomes a shader of tiny-skia. The tile of a pattern is drawn
   once into a pixmap of whole pixels and repeated. A turned pattern is therefore
   sampled from an upright tile, as in Chromium.
3. **A mask is a mask layer** (ADR 0018) whose image is a list of drawing
   commands. So masks of SVG and of CSS have one implementation, with one budget
   and one cache.
4. **Text in a clip path** gives the outlines of its glyphs as one shape.
5. **Boxes of HTML.** While the box tree is built, it notes the styles that refer to
   a definition. `svg/effects.rs` then reads those definitions, and the fragment
   tree carries them to the painter (`FragmentTree::svg_effects`). The user space
   is the border box, which is also the bounding box. A paint-only change
   (ADR 0044 section 9) of an element inside an `<svg>` does not look at them.
6. **Percentages in a definition** refer to the viewport of the `<svg>` that the
   definition is in, not of the element that uses it (`svg/home.rs`, measured).
   Clip paths took the wrong one before.
7. **What the specifications leave open** follows measurements of Chrome 159; the
   module documentation of `references.rs` and `effects.rs` lists them. Two that
   surprise: a mask that does not exist has no effect on an SVG element and hides
   a box of HTML; any `clip-path` except `none` makes a stacking context, also one
   that refers to nothing.
8. **Limits.** A gradient has at most 256 stops, a chain of `href` 32 elements,
   nested references 8 levels. What the copies of masks and patterns draw is
   counted: 100,000 groups and shapes for the inline SVG of the document, with at
   most 1,024 uses of masks, and 100,000 for the boxes in one display list. The
   boxes are counted there because one box can be in thousands of fragments (lines,
   columns), each with its own commands. A box that needs more than what is left is
   drawn without its effect; the others keep theirs. What copies do not share
   counts too: the shapes of clip paths in them, and the paths that
   `non-scaling-stroke` makes anew. The outline of a text in a clip path is made
   once. Each child that is read counts as a path segment, because thousands of
   gradients can take their stops from one element. A pixel of a gradient
   or a pattern costs 2 to 16 times as much as one of a color in the budget of the
   rasterizer (measured). A tile has at most 4 Mpx.
9. **Far coordinates.** The hostile pages of this work found an older fault:
   tiny-skia calculates in fixed point, and a shape with points more than about
   5e8 px away made it panic, sometimes in a way that ends the process. One
   `<circle>` in a small `viewBox` was enough. `raster/far.rs` clips a path with a
   point more than 1e7 px away to the target before tiny-skia gets it. For a filled
   path the clip is exact: curves are cut finely where they are near the target, and
   a part beyond one side of it becomes a line. Such a stroke loses its dashes.

## Consequences

- `stop-color`, `stop-opacity` and `mask-type` are computed properties now; scripts
  see them and animations change them.
- Pictures of 142 cells match Chrome 159 at every compared point
  (`crates/engine/tests/svg_paint.rs`). A test changes the definitions with scripts
  in 21 ways and compares the page with one that is loaded in that state.
- A change of a definition's style lays out again: the paint-only path (ADR 0044
  section 9) does not follow references.
- Not done: `overflow` of a pattern, `color-interpolation`, `href` to another
  document, images (such as `linear-gradient()`) in `mask` of SVG elements, and the
  `<image>` element, which many exported drawings have inside a pattern.
