# ADR 0167: The rest of the 2D canvas

- Status: accepted (2026-12-23)
- Since the merge of 2026-12-29 the parts that ADR 0071 covers too follow ADR 0071; this ADR holds for the rest
  (docs/port-differences.md, "Features that began here and that the original has now")
- Applies to: `crates/canvas`, `crates/web/src/canvas*`, `crates/web/idl/canvas.idl`,
  `crates/engine/src/document/canvas_hooks.rs`, `crates/paint/src/canvas_export.rs`

## Context

Chart libraries and other pages use `measureText`, `Path2D`, patterns, `roundRect`,
shadows, `filter`, `strokeText`, `ImageBitmap`, `OffscreenCanvas` and `toBlob`. swb had
none of them (ADR 0051 and 0052 cover the rest of the context).

## Decision

1. **Effects are a layer.** A call with a shadow or a filter draws into a layer of its own,
   with a margin for the reach of the filter. The layer holds only the window of the shape's
   bounds (path or glyph boxes, with the stroke's and the effect's reach) that can reach the
   canvas inside the clip, so that a draw costs what its shape covers. The layer is filtered. The shadow is made from
   the alpha of the filtered layer (three box blurs, sigma = `shadowBlur` / 2, at most 256),
   composited first, and then the layer. Calls without effects take the old path. The layer
   and its passes are charged to the task's work budget.
2. **`filter` uses the CSS filters** of `swb-paint` through the trait
   `swb_canvas::LayerFilter`; the engine parses the string with `swb-style`, so `em` and
   `currentcolor` come from the canvas element. A worker has no element: the initial style.
3. **Host hooks.** What the canvas crate does not have (filter parsing, SVG path data, image
   decoding, JPEG and WebP encoding, the canvas budgets of objects without an element) comes
   through `swb_web::EngineHost`; the worker host implements them too.
4. **`Path2D` records commands**, not device paths: the transform of the context applies when
   the path is used. A path holds at most 2^20 commands. SVG path data goes through the parser
   of SVG paths and keeps the segments before the first error.
5. **Memory.** `ImageBitmap`, `CanvasPattern` and `OffscreenCanvas` bytes count in the
   document's canvas budget (512 MiB); the script heap sees a sixteenth so that garbage is
   collected. A budget that is full makes one collection and a second try, at most once for
   each 1 MiB (or sixteenth of the heap) that the script allocates. Patterns of the same
   unchanged pixels share one charge. Sizes from the page are checked against the bitmap
   limits before anything is allocated. A worker has a budget of its own.
6. **Origin.** Patterns, bitmaps and offscreen canvases keep the origin-clean flag. A pattern
   of another origin's image taints the canvas when it becomes a style, `drawImage` of such a
   bitmap taints the destination, and exports are a `SecurityError`.
7. **Encoders.** PNG (ours), JPEG (quality 0.92 by default, transparent pixels black) and
   lossless WebP (`image` crate). `quality` has no effect on WebP. The files are not
   Chromium's bytes.

## Not done

`OffscreenCanvas` gets no events (it has no `oncontextlost` and `oncontextrestored`) and there
is no `transferControlToOffscreen`;
`ImageBitmap` cannot be sent with `postMessage`; `drawImage` of an SVG image or a video
draws nothing. `textBaseline` `top` and `middle` keep swb's metrics (Chromium uses the OS/2
typographic ascent: 1 to 2 px different).
