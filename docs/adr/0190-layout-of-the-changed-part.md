# ADR 0190: A layout keeps the results of the boxes that are the same

- Status: accepted (2026-12-29)
- Applies to: `crates/layout/src/memory.rs`, `crates/layout/src/same.rs`, `crates/engine/src/document/pipeline.rs`
  (`run_layout`)
- Continues: ADR 0042 (restyle of the changed part only), ADR 0189 (images that keep the layout)

## Context

Each change that can move a box dropped the whole layout. The next frame, or the next read of a size by a script, laid out
the whole page again: 10 to 30 ms on large pages. Many scripts change a style, read a size, set the style back and read
again. The news page of ADR 0188 does it for each image that arrives.

The two known ways to do less:

1. Mark the boxes that a change makes dirty, and lay out only those and what depends on them. Each kind of change needs a
   rule for what it dirties, and a rule that is forgotten shows as a wrong page, some time later.
2. Take layout as a function, and keep its results by its arguments. What changed does not matter, only whether the
   arguments are the same.

## Decision

The second way. A layout is a function of the box tree, the viewport, the page scale, the quirks and the fonts; the result
for one box is a function of its subtree and of the sizes that its container gives it.

- **The box tree is built anew for each layout.** It costs 1 to 4 ms on large pages, and no change needs a rule.
- **A box that is the same gets its old number.** `same.rs` pairs the boxes of the new tree with those of the last one (by
  kind, element and pseudo-element) and compares them from the leaves up. A box takes over the number of its old box only
  if its whole subtree is equal. So a number stands for one state of a subtree. The comparison names every field of every
  box type: a new field does not compile until someone decides how it compares.
- **Results are kept by number** (`LayoutMemory`, one per document), each with the sizes and the state of the layout that
  it was made for:
  - the shaped text of an inline formatting context. It depends on no size, and shaping is the most expensive part;
  - the fragment of a box that establishes a formatting context, of a table and of a cell;
  - the fragment of a block box in the formatting context of its container, if there are no floats in it or around it, no
    `-webkit-line-clamp`, no columns and no list marker that waits. Then its place in the context does not count;
  - the content sizes of a box.
- **The path data of inline SVG stays parsed**, by its text (`ParsedPaths`): with 1,500 icons, parsing them was most of the
  work of a box tree. What the last box tree did not use goes.
- **What is dropped.** Each comparison says which numbers no box took over, and their results go at once: the fragment of a
  container holds the list of all its children, so that a few hundred old ones of a long list take gigabytes. A change of the scale, the quirks or the set of fonts drops everything; one of the viewport drops the
  fragments. A layout in which a limit of the work acted (float budget, table and grid limits, generated text) keeps
  nothing, because such a limit acts on whatever comes last.

Consequences for other code:

- Styles compare by object, because the paint-only refresh (ADR 0044) finds a fragment by the style object of its element. A
  full restyle makes new objects, so the engine puts the old ones back for the styles that are equal
  (`StyleMap::keep_equal`).
- The kept fragments share their children with the fragment tree. The passes after the layout (out-of-flow boxes, hidden
  contents, columns, paint-only refresh) copy the way to the place that they change and leave the rest shared.
- The place of a block or a line is computed from the content before it, not from its position in the formatting context.
  Both are equal but for rounding, and the second depends on what is above the container.
- The search for a place next to floats gives up after a number of layouts. A kept fragment counts as one the first time
  that a layout uses it, so the search ends where it did.
- A kept result takes nothing from the limits of the work. So a page that is over such a limit in a layout from nothing can
  be under it in a layout with a memory, and look different (floats next to text, not below it). To charge the work of
  kept results would need their work without the parts that the same layout counts elsewhere. Such pages are hostile ones,
  and the work never gets more than from nothing, so this stays; the check mode does not compare them.
- Clip paths of inline SVG compare each pair once in a box tree (`SameClips`). They refer to each other, and a comparison
  that follows each reference takes exponential time. A chain of them ends where the drawing stops to follow it (16), also
  if it is built from its end.
- The height of a container that measures the content of a box no longer counts inside that box. Before, it did or did not,
  depending on who asked first.

## Tests

- The check mode of ADR 0044 section 9 compares each layout that used a memory with one that did not, box by box. All
  integration tests with that mode run it.
- `crates/layout/src/memory_tests.rs` takes 24 documents with every kind of box, puts each into 6 surroundings, and changes
  every element in 15 ways, gives it text, removes it and moves it, each time there and back. Every layout is compared with
  one without a memory. Of twelve deliberate errors (a condition or a part of a key taken away), ten make a test fail. The
  other two guard states that no page was found to reach: a list marker that is left over after its item, and one box in a
  table cell and outside one (`percent_free`). The tests also check after each layout that no result stays for a number
  that is gone.
- `crates/engine/tests/layout_memory.rs` lets a page live with the check mode on: scripts, typing, scrolls, other sizes of the
  viewport, zoom, and paint-only refreshes in between.
- Real pages: a build that compares every layout, on 24 pages with 734 layouts, found no difference.

## Result

Layouts of a load and the 4 s after it, 1440 x 900 at 2 device pixels per CSS pixel, on an M1 Max. "Rest" is all layouts
but the first, together; the first one is the same as before. The number differs from load to load, because the pages do.

| Page | Before: layouts, rest, median | After: layouts, rest, median |
|---|---|---|
| A news page | 58, 687 ms, 14.0 ms | 64, 166 ms, 1.7 ms |
| github.com | 58, 1027 ms, 18.6 ms | 61, 243 ms, 2.2 ms |
| reddit.com | 47, 528 ms, 7.1 ms | 45, 230 ms, 1.2 ms |
| notion.com | 58, 339 ms, 5.8 ms | 62, 102 ms, 1.5 ms |
| Classified ads | 59, 264 ms, 4.6 ms | 62, 83 ms, 0.8 ms |
| airbnb.com | 45, 184 ms, 1.9 ms | 49, 28 ms, 0.5 ms |
| youtube.com | 92, 151 ms, 1.7 ms | 91, 65 ms, 0.4 ms |
| linear.app | 25, 144 ms, 5.9 ms | 21, 104 ms, 6.3 ms |
| bbc.com | 19, 100 ms, 6.8 ms | 18, 66 ms, 1.9 ms |
| Wikipedia, "Web browser" | 9, 91 ms, 12.7 ms | 9, 47 ms, 5.6 ms |
| A sports club | 14, 57 ms, 5.3 ms | 13, 24 ms, 1.1 ms |
| unsplash.com | 16, 46 ms, 2.5 ms | 16, 21 ms, 0.9 ms |
| Together | 3618 ms | 1179 ms |

Most of what is left is layouts of the whole page after a web font that arrived ("What is left").

A test page with 1,500 paragraphs, one change and one read of a size:

| Change | Before | After |
|---|---|---|
| The margins of 48 cards | 33.9 ms | 5.5 ms |
| The text of one paragraph | 30.7 ms | 5.0 ms |
| A new first paragraph | 35.9 ms | 5.3 ms |
| The width of the page | 47.4 ms | 27 ms |

A scroll of 5 s on the news page, in the window, one run each: the page stands still for 0.9 s in all, 2.2 s before (what
each gap between two frames takes over 34 ms); the longest gap is 0.27 s, 0.34 s before. The sports club (0.34 s, 0.38 s
before) and unsplash.com (1.4 s, 1.55 s before) hardly change.

The memory of a page is the same (four pages, 370 to 570 MB). A page that changes one of 20,000 paragraphs 300 times takes
154 MB; it took 1.3 GB while old results stayed for a while.

## What is left

- The box tree is built for each layout (1 to 4 ms on large pages). With the layout gone it is the largest part.
- A web font that arrives drops everything, because the text of any box can use it. A page with eight fonts that arrive one
  by one has eight full layouts.
- With a float in a formatting context, its blocks are not kept (the boxes in them that establish their own context are).
- In columns, nothing in the flow is kept.

## Alternatives

- **Dirty bits** (above). They would save the box tree too. They can come later on top of this, for the build of the box
  tree alone, where the check mode finds a missing rule.
- **To keep the box tree and change it in place.** Anonymous boxes, whitespace between blocks and inlines, table fix-up and
  counters make a local change reach far. Not now.
- **To keep the last two or three whole layouts** for scripts that change a style and set it back: tried for ADR 0189, and it
  brought nothing, because other parts of the page change in between.
