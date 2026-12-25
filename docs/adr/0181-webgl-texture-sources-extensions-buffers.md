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
| `HTMLImageElement` | a second decode of the file (see below) |
| a canvas, a video, a resize | the premultiplied pixels made straight: a pixel of alpha 0 is black |

The last row is a departure from Chrome for a resize (Chrome keeps the
colors); a canvas gives black in Chrome too. A resize runs on premultiplied
pixels.

### Straight pixels of an `HTMLImageElement`

The engine keeps the decoded image of an `img` element premultiplied. Chrome
uploads the colors of the file when `UNPACK_PREMULTIPLY_ALPHA_WEBGL` is
false (the default), also those under alpha 0. So a decoded image that loses
colors in the premultiplication keeps its file (`DecodedImage` in
`crates/paint/src/image.rs`), and such an upload, or a bitmap with
`premultiplyAlpha: 'none'`, decodes the file again without it
(`EngineHost::image_straight`). Most images have no such pixel and keep
nothing. A file that is larger than the pixels is not kept. The kept files
count in the budget of the document's images. The document remembers one
straight decode, of at most 16 MiB: a page often uploads an image to more
than one level or texture. An AVIF image is not decoded again.

### `OffscreenCanvas`

An `OffscreenCanvas` with a 2D context uploads as an `HTMLCanvasElement`
does: its pixels are premultiplied, and the two unpack flags apply.
Without a context the call does nothing and sets no error (measured; the
texture stays as it was). A canvas of width or height 0 is
`INVALID_VALUE`.

### `HTMLVideoElement`

A video uploads the frame that it shows now, with or without a box, in or out
of the document (probe case `video-sources`). The texture has the size of the
decoded frame. That is not the natural size (`videoWidth` x `videoHeight`) of
a video whose pixels are not square; `drawImage` and an `ImageBitmap` have
the natural size (Chrome 159; the Khronos page `npot-video-sizing.html`). A
video without a frame
(`readyState` below `HAVE_CURRENT_DATA`, a failed load) is
`INVALID_VALUE`. A frame is opaque, so `UNPACK_PREMULTIPLY_ALPHA_WEBGL`
has no effect; `UNPACK_FLIP_Y_WEBGL` applies.

The engine gives the frame through `EngineHost::video_pixels`. Two things
of the media pipeline (ADR 0047 section 6) matter:

- A video without a box converts no frame, unless a script of the document
  made a canvas or a bitmap: then the video is a likely source and converts
  its frames (`DocumentState::media_canvas_made`), so that a playing video
  has a frame at its first upload. Otherwise the first read by a script
  marks the element (`Element::read_by_script`): it counts as painted from
  then on, so its frames are converted. For that first read a paused
  pipeline decodes the frame at its position again, and the call waits for
  it, at most 500 ms (`SCRIPT_FRAME_WAIT`). This is the only place where a
  script call waits for the media threads. Chrome gives the first frame in
  the same task as `loadeddata`; a page that makes a `VideoTexture` in that
  event would get an error otherwise. The wait holds the page's thread,
  and the frame of a download that stalls does not come. So only the
  first read of an element waits, and the waits of all elements of a page
  take at most 500 ms in 2 s together (`ScriptWaits` in
  `crates/engine/src/media/frames.rs`); a read that may not wait finds no
  frame, as before the first one is decoded.
- A playing video that has no converted frame at its first read (the page
  made its first canvas while the video played) decodes the frame at its
  position again too (`Pipeline::refresh_playing_frame`). That is a seek
  without events; it makes a short gap in the sound, and `waiting` can come
  once. A live stream cannot do it: its reads give `INVALID_VALUE` until the
  next frame is converted.
- The budget of retained frames can reduce a frame. The upload scales it back
  to the size of the decoded frame on a canvas of the document's budget.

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
  context knows its version (`Context::webgl_version`). For version 1
  this table is only prepared: the contexts of this ADR are WebGL 2
  contexts, and no check of a WebGL 1 call reads the extensions of this
  table yet (the float texture types, the half float type enum of
  `OES_texture_half_float`, float color buffers). The WebGL 1 context
  came with its own table of the extensions whose features WebGL 2 has
  (`webgl1_extensions.rs`); ADR 0183 joins the two tables and makes the
  version 1 names of this one work.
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
| `KHR_parallel_shader_compile` | `COMPLETION_STATUS_KHR` is always true: the checker compiles in the call (ADR 0061). It is also true on a lost context, with or without the extension (Chrome 159, measured), so that a page that waits for it ends. |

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
the images of each texture (`crates/gpu/src/execute/compressed.rs`: the
format and size of each compressed level, and the size of the others) and
checks every command again before the driver sees it: a bound texture,
the size against the driver's limits, the block rule, the data length,
and for a region that the level is a compressed image of the same format
that contains it. A command that fails loses its context. The record of
a compressed image stands for an image of the driver, so every command
that changes an image changes the record: `TexImage`, `TexStorage*` and
`GenerateMipmap` (the levels of its chain, from the base level's size
to `TEXTURE_MAX_LEVEL`) put images of pixels in its place. A texture
with immutable storage takes no second storage and no new image: the
driver refuses them, so the record does not change. The browser sends
none of these. The process loses the context for the compressed ones and
for mipmaps of a compressed base image (which desktop OpenGL would
make); the driver's error for the others goes to the page, as every
driver error does. `swb-gl-ffi` checks the data length
against the block size once more (`crates/gl-ffi/src/compressed.rs`),
because the driver reads `imageSize` bytes from the pointer. The block
sizes are in two tables (protocol and GL layer; neither crate depends on
the other); a test of `swb-gpu` compares them for all 54 formats.

`texStorage2D/3D` with a compressed format becomes the command
`CompressedTexStorage`. The GPU process fills every level with blocks of
zeros: the content of new storage is otherwise whatever the driver's
memory holds.

## 3. Pixel buffer objects

A buffer bound to `PIXEL_PACK_BUFFER` takes the pixels of `readPixels`; a
buffer bound to `PIXEL_UNPACK_BUFFER` gives the pixels of `texImage2D`,
`texSubImage2D`, `texImage3D`, `texSubImage3D` and of the four
`compressedTex*` calls. Pages use the first for reads that do not block:
`readPixels` into a buffer, `fenceSync`, and `getBufferSubData` when the
sync object is signaled.

### The rules of the browser side

The two targets take the buffers that `ARRAY_BUFFER` takes: a buffer that
was bound to `ELEMENT_ARRAY_BUFFER` is `INVALID_OPERATION`, and the
reverse (WebGL 2, "Buffer Object Binding"). `getParameter` answers
`PIXEL_PACK_BUFFER_BINDING` and `PIXEL_UNPACK_BUFFER_BINDING`;
`deleteBuffer` unbinds.

The form of a call must match the binding (WebGL 2, "Texture objects" and
"Reading back pixels"), and the order of the errors is Chrome's (probe
case `pbo`):

- `texImage*` and `texSubImage*` with an offset: the target
  (`INVALID_ENUM`), no buffer at `PIXEL_UNPACK_BUFFER`
  (`INVALID_OPERATION`), a negative offset (`INVALID_VALUE`), then the
  checks of the other forms, then `UNPACK_FLIP_Y_WEBGL` or
  `UNPACK_PREMULTIPLY_ALPHA_WEBGL` set, an offset that is not a multiple
  of the size of the type, and a transfer that does not end inside the
  buffer (`INVALID_OPERATION` each).
- The forms with a view, `null` or an image, while a buffer is bound to
  `PIXEL_UNPACK_BUFFER`: `INVALID_OPERATION` before every other check,
  also before the check of an image source without pixels (probe case
  `pbo-2`).
- `readPixels` with an offset: a negative offset (`INVALID_VALUE`), no
  buffer at `PIXEL_PACK_BUFFER` (`INVALID_OPERATION`), the checks of the
  other form, then the multiple of the type and the end inside the buffer
  (`INVALID_OPERATION`). The form with a view while a buffer is bound:
  `INVALID_OPERATION` first.
- `compressedTex*`: the form against the binding (`INVALID_OPERATION`)
  first, then the checks of section 2; `imageSize` that is not the bytes
  of the blocks is `INVALID_VALUE`; a negative offset and a range that
  does not end inside the buffer are `INVALID_OPERATION`. The pixel store
  parameters do not apply to compressed data.

The bytes of a transfer are those of OpenGL ES 3.0.6 §3.7.2.1 with the
pixel store parameters: the row length, the image height, the three skips
and the alignment (`crates/web/src/webgl/uploads.rs` and `reads.rs`,
shared with the forms that take a view). The range is checked against the
browser's record of the buffer's size.

The constraints of the pixel store parameters (WebGL 2, "Pixel store
parameter constraints") hold for every transfer with pixels, in both
directions (`uploads.rs`, `store_takes`): the skipped pixels and the
width are within the row length, and for a 3D upload the skipped rows and
the height within the image height; else `INVALID_OPERATION`. A row
length or an image height of 0 is the width or the height of the
transfer, so skipped pixels need a row length (Chrome, probe case
`pbo-2`; before, swb took 0 as "no constraint", and `readPixels` did not
check). The form with `null` has no pixels and no constraint.

A `readPixels` rectangle that is partly outside the read framebuffer
writes only the pixels inside; the bytes of the others stay as they were
(WebGL 1, "Reading Pixels Outside the Framebuffer"). The check of the
range uses the whole rectangle. The command carries the part inside, with
pack parameters that put each pixel where the whole rectangle has it: the
row length of the whole rectangle (or the page's), and the skips
increased by the columns and rows that were cut off. A rectangle with no
pixel inside sends no command.

### The formats of `readPixels`

Both forms of `readPixels` take the same pairs of `format` and `type`
(probe case `read-formats`, all color-renderable formats). A format or
type that only uploads have (`LUMINANCE`, `LUMINANCE_ALPHA`,
`DEPTH_COMPONENT`, `DEPTH_STENCIL`, `UNSIGNED_INT_24_8`,
`FLOAT_32_UNSIGNED_INT_24_8_REV`) is `INVALID_ENUM`; another pair that
the read buffer does not take is `INVALID_OPERATION`. A read buffer takes
the pair of OpenGL ES 3.0.6 §4.3.2 for its class and its own pair, which
`IMPLEMENTATION_COLOR_READ_FORMAT` and `_TYPE` name. The own pair is
Chrome's: the components and the type of the format (`RED_INTEGER` with
`UNSIGNED_BYTE` for `R8UI`, `RGB` with `UNSIGNED_SHORT_5_6_5` for
`RGB565`, ...). Before, an integer format named `RGBA` with
`UNSIGNED_BYTE`, which `readPixels` then refused. The view of a read has
the type of `type` (`BYTE`: `Int8Array`, `SHORT`: `Int16Array`, the
packed 16-bit types: `Uint16Array`).

A renderbuffer of a floating-point format is a complete color attachment
with `EXT_color_buffer_float` (or the half-float one), as a texture is:
section 2 missed the renderbuffer.

### The commands and the GPU process

Five commands (`crates/gpu-ipc/src/command/ext.rs`, operations 131 to
135): `PackPixels`, `UnpackImage`, `UnpackSubImage`,
`UnpackCompressedImage`, `UnpackCompressedSubImage`. Each has an offset
of 64 bits (at most 2^53) in place of data. `BufferTarget` has the two
targets.

The GPU process does not trust the browser's record. Every transfer is
checked again where the driver call is made, in `swb-gl-ffi`
(`crates/gl-ffi/src/pixel_buffers.rs`): the layer computes the bytes of
the transfer from the sizes, the format, the type and the pixel store
parameters of the command (`pixels.rs`, as for a transfer from memory; the
blocks for a compressed image), asks the driver for the size of the
buffer (`glGetBufferParameteri64v`), and refuses a transfer that does not
end inside it, or that has no buffer. A refusal ends the context as a bad
command. OpenGL makes the driver answer such a transfer with
`INVALID_OPERATION`, but Apple's OpenGL 4.1 has no robust buffer access
(ADR 0179 section 5), so the layer does not rely on the driver here. On
macOS the size is also not more than the size that the bounds of draws
have for the buffer. The process itself (`crates/gpu/src/execute/
pixel_buffers.rs`) checks the sizes against the driver's limits and that
the offset is a multiple of the size of the type; the compressed commands
get the checks of section 2 on the process's record of the images.

With a buffer bound to a pixel buffer target, the driver takes the
pointer of every pixel transfer as an offset. So that a pointer is never
taken for the wrong kind, the layer keeps one rule: outside a function of
the layer the driver has no buffer bound to either target. `bind_buffer`
of these targets is recorded only. A function that needs the buffer
(`bufferData`, `bufferSubData`, `copyBufferSubData` with such a target,
and the transfers) binds it, calls the driver and unbinds it. An upload
from memory and the reads of the browser (`readPixels` into a view, the
frame of a present) therefore never see a buffer.

The bytes of a transfer end with the last pixel of the last row; no
padding follows it. Apple's driver wants the padding of that row inside
the buffer too and answers `INVALID_OPERATION` when the buffer ends
before it (measured on both renderers; a page that fills a buffer with
exactly its pixels is common). The layer gives the driver such a
transfer in parts: the images before the last one, the rows of the last
image before its last row, and the last row alone with an alignment of 1.
Each part is a transfer of the layer with its own check, and the padding
of each part ends inside the buffer. The layer refuses a transfer from a
buffer whose row length or image height is under the transfer's (the
constraint above; its rows would overlap), so the parts are the same
bytes as the whole.

On macOS the driver does not read the pixel unpack buffer for an upload
at all. Apple's accelerated renderer gives the texture other bytes than
the buffer has (zeros, or the bytes of an earlier store) when it converts
the pixels of the upload itself (`RGB` bytes, floats for a half float
format) and the store of the buffer was made without data and then
written with `glBufferSubData`. That is `bufferData(target, size, usage)`
with `bufferSubData` of a page, and since ADR 0180 every `bufferData`
whose size is not a multiple of 16 bytes (the padded storage makes the
same driver calls). A read of the buffer through a mapping gives the
right bytes, and Apple's software renderer does not have the fault. So
the layer reads the checked bytes of the transfer out of the buffer
through a mapping (`glMapBufferRange`, as `getBufferSubData` does) and
gives them to the driver as client memory, for the uploads of images and
of compressed images (`GlContext::unpack_copy`, `buffer_bytes`). The cost
is one copy of the transfer. The parts above remain for a pack on macOS
and for uploads on Linux. The fault showed on the merged code of this
ADR and ADR 0180, in the Khronos page `conformance2/textures/misc/
tex-unpack-params.html`: 22 to 48 of its 985 checks failed on the
accelerated renderer, another number in each run. The checks run on the
software renderer and cannot show it; the driver test
`an_upload_reads_the_bytes_that_sub_data_wrote` fails without the copy
in a run by hand on the GPU (`SWB_WEBGL_RENDERER=accelerated`,
`SWB_DRIVER_TESTS_ON_GPU=1`).

A pack writes into a buffer, so on macOS it tells the bounds of draws
(`mac/bounds.rs`) that the bytes of the buffer changed, as `bufferSubData`
does. A page cannot bind a pixel buffer to `ELEMENT_ARRAY_BUFFER` (the
browser refuses it), but the GPU process does not rely on that either: a
test packs a pixel over the indices of an element array buffer, and the
next draw is checked with the new index.

A compressed image that comes from a buffer counts in the page's WebGL
memory as one from a view does. A pixel buffer is a buffer like any
other in the budget (ADR 0060 section 6).

## 4. Transform feedback

A program captures outputs of its vertex shader into buffers:
`transformFeedbackVaryings` names them, `bindBufferBase` and
`bindBufferRange` with `TRANSFORM_FEEDBACK_BUFFER` give the buffers, and
the draws between `beginTransformFeedback` and `endTransformFeedback`
write them. Pages use it for particle systems and for skinning on the
GPU. All 10 members and `getIndexedParameter` for the three names of
transform feedback are done.

The danger is the write. OpenGL ES refuses a draw that would write more
than the buffers hold. Desktop OpenGL does not: it drops what does not
fit, and Apple's OpenGL 4.1 has no robust buffer access (ADR 0179 section
5). So no layer relies on the driver for the limit: the browser side
computes the room before each draw, and `swb-gl-ffi` computes it again
with its own numbers.

### The rules of the browser side

The error codes and their order are Chrome's (probe cases `tf`, `tf-2`
and `tf-3`), where OpenGL ES 3.0.6 §2.15 and WebGL 2 §3.7.15 and §5.1
leave a choice.

- **Objects.** A context has its own transform feedback object, bound
  when `TRANSFORM_FEEDBACK_BINDING` is `null`. The four indexed binding
  points belong to the object; the generic binding point
  `TRANSFORM_FEEDBACK_BUFFER` belongs to the context, and `bindBuffer`,
  `bindBufferBase` and `bindBufferRange` set it. An object that captures
  (also while paused) is not deleted and its points do not change
  (`INVALID_OPERATION`); an object that captures and is not paused cannot
  be unbound.
- **Binding points.** A range has a size above 0, and an offset and a
  size that are multiples of 4 (`INVALID_VALUE`). It may end after the
  buffer. An element array buffer is refused (the buffer type rule of
  WebGL 2 §6.1), and a buffer that was at a transform feedback point is
  no element array buffer after that.
- **Outputs.** The names take effect at the next link; a link that
  passed gives `TRANSFORM_FEEDBACK_VARYINGS` and
  `getTransformFeedbackVarying`. A link fails when a name is no output of
  the vertex shader, is there twice, is an array, an array element or a
  struct, is `gl_Position` or `gl_PointSize` and the shader does not use
  it, or is a `gl_` name of desktop OpenGL (`gl_NextBuffer`,
  `gl_SkipComponents1`); when one output has more than 4 components in
  the separate mode; and when all have more than 64 components in the
  interleaved mode. The shader checker (ADR 0061) has the types, so the
  browser answers the queries from its own tables and the driver is not
  asked.
- **Captures.** `beginTransformFeedback` needs a program that captures,
  a buffer at each point that the program writes, and no buffer at two
  points. While a capture runs and is not paused, the program in use
  cannot change (`useProgram`) and cannot be linked. A paused capture
  keeps its program: another may be in use, but not at the resume.
- **Draws.** While a capture runs and is not paused: the mode of a draw
  is that of the begin, a draw with indices is refused, and a draw that
  would write past the room of a point is refused and writes nothing. The
  room of a point is the range of its binding, cut at the end of the
  buffer. A draw captures whole primitives only, for each instance.
- **A buffer in two roles.** A buffer at a point of the bound transform
  feedback object that is also bound to another kind of binding point
  (`ARRAY_BUFFER`, an attribute of the bound vertex array object, a pixel
  buffer target, a copy target, the generic binding or a binding point
  of `UNIFORM_BUFFER`) is not read or written:
  `bufferData`, `bufferSubData`, `getBufferSubData`, `copyBufferSubData`,
  `readPixels` into it and uploads from it give `INVALID_OPERATION`. A
  draw is refused when an enabled attribute or a uniform block of the
  program reads a buffer of a point of the bound object, and during a
  capture when any buffer of the object is so bound. A buffer of any
  capture that runs (also paused, also of an object that is not bound) is
  not read or written through any target.
- **Uniform buffers (ADR 0180).** `bindBufferBase`, `bindBufferRange` and
  `getIndexedParameter` choose by the target or the name: transform
  feedback here, `UNIFORM_BUFFER` in `uniform_buffers.rs`, anything else
  `INVALID_ENUM`. The two kinds of binding points are independent: a bind
  of a uniform binding point is no error during a capture, the begin of a
  capture is no error with a buffer in two roles (its draws are), and a
  deleted buffer leaves the uniform binding points and the points of the
  bound transform feedback object (probe case `tf-uniform-buffers`: all
  73 rows equal Chrome's).
- **WebGL 1.** A context of version 1 has no transform feedback and no
  pixel buffers: its interface has none of the members, and the filter
  of ADR 0180 section 6 answers the names, the targets and
  `RASTERIZER_DISCARD` with `INVALID_ENUM` before the shared code sees
  them (probe case `webgl1-newer`).

A draw that the browser accepts counts its vertices in the browser's
shadow. The GPU process can skip a draw that the browser counted (a
vertex range that fails the bounds of ADR 0179, a program that the driver
did not link): the browser's count is then above the driver's, never
below it, so the browser refuses a draw early, never late. On macOS
the browser checks the sizes of the arrays itself (ADR 0180 section 6),
before the checks of the capture: it refuses a draw past its arrays at
the call and counts nothing for it.

### The commands and the GPU process

Nine commands (`FeedbackCommand`, opcodes 136 to 144 of the extension
range): create, delete, bind, bind a buffer to a point (with a range or
without), begin, end, pause, resume, and the names of the outputs. The
decoder checks the index of a point, the range (multiples of 4, a size
above 0), the mode, and the names: at most 64, each a GLSL identifier of
at most 256 bytes, none twice, and of the `gl_` names only `gl_Position`
and `gl_PointSize`. The names are those of the emitted shader (`_uv` for
the page's `v`, ADR 0061 section 5), and the browser sends them directly
before the link.

`swb-gl-ffi` keeps the state of every capture (module
`transform_feedback`):

- A bind of a buffer to a point is recorded only. The driver gets the
  bindings when a capture begins: each point that the program writes, as
  a range that ends inside the buffer. When the capture ends the driver's
  points have no buffer again. So outside a capture the driver has no
  buffer bound for transform feedback, and a deleted buffer cannot stay
  in the driver's state.
- At the begin the layer asks the driver what the program captures
  (`glGetTransformFeedbackVarying`) and computes the bytes of a vertex at
  each point. Before each draw it computes the vertices that the draw
  writes and refuses the draw that does not fit, a draw of another mode,
  a draw with indices, and a draw that reads a buffer that it writes.
- While a buffer is in a capture, `glBufferData` on it is refused, the
  program is not linked again and a deleted program lives until the end.
  A deleted buffer ends the capture in the driver: the object still
  captures for the caller, but no draw can write.
- The GPU process uses no program when the driver did not link the one
  that the page uses (ADR 0061). A capture then runs in the layer only
  and the draws are skipped.
- On macOS each draw that captured tells the bounds of draws
  (`mac/bounds.rs`) that the bytes of its buffers changed: the index
  maxima of such a buffer are computed again before it is used as an
  element array buffer. A page cannot bind a buffer of both kinds, but
  the GPU process does not rely on the browser for that.
- On macOS the layer keeps the page's uniform binding points
  (ADR 0180), and a draw that captures into a buffer of such a point is
  refused: a uniform block could read what the draw writes. The room of
  a capture is the size that the page gave the buffer, not the padded
  storage of ADR 0180, so a capture never writes into the padding.

A refusal of the layer ends the context (`BadCommand`): the browser
checked the same rule before it sent the command.

OpenGL 4.1 has transform feedback objects with pause and resume in its
core, so nothing is emulated. Measured on both Apple renderers: a paused
capture writes nothing and the next draw after the resume continues
where the capture stopped; `TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN` counts
the primitives of the draws that were not paused.

A paused capture can end while another program, or none, is in use (also by
the delete of one of its buffers). Apple's drivers do not take that: the
software renderer reads through a null pointer, which ended the GPU process
of all pages, and the accelerated one keeps the capture. So the layer puts
the program of the capture in use for `glEndTransformFeedback` and then the
other program again. For that it keeps the delete of a program from the
driver while the program is in use or in a capture (found by a review,
2026-12-24; driver tests on both renderers).

The transform feedback objects count in the page's object budget (65,536
for each context, as the other object kinds).

## 5. The storage and the color space of the drawing buffer

`drawingBufferStorage(sizedFormat, width, height)` gives the drawing
buffer a size that is not the canvas's and a color format (WebGL 1 "The
Drawing Buffer"). The rules and their order are measured in Chrome
(probe case `storage`); the code is `web/src/webgl/drawing_storage.rs`:

1. A side of 0 or over `MAX_VIEWPORT_DIMS`: `INVALID_VALUE`.
2. A context without alpha: `INVALID_OPERATION`. Its drawing buffer stays
   `RGB8`, which `drawingBufferFormat` answers now (before: `RGBA8`).
3. A format outside `RGBA8` and `SRGB8_ALPHA8`: `INVALID_ENUM`. `RGBA16F`
   is a third format while `EXT_color_buffer_half_float` or
   `EXT_color_buffer_float` is enabled.

The call gives a new, cleared buffer, also when neither the size nor the
format changes. The viewport, the scissor box and the size of the canvas
stay. When the canvas gets another width or height afterwards, the
drawing buffer takes the size of the canvas and keeps its format; a set
of the size that the canvas has changes nothing. On a lost context the
call does nothing, and `drawingBufferWidth`, `drawingBufferHeight` and
`drawingBufferFormat` are 0.

The memory rule of ADR 0060 section 6 holds: the buffer is charged to
the page as at a resize, and an `RGBA16F` buffer costs 4 more bytes for
each sample and for the resolve target. A buffer that the page's budget
or the area bound of a drawing buffer does not hold becomes smaller, by
the rule of a resize by the canvas: the sides keep their ratio, and
`drawingBufferWidth` and `drawingBufferHeight` give the real size. Only
when not one pixel fits is the call `OUT_OF_MEMORY`, and the old buffer
stays. (Until section 6 such a call was `OUT_OF_MEMORY` always. WebGL 1.0
§2.2 does not promise the size that a page asks for, and the conformance
test `conformance2/canvas/drawingbuffer-storage-test` wants no error for
`MAX_RENDERBUFFER_SIZE` on both sides and a size that is not larger. In
Chrome 159 that call gave the whole size in one context and
`INVALID_OPERATION` in another one of the same page: the answer follows
the memory of the machine, so no probe case records it.)

The command is `ExtCommand::DrawingFormat` (operation 145). The decoder
takes the three formats only, and `Command::extensions` names the two
float extensions for `RGBA16F`, so the GPU process refuses it when the
driver has no float color buffer. The GPU process keeps the format and
uses it from the next resize on, which the browser sends with its next
record. It does not follow the record for a context without alpha. The
color renderbuffer of framebuffer 0 and the resolve target get the
format. The present target is `SRGB8_ALPHA8` for an sRGB buffer and
`RGBA8` otherwise: the frame that the page shows has the encoded bytes
(a blit between two sRGB buffers copies them; one into `RGBA8` would
decode them). A float buffer is shown clamped to [0, 1].

`drawingBufferColorSpace` and `unpackColorSpace` keep `srgb` and
`display-p3`. A new value of `drawingBufferColorSpace` gives a cleared
drawing buffer, as in Chrome (a set of the present value does nothing).
swb shows the drawing buffer as sRGB in both cases.

An `unpackColorSpace` of `display-p3` converts the pixels of an image source
from sRGB to Display P3 (`crates/web/src/webgl/unpack_colors.rs`; measured in
Chrome 159 for every source). `UNPACK_COLORSPACE_CONVERSION_WEBGL` of `NONE`
turns the conversion off for an `img` and a `video` element only. An
`ImageData` of `display-p3` and an array are not converted.

A WebGL 1 context has `drawingBufferStorage` too. It takes `RGBA8`, and
`SRGB8_ALPHA8` only after `getExtension('EXT_sRGB')` (Chrome, measured:
probe case `webgl1-newer`). `RGBA16F` needs `EXT_color_buffer_half_float`,
which a WebGL 1 context of swb gets with ADR 0183.

`makeXRCompatible()` stays a rejected promise (`InvalidStateError`): swb
has no XR device.

The list of `getSupportedExtensions` was compared again with Chrome's 37
names; "Known differences" has the result.

## Known differences from Chrome

- No `VideoFrame` (no WebCodecs).
- A live stream without a box in a page without a canvas, at the first reads:
  `INVALID_VALUE` (section 1).
- `createImageBitmap` with a resize and `premultiplyAlpha: 'none'`: the
  pixels of alpha 0 are black (section 1).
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
  (`gl_DrawID`), which need the shader checker; `EXT_clip_control`,
  `EXT_polygon_offset_clamp` and `WEBGL_stencil_texturing` (OpenGL 4.1
  has not what they need); `WEBGL_render_shared_exponent`,
  `EXT_render_snorm` and `EXT_texture_mirror_clamp_to_edge` (not on both
  Apple renderers); and three that OpenGL 4.1 could carry and that are
  not done: `OES_draw_buffers_indexed`, `WEBGL_polygon_mode`,
  `WEBGL_provoking_vertex` (roadmap). The test `webgl_chrome_mac.rs` has
  the list with a reason for each.
- The red, green, blue and alpha bits of an `RGBA16F` drawing buffer
  (`getFramebufferAttachmentParameter` of `BACK`) are 16. Chrome answers
  8.
- `drawingBufferColorSpace = 'rec2020'` (and the same for
  `unpackColorSpace`) is ignored, as Web IDL says for a value outside
  the enumeration. Chrome throws a `TypeError`.
- A `display-p3` drawing buffer is shown as sRGB.
- `makeXRCompatible()` is rejected. Chrome's promise stays pending on a
  machine without an XR device.
- The 16-bit normalized formats need `EXT_texture_norm16`, as its
  specification says. Chrome's `texStorage2D` takes them without it.
  Uploads of images, canvases and videos into these formats, and
  `copyTexImage2D` with them, are not done.
- A 32-bit float texture with a `LINEAR` filter and without
  `OES_texture_float_linear` is filtered (OpenGL 4.1 filters every float
  format). In Chrome it is incomplete and samples opaque black.
- `getTranslatedShaderSource` gives the page's source, and
  `getSupportedProfiles` of ASTC only `ldr`.
- `texImage3D` with `null` while a buffer is bound to
  `PIXEL_UNPACK_BUFFER`: `INVALID_OPERATION`, as the specification says
  and as `texImage2D` gives in Chrome. Chrome's `texImage3D` gives no
  error.
- `MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS` is 64, the limit of
  Apple's OpenGL 4.1 (Chrome: 128).
- A deleted buffer stays at the binding points of the transform feedback
  objects that are not bound, as in Chrome and in OpenGL ES (appendix
  D.1.2), but for the queries only (section 6): no capture begins with it
  (`INVALID_OPERATION`). In Chrome the capture begins and its draws write
  into the deleted buffer. `swb-gl-ffi` forgets a deleted buffer at once,
  so that no capture can write into it.
- A program that captures a member of a struct does not link (Chrome
  links it). Arrays and array elements fail in both.
- Chrome keeps a wrong state after a `beginTransformFeedback` that fails
  because one buffer is at two points (the next begin fails too). swb
  does not copy that.
- The error of a draw whose vertices are outside their buffers comes
  from the GPU process on macOS (ADR 0179), after the call. During a
  capture the browser has counted the vertices of such a draw.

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
  what `Ready` names, compressed images and storage, and 25 bad commands
  that each lose their context and nothing else, among them a second
  storage, a region that only a refused second storage would hold, and
  the region of a level that mipmaps replaced), the hostile messages of
  `crates/gpu-ipc/tests/codec_hostile.rs`, and five probe cases in
  `webgl_chrome_mac.rs` (macOS only: the list follows the driver).
- Pixel buffers: `crates/web/src/webgl/tests_pixel_buffers.rs` (the
  bindings, the order of the errors, the ranges with the pixel store
  parameters, the records with the part of a rectangle that is inside),
  `crates/gl-ffi/tests/parts/pixel_buffers.rs` (the driver: a pack and
  uploads at their offsets, the bytes outside a transfer unchanged, every
  transfer past the buffer refused without a driver error, the buffer
  calls on the two targets, on macOS a pack into an index buffer that
  the next draw is checked with, and an upload of `RGB` pixels from a
  buffer that `glBufferSubData` wrote, which needs a run by hand on the
  GPU to show the driver's fault), `crates/swb/tests/
  gpu_process_pixel_buffers.rs` (the real GPU process: the same through
  the commands, and 21 bad commands that each lose their context and
  nothing else), the round trip and the limits of the commands in
  `crates/gpu-ipc/src/command/ext.rs`, and the probe cases `pbo`,
  `pbo-2` and `read-formats` in `webgl_chrome_mac.rs`.
- The drawing buffer's storage: the unit tests of
  `crates/web/src/webgl/drawing_storage.rs` (the order of the checks,
  the size and the format with their records, the canvas afterwards, the
  memory, a lost context), the record in
  `crates/gpu-ipc/src/command/ext.rs` (three formats, the extensions of
  the float one), `crates/swb/tests/gpu_process_framebuffers.rs` (the
  real GPU process, with and without `antialias`: the format holds from
  the next resize on, an sRGB buffer reads and shows 188 for 0.5, a
  float buffer keeps 2.0 and -1.0 and shows them clamped, a context
  without alpha keeps `RGB8`), and the probe case `storage` in
  `webgl_chrome_mac.rs`.
- Transform feedback: `crates/web/src/webgl/tests_transform_feedback.rs`
  (the objects and their points, the outputs of a link and the names that
  fail it, the limit of the components, begin, pause, resume and end with
  what each state forbids, the room of a draw for each mode and for
  ranges, a buffer in two roles, a buffer at a uniform binding point, the
  records), `crates/gl-ffi/tests/parts/transform_feedback.rs` (the
  driver: a capture stays inside its range, whole primitives, a pause,
  the separate mode, deletes during a capture, a capture that reads a
  uniform block and whose buffer has padded storage, and on macOS
  captured indices in the bounds of a draw and a capture buffer at a
  uniform binding point), `crates/swb/tests/gpu_process_transform_feedback.rs`
  (the real GPU process: a capture with a pause and the count of its
  primitives, 21 bad commands that each lose their context and nothing
  else, and captured bytes as indices), the round trip and the limits of
  the commands in `crates/gpu-ipc/src/command/feedback.rs`, and the probe
  cases `tf`, `tf-2` and `tf-3` in `webgl_chrome_mac.rs`.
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
  what was made of it). The test server holds the later range until the
  test has read the video (`Detour::held`): the video is readable with
  its first range only, and the read converts a frame before the later
  range fails the resource. Each of these tests waits 10 s for the
  pipeline's limit.
- The wait of a script read: `crates/engine/tests/media_script_reads.rs`
  (two videos without a box whose downloads stall after the first block:
  the first reads of both take the budget of one wait, later reads none;
  a video whose bytes are there has its frame at the first read) and the
  unit test of `ScriptWaits`.
- A compressed image after a `LUMINANCE` or an `ALPHA` image of the same
  texture: a driver test on macOS (`crates/gl-ffi/tests/macos/bounds.rs`).

## 6. Copies, mipmap levels, blits and framebuffers

Added after the first full run of the Khronos conformance suite. Each rule
was measured in Chrome 159 on the port's Mac with the probe cases of
`tools/probes/webgl-framebuffers.json`, or on Apple's two renderers with
driver tests of `swb-gl-ffi`.

### Copies from the read framebuffer

`copyTexImage2D`, `copyTexSubImage2D` and `copyTexSubImage3D` of a WebGL 2
context:

- **The internal formats of `copyTexImage2D`.** The unsized formats and
  the sized normalized and integer formats, as before. New: `R16F`,
  `RG16F`, `RGB16F` and `RGBA16F` with `EXT_color_buffer_half_float` or
  `EXT_color_buffer_float`; `R32F`, `RG32F`, `RGB32F`, `RGBA32F` and
  `R11F_G11F_B10F` with `EXT_color_buffer_float`. Every other value is
  `INVALID_ENUM` (`RGB9_E5`, the signed normalized formats, the depth
  formats).
- **Which source a destination takes** (`formats.rs::copy_compatible`).
  The destination's components are in the source, both formats are of one
  kind (normalized, float, signed integer, unsigned integer), both are
  sRGB or neither is, a sized destination has the source's bits in each of
  its components, and an unsized destination takes a source of at most 8
  bits a component. So a float image copies only into a float format of
  the same width, `R11F_G11F_B10F` only into itself, and `RGB10_A2` only
  into `RGB10_A2` (before, swb copied it into the unsized formats). A pair
  that fails is `INVALID_OPERATION`. A float never copies into a
  normalized format or back.
- **The order of the checks**, which changed in one place: a read
  framebuffer that is not complete (`INVALID_FRAMEBUFFER_OPERATION`) comes
  after the target, the internal format, the negative values and the
  border, and before every check against the texture (the limits of the
  level and the size, the image of the level, the region, an immutable
  texture, the formats).

The driver copies float values as they are on both renderers; the GPU
process did not change.

### Mipmap levels on Apple's driver

Two faults of the driver, found with driver tests on both renderers
(`crates/gl-ffi/tests/macos/levels.rs`); the layer hides both
(`crates/gl-ffi/src/mac/levels.rs`):

- **`glGenerateMipmap` and the level range.** OpenGL ES 3.0.6 §3.8.14
  derives the levels from the base level + 1 to the last level of the
  range (the maximum level, or the end of the chain) from the base level,
  and changes no other level. Apple's accelerated renderer derives every
  level of the texture from level 0, whatever the two parameters say, and
  writes zeros when level 0 has no image: it destroys the base level of
  the page. The software renderer follows the range, but the texture then
  samples as incomplete when the levels below the base level have no
  images. When the range is not the whole chain from level 0, the layer
  generates the levels itself: it copies the base level into level 0 of a
  texture of its own, has the driver generate the mipmaps of that texture
  (a call that the driver does right), and copies the levels back into the
  levels of the range (`glCopyTexSubImage2D`, `glCopyTexSubImage3D`
  through a framebuffer of the layer, for each face, layer and slice). The
  images stay in the driver. The layer restores the texture binding and
  the read framebuffer binding. It does this for the 16 sized formats that
  WebGL 2 generates mipmaps for; a texture of another format, and a
  framebuffer that the driver does not take, leave the call to the driver.
  A texture with storage uses its last level as the base level when the
  parameter is above it, and the layer does the same. The cost is one more
  copy of the base level and of each derived level.
- **An image below the base level.** After a `glTexImage2D` at level 0 of
  a texture whose base level is 2, the texture can sample as incomplete
  until the base level is set again (the size at level 0 decides: a size
  that does not fit the chain of the base level). After each new image at
  a level below the base level, the layer sets the base level to 0 and
  back. This costs one query of the base level for each new image.

The layer needs `glGetTexLevelParameteriv` for the sizes and the format of
a level (in `MacGlFunctions`, declared in `tests/data/macos-commands.txt`).
Linux does not compile any of this: Mesa follows the range.

### Blits on Apple's driver

OpenGL ES 3.0.6 §4.3.3 has two rules that `glBlitFramebuffer` of Apple's
driver does not follow, on both renderers
(`crates/gl-ffi/tests/macos/blits.rs`):

- **sRGB.** The values of an sRGB read buffer are decoded before the
  filter, and encoded again for each sRGB draw buffer. Apple's driver
  copies the stored values, and `LINEAR` mixes the stored values. So a
  blit between an sRGB buffer and another buffer is wrong with both
  filters, and a `LINEAR` blit between two sRGB buffers of different
  rectangle sizes is wrong too (by up to 14 of 255 in the probe).
- **The pixels outside the read buffer.** A destination pixel whose
  source point is outside the read buffer keeps its value. With `LINEAR`
  and rectangles of different sizes, Apple's driver writes those pixels
  with the color of the nearest edge. `NEAREST`, and `LINEAR` with equal
  sizes, are right.

Chrome 159 follows both rules. The measured edge rule
(`blit-outside`): the blit writes the destination pixels between the
rounded images of the two edges of the read buffer, where a half rounds
up. A pixel whose centre is exactly the image of an edge is therefore
written at the high edge of the written pixels and not at the low one.
The scale of the blit is that of the rectangles as the page gave them.
With several draw buffers each one gets its own encoding
(`blit-srgb`, `mixed`).

**The blit of a page is `GlContext::blit`**, new in `swb-gl-ffi`; the GPU
process uses it for the command `BlitFramebuffer`. On Linux it is the
driver's call. On macOS (`crates/gl-ffi/src/mac/blits.rs`, the arithmetic
in `mac/blit_math.rs`) the layer asks the driver for the image of the read
buffer and the images of the draw buffers (encoding, size, component type,
samples) and chooses:

- **The driver's blit**, when it is right: no color buffer in the mask,
  `NEAREST` between buffers of one encoding, `LINEAR` between buffers that
  are not sRGB when no written pixel is outside, a multisampled read
  buffer (its format is that of the draw buffers), integer buffers.
- **The driver's blit under a scissor box** for the second fault alone:
  the box is the rectangle of the pixels that the blit writes, cut with
  the page's box when the scissor test is on. The scissor state is the
  page's again afterwards.
- **A conversion in memory** for the first fault. The layer reads the
  rows of the read buffer that the blit needs (`RGBA` bytes of an sRGB
  buffer, `RGBA` floats of another one), decodes them, filters them with
  the taps of each destination column and row, and uploads the result
  into a texture of its own: `SRGB8_ALPHA8` with the encoded bytes for
  the sRGB draw buffers, `RGBA32F` for the others. The driver then copies
  that texture into the draw buffers pixel for pixel, which it does
  right, and which follows the scissor test of the page. When the draw
  buffers have both encodings, each copy has only the draw buffers of its
  encoding (`glDrawBuffers`), and the page's draw buffers come back
  afterwards. The work goes in bands of rows whose pixels hold at most
  4 MiB in memory (a band of one destination row reads two rows of the
  read buffer, at most 1 MiB). The depth and stencil buffers of the same
  call stay with the driver. The layer restores the read framebuffer
  binding and the texture binding of the unit.

`GlContext::blit_framebuffer` stays the driver's call. The GPU process
uses it for its own blits of the drawing buffer (resolve, flip): those are
`NEAREST` between buffers of one encoding, inside the buffers, and need no
queries.

**Safety.** The sizes come from the driver, not from the page or the
browser: the layer never reads outside the read buffer, and the rectangle
of a conversion is cut to the draw buffers and the scissor box, so the
time of a blit follows the size of the page's own images. The memory of a
blit is bounded by the band. The reads and the uploads go through the
layer's checked functions (`read_pixels`, `tex_image_2d`); the new unsafe
calls are queries of one or four integers and binds of names that the
driver gave. Two functions are new in `MacGlFunctions`
(`glGetFramebufferAttachmentParameteriv`, `glGetRenderbufferParameteriv`).
The layer now records the target of each texture at its first bind
(`MacState::texture_targets`): OpenGL 4.1 has no query of the size of a
texture by its name. An image whose size the layer cannot find (a texture
that it never bound) leaves the blit to the driver.

**Cost.** A color blit costs some 10 to 30 state queries. A conversion
costs a read, the arithmetic of each destination pixel on the CPU, and an
upload; it happens only for blits between different encodings and for
`LINEAR` blits of sRGB buffers to another size.

**Known differences from Chrome.**

- A filtered or converted value can be 1 off (Chrome's GPU rounds the
  filter weights and the sRGB conversion in its own way). The engine test
  allows 1 for the case `blit-srgb`; the Khronos pages allow more.
- `NEAREST` with a source point exactly on the edge between two pixels
  of the read buffer (for example a blit to exactly half the size from an
  odd offset): the driver chooses the pixel, and at an edge of the read
  buffer whether the pixel is written. Chrome, Apple's two renderers and
  the layer's own conversion (which takes the pixel above the point) can
  differ by one pixel there. The probe has no such case for `NEAREST`;
  for `LINEAR` the layer decides and equals Chrome (`edges`).

### Framebuffers and their images

- **The queries of `DEPTH_STENCIL_ATTACHMENT`**
  (`getFramebufferAttachmentParameter`, probe case
  `depth-stencil-points`). Chrome 159: with nothing at both points the
  type is `NONE`; with two objects, or an object at one point only, every
  name is `INVALID_OPERATION`; with the same image at both points the
  answers are those of the image. Two images of one texture (another
  level, layer or cube face) are a case of their own: `OBJECT_TYPE` is
  `TEXTURE` and `OBJECT_NAME` the texture without an error, and every
  other name is `INVALID_OPERATION` with the value 0 (`null` for
  `COMPONENT_TYPE`). swb compared the images, so it gave an error for the
  type and the name too. The framebuffer is `FRAMEBUFFER_UNSUPPORTED`
  in that case, in both.
- **`renderbufferStorageMultisample` with `DEPTH_STENCIL`** (probe case
  `renderbuffer-depth-stencil`). The unsized format of WebGL 1 is valid
  with 0 samples (`INTERNAL_FORMAT` is `DEPTH_STENCIL`, 24 and 8 bits)
  and `INVALID_OPERATION` with more; a negative count is `INVALID_VALUE`
  for every format. swb gave `INVALID_ENUM`. Known difference: in Chrome
  a call with more samples than the format has, on a renderbuffer without
  storage, gives `INVALID_OPERATION` and still makes `INTERNAL_FORMAT`
  the format of the call. In swb a call that fails changes no state.
- **An image that is deleted while a framebuffer has it** (probe case
  `deleted-attachments`). A framebuffer that is not bound keeps a deleted
  renderbuffer, texture or layer and draws into it (OpenGL ES 3.0.6
  appendix D.1.2; Chrome, measured); the deleted object attaches nowhere
  again (`INVALID_OPERATION`). swb had these rules. Apple's accelerated
  renderer has a fault there (`crates/gl-ffi/tests/macos/deletes.rs`;
  the conformance test `conformance/misc/object-deletion-behaviour` found
  it): when the framebuffer of the deleted image is the last one that the
  driver drew into before the delete and the next one after it, the draws
  after the delete are lost: a read gives the old pixels. A draw into
  another framebuffer between the two, before or after the delete, makes
  the driver right. A flush, or a read of another framebuffer, does not.
  The software renderer is right. So on macOS the layer clears a
  framebuffer of its own (one `SRGB8_ALPHA8` pixel, made at its first use)
  after each `glDeleteTextures` and `glDeleteRenderbuffers`
  (`crates/gl-ffi/src/mac/deletes.rs`). It saves and restores the draw
  framebuffer binding, the scissor test, the rasterizer discard and the
  color mask, and at the first use the renderbuffer binding. The cost is
  some 12 driver calls for each delete. The cure is empirical: the tests
  cover a renderbuffer of two formats, a texture, a layer of an array
  texture, two deletes in a row and an image of two framebuffers, and
  each failing sequence that was found is right with it. The other way,
  to keep the driver's object until no framebuffer has it, needs the
  bindings of a deleted object undone by hand and was not taken. Linux does not
  compile this.

- **The size of a deleted image.** A conversion of a blit (above) asks the
  driver for the size of the attached images by name. The name of a deleted
  image is free, or belongs to a new object, so the layer records what it
  attaches to the color attachment points and asks for the size just before
  the delete (`gl-ffi/src/mac/attachments.rs`).
- **Clears of an sRGB image.** Apple's accelerated renderer keeps a clear
  until something needs the pixels. When a clear, a draw or a blit into
  another framebuffer with a linear image, or a copy into a linear
  texture, comes next, the kept clear of an sRGB image stores the color
  without the encoding: 0.2 gives 51 and not 124 (measured with `glClear`
  and `glClearBufferfv`, textures and renderbuffers; a scissor box does
  not help). A next clear into an sRGB image is right, and so is a read.
  So the layer remembers a clear that went into an sRGB image, and before
  a framebuffer binding or an attachment changes, or a copy into a
  texture, it clears its own framebuffer. That framebuffer is sRGB for
  this reason: with a linear one, the clear after a delete (above) caused
  the fault itself. The cost is 1 driver query for a clear, 2 more for
  each color attachment, and some 12 driver calls after a clear of an sRGB
  image. The software renderer is right without the layer, so the driver
  tests run on the accelerated one too (`tools/macos/check.sh gl-ffi`).

### The built-in constants of the shaders

In Chrome 159 each built-in constant of a shader is the limit that
`getParameter` gives (probe case `shader-limits`: `gl_MaxDrawBuffers`,
`gl_MaxCombinedTextureImageUnits` and the others, in both stages). The
checker had the right values for constant expressions, but the emitted
text of a GLSL ES 3.00 shader kept the name, and the driver's compiler
has its own numbers: 8 draw buffers on Apple's driver, where a context
of swb has 6. A shader that compared `gl_MaxDrawBuffers` with the
uniform of `MAX_DRAW_BUFFERS` saw two numbers
(`conformance2/rendering/draw-buffers`). The emitter now writes every
built-in constant of GLSL ES 3.00 as its value, in both dialects
(`Target::constant` in `crates/glsl/src/emit/apple.rs`, with the table of
the checker); before, it did so only for the four that Apple's GLSL 4.10
lacks. GLSL ES 1.00 shaders had their values already.

### A deleted buffer at transform feedback points

Chrome 159 (probe case `tf-deleted-buffer`), as OpenGL ES 3.0.6 appendix
D.1.2 says: `deleteBuffer` takes the buffer from the generic binding
point and from the points of the bound transform feedback object. The
objects that are not bound, the context's own object among them, keep it
with its range: `getIndexedParameter` gives the buffer object, the start
and the size, also when the object is bound again. `isBuffer` is false,
a bind of the buffer is `INVALID_OPERATION` and leaves the point as it
was, and a bind of `null` or of another buffer takes it from the point.
swb cleared every point (the conformance test
`conformance2/transform_feedback/transform_feedback` reads the point
back).

swb now keeps the buffer at those points for the queries. The state and
the script object of the buffer live while a point has it, as they do for
a vertex array that is not bound; the GPU process deletes its buffer at
once as before. For every other rule the point has no buffer, so
`beginTransformFeedback` is `INVALID_OPERATION` (see "Known differences
from Chrome" above). The reason is safety: the layer computes the room of
each capture from the buffers that it knows, and `swb-gl-ffi` forgets a
deleted buffer at once.

### Tests of the framebuffers, the constants and the deleted buffers

- The probe cases above with Chrome's answers:
  `crates/engine/tests/webgl_framebuffers_mac.rs`, with 7 departures (2
  for the format after a failed `renderbufferStorageMultisample`, 5 for
  the capture into a deleted buffer).
- Unit tests in `crates/web/src/webgl/` (`tests_transform_feedback.rs`:
  the points that keep a deleted buffer, the uses of the buffer, no
  capture; `drawing_storage.rs`: the size that the page can pay) and in
  `crates/glsl/src/emit/apple.rs` (the constants in both dialects).
- Driver tests `crates/gl-ffi/tests/macos/deletes.rs` on both renderers:
  draws into a deleted image, several images, and the state of the page
  after a delete. The first one fails on the accelerated renderer without
  the layer's clear.
