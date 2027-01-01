# What changed, by push

One section for each push that brought more than one piece of work, newest
first. Each item names the commit. The details are in the
[development log](devlog.md) and the [decision records](adr/), and what
differs from the original is in [port-differences.md](port-differences.md).

## 29 December 2026 to 1 January 2027 (`966cbf88` to `d241292a`)

53 commits: 31 of this port and 22 of the original, which are merged.
Unless an item says "macOS", it is shared code and acts on Linux too. The
tests of this state ran on macOS only.

### Speed and memory

- A change lays out again only the boxes that it reaches (`966cbf88`,
  ADR 0190).
- Each page has a thread of its own, so a busy page does not stop the window
  (macOS, `14dc700d`, ADR 0191).
- The window scrolls a page while its scripts are busy (macOS, `77bdaa60`,
  ADR 0192).
- A change restyles only what its rules can reach. On eight large pages
  styles take less than half of the time (`7bd7e524`, `1b3ebbb2`, ADR 0197,
  ADR 0198).
- The memory of removed nodes comes back. A page that replaced its content 800
  times held 452 MB and now holds 77 MB (`dcd3d6b2`, ADR 0196).
- Conditions of JavaScript need less work (`54711a28`, ADR 0199).
- A video is a layer of its own, so the page around it is not drawn again
  (macOS, `48329174`).

### Layout and styles

- `@import` (`657cfd24`) and `@scope` (`e8942e7f`, ADR 0201).
- Flex and grid containers align as in Chrome (`db453822`, ADR 0200), and so do
  sizes by content, ratios and percentage heights (`9f6a8a67`, ADR 0202).
- Gradients in color spaces, relative colors, and all math functions
  (`f1556425`, ADR 0206, ADR 0208).
- Scroll-driven animations, entry and exit animations, and `inert`
  (`1dc8e5ca`, ADR 0210, ADR 0211).

### Text

- The lines of `text-decoration`, justified text, tab stops, and balanced
  headings (`98484d06`, ADR 0218, ADR 0219, ADR 0221).
- Every predefined counter style, `@counter-style`, and the triangle of
  `details` (`3ce1aa7b`, ADR 0220).
- Hyphens at soft hyphens, and words divided by the dictionaries of the system
  in 21 languages (the dictionaries: macOS) (`eccbc2b2`, ADR 0222, ADR 0223).

### SVG

- Gradients, patterns and masks (`5da47add`, ADR 0194), markers, nested
  viewports and geometry from CSS (`6d84c15b`, ADR 0213), filters (`ec3d0442`,
  ADR 0215), images (`ad972ad1`, ADR 0216), text, also in SVG images
  (`90d40f4e`, ADR 0217), and HTML in `foreignObject` (`d241292a`, ADR 0225).

### Forms, images and media

- Number, date, time and color fields (macOS, `cbc7ce85`), the button of file
  fields (macOS, `9f6a8a67`), and the text of fields (`e779e563`).
- Icons in web components, and files and forms that scripts make (`dc514a27`,
  ADR 0204).
- An icon, a frame and the `alt` text for images that do not load, and the
  pictures of image buttons (`f54e7744`, ADR 0224).
- AV1 video, and HEVC video through the decoder of the system (HEVC: macOS)
  (`48329174`, ADR 0207, ADR 0209, ADR 0212).

### Merged from the original

- M28 (`0a1735bc`) and M29, multi-column layout (`c8617f9a`).
