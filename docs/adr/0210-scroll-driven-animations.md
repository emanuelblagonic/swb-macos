# ADR 0210: animations that follow a scroll offset

- Status: accepted
- Date: 2026-12-31
- Continues: ADR 0044 (CSS animations)

## Context

`animation-timeline: scroll()` and `view()` move an animation with a scroll offset instead of the clock. Pages use them for a header that changes when the page
scrolls, for images that fade in, and for shadows at the ends of a list (linear.app). swb parsed none of it, so such an
animation ran on the clock: an animation without a duration jumped to its end at once.

## Decision

1. **The properties** `animation-timeline`, `animation-range`, `animation-range-start`, `animation-range-end`, `scroll-timeline`, `view-timeline`, their longhands,
   `timeline-scope`, `animation-duration: auto`, and keyframes in named ranges (`entry 0%`, `exit 100%`).
2. **The records of ADR 0044 stay the only ones.** An animation on such a timeline has the same record, and its times are percentages of the timeline in the fields that hold
   milliseconds otherwise. What it has besides (the range, the last sample) is in `animation/records/scroll.rs`. So events, scripts, composition and the reach
   of an animation work as before.
3. **The engine samples** (`document/scroll_timelines.rs`): it finds the scroll container and the subject of each timeline, measures them in the layout without the scroll
   offsets (`swb_layout::unscrolled_boxes`), and gives the records a sample. It does this once per frame, before the `scroll` events; a paint samples again after its
   layout if that changed something. A script reads the values of the last frame, as in Chrome.
4. **Loops end.** An animation can change the size that its timeline measures. A frame lays out again at most twice for that, and at most 4 frames in a row follow a mere change of the layout.
   So a page whose animations change their own timelines comes to rest, and asks for no frames without end.
5. **Names** are looked up from the element through its ancestors in the flat tree. In a `timeline-scope` a name stands for the only element below that defines it; two
   make an inactive timeline. Only the names that animations ask for are looked up, so a page with 4,000 boxes and 1,000 names pays for those it uses.
6. **An `auto` duration fills the range.** Specified times keep their proportions and fill it too.
7. **Scripts** see percentages as plain numbers in `currentTime` and `startTime`: swb has no `CSSUnitValue`, which Chrome gives there. `timeline` is `null` for such an animation, and there is no
   `ScrollTimeline` or `ViewTimeline` for scripts. Setting a number as `currentTime` or `startTime` throws the `TypeError` of Chrome. A script that changes the timing or the effect of such an
   animation gives lengths in milliseconds; they fill the range by their proportions like those of a style sheet (`AnimationRecord::change_timing`).
8. **The scroll offset of an element that does not scroll for a while stays.** With `display: none` or `overflow: visible` a scroll container is gone, and
   Chrome gives its offset back when it returns. swb began at 0. Now `Scrollers` keeps the offset until the element leaves the document; scripts read 0 in between, and the element gets no `scroll`
   event. This holds for all pages, not only for those with such animations.

## Measured

Chrome 159, headless, 800x600:

| Data (`crates/engine/tests/data/`) | What | Lines | Agree |
|---|---|---|---|
| `scroll-timeline-progress.txt` | the progress and the times at many offsets, axes, insets, sticky and inline subjects | 111 | 109 |
| `scroll-timeline-keyframes.txt` | keyframes in named ranges | 55 | 55 |
| `scroll-timeline-frames.txt` | when values, events and changes show | 48 | 45 |
| `scroll-timeline-scripts.txt` | `Animation` objects, names and scopes | 58 | 58 |
| `scroll-timeline-changes.txt` | a new timing or effect from a script, long lists of names, subjects in fixed boxes | 32 | 30 |
| `scroll-timeline-texts.txt` | the specified and the computed texts | 105 | 105 |
| `scroll-offsets-kept.txt` | the offsets of hidden scroll containers | 11 | 11 |

## Departures

- In a right-to-left scroll container swb has no negative offsets, so `scroll(x)` stands at 0 there.
- An inline subject counts from the top of its line box. Chrome counts from the top of the containing block.
- A new animation has its value in the first callback of `requestAnimationFrame()`, in Chrome one frame later.
- A new `animation-range` of a paused animation shows at once. In Chrome it shows after the next change of the play state.
- After a change of a timing property in the style that a script had set before, Chrome shows the old value until the next scroll.
- After a new `animation-range` for an effect of a script, Chrome has no start time until the next frame.
- `getKeyframes()` gives `offset: null` for a keyframe in a named range, where Chrome gives an object with the name and a `CSSUnitValue`.
