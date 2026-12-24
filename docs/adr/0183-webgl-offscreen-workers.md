# ADR 0183: WebGL extensions of both versions, `OffscreenCanvas`, workers

- Status: accepted (2026-12-24)
- Applies to: `crates/web/src/webgl`, `crates/web/src/canvas_offscreen.rs`,
  `crates/gpu-ipc`, `crates/gpu`, the worker code of `crates/engine`
- Amends: ADR 0180 section 6 (the eleven extensions of a WebGL 1
  context), ADR 0181 section 2 (the extension mechanism), ADR 0060
  section 10 (`OffscreenCanvas`) and sections 1, 5 and 6 (a channel for
  each worker, the blame of a page with workers, the limits of
  channels and of the contexts of a worker), ADR 0057 section 1
  (`OffscreenCanvas`, `requestAnimationFrame` and WebGL in workers)

## Context

ADR 0180 gave swb a WebGL 1 context with eleven extensions of its own
table. ADR 0181 gave the WebGL 2 context a general extension mechanism,
which the WebGL 1 context did not use. Pages of WebGL 1 ask for
`OES_texture_float` and its relatives more than for anything else, and
did not get them. WebGL had no `OffscreenCanvas`, and a worker had no
canvas at all.

All behaviour of Chrome that this ADR names is measured in Chrome 159 on
macOS 26.4 (probe cases of `tools/probes/webgl-complete.json`, named with
each rule). No source of another browser, of ANGLE, of Mesa or of an
engine was read (ADR 0021). The rules come from the WebGL
specifications, the extension specifications of the Khronos registry,
OpenGL ES 2.0.25 and 3.0.6, and HTML.

## 1. One extension mechanism

### The table

`swb_gpu_ipc::Extension` is the one list of extensions. It has the names
of ADR 0181 and the eleven of ADR 0180 (`OES_vertex_array_object`,
`ANGLE_instanced_arrays`, `OES_element_index_uint`,
`OES_standard_derivatives`, `EXT_shader_texture_lod`, `EXT_frag_depth`,
`WEBGL_draw_buffers`, `EXT_blend_minmax`, `EXT_sRGB`,
`WEBGL_depth_texture`, `OES_fbo_render_mipmap`). Those eleven are
features of WebGL 2 that every driver of swb has, so they need nothing
of the driver (`Extension::needs_driver`), and only a WebGL 1 context
offers them. Four names of ADR 0181 were in the list without an effect
and are WebGL 1 names too: `OES_texture_float`,
`OES_texture_half_float`, `OES_texture_half_float_linear`,
`WEBGL_color_buffer_float`. A context
has one set of enabled extensions (`Context::extensions`); the table of
`webgl1.rs` and the type `webgl1::Enabled` are gone.

`getSupportedExtensions` gives the names in Chrome's order: that of the
names of Chrome's classes (`OESVertexArrayObject` before
`WebGLDepthTexture`; `EXTsRGB` after `EXTTextureFilterAnisotropic`),
which `extensions::class_name` has (probe case `webgl1-extension-list`:
swb's list is Chrome's without the names that swb lacks, for both
versions). The interfaces have Chrome's names too, so
`Object.prototype.toString` of an extension object answers as in Chrome
(`[object OESVertexArrayObject]`); they have no interface object. An
extension object has the context and the context's key: its methods
work on the context that made it, and report `INVALID_OPERATION` after a
loss.

The enumeration filters of a WebGL 1 context (`webgl1::has`,
`webgl1_textures.rs`) let the values of an enabled extension through:
`TEXTURE_MAX_ANISOTROPY_EXT`, `COMPLETION_STATUS_KHR`, the float
renderbuffer formats, `FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE_EXT`, the
types `FLOAT` and `HALF_FLOAT_OES`, and the parameters of the debug and
anisotropy extensions. Without the extension each value is
`INVALID_ENUM` as before.

### Floating-point textures of WebGL 1

`OES_texture_float` and `OES_texture_half_float` let `texImage2D` take
the types `FLOAT` and `HALF_FLOAT_OES` (0x8D61, not the `HALF_FLOAT` of
WebGL 2) with the five unsized formats. OpenGL ES 2.0 with these
extensions stores floats. The driver of swb (OpenGL ES 3.0, or OpenGL
4.1 on macOS) wants a sized format for that, and a core profile has no
luminance formats. So:

- The image of the page is `TexFormat::Unsized(format, FLOAT or
  HALF_FLOAT)` in the shadow. The driver's storage is always `RGBA32F`
  or `RGBA16F` (`formats::float_storage`), on both back ends.
- The browser side expands the pixels to RGBA (`formats::float_rgba`):
  `RGB` gets alpha 1; `LUMINANCE` l gives (l, l, l, 1); `ALPHA` a gives
  (0, 0, 0, a); `LUMINANCE_ALPHA` gives (l, l, l, a). An image without
  data of `RGB` or `LUMINANCE` is filled with alpha 1 by uploads in
  parts (`fill_opaque`), because the zero fill of the GPU process gives
  alpha 0.
- A draw or a clear into an `RGB` float attachment runs with the alpha
  channel of the color mask off, so the alpha stays 1 (Chrome, measured:
  probe case `webgl1-float-pixels`).
- `UNPACK_FLIP_Y_WEBGL` and `UNPACK_PREMULTIPLY_ALPHA_WEBGL` apply to
  float views (measured).

The stored values are floats: 3 and -2 come back through a float
framebuffer and through a shader (the same probe case; the test
`float_textures_store_values_outside_0_to_1`).

What an extension turns on, as measured in Chrome (probe case
`webgl1-float`):

- `getExtension('OES_texture_float')` also enables
  `WEBGL_color_buffer_float` where the driver renders 32-bit floats, and
  that enables `EXT_float_blend` where the driver has it. So a float
  texture is a color attachment, and blending works, with the one call
  that pages make.
- An `RGBA` or `RGB` half-float texture is a color attachment as soon
  as `OES_texture_half_float` is on, where the driver renders 16-bit
  floats. The renderbuffer format `RGBA16F_EXT` and the attachment
  query of the component type need `EXT_color_buffer_half_float`.
- A float texture with a filter other than `NEAREST` and
  `NEAREST_MIPMAP_NEAREST` samples as opaque black without
  `OES_texture_float_linear` (32 bits) or
  `OES_texture_half_float_linear` (16 bits). The driver filters every
  float format, so a draw takes such a texture off its unit for the
  draw, as it does for a texture that WebGL 1 section 6.10 does not
  sample (`webgl1_textures.rs`).
- `readPixels` from a float framebuffer takes `RGBA` with `FLOAT`
  (32-bit) or with `HALF_FLOAT_OES` and `FLOAT` (16-bit);
  `IMPLEMENTATION_COLOR_READ_TYPE` is `HALF_FLOAT_OES` for 16 bits.
- `generateMipmap` of a float texture needs a filterable format only.

### Not offered

`WEBGL_multi_draw` is not offered. three.js adds the directive
`#extension GL_ANGLE_multi_draw : require` and reads `gl_DrawID` in the
shaders of `BatchedMesh` when the extension is there, and uses a uniform
when it is not. The shader checker has no `gl_DrawID`, so the extension
without it would break pages that work now. `WEBGL_provoking_vertex` and
`WEBGL_polygon_mode` are not offered either (backlog).

### Rules of both versions that changed with this work

- `texSubImage2D` from a canvas (an element or an `OffscreenCanvas`)
  copies the canvas into the image whatever format and type the call
  names: the pixels get the format and type of the image. Only the type
  `UNSIGNED_SHORT_5_5_5_1` keeps its check. Other sources keep the rule
  of the image's format and type (probe case `tex-sub-image-sources`).
  Only for a canvas whose pixels Chrome has in the GPU: one with a WebGL
  context, an `OffscreenCanvas`, or one with a 2D context that drew and
  has no `willReadFrequently`; any other canvas keeps the checks (probe
  case `webgl1-sources`, and the Khronos page `tex-sub-image-2d-bad-args`).
- `UNPACK_PREMULTIPLY_ALPHA_WEBGL` applies to views of
  `UNSIGNED_SHORT_4_4_4_4` (rounded to 4 bits), `UNSIGNED_SHORT_5_5_5_1`
  (alpha 0 gives 0) and of floats; `UNPACK_FLIP_Y_WEBGL` to all of them
  (probe case `unpack-16bit`).
- An attached image of a cube map that is not cube complete makes the
  framebuffer `FRAMEBUFFER_INCOMPLETE_ATTACHMENT`. So does an image of a
  texture that is not immutable when its level is not one that a mipmap
  filter reads (from `TEXTURE_BASE_LEVEL` to the last level of the
  chain, capped by `TEXTURE_MAX_LEVEL`), or when it is not the base
  level and the texture is not mipmap complete. Every level of an
  immutable texture can be attached (OpenGL ES 3.0.6 section 4.4.4.1;
  `TextureState::attachable`; probe cases `fbo-rules` and
  `mip-level-ranges`).
- `generateMipmap` of a base level with a width or a height of 0 is
  `INVALID_OPERATION` (Chrome, measured in both versions).
- A texture that is not complete for its filter (and one that WebGL 1
  samples as opaque black) is in no feedback loop: the draw reads none
  of its images (the same probe case).
- A canvas with `premultipliedAlpha: false` uploads its straight pixels
  to a texture; before, they went through the premultiplied form and
  lost the colors of a low alpha.
- An immutable texture uses its `TEXTURE_BASE_LEVEL` clamped to its
  levels and its `TEXTURE_MAX_LEVEL` clamped to the range from there to
  its last level (OpenGL ES 3.0.6 section 3.8.13). The shadow validates
  with the clamped values (`TextureState::levels`). The GPU process
  gives the driver the clamped values (`gpu/src/execute/levels.rs`): it
  follows the bindings, the levels of each storage and the two values of
  the page. This is in the GPU process, not in the browser side, because
  the process must be safe alone: OpenGL 4.1 has no such clamp, and
  Apple's driver ended the process in `glGenerateMipmap` with a base
  level past the levels. A storage that the driver refused counts too, so
  of two storages of a texture the one with fewer levels is the bound.
- `getParameter` of `IMPLEMENTATION_COLOR_READ_FORMAT` and `_TYPE` is
  `null` with `INVALID_OPERATION` when the read framebuffer is not
  complete or its read buffer has no image (no color attachment,
  `readBuffer(NONE)`). For a multisampled framebuffer it names the pair
  of the image's format, though `readPixels` refuses the read. Before,
  the answer was `RGBA` and `UNSIGNED_BYTE` in all these states (probe
  case `read-format-parameters`).
- `getFramebufferAttachmentParameter` of
  `FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE_EXT` at
  `DEPTH_STENCIL_ATTACHMENT` is `INVALID_OPERATION` in a WebGL 1 context
  too (the same probe case).
- A member of `OES_vertex_array_object`, `ANGLE_instanced_arrays` or
  `WEBGL_draw_buffers` on a lost context, or on a restored one with the
  object of before the loss, does nothing and makes no error; before,
  it made `INVALID_OPERATION` (probe case `webgl1-lost-extensions`).
- `getTranslatedShaderSource` answers with the source of the last
  compile, also after a later `shaderSource`. The kept source stays in
  the page's count of retained bytes until the next compile or the end
  of the shader.

## 2. WebGL on `OffscreenCanvas`

`new OffscreenCanvas(w, h).getContext('webgl' | 'webgl2')` gives a
context of that version (HTML, "the `OffscreenCanvas` interface"; probe
cases `offscreen-webgl-basics`, `-reads`, `-sources`, `-loss`,
`-limit`). It is the context of a canvas element without the element's
parts (`web/src/webgl/offscreen.rs`).

### The canvas of a context

A context belongs to an `Owner`: a canvas element (its node) or an
`OffscreenCanvas` (a number). The loss events, the restore and the
tasks of both (`Task::WebGlContextLost`, `Task::WebGlContextRestore`)
carry the owner. `gl.canvas` is the union `(HTMLCanvasElement or
OffscreenCanvas)`.

The page must find the context of a number, and must not keep it alive:
a canvas that the script dropped has to be collected, because its
context counts in the limit of 16 contexts for a page and its drawing
buffer in the page's memory. The script heap gives the host no weak
references. So the page has a table from the number to the context
object that the collector does not see (`PageGl::offscreen`), and the
data of the context object owns the entry (`OffscreenEntry`): when the
collector frees the object, `Drop` takes the entry out of the table
before the place of the object can be used again. A lookup also compares
the owner in the data that it finds. The context object holds the
`OffscreenCanvas` object (for `canvas` and as the target of events), and
the canvas holds its context, so either one keeps the other.

When a context cannot be made (the host's limit, the memory budget), the
page collects once and tries again: contexts of dropped canvases count
until their objects are collected. The collection also finds the canvas
elements that left the document and that no script can reach
(`web/src/reach.rs`): their contexts are `[SameObject]` objects of nodes,
which otherwise live as long as the document. The page collects before a
new context too, when the contexts and drawing buffers since the last
collection are many (`PageGl::collection_due`). So a page that makes a
context for each picture and drops it does not lose the context that it
still uses. The sink ends a collected context at
the end of the next task; the page's counts change at once.

### One context for a canvas

`getContext` follows HTML's table: the same object for the kind of
context that the canvas has, `null` for another kind (`2d` after
`webgl2`, `webgl` after `webgl2`). The argument is the enumeration
`OffscreenRenderingContextId`: `bitmaprenderer` and `webgpu` give `null`
(swb has no such context), and any other string is a `TypeError`, also
`experimental-webgl` (Chrome, measured). An `OffscreenCanvas` with a
WebGL context has no bitmap of its own: the bitmap of the 2D canvas
leaves the canvas budget when the context is made.

### Size, frames and reads

- A new `width` or `height` gives the drawing buffer the size, cleared
  (WebGL 1 section 2.2). The same value changes nothing, and the
  viewport stays (measured).
- Nothing presents an `OffscreenCanvas` that has no placeholder element,
  so nothing clears its drawing buffer, also with
  `preserveDrawingBuffer: false` (measured: the pixels are there after a
  task and after a frame). The context has no canvas bitmap in the
  engine and no frames.
- The canvas is an image source with the pixels of the drawing buffer
  now, top row first: `drawImage`, `createPattern`, `createImageBitmap`,
  `texImage2D` and `texSubImage2D` (of another context and of its own),
  `convertToBlob`. The read is the read of a canvas element
  (`present::image_of`): premultiplied pixels, and the straight ones of
  a context with `premultipliedAlpha: false` for a texture upload. A
  canvas of this kind is always origin-clean: WebGL takes no image of
  another origin.
- `transferToImageBitmap()` reads the drawing buffer into an
  `ImageBitmap` and gives the context a new drawing buffer of the same
  size, cleared: the sink gets a resize to the size that it has
  (`Context::replace_drawing_buffer`), which makes new storage and keeps
  the context's state. Older bitmaps keep their pixels.
- A lost context has no pixels (measured): `drawingBufferWidth` and
  `drawingBufferHeight` are 0 (for an element too),
  `transferToImageBitmap()` is an `InvalidStateError`, `convertToBlob()`
  a `NotReadableError`, `drawImage` draws nothing, `createImageBitmap`
  gives a transparent bitmap, and a texture upload from the canvas is
  `INVALID_OPERATION`.

### Events

`webglcontextlost`, `webglcontextrestored` and
`webglcontextcreationerror` fire at the `OffscreenCanvas` object
(`OffscreenCanvas` is an `EventTarget`). A canvas that was collected
gets none. Every WebGL context event is cancelable (WebGL 1 section
5.15.1, and Chrome): `webglcontextrestored` was not before, for elements
too. `OffscreenCanvas` has the attributes `oncontextlost` and
`oncontextrestored`; they get no event, because a 2D context of swb is
never lost.

## 3. Canvases and bitmaps in messages and in workers

### `ImageBitmap` in a message

An `ImageBitmap` is a serializable and a transferable object (HTML
"ImageBitmap", serialization steps and transfer steps). `structured.rs`
has an item for it. The pixels of a bitmap never change, so the record
shares them with the source (an `Arc`): a clone costs no copy, on the
same thread or on another one. The record counts the bytes that it keeps
alive, as it does for a `Blob`. The new bitmap counts in the canvas
budget of the document or worker that reads the message; when that
budget is full, the read fails (`messageerror`).

- A clone is a new object with the same pixels; the source stays.
- A bitmap of the transfer list is closed in the sender after the
  serialization, also when the message does not hold it.
- A closed bitmap does not clone (`DataCloneError`). Chrome reports a
  closed bitmap of the message before a closed bitmap of the transfer
  list, and a duplicate of the list before both; swb does the same, with
  Chrome's messages.
- A bitmap that is not origin-clean does not clone and does not move
  (`DataCloneError`: HTML, and Chrome 159 measured with a `file:` image).
  So no pixels of another origin reach a worker or another window, and the
  record needs no flag.
- A bitmap of straight pixels (`premultiplyAlpha: "none"`) keeps them.
- The state of a history entry takes a bitmap, up to the size limit of a
  state (the session history is in memory). A database (`IndexedDB`)
  does not: `DataCloneError`.

Probe case `bitmap-messages`.

### `OffscreenCanvas` in a message

An `OffscreenCanvas` is a transferable object and not a serializable one
(HTML "the `OffscreenCanvas` interface", transfer steps). The record
carries the size of the canvas and its link to a placeholder element, if
it has one (see below). It carries no pixels: a canvas with a context
does not move, and a canvas without a context is transparent.

- A canvas that is not in the transfer list does not clone
  (`DataCloneError`).
- A canvas with a context, 2D or WebGL, does not move
  (`InvalidStateError`).
- The source is detached after the serialization, also when the message
  does not hold it: its size is 0, `getContext`,
  `transferToImageBitmap` and `convertToBlob` are an
  `InvalidStateError`, and it is no image source. An assignment to
  `width` or `height` of a detached canvas stores the number and does
  nothing else (Chrome 159, measured).
- The reader makes a new canvas of the same size in its own canvas
  budget. In `structuredClone()` the source is detached before the
  clone is made (ports too; buffers after it), so that the clone of a
  large canvas finds the memory of its source free.
- The errors have Chrome's order and Chrome's words: a canvas of the
  message that cannot move is reported before one of the transfer list,
  a duplicate of the list before both.

Probe case `offscreen-transfer`.

### The placeholder canvas

`HTMLCanvasElement.transferControlToOffscreen()` returns an
`OffscreenCanvas` of the element's size. The element is its placeholder
from then on:

- `getContext` of the element is an `InvalidStateError`. The page's
  script never gets a context for the pixels of the other canvas.
- An assignment to `width` or `height` of the element is an
  `InvalidStateError`; `setAttribute` works, as in Chrome 159. So the
  IDL attributes are not `[Reflect]` any more; `html/canvas.rs`
  reflects them by hand.
- A second call, and a call for an element with a context, is an
  `InvalidStateError`.
- The element is an image source and has `toDataURL` and `toBlob`: they
  give the last frame, with the origin-clean flag of that frame (a frame
  that is not origin-clean makes `toDataURL` a `SecurityError` and
  taints a canvas that it is drawn into).

The link is `swb_canvas::PlaceholderFrames` (`canvas/src/placeholder.rs`):
one slot for the newest frame (the pixels behind an `Arc`, the size, the
origin-clean flag), a counter, and a wake function. It is `Send` and
`Sync`; the canvas and the element can be on different threads. The
element's document makes it (`EngineHost::placeholder_frames`).

- **The canvas side** (`web/src/canvas_offscreen.rs`). A canvas with a
  link is in a list of its document or worker. At the end of a
  rendering update, `ScriptRuntime::push_canvas_frames` gives the slot
  the bitmap of each canvas that changed since its last frame, as a
  snapshot (the bitmap of a canvas is copy-on-write, so this is no
  copy), and calls the wake function. Nothing waits. A draw in a task
  reaches the element at the next update and not before, as in Chrome.
  The list keeps a canvas until the update after its object was
  collected, so the last pixels of a canvas that no script holds any
  more reach the element.
- **The element side.** The element's canvas in the engine
  (`document/canvases.rs`) has a frame source that takes the newest
  frame from the slot (`PlaceholderSource`). The wake function sets two
  flags of the document and wakes the page's loop. The first flag makes
  the frame outdated: the next render takes the frame into the
  document's images, as it takes the bitmap of a 2D canvas. The second
  flag makes a rendering update due, which gives the element the size of
  the frame in its `width` and `height` content attributes (Chrome 159,
  measured: the attributes follow at a frame, not at the assignment to
  the `OffscreenCanvas`; a value that a script set in between goes at the
  next frame, also one of the same size). A read of the element by a script
  (`drawImage`, `toDataURL`) takes the newest frame at once.
- The page's thread never waits for the thread of the canvas, and the
  thread of the canvas never waits for the page: each side holds the
  lock of the slot only to swap a pointer.
- The slot holds one frame, until the element takes it. A canvas that
  draws faster than the page paints replaces the frame; the page shows
  the newest.
- The pixels of a frame are shared between the canvas and the element.
  The element's document counts them in its canvas budget when the
  element takes them; a frame that does not fit shows as a transparent
  image of its size.
- The frames that wait in the slots of a document's placeholders count
  in a budget of that document that both threads reach
  (`swb_canvas::FramesInTransit`, 512 MiB as the canvas budget). The
  canvas budget itself belongs to one thread. A frame past the limit
  comes without pixels. Without this a worker could draw, resize its
  canvas and draw on the next one while the page's thread is busy, and
  leave a frame of any size in each slot.
- The link moves with the canvas in a transfer. The element keeps the
  last frame when the canvas or its worker ends.
- An element that left the document and that no script can reach gives
  its last frame back: it is a candidate of the search for dropped
  canvases (`web/src/reach.rs`, ADR 0051 section 7), which
  `transferControlToOffscreen()` runs too when the budget is half full.
  The link is closed then: later frames are dropped.

Probe cases `offscreen-transfer` (a canvas in the window) and
`offscreen-worker-2d` (a canvas in a worker).

### Rendering updates of a worker

`DedicatedWorkerGlobalScope` has `requestAnimationFrame` and
`cancelAnimationFrame` (HTML `AnimationFrameProvider`); the map of
callbacks is the one of a window (`web/src/animation_frames.rs`).

The loop of a worker (`engine/src/workers/thread.rs`) runs a rendering
update when one is due (HTML "event loop processing model", "update the
rendering of that dedicated worker"): the animation frame callbacks with
the time of the update, then the frames of the canvases. An update is
due when callbacks wait or a canvas with a placeholder changed, at the
earliest one frame length (1/60 s of page time) after the last one. The
loop looks for a due update before it takes a task, so tasks without
end do not hold frames back; and it takes a task between two updates,
so callbacks that take longer than a frame do not hold tasks (and
messages) back. A frame that is due counts as a timer of
the worker: for the wait of the loop, for the turns in virtual time, and
for the page's test whether its workers can still act. A worker with
callbacks that wait is not done (it is not collected).

### WebGL in a worker

A dedicated worker has the interfaces of WebGL
(`[Exposed=(Window,Worker)]`, as the Khronos IDL says), and
`getContext('webgl' | 'webgl2')` of an `OffscreenCanvas` works there as
in a window (probe case `offscreen-worker-webgl`).

**A channel for each worker.** The runtime of a worker gets a channel
of its own to the page's GPU host (`engine/src/webgl.rs`,
`WorkerWebGl`; `swb_gpu_ipc::Channel::of_page`), on the worker's
thread. The page's thread gives the pool of workers the host and the
account of its top-level document when the document starts; a worker
takes them at its start. So a call of a worker that waits for the GPU
process (`readPixels`, a frame, `finish`) waits on the worker's own
socket. It holds no lock that the page's thread needs, and the reverse.
The two threads share only the host's state behind its mutex (the
start of the process, a new channel, the record of an end), which is
held for one send with the deadline at the most. In virtual time the
worker waits for the GPU process during its own turn.

The channel connects at the first `getContext` of the worker. The
workers of one page have at most 8 connected channels
(`WORKER_CHANNEL_LIMIT`), and a host at most 48
(`HOST_CHANNEL_LIMIT`; the GPU process takes 64, and the difference is
room for channels whose end it has not seen yet). Past a limit
`getContext` gives `null`. Before this, a page had one channel, and
only many open pages could reach the number of the GPU process, which
answers a further channel with an end that the browser takes for a
crash.

**Limits (ADR 0060 section 6).** A worker's runtime counts its contexts
and bytes as the runtime of a document does, with a context limit of 4
(Chrome 159, measured: the oldest context of the worker is lost); the
memory limit of a runtime (1 GiB) and the limits of the host (2 GiB, 32
contexts) hold as before. The limits are per runtime, as they were for
the documents of a page with frames: a page with frames or workers can
hold more than one runtime's share of the host (roadmap backlog).

**Blame (ADR 0060 section 5).** The channels of a page and of its
workers share a `swb_gpu_ipc::PageAccount`. An end of the GPU process
that the host blames on any of these channels counts once for the page.
After three, neither the page nor a worker of it (also a new one) gets
a context, until the page navigates.

**Losses.** The worker's loop takes the reports of the GPU process
before each task (`ScriptRuntime::poll_webgl`), so `webglcontextlost`
and `webglcontextrestored` fire at the `OffscreenCanvas` in the worker.
In real time, while the GPU process owes the worker a reply, a wait of
the loop ends after 50 ms at the latest: the worker takes the replies
that came, so that the blame state of the host holds no request that
was answered, and it finds a passed deadline while it has no task. In
virtual time a worker without a task takes the replies and learns of a
loss at its next task.

**The end of a worker.** `terminate()`, `close()`, the end of the page
and the collection of a worker drop the runtime and then the channel.
The contexts leave the counts of the host at the drop of the runtime;
the GPU process ends the contexts of a channel when it sees the closed
socket.

**The frames of a canvas with a placeholder.** An `OffscreenCanvas`
with a placeholder element and a WebGL context has a bitmap with the
frames of the context (`web/src/webgl/present.rs`, `show_in`), as a
canvas element has. The rendering update of its worker (or window) asks
for a present when the context drew, waits for it on its own channel,
reads the frame and gives the pixels to the link. The present clears a
drawing buffer with `preserveDrawingBuffer: false` (Chrome: a read after
a frame is transparent). A restored context feeds the same bitmap.
`transferToImageBitmap()` gives the placeholder a transparent frame at
the next update, as Chrome does. The page's thread never waits for a
worker's context: it takes the newest frame of the link.

## Known differences from Chrome

- `copyTexSubImage2D` into a floating-point image of `RGB`, `ALPHA`,
  `LUMINANCE` or `LUMINANCE_ALPHA` of a WebGL 1 context is
  `INVALID_OPERATION`: the driver has such an image as `RGBA`, and its
  copy would store the other components too. Chrome copies. (All other
  copies between floating-point and normalized images of WebGL 1 work as
  in Chrome: only the components count, and a normalized image clamps the
  values. Probe case `webgl1-copies`.)
- A WebGL 2 image of an unsized format takes the pairs of OpenGL ES
  3.0.6 Table 3.3 in `texSubImage2D`, as Chromium 148 on Linux does;
  Chrome 159 on macOS takes only the pairs of the effective format.
- A drawing buffer with `premultipliedAlpha: true` whose color is above
  its alpha is cut to the alpha when swb reads it; Chrome adds the color
  to what is behind the canvas.
- The PNG of a canvas with `premultipliedAlpha: false` is made of the
  premultiplied pixels.
- BPTC, ASTC and ETC textures: neither Apple renderer has the formats.
- A texture with `TEXTURE_MAX_LEVEL` below `TEXTURE_BASE_LEVEL` has no
  level that a framebuffer can use (the specification, and the Khronos
  page `immutable-tex-render-feedback`); Chrome takes its base level.
- `generateMipmap` of a texture that is not immutable, with a base level
  above 0 and no images below it: Apple's driver leaves the texture
  incomplete (it draws black); Chrome draws the texture.
- `drawImage` of an `OffscreenCanvas` in the task of its
  `transferToImageBitmap()` draws the new, cleared drawing buffer, as
  HTML says and as `readPixels` shows in both; Chrome still draws the
  image that it gave away.
- `getContext('bitmaprenderer')` gives `null`: swb has no
  `ImageBitmapRenderingContext`.
- The animation frame callbacks of a worker have a microtask checkpoint
  after each callback, as those of a window (HTML invokes each callback
  as a callback function). Chrome 159 runs the microtasks of a worker
  after all callbacks of the frame.
- A frame reaches the placeholder element at the end of the rendering
  update of the canvas. In Chrome it comes through the compositor, one
  frame later or more; no rule fixes the delay.
- A worker past the limit of channels of its page gets `null` from
  `getContext`; Chrome has no such limit (its limit is the 4 contexts of
  a worker, which swb has too).

## Tests

- `crates/engine/tests/webgl_complete.rs` runs the probe cases in swb
  with a GPU process and compares with Chrome's answers
  (`tests/data/webgl-complete-chrome-mac.json`), with a list of
  departures.
- `crates/web/tests/webgl_offscreen.rs`: section 2 with a recorder as
  the GPU process: one context for a canvas, the size, the reads, the
  transfer, the events, the context limit, and the end of a canvas that
  the script dropped (its context leaves the sink and the page's count).
- `crates/web/tests/structured_clone.rs`: section 3 without an engine:
  bitmaps and canvases in `structuredClone()`, the detached canvas, the
  placeholder element with the calls of a rendering update.
- `crates/engine/tests/canvas_api.rs`
  (`a_placeholder_canvas_paints_the_frames_of_a_worker`): the render of
  a page shows the frames that a worker drew in a task and in an
  animation frame callback, and the last frame after `terminate()`.
- `crates/engine/tests/canvas_taint.rs`
  (`a_placeholder_canvas_is_as_clean_as_its_frames`).
- `crates/engine/tests/webgl_workers.rs` (every system, a real GPU
  process): a worker that ends by `terminate()` or with its page gives
  its contexts and its channel back; a page and a worker that both draw,
  read back and present go on for 100 turns each, in real and in virtual
  time, with renders of the page in between (no thread waits for the
  other); the context limit of a worker and the host's limit with
  workers; three hangs by a worker (an endless shader, noticed while the
  worker waits in its loop) end WebGL for the page and its workers.
- `crates/gpu-ipc/src/host/tests.rs`:
  `the_channels_of_a_page_share_its_blame`,
  `the_connected_channels_of_workers_and_of_a_host_have_limits`.
- Hostile cases `offscreen-worker-webgl-channels` (40 workers with 40
  contexts each), `-short-lives` (150 workers that draw without end and
  are terminated) and `-frame-floods` (WebGL build).
- Hostile cases `offscreen-frame-floods`,
  `offscreen-frames-past-the-limit`, `offscreen-transfer-loops` and
  `offscreen-worker-frame-callbacks`
  (`tools/swbtools/hostile_cases/offscreen.py`). The third one found
  that a detached canvas with a large size counted as 32 MiB in the
  heap; the fourth, that slow callbacks kept the messages of a worker
  from running.
- `crates/web/tests/webgl1.rs`: the cases of ADR 0180 with the new
  list, Chrome's class names and Chrome's rule for a canvas source (three
  departures are gone).
- `crates/swb/tests/gpu_process_levels.rs`: records with levels outside
  a storage, as a page process that does not clamp would send them.
- Unit tests of `gpu/src/execute/levels.rs`, `webgl1.rs`,
  `webgl1_textures.rs` and `formats.rs`.
- The Khronos pages of `conformance/extensions` (52) and of
  `conformance/offscreencanvas` and `conformance2/offscreencanvas` (20),
  on Apple's software renderer: `oes-texture-float` 119 and 0 (105 and
  14 before the rules above), `oes-texture-half-float` 135 and 0 (123
  and 12), `webgl-debug-shaders` 32 and 0 (31 and 1),
  `offscreencanvas/context-lost` 2 and 0 (1 and 1), `context-lost-worker`
  5 and 0 (4 and 1). The pages that still fail are in the roadmap
  backlog.
- The Khronos pages `cube-incomplete-fbo`,
  `rendering-sampling-feedback-loop`, `tex-image-with-format-and-type`
  and `tex-image-and-sub-image-2d-with-array-buffer-view` of
  `conformance/` pass (they failed before); `premultiplyalpha-test` has
  2 failed checks of 85 (4 before).
- Khronos `conformance2/textures/misc`, on both renderers, as passed and
  failed checks (before in brackets; Chrome 159):
  `generate-mipmap-with-large-base-level` 5 and 0 (3 and 2; 5 and 0),
  `immutable-tex-render-feedback` 3265 and 0 (1625 and 1640; 3217 and
  48), `tex-mipmap-levels` 40 and 1 (the page stopped after 2 checks;
  41 and 0), `tex-base-level-bug` 7 and 1 (4 and 4; 8 and 0).
