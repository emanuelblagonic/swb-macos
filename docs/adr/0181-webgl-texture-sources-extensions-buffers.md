# ADR 0181: WebGL 2 texture sources, extensions, pixel buffers, transform feedback

- Status: accepted (2026-12-24)
- Applies to: `crates/web/src/webgl`, `crates/web/src/canvas_bitmap.rs`,
  `crates/gpu-ipc`, `crates/gpu`, `crates/gl-ffi`, the media state of
  `crates/engine`
- Amends: ADR 0060 section 10 (the members and sources that were "not
  done")

## Context

ADR 0060 gave swb the WebGL 2 that one game needs, and its section 10
lists what was left out: every member that the game does not call sets
`INVALID_OPERATION` and warns once. ADR 0179 brought the same scope to
macOS. Pages of three.js need more: textures from `ImageBitmap` objects
(every glTF texture), from videos and from `OffscreenCanvas` objects;
extensions (float render targets first); pixel buffer objects; transform
feedback.

All behaviour of Chrome that this ADR names is measured in Chrome 159 on
macOS 26.4 (probe cases of `tools/probes/webgl-design.json`, named with
each rule). No source of another browser, of ANGLE, of Mesa or of an
engine was read (ADR 0021). The rules come from the WebGL 1 and WebGL 2
specifications, the extension specifications of the Khronos registry, and
OpenGL ES 3.0.6.

## 1. Texture sources

`TexImageSource` of `texImage2D`, `texSubImage2D`, `texImage3D` and
`texSubImage3D` is now `ImageBitmap or ImageData or HTMLImageElement or
HTMLCanvasElement or HTMLVideoElement or OffscreenCanvas`. swb has no
WebCodecs, so `VideoFrame` is not in the union (Chrome has it).

All sources share one path (`texture_bindings.rs`, `load_source`): a
source gives its size and a way to read a window of its pixels as RGBA8;
the checks, the unpack parameters, the conversion to the format and the
transfer are those of the image sources of ADR 0060 (M23 step 5b2). A
source that is not origin-clean throws a `SecurityError` and uploads
nothing (WebGL 1 section 5.14.8).

The source is checked first. A source without pixels (a video without a
frame, a closed bitmap, a canvas of width or height 0, an image that is
not complete) is `INVALID_VALUE` before every other check of the call:
before the target, the bound texture, the formats and the sizes (probe
case `source-check-order`; the sized forms of ADR 0060 checked the other
arguments first). Reading the source first costs nothing: a source keeps
its pixels where they are, and only the window of the upload is read,
after the checks.

### `ImageBitmap`

Rule (WebGL 1 section 5.14.8, measured in probe case `bitmap-sources`): a
bitmap has its own orientation and its own alpha state.
`UNPACK_FLIP_Y_WEBGL` and `UNPACK_PREMULTIPLY_ALPHA_WEBGL` do not apply to
it: the four combinations of the two flags upload the same pixels.

- A bitmap made with the default options uploads premultiplied pixels.
- A bitmap made with `premultiplyAlpha: 'none'` uploads straight pixels,
  and a pixel of alpha 0 keeps its color. Loaders depend on this: three.js
  makes every glTF texture with `premultiplyAlpha: 'none'` and
  `colorSpaceConversion: 'none'`, and a base color texture with a
  transparent pixel would get dark edges otherwise.
- `imageOrientation: 'flipY'` flips the rows when the bitmap is made.
- `colorSpaceConversion` changes nothing: swb converts no image to
  another color space.
- A closed bitmap is `INVALID_VALUE`.

A premultiplied pixmap cannot give back the color of a pixel of alpha 0,
and it rounds the colors of pixels with a small alpha. So a bitmap of
straight pixels keeps them next to its premultiplied pixmap
(`BitmapData::straight` in `canvas_bitmap.rs`): the pixmap serves
`drawImage` and the other readers as before, the straight bytes serve the
texture upload. An opaque bitmap keeps one set (the two are equal). Both
sets count in the canvas budget of the document.

Where the straight pixels come from:

| Source of `createImageBitmap` | Straight pixels |
|---|---|
| `Blob` (a PNG, JPEG, GIF, WebP or BMP file) | a second decode without the premultiplication (`swb_paint::decode_straight`) |
| `ImageData` | its bytes |
| `ImageBitmap` of straight pixels | its straight bytes |
| a crop of whole pixels, `imageOrientation` | the same crop and flip of the straight bytes |
| `HTMLImageElement`, a canvas, a video, a resize | the premultiplied pixels made straight: a pixel of alpha 0 is black |

The last row is a departure from Chrome for the `img` element and for a
resize (Chrome keeps the colors); a canvas gives black in Chrome too. The
engine's decoded image is premultiplied, and a resize runs on premultiplied
pixels. A loader that fetches the file and gives the `Blob` to
`createImageBitmap` (three.js `ImageBitmapLoader`) is not affected.

### `OffscreenCanvas`

An `OffscreenCanvas` with a 2D context uploads as an `HTMLCanvasElement`
does: its pixels are premultiplied, and the two unpack flags apply.
Without a context the call does nothing and sets no error (measured; the
texture stays as it was). A canvas of width or height 0 is
`INVALID_VALUE`.

### `HTMLVideoElement`

A video uploads the frame that it shows now, at the natural size of the
video (`videoWidth` x `videoHeight`), with or without a box, in or out of
the document (probe case `video-sources`). A video without a frame
(`readyState` below `HAVE_CURRENT_DATA`, a failed load) is
`INVALID_VALUE`. A frame is opaque, so `UNPACK_PREMULTIPLY_ALPHA_WEBGL`
has no effect; `UNPACK_FLIP_Y_WEBGL` applies.

The engine gives the frame through `EngineHost::video_pixels`. Two things
of the media pipeline (ADR 0047 section 6) matter:

- A video without a box converts no frame. The first read by a script
  marks the element (`Element::read_by_script`): it counts as painted from
  then on, so its frames are converted. For that first read a paused
  pipeline decodes the frame at its position again, and the call waits for
  it, at most 500 ms (`SCRIPT_FRAME_WAIT`). This is the only place where a
  script call waits for the media threads. Chrome gives the first frame in
  the same task as `loadeddata`; a page that makes a `VideoTexture` in that
  event would get an error otherwise.
- A playing pipeline is not asked to decode again (that is a seek, with a
  gap in the sound). The frames that it decoded before the first read have
  no pixels, so the reads of the next moments give the last frame that was
  converted, or `INVALID_VALUE` when none was. The frames that are decoded
  after the first read have pixels.
- The frame can have another size than the natural size (a stream whose
  pixels are not square, or a frame that the budget of retained frames
  reduced). The upload scales it to the natural size on a canvas of the
  document's budget.

Origin (HTML "CORS-same-origin" of a media resource). A media resource
is not one response: the byte source (`swb_net::media`) reads it with many
`Range` requests, and a server can redirect each of them on its own. So
the URL of one response does not say whose bytes the frames are made of:
a page's server could answer the first range itself and send the next one
to a file of another site. The rule is HTML's "verify a media response",
in the byte source (`crates/net/src/media/origin.rs`), for each response
before a byte of its body is read:

- The resource has an origin: that of its responses. A response of
  another origin than the earlier ones is refused when the page may not
  read it (an opaque response: a request without `crossorigin` that left
  the document's origin at any redirect). The resource fails; the bytes
  that it has stay playable. When the page may read the response (it
  passed the CORS check), the origins may mix.
- Whether the page may read every response is a fact of the resource that
  never goes back (`MediaHandle::cors_same_origin`): false from the first
  opaque response, and from a refused one. `Fetch::origin_clean` takes it;
  it also compares the URL of the first response with the origin of the
  document that reads, as for an image (`response_origin_clean`).
- Stricter than the standard in two places: a 200 response (a server that
  ignores `Range`) records its origin as a 206 does, and a refused
  response makes the resource unreadable for the page.
- A new load of the element is a new resource and starts clean. A `data:`
  URL has no requests and is the page's own; the packets of a
  `MediaSource` come from the page's buffers; a `file:` URL is never
  clean. A `blob:` URL of a `Blob` is not a media resource in swb (the
  load fails).

The frame that a script gets was decoded from bytes that were admitted
before, and the fact is read after the frame is taken, so a frame is
never cleaner than its bytes. An `ImageBitmap` or a canvas keeps the
answer of the moment when it took the frame.

`drawImage` of Canvas 2D and `createImageBitmap` take the same frame (a
video drew nothing before). A video that is not origin-clean taints the
canvas.

Without the feature `media` a video never has a frame: every upload is
`INVALID_VALUE`.

## 2. Extensions

### The mechanism

`swb_gpu_ipc::Extension` is the closed list of the extensions that swb
knows (21 names), and `ExtensionSet` a set of them. Three sets exist:

- **What the driver serves.** The GPU process finds it out once, when it
  starts (`crates/gpu/src/extensions.rs`), and sends it in `Ready` with
  the largest anisotropy. A name in the driver's extension string is not
  enough: the process makes a texture of each format and asks whether a
  framebuffer with it is complete, and uploads one block of zeros of one
  format of each compressed family. On macOS (OpenGL 4.1 core) the
  filtering of 32-bit floats, blending into them and the depth clamp are
  core. On Linux (OpenGL ES 3.0) the driver's extension string names them
  (`GL_OES_texture_float_linear`, `GL_EXT_float_blend`,
  `GL_EXT_depth_clamp`).
- **What a context offers** (`getSupportedExtensions`): the driver's set
  and the four extensions that are the browser's own
  (`WEBGL_lose_context`, `WEBGL_debug_renderer_info`,
  `WEBGL_debug_shaders`, `KHR_parallel_shader_compile`), by the version of
  the context: `OES_texture_float`, `OES_texture_half_float`,
  `OES_texture_half_float_linear` and `WEBGL_color_buffer_float` are
  names of WebGL 1 only, `EXT_color_buffer_float` and `EXT_texture_norm16`
  of WebGL 2 only (`offered` in `crates/web/src/webgl/extensions.rs`). A
  context knows its version (`Context::webgl_version`).
- **What the page enabled** (`Context::extensions`): an extension is off
  until `getExtension` returns its object (WebGL 1 section 5.14.14).

`getExtension` compares the name without regard to ASCII case, gives the
same object on each call, and null for a name that the context does not
offer and on a lost context. `EXT_color_buffer_float` enables
`EXT_float_blend` with it. The objects are instances of interfaces without
an interface object (`[LegacyNoInterfaceObject]`, new in the generator)
with Chrome's class strings (`crates/web/idl/webgl-extensions.idl`). An
object keeps its context alive. After a restore of the context the page
gets new objects, and the object of `WEBGL_lose_context` stays the same.

Every enum of an extension is a member of the protocol's closed enums and
names its extension (`SizedFormat::extension`,
`RenderbufferFormat::extensions`, `CompressedFormat::extension`,
`Capability::DepthClamp`, `TextureParameter::MaxAnisotropy`). The browser
side looks an enum up through the context (`Context::sized_format`,
`internal_format`, `renderbuffer_format`, `compressed_format`,
`capability`, `texture_parameter_name`): while the extension is off the
enum is `INVALID_ENUM`, as on a context without it. The GPU process does
not know what a page enabled, and does not need to: it refuses a command
with an enum of an extension that the driver does not serve
(`Command::extensions`; the context is lost for a bad command), so the
driver never sees an enum that it does not have.

### What each extension does

| Extension | Effect |
|---|---|
| `EXT_color_buffer_float` | R16F, RG16F, RGBA16F, R32F, RG32F, RGBA32F and R11F_G11F_B10F are color-renderable (textures and renderbuffers); `readPixels` takes `RGBA` with `FLOAT`. Without it a framebuffer with such an attachment is `FRAMEBUFFER_INCOMPLETE_ATTACHMENT`. |
| `EXT_color_buffer_half_float` | The same for the three 16-bit float formats. |
| `OES_texture_float_linear` | The 32-bit float formats are filterable (`generateMipmap` takes them). |
| `EXT_float_blend` | A draw with blending into a 32-bit float attachment. Without it the draw is `INVALID_OPERATION`. |
| `EXT_texture_filter_anisotropic` | `TEXTURE_MAX_ANISOTROPY_EXT` of textures and samplers, `MAX_TEXTURE_MAX_ANISOTROPY_EXT`. A value below 1 or above the maximum is `INVALID_VALUE`, as in Chrome. The GPU process limits the value to the driver's maximum again. |
| `EXT_texture_norm16` | The eight 16-bit normalized formats; R16, RG16 and RGBA16 are color-renderable and renderbuffer formats; `readPixels` takes `RGBA` with `UNSIGNED_SHORT` from them. |
| `WEBGL_compressed_texture_s3tc`, `_s3tc_srgb`, `EXT_texture_compression_rgtc`, `_bptc`, `WEBGL_compressed_texture_etc`, `_astc` | The formats of the family in `compressedTexImage2D/3D`, `compressedTexSubImage2D/3D`, `texStorage2D/3D` and `COMPRESSED_TEXTURE_FORMATS`. Only where the driver decodes them: swb decodes nothing in software. |
| `EXT_depth_clamp` | The capability `DEPTH_CLAMP_EXT`. |
| `WEBGL_lose_context` | `loseContext` loses the context as the GPU process does, but the context is not restored by itself: `restoreContext` restores it, and only after a `webglcontextlost` event that the page canceled. Every other call of the two is `INVALID_OPERATION`. |
| `WEBGL_debug_renderer_info` | `UNMASKED_VENDOR_WEBGL` and `UNMASKED_RENDERER_WEBGL` are the strings of `VENDOR` and `RENDERER` ("WebKit", "WebKit WebGL"): no name of a driver or a GPU leaves the browser (ADR 0060 section 10). |
| `WEBGL_debug_shaders` | `getTranslatedShaderSource` gives the source of the page for a shader that compiled, and the empty string for another. The text that swb gives the driver stays inside. |
| `KHR_parallel_shader_compile` | `COMPLETION_STATUS_KHR` is always true: the checker compiles in the call (ADR 0061). |

On both Apple renderers (the GPU of an M1 Max and the software renderer)
a context offers 14 extensions: every row of the table but BPTC, ETC and
ASTC, which Apple's OpenGL does not decode.

### Compressed textures

The browser side checks a compressed call in Chrome's order (probe cases
`ext-compressed`, `ext-compressed-2`): the target, the format, the level
and the size against the limits, the border, the block rule of the family,
the data length, and for a region the image, its format and the place.
The block rules: an image of S3TC, S3TC sRGB, RGTC and BPTC has a size of
whole blocks at level 0 (`(size << level) % 4 == 0`), ETC and ASTC take
every size; a region starts at a block and ends at a block or at the edge
of the image; a 3D texture takes BPTC and ASTC only. `texImage2D` with a
compressed internal format and `copyTexSubImage2D` into a compressed image
are `INVALID_OPERATION`. A compressed image over 64 MiB is `OUT_OF_MEMORY`.
The bytes of the images are part of the page's WebGL memory (ADR 0060
section 6).

The GPU process does not trust these checks. It keeps its own record of
the compressed images of each texture (`crates/gpu/src/execute/
compressed.rs`: format and size of each level) and checks every command
again before the driver sees it: a bound texture, the size against the
driver's limits, the block rule, the data length, and for a region that
the level is a compressed image of the same format that contains it. A
command that fails loses its context. `swb-gl-ffi` checks the data length
against the block size once more (`crates/gl-ffi/src/compressed.rs`),
because the driver reads `imageSize` bytes from the pointer. The block
sizes are in two tables (protocol and GL layer; neither crate depends on
the other); a test of `swb-gpu` compares them for all 54 formats.

`texStorage2D/3D` with a compressed format becomes the command
`CompressedTexStorage`. The GPU process fills every level with blocks of
zeros: the content of new storage is otherwise whatever the driver's
memory holds.

## Known differences from Chrome

- No `VideoFrame` (no WebCodecs).
- A playing video without a box, at the first reads: an older frame, or
  `INVALID_VALUE` (section 1).
- `createImageBitmap` of an `img` element or with a resize, and
  `premultiplyAlpha: 'none'`: the pixels of alpha 0 are black (section 1).
- A `texSubImage3D` call whose region is outside the texture and larger
  than the source: swb reports `INVALID_VALUE` (the texture is checked
  first), Chrome `INVALID_OPERATION`.
- Chrome 159 offers 37 extensions on this Mac, swb 14. Left out: BPTC,
  ETC, ASTC, ETC1 and PVRTC textures (Chrome decodes them itself);
  `EXT_disjoint_timer_query_webgl2` (a timer for attacks);
  `OVR_multiview2`; the extensions that change the shading language
  (`WEBGL_clip_cull_distance`, `WEBGL_blend_func_extended`,
  `EXT_conservative_depth`, `OES_sample_variables`,
  `OES_shader_multisample_interpolation`,
  `NV_shader_noperspective_interpolation`,
  `WEBGL_shader_pixel_local_storage`) and `WEBGL_multi_draw`
  (`gl_DrawID`), which need the shader checker; `OES_draw_buffers_indexed`;
  `WEBGL_polygon_mode`, `WEBGL_provoking_vertex`, `EXT_clip_control`,
  `EXT_polygon_offset_clamp`, `WEBGL_stencil_texturing`,
  `WEBGL_render_shared_exponent`, `EXT_render_snorm`,
  `EXT_texture_mirror_clamp_to_edge` (nobody asked for them yet). The
  test `webgl_chrome_mac.rs` has the list with a reason for each.
- The 16-bit normalized formats need `EXT_texture_norm16`, as its
  specification says. Chrome's `texStorage2D` takes them without it.
  Uploads of images, canvases and videos into these formats, and
  `copyTexImage2D` with them, are not done.
- A 32-bit float texture with a `LINEAR` filter and without
  `OES_texture_float_linear` is filtered (OpenGL 4.1 filters every float
  format). In Chrome it is incomplete and samples opaque black.
- `getTranslatedShaderSource` gives the page's source, and
  `getSupportedProfiles` of ASTC only `ldr`.

## Tests

- `crates/engine/tests/webgl_chrome_mac.rs`: the probe cases of this ADR
  against Chrome's answers on macOS
  (`tests/data/webgl-chrome-mac.json`), with a list of departures as in
  `webgl.rs`. The cases read back what they upload, so the answers do not
  depend on the renderer.
- The extensions: `crates/web/src/webgl/tests_extensions.rs` (against a
  recorder: the state before and after `getExtension`, the compressed
  calls and their records, the states of `WEBGL_lose_context`),
  `crates/gpu/src/extensions.rs` and `execute/compressed.rs` (the
  decisions, the block tables, the record of the images),
  `crates/swb/tests/gpu_process_compressed.rs` (the real GPU process:
  what `Ready` names, compressed images and storage, and 15 bad commands
  that each lose their context and nothing else), the hostile messages of
  `crates/gpu-ipc/tests/codec.rs`, and five probe cases in
  `webgl_chrome_mac.rs` (macOS only: the list follows the driver).
- Unit tests of the straight pixels (`canvas_bitmap.rs`,
  `swb_paint::decode_straight`).
- The origins of a video's ranges: `crates/net/src/media/origin.rs` (the
  rule), `crates/net/src/media/tests.rs` (a later range that a server
  redirects to another origin, the reverse order, CORS responses of two
  origins; against the local test server), `crates/engine/tests/
  media_origin.rs` (every way of Canvas 2D, `ImageBitmap` and
  `OffscreenCanvas` to the pixels of such a video throws a
  `SecurityError`; a new load, a `data:` URL and a `MediaSource` are
  readable) and `webgl_chrome_mac.rs` (the uploads of such a video and of
  what was made of it).
