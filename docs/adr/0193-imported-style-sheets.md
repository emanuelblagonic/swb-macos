# ADR 0193: The style sheets of `@import`

Status: accepted (2026-12-30)

## Context

swb parsed `@import` and declared the layer of the rule, but did not load the
sheet. Pages that split their style sheets this way showed without the
imported part: older sites with one `style.css` that imports the others, and
pages that import a sheet of fonts in a `<style>` element. The specification
says what an imported sheet means
([CSS Cascade 5 section 2](https://www.w3.org/TR/css-cascade-5/#at-import)); it
leaves open when the rest of the sheet applies, which events fire and what a
repeated or failed import does. We measured these in Chromium 159.

## Decision

1. **The rule owns the sheet.** The CSSOM rule holds a `StyleSheet` like that
   of an element (`swb_style::cssom::sheet::imports`). The imported sheet knows
   its rule and its base URL. The stylist takes its rules at the place of the
   `@import` rule, with the rule's layer, media and `supports()` as the scope.
   So `cssRules[0].styleSheet`, `ownerRule` and changes by scripts work without
   a second model.
2. **The engine loads the texts** (`document/imports.rs`). When a sheet of the
   document gets a text, its `@import` rules start their requests; a sheet that
   arrives starts those of its own rules. Rules that wait for the same URL share
   one request and get a sheet each.
3. **When rules apply** (measured). The sheet of a `link` applies, and is in
   `document.styleSheets`, when all its imports have ended, also the nested
   ones. The rules of a `<style>` element apply at once, and those of each
   import as it arrives. While a sheet that the parser inserted has imports on
   their way, it blocks scripts and the first rendering.
4. **Events** (measured). `style` and `link` elements get one `load` event when
   all imports have ended, or `error` if an import of the sheet itself failed. An
   import that a script inserts later gives another event, and takes the rest of
   a `link` sheet away until it is there. (In Chromium the sheet of a `link` stays
   away for ever if the script inserts the import into an imported sheet; swb
   brings it back.) A rule that a script deletes gives no event. A
   failed import of an imported sheet does not count. A failed import has an
   empty sheet. swb fired no events at `<style>` elements before; it does now,
   also without imports.
5. **An import that never ends.** A URL that one of the sheets around the rule
   has, or the document for a `<style>` element, is not requested (as in
   Chromium). A server can still make a chain without end, and sheets that
   import two others each double at each level. The depth is at most 32, and the
   rules of the imported sheets of a document take at most 96 MiB, estimated from
   their text. Past a limit, the import counts as failed, with one warning.
   Chromium has no such limits; no page that we know is near them.
6. **Shadow trees.** Roots with the same sheets share one stylist (ADR 0036
   section 5). The key of a sheet now contains a hash of what its imports loaded,
   because two sheets with the same text can wait for different imports. An
   imported text is parsed at its first use, so that only the first of these
   roots parses it. The sheet with the `@import` rule is parsed for each root, as
   each rule has a sheet of its own. These sheets take at most 32 MiB of the 128
   MiB that shadow trees and scripts have for parsed rules; past that, a root
   keeps its rules and goes without the imports. A text is looked at once, so
   that one that only mentions `@import` (in a comment) costs nothing more.
7. **Types and encodings** (measured). A sheet of another type than `text/css`
   is empty, without an error; a document in quirks mode takes any type from its
   own origin. A sheet that does not tell its encoding (byte order mark,
   `charset`, `@charset`) has that of the sheet or document that asks for it. This
   holds for `link` sheets too; swb read them as UTF-8 before, and took any type.
8. **Where `@import` may stand.** Only rules that Chromium keeps end the part of a
   sheet where `@import` is allowed. swb ended it also at invalid at-rules
   (`@media screen;`).

## Consequences

- An import costs a request after the sheet with the rule has arrived; this is
  the design of the feature, and the same in Chromium.
- Not done: `scope()` of `@import`, alternate style sheets.
