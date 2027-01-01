# ADR 0218: The lines of `text-decoration`

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0006, ADR 0046, ADR 0217

## Context

swb drew an underline as one solid bar, a little too low, through the tails of `g` and `p`, and its thickness was that of 12 px text on a screen with one pixel for a px. The properties
`text-decoration-style`, `-thickness` and `-skip-ink`, `text-underline-offset` and `text-underline-position` changed nothing. Nearly every page has links, and design systems set the offset and the thickness of
their underlines: this was the most frequent difference to Chrome that a reader can see.

## Decision

1. **The properties are computed and reported.** `text-decoration-thickness` is in `RareStyle`, the three inherited ones are in `RareInheritedStyle` (`style/src/properties/decoration.rs`). A change of one of
   them paints anew and does not lay out. `text-decoration` takes the thickness too.
2. **Layout gives paint what it cannot know**: `BoxFragment::decoration_base` has the baseline, the ascent, the place under the text and the font's own underline of the box that asks for lines, and
   `TextFragment::root` has the same for the block around a text. A list marker outside of its item has none, and so no lines. An underline belongs to the line and so has one height for texts of different sizes. The other two lines follow each text.
3. **Paint computes the lines in device pixels** (`paint/src/display_list/builder/decoration.rs`). Chrome rounds the rows of a line to whole pixels, so a rule in px would be wrong on one of the two kinds of screens.
   One line of text with its decorations is one piece of work: shadows first, then under- and overlines, the glyphs, and the line through the text.
4. **Gaps around letters come from the outlines** (`text/src/ink.rs`): the columns that a glyph has in the band of the line, kept by font, size, glyph and band. Ideographs make no gap with `auto`.
   The joining of gaps is shared by HTML and SVG (`layout/src/decoration.rs`).
5. **Dotted, dashed and wavy lines are paths** in a clip, with a limit for the number of waves between two gaps. A part with more is straight.
6. **SVG text has the same gaps and thickness**, with limits for the lines and for the segments that one text may look at. Its lines are always solid or double (see "Known differences").
7. **Only the lines of the 64 nearest ancestors are drawn**, and at most 8 that are equal and opaque: each ancestor draws its own line, and a page can nest thousands of them around a long text.

## Measured in Chrome 159

About 400 drawings at two pixels for a px, and 1,600 rows of pixels at one and two. With t the thickness in device pixels (a tenth of the font size for `auto`, not rounded; a given length is rounded and at
least 1), and rows that begin at the nearest whole pixel and are ⌊t⌋ high:

- **Underline**: ⌈t/2⌉ below the baseline, or `text-underline-offset` below it. `from-font` takes the place and the thickness of the font, and `under` begins one pixel below the line's text.
- **Overline**: on top of the text. **Line through**: its middle is a third of the ascent of the element with the line above the baseline of each text.
- **Double**: the second line is t + 1 further out, and for a line through, below.
- **Dots and dashes** begin and end at whole pixels. Solid lines and waves end where the text ends, with a soft edge. A wave has the period 2·⌊2t + 1⌋ + 1 and is cut off at the ends of the text.
- **Gaps** are as wide as the ink between the first and the last row of the line, plus t on both sides (13 pixels at most), rounded. They count for both lines of `double`, and a line through has none. The inner element
  decides about `skip-ink`, not the element with the line.
- **Shadows**: those of all texts of a line and of their under- and overlines are below everything else. The shadow of a line through is above the glyphs. A transparent line has a shadow.
- **Color**: with a text stroke, `currentcolor` is the color of the stroke.
- **A block in an inline box** has the underline of that box, with its own font size. Floats and inline blocks do not.
- **SVG**: the offset, the position, `skip-ink: none` and the color are ignored. A thickness in px does not grow with the `viewBox`.

Some of it is not what CSS Text Decoration 4 says (the color with a stroke, the properties that SVG ignores). swb follows Chrome.

## Results

359 of 396 drawings of HTML and 73 of 96 of SVG are as in Chrome. `crates/engine/tests/text_decoration.rs` keeps 4,460 points of them. What is left is listed in the backlog: soft edges of round dots and waves, the weight of synthetic bold, missing features in the same drawing
(`<ruby>`, `<legend>` in the border), and the known differences below.

## Known differences

- Lines in SVG text that are dotted, dashed or wavy are solid.
- Chrome draws the shadow of a line in SVG text twice, at the offset and at two times the offset. swb draws it once.
- The height of a line through a text with a fallback font is up to 1.5 px lower than in Chrome.

## Consequences

- The code is shared, so the lines change on Linux as well. All underlines move by up to two pixels and have gaps.
- The gaps are computed for each text with a line, once for all lines in the same rows. The columns of ink of each glyph are kept for the next frame.
