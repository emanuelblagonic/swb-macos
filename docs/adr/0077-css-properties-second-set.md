# ADR 0077: The second set of CSS properties

- Status: accepted (M28 step 4: section 1; later steps add their sections)
- Date: 2026-12-29
- Applies to: `crates/layout/src/aspect.rs`, `block.rs`, `control.rs`, `flex.rs`, `grid/mod.rs`,
  `positioned.rs` (section 1)
- Source of the design: the swb-macos fork (CONTRIBUTORS.md), commit `dc4c69c2` (the layout part),
  as at `71049cec`. The values are those of Chromium 148 on Linux, not the fork's (Chrome 159 on
  macOS).

## Context

M28 items 4 to 9 add CSS properties and layout rules that pages of the fork's list use. This ADR
holds one section per step. Section 1 is `aspect-ratio` on form controls and on flex and grid
containers. Sections 2 and later follow with the steps that add them.

## Decision

### 1. `aspect-ratio` on form controls and on flex and grid containers (step 4)

The values come from `tools/probes/aspect-ratio-controls.json` (542 cases, 613 rows, three equal
runs in Chromium 148). `crates/engine/tests/aspect_ratio_controls.rs` checks every row; the rows
that differ are in its `DEPARTURES` table (61 rows with the reason of each).

**Buttons** (`<button>`, `input type=button|submit|reset`), **check boxes, radio buttons,
selects and text areas** follow the ratio in both axes, as blocks do (`aspect::applies_to`):

- An `auto` height takes the content width through the ratio. `min-height: auto` lets the box grow
  to the height of its content, unless `overflow` is other than `visible`; an explicit
  `min-height` (also `0`) turns the growth off, and `max-height` wins.
- An `auto` width with a definite height takes the width through the ratio (in normal flow, as a
  flex item that stretches, positioned, inline). With both axes `auto` the intrinsic size is used
  and the ratio only grows the height to the content.
- A grid item with a ratio does not stretch in the block axis: it takes its height from its width
  (150 px wide in a 90 px row: 75 px high).

**Other controls** (text fields; in swb also `range`, `color` and `date`, which are text fields)
keep their intrinsic width and take the height from the width. In a grid area they do not stretch
either. Positioned with a definite height they take the width through the ratio. Chromium differs
for `color` (it ignores the ratio) and `range` and `date` (other intrinsic widths). swb lays out
`file` as a button ("Choose File"), so it follows the button rules and the ratio in both axes;
Chromium keeps the intrinsic width of 303 px. See the departures.
Chromium also gives a stretched `select` and `textarea` its width from the stretched height (the
fork's backlog item): that is the "both axes" rule above.

**Flex and grid containers** with a ratio grow to the height of their content as blocks do:

- A column flex container, a wrapping row, a grid and a block grow to the content of all items.
- A row container without wrapping grows only to the items that do not stretch: items with
  `align-self: stretch` and an `auto` height count with their minimum height (`min-height`,
  padding, border), not with their content (Chromium: `grow-row-item-nested` stays 10 px, an item
  with `height: 70px` or `min-height: 70px` or padding gives 70 px). Such an item that is a flex
  container with a ratio is itself stretched and does not grow.
- `overflow` other than `visible` or `clip`, an explicit `min-height` and `max-height` apply as for
  blocks (`SizeLimits::growing`).

**Flex base size.** An item with a ratio that stretches in a row container with a definite height
has the width from the stretched height as its flex base size (Flexbox 1 §9.2 step 3B; it was only
its minimum). A text area with `cols=60` in a 100 px row is 200 px wide, as in Chromium.

**Button content.** Content that is higher than a button starts at the top of the content box
(Chromium 148); it is centered only when it fits. This also moves the baseline of such a button.

### Departures

Differences that stay (reasons and numbers: the table in the test):

- `min-width: auto` of a box with a ratio and a definite height: Chromium grows the width to the
  min-content width (blocks, flex and grid containers, buttons, selects, check boxes; not with a
  scrolling `overflow`); swb keeps the width from the ratio (`minw-*`).
- Ratios of 1e-9 (heights beyond the length limit): Chromium gives 0 or the content height; swb
  clamps to 33,554,432 px. Both are bounded (hostile cases `aspect-ratio-extreme-values`).
- The intrinsic sizes of `range`, `color`, `file` (a button in swb), `date` and list boxes, the height of a `select`
  and the baseline of clipped inline controls: not ratio rules; backlog items.
- `1fr 2fr` columns with ratio items (the old backlog item).

### Limits

The growth adds no passes: the grown height comes from the layout that the box already does. The
hostile cases (`tools/swbtools/hostile_cases/aspect_ratio.py`) run 10,000 buttons with ratios in
a wrapping flex row, nested grids 50 levels deep and extreme ratios; layout results are cached per
item and size as before.

## Consequences

- One page fixture changes: `osm-zagreb` at 700 px (a stretched button whose icon is higher than its
  content box keeps the icon at the top; the 1280 px layout and all scores are unchanged).
- `aspect::applies_to` now includes controls; code that calls it for width rules (shrink-to-fit,
  positioned, intrinsic widths) applies the ratio to them.
