# ADR 0188: Images are decoded off the page thread, and a turn has a share for the network

- Status: accepted (2026-12-29)
- Applies to: `crates/net/src/loader/prepare.rs`, `crates/engine/src/image_decode.rs`,
  `crates/engine/src/document/loads.rs`, `crates/engine/src/page/loading.rs` (`accept_completions`),
  `crates/paint/src/image.rs` (`reduce_for`)
- Amends: ADR 0055 sections 3 and 8 (where the decode runs), ADR 0024 (when a reduced copy is made),
  ADR 0028 section 7 (one turn of the event loop)

## Context

Kept layers (ADR 0187) made a step of a scroll cheap. What was left were stalls: when a scroll brings in new pictures, the
page stands still. A page of AVIF photos (1600 x 1067) lost 5.1 s of a scroll of 5 s, with single stops of 1.9 s.

The page takes all responses that are there in one go and decoded each image on the way, about 100 ms for one of these
photos. That was 95 % of the work of the thread. Layout and drawing took less than 15 ms.

A large photo has a second cost. Its first draw averages it down to the size of its box (ADR 0024), about 20 ms for 12
megapixels.

A news page showed a third one. Its script asks for a size in the `load` event of each image, so each image costs a layout
of the page, 20 ms. The images that arrive during a layout wait for the next one: the page was in one turn for 5.2 s and
drew nothing.

## Decision

### 1. A request can name work

`Request::prepare` holds work with the response (`Prepare`). When the response is there, the loader does the work on
threads of its own, and only then the request completes. `Completion::prepared` carries the result.

The page sees a load that takes a little longer. An image that is not decoded has not loaded: `load` events, `complete`,
`decode()`, the size in the layout and the `load` event of the window need no new state and no new order.

- The threads start with the first such request. There are half as many as cores, at most 4, so that the page can draw
  meanwhile. They are not the threads of the network: a decode holds no place of a download.
- The work of a load that was cancelled, or whose document went, is left out if it has not begun.
- If the work panics or declines, the completion arrives without a result, and the page does the work itself.
- The threads end with the loader of the page.

### 2. Only a page that paints frames does it

That is a page in a window. A run without a window (tests, screenshots, `--bench`) has no frame to keep, and in virtual time
the order of the loads must not depend on threads. Both decode on the page thread as before.

### 3. What stays on the page thread

- SVG images. Their parse is short, and it takes from the document's count of spans in the order of the loads.
- A document that is an image, and a `blob:` image whose pixels were given up and are needed again.
- The frames of an animated image after the first, and one more decode of the first (ADR 0056): the decoder of the frames
  cannot move to another thread.

### 4. Budgets

The images of frame documents share a budget for the page (ADR 0031). The decode reserves its share from the size in the
header, and the page takes the reservation over with the image (`Images::admit_with`), so no other image can take the room
between the two. A broken file gives its share back at once. Without room the work declines, and the page makes room or
refuses the image.

### 5. The reduced copies are made too

The page gives the size of the box of the element in its last layout, in device px, if the box is at most 3000 CSS px above
or below the viewport (the distance at which lazy images load). `DecodedImage::reduce_for` makes the copies that a draw
which covers this box reads. The size is a guess. If it is wrong, or there is none (a background, an image far away), the
first draw makes what it needs, as before.

### 6. A turn has a share for the network

A page that paints frames handles the responses that are there for 8 ms (`NETWORK_BUDGET`), then goes on with the turn: its
tasks, its rendering update, and the window draws. What is left waits in the loader, where all responses wait while a
script runs. The next turn is due at once (`Page::network_behind`). One response is never divided, so a turn can take
longer than its share.

The window also looks at the network before the turn, once for each response. That takes from the same share.

In virtual time and without painted frames there is no share: a limit in real time would make the order depend on the
machine.

## Result

Apple M1 Max, two device px per CSS px, a display of 30 Hz (33 ms from one picture to the next). A scroll of 5 s:

| Page | Longest stop before | After | Time lost before | After |
|---|---|---|---|---|
| 108 AVIF photos of 1600 x 1067 | 1.9 s | 36 ms | 5.1 s | 0 |
| 20 JPEG photos of 4000 x 3000 | 151 ms | 36 ms | 0.7 s | 0 |
| 105 JPEG photos of 4000 x 3000 | 3.5 s | 0.4 s | not noted | 0.4 s |
| A sports club | 621 ms | 193 ms | 1.2 s | 0.3 s |
| A news page (the third cost) | 5.2 s | 0.4 s | 5.7 s | 2.5 s |
| airbnb.com | 396 ms | 159 to 449 ms | 2.8 s | 0.8 to 2.3 s |
| unsplash.com | 531 ms | 541 ms | 2.5 s | 1.6 s |
| bbc.com | 104 ms | 101 ms | 0.5 s | 0.3 s |
| Classified ads | 103 ms | 99 ms | 0.2 s | 0.2 s |
| notion.com | 148 ms | 147 ms | 0.9 s | 1.0 s |

"Time lost" is the sum of what each gap has above the time of one picture. A gap of 36 ms is no stop on this display.

The real pages are live and were scrolled once or twice in each version, right after they loaded, so small differences say
nothing. airbnb.com was scrolled nine times after the change, because it differs most: its length changes with each load. What is left on them comes from their own scripts and from the first drawing of large parts, not from images.

The page of 105 photos holds 4.8 GB of pixels. Its stop is one draw of 370 ms, whose cause was not found.

## Known limits

- Pixels stay in memory as long as the page (roadmap). The reduced copies of an image near the viewport are there from its
  load on, not from its first draw: up to a third more for an image that then never shows.
- The images of a top-level document have no budget, as before, but four of them can decode at once now, each with the
  memory of its decoder.
- The first drawing of a large SVG image is still on the page thread, up to 0.2 s.
- Images arrive one by one now, not in groups, so a page with many images can have more layouts while it loads.
- The turns that draw cost time. On the news page all images are there 16.8 s after the start, 14.5 s before (two runs each):
  an arriving image drops the layout, its listener and the frame each need a new one.
- A script that asks for a size again and again in one task still stops the page: each time costs a layout of the whole
  page, 20 ms on the news page. This is most of what is left there.

## Alternatives

- **The page asks for a decode after the load.** This needs a state "loaded, not decoded" with rules for scripts, layout
  and events. The load that takes longer needs none.
- **Decode when an image is first drawn, and leave its place empty until then.** Far images would cost nothing, but the
  picture appears after its place, also for images that loaded long ago.
- **Decode on the threads of the network.** A page with many images would stop its own downloads.
