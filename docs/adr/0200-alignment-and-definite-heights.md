# ADR 0200: alignment and definite heights in flex and grid containers

- Status: accepted
- Date: 2026-12-31
- Continues: ADR 0017 (grid layout)

## Context

A comparison of 40 pages with Chrome showed rows of links and buttons a few px too high, buttons in a
column in place of a row, and images without a height. The causes were gaps that the backlog named: a flex
container aligned nothing by baselines and laid `wrap-reverse` out as `wrap`; `safe` and `last baseline`
were parsed and lost; a percentage height inside an item counted in some containers only.

The specifications leave parts of this open (which baseline a table or a column of items gives, what a box
does that is larger than its container), so each rule had to be measured.

## Decision

1. **The values stay whole.** `Alignment` keeps `last baseline` and `safe`. Layout asks for the
   `position()` and for `is_safe()`. `unsafe` is left out, as it has no effect of its own.
2. **Baselines.** A box has a first and a last baseline, and one function gives the one that an item aligns
   by (`align.rs`, `alignment_baseline`): the bottom of the border box without a baseline, and a place inside
   the border box for a scroll container. Flex lines and grid rows form groups of items with the first and with
   the last baseline. A container gives its own two baselines by the rules measured in Chrome (`flex.rs`,
   `grid_baselines`).
3. **Three kinds of heights** (`block.rs`, `ContentHeight`). An item gets its own height, a height that is
   definite, or a height that is *fixed*: the box has it, but percentages inside have no base. The third kind is what
   a flexible item of a column with an `auto` height gets (CSS Flexbox 1 §9.8).
4. **No second layout without a reason.** An item is laid out again with its final height only if the result can
   differ. `definite.rs` answers this by a search that ends at the first box with an `auto` height in a block
   container. Without it, nested containers would double the work at each level.
   A table that is laid out for its natural height has a key of its own in the memory of layouts (ADR 0190).
5. **An anonymous block passes the base of percentages on.** Before, `<div style="height: 100px"><img
   style="height: 50%"><div>…` gave the image no height, because the block next to it put the image in an anonymous
   block.
6. **The compressed width.** The least width of a form field or a replaced element with a percentage width is
   0 (CSS Sizing 3 §5.2.2), so a row can shrink it.
7. **Positioned boxes.** `safe` holds for the alignment of the box itself, not for one that it takes from the
   container. A box with both insets that is larger than the space between them may use the containing block without
   the insets, and starts there if it is larger still (CSS Box Alignment 3 §4.4.1).

## Verification

- Lists of cases that go through all values of a property (21,800 cases), and pages with random containers in random
  containers (2,700), each measured in Chrome 159 and compared to a quarter of a px.
- 756 of these cases are a test (`crates/layout/src/alignment_tests.rs`). They have no text, so they hold on
  every system.

| Random containers that are equal, of 100 | Before | After |
|---|---|---|
| Flex | 53 | 98 to 100 |
| Grid | 70 | 97 to 100 |

## Consequences

- Pages on Linux change too. The original has the same gaps (docs/port-differences.md).
- `getComputedStyle` gives `safe center` and `last baseline`, as Chrome does.
- What is left is in the backlog ("Flex, grid and tables").
