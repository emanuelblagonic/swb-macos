# ADR 0183: WebGL extensions of both versions, `OffscreenCanvas`, workers

- Status: accepted (2026-12-24)
- Applies to: `crates/web/src/webgl`, `crates/web/src/canvas_offscreen.rs`,
  `crates/gpu-ipc`, `crates/gpu`, the worker code of `crates/engine`
- Amends: ADR 0180 section 6 (the eleven extensions of a WebGL 1
  context), ADR 0181 section 2 (the extension mechanism), ADR 0060
  section 10 (`OffscreenCanvas`), ADR 0057 section 1 (`OffscreenCanvas`
  and `requestAnimationFrame` in workers)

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
  level past the levels.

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
until their objects are collected. The sink ends a collected context at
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

## Known differences from Chrome

- `copyTexImage2D` and `copyTexSubImage2D` between a floating-point
  image and a normalized one are `INVALID_OPERATION` (OpenGL ES 3.0.6
  section 3.8.5); Chrome's WebGL 1 context copies.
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

## Tests

- `crates/engine/tests/webgl_complete.rs` runs the probe cases in swb
  with a GPU process and compares with Chrome's answers
  (`tests/data/webgl-complete-chrome-mac.json`), with a list of
  departures.
- `crates/web/tests/webgl_offscreen.rs`: section 2 with a recorder as
  the GPU process: one context for a canvas, the size, the reads, the
  transfer, the events, the context limit, and the end of a canvas that
  the script dropped (its context leaves the sink and the page's count).
- `crates/web/tests/webgl1.rs`: the cases of ADR 0180 with the new
  list, Chrome's class names and Chrome's rule for a canvas source (three
  departures are gone).
- `crates/swb/tests/gpu_process_levels.rs`: records with levels outside
  a storage, as a page process that does not clamp would send them.
- Unit tests of `gpu/src/execute/levels.rs`, `webgl1.rs`,
  `webgl1_textures.rs` and `formats.rs`.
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
