# ADR 0224: Images without a picture, and the pictures of image buttons

- Status: accepted
- Date: 2027-01-01
- Amends: ADR 0013, ADR 0190 and ADR 0216

## Context

An image that did not load was an empty box in swb: no icon, and no alternative text. An `<input type=image>` never loaded its picture and showed its `alt` text in a button. The attribute `align` of images had
the wrong lines for `middle`, `bottom` and `absbottom`.

## Decision

1. **Layout builds ordinary boxes for a missing image** (`crates/layout/src/missing.rs`). The image source says why there is no picture (`ReplacedSizes::missing`: failed, or no source), and box construction makes a box with
   the icon as a float and the text in lines. So widths, wrapping, `::before` and `::after` come from the code for any other box. An image that still loads stays a replaced box, which shows nothing.
2. **The element stays one without text.** The text is generated content: `innerText`, a selection and a range do not see it.
3. **The icon is our own.** HTML leaves it to the browser. Its shapes are in `crates/paint/src/missing_image.rs`: a picture of hills with a crack. No picture of Chromium is in swb. An `image` element of inline SVG shows it too.
4. **An image button is an image**, for loading, sizes, painting, events and `width` and `height`, and no control with a look of its own.
5. **The styles that layout makes for these boxes are shared** by the images with the same style, and kept for the next layout while that style stays the same object (`MissingStyles`). The layout of the changed part (ADR 0190) compares the styles of text
   by object, and without this each layout would do all missing images again. A change of colors lays out again, because the refresh without a layout finds boxes by the style of their element.

## Measured in Chrome 159

668 boxes and answers, in standards and in quirks mode. The tests hold them.

- The text is `alt`, if the attribute is there, else `title`. An image button goes on with `value` and "Submit".
- With a text in `alt`, an inline image ignores `width`, `height` and `aspect-ratio`. The icon of 16 px is at the start of the first line, and the lines of `text-decoration` around the image go on below the text.
- Without `alt`, or with an empty one, a width and a height give a box with a frame of 1 px around the icon and the `title`. Without both sizes there is only the icon, and with an empty `alt` nothing.
- Without `src` and without a text, the box has an outline of one device pixel and no icon. Without sizes it is empty.
- In quirks mode any width or height gives the frame, also with `alt`, and one length is the other one too.
- While a new source loads, the old picture stays. A new `img` shows nothing until its picture fails.
- `align=middle` and `center` put the middle of the image on the baseline (`-webkit-baseline-middle`), `bottom` the bottom on the baseline, `absbottom` the bottom on that of the line, `absmiddle` is `vertical-align: middle`, and
  `left` and `right` also set `vertical-align: top`. The attribute acts on `embed`, `iframe`, `img`, image buttons and `object`.
- An image button that is a block is as wide as its picture, and as an item of a flex or grid container it stretches. Its `width` rounds down, where that of an `img` rounds.

## Consequences

- The code is shared. On Linux, pages with images that do not load look different too, and image buttons make requests.
- Departures: Chrome sends `load` twice for an image button in the document, swb once. In quirks mode a percentage as the only length takes the height of the window in Chrome. An `object` whose data fails shows its
  content in swb; Chrome gives it a box of 300 x 150. An image button with `display: inline` has no icon in Chrome. Baselines of boxes with `contain: size`, and the indent of an icon alone, differ.
- A failed `img` with `display: list-item` has a number in Chrome and none in swb. `::before` and `::after` of an `img` change no counter and no level of quotes in swb, also if it failed: styles do not know the state of a picture.
  For the same reason swb loads their background images for an `img` that has its picture.
- Text from right to left is laid out from left to right, as all text in swb. While a source that fails at once (`x:`) is tried, Chrome still has the old picture for a moment. A script that changes a `source` in a
  `picture`, or takes the last one away, leaves the old picture in swb.
