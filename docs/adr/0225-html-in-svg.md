# ADR 0225: HTML in SVG: the `foreignObject` element

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0190, ADR 0213, ADR 0217 and ADR 0219

## Context

A `foreignObject` holds HTML in a rectangle of an SVG drawing. Diagram tools write their labels with it, and pages that draw a part of themselves into a canvas make an SVG image of it. swb drew nothing there, and the HTML
had no boxes, no hits and no text for `innerText`.

## Decision

1. **The element is a shape and a box.** As a shape of the content of its `<svg>` it has its place in the order of painting, its bounding box and its groups (transform, opacity, clip path, mask, filter). As a box it is a block
   container of a given size that establishes a formatting context (`crates/layout/src/svg/html.rs`).
2. **The boxes belong to the replaced box of the `<svg>`** (`Replaced::html`). Layout of the `<svg>` lays them out, with sizes in the units of the SVG, and adds their fragments to its own. Each has the matrix from its units to the content
   box as its content (`BoxContent::SvgHtml`). Hit tests, geometry and scrolling treat it as a transform, and so needed few changes.
3. **Paint draws them from the walk over the shapes.** The walk calls a canvas for each `foreignObject`, and the builder of the display list paints the box there as a stacking context. So an opacity around it, a shape above it and a
   `z-index` inside it act as in Chrome.
4. **The style of the box is a copy** in which what acts on the shape is initial: transform, opacity, clip path, mask, filter, position, float, margins and sizes. The copies are kept for the next layout (`MadeStyles`), as those of ADR 0224,
   because the layout of the changed part compares styles by object.
5. **An SVG image with a `foreignObject` is drawn by swb itself**, as one with text (ADR 0217). Its HTML is part of the estimates and limits there. An `a` element in an SVG image is no link (`Document::without_links`).
6. **Rules of the user agent for SVG that would match HTML with the same names are hints**: `transform-origin`, `display` and `white-space` of `text`, color and lines of `a`. The style sheet of swb has no `@namespace`. Before, a link in a
   `foreignObject` had no color and no line.

## Measured in Chrome 159

- `x`, `y`, `width` and `height` are the geometry. The CSS properties act, `min-width`, `margin`, `float` and `position` do not. Padding and border are inside the size. Without a size there is no box to see, but the content still has boxes.
- `overflow` is `hidden` by default, and `visible`, `auto` and scrolling by scripts work.
- It is the containing block of absolutely and fixed positioned boxes in it, and their `offsetParent`.
- `getBoundingClientRect()` and `elementFromPoint()` follow the transforms of the SVG. `getBBox()` of the element is its rectangle; of a group around it, too.
- A `foreignObject` in a `pattern`, `mask` or `clipPath`, and the copy of a `use`, show no HTML.
- `::before` and `::after` show. `display: flex`, `grid` and `inline` lay out the content as `block` does.
- `innerText` takes the text of `text` elements, each on a line, and of the HTML in drawn `foreignObject` elements; loose text and `title` are not in it.
- An SVG element outside of an `<svg>` has no box, and nothing in it has one.
- A `viewBox` with a width or height below 1e-6 is as none. (1e-6 acts, 3e-7 does not.)

## Consequences

- The code is shared, so this changes Linux too.
- Departures: with a `filter` on the element Chrome places the region of the filter without `x` and `y`; and it never hits a `foreignObject` with a clip path, unless `x` and `y` are 0. swb does both in the coordinates of the drawing.
- `writing-mode: vertical-*` is not supported in swb at all. Form controls in the HTML of an SVG image are not drawn. `x.baseVal` and `width.baseVal` are missing, as for all elements of SVG.
- The caret moves by lines and words in the HTML and stops at its edges, and an edit acts only there, also if an editing host is around the SVG. Chrome goes on to the text around the `<svg>`.
- A selection with the mouse finds the text at its place without the transform, as in any transformed box of swb (backlog).
- A canvas with an SVG image that has a `foreignObject` stays readable for scripts, as HTML says. Chrome makes it unreadable unless the image has a `data:` URL. Nothing leaks in swb: such an image loads only `data:` URLs, and
  links in it have no state.
- `color: revert` on an SVG `a` gives the color of a link, because the rule is a hint.
- Each level of `svg` and `foreignObject` counts to the limit of the depth of boxes.
