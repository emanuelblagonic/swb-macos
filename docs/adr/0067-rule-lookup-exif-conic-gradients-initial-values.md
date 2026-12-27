# ADR 0067: Rule lookup by the rarest class, initial values of unsupported properties, Exif orientation, conic gradients, static positions

- Status: accepted (M25 step 4)
- Date: 2026-12-26
- Amends ADR 0018 (CSS masks: radial and conic gradients mask), ADR 0024 (the rounded
  corners clip the content of an `<img>`), ADR 0028 (`getComputedStyle` of properties
  that swb does not support) and ADR 0016 (static positions of inline-level boxes).

## Context

The owner of the swb-macos fork (CONTRIBUTORS.md) built these parts for macOS or for all
systems with values of Chrome 159. This step takes the code (fork commits ac85ce0d,
dc4c69c2, 5bab7c2f, 6dba543a, 4e721b24) and measures each part against Chromium 148 on
Linux through the probe tool. Where Chromium 148 differs from the fork, swb follows
Chromium 148 and `DEPARTURES` lists what stays.

## Decision

### 1. Rule lookup by the rarest class

A rule is filed under the first class of its subject compound. A page that puts one class
on every element and in most selectors (`.dir.x1`, `.dir.x2`, as airbnb.com does) made each
element try all of those rules. When the first class already has 16 rules, the rule goes
under the class of the subject with the fewest rules so far (`RuleMap::rarest_class`). An
element that matches the selector has all its classes, so any of them finds the rule. The
lookup returns a list that the cascade sorts by specificity and source order, so the
cascade result does not change; in quirks mode both lookups fold the classes to lower
case. `crates/style/tests/rule_lookup.rs` shows the same results in both modes and for
sheets added later, and a page of 20,000 rules `.dir.xN` with 2,000 elements: 1.27 s
before, 7 ms after (`a_class_on_every_element_and_rule_gives_the_right_styles`).

### 2. Initial values in `getComputedStyle`

Scripts read properties that swb does not support without a check (the animation library of
miro.com calls `getComputedStyle(e).writingMode.endsWith("rl")`; with `undefined` the page
stays invisible). swb lays out as if each had its initial value, so a computed style gives
that value: 103 properties in `style/src/cssom/resolved/initial.rs`, with Chromium 148's
values for a `div` (`tools/probes/computed-initial.json`). `CSS.supports()`, `@supports`
and the `style` attribute still say that swb does not know the property, so a page that
asks takes its other path. The table leaves out the new properties that pages detect in a
computed style (anchor positioning, scroll and view timelines, view transitions,
`corner-*-shape`, `text-box-*`) and the SVG properties that swb reads from the elements.
A property that swb learns leaves the table (a unit test checks it). Not taken: the aspect
ratios of buttons and controls (M28).

### 3. Exif orientation

A JPEG or PNG file turns and mirrors as its Exif orientation (1 to 8) says: the natural
size, backgrounds, `drawImage()` and every frame of an APNG follow. Measured in Chromium
148 (`tools/probes/exif-orientation.json`): WebP files (also animated) are not turned, the
value 0 and 9, an orientation of the type LONG and a cut entry turn nothing, both byte
orders turn, and `image-orientation: none` has no effect on an `<img>` or a background.
The `image` crate reads the orientation (the first IFD only, no offsets are followed);
tests cut and damage the segment at every byte. One departure: a JPEG with two Exif
segments uses the last one in swb and the first one in Chromium.

### 4. Conic gradients and masks

`conic-gradient()` and `repeating-conic-gradient()` paint as backgrounds and masks; radial
gradients already masked. The pixel math of radial and conic gradients shares one stop
list (`raster/ramp.rs`). Transition hints follow nine straight pieces through points of the
curve, which fit the conic probe within 3 levels and the radial probe as well as the old
fit of 2 and 5 pieces (27,460 of 37,010 points equal, 27,318 before). `calc()` with an angle
and a percentage is invalid (Chromium 148; Chrome 159 accepts it). The computed value
follows Chromium (`conic-gradient(from 45deg at 10% 20%, rgb(…) 0deg, …)`). A mask layer
whose `mask-clip` area has round corners is clipped to them.

### 5. Measured and turned on for all systems

- Rounded corners clip the content of an `<img>` (`tools/probes/img-radius-clip.json`):
  17 cases with borders, padding, `object-fit`, rotation and opacity; Chromium 148 clips as
  the fork does, swb did not.
- `text-align`, `text-indent` and floats move the static position of an absolutely
  positioned box without offsets that was inline-level and is at the start of a line
  (`tools/probes/static-position-align.json`). Chromium 148 gives the fork's values except
  for a box after a block child, where the indent still applies. Departures: a float of the
  same inline formatting context and `direction: rtl`.

## Consequences

- Page snapshots (`tools/snapshot.sh`, before and after): the screenshots of
  `github-swb` (avatars are circles), `videojs`, `ars-technica` and `senko-net` change at the
  corners of rounded images; the layout dumps of `bbc`, `wikipedia-web-browser` and
  `layout-wiki-titlebar-dropdown` lose an anonymous block box around inline content with an
  absolutely positioned box, and no other box moves. All other snapshots are byte equal.
- The 103 rows of `initial.rs` are removed by the steps that add the properties
  (`break-*`, `column-*`, scroll snap, 3D).
