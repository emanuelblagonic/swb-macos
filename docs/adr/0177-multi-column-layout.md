# ADR 0177: Multi-column layout

- Status: accepted (2026-12-23), replaced on 2026-12-31 by [ADR 0079](0079-multi-column-layout.md) of the
  original, which took this design and its code and went on from them; it amended ADR 0010, 0015, 0016, 0017 (no fragmentation there) and
  ADR 0175 section 9 (`break-*`, `orphans` and `widows` now act)
- Applies to: `crates/style`, `crates/layout`, `crates/paint`, `crates/engine`, `crates/web`

## Context

swb laid out a multi-column container as one column. Reference lists (Wikipedia), galleries and
long lists of links use columns. Columns are the first case in swb in which one block-level box
is in several places (CSS Fragmentation 3). The numbers below are black-box measurements in
Chrome 159 (headless, macOS); the tests hold them.

## Decision

1. **A strip, then a slicer** (`layout/src/columns/`). The container lays out its content once,
   as one column of the used width without an end. The result is an ordinary fragment tree, the
   strip. Then the slicer cuts the strip into columns. No other formatting context knows about
   columns; while a layout is in a strip, blocks record what the strip needs for the cuts (the
   line boxes, the margins, if the height is fixed). A page without columns records nothing.
2. **A box in several columns is several fragments.** Each piece is a `BoxFragment` with the
   same node, as an inline box over several lines already is. It is a child of the piece of its
   parent in that column. There is no box for a column. Each piece has a `Slice`: its index, the
   list of all pieces (offset, height, origin; shared), and the borders and padding of the
   whole box. `Slice::whole_box` gives the box as if it were not cut. So a reader that looks at
   all fragments of a node is right without a change, and a reader that needs the whole box
   asks the slice.
3. **Breaks** (`flow.rs`, `facts.rs`, `split.rs`, `slice.rs`). Breaks are between lines (with
   `orphans` and `widows`), between block siblings, between table rows, flex lines and grid rows,
   and in the empty space of a box with a fixed height. Replaced elements, scroll containers and
   inline-level boxes do not break. Items side by side (cells, flex items, grid items, floats)
   break each for itself, and the row is as high as the highest one. A margin at a break goes,
   except after a forced break. `break-before`, `-after` and `-inside` act for columns; a value
   for pages does nothing.
4. **Balancing** (`balance.rs`). The first guess is the content height divided by the number of
   columns, but at least the highest part that cannot break. A walk over the strip counts the
   columns at that height without making fragments and gives the least amount by which some column
   was too short; the next guess adds it. After a fixed number of steps the search goes on by
   halves. So it ends after at most about 42 walks, each linear in the content.
5. **`column-span: all`.** A spanner is laid out at the width of the container, and takes no
   height in the strip. It cuts the strip in parts; the slicer balances each part. A spanner in
   a nested block that is not a formatting context of its own cuts that block too.
6. **Absolutely positioned boxes** are placed after the cuts, in the coordinates of the whole
   containing block. Then the same slicer cuts them at the ends of its pieces. Each piece goes
   into the piece of the containing block in its column, so that the paint order is right.
7. **Paint** (`paint/src/display_list/builder/columns.rs`). `box-decoration-break: slice`: a piece
   of a box with a background image, a radius, a shadow or a border that is not solid paints
   the whole box in a clip that ends at the breaks. The other boxes paint each piece alone. As
   measured in Chrome: an overflow clip, an outline and a border image are those of each piece;
   the reference box of a `clip-path` starts at the piece and has the size of the whole box; a
   transform turns each piece about its own box. The rules between the columns are rectangles
   of the container; paint reads their style and color, so a change of the color needs no layout.
8. **Scripts.** `getClientRects` lists the pieces, `getBoundingClientRect` their union.
   `offsetLeft` and `offsetTop` are those of the first piece, `offsetWidth` and `offsetHeight`
   those of the union. `clientWidth`, `clientHeight`, `getComputedStyle` and `ResizeObserver` see
   the whole box as if it were not cut. `IntersectionObserver` takes the place of the first piece
   with the size of the whole box.
9. **Limits.** At most 10,000 columns in a container (the last one takes the rest), 200,000
   additional fragments in a layout pass, and 4,000,000 boxes, children and lines that the walks of balancing visit; a box that a
   spanner divides counts as 100 of them. Of containers in each other, the fifth and deeper ones
   have one column (the review found small nested pages that took over a minute). Behind a limit
   the content stays in the column in which it is, and a spanner does not span.

Cost (debug build, against the same content in one column): 5,000 references 240 ms (226 ms), one
paragraph of 50,000 words 59 ms (46 ms), containers nested 12 deep 293 ms (276 ms).

## Alternatives

- **Break tokens**: each formatting context lays out until the end of a column and gives a token
  with which the next column goes on. This follows the model of the specification. It makes text
  beside floats right after a break and allows columns of different widths, but changes each
  formatting context (block, inline, table, flex, grid, floats), the layout cache and its keys;
  and balancing would run a layout for each guess.
- **One fragment with a list of rectangles**, or a strip that paint moves into columns: the tree
  stays as it is, but each reader (paint, hit testing, selection, scrolling, damage, scripts)
  needs a map from the strip to the page, and forgets it silently.

## Departures from Chrome

- Lines beside a float do not change when a break moves the float or the lines.
- The insets of an absolutely positioned box do not reach a row of columns before a spanner, and
  the box does not go on in a column in which its containing block has no piece.
- An inline box around blocks has no empty pieces in `getClientRects`.
- Chrome 159 leaves out the mask of a box in several columns; swb masks the whole box.
- `getClientRects` of a transformed box in several columns gives what is painted; Chrome gives
  other rectangles.
- `scrollIntoView({block: 'center'})` takes the middle of the union of the pieces.
- `scrollHeight` of a box that does not scroll leaves out content that overflows its last piece.
- `column-rule: none` serializes as `none` (Chrome: `medium`).
- `break-inside: avoid` on boxes higher than a column, and chains of `avoid`, can break in another
  place. Of 304 random pages made to be hard, 72 differ; of 400 like real pages, 1.

The tests name each case that differs (`layout/src/columns/tests.rs`).

## Not done

`box-decoration-break: clone`, repeated table headers, `column-height` and `column-wrap`,
printing.
