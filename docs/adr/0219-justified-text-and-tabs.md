# ADR 0219: Justified text and tab stops

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0077 (section 5)

## Context

`text-align: justify` aligned to the start, so news pages and papers with justified columns had ragged edges. The comparison of it with Chrome found a second gap: swb had no tab stops. A preserved tab had the width of a
missing glyph, 12 px at any place, and drew the box of a missing glyph. Code in `<pre>` with tabs was indented by a third of its depth, and columns did not line up. `tab-size` was parsed and had no effect.

## Decision

1. **A justified line is built twice.** The first pass gives its width as before. If the line is to be filled and has space left, `inline/justify.rs` finds the places where it may grow, and the second pass gives each
   place its part. Lines of other alignments do not pay for it. The places are not kept: shaped text is shared by the layouts of a paragraph at several widths.
2. **A tab is a text piece of its own without an advance** (`inline/shaping.rs`), and `inline/tabs.rs` gives its width for a place on the line. Nothing else can: the width depends on everything in front of it. A group of
   pieces that cannot break and has a tab is measured where it is placed, up to the width that is free; all other groups keep their one width.
3. **Text between tabs is shaped alone.** There is no kerning with a tab, and the rounding of widths to 1/64 px begins anew behind it.
4. **`tab-size` takes a length**, `text-justify` is a property (`distribute` is read as `inter-character`).

## Measured in Chrome 159

About 200 lines of text, and each of the characters up to U+2FFFF between two letters in a line to fill.

Justified lines:

- A line that wraps is filled, also in the middle of a word that `overflow-wrap` cuts. The last line and a line before a forced break are filled only with `text-align-last: justify`.
- The free space is divided by the number of places, without rounding. A space, a no-break space and a tab are a place at their end. Ideographs, kana, full-width forms, emoji and many symbols are a place at their end, and
  one at their start if the character in front is a letter or an atomic inline. Hangul, Thai and the wider spaces (U+2002 and others) are none.
- The last character of the line is no place at its end, but keeps the one at its start. White space at the end of a line is none.
- `text-justify: inter-character` makes every character a place, `none` no character. It is read from the style of each text.
- A line that `text-overflow` cuts is not filled; one that `-webkit-line-clamp` cuts is filled first.

Tabs:

- The stops are multiples of `tab-size`, from the content edge of the block container. A float or an indent moves the text and not the stops.
- A float that the line takes in behind a tab moves the tab, which stays as wide as it was.
- A number counts spaces of the **block container**, with its letter and word spacing; the number itself comes from the element with the tab.
- A stop that is nearer than half a space is skipped.
- In a justified or centered line the stops are those of the line before it is moved or filled.
- With `pre-wrap` tabs at the end of a line hang like spaces.

White space at the end of a line that ends at a forced break counts in the width of the line if it fits: with `text-align: right` the text then stands left of the edge.

CSS Text 3 leaves the places open and wants one at both sides of an ideograph. swb follows Chrome.

## Results

`crates/engine/tests/text_lines.rs` has 163 lines of text with the places of each word, or with tabs of each character. 152 are as in Chrome within 0.05 px. The other 11 have other causes, which the test names: `::first-line`,
text from right to left, `zoom`, and the rects of text that an ellipsis hides.

## Consequences

- The code is shared, so justified text and tabs change on Linux as well.
- `text-wrap: balance` and `pretty` acted only if no float came before the paragraph in its formatting context, on most pages never. They act now below the last float, and beside floats with the rules of ADR 0221.
- A list marker inside its item is no place to grow. In Chrome it is one.
