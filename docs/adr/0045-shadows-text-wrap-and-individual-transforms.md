# ADR 0045: Shadows, text wrapping styles, individual transforms and corner shapes

- Status: accepted (2026-11-20); "Balance and pretty" amended by ADR 0221
- Date: 2026-11-20

## Context

The first view of videojs.org (M13 feature 2a) needs `box-shadow`,
`text-shadow`, `text-wrap: balance`, `-webkit-text-stroke`,
`translate`/`rotate`/`scale`, `isolation` and `corner-shape: squircle`, and an
inline SVG logo with `height: 100%` in a flex item. swb parsed none of them
(`CSS.supports('box-shadow', 'none')` was false). M13 feature 3 interpolates
these properties, so the computed values keep the form that the
specifications give. Every rule below comes from measurements in Chromium 148
(`tools/probes/css-videojs-2a.json`, `css-videojs-static.json`; three equal
runs; tests in `crates/automation/tests/videojs_static.rs`,
`crates/engine/tests/static_css_pixels.rs`, `crates/layout/src/inline/balance.rs`).

## Decisions

- **Computed values.** `box-shadow` and `text-shadow` are lists (`BoxShadow`,
  `TextShadow`: color, offsets, blur, spread, inset; `currentcolor` stays);
  `translate` is two length-percentages and a z length, `rotate` an axis and
  an angle in degrees, `scale` three factors; `corner-*-shape` is the
  parameter `k` of `superellipse(k)` (`squircle` 2, `bevel` 0, `scoop` -1,
  infinities for `square` and `notch`). `text-wrap-style` is a keyword. The
  serialization of `getComputedStyle` follows Chromium (`rotate: 0 0 1 90deg`
  is `90deg`, `2 0 0` is `x`, `scale: 2 2` is `2`, `thin` stroke is
  `0.333333px`, a shadow starts with the color and writes all lengths).
- **Individual transforms** apply before `transform`: the matrix is
  `translate(origin) * translate * rotate * scale * transform *
  translate(-origin)`. A value other than `none` (also an identity) makes a
  stacking context and a containing block, as `transform` does. A rotation
  around an axis other than z is projected to 2D (the upper left 2 x 2 of the
  3D matrix: `rotate: x 90deg` squashes the height to 0, as Chromium shows).
- **`text-wrap`** is the shorthand of `text-wrap-mode` and `text-wrap-style`.
- **`white-space`** is the shorthand of `white-space-collapse` (`collapse |
  preserve | preserve-breaks | break-spaces`) and `text-wrap-mode` (CSS Text
  4 §4.1). Each longhand wins in the cascade on its own and sets only its
  half of the one computed `ComputedStyle::white_space`, which has all eight
  pairs (`WhiteSpace::PreLineNowrap` and `BreakSpacesNowrap` are the two
  that have no CSS 2 keyword; their computed `white-space` is `preserve-breaks
  nowrap` and `break-spaces nowrap`, as in Chromium). `inherit` and `initial`
  of one longhand copy only its half. The grammar is Chromium 148's: a
  legacy keyword alone (`normal`, `pre`, `pre-wrap`, `pre-line`, `nowrap`,
  `break-spaces`), or `<white-space-collapse> || <text-wrap-mode>` with no
  legacy keyword inside; `preserve-spaces`, the trim keywords, `-moz-pre-wrap`
  and `-webkit-nowrap` are invalid. Measured: the cases `ws-*` of
  `tools/probes/css-videojs-2a.json` (the cascade of one element and of two
  rules, inheritance, the combinations, `element.style` and its `cssText`
  with `text-wrap`, `getComputedStyle`).
- **Balance and pretty** (`crates/layout/src/inline/balance.rs`). CSS Text 4
  leaves the algorithm open. The rules were fitted to 213 paragraph and
  width pairs of Chromium's line breaks and are not Chromium's algorithm.
  `balance`: a paragraph of 2 to 6 lines (greedy count; longer ones break as
  `auto`, as in Chromium) keeps its number of lines and breaks where the sum
  of the squares of the line widths is smallest. `pretty`: if the last greedy
  line is one word narrower than a third of the width, the last four lines
  break again with the smallest sum of the squares of the free space of the
  lines before the last, and a last line of two words or more. The planner
  works on the unbreakable groups of the line builder, per paragraph between
  forced breaks, with no floats; more than 4,096 groups in a paragraph or 256
  on a line are not planned (the work is bounded by their product). The plan
  is a list of line starts that `fill_line` obeys.
- **Shadows are display items built from existing groups** (ADR 0033,
  ADR 0023), no new rasterizer code (`crates/paint/src/box_shadow.rs`). A
  blur is a `blur()` filter group with half the blur radius as the standard
  deviation. An outer shadow is the rounded rectangle of the border box moved
  by the offsets and grown by the spread, in the blur group, inside an SVG
  clip group that excludes the border box (a path of both shapes, even-odd).
  The clip is left out if the box has an opaque background color (not with
  a `corner-shape`: the corners of the border box stay uncovered), and a
  shadow without blur that surrounds the box (offsets 0, spread not negative,
  the ring of Tailwind) is one even-odd path. An inner shadow is the even-odd
  path of a large rectangle and the "hole" (the padding box moved and
  shrunk), in a blur group, inside a clip to the padding box. The spread
  adjusts radii by the factor of CSS Backgrounds 3 §7.2. A text shadow is the
  text in the shadow color at the offset, in a blur group. All of them reuse
  the layer, filter-work and blur limits of ADR 0033: a group that does not
  fit draws without the blur. At most 64 shadows of a box or text fragment
  paint (the first ones; Chromium paints all, and a list of 10,000 shadows
  costs 10,000 layers).
- **Text stroke and fill.** `-webkit-text-stroke-width` and `-color` are
  inherited; the stroke is the stroked outline of each glyph
  (`FontContext::glyph_stroke_mask`, cached like the fill, miter joins)
  painted after the fill. `-webkit-text-fill-color` replaces `color` for the
  fill. `-webkit-text-stroke: red` has width 0 (as Chromium computes it).
  Work bound: the used width in paint is at most twice the font size (at
  least 16 px), and a width of 8,191 px or more paints no stroke. Chromium
  148 draws the stroke with a width up to 8,100 px (the ink of "Hi" at 30
  px grows by the width: 265 px wide at 240 px, a box of 2,400 px filled at
  4,000 px) and none from 8,191 px (probe rows `ink` and `pixels`,
  `text-stroke-limit`), so strokes wider than twice the font size are
  narrower in swb. Without the bound, 5,000 words with a 1,000 px stroke took
  9.4 s (a mask of (size + width)^2 pixels per glyph); now 0.1 s.
- **`corner-shape`** (`crates/paint/src/corner_shape.rs`): the outline of a
  box with superellipse corners is a polyline path (24 segments per
  corner; `|k|` above 16 is a square or a notch). Backgrounds (the color),
  uniform solid borders (the ring between two outlines) and the clip of
  `overflow` use it. Background images, gradients and non-uniform borders
  keep the rounded rectangle. The outer shadow of such a box has the
  shape of the box (the hole, and the shadow with radii grown by the
  spread). Chromium offsets the outline itself by the spread (measured:
  bevel, squircle and scoop); swb's shadow of a scoop has a slightly larger
  notch (the pixel at (12, 12) of the probe case `corner-shape-shadow`).
- **The logo.** The percentage height of a replaced child in the content
  sizes of a container (`intrinsic_height_base`) resolves against the
  container's definite content height, as Chromium does; an inline SVG
  with a viewBox and `height: 100%` gets its width from the ratio. A
  percentage `height` of the container itself resolves against the base of
  its parent (`pct-height-in-pct-height`), and a flex container's items
  get the container's definite height as the base.
- **`isolation: isolate`** makes a stacking context (`forms_stacking_context`);
  the isolated group of blended descendants already follows from ADR 0043.

## Departures and open points

- `calc()` in an angle (`rotate: calc(10deg + 5deg)`) is invalid (swb's
  `calc()` has no angles, as in `filter`).
- `element.style` serializes the specified shadow as written, not in
  Chromium's order (color first, trailing zeros dropped).
- Individual transform properties do not apply to SVG elements.
- The outer shadow of a box with an opaque background has no clip: at the
  anti-aliased corner pixel of a ring the color differs from Chromium's
  (246 against 207 of 255 at one pixel of the probe case).
- `text-shadow` does not apply to text decorations.
- The rules of balance and pretty come from paragraphs of Arial 16 px with
  words of different lengths. Measured later and equal to Chromium (cases
  `balance-*` and `pretty-inline`): inline boxes (`<b>`, padded `<i>`), an
  atomic inline, `text-align: center`, `text-indent`, `<br>`, a shrink-to-fit
  float, a flex item, and a float beside the paragraph (the plan does not
  apply with floats; the result equals Chromium's). Bidi text was not
  measured.

## Amendment (2026-12-09, M19 step 5b): a cache of filter results

Box shadows are blur filter groups (above), and a page that animates
elsewhere draws the same shadows again in every frame. Measured in the
strategy game in play (release, Xvfb, 1280 x 900, 15.5 frames a second,
render 52.8 ms): of the 52 ms of the page raster, the blur of the layers
took 27.4 ms, the composite of the four shadow layers 8.4 ms (tiny-skia's
blend, 3.8 ns for each pixel), the even-odd fill of the inner shadow's
shape 3.0 ms; the allocation of the layers 0.1 ms.

**The cache** (`crates/paint/src/raster/filter_cache.rs`, in the
`RasterCache` of ADR 0044 section 19) keeps the result of the steps of a
filter group (`filter::apply`) for the next raster. The level is the filter
group, not the box shadow: the key is the steps, the size of the layer and a
128-bit hash of the layer's pixels after the group's content is drawn into
it. Every input of the result is in the pixels (the shape, the radii, the
blur, the spread, the color, the device scale, the offset against the pixel
grid, the visible area, the part of a raster of parts), so a hit gives the
bytes that the steps give, with no list of inputs that can fall out of
step. The hash is four lanes of multiply and rotate over 8-byte words with
a 64-bit seed that is random for each cache, so a page cannot plan a
collision (the multipliers are the fractional parts of the square roots of
the primes 103 to 127: numbers with no structure, derived for swb);
the hashes of the four layers of the game (about 2.5 Mpx together) take 0.4
ms, the blurs 27.4 ms. A hit still draws the content (a fill) and allocates the layer,
so the budgets of the raster are charged as without the cache and a page
that runs out of a budget draws the same pixels.

**Bounds.** The filter results have their own limit, 48 MiB and 128
entries (the least recently used goes first), beside the 48 MiB of the
other entries; a result larger than 24 MiB is not kept; layers of fewer
than 4,096 pixels and groups of color steps only do not use the cache. A
result is kept on the second miss of its key (the last 256 misses, two for
each entry, are remembered by a fingerprint of the pixels and the steps;
another raster thread does not keep it a second time), so a shadow that
changes in every frame (an animated `box-shadow`, 10,000 boxes with
different shadows) keeps nothing and costs the hash of its layer (about 1.5 %
of the blur) and the key. `set_enabled(false)` and `clear()` act on the
filter results too (the oracles that compare a raster with and without the
cache). The counts are in `CacheStats` (`filter_*`) and the `--bench`
output.

**The composite** of a layer onto its surface (`raster/composite.rs`,
`blend_over`) is done in integers instead of by the blend pipeline: for
each channel `d' = min(255, s + (d * (255 - sa) + 127) / 255)`. The test
`blend_equals_draw_pixmap` compares it with `draw_pixmap` for every source
channel at every alpha over every backdrop channel (16.7 million
combinations, also with colors above the alpha), and
`blend_equals_draw_pixmap_in_a_clip` for places and clip rectangles of whole
pixels (which stand for the mask of 0 and 255 that the clip makes). It
replaces the draw of a filter group's layer inside a clip and the
composite of a plain layer (the gather of `source_over` is gone). A clip
that is not a rectangle of whole pixels still draws with the mask.

**Numbers** (strategy game in play, `rts-hold`: Begin expedition, then 30 s
without input; release, `gui-latency` frame log, the last 15 s):

| | before | cache | cache and composite |
|---|---|---|---|
| frames a second | 15.5 | 26.9 | 28.8 |
| interval median / p90 | 64.8 / 66.1 ms | 37.2 / 38.0 ms | 34.7 / 35.6 ms |
| render median | 52.6 ms | 26.1 ms | 20.9 ms |

The title with all chunks: 10.1 to 17.9 frames a second (render 87.2 to
44.5 ms). `rts-play`: 13.8 to 27.2 frames a second, input to the end of the
batch 106 to 54 ms (moves, median). Without any `box-shadow` the render is
14.7 ms (the step 5 measure), so 6 ms of the shadows are left: the fill of
the shadow shapes (3 ms; a cache by the items of the group would skip it,
but must charge the path work of the budgets), the allocation and copy of
the layers, the clip layers of the outer shadows and the hash.
