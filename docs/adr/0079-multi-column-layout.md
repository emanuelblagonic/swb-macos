# ADR 0079: Multi-column layout

- Status: accepted (M29 step 1: the properties, the layout and the limits; step 2: paint and the
  readers of the layout; step 3: the accuracy on 260 new pages, decisions 6 and 12 to 14)
- Date: 2026-12-31
- Applies to: `crates/style`, `crates/layout`, `crates/paint`, `crates/engine`, `crates/web`
- Amends: ADR 0010, 0015, 0016 and 0017 (they exclude fragmentation), ADR 0077 (`break-*`,
  `orphans` and `widows` had no effect), and ADR 0067 (the keyword table loses four rows)

## Context

swb laid out a multi-column container ([CSS Multicol 1](https://www.w3.org/TR/css-multicol-1/)) as
one column. Wikipedia sets its references in two columns at many window widths; galleries and long
lists of links use columns too. Columns are the first case in swb in which one block-level box is
in several places ([CSS Fragmentation 3](https://www.w3.org/TR/css-break-3/)).

The fork swb-macos has a complete implementation (its ADR 0177, commit 6dba543a). swb takes its
design and its code. The fork measured Chrome 159 on macOS; the numbers here are of Chromium 148
on Linux, and the tests hold them.

## Decision

1. **A strip, then a slicer** (`layout/src/columns/`). The container lays out its content once, as
   one column of the used width without an end: the strip, an ordinary fragment tree. Then the
   slicer cuts the finished fragments into columns. No other formatting context knows about
   columns. While a layout is in a strip (`LayoutContext::columns`), blocks record what the cuts
   need (`FlowInfo`: the line boxes, the rule for the height, the strip of a nested container). A
   page without columns records nothing.
2. **A box in several columns is several fragments.** Each piece is a `BoxFragment` with the same
   node, as an inline box on several lines is. It is a child of the piece of its parent in that
   column. There is no box for a column. Each piece has a `Slice`: its index, the shared list of
   all pieces (`SlicePiece`: origin, offset, height), and the borders and paddings of the whole
   box. `Slice::whole_box` gives the box as if it were not cut. A reader that looks at all
   fragments of a node needs no change; a reader that needs the whole box asks the slice.
3. **Breaks** are between lines (with `orphans` and `widows`), between block siblings, table rows,
   flex lines and grid rows, and in the empty space of a box with a fixed height. Replaced
   elements, controls, scroll containers and inline-level boxes do not break. Items beside each
   other (cells, flex items, grid items, floats) break each for itself. A margin at a break goes,
   except after a forced break. `break-before`, `break-after` and `break-inside` act for columns;
   the page values do nothing.
4. **Balancing** (`balance.rs`). The first guess is the height of the content divided by the
   number of columns. A walk over the strip counts the columns at that height, without fragments,
   and gives the least amount by which a column was too short; the next guess adds it. After 12
   steps the steps double until the content fits, and then the interval is halved. So the search
   ends after a fixed number of walks.
5. **`column-span: all`.** A spanner is laid out at the width of the container and takes no height
   in the strip. It divides the strip into parts, once; each part is balanced for itself. A
   spanner in a nested block that is no formatting context of its own divides that block too.
6. **Absolutely positioned boxes** are placed after the cuts, in the coordinates of the whole
   containing block (`columns/absolute.rs`). Then the same slicer cuts them at the ends of its
   pieces. A box also goes on above and below its containing block, in the columns before and after
   it (`Around`), up to a spanner. The piece with the placeholder gives the borders that the
   containing block does not include; the borders of the other pieces count as padding. The boxes
   whose containing block is in the columns count for the balanced height, so layout measures them
   once before the cuts (`positioned::measure_in_columns`). They change the height, and so the
   breaks, but no box goes to the next column because a positioned box below it does not fit. The
   balanced height is at least that of a `break-inside: avoid` box with the positioned boxes below
   it. A containing block can also be an inline box, in the pieces of the block container around it.
   Boxes whose containing block is an inline-block or is in one move with it and do not count.
7. **Layout units.** Chromium places columns in 1/64 of a device px (ADR 0063 section 5), so
   `Units` depends on the page scale. The width of a column is rounded down; the left edge of each
   column is rounded for itself from the exact distance; balanced heights are rounded up. The gap
   `normal` is the font size in whole device px. All measured at the scales 0.9, 1, 1.1, 1.25 and 2.
8. **Which boxes are containers.** Block containers with a `column-width` or a `column-count`; not
   buttons, flex and grid containers and tables. A `-webkit-box` has no columns, except with a
   `-webkit-line-clamp`: then it has columns and does not clamp.
9. **The layout cache** (`LayoutKey`) keeps layouts in columns apart from others: only the first
   have the records that the cuts need.
10. **The rules between the columns** are rectangles of the container
    (`BoxFragment::column_rules`), with the used width of the style; a rule is between two columns
    that both have content. Their style and color are read when they are painted, so a change of
    the color needs no layout.
11. **Properties.** `column-fill`, `column-rule` with its longhands and `column-span` are rare
    records (ADR 0077). `column-rule-width` keeps its value when the style is `none`, as Chromium
    148 does. The `-webkit-column-*` names and `-webkit-columns` are aliases;
    `-webkit-column-break-*` maps to `break-*` as the `page-break-*` names do. `columns` accepts
    the `/ <height>` of CSS Multicol 2, because Chromium 148 does: the page gets its columns, and
    swb drops the height (`column-height` is not supported).
12. **Rows of items** (`columns/items.rs`; step 3). The margins of flex and grid items are part of
    their row. A break before the first row leaves the top border and padding of the container
    behind in a grid, and in a column flex container whose first item is not at its top; else the
    container moves too. A grid row grows only when an item grew because of the break; a flex line
    and a table row follow their longest item. Items that stretch end with the row. The space below
    the items of a flex or grid container that is stretched or has a `min-height` belongs to the
    container: it is cut, not lost at the end of a column as a margin is.
13. **What stays together** (`columns/need.rs`; step 3). The first content of a box moves to the
    next column together with the box, or not at all: not only for the bottom edge of the box, and
    not out of a box with a fixed height that fits in its column. A bottom edge that does not fit
    goes on alone, and the piece before it ends at the content. In the last row of a nested
    container a column has room for `orphans` or `widows` lines, the larger number, of the
    paragraph that goes on there.
14. **Floats** (`columns/floats.rs`; step 3). The margin box of a float that is not cut stays in
    one column: a float that fits but for its bottom margin moves as a whole. A float that goes to
    the next column keeps its top margin there, unlike a block, also a negative one. With a negative
    top margin, a float whose border box starts above the end of the column stays there. A float
    is not above the float before it, and a float that is below another in the strip stays below it.
    A box with its own formatting context beside a float has the edge and the width of its container
    in the columns after the float; its content keeps its size.

## Paint (M29 step 2)

Measured in Chromium 148 (`tools/probes/multi-column-paint.json`). The fork's model (Chrome 159)
paints the whole box and cuts it; Chromium 148 paints most decorations for each piece.

| Decoration | Painted as |
|------------|------------|
| background images, gradients, percentage sizes | placed in the whole box, inside the borders that the piece has; painted in each piece |
| borders, outline, border image | each piece for itself; no border at a break |
| radii | resolved for the piece's own rectangle; square at a break |
| outer shadows | as of a box without the break edges; with a negative spread they have an edge there, moved in by the spread and out by the blur and the offset |
| inner shadows | each piece, with the break edges moved out by the blur and the offset |
| `clip-path` | the reference box has the size of the whole box, at the top of each piece |
| transforms, filters, blend modes, `overflow` clips | each piece for itself |

The column rules are border sides of the computed style in the rectangles of the layout, above the
background and below the content of the container. A change of their color or style is a
paint-only change. Damage, the paint-only path and the scroll that moves pixels need no special
case: a piece is a fragment, and the rules are display items.

## The readers of the layout (M29 step 2)

- `getClientRects()`, `getBoundingClientRect()` and `Range` rectangles give each piece.
- `client*`, `scroll*`, the used sizes of `getComputedStyle()` and `ResizeObserver` see the
  whole box. `offset*` are of the union of the pieces.
- `IntersectionObserver` takes the place of the first piece and the whole size, with the
  transforms of that piece.
- Caret keys keep their goal x relative to the column. A column is a new line also inside one
  paragraph.
- Hit tests, links, hover, the selection by mouse, scroll snap and scrolling into view read the
  fragments and need no change.

## Limits

The constants are in `columns/mod.rs`. Behind a limit the content stays in its column.

| Limit | Value | What it bounds |
|-------|-------|----------------|
| `MAX_COLUMNS` | 10,000 | the columns of a container; the last one takes the rest |
| `FRAGMENT_BUDGET` | 200,000 | the fragments that cuts add in a layout pass, also the empty pieces of cells, of table columns and of inline boxes around blocks |
| `STEP_BUDGET` | 4,000,000 | the boxes, children and lines that the walks visit in a layout pass |
| `SPLIT_COST` | 100 | the steps of a box for each spanner that divides it |
| `MAX_NESTING` | 4 | the containers in each other that have columns; a deeper one has one column |

Balancing multiplies: each walk of an outer container balances the inner ones again (about 40
walks for each level). The levels alone do not bound that, the steps do. Without steps, columns
are not balanced, and a box around spanners is not divided (its spanners stay in the columns).

Against the fork, these are new: the parts between the spanners are made once and not in each
walk; a box is charged for all its spanners before it is divided (the copies went on when no step
was left: 400,000 fragments for 2000 headings in 200 boxes); the searches for the next break
(`need`, `excess`) count as steps; the empty pieces count as fragments; the collapsed borders of a
table are cut once for all columns, not columns times borders; a box that is higher than each
column no longer goes through all columns to the last one.

A page of 1000 references takes about 4000 steps.

## Alternatives

- **Break tokens**: each formatting context lays out until the end of a column and gives a token
  with which the next column goes on. That is the model of the specification. It makes text beside
  floats right after a break and allows columns of different widths, but it changes every
  formatting context, the layout cache and its keys, and balancing would run a layout for each
  guess.
- **One fragment with a list of rectangles**, or a strip that paint moves into columns: the tree
  stays as it is, but each reader (paint, hit tests, selection, scrolling, damage, scripts) needs a
  map from the strip to the page, and a reader without it is wrong silently.

## Departures from Chromium 148

`DEPARTURES` in `crates/engine/tests/multi_column.rs` lists each row. The kinds:

- Lines, and the widths of blocks and tables, beside a float do not change when a break moves the
  float or the lines (7 of the 260 pages of step 3, `float-in-lines`). See "The next design step".
- The insets of an absolutely positioned box do not reach a row of columns before a spanner.
- An inline box around blocks has no empty pieces at its ends.
- An empty table cell is as long as its row where `break-inside: avoid` made the row longer.
- `getClientRects()` of a box with `rotate` or `scale` gives each piece as swb and Chromium paint
  it: about its own origin. Chromium 148 reports one origin for all pieces.
- The balanced height with forced breaks inside grid items and column flex items (3 pages).
- The balanced height of some containers in containers, and with boxes that do not fit in a column
  (16 pages, `nested-containers`).
- How the rows of a grid, a flex container or a table grow and stretch at a break, in many small
  cases with different causes (24 pages).
- In a column flex container, an item below free space (`justify-content`, `margin-top: auto`) goes
  to the next column if it does not fit; Chromium cuts it. An item below a `flex: 1` item moves with
  the growth of the container (`stretched-fl-colj`, `stretched-fl-colg`).
- A piece of an item that is a row flex container is 10 px higher than its column in Chromium
  (`stretched-fl-row`).
- Two floats that a break brings beside each other keep the left edge that they have in the strip
  (`float-top-bal`).
- The boxes of a positioned inline box that is directly in the container, with blocks in it, do not
  count for the balanced height and are not cut.
- A column without width, and the columns to the left of a right-to-left container, are not
  scrollable overflow. Without a clip on the container, `scrollWidth` does not count the empty rest
  of the last column.
- `columns: 2 / 10px` has no height, and `columns: 2 / auto` keeps `/ auto` in the declared text.

The table `PAGE_DEPARTURES` also has 13 pages that differ in one column too: the place of boxes with
`direction: rtl`, and the bottom margin of the last child in a box with `min-height`.

Paint and the readers (`DEPARTURES` and `DARK_SHADES` in
`crates/engine/tests/multi_column_paint.rs`; swb's answers are in
`tests/data/multi-column-paint-swb.json`):

- A mask on a box in several columns: Chromium 148 paints none; swb masks each piece.
- `opacity` on such a box: Chromium 148 applies it to the background and to the children each for
  itself; swb to the group.
- A sticky box that is cut: Chromium 148 moves all pieces by the offset of the first; swb places
  each piece.
- Also without columns: the dash and dot patterns, the dark side of `groove`, `ridge`, `inset` and
  `outset`, the place of a `fieldset` legend and `overflow-clip-margin`.

Two more differences without columns show in pages with columns too; the case pages avoid them
(backlog): no `Range` rectangle for a line break at the start or end of a text node, and no line
break at the end of `Selection.toString()`.

## The next design step

The lines beside floats need a second layout, because the strip has the lines at the place of the
float before the cuts. A way that keeps the slicer: the block formatting context of the strip gets
the strip position of each column top. A float or a line that crosses one of them moves below it,
and the exclusion of a float ends there. Layout then runs again with the breaks of the last cut
until they stay the same, with a small fixed number of runs, and only for a strip with a float at a
break. Balancing would use the layout without breaks, as now. Not decided: 7 of 260 pages need it.

## Not done

`column-height`, `column-wrap`, the pseudo-element `::column` and `box-decoration-break: clone`
(Chromium 148 has them; backlog), repeated table headers, printing.
