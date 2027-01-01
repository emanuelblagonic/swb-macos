# ADR 0216: Images in inline SVG

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0011, ADR 0188, ADR 0194, ADR 0213

## Context

The `image` element of inline SVG drew nothing. Drawing programs export a photo as a `pattern` with an `image`, maps put their pins and tiles into `image` elements, and
logos embed a picture in a mask.

## Decision

1. **The engine loads the image as that of an `img`.** The source is `href`, else `xlink:href`. One element has one image: the copies of a `use` show that of their element. The
   requests, the cache, the decoding on other threads, animated pictures and the `load` and `error` events are those of `img` (ADR 0056, ADR 0188).
2. **Layout gives the rectangle and the place of the picture** (`layout/src/svg/image.rs`): `x`, `y`, `width` and `height` are CSS properties, `auto` is the natural size or ratio. The layout
   notes what it read of a natural size (ADR 0189). That is the ratio for an image of pixels in a rectangle of a given size, because the picture is fitted in the layout; so its arrival takes a new layout,
   unless `preserveAspectRatio` is `none`.
3. **Paint asks for the picture by the element**, in a pattern and in a mask too. The commands of a pattern carry the list of the elements whose images they draw. The
   damage of a frame compares those images, and an animated picture in a pattern keeps its frames. A picture that is turned, mirrored or stretched is in a transform group; the
   content of a mask can have such groups now (filters in masks need them too). Each group counts in the budget of the transform layers (ADR 0028).
4. **The edges of these images are soft.** Chrome snaps an `img` to whole device pixels but not an `image`. An image item of the display list says which it is, and the raster draws soft edges as a
   path in every case, so that a part of a frame has the same pixels as the whole.
5. **An SVG image is drawn for the size of its rectangle**, and its own `preserveAspectRatio` places its content, as Chrome does it. Only `preserveAspectRatio="none"` on the
   `image` stretches the drawing from its natural size. The specification would fit the natural size in both cases.

## Measured in Chrome 159

96 drawings and 227 answers of scripts (`crates/engine/tests/svg_image_element.rs` has all but the three drawings that differ). What the specification does not say or says otherwise:

- `loading="lazy"` has no effect on an `image`, and `decoding` is only reflected.
- `preserveAspectRatio` with `defer` is invalid, so the default acts. That holds for every element with the attribute.
- `pointer-events` asks neither for the fill nor for the stroke of an `image`: every value but `none` finds its rectangle, with the rule for `visibility`.
- An `image` with a negative `width` or `height` takes the natural size, where a `rect` is not drawn.
- The box of an `image` that is broken or not loaded stays; `auto` is 0 there.
- An SVG image whose root has `preserveAspectRatio="none"` and not both sizes in absolute units has neither a natural size nor a ratio. That holds for `img` and backgrounds too, and
  swb does it now.
- An `img` whose new source is broken, or whose source goes, loses its old picture. swb kept it. The old picture stays only until the new one has arrived.

## Consequences

- Departures: a broken image has no icon (swb has none for `img` either); percentages in an SVG image without a size refer to 100 x 100 and not to the size that it is drawn for (the library `usvg`
  resolves them); a `load` handler in an attribute runs once, where Chrome runs it for each copy of a `use`; `set` and `animate` do not change `href`.
- `pointer-events: bounding-box` is not known.
- The interfaces for values (`image.x.baseVal`, `image.href`) are missing, as for the other elements of SVG.
- `drawImage()` and `createPattern()` take the element.
