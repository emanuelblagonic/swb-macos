# ADR 0007: Style system

- Status: accepted
- Date: 2026-10-02

## Context

The `style` crate turns parsed stylesheets (`css` crate) and the DOM (`dom`
crate) into one computed style per element. Layout, paint and the engine
use its output. The design must:

- follow the CSS specifications (Cascade 4, Values 4, Variables 1, Display 3,
  the property specifications) and the HTML rendering section;
- match Chromium where Chromium differs from a specification, because swb
  compares its rendering with Chromium;
- be fast enough for real pages: the Wikipedia target has about 7,600 nodes
  and 4,000 rules;
- never panic on content from the network.

## Decision

### Data flow

```
Stylist::new(quirks)             UA sheet, quirks sheet, hint rules
Stylist::add_author_sheet(...)   author sheets, in document order
compute_styles(doc, stylist, env, states, base_url) -> StyleMap
```

1. **Parsing** (`properties`, `parse`). When a sheet is added, each
   declaration is parsed into one `PropertyDeclaration` per longhand:
   a specified value (`LonghandValue`, one variant per longhand, generated
   by the `longhands!` macro in `properties/ids.rs`), a CSS-wide keyword, an
   unparsed value with `var()`/`env()` references, or a custom property.
   Shorthands expand at parse time. Logical properties map to physical
   sides for horizontal, left-to-right text (they are aliases).
   Declarations of a block are split by importance and deduplicated.
   Unknown properties are dropped (trace log).
2. **Rule storage** (`stylist`). Each selector of a rule becomes a `Rule`
   with a shared `Arc<DeclarationBlock>`, an origin (user agent,
   presentational hint, author), a sort key (specificity, source order), an
   optional `@media` condition chain and up to four ancestor hashes. Rules
   are bucketed by the key of the rightmost compound selector (ID, class,
   local name, universal). `::before`, `::after` and `::marker` rules have
   their own buckets. `@supports` is evaluated when a sheet is added (a
   declaration is supported if the property parser accepts it); `@media`
   when styles are computed.
3. **Cascade** (`cascade`). The tree is walked iteratively. For each
   element: look up candidate rules in the buckets, skip rules whose
   ancestor hashes are not in the ancestor Bloom filter, match the rest,
   sort them, and pick the winning declaration of each property in the
   order of CSS Cascade 4 (UA `!important` > author `!important` (style
   attribute first) > author normal (style attribute, rules, then
   presentational hints) > UA normal). An author-level `revert` skips the
   remaining author declarations of that property, so the UA value wins.
4. **Computing**. Start from the inherited values of the parent
   (`ComputedStyle::inherit_from`), compute custom properties, then
   `font-family` and `font-size` (other values depend on them), then all
   other longhands. Unparsed values are substituted and parsed here;
   invalid ones become `unset`. Then the fixups: blockification, `float`
   of absolutely positioned boxes, zero border widths for `none` styles,
   the `overflow` pairing rule, and `display: contents` computes to `none`
   for replaced elements and form controls (CSS Display 3, "unbox").
5. **Pseudo-elements**: `::before`/`::after` when a rule sets `content`
   (not on replaced elements), `::marker` for every `display: list-item`
   element.

### Specified and computed values

Keyword properties and colors store their computed value directly. Lengths
are specified as `SpecifiedLengthPercentage` (with `calc()` trees) and
computed with a `LengthContext`. Colors in all CSS Color 4 syntaxes are
converted to sRGB at parse time; `currentColor` stays symbolic. `url()`
values are resolved against the sheet's base URL at parse time.

### Custom properties

Custom properties are inherited through a shared `Arc<HashMap>`. An element
that declares none shares its parent's map. Declared values with `var()`
are resolved with a depth-first search; properties in a cycle become
invalid. Substitution is bounded (100,000 component values counted
recursively and 12 MB of text in them, for all custom properties of an
element together and for each other value; 128 nested references; 64 levels
of functions and blocks in a result) so that exponential expansion cannot hang the browser and values
cannot grow deep enough to overflow the stack.

### User-agent stylesheet and presentational hints

`ua.css` is based on the CSS of the HTML Living Standard's rendering
section (CC BY 4.0, attributed in the file), with Chromium's values where
they differ (marked in the file). `ua-quirks.css` holds the quirks mode
rules. Presentational hints that the HTML specification writes as CSS are
in `hints.css` (added at hint level, specificity 0); the others (legacy
colors, dimensions, `cellpadding`, table `border`, `<font>`) are computed in
`hints.rs`.

### Chromium compatibility

- Absolute font size keywords use Chromium's sizes (`small` is 13px), not
  the CSS Fonts 4 scale factors. (Corrected 2026-10-07: the sizes are
  measured with `swbtools measure font-size-keywords`, not taken from
  Blink's tables.)
- The monospace font size quirk: `ComputedStyle::font_size_origin` records
  whether a font size came from a keyword, is relative to one, or is
  absolute. When the family changes to or from the single generic
  `monospace`, keyword-derived sizes are recomputed for a 13px default
  (Blink's `FontBuilder::CheckForGenericFamilyChange`).
- Border and outline widths snap to whole pixels (device pixel ratio 1).
  They snap to device pixels at the scale of the page (ADR 0063 section 5).
- `align` attributes use the `-webkit-` text-align values.
- Headings have no special sizes inside sectioning elements (Chromium
  removed those rules).
- `text-align: match-parent` keeps the parent's `start`/`end` (CSS Text
  resolves them to `left`/`right`), so that `th` inside a list item is
  still centered by `-internal-center`.
- In quirks mode, tables inherit `color` (the specification uses the
  body's color).
- `user-select: auto` takes `none`/`all` from the parent in the computed
  value (the specification does this for the used value).
- `img`, `video`, `canvas`, `iframe`, `embed`, `object` and text inputs
  have `overflow: clip`, as in Chromium's user-agent sheet.

### Validation against Chromium

The computed values of about 80 properties for every element of the three
fixture pages were compared with Chromium's `getComputedStyle` (JavaScript
disabled, as in swb). The remaining differences are: resolved values that
are not computed values (`min-width: auto` is reported as `0px`, the
initial `serif` as `"Times New Roman"`), `@supports (mask-image: ...)`
branches (swb has no masks, so it takes the fallback branch), counters in
`content`, and `<source>` elements, which are outside Chromium's flat tree.
The comparison also found that Wikipedia's media queries use `calc()`
(`(min-width: calc(640px - 1px))`); the `css` crate now evaluates math
functions with absolute units in media features.

### Performance

Two optimizations made Wikipedia's style computation 10 times faster:

- **Ancestor Bloom filter** (`bloom`), as in Servo and Blink: a counting
  Bloom filter holds the IDs, classes and tags of the current element's
  ancestors. Most rules with descendant combinators are rejected without
  walking the tree. The `css` crate does not expose selector components, so
  the ancestor keys are read from the selector's canonical serialization. A
  test checks that the filter does not change any computed style on the
  fixture pages.
- **Class lists** are split once per document, not for each `has_class`
  call.

Elements with the same parent style, the same matched rules and no hints,
`style` attribute or `content` rule share one `Arc<ComputedStyle>`.

Measured on the Wikipedia fixture (release build, 1280x800): 8 ms for
`compute_styles`, 3 ms to parse its two stylesheets and build the stylist.

## Consequences

- Adding a longhand means one line in `ids.rs`, a parse arm in
  `longhand.rs`, a compute arm in `compute.rs`, a field in
  `ComputedStyle` with its initial value in `ComputedStyle::new_initial`,
  and an entry in `allows_quirky_length` (`longhand.rs`) if the property
  accepts unitless lengths in quirks mode.
- Values that depend on layout (percentages) stay as `LengthPercentage` in
  the computed style; layout resolves them.
- Not supported yet: `@font-face`, `@import` (the engine loads imports),
  `@container`, `@keyframes`/animations/transitions,
  transforms, filters, masks, shadows, grid templates,
  `quotes`, `::first-line`/`::first-letter`/`::placeholder`, `:visited`
  styles, `white-space-collapse`/`text-wrap-mode` as separate longhands,
  `tab-size` lengths, string `list-style-type` values, relative color
  syntax, writing modes and right-to-left logical properties.

## Update (2026-10-04)

Changes up to the end of milestone M2 (tables, forms) that the sections
above do not describe:

- `::placeholder` is supported (the "Not supported yet" list above is out
  of date for it). Its rules have their own bucket, like `::before`,
  `::after` and `::marker`. An `input` or `textarea` with a `placeholder`
  attribute always gets a placeholder style (the user-agent sheet has a
  rule for it); layout uses it for the placeholder text.
- Form-control pseudo-classes (`:checked`, `:disabled`, `:enabled`,
  `:placeholder-shown`, `:valid`, `:invalid`, `:read-only`, `:required`,
  ...) come from attributes (`element.rs`), except `CONTROL_STATES`
  (`:checked`, `:placeholder-shown`, `:valid`, `:invalid`), which the page
  passes in `ElementStates::controls` from the current state of the
  controls that it knows (ADR 0013); other elements get them from
  attributes too. `DisabledElements` computes the disabled state of all
  elements in one tree walk.
- Table properties: `border-collapse`, `border-spacing` (stored as two
  internal longhands, `-swb-border-spacing-horizontal` and `-vertical`,
  which are not valid property names in stylesheets), `table-layout`,
  `caption-side` and `empty-cells`. `hints.rs` also maps `cellspacing`,
  `bordercolor`, the body margin attributes, `hr`, `iframe frameborder`
  and the `width`, `height`, `hspace`, `vspace` and `border` attributes
  of replaced elements.
- Chromium compatibility: tables drop the `-webkit-` values of
  `text-align` (Chromium's `StyleAdjuster`), so `<center>` and `align` do
  not align the content of their cells. `overflow: clip` also applies to
  `select` and to all `input` types except `range`, `checkbox` and
  `radio`, not only to text inputs.
- Ancestor Bloom filter: the css crate now gives the ancestor keys of a
  selector (`Selector::ancestor_keys`); the style crate no longer reads
  them from the selector's serialization. The keys are the same.
- Masks are supported (ADR 0018), so `@supports (mask-image: ...)`
  takes the same branch as in Chromium; the validation difference and
  the "Not supported yet" entry above are out of date for masks.

## Update (2026-10-04, M3 grid)

Grid layout ([ADR 0017](0017-grid-layout.md)) added the grid properties
(the "Not supported yet" list above is out of date for grid templates):

- Longhands `grid-template-columns`, `grid-template-rows`,
  `grid-template-areas`, `grid-auto-columns`, `grid-auto-rows`,
  `grid-auto-flow`, `grid-row-start`, `grid-row-end`,
  `grid-column-start`, `grid-column-end`, `justify-items` and
  `justify-self`; shorthands `grid-row`, `grid-column`, `grid-area`,
  `grid-template` and `grid`. `place-items` and `place-self` set the
  `justify-*` longhands too; `justify-items` and `justify-self` are no
  longer in the list of accepted but ignored properties.
- Track lists are generic over the length type (`GenericTrackList<L>`):
  the specified value holds specified lengths, the computed value
  `LengthPercentage`. `repeat()` is kept as written; layout expands it.
  A track list carries the positions of its line names
  (`LineNameTable`) and the index of its automatic repetition, built once
  when the declaration is parsed and shared by all computed values;
  `GridTemplateAreas` indexes its areas by name. Layout then finds a name
  without walking all names of a grid. The fields that this data comes
  from are private (read through accessors), so it cannot get out of
  date.
- `justify-items: legacy` computes to `normal`, `legacy center`,
  `legacy left` and `legacy right` to the position (as Chromium resolves
  them for grid items); `legacy` is not inherited.
- `subgrid` and `masonry` are invalid values, so `@supports` with them is
  false.

## Update (2026-10-07, media elements)

Media elements ([ADR 0020](0020-media-elements.md)) changed three
things:

- `aspect-ratio` keeps `auto`: the computed value is `AspectRatio {
  auto, ratio }` (it was one optional ratio, which lost `auto`).
  `AspectRatio::preferred` gives the ratio that layout uses: with
  `auto`, the natural ratio of a replaced element wins (CSS Sizing 4
  §7.1). A degenerate ratio is kept as no ratio, so the value behaves as
  `auto`.
- The `width` and `height` attributes of `<video>` also map to
  `aspect-ratio: auto w / h` when both are lengths (HTML "map to the
  aspect-ratio property (using dimension rules)"). `<img>` and image
  buttons do not get this hint yet.
- New longhand `object-position` (`<position>`, initial `50% 50%`).
  Paint uses it and `object-fit` for the images of `<img>` and the
  posters of `<video>`.

## Update (2026-10-07, responsive images)

- `ElementStates::dimension_sources` maps an `<img>` in a `<picture>`
  to the selected `<source>` that has a `width` or `height` attribute
  (HTML's "dimension attribute source"). The page computes it when it
  selects image sources (`engine/src/image_source.rs`). `hints.rs` then
  takes both dimension attributes of the image from that source (a
  missing one gives no hint), and `hspace`, `vspace` and `border` from
  the image, as Chromium does. A change needs a full restyle;
  `ElementStates::changes` does not report it.
- The css crate evaluates the `sizes` attribute (`source_size`) with
  media conditions and a length evaluator whose relative units, also in
  math functions, resolve against the `MediaEnvironment` (media queries
  in stylesheets still accept only absolute units in math functions).

## Update (2026-10-07, counters)

CSS counters (CSS Lists 3 §4,
<https://www.w3.org/TR/css-lists-3/#auto-numbering>) are supported.
For the validation difference "counters in `content`": the computed `content` of
a pseudo-element now holds the text of its counters, where Chromium's
`getComputedStyle` reports `counter(...)`; the text matches Chromium's.

- Longhands `counter-reset`, `counter-increment` and `counter-set`
  (`CounterList`: names with integers, at most 256 per value).
  `reversed()` is invalid and `counter()`/`counters()` accept only a
  counter style name (no strings, no `symbols()`), as in Chromium 148.
- **Where counters are computed.** `counters::resolve` runs at the end of
  `compute_styles`, as a second walk over the elements with the finished
  `StyleMap`. It replaces `counter()` and `counters()` in the computed
  `content` of `::marker`, `::before` and `::after` with strings, and it
  stores the ordinal value of each list item
  (`StyleMap::list_item_ordinal`), which layout shows in markers with
  `content: normal`. Style, not box construction, because:
  - the order that counters need (an element, its `::marker`, its
    `::before`, its children, its `::after`, without elements that
    generate no box) follows from the computed styles and the element
    names (lists, replaced elements and form controls); Chromium computes
    counters at the same point (layout tree attachment) from the same
    information;
  - style already resolves the rest of `content` (`attr()`), so layout
    keeps one source of generated text (`content_text`);
  - box construction is split over several builders (blocks, inline
    content, tables, flex and grid items, form controls) and runs for
    every layout; counters change only when styles change, and a change
    of a counter value changes a pseudo-element style or an ordinal, which
    `StyleMap::same_styles` detects.
  The cascade walk is pre-order only and `::after` comes after the
  children, so the counter pass is a separate iterative walk with enter
  and leave steps. It costs about 0.3 ms on the Wikipedia fixture.
- **Cost.** Each counter name has a stack of the counters in scope, and
  each tree depth a list of the counters whose scope ends with the
  element at that depth: linear in elements plus counter operations. The
  nesting of one name is bounded by the tree depth (512), and the text of
  all `counter()` and `counters()` items of a document by 4 MiB (a long
  `counters()` separator in deep nesting could otherwise produce
  gigabytes; each value counts at least one byte; after the limit,
  counters are removed without text). In layout, all generated text of
  a box tree (the `content` of `::before`, `::after` and `::marker`,
  counters included, and list marker numbers) is limited to 1 MiB
  (`MAX_GENERATED_TEXT` in `layout/src/box_tree.rs`; added 2026-10-08):
  one `content` string can apply to every element, and 100 KB on 3,000
  elements took 13 GB in layout before the limit. Each run of counters
  and short strings in a `content` value becomes one string; longer
  strings stay shared. The
  counter properties of an element are combined once per distinct set of
  counter lists (computed values share their lists; at most 1024 cached
  sets). The item counts of reversed lists come from one more walk over
  the document, made only when a reversed list without `start` has an
  item.
- **Chromium compatibility.** Where Chromium 148 differs from CSS Lists
  3, swb follows Chromium (measured with Chromium's DOM snapshots, CDP
  `DOMSnapshot`; Blink's `CountersAttachmentContext` and
  `ListItemOrdinal`, BSD-3, were read for ideas to explain the
  measurements). The module documentation of `counters.rs` lists all
  differences. The main ones:
  - a `counter-reset` on an element that inherits a counter of the same
    name from an ancestor's scope has a scope that ends with the element
    (the specification's heading example gives "B.3", not "B.1");
  - elements and pseudo-elements with `display: contents` do not change
    counters; `::marker` ignores the counter properties; `counter()` of
    a missing counter is 0 and creates no counter; an increment that
    would overflow is ignored;
  - the `list-item` counter comes from HTML elements, not from
    presentational hints: `ol`, `ul`, `menu` and `dir` reset it (`ol`
    from `start`), HTML `li` list items increment it, `value` does not
    change it, and the computed counter properties stay `none`. That a
    reversed `ol` without `start` resets it to 1 and that `value` is
    ignored is what Chromium shows after the first layout of a page (a
    timing artefact): after a later change that makes Chromium update
    counters (measured: inserting an element whose `::before` uses
    `counter()`, setting `counter-increment` on an element, or toggling
    `display` on `body`; inserting a plain `li` is not enough), all lists
    of the page change: a reversed list resets it to its number
    of items plus 1 (the first item shows the number of items), and
    `li value=20` gives 20 (in a nested counter; the next item gives 1).
    swb runs no scripts and keeps the first-layout values;
  - markers do not use the `list-item` counter but the ordinal value of
    the HTML specification, which `value`, `start`, `reversed` (item
    count) and `counter-set`/`counter-increment` of `list-item` on the
    item change. Layout no longer numbers list items. Elements with an
    atomic box are not list items, also with `display: list-item`:
    replaced elements, form controls (also `button`), `iframe`, `embed`,
    `svg`, `fieldset`, `progress`, `meter`, `br` and `wbr` (measured;
    `element_kinds.rs`, whose `is_replaced_element` layout uses too, and
    which also holds the cascade's list of elements without `::before`
    and `::after`). The content of `progress`, `meter` and drop-down
    `select` and the child elements of `option` do not take part in
    counters; the options of a list-box `select` do, and Chromium decides
    "list box" from `size` alone (`multiple size=1` is a drop-down);
    `wbr` ignores its counter properties (measured).
    `::before` and `::after` with `display: list-item` are list items,
    but layout does not draw their markers.
- Not supported: style containment (`contain: style`, also in `content`
  and `strict`), which in Chromium limits the scope of counters and makes
  the element a list owner.
- `start` and `value` follow the HTML rules for parsing integers
  (`start="3x"` is 3); values outside the `i32` range are ignored, as in
  Chromium. The parser (`hints::parse_integer`) now ignores leading
  zeros when it limits the number of digits.
- `details > summary` has `counter-increment: list-item 0` (HTML
  rendering section; Chromium's computed value), so it does not change
  the numbers of the list items after it.
- The `square` symbol is U+25A0 in markers and in `counter()`, as in
  Chromium (CSS Counter Styles 3 has U+25AA).
- `calc()` in an `<integer>` rounds to the nearest integer, halves
  toward positive infinity (CSS Values 4, "Range Checking",
  <https://www.w3.org/TR/css-values-4/#calc-range>; Chromium:
  `calc(-1.5)` is -1).

## Update (2026-11-07, cascade layers, M10 feature 1)

CSS Cascade 5 layers
(<https://www.w3.org/TR/css-cascade-5/#layering>). Before, the rules of
`@layer` blocks joined the parent list and statements were dropped; GitHub
has 6,341 of its 16,282 rules in layers. The rules below are the spec's and
the measurements of Chromium 148 in `tools/probes/cascade-layers.json` (215
cases; `crates/engine/tests/cascade_layers.rs` runs them against the stored
answers `tests/data/web-cascade-layers.json`, with JavaScript on, and the
style and box rows again with JavaScript off).

- **Model.** `swb_css` keeps the structure: `CssRule::LayerBlock` (a
  `LayerName` or none for an anonymous layer, and the rules),
  `CssRule::LayerStatement` (names), and `ImportRule::layer`
  (`layer`, `layer(name)`). The CSSOM model has `RuleKind::LayerBlock` and
  `LayerStatement`; the bindings have `CSSLayerBlockRule` (`name`,
  `cssRules`, `insertRule`, `deleteRule`) and `CSSLayerStatementRule`
  (`nameList`); `type` is 0.
- **Syntax.** A layer name is identifiers joined by `.` with nothing between
  (not even a space; comments are fine: `a/**/.b`). A statement is a
  comma-separated list of names; one invalid name drops the statement. A
  block has one name or none; `@layer a, b {}` is dropped. CSS-wide keywords
  (`initial`, `revert-layer`, ...) are valid names. `@layer` inside a style
  rule is dropped (nesting is not supported). `@layer` statements do not end
  the `@import` window; blocks do. `insertRule` takes both kinds, with
  Chromium's `SyntaxError` texts for sheets and for grouping rules.
- **One layer tree for the document** (`crates/style/src/layers.rs`): all
  author sheets, in document order, add to one tree. A node is a name path
  (`a.b` and `a { @layer b {} }` are the same node); each anonymous block
  and anonymous `@import ... layer` is a node of its own. The stylist
  records the declarations (statements, blocks, `@import ... layer`) as a
  list of events, not an order.
- **Order = first declaration.** The rank of a layer is its place in a
  post-order walk of the tree in which the children of a layer come in the
  order of their first declaration: sublayers rank below the layer's own
  rules, and the unlayered rules (the root) rank last. A sublayer declared
  late (`a.y` after `b`) stays inside `a`, so it ranks below `b`.
- **A declaration only counts where it applies** (measured): inside an
  `@media` that does not match or a false `@supports`, a declaration does
  not give the layer a place (`@media (min-width:5000px){@layer a,b;}` then
  `@layer b{} @layer a{}` orders b before a). A sheet that does not apply
  (a `media` attribute that does not match, `disabled`) does not count.
  `@import url(missing.css) layer(a)` counts although nothing loads
  (Chromium counts a failed import); an import with a false `supports()` or
  media does not. Because `@media` depends on the viewport, the ranks are
  computed with the media evaluation (`Stylist::layer_ranks`, once per
  `compute_styles` and per `getComputedStyle`), from the events:
  O(declarations), no recursion (dotted names make the tree as deep as the
  input is long). The tree keeps the last ranks, keyed by the values of the
  `@media` chains that hold declarations, so a page with many layers does
  not pay O(layers) per style flush (the review measured 60,000 layer
  names and 2,000 flushes: 1.93 s without the cache).
- **Cascade.** Normal declarations: origin, then layer rank, then
  specificity, then source order (`matching_rules` sorts by that key; each
  rule holds its layer node). `!important` reverses the layers: the first
  layer wins, the unlayered rules are weakest, and a parent's own rules lose
  to its sublayers; inside a layer, specificity and order as before. The
  `style` attribute stays above all rules of its importance. Presentational
  hints stay below all author rules, also layered ones (measured:
  `<img width=10>` against a layered `width`, `<font color>`).
- **`revert-layer`** drops the author declarations of its own layer and of
  all layers above it in the layer order, whatever their importance, and
  then cascades what is left (measured). So: in the first layer it reaches
  the user-agent and hint level (`<font color=red>` stays red, which
  `revert` does not allow); an unlayered rule rolls back to the last layer;
  the `style` attribute rolls back to the unlayered rules; an `!important`
  `revert-layer` in layer `a` does not see the `!important` rules of the
  layers after `a` (they stand above it in the layer order) but sees the
  normal rules of the layers before it. Implementation: each group of
  author declarations has a position in the layer order (hints 0, layers
  from 1, unlayered, `style` attribute); a winning `revert-layer` records
  its position per property, and declarations at that position or above are
  skipped. A value that comes from `var()` stays `unset`. Custom properties
  work the same way.
- **Limits.** At most 65,536 layers per document (further layers and their
  rules are ignored with a warning); the parser's block depth limit of 64
  applies to `@layer` blocks; names of any length are linear in the input.
  Hostile pages: `layers-*` in `tools/swbtools/hostile_cases/generic.py`.
- **`@font-face` in a layer** applies as if it were outside (Chromium).
- **Departures.** (The sheets of `@import` load since ADR 0193.)
  `adoptedStyleSheets` (M10 feature 5) must add its sheets after the
  document's, to the same tree. Rules that swb's parser still drops (`@page`,
  `@namespace`, `@container`) have no CSSOM objects.
- Cost: GitHub (JS off, `swbtools perf`, three runs each), style 24.0 to
  24.4 ms before and 23.9 to 24.6 ms after; the stylist build (parse and
  index) 62.9 to 64.6 ms before and 65.5 to 66.9 ms after (the layer tree
  and the layer of each of 16,282 rules).

## Update (2026-11-15, cheaper comparison and pseudo-elements, M11 feature 4)

A hover change restyles the document and compares the old and new styles
(`StyleMap::same_styles`). On GitHub the comparison was 71 % of the change
(2,131 custom properties per element, each lookup a SipHash lookup); on Ars
Technica the cascade of `::before` and `::after` of every element was 36 %.

### Sharing of custom-property maps

- **What.** `CustomProperties` is `Eq`, so `Arc<CustomProperties>`
  comparison checks the pointer first. A map has a fingerprint: the wrapping
  sum of a 64-bit hash of each entry (name and value), which `insert`,
  `invalidate` and the reset of non-inherited properties keep up to date. It
  does not depend on the insertion order. The hash of an entry reads at
  most the first 16 component values of the value (nested ones counted) and
  the first 64 bytes of each string, so its cost does not grow with the
  value (the review measured a page with a 1 MB inherited property and
  20,000 elements with their own custom properties: 6 s of style with a
  hash of the whole value, 41 ms with the bound; base 36 ms). Equality
  compares the registry
  (pointer), the fingerprint, the length, the `resettable` flag, the
  `invalid` list, and then the entries (one pass over both tables in the
  same order, and a lookup of each entry if the order differs).
- **The pool.** A `CustomPool` in the cascade context holds the maps of the
  previous style pass (`compute_styles_reusing`, called by
  `DocumentState::restyle` with the old `StyleMap`; the container re-run uses
  it too) and the maps that this pass has made. A map that
  `compute_custom_properties` has built is looked up by fingerprint and
  equality, and the pooled `Arc` is used if there is one. So an element
  whose map did not change has the very same `Arc` as before, and its
  descendants, which inherit it, too. This is a hash-consing table (interning
  of equal immutable values); no paper or other engine's design was used.
  Per fingerprint the pool keeps at most 8 maps.
- **No copy without a change.** The element's working map is the parent's
  `Arc` (a `Cow`) until a declaration changes an entry: a declaration whose
  value equals the inherited one (`*, ::before, ::after { --x: 0 }`, or a
  `var()` that resolves to the inherited value) copies nothing, and an
  element with such declarations shares its parent's map. The unresolved
  `var()` values are held beside the map, not in it, for that.
- **Invariants.** Maps are immutable once in an `Arc`. Equal maps are
  interchangeable (equality includes everything that `get`, `names` and the
  children's reset read). The fingerprint is a filter: equal fingerprints
  never decide equality, only different ones do. The reuse changes no
  result: a fresh `compute_styles` and a reusing pass give deeply equal
  styles (test `restyle_reuse_matches_a_fresh_restyle` on the page
  fixtures, with hover, active and focus changes), and unchanged maps are
  pointer-equal.

### The `content` flag

- **What.** A `Rule` has `sets_content`, computed when the rule is added: one
  of its declarations (normal or `!important`) is `content`, or `all` (stored
  as one declaration per longhand, so that it shows as `content`). In the
  cascade, the `::before` and `::after` of an element get a style only if
  one of their matched rules (document or shadow scopes) has the flag.
- **Why.** Without such a rule `content` is `normal`, and a pseudo-element
  with `content: normal` has no box, so the style would be dropped. The
  flag is per rule, not per winning declaration: it is a superset (an
  `!important` rule that loses, a rule in a lower layer, `all: unset` and
  `content: inherit` all run the cascade, which then decides), so no
  result changes, and the check costs one flag read per matched rule.
- **Not changed.** Markers, placeholders, backdrops and the `details`
  pseudo-elements keep their paths. `getComputedStyle(el, '::before')` uses
  `compute_pseudo_element_style_animated` (`always`), which runs the cascade whatever
  the rules are.
- Cost: see `docs/performance.md`, "Cheaper style comparison and
  pseudo-elements (M11 feature 4)".
