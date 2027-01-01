# ADR 0175: CSS properties, second set

- Status: accepted (2026-12-23); amends ADR 0016 (transforms), ADR 0019 and 0028 (scrolling)
- Since the merge of 2026-12-30 the parts that ADR 0077 covers too follow ADR 0077; this ADR holds for the rest
  (see "Update (2026-12-30)")
- Applies to: `crates/style`, `crates/layout`, `crates/paint`, `crates/engine`, `crates/web`

## Context

Pages use properties that swb did not have: smooth scrolling and snapping in carousels, 3D
transforms in cards that turn, `border-image`, and a group of small ones. `getComputedStyle`
gave their initial values, `CSS.supports()` said no. The numbers below are black-box
measurements in Chrome 159 (headless, macOS); the tests hold them.

## Decision

1. **Rare records.** Properties that few elements set live in two shared records behind
   `ComputedStyle`: `RareStyle` (not inherited) and `RareInherited`
   (`style/src/properties/rare.rs`). An element that sets none of them pays two empty
   pointers. A record is made when a value differs from the initial one, stays shared while
   it is equal to the parent's, and is dropped when all its values are initial again. A new
   property is one line in the fourth group of `longhands!` with its record, and its grammar,
   apply step and text in `rare.rs`.
2. **Scrolling** (`engine/src/scroll_animation.rs`, `document/scrolling.rs`). A smooth
   scroll over `d` px takes `sqrt(d) / 60` s, at most 1.5 s, with the curve
   `cubic-bezier(0.4, 0, 0, 1)` from the time of the call; the rendering update moves it one
   step per frame. `scroll-behavior` acts on scrolls of scripts and links, `behavior` in the
   call wins; the history goes back to its offsets smoothly too. A scroll that moves the same
   container ends a running one, and a call with the same target changes nothing. A target
   that changes in each frame starts the curve again each time (2 px per frame), as in
   Chrome. `scrollend` fires once at the end, for an instant scroll in the frame of its
   `scroll`. `prefers-reduced-motion` changes nothing, as in Chrome.
3. **Snapping** (`layout/src/snap.rs` finds the areas, `engine/src/snap.rs` chooses). The
   specification leaves the choice to the browser. The nearest position wins; an area larger
   than the port gives all positions in which it covers the port; `proximity` reaches a third
   of the port; a scroll by a delta goes in the direction of the delta and stops at
   `scroll-snap-stop: always`; an area counts only when it is visible on the other axis. A
   new layout keeps the container on its element. The walk runs only for documents with a
   snap container.

   *The wheel.* When a wheel gesture ends, the container moves to the nearest position in
   200 ms. The direction of the gesture and `scroll-snap-stop` play no part: with items
   210 px apart, notches of 40, 48 and 100 px go back to 0, and 120 px go on to 210. This was
   measured in Chrome 159 with `Input.dispatchMouseEvent` and with
   `Input.synthesizeScrollGesture`. The gesture gives one `scrollend`, after the snap. A wheel
   event that does not move the container leaves its snap alone. On macOS the window passes
   the phases of the trackpad (`Page::wheel_gesture`): while the fingers rest or the content
   coasts, nothing snaps. A wheel without phases ends its gesture with a pause of 100 ms.

   *Keys.* A key goes to the next position in its direction from where the content is now, so
   that quick presses move by one item. Without a snap position the steps add up.
4. **3D transforms.** The matrix of the fragment tree is projective (3 x 3). The functions
   are 4 x 4 in style (`values/matrix4.rs`) and lose the z row and column where a box is
   flattened. The children of a `preserve-3d` box are planes in the coordinates of the
   context, painted in the order of the depth of their centres; hit testing goes the other
   way. `backface-visibility: hidden` drops a plane that shows its back. A plane with a
   perspective is a layer drawn with an inverse mapping and bilinear samples. Affine matrices
   take the paths that they took before. The part of a box behind the eye is cut in bounds
   and does not take hits.
5. **`border-image`** is one display item: nine parts, drawn from the scaled image with
   `stretch`, `repeat`, `round` and `space`. Parts are cut to the damage before they are
   drawn. Copies are counted in integers, only those in the visible part, and a part with
   too many copies there is stretched (slices of 0, huge or tiny widths are
   legal input). `border` resets the longhands.
6. **`background-blend-mode`** uses the groups of `mix-blend-mode` (ADR 0043): the background
   is an isolated group and each blended layer a group in it. A background without a mode
   makes no group.
7. **Colors.** `ComputedStyle::caret_color()` is the used color of a caret, for text fields
   and for editable content. `scrollbar-color` colors the thumb of the scroll indicators. They
   are overlays without a track, so the second color shows nothing, and `scrollbar-gutter` is
   kept without an effect (CSS Overflow 3 section 3.1).
8. **Quotes.** The counter pass sets the level of each quotation mark in document order, and a
   changed level counts as a changed style. `text-align-last` aligns the last line and lines
   before a forced break. `paint-order` changes the order of the stroke and the fill of text.
9. **Kept without an effect:** `break-before`, `break-after`, `break-inside` with the
   `page-break-*` names, `orphans`, `widows`, `print-color-adjust`, `text-rendering`,
   `font-optical-sizing`, `forced-color-adjust`. swb does not print and has no
   forced colors. In columns (ADR 0079), `break-*`, `orphans` and `widows` act since then.

## Departures from Chrome

- Planes of a 3D context that cross are not split; the order comes from their centres.
- `contain: paint` flattens a 3D context, as the specification says (Chrome 159 does not).
- The scrollable overflow of a container leaves out the perspective.
- `elementsFromPoint()` lists the planes of a 3D context in another order in some depth cases;
  the top element is the same.
- A snap container goes to its snap position 100 ms after the last wheel event, or 100 ms
  after the end of a trackpad gesture; Chrome starts in the next frame. So notches that are
  50 ms apart add up in swb where Chrome starts to go back between them (`proximity`, 4 x
  48 px: 192 against 161).
- `scrollTo()` to the same target in each frame: swb fires `scrollend` when the scroll
  arrives, Chrome 159 does not while the calls go on.
- `-webkit-border-image` is an alias of `border-image`; Chrome's always fills the middle.
- `border-image`, `caret-color` and `scrollbar-color` do not interpolate: animations change them
  in the middle, and transitions leave them out.
- `quotes: auto` gives the English marks in all languages (Chrome: those of `lang`).
- `text-align-last: justify` aligns to the start, as `text-align: justify` does in swb.

## Not done

Multi-column layout came after this set (ADR 0177, now ADR 0079). `zoom`, `text-emphasis`, `shape-outside` and
`image-orientation: none` (the decoder has turned the pixels already) are in the roadmap
backlog.

## Update (2026-12-30): what holds since the merge

The original measured this set again in Chromium 148 (ADR 0077), and its version of sections 1 to 9 is in the code now.
Three rules of sections 2 and 3 are different there: a smooth scroll starts in the frame after the call, the
turns of a mouse wheel and the keys move the content over some frames in a window, and after the wheel a container snaps
in the direction of the wheel.

What stays from this ADR is the trackpad of macOS, which gives the phases of a gesture:

- The page follows the fingers and the momentum at once, without frames of its own
  (`DocumentState::gesture_scroll`). A smooth scroll that runs in the same container ends.
- Nothing snaps and no `scrollend` comes while the gesture runs. At its end each container that the gesture moved goes
  to the nearest snap position, whatever the direction, or fires its `scrollend` (`settle_gesture`). Chromium does the
  same with a wheel that gives pixels (ADR 0077 section 13, `head-wheel-*`).
- A mouse that gives pixels without phases moves the page at once too; its gesture ends with a pause (ADR 0077).

A real trackpad was not tried by hand.
