# ADR 0189: An image that arrives keeps a layout that read nothing of it

- Status: accepted (2026-12-29)
- Applies to: `crates/layout/src/replaced.rs` (`Natural`, `NaturalUses`), `crates/engine/src/document/pipeline.rs`
  (`check_arrived_images`)
- Continues: ADR 0188 (images arrive one by one)

## Context

Each image that arrived dropped the layout of its document, and the next frame or the next read of a size made a new one
for the whole page: 10 to 20 ms on large pages. On most pages this is work for nothing. Their images stand in boxes with
a width and a height from the style, often with `object-fit: cover`, or have attributes that give their ratio.

## Decision

Layout knows an image only by its natural size (`ReplacedSizes::natural_size`). It notes what it reads of it, per element:
the width, the height, the preferred aspect ratio, and whether there is a width or a height at all. The note is part of the
result (`FragmentTree::natural_uses`).

When an image arrives or fails, the display list goes. The next layout flush compares the parts that were read with the
sizes that are there now. If all are the same, a new layout would give the same boxes, and the layout stays. If not, it goes
as before. The flush does this once for all images that arrived: a comparison at each arrival took 13 s for a page of 10,000
images, which loads in 0.2 s now (0.3 s before).

- The ratio is compared after `aspect-ratio` had its say. So an image with the ratio of its `width` and `height` attributes
  changes nothing, which is what the attributes are for.
- The functions that size a box read only what their result depends on. A box with a width and a height reads nothing.
- A layout that waits for a restyle (ADR 0042 section 6) is compared in the same way.
- A scroll to a fragment ended with the layout after the last image. It ends with the load now.

The rule is exact in one direction: a layout that stays is right, because every read is noted. It can drop a layout that
would have come out the same, for example when a maximum hides the difference.

## Tests

The check mode of the paint-only path (ADR 0044 section 9) compares each layout that stays with a new one.
`crates/engine/tests/image_layout.rs` does so for 33 layouts, each with an image that has a size, only a ratio, no size, and
one that fails, and it counts the layouts: a rule that keeps too much and one that keeps too little both fail.

## Result

One load and one scroll of 5 s in a window, 2026-12-29:

| Page | Images that arrived | Layout stayed |
|---|---|---|
| airbnb.com | 120 | 120 |
| unsplash.com | 257 | 222 |
| Classified ads | 100 | 67 |
| notion.com | 88 | 86 |
| bbc.com | 70 | 32 |
| reddit.com | 66 | 57 |
| A sports club | 50 | 45 |
| youtube.com | 2 | 2 |

The news page of ADR 0188 gains nothing. Most of its images have a height that follows from their ratio, and for each
image a slider takes away the margins of 48 boxes, reads a size, sets them again and reads another. Each read is a layout of
the whole page.

## Alternatives

- **Decide from the style alone** (a width and a height in px). This misses percentages in a box of known size, the usual
  case, or needs the rules of layout a second time.
- **Keep the last layouts with their styles, and take one back when the styles are the same again**, for sliders like the
  one above. Tried: 83 of 1846 layouts on the news page came back, and none on the eight pages of the table. Not kept.
- **Lay out only what changed.** This is the real answer for scripts that read sizes, and a project of its own (ADR 0190).
