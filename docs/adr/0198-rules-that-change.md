# ADR 0198: Sheets that arrive and containers that change restyle what they reach

- Status: accepted (2026-12-31)
- Applies to: `crates/style` (`stylist/parts.rs`, `stylist/update.rs`, `container.rs`, `dom_changes.rs`,
  `cascade/targeted.rs`), `crates/engine` (`document/document_styles.rs`, `document/pipeline.rs`)
- Continues ADR 0041, ADR 0042 and ADR 0197; amends "The container log" of ADR 0041 and ADR 0038 section 5

## Context

After ADR 0197, two causes were left for a computation of all styles of a document, and together they were most of the time of the styles
on the pages that were measured:

1. *A sheet of the document that arrives, changes or goes* dropped all rules. They were entered again, the
   invalidation index was built again, and all elements were styled again. Pages of today load their sheets one by one (a forum: 31
   in 9 s), and frameworks insert rules one by one with `insertRule()`.
2. *An element that reads a query container* (`@container`, `cqw`). If a restyled element read one, or was one,
   or a layout gave one another size, the document was restyled. An application of documents did this 19 times in 9 s.

## Decision

### Sheets are parts of the stylist

The stylist remembers for each sheet what it took from it: its rules, `@font-face`, `@property` and `@keyframes` rules and its
declarations of layers. `Stylist::update_sheets` takes the new list of sheets, each of which stays, changed or is new. The engine finds that by
the number of the state of the sheet object (ADR 0197, "Sheets of shadow trees") and the base URL.

- *Rules that go* stay in the vector of rules with a mark, so that no index changes; no element matches them. Their selectors stay
  in the invalidation index: a DOM change of before may have ended their match. When more than 1,000 rules and more than half of all are gone,
  the stylist is built again; also when the text of the conditions and of the selectors that went is more than 16 MB. The declarations of a
  rule that goes are dropped at once.
- *Rules of a sheet that changed* are compared by value with the old ones, from both ends. What is equal stays. So `insertRule()` and a
  new text with one more rule cost the changed rules, not the sheet.
- *The source order* is a number in each rule. If an older rule comes after a new one, all rules get new numbers in one pass; the elements
  whose rules did not change have the same order of them as before.
- *Equal `@media` and `@container` conditions* have one index for the whole stylist, so rules of two versions of a sheet can be equal.

### A rule that came or went restyles the elements that it matches

The result of the update is a list of selectors: those of the rules that came and those that went, if their `@media` conditions apply. The next
targeted restyle walks the document once, looks up the changed rules by the keys of each element as the cascade does with all
rules (with the same filter of ancestors), and restyles the elements with a match.

This is enough because of what a rule can change. If no changed rule matches an element, it has the same rules in the same order.
`@container` conditions count as true, which restyles too much, never too little. Elements that name changed `@keyframes` are restyled too.
The copies of `<use>` elements are made again. A rule of the document with `::part()` matches in the shadow trees of the elements of the
document, one level down: with such a rule among the changed ones, the walk tests the elements with a `part` attribute there.

The document is restyled if a change can reach elements in another way:

- the order of the cascade layers that were there before is another one (a new layer between or after them is not such a change);
- the registered custom properties are other ones;
- the base URL of the document changed (`url()` in `style` attributes and inline sheets);
- the lookup would cost more than a full restyle (200 steps for each element; at least 200,000).

### Query containers

The style map knows the elements that read a container (ADR 0041). Now they are restyled when it changes:

- After a layout, the log says for which containers the new size changes a result that was read or a length in container units. The
  elements that read those containers are restyled in the targeted pass, and only they.
- If a restyled element is or was a query container and what its readers see changed (its type, its names, its font size, which `em` in a
  condition needs), its readers are restyled in the same pass.
- A container whose size changes when no element reads it leaves the log. (Its entry had the results of the old size; an element that reads it
  later would not have found that the next change matters. The review found this.)
- The log is no longer exact. It has at least all that is read, and may have more: what an element read that was restyled or removed since.
  A later change of a size may then restyle a reader that does not need it. A pass that restyled all readers of a container writes its entry again.

An element that takes the style of a sibling (the sharing cache) reads what the sibling read. It was not noted as a reader; it is now.

### Classes are compared by their hash first

The mask of ADR 0197 decides that an element does not have a class. When it has it, or when the element has so many classes that most bits are set,
the names were compared one after the other. On one page elements have thirty classes of the same length that begin with the same letters, and
the selectors have the same class twice. `ClassName` and the lists of the classes of an element now have the 32 bits of the hash; a name is
compared only if they are equal.

### Running transitions are never shared

An element with a running transition no longer takes a shared style, or gives its own, when no rule gives it a `transition` any more.
Before, removing the rule with `transition` showed the end value at once if a sibling had the same rules, and `transition: none` did not cancel
the transition. In Chrome 159 the transition goes on in the first case. This fault is in the original too.

## Alternatives

- *A rank for each sheet in the sort key*, so that no rule gets a new number. The key of a rule is 64 bits: specificity takes 30, and the order
  of 100,000 rules 17. The rest is too small for gaps, and one pass over the rules costs 0.1 ms.
- *Marking by the keys of the changed selectors* without a match (the index does this for DOM changes). A rule `.button` in a new sheet would then restyle
  each `.button`, although its full selector `.dialog .button` matches none. Matching costs less than the cascade.
- *Restyling the subtree of a changed container.* Simple, but the containers of applications are near the root.

## Measured

Time of the page thread in the first 9 seconds of eight large pages (a sampling profiler, one run each, headless on an M-series Mac), before and after.
Pages differ a little from load to load.

| Page | Styles before | Styles after | All work before | All work after |
|---|---|---|---|---|
| airbnb.com | 1.21 s | 0.95 s | 5.3 s | 4.7 s |
| reddit.com | 1.42 s | 0.37 s | 5.2 s | 3.9 s |
| notion.com | 0.78 s | 0.29 s | 4.5 s | 4.2 s |
| stripe.com | 0.43 s | 0.27 s | 4.2 s | 4.2 s |
| open.spotify.com | 0.25 s | 0.15 s | 3.4 s | 3.1 s |
| x.com | 0.13 s | 0.13 s | 2.9 s | 2.7 s |
| linear.app | 0.48 s | 0.17 s | 2.9 s | 2.6 s |
| github.com | 0.13 s | 0.09 s | 1.2 s | 1.3 s |
| Sum | 4.8 s | 2.4 s | 29.6 s | 26.6 s |

The table is from before the last two additions, the parts and the hash of the classes. With them reddit.com has no full restyle because of rules any more (17 before,
0.4 s in a run with the log), and the comparison of class names takes 9 % of the time of the styles on airbnb.com in place of 21 %.

## Consequences

- `FlushCounters::sheet_updates` counts the changes that the stylist took, `RestylePaths::rules` the full restyles because of
  rules, and `container_restyles` the paths of the container passes.
- The check mode compares each targeted restyle with a full one *with a new stylist* as soon as sheets changed.
- Tests: `cascade/random_sheet_tests.rs` (random sheets that come, go and change together with the DOM, containers and the focus),
  `cascade/random_tests.rs` (now with containers), `engine/tests/document_sheets.rs` (random changes by a script: `<style>` elements, the CSSOM,
  adopted sheets, the base URL; run once with 2,000 pages and 240,000 steps).
- The scoped stylists of shadow trees are still built again for each change of their sheets. They are small.
