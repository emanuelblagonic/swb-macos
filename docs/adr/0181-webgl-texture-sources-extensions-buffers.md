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

Origin (HTML "CORS-same-origin" of a media resource): the frames of a
`MediaSource` are the page's own; a request with `crossorigin` passed its
CORS check; any other resource is clean when the URL of its response,
after the redirects, has the document's origin (`Fetch::origin_clean`,
`MediaHandle::final_url`). The rule is that of images
(`response_origin_clean`).

`drawImage` of Canvas 2D and `createImageBitmap` take the same frame (a
video drew nothing before). A video that is not origin-clean taints the
canvas.

Without the feature `media` a video never has a frame: every upload is
`INVALID_VALUE`.

## Known differences from Chrome

- No `VideoFrame` (no WebCodecs).
- A playing video without a box, at the first reads: an older frame, or
  `INVALID_VALUE` (section 1).
- `createImageBitmap` of an `img` element or with a resize, and
  `premultiplyAlpha: 'none'`: the pixels of alpha 0 are black (section 1).
- A `texSubImage3D` call whose region is outside the texture and larger
  than the source: swb reports `INVALID_VALUE` (the texture is checked
  first), Chrome `INVALID_OPERATION`.

## Tests

- `crates/engine/tests/webgl_chrome_mac.rs`: the probe cases of this ADR
  against Chrome's answers on macOS
  (`tests/data/webgl-chrome-mac.json`), with a list of departures as in
  `webgl.rs`. The cases read back what they upload, so the answers do not
  depend on the renderer.
- Unit tests of the straight pixels (`canvas_bitmap.rs`,
  `swb_paint::decode_straight`).
