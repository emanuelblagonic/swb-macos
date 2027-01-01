# ADR 0077: The second set of CSS properties

- Status: accepted (M28 step 4: section 1; step 5: sections 2 to 9; step 6: section 10; step 7: section 11; step 8: section 12; step 9: section 13; later steps add their sections)
- Date: 2026-12-29
- Applies to: `crates/layout/src/aspect.rs`, `block.rs`, `control.rs`, `flex.rs`, `grid/mod.rs`,
  `positioned.rs` (section 1); `crates/style/src/properties/rare.rs`, `values/quotes.rs`,
  `counters.rs`, `crates/layout/src/inline/lines.rs`, `crates/paint/src/display_list/builder.rs`,
  `scroll_indicator.rs` (sections 2 to 9); `crates/style/src/properties/border_image.rs`,
  `values/border_image.rs`, `crates/paint/src/border_image.rs`, `raster/border_image.rs` (section 10);
  `crates/style/src/values/matrix4.rs`, `values/transform.rs`, `properties/transform.rs`,
  `animation/interpolate/transform.rs`, `crates/layout/src/geom.rs`, `positioned.rs`, `fragment.rs`,
  `scroll.rs`, `crates/paint/src/display_list/builder.rs`, `raster/transform_layer.rs` (section 11);
  `crates/engine/src/scroll_animation.rs`, `document/scrolling.rs`, `page/scroll.rs`,
  `page/rendering_update.rs`, `crates/web/src/cssom_view.rs`, `host.rs` (section 12);
  `crates/layout/src/snap.rs`, `crates/engine/src/snap.rs`, `scrollers.rs`, `scroll_animation.rs`,
  `document/scrolling.rs`, `page/scroll.rs`, `crates/style/src/properties/rare.rs` (section 13)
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
that differ are in its `DEPARTURES` table (61 rows with the reason of each; 43 in this port, 18 of them on
macOS: ADR 0202 gives boxes a least width, and fields have their own sizes).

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

### 2. The rare records (step 5)

Properties that few elements set live in two shared records behind `ComputedStyle`:
`RareStyle` for the properties that are not inherited and `RareInherited` for the inherited ones
(`style/src/properties/rare.rs`). A style that sets none of them pays two empty pointers
(`Option<Arc<..>>`, 16 bytes in all).

- A record is made when a value differs from the initial one (`rare::update`).
- It stays shared while it is equal to the parent's (an element that inherits copies the
  pointer of `rare_inherited`, `ComputedStyle::copy_inherited_from`) and while two rules give
  the same values: `update` compares the new record with the old one and keeps the old pointer
  when they are equal.
- It is dropped when every value is initial again, so that two styles with the same values
  are equal (`==` of styles is what the style sharing, the paint-only changes and the
  transitions compare).

The fourth group of the `longhands!` macro (`properties/ids.rs`) names each property with its
record and field: `CaretColor "caret-color" inherited rare_inherited caret_color: Option<Color>;`.
The macro generates the copy (`copy_value`: `inherit`, `initial`, `unset`), the comparison
(`same_value`), the slot of a transition (`value_of`, `put_value`) and the `LonghandValue`
variant. `rare.rs` has the rest of a property: its field with its initial value, its grammar
(`parse_longhand`), its computed value (`apply`) and its text for `getComputedStyle` (`text`),
so that a property of a later step (6 `border-image`, 7 3D, 8 `scroll-behavior`, 9 snap, M29
columns) is a line in the group, four short pieces in this module (the field with its initial value, the
grammar, the computed value, the text) and its variant in the list of rare values in `compute.rs`.
The macro generates the other lists: `LonghandId::is_rare` and `is_inherited`, and `RareValue`, the
borrowed view of the rare values that `rare::apply` matches without a wildcard, so that a property
without an arm does not compile. A test (`every_longhand_has_a_grammar_and_a_text`)
parses the initial text of each property, so that a property without a grammar or a text fails.

Memory at step 5 (the sizes and counts below are those of step 5; later steps added fields to
`RareStyle`: `border-image` at step 6, 3D transforms, `scroll-behavior` and snapping at steps 7 to
9; 16 properties at step 5, 27 after step 9). Three page fixtures, peak RSS of
`swb --headless --replay`, median of three runs, debug profile; `ComputedStyle` grows by the 16
bytes of the two pointers: `ComputedStyle` is 2,072 bytes (the two pointers are 16 of them); the
records are 24 bytes (`RareStyle`) and 64 bytes (`RareInherited`) plus 16 for the `Arc`, made only
for an element that sets one of the properties. The 16 properties as fields of `ComputedStyle`
would add 88 bytes to every style (4 %); the records add 16. Peak RSS of `--replay ... --dump-layout` at 1280 x 800, median of
five runs, the base tree and this one: wikipedia-web-browser 61.2 and 61.3 MB, ars-technica 175.1
and 174.8 MB, bbc 178.2 and 178.3 MB (the runs of one tree spread by 1 MB: no change that the
measurement shows).

### 3. The colors: `caret-color` and `scrollbar-color` (step 5)

`ComputedStyle::caret_color()` is the used color of a caret: `auto` is the `color` of the
element, a color resolves against it. It paints the caret of text fields (`paint/src/control.rs`)
and of editable content (`builder.rs::caret_item`). The color is inherited, so a caret in a field
inside a `div { caret-color: lime }` is lime (`caret-*` cases). It is a paint property
(`paint.rs`): a change repaints and lays out nothing.

`scrollbar-color` (`auto | <color>{2}`, inherited) colors the thumb of the scroll indicators of
scroll containers and of the viewport (the viewport takes the value of the root element,
`FragmentTree::viewport_scrollbar_colors`). The indicators are overlays without a track, so the
second color shows nothing and a thumb with a color has no light outline (the outline is for the
contrast of the own color). Chromium 148's headless shell draws no scroll bar at all, so the
colors have no reference in the probe (`scrollbar-color-pixels`: no pixel of the 100 px box
differs from the page); the paint is checked by the unit tests of `scroll_indicator.rs`.

Both interpolate as colors (`animation/interpolate/mod.rs`); `auto` and a color are discrete to
each other, so no transition starts between them (measured: `transition-*` cases).
The `transition: all` of the `kbd` elements of videojs.org therefore starts a
`scrollbar-color` transition at each change of the inherited color, as Chromium does.

### 4. `quotes` and the nesting of quotation marks (step 5)

`content` keeps `open-quote`, `close-quote`, `no-open-quote` and `no-close-quote` as
`ContentItem::Quote { kind, level, lang }`. The counter pass (`counters.rs`), which walks the
document in order and resolves `counter()`, sets the level of each mark in the same walk: an open
mark (also `no-open-quote`) takes the next level and increments the depth, a close mark (also
`no-close-quote`) takes the level of the last open one and decrements it, and a `close-quote`
without an open one has no level and gives no mark (`quotes-gen-close-first`). Elements with
`display: none` take no part. The pass is one walk of the document, so 100,000 nested `q` take
as long as 100,000 `div` (hostile case `css-small-100000-nested-q`). A level or a language that
changes in a style that the cascade did not compute again counts as a changed style
(`counters::resolve` returns it; the targeted restyle treats it as structural).

`quotes` is `auto | none | [<string> <string>]+`. A mark of a level beyond the list repeats the
last pair. Lists compare by address first (the elements of one rule share their list), so a list
of 10,000 pairs costs nothing per element (hostile case `css-small-quotes-with-10000-pairs`).

`quotes: auto` follows the `lang` of the element (the nearest `lang` attribute, kept as a stack in
the counter pass): the marks of Chromium 148, read from its rendering of 59 language tags
(`values/quotes.rs`; the probe case `quotes-lang-table` measures each tag at levels 0 and 1, and
the 15 cases `quotes-lang-*` measure five levels of nested `q`). 30 languages have their own
marks and every other tag has the English ones (`“ ” ‘ ’`): so `es`, `pt`, `da`, `ko`, `zh` and
`tr` give the English marks in Chromium too. `fr-CA` and `fr-CH` have marks of their own, `zh-Hant` and `ja`
have `「」『』`, `pt-PT` has the marks of `it`, and a tag with a singleton subtag (`fr-x-foo`) has
the English marks. A change of a `lang` attribute runs the counter pass again
(`dom_changes.rs`, `ReadByOthers::Counters`).

### 5. `text-align-last` (step 5)

`text-align-last` (`auto | start | end | left | right | center | justify`, inherited) aligns the
last line of a block and each line before a forced break (`LineBuilder::align_offset`, CSS Text 3
§7.2). `auto` follows `text-align`. Layout is left to right only (as for `text-align`), so
`start` and `left` are the start and `end` and `right` the end. A line that does not fit
aligns to the start, also when an ellipsis cut it (`text-overflow: ellipsis` with `text-align:
right` aligned the cut line before; Chromium 148 aligns it to the start). An empty line with only
an out-of-flow box keeps `text-align` for the static position (measured: `tal-static-position`).
`justify` aligns to the start: swb does not justify text.

### 6. `paint-order` and `background-blend-mode` (step 5)

`paint-order` (`normal | [fill || stroke || markers]`, inherited; written in the shortest form
that Chromium 148 uses: `fill stroke markers` is `fill`, not `normal`) orders the fill and the
stroke of the text of HTML (`-webkit-text-stroke`): the stroke first for `stroke`, `stroke
markers` and `markers stroke` (`PaintOrder::stroke_first`). `markers` has no effect on HTML text.
swb ignores it on the shapes and the text of inline SVG (backlog).

`background-blend-mode` uses the groups of `mix-blend-mode` (ADR 0043): a background with at
least one layer that has a mode is one isolated group (the layers blend with each other and with
the color of the background, not with what is below the box; Compositing 1 §8.1) and each
blended layer is a group inside it. A background without a mode makes no group. The list repeats
or is cut to the number of layers, and `getComputedStyle` shows it so (`multiply, screen` with
one layer is `multiply`, measured). `plus-lighter` is not a value (Chromium 148). The property is
a paint property (`paint.rs`).

### 7. The properties without an effect (step 5)

`scrollbar-gutter`, `break-before`, `break-after`, `break-inside`, `orphans`, `widows`,
`print-color-adjust` (and `-webkit-print-color-adjust`), `text-rendering`, `font-optical-sizing`
and `forced-color-adjust` are parsed, cascaded, computed, inherited where the specification says
so, and shown to scripts (`getComputedStyle`, `CSS.supports`, `element.style`). swb does not
fragment, print, set an `opsz` axis or force colors, so they change nothing (since M29 step 1
`break-*`, `orphans` and `widows` act in columns, ADR 0079). `orphans` and
`widows` are `<integer [1,∞]>` (`calc()` rounds); the computed value stops at 32767 (Chromium:
`99999999999` is `2147483647` in `element.style` and `32767` computed). The `font` shorthand resets
`font-optical-sizing` (measured), `all` resets all of them.
`scrollbar-gutter` reserves 15 px in Chromium 148 for a scroll container with `stable` also in its
headless shell, which draws no scroll bar (`scrollbar-gutter-layout`); swb's indicators are
overlays that take no space, so the gutter has no effect (a departure; the scroll bar that takes
space is a backlog item).

### 8. The legacy names `page-break-*` (step 5)

`page-break-before`, `page-break-after` and `page-break-inside` are other names of the `break-*`
longhands with fewer values (CSS Fragmentation 3 §3.4). Chromium 148: `always` is `page`
(`page-break-before: always` writes `break-before: page` in `cssText`), `page`, `column`,
`recto`, `verso` and `avoid-*` are invalid for the legacy name (`inside` has `auto | avoid`
only), and reading the legacy name gives `always` for `page`, the same word for `auto`, `avoid`,
`left`, `right` and an empty string for the other breaks (computed: also `avoid` for
`break-inside: avoid-page`). `rare::legacy_break` (since M29 also for `-webkit-column-break-*`) translates the declaration (the cascade, the
CSSOM and `CSS.supports` all call it) and `legacy_break_text` the value that is read. The legacy names are not in the
list of `getComputedStyle` (`Array.from`), as in Chromium.

### 9. Limits (step 5)

The records add nothing to the style passes: a property costs a comparison of its record. The
hostile cases (`tools/swbtools/hostile_cases/css_small_properties.py`) run 100,000 nested `q`, a
`quotes` list of 10,000 pairs, 10,000 backgrounds with 8 blended layers, `background-blend-mode`
lists of 100,000 modes on boxes with 300 layers, and all 16 properties of the records set and
unset on 100,000 elements in one style change each.

Memory of quotation marks: the level and the language of a mark sit in the `content` of the
pseudo-element style, so each pseudo-element style with a mark has its own `ComputedStyle`
copy (`Arc::make_mut` in `counters.rs`, about 5 KB per `q`); before this step the pseudo styles
were shared. 100,000 nested `q` take 574 MiB of RSS in a debug build (the hostile run shows
713 MiB), where 100,000 nested `i` take 54 MiB. The growth is linear and bounded by the size of
the document, so we accept it. A side table with the level and the language of each mark, which
the counter pass writes and the content of the pseudo-element reads, would keep the pseudo
styles shared; it changes the box construction, so it stays a backlog item.

### 10. `border-image` (step 6)

The values come from `tools/probes/border-image.json` (145 cases, three equal runs in Chromium
148). 14 cases are grammar: the five longhands, `border-image` and `-webkit-border-image`, the
rows where `border` resets them, units, inheritance, interpolation, `mask-border` and
`-webkit-mask-box-image`. 131 cases are pixels: boxes with a border image of a 30 x 30 px picture
(nine cells, two-colored edges), of gradients, of an SVG and of eight JPEGs with Exif orientations,
at the scales 1, 1.25 and 2, with outsets, fills, wrapped inline boxes, table cells and replaced
elements.
`crates/engine/tests/border_image.rs` checks every row; the rows that differ are in its
`DEPARTURES` and `OTHER_DEPARTURES` tables.

**Style.** The five longhands are properties of `RareStyle` (section 2): `border-image-source`
(`Option<Image>`: `url()`, `image-set()` and every gradient that swb draws), `-slice`, `-width`,
`-outset` and `-repeat`. None is inherited. `border` resets all five (it has 17 longhands now);
the `apply` of `rare.rs` skips the reset of a style that has no border image, so that the many
`border` declarations of a page make no record. The computed value of a slice number is a whole
number (half up: Chromium writes `1` for `.5`); a percentage in a slice may come from `calc()`
(`calc(10% + 5%)`); widths and outsets are numbers (times the border width) or lengths computed
at once (`1em` is `20px`); `border-image-width` takes percentages and `auto`, `-outset` takes no
percentage. `border-image` writes all five parts (`none 100% / 1 / 0 stretch`: Chromium 148; the
fork's Chrome 159 omits the initial ones). `-webkit-border-image` is its own shorthand with the
same grammar, and the slice always has `fill` when it is given (measured); for `element.style` it
is another name of `border-image`, a departure in the text of `cssText`.

**Paint.** One `DisplayItem::BorderImage` replaces the `Border` item of a box with a source that
has a size (`BorderImage::new`: `None` while an image has no size, when it fails to load or is
empty, and the border styles paint then, as in Chromium: `px-failed-image*`). The item holds the
used values: the border image area (the border box grown by the outset), the size of the image
(its natural size, or the area for a gradient), the slices clamped to the image, the widths of the
four sides (`auto` is the slice, a number times the border width, a length or a percentage of the
area; opposite widths that sum past the area shrink together) and the repeat modes. The item does
not clip by `border-radius`. Its bounds are the area, so the outset is damage and ink but not
scrollable overflow and not a hit area (measured: `px-outset-scrollable-overflow`,
`px-hit-test-outset`). `border-image` is not in the `PAINT` table of `paint.rs`: a change lays out
again.

The rasterizer (`raster/border_image.rs`) snaps the area and the widths to device pixels (widths
round down), cuts the nine parts and draws each at the scale of its area: corners stretch, the
parts between them follow `stretch`, `repeat`, `round` and `space` (`Copies`, CSS Backgrounds 3
section 6.5). The copies are counted in integers, only those that show: the number is computed
from the visible part in `f64`, so that 30,000,000 px of copies keep their places. A part with more
than 1,024 visible copies is stretched (a slice of 0.0001 px or a 1 px image on a 30,000 px side
are legal input). A few copies (up to 64) are drawn one by one and clamp at their edges, as in
Chromium; more are one repeating pattern. The part of an image is copied out before it is
scaled, so that its edge does not blend with the part beside it. Gradients are computed at the
scale of each part, a conic or radial gradient per visible pixel (`PointShader`).

**Loading and damage.** `border-image-source` URLs go to `StyleMap::image_urls` with those of the
backgrounds, and `images_near` counts the images of a border image for the animated images. The
media key of the item is the key of its image, so that a new frame of an image is damage. After a
scroll that moves the pixels (ADR 0075) a border image is damage whole: the scales of its parts
and the starts of its copies are fractions of a pixel (`scroll_oracle.rs`,
`script_scrolls_of_border_images`: every frame equals a full render at the scales 0.5 to 2 and a
zoom of 110 %, with a box taller than the viewport and one wider than the page).

**Limits.** Parsing and used values are bounded: every number is clamped or finite-checked in
`BorderImage::new` (a value that is not finite gives no border image), the copies are counted
as above, the image copied out of a part is at most 1,048,576 px, and a gradient part is drawn in
the surface that the raster already bounds. Hostile cases
(`tools/swbtools/hostile_cases/border_image.py`): slices of 0 and 1e9, widths of 1e9 and 0.0001
px, a 1 px image on a box of 30,000 px, 10,000 gradients, an outset of 1e6 px.

### 11. 3D transforms (step 7)

Amends ADR 0016 ("Not supported": 3D transforms and `perspective`). The design is the fork's (its
ADR 0175 section 4, commit `e03fbc72`); the values come from `tools/probes/transforms-3d.json`
(38 cases, three equal runs in Chromium 148): the grammar and `getComputedStyle` of every 3D
function, of the 3D forms of `translate`, `rotate` and `scale`, of `perspective`,
`perspective-origin`, `transform-style`, `backface-visibility` and the z part of
`transform-origin` (122 values); 50 rectangles and hits of boxes in 3D (the fork's cases,
measured again); 29 cases of pixels (planes in depth order, flipped cards, cubes at the scales
1, 1.25 and 2, nested contexts, a plane partly behind the eye, the properties that flatten);
46 values between 3D transforms and 2 of a transition and a registered list (the cases
`i-interpolation` and `i-transition-and-registered`); `DOMMatrix` with 3D strings. `crates/engine/tests/transforms_3d.rs` checks every row.

**Style.** `TransformFunction` has the 3D functions (`Translate3d`, `Scale3d`, `Rotate3d`,
`Perspective`, `Matrix3d`); each gives a 4 x 4 matrix (`values/matrix4.rs`, `Matrix4`, in the
order of `matrix3d()`). A 3D function without a 3D effect computes to the 2D one
(`translateZ(0)`, `scale3d(x, y, 1)`, `rotate3d(0, 0, z, a)` with z > 0), so the common ways to get
a layer cost nothing more. `transform-origin` has a z offset. `getComputedStyle` writes
`matrix3d(...)` when the product is not 2D, else `matrix(...)`, as Chromium does.
`transform-style` and `backface-visibility` are properties of `RareStyle` (section 2) and leave
the initial-value table of M25 and the keyword table of M26; `-webkit-transform-style` and
`-webkit-backface-visibility` are their aliases. `perspective` and `perspective-origin` stay in
the inert record (`properties/inert.rs`), which layout reads now. `element.style` writes the
individual properties in Chromium's form (`rotate: z 45deg` is `45deg`, `1 0 0 0deg` is
`x 0deg`, `translate: 10px 20px 0` is `10px 20px`, `scale: 50% 2 1` is `0.5 2`) and a percentage
of `scale3d()` and `scaleZ()` as a number.

**Interpolation** (CSS Transforms 2 §13 to §16). A 2D function and its 3D form are one primitive;
two rotations about different axes go over the sphere (quaternions), unless one angle is 0;
`perspective()` interpolates the reciprocals of the distances; two matrices of which one is 3D
use the 4 x 4 decomposition (`Matrix4::interpolate`), or flip at 0.5 when one is singular. The
individual `rotate` uses the same rule. `perspective` and `perspective-origin` interpolate (a
length and a position). A registered `<transform-list>` pairs `translateZ()`, `scaleZ()`,
`rotateX()`, `rotateY()`, `rotateZ()` and `perspective()` by name. The Web Animations of step 3
and the CSS transitions use the same code.

**Layout and geometry.** `swb_layout::Matrix` is projective (3 x 3: the entries `g`, `h`, `i` of
w); an affine matrix keeps `g = h = 0`, `i = 1` and the code paths that it had (`is_affine`;
products, inverses and bounds of affine matrices do what they did). A box is flattened (the z row
and column dropped, `project`) where the specification says: each box that is not in a 3D space
of its parent. `Ancestry` carries the `perspective` of the parent (the distance and the eye at
`perspective-origin`) and, for a box that preserves 3D (`preserves_3d`: `transform-style:
preserve-3d` without a grouping property: `overflow` other than `visible`, opacity, a filter, a
blend mode, `isolation`, a mask, `clip-path`, `clip`, paint containment), the transform of its
space. A child with a transform, `preserve-3d` or `backface-visibility: hidden` in such a space is
a *plane*: its transform group holds the whole transform to the coordinates around the context.
`getBoundingClientRect()`, `getClientRects()` and `elementFromPoint()` use the projected boxes;
the part of a box behind the eye (w <= 0) is cut in bounds (`map_visible`) and takes no hits
(`apply_visible`); `getBoundingClientRect()` counts the image of that part as Chromium does. The
scrollable overflow of a container and of the document projects a child with the parent's
`perspective` (as Chromium; the fork left it out). `perspective` and `preserve-3d` make a stacking
context and a containing block of absolutely positioned and fixed boxes; `backface-visibility`
does neither (measured).

**Paint.** The planes of a 3D context are collected by their stacking context and painted in the
order of the depth of their centres (`sort_planes`, stable: planes at one depth keep their paint
order; negative `z-index` first), hit testing in the reverse order. `backface-visibility: hidden`
drops a plane that shows its back (`Matrix4::shows_back`). A transform group with a perspective
is a layer rasterized at its largest scale (at least the device scale) and drawn with an inverse
mapping: each device pixel takes the bilinear value of the layer at the point that it shows, with
an anti-aliased edge from the distance to the group's bounds in device px (`draw_projected`). A
perspective group is not composited (its scale depends on the place) and, after a scroll that
moves the pixels (ADR 0075), it is damage whole (`scroll_oracle.rs`,
`script_scrolls_of_3d_transforms`: a flipped card, a cube and a plane in a perspective that the
viewport cuts, at the scales 1, 1.25 and 2; every frame equals a full render).

**Limits.** A matrix that is not finite maps the box to a point (it paints nothing and takes no
hits); `perspective()` below 1 px counts as 1 px; the layer scale of a perspective group is at
most 16 times the device scale near the eye (`max_scale_in`) and stays in the layer limits of
the transform layers. Hostile cases (`tools/swbtools/hostile_cases/transforms_3d.py`):
`preserve-3d` nested 1,000 deep, 10,000 planes in one context, `matrix3d()` with huge, tiny and
singular entries, `perspective: 1px` and `0.0001px` with planes through the eye, a 3D animation on
1,000 elements.

### 12. Smooth scrolling and `scrollend` (step 8)

Source: the fork's ADR 0175 section 2 and its `scroll_animation.rs` and `document/scrolling.rs`
(commit `e03fbc72`), without its snap parts (step 9). The numbers are Chromium 148 on Linux
(`tools/probes/smooth-scrolling.json`, three runs; the tests in `smooth_scrolling.rs`).

*The property.* `scroll-behavior: auto | smooth` is a property of the rare records (section 2); it
leaves the tables of M25 and M26. It is not inherited. `CSS.supports('scroll-behavior', 'instant')`
is false (`instant` is a value of the `behavior` option only). The viewport takes the value of the
root element; the value of `body` counts for nothing (`html { scroll-behavior: smooth }` smooths
`scrollTo()`, `body { ... }` does not). Each scroll container uses its own value: the box of a page
whose root says `smooth` scrolls at once, and one call of `scrollIntoView()` can move a box at once
and the viewport smoothly.

*What is smooth.* `behavior` of a call wins over the property (`instant` jumps, `auto` follows the
property). Measured as smooth when the property says so, and with `behavior: "smooth"` for each:
`scrollTo()`, `scroll()` and `scrollBy()` of the window and of elements, `scrollIntoView()`, the
setters `scrollTop` and `scrollLeft`, `focus()` (also the scroll of a focused element in a box),
`location.hash` and fragment links, and a traversal of the history in the same document (back and
forward restore the offset smoothly; a load of another document restores it at once). A scroll of
the user's (wheel, keys) is not affected by the property, as measured. `scrollBy()` counts from
where the content is, not from the target of a running scroll. `focus({preventScroll: true})`
scrolls nothing. `prefers-reduced-motion: reduce` changes nothing (measured with the new probe step
`reducedMotion`; swb has no such setting).

*The curve.* A smooth scroll over `d` px (the distance on the plane when both axes move) takes
`sqrt(d) / 60` s, at most 1.5 s, with `cubic-bezier(0.4, 0, 0, 1)`: the samples of 4,000 px in
Chromium 148 are the fork's (Chrome 159) to 1 px (frame by frame; `a_smooth_scroll_moves_as_in_chromium`, a unit test in
`crates/engine/src/scroll_animation.rs`).
The start: a call in an animation frame callback starts at the time of that frame, so the first
frame after it shows 2 px of 4,000; a call from a task (a timer, an event) starts at the next
frame, whose offset is the old one (`[0, 2, 9, 22, ...]`, the same call from a timer 1, 6 or 12 ms
after a frame). A call with the target that the running scroll has changes nothing. Another target
starts a new curve from where the content is (the duration comes from the new distance): a target
that moves by 1, by 10 or by any amount in each frame advances by 2 px in each frame. Each frame is
one step of the rendering update, before the `scroll` events and the animation frame callbacks of
the same update. The offsets of each frame are whole device px (step 2), so each frame moves the
pixels of the last one.

*Events.* Each frame of an animation that changes the offset fires `scroll` (the viewport's first).
`scrollend` (it bubbles for the document, not for a container; `cancelable` is false; there is no
`ScrollEndEvent`; `onscrollend` exists on the window, the document and elements) comes:

- in the frame of the `scroll` event for a scroll at once, after the `scroll` of the same target
  (`s E s:box E:box` for two targets, one pair after the other);
- two frames after the step that ends an animation (1 to 3 frames after its last `scroll`: the
  last offset can be reached one step before the curve ends);
- for an instant scroll that stops an animation: the `scrollend` of the animation, before the
  `scroll` event of the new position, and no other (`s+ E s`); a scroll to the offset where the
  animation stands gives `scrollend` without `scroll` in the next frame;
- not at all for a scroll that changes nothing, and not for the animation that a new smooth scroll
  replaces.

*The wheel and the keys (the decision for the owner).* Measured in headed Chromium 148 on Linux
(Xvfb; `xwheel` and `xkey` of the window cases): the wheel and the keys do animate. A key moves in
150 ms with `ease-in-out` (`cubic-bezier(0.42, 0, 0.58, 1)`) whatever the distance (an arrow 40 px;
Page Down and Space 525 px, which is 87.5 % of the viewport; End 29,400 px: all in 9 frames); keys
that come while the content moves start the curve again from where it is, to the sum of the
targets (three arrows 30 ms apart: 120 px in 13 frames). A wheel notch is 120 px (the GUI scrolls
48 px per notch: backlog) and takes about 195 ms with the same curve; a notch that comes while the
content moves starts again from where it is in about 170 ms (fit to one, two and three notches
30 ms and 200 ms apart, within 5 px). The container under the pointer moves the same way. The
property changes none of it. `scrollend` follows a key two frames after its end, and a wheel
gesture about 520 ms after its last notch. The engine therefore animates both, with `Page::
set_smooth_user_scroll(true)`, which the window sets. The default is off: the automation API and
the tests of earlier milestones expect that `input.wheel` and `input.key` move the content at once
(a step then reads the offset), and `scrollend` follows the scroll in the same frame. Turn it on
with `page.setSmoothScrolling` (`docs/automation.md`); steps and `wait` run the frames. The
probe's headless cases (no window) scroll at once in Chromium too (not measured as animated).

*Where the engine decides.* `DocumentState::scroll_container` (`document/scrolling.rs`) is the one
place that moves a container for a script, a link, the history and `reveal` (scroll into view,
with the container's own value for each one in the chain): at once, or by starting a record in
`ScrollAnimations`. A scroll at once stops the record of its container. The records are one per
container, in maps by node (a page with 10,000 containers pays a constant for each lookup).
`DocumentState::frame_time` is the time of the rendering update that runs, set by the page, for the
start of a call from a callback.

Limits: a record is at most 1.5 s long and one per container; `ended` and `cancelled` entries are
one per container and dropped when no script runs. Hostile cases
(`tools/swbtools/hostile_cases/smooth_scrolling.py`): a new target in each frame for 10 s, 10,000
containers, a chain of 10,000 `scrollend` listeners that scroll again, 10,000,000 px, 10,000 calls
in one task.

### 13. Scroll snap (step 9)

`scroll-snap-type`, `scroll-snap-align` and `scroll-snap-stop` are properties of the rare record
(section 2; they leave the initial-value table and the keyword table of M26). `scroll-padding` and
`scroll-margin` were there before (ADR 0028). All values and answers are Chromium 148's
(`tools/probes/scroll-snap.json`: 72 script cases with 100 queries, 66 window cases and 10 headless
cases with input; three equal runs but for the frames; CSS Scroll Snap 1,
<https://drafts.csswg.org/css-scroll-snap-1/>).

*Grammar.* `scroll-snap-type: none | [ x | y | block | inline | both ] [ mandatory | proximity ]?`;
a missing strictness is `proximity`, and `getComputedStyle` writes `x` for `x proximity` (it omits
`proximity`) and `x mandatory` for the other. `scroll-snap-align: [ none | start | end | center
]{1,2}` (block axis first; `start start` is written `start`); `scroll-snap-stop: normal | always`.
None is inherited.

*Areas* (`layout/src/snap.rs`, from the fork). A box with `scroll-snap-align` is a snap area of the
nearest scroll container above it (an absolutely positioned box of the one that contains it); the
area is its border box with `scroll-margin`, after the transforms between it and the container.
The fragments of an element that is split are one area. A container is a scroll container
(also with `overflow: hidden`) with `scroll-snap-type`, or the root element: its type is the
viewport's, with the root element's `scroll-padding`; the `body`'s type counts for nothing (measured:
`viewport-body-only`). `Scrollers::update` walks the fragment tree for areas only when the layout
has such a container (`is_snap_container`), so other documents pay one test in the walk they make
anyway.

*The choice* (`engine/src/snap.rs`). The specification leaves it to the browser. Measured:

- Each area gives one position on an axis (`start`, `end` or `center` of its box in the snapport,
  which is the scrollport less `scroll-padding`, percentages of the scrollport), clamped to the
  scroll range; an area larger than the snapport gives every position in which it covers the
  port (`x-large-areas`). The nearest position wins, the lower one for a tie (`scrollTo(105)` goes to
  0, `scrollTo(106)` to 210 for items 210 px apart).
- `proximity` snaps only when the position is at most a third of the scrollport away (inclusive).
- `scrollTo()`, `scrollTop = ...`, `scrollIntoView()`, `focus()`, a fragment link, a new layout
  and `Home` and `End` take the nearest position. `scrollBy()`, the arrow keys, Page Up, Page Down
  and Space take the nearest position in the direction of the delta from where the content is, and
  stop at an area with `scroll-snap-stop: always` that lies between (`x-stop-always`); with
  `proximity` and no position within reach in the direction the content stays where the delta put
  it, with `mandatory` and none in the direction (past the last position) it takes the nearest.
- An area counts for an axis only if it is visible on the other axis at the target. An axis with
  no such area keeps the offset; two areas that are not visible together: the nearer axis stays and
  the other looks again from its position (`both-visible-on-other-axis`). The choice for a target
  between two rows and columns of a grid is not always Chromium's (departures).

*A new layout* (`DocumentState::snap_after_layout`, after each layout). A snap container goes to the
element that it was snapped to, where it is now (`relayout-*`: the container resized, an item
resized or inserted before, `scroll-padding` changed), or snaps for the first time: at the first
layout (`x-initial-*`, also `proximity` and the viewport), after `scroll-snap-type` or
`scroll-snap-align` is added to a scrolled container, with a `scroll` and a `scrollend` event. A
container that moves is left alone until its animation ends.

*Scripts.* `DocumentState::scroll_container` is the one place (section 12): it takes the snap
position of its target (`SnapFrom::Position`, or `Offset(current)` for `scrollBy`) and animates to
it if the scroll is smooth; a smooth `scrollTo` ends on the snap position with one `scroll` and one
`scrollend` series (`smooth-script-ends-on-snap`). The other instant scrolls take this path too
(`DocumentState::scroll_to`, `set_element_scroll`; so `Page::scroll_to`, `scroll_element_to`,
the automation, the history restore and the zoom): the nearest position, noted as the element that
the next layout keeps. Only the scroll by the user, which has its snap position, skips the snap
(`scroll_to_exact`, `set_element_scroll_exact`). The history restore and the zoom snap because the
saved offset is a snap position in practice and a layout takes the nearest position anyway (not
probed).

*The keys, in a window.* A key in a snap container moves it to the next position in its direction
in the time and with the curve of a smooth scroll (`sqrt(d) / 60` s, `cubic-bezier(0.4, 0, 0, 1)`,
`key-big-*`; End: 1,790 px in 700 ms); keys that come while it moves count from the target of the
running move, so three quick arrow keys go one item (`key-down-3-quick`).

*The wheel, in a window* (X wheel notches of 120 px; `wheel-*`). The notches move the content as
without snapping (section 12: a notch in about 195 ms, notches that come while it moves add up).
One frame after the animation ends, a snap container goes on in 150 ms with the curve of a key
(`Motion::Snap`) to the nearest position at or beyond the offset in the direction of the wheel
(`SnapFrom::Wheel`): with positions 400 px apart, 120 px, 240 px and 360 px go to 400 (`wheel-1` to
`wheel-3`), 480 px and 720 px to 800 (`wheel-4`, `wheel-6`), and one notch up from 800 to 400
(`wheel-up-1`). `scroll-snap-stop` plays no part. `proximity` snaps
under the same reach (120 px stay where they are; their `scrollend` comes 520 ms after the last
notch, as without snapping). The gesture of a snapping container ends with its snap move: one
`scrollend`, 1 to 2 frames after the last step. The container under the pointer and the viewport
snap alike (`wheel-viewport-*`). A notch with a pixel delta (Playwright's wheel, a headless
Chromium, and the trackpad of a window) moves the content at once and snaps to the nearest
position, whatever its direction (`head-wheel-*`: 120 px from 0 go back to 0, 300 px to 400).

*The automation default* (`Page::set_smooth_user_scroll(false)`, the headless default): the wheel and the
keys move the content at once, as in earlier steps; a snap container then takes its snap position at
once: the wheel the nearest, a key the next in its direction, Home and End the nearest
(`DocumentState::user_snap_target`). The wheel adds the notches of a gesture (no more than 520 ms
apart, the same direction, the container still where the last one put it) and takes the nearest
position to the sum (`wheel_target`): Chromium moves at once and snaps when the notches stop, so
`head-wheel-3` (three notches of 120 px, 400 px apart) ends at 400 in both, and one notch stays at 0.

*Limits.* The cost of a choice is one pass over the areas of its container (`choose` is linear);
it runs once for each script call, each input event, each wheel animation that ends and each snap
container after each layout. The viewport's and each container's areas are kept for the last layout
only. Hostile cases (`tools/swbtools/hostile_cases/scroll_snap.py`): 100,000 areas in one container (300 scrolls),
containers nested 1,000 deep (the layout flattens boxes below 256 levels), a layout change in each frame
of a snapping container for 600 frames, and 3,000 wheel notches on a container with 10,000 areas.

*Areas larger than the port.* When an area is larger than the snapport, every offset at which the
area covers the port is a snap position (CSS Scroll Snap 1 section 6.2), so a container has a
range of positions, not one, for such an area. At a zoom of 110 % the viewport is 200 / 1.1 =
181.82 CSS px high and `html` items are 200 px high: each offset from the start of an item to
start + 18.18 px is a snap position, and a `scrollTo` sweep in swb gives them (7 gives 7.27, 21 to
105 give 18.18). This is the covering rule, not a unit error. Chromium 148 is not measured at this
zoom (backlog).

### Departures

Differences that stay (reasons and numbers: the tables in the tests):

- Tolerances of `smooth_scrolling.rs`, departures in effect (Chromium's frames are not exactly
  16.67 ms apart; virtual time has no place of an input in its frame): the curve within 2 px plus
  the slope times 1.5 ms; the lag between the last change of the offset and `scrollend` 1 to 4
  frames against 1 to 3; a retarget within 4 px; the first frames after a call within 3 px; the
  window cases within 12 % of the distance. The wheel durations (195 and 170 ms) and the end of a
  gesture (520 ms) are fits, not measured rules.

- `min-width: auto` of a box with a ratio and a definite height: Chromium grows the width to the
  min-content width (blocks, flex and grid containers, buttons, selects, check boxes; not with a
  scrolling `overflow`); swb keeps the width from the ratio (`minw-*`).
- Ratios of 1e-9 (heights beyond the length limit): Chromium gives 0 or the content height; swb
  clamps to 33,554,432 px. Both are bounded (hostile cases `aspect-ratio-extreme-values`).
- The intrinsic sizes of `range`, `color`, `file` (a button in swb), `date` and list boxes, the height of a `select`
  and the baseline of clipped inline controls: not ratio rules; backlog items.
- `1fr 2fr` columns with ratio items (the old backlog item).
- Step 5 (`css_second_set_small.rs`, `DEPARTURES` and `OTHER_DEPARTURES`): text is not justified,
  so `text-align: justify` and `text-align-last: justify` align to the start (22 rows of rects
  and characters); `calc()` in `orphans` and `widows` is written as the rounded integer in
  `element.style` (8 values; Chrome's text since ADR 0208); `caret-color: AccentColor` is valid; the legacy `page-break-*` names with `var()` store the
  value of the longhand (3 values); `scrollbar-gutter` takes no space (2 rows); `paint-order` is
  ignored in SVG (1 row); the stroke of 20 px and the stroke with an underline and a shadow differ
  at the corners and the bottom by 1 to 3 px of ink (4 rows); the text that an ellipsis cuts has one client
  rectangle (2 rows); nested quotation marks of different languages take the marks of the
  element (1 row); `-webkit-line-clamp` aligns its ellipsis with the text, where Chromium puts it after the aligned
  text, also outside the box (the probe case `line-clamp-ellipsis-right`, 1 row; the layout test
  `webkit-line-clamp` is unchanged). `caret-color` and
  `scrollbar-color` interpolate as colors, as in Chromium; the search button of videojs.org still
  gets no `scrollbar-color` transition when it is tabbed to or hovered (backlog).
- Step 6 (`border_image.rs`, `DEPARTURES` and `OTHER_DEPARTURES`): `border-image` is not
  interpolated (an animation changes the value at the middle; Chromium interpolates the numbers of
  a slice, widths and outsets that are all numbers or all lengths, and cross-fades the source; 4
  rows). An inline box that wraps draws one whole border image around each line fragment; Chromium
  cuts one image over the fragments (`box-decoration-break: slice`; 82 points of
  `px-inline-wrapped`; `clone` is not supported). A slice of `33.3% 16.7%` with `round` gives
  copies of 20 px where Chromium's copies follow another period (about 23.5 px; 8 points): the
  cause is the fractional vertical percentage of the slice (31 % and 34 % differ too); slices in
  numbers and `10 16.7%` are equal. A `space` part with more than 1,024 visible copies is
  stretched (section 10), so its gaps vanish; Chromium keeps them.
  A conic gradient with `repeat` and a hard stop in copies of 17 px differ in 3 and 5 points.
  The text of the longhands and of `cssText`: `-webkit-border-image` is an alias for
  `element.style` (6 rows); `-webkit-mask-box-image` is not known (6 rows); the image forms that
  swb's parser does not share with Chromium (`-webkit-gradient()`, the prefixed gradients,
  `cross-fade()`, `element()`, `paint()`, the computed text of `image-set()` and of
  `currentcolor`, an empty `url()`: 12 rows, the same as for `background-image`); `border-block`
  with `border-image`, the order of the reset longhands after `border`, and the rejoining of
  `border-image: initial` into `border` (3 rows). Bilinear samples of a scaled image differ from
  Chromium's by up to 8 levels at the edges of the source pixels; the test compares the colors
  of the picture within that and skips points that are no color of the picture.
- Step 7 (`transforms_3d.rs`, `DEPARTURES` and `OTHER_DEPARTURES`): planes of a 3D context that
  cross are not split; the order comes from their centres (the specification splits them).
  Paint containment flattens a 3D space, as the specification says (CSS Transforms 2 section
  7.1); Chromium 148 keeps it (1 row, 256 points of `px-card-contain-paint`).
  `content-visibility: hidden | auto` and `contain: paint` force a flat context in swb, for the
  same reason. The edges of planes at the scale 1.25 (2 of 316 points) and near the eye (3 of
  900 points) differ in one anti-aliased edge pixel each, by up to 96 levels of a channel. A sticky box in a 3D space is not a plane.

- Step 8 (`smooth_scrolling.rs`; no row in `DEPARTURES`): the wheel and the keys scroll at once
  unless the page sets `set_smooth_user_scroll` (the GUI does); the `scrollend` of a wheel in the
  default mode comes in the frame of its scroll (Chromium: 520 ms after the last notch). The
  frames of an animation sit on the grid of the page's frames: Chromium's rendering updates are
  16.67 ms apart on average, with jitter, so the tests compare the offsets within the slope of the
  curve times 1.5 ms. `scrollend` is 1 to 3 frames after the last `scroll` in both browsers, but
  not always the same number in the same case (rounding of the last offsets). The curve of a wheel
  notch that comes while the content moves is a fit (170 ms), not a measured rule; keys that come
  while one moves keep 150 ms. The `behavior` option of `scrollTo()` and `scrollIntoView()` in a
  hidden or removed element, and `smooth` inside frames whose parent scrolls, are not measured.
  `find` in the page and the caret reveal of an edit scroll at once.

- Step 9 (`scroll_snap.rs`, `DEPARTURES`, 19 rows): swb has no negative scroll offsets, so a snap
  container with `direction: rtl` does not scroll to the left (`x-rtl`, 2 rows); a target between two
  rows and two columns of a grid, and between two columns of a viewport that snaps on both axes,
  go to another area than in Chromium (`both-grid` 2 rows, `viewport-x-both` 1 row); Chromium
  ignores the wheel notches that come 300 ms after the one that snapped (`wheel-4-300`, 1 row) and
  goes one notch further than the snap position of an area larger than the port
  (`wheel-large-3`, `wheel-large-areas-1` and `-3`, 5 rows); a key while a key moves restarts the
  animation in Chromium, with a `scrollend` for the one that it replaced, where swb goes on with
  one (`key-down-3-quick` and `key-right-3-quick`, 6 rows); without animation (the automation
  default) each notch and each key takes its snap position at once, where Chromium moves
  by the notches that come in one frame (`head-wheel-3`, `head-key-down-3`, 2 rows; the events and
  the frames of the `head-*` cases are not compared). A touchpad (winit's pixel deltas) goes in the
  direction of its notches like a mouse wheel; Chromium snaps to the nearest position at the end of
  its gesture.

### Limits of section 1

The growth adds no passes: the grown height comes from the layout that the box already does. The
hostile cases (`tools/swbtools/hostile_cases/aspect_ratio.py`) run 10,000 buttons with ratios in
a wrapping flex row, nested grids 50 levels deep and extreme ratios; layout results are cached per
item and size as before.

## Consequences

- Step 9: `scroll-snap-type`, `-align` and `-stop` leave the initial-value table (99 properties
  remain) and the keyword table of M26 (`OTHER_VALUES` has 37 rows; the two exit-test pins change
  with comments). `computed_style.rs` counts three more properties (310, and 304 for the place of
  `-webkit-mask-position-x`). The page fixtures that set `scroll-snap-*` or `scroll-padding` (ars-technica,
  videojs, wikipedia, youtube-watch, bbc, github-swb) do not change: `just snapshot` is equal.
  `UserInput` moved to `scrollers.rs` and has `KeyEnd` for Home and End.

- Step 8: `scroll-behavior` leaves the initial-value table (102 properties remain) and the keyword
  table of M26. `ScrollRequest` and `EngineHost::scroll_into_view` of `swb-web` have a `motion`.
  Four page fixtures set `scroll-behavior: smooth` (github-swb on `html`, osm-zagreb on `:root`,
  bbc and youtube-watch on inner boxes): their static layouts and pictures do not change (the
  snapshots are equal); the scrolls that their tests make wait for the end (the Tab order of
  GitHub, `github_swb.rs`, runs the event loop until `Page::scrolls_running` is false). Existing
  tests that expected `behavior: 'smooth'` to scroll at once lost their three departure rows
  (`geometry/departures.rs`); `computed_style.rs` counts one more property (305, and 299 for the
  place of `-webkit-mask-position-x`). The probe tool has the step `reducedMotion`.

- Step 5: one page fixture changes, `wikipedia-web-browser`: its `q { quotes: '"' '"' "'" "'" }` gives
  straight quotation marks, as in Chromium (the scores of `swbtools compare --all` are the same). The
  `videojs-departures.json` entries of `scrollbar-color` shrink to the tab and hover groups. The 16 rare properties of step 5
  leave the initial-value table of M25 (11 of them also the keyword table of M26). A `lang` attribute change runs the counter pass.

- One page fixture changes: `osm-zagreb` at 700 px (a stretched button whose icon is higher than its
  content box keeps the icon at the top; the 1280 px layout and all scores are unchanged).
- `aspect::applies_to` now includes controls; code that calls it for width rules (shrink-to-fit,
  positioned, intrinsic widths) applies the ratio to them.
