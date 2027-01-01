# ADR 0221: The breaks of `text-wrap: balance` and `pretty`

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0045 ("Balance and pretty")

## Context

The rules of ADR 0045 were fitted to 213 paragraphs of a few titles. They acted only without a float in the formatting context. When ADR 0219 let them act below floats, a heading beside a float broke after other words than
in Chrome. CSS Text 4 leaves the algorithm open, so the rules had to be measured again: about 12,000 paragraphs, most of them random, in Chrome 159, with and without floats.

## Decision

1. **The cost of a line is the square of its free space.** The breaks with the smallest sum are taken. Without floats this is the same as the smallest sum of the squares of the line widths.
2. **One word on the last line costs 10,000 px² in `balance`, 50,000 px² in `pretty`.** It is not forbidden, as ADR 0045 had it for `pretty`. The cost does not depend on the font size: the title of a page breaks in another way at
   112 px than at 56 px in half the width. A paragraph of three words or fewer has no such cost. A float at the start of the paragraph counts as a word here.
3. **The search keeps one best way to each break position**, with its number of lines. Which lines are beside a float follows from that number. An exact search over positions and numbers of lines gives other breaks than
   Chrome: 310 of 320 paragraphs agree, and with one way per position all 320.
4. **`balance`** takes a paragraph of two to six greedy lines, and not more lines than that. It works on the text in front of the first forced break, and with `-webkit-line-clamp` on the lines that show. The text after them
   has greedy breaks.
5. **`pretty`** acts on each paragraph between forced breaks, if its last greedy line is one word narrower than a third of the space there and it has four words or more. The last four lines break again, and the free space of the last
   line does not count.
6. **Each paragraph is planned at its own first line** (`crates/layout/src/inline/plan.rs`), after the floats in front of the content of that line are placed. Without floats it does not matter when the plan is made. Beside them,
   the place of the later lines must be known:
   - No float may follow in the text of the container. `balance` keeps the greedy breaks then, and `pretty` is planned at the first line behind the last float.
   - All lines that follow in the container must have one height, the one of the strut: no atomic inline, no larger text, no superscript. Else `balance` keeps the greedy breaks, and `pretty` is planned at the first line behind
     the last such group or below all floats.
   - `balance` needs one width beside the floats and no float below them, also not below the end of the paragraph. `pretty` breaks the lines again from the last of several widths on.
   - If a line goes below the floats because its first word does not fit beside them, the greedy breaks stay. If this is the first line of the container and the float is its own, `pretty` is planned at the second line.

Soft hyphens have rules of their own: ADR 0222.

## Update, 2027-01-01

Two rules came out of the measurements for hyphens (ADR 0223). Of two ways with the same cost, the one with the later break is taken. And the parts of a divided word are words of their own for the orphan of `pretty`. With them,
1,492 of 1,502 `balance` paragraphs with words that a dictionary divides break as in Chrome 159.

## Results

12,165 of 12,175 measured paragraphs break as in Chrome 159. `crates/engine/tests/text_wrap.rs` has 950 random paragraphs of 19 kinds; one differs, with a float in the middle of a `pretty` paragraph. The 213 paragraphs of ADR
0045, from Chromium 148, still agree.

## Consequences

- The code is shared, so headings break in other places on Linux as well.
- The work is bounded as before by 4,096 groups in a container and 256 on a line. The search is faster, because it has no dimension for the number of lines.
- Right-to-left text is not measured. In quirks mode swb takes the lines of a paragraph with inline boxes as uneven, because such a line can be lower than the strut; this is not measured either.
