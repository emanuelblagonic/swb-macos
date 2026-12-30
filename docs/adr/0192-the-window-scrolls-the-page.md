# ADR 0192: The window scrolls the page while the page is busy

- Status: accepted (2026-12-30)
- Applies to: `crates/swb/src/gui/` (`scroll.rs` and its users), `crates/engine/src/document/moving.rs`,
  `crates/engine/src/page/scroll.rs`, `crates/paint/src/scene/moving.rs`, `crates/web/src/events/listened.rs`
- Continues: ADR 0187 (kept layers), ADR 0191 (each page has a thread)

## Context

Since ADR 0191 a slow page no longer stops the window, but its own scroll still waited for its script. The user turns the
wheel, and nothing moves until the script ends.

A scroll of 5 seconds in a window (release build, M1 Max). "Stands still" is the time above 50 ms of each gap between two
frames, together:

| Page | Frames before | Stands still before |
|---|---|---|
| A local page whose script works 400 of each 450 ms | 47 | 4,123 ms |
| A travel site | 35 | 3,870 ms |
| A forum | 79 | 3,247 ms |
| A notes application | 94 | 3,189 ms |
| A payment company | 217 | 2,049 ms |
| A product page with many animations | 198 | 1,441 ms |

The window already has what it needs: the pixels of the page in tiles, and the steps that put them together (ADR 0187).
A scroll of a layer is another matrix.

## Decision

**The window moves the last frame of the page under the fingers of the user, and tells the page how far.** The page stays
the one that scrolls: its offset is the true one, its events are fired by it, and its next frame counts.

### The picture

`Page::moving_page` gives the window a `MovingPage` with each frame. It is data, as the frame is. `MovingPage::at(offset)`
puts the kept tiles together for another offset of the viewport. Layers that scroll with the page move, `position: fixed`
stays, `position: sticky` goes with its limits, and the thumbs of the scroll indicators travel (each is a small layer of
its own now). Where no tile is, there is a gap: it shows the color of the canvas.

While the page has nothing to do, it draws one row of tiles after another beyond the viewport (what changed there a moment
ago waits until it is quiet for 300 ms, and what a work budget leaves out is not tried for ever): at first half a viewport
in both directions and one downwards, after a scroll two viewports in its direction. It uses at most three quarters
of the budget for tiles that ADR 0187 sets.

A frame that cannot be divided into layers cannot move. There the page scrolls, as before.

### Who gets the wheel

A listener of the page can cancel the wheel, and a scroll container inside the page can take it. The window cannot ask a busy
page about that. So each frame brings the *wheel regions*: the boxes in which the page has to decide.

- The boxes of elements with a `wheel` listener that is not passive, with all that is inside them. The text of an element
  without a box (`display: contents`) counts, and for a part of an SVG image the whole image.
- `iframe` elements, and scroll containers that the user can scroll on this axis.
- The whole page if such a listener is on the window, the document, the root or the body and is not passive (a listener there is
  passive by default, DOM section 2.7), if the page ever had an `onwheel` attribute, or if there is too much to look at
  (50,000 nodes inside elements with listeners, or 256 boxes near the viewport).
- What is farther than one viewport away, if the page has more than 256 boxes in all: the window can be far ahead of a
  page that is busy, and does not know what is there.

The place of the pointer is compared with the boxes at the offset of the regions and at the offset that the window
shows, because a box can scroll or stay. When in doubt, the page gets the wheel, and it is as before.

A frame with other listeners or other scroll containers than the last one has new regions, so a panel that opens has the
wheel at once. For a change of the content or the offset only, a page that changes in each frame spends one part in 20
of its time on them, but they are not older than 100 ms. A page with nothing to do brings them up to date.
What stays open: a panel that slides in under the pointer less than 100 ms before a long script starts gets the wheel
only after it. Until then the window scrolls the page.

A gesture on the trackpad belongs to the window or to the page from its first movement on, as in other browsers. A
wheel with notches decides at each notch.

### How window and page agree

- An order of the wheel has a number (ADR 0191) and says how far the window has moved the viewport for it. The page
  scrolls by exactly that (`Page::wheel_moved`), then fires `wheel` at the element that was under the pointer before.
  The event cannot be canceled, as in browsers that scroll on another thread.
- A frame says which orders it contains. The window shows the offset of the last frame plus the movements after it. So
  there is nothing to correct when the page catches up, and what a script did with the offset comes with the frame.
- A movement belongs to a document. After a navigation neither the page nor the window applies what was for the last one,
  and a notch that is on its way ends.
- Rounding and limits are computed by the same function on both sides (`snap_scroll_offset_scaled`).
- Snap positions are only known to the page. During a gesture the window moves the viewport freely, and the page snaps at
  its end. Without a gesture a viewport that snaps is left to the page.

### When the window shows a frame of its own

A page that is quick draws its scroll itself, with everything its scripts do for it. The window gives it half a refresh
of the display. If the page has not drawn by then, the window shows the movement. If that would show a gap, it waits
50 ms, once, since an empty area is worse than a short wait.

A notch of a mouse wheel moves the viewport over 200 ms (ADR 0075). For the window it does so in the window
(`WheelGlide`), and the page hears of each step.

`SWB_WINDOW_SCROLL=off` turns all of this off, to compare.

## Consequences

The same pages, a scroll of 3.5 seconds, so at most 210 frames:

| Page | Frames now | Stands still now |
|---|---|---|
| A local page whose script works 400 of each 450 ms | 206 to 209 | 1 to 2 ms |
| A travel site | 50 to 102 | 2,216 ms |
| A forum | 171 to 182 | 601 ms |
| A notes application | 207 | 17 ms |
| A payment company | 116 to 147 | 1,228 ms |
| A product page with many animations | 210 | 0 |

- With a wheel with notches, the local page shows 211 frames in place of 19, and a notch shows after 12 ms in place of 219.
- What still stands still: the travel site and the forum are at the end of a page that is still loading, so there
  is nothing to scroll to. The payment company's page is one picture while content on it reads several layers (a blend mode
  across layers): roadmap, "Kept layers".
- Only the viewport scrolls in the window. A scroll container inside the page and an `iframe` wait for the page; they would
  have to be layers.
- The keys, the scroll bar and a drag of the selection are for the page, so they wait for it.
- A script that sets positions in its `scroll` event is late while it is busy: a header that a script holds in place
  moves with the page until the script runs. `position: fixed` and `sticky` do not have this.
- The memory is the same (four tabs with real pages, scrolled: 2,350 MB with the window's scroll, 2,689 MB without it, one run
  each; the pages differ from load to load by more than that).
- An idle page works a little longer after a scroll, for the tiles ahead and the regions, then its thread sleeps.
