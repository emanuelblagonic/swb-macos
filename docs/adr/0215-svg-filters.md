# ADR 0215: The `filter` element

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0023, ADR 0028 (feature 12c), ADR 0033

## Context

swb had the functions of the `filter` property (`blur()`, `drop-shadow()`, the color functions) but not its `url()`: a reference to a `filter` element
changed nothing. Pages use these elements for the shadows of map pins and charts, for duotone photos (`feColorMatrix`, `feComponentTransfer`), "gooey" menus,
paper and grain textures (`feTurbulence`) and for glass effects (`feDisplacementMap`).

## Decision

1. **Three forms of a filter.** The style has the reference (`FilterFunction::Url`). Layout reads the element once per document (`layout/src/svg/filter.rs`,
   `FilterDef`), as it does for masks, and places it for each element that uses it: the region and the subregions depend on the bounding box. The result,
   a `FilterGraph`, is a function in the list of the others, so the order of `url(#a) blur(2px) url(#b)` needs no code. Paint turns it into device px
   (`paint/src/filter/graph.rs`).
2. **The distances of a graph are in user units**, with a scale for each axis and an origin. The display list does not know the resolution, and the same graph serves
   a zoomed and a pinched page.
3. **Each step makes a picture of the size of the layer**, 8 bits per channel, in sRGB or in linear RGB. A step converts what it reads if the spaces differ, and a picture
   goes away after its last use. The layer covers only what the visible part needs: the steps say how far they read (`Graph::needs`).
4. **The budgets are those of the other filters** (ADR 0028): the pictures count as layers, each step has a cost per pixel. A filter that does not fit is left
   out. An element takes the steps of its filter from the limit of the copies (ADR 0194); a `filter` with more than 256 primitives has no effect.
5. **SVG elements get a filter group** in their drawing commands, inside the clip, the mask and the opacity. Where the element is turned or skewed, the group is in a
   transform group that holds the rest of the matrix, as Chrome filters in the axes of the element too. CSS functions on SVG elements
   use the same group: until now they had no effect there.
6. **The bounding box of an HTML box is its ink** (`paint/src/ink.rs`): Chrome takes what the box and its descendants paint, where the specification has the border box.
   The display list has no such areas while it is built, so a walk of the fragments finds them, with a limit of 1,000,000 fragments for all boxes.
7. **`feTurbulence` is the algorithm of the specification**, with its random numbers: the noise is the same in all browsers.
8. **`flood-color`, `flood-opacity`, `lighting-color` and `color-interpolation-filters`** are properties now.

## Measured in Chrome 159

322 drawings (`crates/engine/tests/svg_filters.rs` has points of them). What the specification does not say or says otherwise:

- Percentages refer to the viewport of the element that has the filter; for a box of HTML, to its border box.
- A filter without a primitive, or with a region without an area, hides an SVG element if it is its only function. In a list, and on HTML boxes, it has no effect.
- A missing `in`, a name that no earlier result has, `BackgroundImage` and `FillPaint` all mean the result before.
- The default subregion is the union of those of the inputs, also if they are smaller than the region.
- In a subtree with `display: none` a filter works, but the primitives have no style: `feFlood`, `feDropShadow` and the lights are left out, and the color space is sRGB unless
  the primitive has the attribute. Hidden `<svg style="display: none">` blocks with filters are common, so this shows.
- The radius of `feMorphology` is rounded to whole device px. `edgeMode` of `feGaussianBlur` has no effect.
- The region cuts the result of each primitive but `feTile`, which draws over the region if its subregion is larger. The tile is the subregion of the input as written.
- The noise of `feTurbulence` is half a user unit further right and down than the specification says; on boxes of HTML half a device px. With `stitchTiles` the tile
  begins at the origin of the user space, not at the subregion.
- The edge of the cone of a spot light fades over 0.016 of the cosine of its angle.
- With `primitiveUnits="objectBoundingBox"`, the `scale` of `feDisplacementMap` is a fraction of the width on both axes.
- For boxes of HTML the origin is rounded to whole device px before the region is placed. A region with a negative size leaves such a box unfiltered.
- SMIL animates the numbers of the primitives (`stdDeviation`, `baseFrequency`, `dx`, ...).

## Consequences

- Departures: a filter with an `feImage` has no effect; a `filter` on a `tspan` has none; the pieces of an inline box on several lines have a filter each, where Chrome
  takes their union; the content that an `<svg>` shows outside of its box does not count for the bounding box of that box; the reach of a `blur()` in the bounding box of an
  HTML box is not rounded to device px (up to 1 px); the ink of a `text-shadow` starts at the line box and not at the glyphs.
- The filter of a canvas (`ctx.filter = 'url(#a)'`) still has no effect.
