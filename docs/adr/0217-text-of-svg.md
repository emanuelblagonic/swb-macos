# ADR 0217: Text of SVG, in the page and in images

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0006, ADR 0011, ADR 0050, ADR 0071, ADR 0194

## Context

Inline SVG drew the outlines of its text as paths (ADR 0050). Charts came out a little too light beside the text of the page, and everything past a position and an anchor was missing: text on a path,
`textLength`, `rotate`, baselines of a span, underlines, and the methods with which chart libraries measure their labels. An SVG image in an `img` or a background had no text at all, because its library
has no fonts here (ADR 0011): the badges of a README were empty boxes.

## Decision

### Text in the page

1. **Layout places each character, as SVG 2 §11.5 says it** (`layout/src/svg/text/`): `collect.rs` takes the characters and what the attributes say about each, `shape.rs` shapes the runs, `line.rs` gives
   them their places in one line, and `place.rs` moves them (positions, `textLength`, anchors, the path). The result is a list of characters with a place, an angle and a stretch. Drawing, hits, boxes and the
   methods of scripts read that one list.
2. **The font has the size that is drawn.** Glyphs and metrics are those of the font size times the scale of the page and of the transform around the text (the root of half the sum of the squares of its
   matrix), divided by it again. So a label in a small `viewBox` has the sharpness and the widths of its size on the screen. Only what a system font does by its size (the optical size and the tracking of
   San Francisco) follows the font size of the style, without the transform (measured).
3. **Glyphs are drawn as those of HTML**: as masks with the smoothing of macOS, also turned and stretched ones, and strokes too. A mask has a matrix (`MaskStyle::turn`) and the cache keeps it. Text above 256
   device pixels, in perspective, or with a gradient is drawn as a path or through a group with the glyphs as its mask.
4. **The display list has one item for these glyphs** (`DisplayItem::SvgText`), with the exact bounds of their ink. The generous bounds of a line of HTML made the damaged part of an animated clock four times
   as large.

### Text in images

5. **swb draws an SVG image itself if `usvg` cannot draw it as a browser does** (`paint/src/svg/page.rs`): if it has text, a background or a border on the root element, or a style sheet with `@media`, `var()`
   and the like. The image is then a document of its own, in the "secure static mode" of SVG 2: it is parsed, styled, laid out and drawn with the code of the page, without scripts, without animations, and with nothing
   but `data:` URLs. All other images stay with `resvg`, which is faster for paths and has its own limits.
6. **Nothing of it is kept.** The cache of the drawings (ADR 0011) has the pixels; a new size lays the image out anew, because its media queries and percentages see that size.
7. **The images of a page share one font context** besides that of the page (`Glyphs::with_image_fonts`), which the first image with text makes. It has the fonts of the system and never the web fonts of the
   page, and it forgets the fonts of an image after each drawing. One image is drawn at a time.
8. **Every part of a drawing has a limit that its estimate knows** (`paint/src/svg/needs.rs`). The budgets of ADR 0011 (a drawing, a frame) act on the estimate before the drawing starts, so an image of another
   site cannot stop the page. The estimate reads the image with the rules of the drawing: a style sheet that one of them sees and the other does not would have no limit. An image and the images in it share what
   `usvg` counted (elements, path segments, pixels). It may use 50,000 characters, with the copies of `use`; 16 font faces with 32 MB together; 64 levels of elements; and four levels of images in images.
9. **The styles of an image count their steps** (`swb_style::compute_styles_within`): a rule that is tried on an element, an element that a selector looks at, a part of that selector, a declaration, a component
   value, and some bytes of text in values and attributes. An estimate from the texts of the selectors was tried first: it was 30 times too high for usual sheets and too low for some hostile ones. An image may take
   20,000 steps for each style sheet, and more for its elements and its length.
   **What its text and its styles paint is counted in the finished display list** (`paint/src/svg/paint_work.rs`), before the first pixel, with the weights of the estimate: glyphs with the boxes of their outlines and
   the masks that the cache does not have,
   their strokes and shadows, filters, groups and backgrounds that `usvg` never saw. Together they may take twice the estimate. An image that passes one of these limits is left to `resvg`, so without its text.
   The budget that the rasterizer has for the paths of a page (ADR 0023) is larger for such an image than what fits here: it leaves out single shapes when it ends, and a usual chart with 100 lines lost some.
10. **A new dependency:** `data-url` (MIT or Apache-2.0, from the `rust-url` project) in `swb-paint`. It was in the tree already, as a dependency of `usvg`.

### Text of HTML that changes with it

11. **`text-rendering: geometricPrecision` draws text without the thickening of macOS**, as `-webkit-font-smoothing: antialiased` does (ADR 0006), in HTML, SVG and canvases. All badges of a well-known
    service have it.
12. **Letter spacing turns common ligatures off** (CSS Text 3 §8.2 asks for it), on all systems.
13. **`-webkit-text-stroke` uses the lighter masks of strokes** on macOS.

## Measured in Chrome 159

About 1,000 answers of scripts and 200 drawings. What the specifications do not say or say otherwise:

- **Boxes.** A character is as wide as its advance, from the next lower 1/64 px to the next higher one, and as high as the rounded ascent and descent of the drawn size. `getBBox()` adds the ink of the glyphs,
  `getComputedTextLength()` does not. Kerning acts over the border of an element with the same font, and not over one with another size, weight or spacing, nor before an absolute position.
- **Decorations** come from `text`, `g` and the `<svg>`, not from the HTML around it, and have the fill and the stroke of the element that asks for them; `text-decoration-color` does nothing. With the
  thickness t, a tenth of the font size: an underline begins ceil(t / 2) below the baseline, a line through is centred a third of the ascent above it, and an overline ends at the ascent.
- **Shadows** follow the fill and not the stroke, and are opaque even if the fill is not. Their offsets turn with a turned character.
- **Weight on macOS.** A fill grows by up to 0.3 device pixels on each side, and moves up by as much. A stroke does not grow: its coverage spreads over thirds of a pixel, then a curve for the brightness of
  its color makes it lighter.
- **Baselines.** A turned text whose baseline is parallel to an axis stands on whole pixels. At other angles its glyphs stand on quarters of a pixel.
- **`xml:space`** sets `white-space`: `pre` for `preserve`, else `nowrap`.
- **The root of an SVG image** always has the size of the image: neither its `width` and `height` nor `!important` rules for them change that. Its media queries see that size, and its
  `device-pixel-ratio` is the scale that it is drawn at. An image without a `viewBox` stretches its content, but not the background and the border of the root element.
- **`style` elements** of an image act with the texts that they hold directly, if they have no `type`, an empty one or `text/css` in any case (without spaces around it), in the namespaces of SVG and HTML.

Tests: `crates/engine/tests/svg_text.rs` (1,018 answers), `crates/engine/tests/svg_text_dash.rs`, and the unit tests of `paint/src/svg/page.rs`.

## Consequences

- Of 39 test images with text, 33 are drawn as in Chrome; before, none.
- A turned or stroked glyph costs more than the path that it was: a page with 10,000 labels, each at an angle of its own, takes 4.5 s in place of 0.7 s without threads. Glyphs that are drawn again come from the
  cache. Turned masks above 1,024 pixels, and stroked ones above 8,192, have half the precision, which no comparison showed.
- "Hoefler Text" had the glyphs of "Hoefler Text Ornaments", also in HTML: macOS lists both under one family. The face with the name of the family comes first now.

Departures, in the backlog:

- No right-to-left order and no vertical text. `vertical-align` with a length, and `baseline-source`, do nothing on SVG text.
- Lines do not stop around the descenders of glyphs (HTML neither). No wavy, dotted or double lines.
- Text after a `textPath` without a length is farther on in Chrome. Characters on an arc are up to 0.27 px off. `getEndPositionOfChar()` of turned characters in a stretched text differs.
- Text in `defs` has answers in Chrome and none here.
- In images: animations do not run, `foreignObject` is missing (until ADR 0225), `opacity` on the root element acts on its background too, and `optimizeSpeed` is as `auto`.
