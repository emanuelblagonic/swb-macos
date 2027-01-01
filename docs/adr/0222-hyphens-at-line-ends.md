# ADR 0222: Hyphens at the ends of lines

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0006 ("Not done: the hyphen…"), ADR 0221

## Context

A line may end behind a soft hyphen (U+00AD, `&shy;`), and then shows a hyphen. swb broke the lines there but drew none, so a long word of a German or Croatian page looked like two words. CSS Text 3 §5.4 says that the hyphen
is shown, and CSS Text 4 that `hyphenate-character` selects it. Which lines may end there when the hyphen does not fit, and how the plans of `text-wrap` see it, is open. It was measured in Chrome 159.

## Decision

1. **The hyphen takes space.** A line may end behind a soft hyphen only if the text fits with its hyphen, without the tolerance of other text. If it does not fit, the line goes on up to a later end that fits, or else ends at an
   earlier one. If no end fits, it takes the first one and is too wide. The smallest content width counts the hyphen too.
2. **The hyphen has the font of the text item that holds the U+00AD**, without its letter spacing. It is U+2010, or `-` if the first font does not have that, or the string of `hyphenate-character` (at most 64 characters). It is a
   text fragment of its own behind the text, inside the end edges of its inline box (`crates/layout/src/inline/hyphen.rs`).
3. **Ranges see it.** A range that touches the offset behind the U+00AD has the rectangle of the hyphen as an additional one. The text of a selection does not change.
4. **No hyphen**: with `hyphens: none`, in text that does not wrap, in front of a forced break, and if the next element starts with a space or the next character is U+200B. A space in the same element does not take it away.
5. **Characters without a glyph get no letter spacing** (U+00AD, U+200B to U+200F, U+2060 to U+206F and others), also in text without hyphens.
6. **`word-break: break-all` does not break in front of a U+00AD.** The tables of the break classes (ADR 0006) say otherwise for Chromium 148 and stay as they are; the rule is in `inline/breaks.rs`.
7. **`text-wrap` avoids hyphens.** In `balance` and `pretty` a hyphen costs 40 px² for each px of the width, and in `pretty` the one in front of the last line four times that. `pretty` acts also if the last two line ends
   before the last line are hyphens. A last line that has only parts of one word counts as one word for the cost, but not for the question whether `pretty` acts.
8. **A hyphen behind the last character of an element is not known to the plan.** Chrome does not count its width or a cost, and then does not draw it on the planned line. swb draws it: the two parts of the word would look like
   two words.

## Results

`crates/engine/tests/soft_hyphens.rs` holds 211 answers; 204 are as in Chrome. Six of the others are plans of `text-wrap`, one is the rectangle of an `ß` in capitals on two lines. The costs of decision 7 are a fit, not the rule of Chrome: of 3,000 random paragraphs with words of many parts,
99 % break as in Chrome with `balance` and 98 % with `pretty`. The times when `pretty` acts are certain: 7 of 4,000 paragraphs differ. Without soft hyphens nothing changed in the 12,000 paragraphs of ADR 0221.

## Consequences

- The code is shared, so it acts on Linux as well.
- `hyphens: auto` needs a dictionary for each language: ADR 0223 (macOS only).
- A control character in `hyphenate-character` is an empty space. Chrome draws it about 5 px wide in another font, swb one character wide.
- The work is bounded: a line looks for a later end in at most 256 groups. 600,000 soft hyphens in six blocks take 0.7 s.
