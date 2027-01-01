# ADR 0050: SVG text and stroke dashes in inline SVG

- Status: accepted (2026-12-04); ADR 0217 replaces what it says about text
- Date: 2026-12-04

## Context

The clock of target 11 (senko.net/clock/) labels its markers with SVG
`<text>` (`ZG`, `TK`, `SF`: `font-size` 13, `text-anchor="middle"`,
`dominant-baseline="middle"`, in a group with the opposite rotation) and
draws its minute and second rings as circles with
`stroke-dasharray` = `stroke-dashoffset` = the circumference. ADR 0023 drew
no text, and gave tiny-skia a dash list that it sometimes refused. M17 step
1 measured Chromium 148 (`tools/probes/svg-text.json`, 55 cases, and
`svg-dash.json`, 96 cases; answers in `crates/engine/tests/data/`). The rules
below come from those measurements, SVG 2 chapter 11 (Text,
<https://svgwg.org/svg2-draft/text.html>) and chapter 13 (Painting).

## Decisions

### Text is a shape drawn as glyph outlines

A `<text>` element is a shape (`Geometry::Text`, `crates/layout/src/svg/text.rs`)
with its own style, `transform`, `opacity`, clip and hit shape. It draws
with the commands of any shape: `Fill` and `Stroke` of a path, so that
`fill`, `stroke`, `stroke-width`, dashes, `opacity`, transforms of the text
and its ancestors, `viewBox` scaling and the clip of the `<svg>` work as for
a path. No new display item exists; the raster change of this ADR is in
"Resolution of strokes" (and the culling of step 4c, ADR 0044 section 18).

The path is the outline of the glyphs. `swb_text` gets
`FontContext::glyph_outline` (unhinted, in px, y down, with the synthetic
oblique of the font; a synthetic bold is not applied). The text goes through
the stack of HTML text (ADR 0006): font selection with web fonts, itemization
with fallback, shaping with the features of the style, `letter-spacing` and
`word-spacing`. A glyph that is a color glyph or has no outline draws
nothing.

Outlines of the same fill rule differ a little from the glyph masks of HTML
text (the masks are filled at 4 times the resolution and averaged). On the
probe cases the ink of swb's text is about 2 % above Chromium's (HTML text
has the same difference) and the edges of the pixels differ by up to a quarter
of the coverage.

### Build, shape, place

- **Build** (`Builder::text_geometry`, with the box tree). The characters of
  the element and of its `<tspan>` and `<a>` children become `Piece`s: runs of
  characters of one element that no position list moves. White space is
  processed as SVG 2 §11.7.2 says: a run of white space is one space, the space
  at the start and the end of the text is dropped, a line feed and a tab are
  spaces; `xml:space="preserve"` and a `white-space-collapse` of `preserve` keep
  the spaces. The lists `x`, `y`, `dx` and `dy` of the element and of its
  `<tspan>`s give a character its own position; a list of a `<tspan>` starts at
  its first character, and the position of the innermost element wins.
- **Shape** (`SvgContent::with_text_shaped`, called by `layout_sized` with the font
  context of the layout). The content is copied with each text shaped: its
  advance, its outline with the origin at the pen position, and the
  ascent, descent and x-height of the primary font (rounded as for HTML
  text). A new layout shapes again, so that a web font that arrives gives new
  glyphs. The page's box tree is not changed.
- **Place** (`text::place`, when the commands are made). Percentages and the
  text chunks depend on the viewport, so the positions come last. A text
  chunk starts at the first piece and at each piece with an absolute `x` or
  `y`; `text-anchor` of its first piece moves the chunk by 0, half or all of
  its advance. `dominant-baseline` moves the baseline of the whole text down by
  the amount in the table; each piece is filled at its own origin with a
  translation.

| `dominant-baseline` | Baseline moves down by |
|---|---|
| `auto`, `alphabetic`, `use-script`, `no-change`, `reset-size` | 0 |
| `middle` | half the x-height (0.264 em in Liberation Sans) |
| `central` | (ascent - descent) / 2 |
| `hanging` | 0.8 ascent |
| `text-before-edge` | ascent |
| `text-after-edge`, `ideographic` | minus the descent |
| `mathematical` | half the ascent |

`text-top` and `text-bottom` are not values in Chromium 148 (they compute to
`auto`); the keyword type has none.

### Box and hit testing

The box of a piece is its advance wide and ascent plus descent tall (27 for
Liberation Sans 24 px: 22 above the baseline and 5 below, measured). The box
of the text is the union of the boxes of its pieces: `getBBox()`, the box
dump and `getBoundingClientRect()` use it. Hit testing uses the boxes of the
pieces as one path, with the `pointer-events` rules of shapes (a text with
`fill="none"` is hit only with `pointer-events: all`, measured).

### New properties and attributes

`text-anchor` (inherited), `dominant-baseline` and `vector-effect` (not
inherited) are keyword properties in `swb_style`. The presentation attributes
`font-family`, `font-size`, `font-style`, `font-weight`, `font-stretch`,
`letter-spacing`, `word-spacing`, `text-anchor`, `dominant-baseline` and
`vector-effect` map to them (a number without a unit in `font-size`,
`letter-spacing` and `word-spacing` is px; CSS wins over the attributes, the
`font` attribute does nothing, both measured).

### Stroke dashes

- **The list.** An odd count repeats the list to an even one; a sum of zero, a
  negative or invalid value, `none` and a list of up to 256 entries beyond
  that is a solid line (ADR 0023). The dashes follow user space, so a
  transform scales them.
- **`pathLength`** on a shape scales the dash lengths and the offset by the
  length of the path over `pathLength` (SVG 2 §8.9.2), also for the offset.
  It is ignored on `<text>`: the specification defines it for shapes only.
- **Opacity of text.** A `<text>` with `opacity` below 1 is always one
  group (a layer), also with one paint: its `<tspan>` pieces can have
  their own fill and stroke, and its glyphs can overlap (review of step 2).
- **`vector-effect: non-scaling-stroke`** makes the stroke in the space of the
  content box: the path goes there (`SvgPath::transformed`) and the width and
  the dashes stay in px.
- **Offsets.** `stroke-dashoffset` is the distance into the pattern at the start
  of the path: positive moves the pattern towards the start, a negative one
  away from it, and a value beyond the pattern wraps. tiny-skia does this.
  A circle and an ellipse start at 3 o'clock and go clockwise, a rectangle at
  its top left corner (`ellipse_segments`, `rect_path`: already right).
- **Resolution of strokes.** tiny-skia cuts the offset curves of a stroke at
  the scale of the transform (1 at the usual size): the ring of the clock (r
  85, width 3.5) had 3 % less ink than the exact area (Chromium 0.5 % less). The
  rasterizer now makes the outline of a stroke wider than a pixel at the
  scale of the transform, but at least at a resolution of 4
  (`stroke_outline`, `raster/path.rs`; the error falls to 0.06 %), and fills
  it. There is no upper limit: a small `viewBox` drawn large keeps the
  detail of its scale (review of step 2; a cap of 16 made a ring at scale
  1000 6 % too heavy). A hairline stays with tiny-skia. The dashes of a stroke are
  still cut at the scale of the transform: a finer measure of the curves moves
  the ends of the dashes away from Chromium's, whose measure of a circle is
  0.1 % short (`getTotalLength()` 690.461 for r = 110, 533.208 for r = 85).
  Chromium's dashes on a circle therefore end up to 0.2 px later in the
  clock's rings; swb does not copy the error.
- **Limit.** A stroke with more than 100,000 dashes is drawn solid (ADR 0023,
  `MAX_DASHES`): `stroke-dasharray="0.0001 0.0001"` on a long path or on text
  draws a solid line and logs one warning.

### Limits (hostile documents)

A document has at most 50,000 characters in `<text>` elements
(`MAX_TEXT_CHARS`, with a warning once), 1,000,000 outline segments in
one layout of one `<svg>` (`MAX_OUTLINE_SEGMENTS`: past it, the glyphs are not drawn), position
lists of at most 10,000 entries, `<tspan>`s nested at most 32 deep, and each
`<text>` counts as a shape (`MAX_SHAPES`). The font size is limited to 16,384
px for outlines. The hostile cases are in `tools/swbtools/hostile_cases/svg_text.py`.

### Not supported (departures; roadmap backlog)

`rotate`, `textLength` and `lengthAdjust`, `<textPath>`, text decoration,
`paint-order`, `baseline-shift`, `alignment-baseline`, `direction: rtl` (the
anchor is not reversed), `font-kerning`, synthetic bold, per-element
`dominant-baseline` (the first piece's font gives the baseline of the whole
text, also with spans of other sizes), a box for `<tspan>`, paint servers for
the fill of text (as for shapes), the text API of `SVGTextContentElement`
(`getComputedTextLength` and others), and text in SVG image files (resvg
has no fonts here). Chromium measures the font of text under a scaling
transform or a `viewBox` at the scaled size (the metrics round at the device
size), so `getBBox()` differs by up to a pixel there. Its box includes the
overhang of the ink of a glyph (italic `t`, `f`), swb's is the advance.

## Consequences

- The clock's labels draw and take part in the rotation of their groups.
- Text in inline SVG costs path rasterization, so the budgets of paths
  (ADR 0023) bound it; a page with many large glyphs is cut by the path work
  budget and the outline limit.
- `SvgContent` is copied once per box tree for a box that has text
  (`SvgContent::with_text_shaped`; the copy is the cache, ADR 0049 section 6).
  The first version of this ADR copied it for each layout.
- `Stroke` items of strokes wider than a pixel are made as outlines with
  finer curves: other targets with strokes of curves change by about a
  pixel of ink (`just snapshot`; `docs/milestone-records.md`, M17 "Step 2
  results").
