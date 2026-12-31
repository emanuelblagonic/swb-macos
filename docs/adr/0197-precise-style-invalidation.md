# ADR 0197: Style invalidation follows shadow trees and exact keys

- Status: accepted (2026-12-31)
- Applies to: `crates/css` (`selector/reach.rs`, `selector/matching.rs`), `crates/style` (`invalidation.rs`,
  `dom_changes.rs`, `stylist.rs`, `element.rs`), `crates/dom` (`noted.rs`), `crates/engine` (`document/pipeline.rs`,
  `document/shadow_styles.rs`)
- Continues ADR 0041 and ADR 0042; replaces "Invalidation" in ADR 0036 sections 5 and 12

## Context

Profiles of eight large pages while they load and settle (9 s each) show that styles, not scripts, are the largest single
cost of the thread of the page on most of them: up to 2.3 of 5.9 s. A targeted restyle (ADR 0041, ADR 0042) was
meant to make this small. Four things kept it from doing so:

1. *Class names.* Two thirds of the time to match selectors went into comparing class names. Pages of today give an element
   20 to 40 classes with long names, and `:not()`, `:is()` and `:has()` test them again and again.
2. *Reaches that are too wide.* `:nth-child(n of S)`, and a combinator in an argument inside `:has()`, reached the whole
   document.
3. *Shadow trees.* A new `<style>` in a shadow tree, an attached root, another node in a slot, a custom element that
   became defined and a change of a custom state each dropped all styles of the document, and the first one also all its rules.
   A page of web components does that for each component.
4. *Keys that say too little.* One rule whose subject or `:has()` anchor has no key restyles everything that it reaches.
   A rule like `[data-nav]:is(:hover, :has(:focus-visible)) :is(.a, .b)` starts at the root, so each attribute that
   changed anywhere restyled half the page.

## Decision

**Class names have a mask.** A class name gives one bit of 128, from a hash of its lowercase form. A selector has the bit of its
class, and an element (while it is matched) the bits of all its classes. If the bit is missing, no name is compared. The masks
of the elements are kept during one computation of styles.

**Two more reaches.** "All children of the parent" and "all their descendants" replace "everything" for the two cases above. The
children of one parent are marked once per change, however many entries ask for them.

**Sheets of shadow trees change alone.** The stylist of the document keeps its rules, and the scoped stylists of the trees whose sheets are the
same (by text and base URL, or by object and version for a sheet that a script changed). It drops those that no root has any more and builds the
new ones. Only the trees whose scoped stylist is another one are restyled, with their hosts and slotted nodes. The
invalidation index takes the new selectors in addition. The entries of dropped ones stay (they restyle too much, never too little)
until they are half of all; then the index is built again.

**Changes that the journal does not hold are noted by node.** The DOM keeps a list of the nodes whose place in the flat tree
changed, and one of the elements whose defined state, custom states or validity changed, instead of a flag each. Past
10,000 nodes a list only says "many", and the document is restyled as before. A node that moves in the flat tree is restyled with its
subtree; the states that its old and its new chain of ancestors have from it (`:hover`, `:focus-within`) flip on both.

**Exact keys.**

- A subject has several keys: those of all arguments of its `:is()` or `:where()`. The same keys put the rule into the table that
  finds the rules of an element, so such a rule is no longer tried on every element.
- An anchor of `:has()` in an argument has the keys of the compound that the argument stands in.
- Each `:has()` anchor restyles the subjects of its own rules. Before, the keys of all anchors and those of all subjects were
  merged, and one rule without a key made all others useless.
- Of several classes the longest name is the key. Short names (`dir`, `flex`) stand on many elements.
- An inserted or removed element does not ask for the rules in which it is only above another compound. That compound's
  element is in the same subtree and asks itself.
- An attribute flips the states that HTML derives from attributes only on the elements that have such states (fields, `details`,
  form-associated custom elements), and `:focus-visible` only on the element with the focus.

**Hashing.** The maps inside `swb-style` use `foldhash` (Zlib; ADR 0003) in place of SipHash, which took 3 to 5 % of the style
computations. Its seeds are random, but it does not promise what SipHash does against keys that someone chose. A page that chose its class
names so would slow down only itself, as it can with any loop. Maps whose type other crates see stay as they are.

**A new stylist keeps the registry of `@property` if it registers the same.** The custom properties of two elements are equal only if
both have the same registry object (ADR 0007, "Sharing of custom-property maps"), and each new stylist made another one. So
after each sheet that arrived, the styles of all elements counted as changed on a page with an `@property` rule.

## Alternatives

- *Interned class names.* One comparison of numbers instead of a mask and a string. It is faster still, but all of the
  DOM and the bindings would have to use the table, and names that a page makes up would fill it. The mask stays inside two crates.
- *One stylist for each tree, without the document's.* Cleaner, but `::part()`, the layers and the media conditions join
  the trees at each match (ADR 0036 section 5).
- *Bloom filters of the subtree for `:has()`.* They would let the walk skip subtrees without a subject. The keys make the subtrees
  small enough for now.

## Measured

Eight pages, 9 s from the start of the load, on an M-series Mac. Milliseconds of the thread of the page: all of its work, and the
part of the styles. One run each; pages change between runs, so differences below 10 % say nothing.

| Page | Work before | Work after | Styles before | Styles after |
|---|---|---|---|---|
| airbnb.com | 5,928 | 4,824 | 2,292 | 910 |
| reddit.com (a forum) | 5,623 | 5,441 | 2,131 | 1,593 |
| notion.com | 5,418 | 4,241 | 2,267 | 737 |
| stripe.com | 5,198 | 4,114 | 648 | 434 |
| open.spotify.com | 4,535 | 3,426 | 1,169 | 267 |
| x.com (a profile) | 4,182 | 2,828 | 1,581 | 132 |
| linear.app | 2,905 | 2,791 | 546 | 453 |
| github.com (a repository) | 1,563 | 1,415 | 255 | 137 |

On the profile page the targeted restyles computed 2,444 elements in place of about 50,000; on the music player 1,182 in place of 42,000.

## Consequences

- Three faults of the targeted restyle are repaired, which the random tests found: a child that was removed before its parent lost its
  classes left `:has()` styles behind; the siblings of a removed child of a shadow root kept old styles of `+` and `~`;
  `:focus-within` and `:hover` stayed on the ancestors when the focused or hovered node left a shadow root.
- A fault of the full computation is repaired, which the comparison on real pages found: the copies of `<use>` elements were matched as
  if they were in the shadow tree where the walk of the document had ended, so the rules of the page did not apply to them. A common framework
  puts a shadow tree at the end of each page; icons lost colors and sizes there. The query container of the end of the walk no longer
  applies to the copies either; those around the `<use>` element do not yet (roadmap).
- What is left of the styles on these pages (roadmap, "Performance"): a sheet of the document that arrives still
  builds all rules, the index and all styles again (most of the rest on the forum), and an element that reads a query container.
- Tests: `cascade/random_tests.rs` (random selectors, trees, changes and focus; run once with 150,000 pages) and
  `engine/tests/shadow_sheets.rs` (random changes of shadow trees, slots and custom elements by a script) compare each targeted restyle with
  a full one. `cascade/dom_tests.rs`, `rules_of_real_pages_restyle_little` bounds the restyled elements for the shapes of
  rules that the pages have. A release build with the check mode loaded 34 real pages for 15 s each: all 8,904 targeted
  restyles equal a full one.
