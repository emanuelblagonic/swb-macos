# ADR 0212: A video or a canvas is a layer of its own

- Status: accepted (2026-12-31)
- Applies to: `crates/paint/src/scene/build.rs`, `scene/tiles.rs`, `ImageSource::is_live`
- Amends: ADR 0187 sections 1 and "Known limits"

## Context

A new frame of a video changes pixels without a new display list. In ADR 0187 the video was content of the layer
around it, so each frame drew again everything of that layer in the rectangle of the video. On most pages that is a
background color. On github.com an inline SVG with gradients, clips and masks as large as the window lies below the video of
the first screen, and swb used 4.5 to 5.2 cores while the video played.

## Decision

`ImageSource::is_live` tells which images change without a new list: those of `video` and `canvas` elements. `live_items`
takes the first 32 of them in a list that cover at least 10,000 CSS px each. Such an image is a mover in the sense of ADR
0187: it gets a layer, and nothing else goes to this layer. What is painted later and overlaps it goes to a layer above. What does not
overlap it still goes to the lowest layer that keeps the order, so controls beside a video cost no layer.

- One that overlaps another one is content above it. A stack of canvases (a map, a chart, a game) takes the memory of one
  layer more, not of one for each canvas; the lowest one is the layer.
- The image stays with the page in a group that is drawn as one (a filter, a mask, a blend mode, a clip path that is no
  rounded box) and inside a layer that is drawn at another resolution. A group with an opacity is divided.
- If the list cannot be divided with these layers, but can be without them, it is divided without them. An example is a
  blend mode over a video: it reads the pixels below it, and these must be in the same layer. If the layers then
  hold too many pixels or there is no memory for them, the page tries again without those of the videos, and stays so
  for 1800 frames. So no page loses the layers that it had.
- Content that blends with what is below it, or filters it, must be in the first layer. It may now stand
  beside other layers: ADR 0187 divided such a page only if there was no other layer below the content, wherever that was.
- A canvas can get its first pixels without a new list, so the live images are looked up for each frame. If they are not
  those of the kept scene, the scene is made again.

## Result

Apple M1 Max, a window with two device px per CSS px.

| Page | Before | After |
|---|---|---|
| github.com, a video of 2561 x 1726 px plays | 4.5 to 5.2 cores | 1.1 cores |
| The same, paused | 0.44 | 0.51 |
| A video of 720p with 60 frames a second on YouTube, 23 s from the start of the program | 31.4 s of processor time | 26.7 s |

A scene of three.js has the same number of frames as before.

## Known limits

- The edge of a rounded clip around a video is drawn in the layer of the video and in the layer below, so a little of
  what the box has below the video shows at the corners. Chrome 159 does the same: with a canvas over a green box in a
  rounded clip on a red page, 218 px at the corners have up to 66 levels of green.
- A video in an `iframe` gets no layer: the frame is one item of the page's list. An embedded player gains nothing.

## Checks

`scene/tests.rs`: a new frame of a video draws the pixels of the video and nothing else, and the picture is that of one
raster at each frame, also in a group with an opacity, in a fixed and a sticky box that scrolls, and in a rounded clip; a stack of
canvases; a page without memory for the layer; a canvas that gets its pixels later; the cases that stay with the page; the limits. The frame oracles of the engine draw their pages with videos and
canvases in layers.

## Alternatives

- To draw nothing below an opaque video. It needs the proof that the video covers what is below it, with rounded
  clips and at parts of a pixel, and it does not help what is painted above the video.
- To give the frames of the decoder to the graphics card without a copy. It would save the scaling and the copy (most of the core that is
  left), but each format of planes needs its own shader. Not now.
