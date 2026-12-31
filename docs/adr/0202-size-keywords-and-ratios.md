# ADR 0202: size keywords, aspect ratios and percentage heights

- Status: accepted
- Date: 2026-12-31
- Continues: ADR 0077 (`aspect-ratio`), ADR 0200 (alignment and definite heights)

## Context

The buttons of a large site were as wide as its page, and a row of them ran out of its container: the style gives them
`min-width: fit-content`. swb resolved `min-content`, `max-content` and `fit-content` in `width` alone, and for blocks in
normal flow only. In all other properties and containers they counted as `auto` or `none`. A logo in a header with a fixed height kept its natural width, where
Chrome gives it the width that belongs to the height to which it stretches. An icon with `height: 100%` in a button was not visible at all, and neither was one with
`width: 100%` in a link that fits its contents.

## Decision

1. **One type for the keywords** (`crates/layout/src/keywords.rs`, `Keywords`). It has the content sizes of a box and the space that it can
   fill, and resolves each size property with them. Blocks, floats, inline blocks, flex items, grid items, positioned boxes, tables, images
   and form fields all use it. The content sizes are computed only if a property names them.
2. **Heights.** In the block axis the three keywords of the content are one value, the height of the content, which is known after the
   layout of the content. `height: min-content` is `auto`. `min-height` and `max-height` need the height of the content without the limits, which
   can be a second layout; the memory of layouts keeps it (ADR 0190).
3. **`stretch`** is the size with which the margin box fills the containing block; without a definite size there it is `auto`, `none` or 0.
4. **A ratio in an area** (`aspect.rs`, `RatioArea`). Grid items and positioned boxes have the same rules for an `auto` width:
   `justify-self: stretch` fills the area. Else a definite height gives the width, also one that the box gets by stretching. Else the box fills
   the area or fits its content, and the limits of the height count through the ratio. With `align-self: stretch` in the style, the height is that of the area; with `normal` it
   follows from the width.
5. **Items of a row.** A box or an image with a ratio takes its base size and its least width from its height, if it has one or stretches in a
   container with one line and a definite height. Without one, the limits of the height count. Its content is still its automatic minimum width: if that
   is wider than what the ratio gives, the item and its container are as wide as the content (`intrinsic::least_ratio_width`). The same holds for blocks,
   floats, inline blocks, positioned boxes, items of a grid and form fields whose width comes from their height, but not for scroll containers.
6. **The same in content sizes.** The content sizes of a box take the height to which the box stretches as a definite one (`LayoutContext::intrinsic_stretch`), so a header
   that fits its content is as wide as its logo. It is a part of the key under which the sizes are kept.
7. **The base of a percentage height** is the height of the container after its `min-height` and `max-height`, not before. A `<button>` with a definite
   height is a base for the boxes in it. The content sizes of a float, an inline block, a positioned box, a grid item and a block with a size keyword
   take the height of the containing block as the base too: an icon with `height: 100%` counts with the width that belongs to this height.
8. **Pictures with only a ratio** (an `<svg>` with a `viewBox` and no size). With a percentage as `width` they count as 300 px wide in the
   max-content size, and with `width: auto` as 0 px. A picture as a block of its own gives no baseline to an inline block around it, whatever its `overflow` is.
9. **Rows of a table** take their baseline from the cells as they are after the last layout. The boxes with percentage heights get their height only
   there. Before, the baseline of the first pass moved them out of the cell.

## Departures

Chrome lays some containers out more than once, and its result then depends on the number of passes. These cases stay as they are in swb:

- a box with a ratio in a grid with a definite height and an `auto` row (Chrome: 81 px wide in an area of 70 px);
- `max-height: min-content` of a table or an inline grid that stretches (Chrome does not limit it);
- a box with a ratio in a grid that has a height and is itself an item of a row or of another grid;
- a box with a ratio in a column whose width a `max-width` limits: Chrome gives it the height of the ratio, swb lets it grow to its content;
- the size keywords in `min-height` and `max-height` where a child has a percentage height: Chrome's result depends on the height before the limits.

Left for later (backlog): the widths of images in the items of a grid with `auto` rows, and the height of a row whose cell has a scroll container with a percentage height.

`justify-self` of blocks in block layout, which Chrome 159 follows, is not a part of this work (backlog).

## Verification

- Pages that go through all values of the size properties in 24 kinds of containers, with boxes, images, tables, form fields and boxes with a ratio, measured in Chrome 159 to a quarter of a px:

  | Cases | Number | Equal before | Equal now |
  |-------|-------:|-------:|----:|
  | Keywords on boxes with content | 6,048 | 4,958 | 6,043 |
  | Keywords on images, tables, inline containers, fields and boxes with a ratio | 14,336 | 11,605 | 14,057 |
  | Boxes with a ratio | 3,360 | 2,719 | 3,198 |
  | Images in containers with a height | 570 | 446 | 567 |
  | Images and boxes one container further in | 3,168 | 1,919 | 2,871 |
  | Images in a cross axis with a size | 540 | 343 | 425 |
  | Percentage heights in buttons | 1,100 | 324 | 1,096 |
  | Percentage heights in boxes that fit their contents | 3,600 | 2,441 | 3,512 |
  | Percentage heights with limits | 4,480 | 2,874 | 4,054 |
  | Percentage heights and baselines in tables | 1,692 | 1,327 | 1,626 |
  | `<svg>` elements without a size | 4,800 | 2,941 | 4,797 |
  | Baselines of pictures as blocks | 800 | 710 | 800 |
  | Items of a row with a ratio and wider content | 520 | 332 | 508 |
  | Boxes and fields with a ratio, a height and wider content (the second commit) | 2,184 | 1,078 | 2,125 |

- 1,650 of these cases are a test (`crates/layout/src/size_cases.txt`). They have no text, so they hold on every system.

## Consequences

- Pages on Linux change too. The original resolves the keywords in `width` of blocks only (docs/port-differences.md).
