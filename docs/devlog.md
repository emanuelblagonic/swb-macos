# Development log

Newest entries first. One entry per working session or milestone. Record what
was done, what was learned, and what is next. Keep entries short; details go
in commit messages, ADRs and other docs.

## 2027-01-01: HTML in SVG

- The HTML in a `foreignObject` shows, in inline SVG and in SVG images (ADR 0225). Diagram tools write their labels this way, and libraries that take a picture of a page depend on it.
- The box of the element belongs to the replaced box of the `<svg>`, and its fragment carries a matrix as its content. Hit tests, geometry and scrolling knew transformed boxes already, so they needed few lines.
- The rules of the user agent for SVG `a` and `text` matched the HTML inside of an SVG with the same names: its links had lost their color and their line. swb has no `@namespace`, so these rules are hints now.
- Elements of SVG without an `<svg>` around them showed their text as HTML. Chrome gives them no boxes at all.
- While the caret was compared, a larger gap showed: clicks and drags in transformed boxes find the wrong place in the text. It is next.
- Tests (`tools/macos/check.sh all`, and the lints of Linux): 9,095 passed, 1 failed: the
  computed `width` of an SVG shape outside an `<svg>`, a real fault of this change. It is
  corrected, and the tests of the engine ran again: 2,425 passed. The Linux tests did not run.

## 2027-01-01: images without a picture, and image buttons

- An image that does not load shows an icon, its alternative text or a frame, as in Chrome 159 (ADR 0224). swb had left an empty place. The icon is a drawing of our own.
- `<input type=image>` loads its picture at last. Old shops and search fields have such buttons, and swb had shown their `alt` text.
- The rules depend on more than `alt`: on `title`, on which of the sizes are there, on `display`, and on quirks mode. 133 combinations of attributes gave them, twice.
- Three errors came out only by changes. A script that changed the color of a missing image changed nothing, because its boxes have copies of the style. An image with `contain: size` did not tell that it had failed. And each
  layout did all missing images again, because the copies were new objects each time: a page with 2,000 of them needed 9 ms for a change of one, now 1.8 ms.
- Tests (`tools/macos/check.sh all`, and the lints of Linux): 9,077 passed and 7 failed. Five expected what swb did before (they are corrected), one showed a real defect (an image in an
  inline flex container, corrected too), and one needs a quiet machine and passed alone. The tests of layout, the engine and the automation ran again after the last changes: 3,192 passed, one had the old number of rows of a
  table and was corrected. The tests of Linux did not run.

## 2027-01-01: hyphens at the ends of lines, and words divided by dictionaries

- `hyphens: auto` divides words on macOS, in 21 languages (ADR 0223). The system has the dictionaries, and Chrome uses the same ones: in 30 languages all measured words have the same places.
- The places were the easy part. Chrome takes them only if the word itself does not fit, moves the last word of a paragraph to the next line first, and looks up the rest of a divided word as a new word. The last rule came out because
  macOS divides "international" once, and "ternational" twice.
- Three wrong assumptions cost time: that only the last place that fits counts in the plans of `text-wrap` (22 of 87 random texts got worse), that a tie between two plans goes to the earlier break, and that the smallest width of a text
  does not count `text-indent`.
- The hostile page with 50,000 long words took more than a minute. macOS needs 2 ms for a word of 120 letters, and a line that is one character wide asks again for each rest. The work in one text has a limit now.
- A word that is cut at a soft hyphen shows its hyphen, and `hyphenate-character` selects another one (ADR 0222). swb had cut such words without any sign.
- The hyphen needs space, which decides more than it seems: a line whose text fits without the hyphen can end at a later soft hyphen that leaves more room, or at an earlier one.
- The first fit of the costs of `text-wrap` looked as if no rule fitted one paragraph of five. The comparison itself was wrong: it did not count a break behind `-` at the end of a line, and it held paragraphs beside floats.
  With clean data the rule when `pretty` acts came out at once.
- Chrome forgets the hyphen on a planned line if the soft hyphen is the last character of an element. swb draws it.
- Tests (`tools/macos/check.sh all`, and the lints of Linux): 9,072 passed and 2 failed. One was a time limit beside a release build and passed alone three times; the other counted the rows of two tables and had wrong numbers, which are
  corrected. The tests of Linux did not run.

## 2027-01-01: synthetic bold on macOS

- Fonts without a bold face looked too heavy on macOS, and some were not bold where Chrome makes them so. Both rules were measured with 21 fonts (ADR 0006, update): 139 of 151 drawings are as in Chrome 159, before 100.
- The system decides what is bold, and its fonts do not always say so: Impact has a weight of 400 in its file. An installed font without a bold face gets its synthetic bold above 500, a web font from 600 on.
- The review found that a bold face which a page asks for by its own name was made bold a second time: the weight came from the file there, and for about 40 faces of macOS the system says something else.
- Tests: together with the entry below.

## 2027-01-01: counter styles and the triangle of `details`

- Lists count in every style that Chrome has, in strings, in `symbols()` and in the styles of `@counter-style` rules (ADR 0220). Before, a string showed nothing and most languages had decimal numbers. All 10,268 measured
  texts are as in Chrome 159.
- The comparison of underlines had shown it: two drawings had other markers.
- The predefined styles are tables. Only the numbers of Chinese, Japanese, Korean and Ethiopic needed code. Five of 10,168 texts were wrong at first: after 1,000 in front of 万 the next group begins with a zero. Another
  112 values gave the rule.
- The triangle of `<details>` is a shape on macOS, as Chrome draws it. Its width inside of the line is the sum of two numbers that are each rounded down, and not the rounded sum.
- The circle of lists had been the edge of a round box, which snaps to whole pixels. Stroked as a path it is as in Chrome.
- The review found three rules that the tests did not ask for: a style that extends another one may not have symbols of its own, a rule inside of `@container` counts always, and `system = 'symbolic'` acts on a rule that does
  not name its system.
- Tests (`tools/macos/check.sh all`, and the lints of Linux): 9,060 passed and 5 failed while other programs used the machine; each of them passed alone. One more expected no names of counter styles and was corrected. The
  tests of Linux did not run.

## 2027-01-01: justified text and tab stops

- `text-align: justify` fills the lines, and preserved tabs end at tab stops (ADR 0219). Before, justified columns had ragged edges, and each tab in a `<pre>` was an empty box of 12 px. 152 of 163 lines of text
  are as in Chrome 159 within 0.05 px; the others have other causes, which the test names.
- This came from the drawings of underlines: two of them were different only because their text was not justified.
- What grows had to be measured for each character: an ideograph grows at both of its sides or at one, depending on what is in front of it. The specification leaves it open.
- The width of a tab depends on everything in front of it on the line, and swb measures text before it knows the line. A tab is a piece without a width now, and the line gives it one.
- The first measurements of tabs made no sense. The page had `text-align-last: justify` for another question, so Chrome had filled each line.
- `text-wrap: balance` had been off below any earlier float, so on most pages. The comparison of the same pages showed it.
- With that repaired, a heading beside a float broke after other words than in Chrome. The rules of `balance` and `pretty` were measured again with 12,000 random paragraphs (ADR 0221), and all but ten break as in Chrome now.
  The exact search for the best breaks was the wrong one: Chrome keeps only one way to each break, which is not always part of the best solution.
- The review found breaks that were planned for lines beside a float although a `<br clear>` or a tall word had moved them below it: a `pretty` heading got two lines more than without `pretty`. In Chrome the plan waits for such lines.
- A stack overflow in the test of nested flex containers came from the same change, but not from its code: the compiler had moved the layout of columns into the function that runs once for each level. It stays out now.
- A lone last word looked forbidden in text of 16 px. The title of videojs.org has one at 112 px, because the cost of it is a fixed number of square pixels.
- The review found words that `overflow-wrap` cuts: their lines were not filled, and `text-align-last` moved them, because the end of the last word counted as the end of the block.
- Ten pages with up to 300,000 letters, tabs or links take less than two seconds each.
- Tests: together with the entry below.

## 2027-01-01: the lines of `text-decoration`

- Under-, over- and through-lines have the place, the thickness and the style of Chrome, with gaps around the tails of letters (ADR 0218). They had been one solid bar, a little too low. 359 of 396 drawings of
  HTML and 73 of 96 of SVG text are as in Chrome 159.
- The rules had to be measured in device pixels and not in px: 1,600 rows at one and two pixels for a px gave formulas with one rounding each. In px no formula fitted both.
- An underline belongs to the line of text, and a line through to each text. Two sizes of text in one underlined element showed it; with one size the two rules look the same.
- The test with 436 drawings found what the comparison of pictures had not: numbers of lists were underlined. A marker outside of its item has no lines.
- The review found that the lines of 500 nested `<u>` took 6 s and 1.9 GB: each had its own gaps and its own rectangles in the same place. It also found a wavy line of 250,000 px that ended too early.
- The fonts of the test are web fonts. With the same files as fonts of the system, each line of text lies one device pixel higher, because swb rounds the height of those as on Linux.
- Tests (`tools/macos/check.sh all`, and the lints of Linux): 9,047 passed and 2 failed before the last change of the line breaks; both were corrected. After it, the tests of layout, paint, the engine, the automation and
  the window ran again: 3,896 passed, none failed. The tests of Linux did not run.

## 2027-01-01: text of SVG, in the page and in images

- Text of inline SVG is laid out by characters and drawn with the glyph masks of HTML (ADR 0217): text on a path, `textLength`, `rotate`, baselines, lines, shadows, and the methods that measure it. 1,018
  answers of scripts are as in Chrome 159.
- SVG images show their text: the badges of a README had been empty boxes. swb draws such an image as a document of its own, with its own layout and the fonts of the system. 33 of 39 test images are as in
  Chrome; before, none.
- The weight of the letters took the longest. Chrome draws strokes of text lighter than a filled path, and badges lighter than the text around them: all of them ask for
  `text-rendering: geometricPrecision`, which turns the thickening of macOS off. That was in no specification; a picture of one letter at 400 % showed it.
- "Hoefler Text" had been drawn with ornaments in place of letters, in HTML too. A comparison of 60 installed fonts found it.
- The tests of the animated clock failed with right pixels: the new item had generous bounds, so each frame drew most of the page again. Its bounds are those of the ink now.
- A test with 250 groups around a text found that the two ways to draw an image have different limits. An image that is past the limits of inline SVG stays with the library, so it loses its text and nothing else.
- The review found three ways to stop the page with one image: images in images each had the budget of the outermost, style sheets that the library skips had no limit, and the cost of selectors was not
  counted. An estimate of that cost was 30 times too high for usual sheets, so the styles count their steps now. It also found that each copy of a long text was read in full.
- A second review of these limits found eight gaps, most of one kind: the estimate and the drawing read the image with different rules (a `style` element of HTML, `@Font-Face`, a filter inside `@media`). The
  estimate has the rules of the drawing now, and what the styles paint is measured in the display list. One gap was in pages too: a custom property of 1 MB that doubles 13 times made 16 GB of text.
- The third review found what the limits had broken: the budget for paths, taken from the estimate, left out shapes of usual charts as soon as they had a label. The two counted in different units. It also
  found glyphs that cover each other, which no estimate knew, and that large ones took gigabytes, on pages too: all their masks were made before the first was drawn.
- The fourth review found that the new count took the text from usual images on screens with one pixel for a px: a seal with small letters on a ring, and a hundred ideographs. Each mask counted as
  45 µs, which is right at 50 px and four times too much at 5 px. The formula now comes from 240 measured masks and is within a quarter of them. It counts the masks that the cache forgets, too.
- Tests (`tools/macos/check.sh all`, and the lints of Linux): 9035 passed and one failed: an exit test that counts the
  differences of the canvas, of which there is one less (text in an SVG image on a canvas). The count is corrected and the test passes. A run before the last fixes had found two
  places where the new strokes of text were too coarse. On Linux the tests did not run.

## 2027-01-01: images in inline SVG

- The `image` element loads and draws its picture, in patterns and masks too (ADR 0216). 93 of 96 drawings are as in Chrome 159; the three others have their causes in the backlog.
- Chrome does not do what the specification says for an SVG image in an `image`: it draws it for the size of the rectangle. Cells with each `preserveAspectRatio` on both sides showed it.
- Chrome snaps an `img` to whole pixels and an `image` not. The soft edges broke the rule that a part of a frame has the pixels of the whole, by one level: the drawing library has two ways to fill a
  rectangle. The edges are always a path now.
- The damage test found what 82 pictures could not: a shape with a pattern stayed as it was when the image in the pattern changed. The keys were there, and the comparison did not read them.
- The review found what the drawings had not asked: a turned image in a mask was drawn without its turn, because the content of a mask had no transform groups. The new filters had
  the same error there. It also found a list that was read again for each shape with one pattern (hostile page `inline_svg_image_lists`).
- The data for `img` elements showed an old error that the original has too: an `img` kept its old picture after a script gave it a broken source.
- Tests (`tools/macos/check.sh all`, and the lints of Linux): 8986 passed and one failed, and it was right: after a script
  with very large changes the page is read anew, and an image that was already known kept the record of its old
  request although its source was another. Repaired, with a case of its own. After that the engine, the window and the automation ran again: 2881
  passed, and three ran into time limits beside another build; each passes 3 of 3 alone. On Linux the tests did not run.

## 2027-01-01: the filter element

- `filter: url(#a)` works, on SVG elements and on boxes of HTML, with all primitives but `feImage` (ADR 0215). The functions of `filter` act on SVG elements too, which they never did.
- The measurements came first this time: 248 drawings in Chrome 159 before the code was finished. Some of them changed the design: the box that a filter on HTML refers to is not the border box but
  everything that the box paints, and a filter in a hidden `<svg>` loses its floods and lights.
- Each primitive makes a picture of its own, with 8 bits per channel. That is slower than one pass but gives the same rounding as Chrome.
- Tests (`tools/macos/check.sh all`, and the lints of Linux): 8979 passed and one failed. It counts the CSS properties,
  and there are four new ones (`flood-color`, `flood-opacity`, `lighting-color`, `color-interpolation-filters`); the
  count is corrected and the test passes. On Linux the tests did not run.

## 2027-01-01: the original's M29 merged

- The 8 commits of senko/swb up to 5fa4f574 are in: multi-column layout and faster checks (ADR 0078, ADR 0079). The columns began in this port (ADR 0177) and were measured
  again there on 731 more pages, so the original's version stays, as in the last merges (docs/port-differences.md, "Features that began here and that the original has now").
- On top of it again: `background-origin: content-box` in the pieces of a box, the color of a color field in columns, and shadow roots for the observers. The tests of the readers of
  the layout with Chrome 159's numbers stay beside the original's (`multi_column_readers.rs`). The columns of a `button` are gone: Chromium makes none.
- The network loader of the original counts a request until its owner has read the end, not until it is sent, and a request that is dropped wakes the owner. Followers of a shared
  download and the thread that prepares images (ADR 0188) keep that count too.
- The original's tests now bound the CPU time of a thread, which they read from `/proc`. On macOS the clock of the thread gives it.
- The original's hook for Claude Code is left out (docs/port-differences.md, "What the original has on Linux and macOS lacks or does differently").
- Tests (`tools/macos/check.sh all`, and the lints of Linux): 8963 passed and one failed.
  The exit test of M29 asks for the backlog line about find in page in columns, which the
  merge had dropped; it is back, and the test passes.

## 2027-01-01: arrows, charts in charts, and geometry from CSS in inline SVG

- Inline SVG draws markers, nested `<svg>` elements and `switch`; `r`, `cx`, `d` and the other geometry properties work in CSS; `transform-box`, `paint-order` and `context-fill` act (ADR 0213).
- The comparison with Chrome 159 went the way that worked for gradients: 143 small drawings in one page, and a script that names the cells that differ. The first run had 99 equal,
  and nearly all of the rest had one cause: `marker` was missing from a line of the style sheet of the browser, so nothing was clipped.
- Chrome has rules for markers that no specification has, such as the direction at a segment of the length 0. Reading the parsed path was wrong for them, because the parser of a
  drawing leaves such segments out. The parser keeps them now, and the drawing skips them.
- The review found two of our own rules to be wrong. Conditions such as `systemLanguage` acted only in a `switch`, and Chrome applies them to every element that it draws. An animated `r` was
  read by the layout behind the back of the cascade, so `!important` lost; it is a declaration now, and two departures of the SMIL tests are gone.
- A second review found what that broke: the copy of an animated element that is not rendered itself stood still, because a restyle does not enter a hidden subtree. A change by a script had
  the same gap before.
- The attributes became hints for properties. The path of an icon did not: it would have made a style of its own for each of thousands of icons.
- The full check: 8929 tests passed and 8 failed. Three expected what swb did not know before (`x` and `paint-order` on SVG) and are corrected. Five ran into time limits, because three other builds ran
  on the same computer; each passed 3 of 3 alone.

## 2026-12-31: elements that enter and leave, and inert elements

- Dialogs, menus and popovers move in and out as in Chrome: `@starting-style`, `transition-behavior: allow-discrete` and `overlay` (ADR 0211). An element that leaves the top layer is gone for
  scripts at once and stays on the screen until its transition ends.
- An element that leaves must not take clicks, so the `inert` attribute and the property `interactivity` came with it. The attribute did nothing before: the page behind a menu took the Tab key.
- The comparison found an old error, which the original has too: after a script removed an open modal dialog from the document, no click reached the page any more. The change was
  noted for an element that was not in the document when the note was read, and was dropped.
- An element that a script moves in one task starts its animations again. swb compared the ends and saw no change.
- The fade over the first and the last line of a consent dialog looked like a missing scroll-driven animation. It was not: the component observes two elements of its shadow tree with itself as the
  root, and the walk from the target to the root stopped at the shadow root, so nothing was ever visible. The walk follows the flat tree now. Look at the rules of the element before you name a cause.
- The review found that a page could set `overlay` itself and so keep any element in the top layer, and that `inert` acted on elements of SVG, which Chrome leaves alone.
- Changing an animation in each frame cost the square of the number of keyframes (g_keyframes: from 1.7 GB to 89 MB). The hostile set has seven new cases.
- The full check on the Mac, with the scroll-driven animations below: 8921 tests passed and 4 failed. Three were rows that no longer differ from Chromium (`interactivity`, `getTiming()` after a
  style change, the number of properties without a computed value) and are corrected. The fourth depends on the order of network answers (docs/roadmap.md, "Load-sensitive tests"). Linux: the lint
  passes, the tests did not run.

## 2026-12-31: animations that follow a scroll offset

- `animation-timeline` with `scroll()`, `view()` and names, ranges, keyframes in named ranges, and `timeline-scope` (ADR 0210). The header of linear.app and
  the pictures that come in on it are now where Chrome has them.
- An animation of this kind can change the size that it is measured by. So that a page comes to rest, swb lays out at most twice more in a frame
  and follows a mere change of the layout for at most four frames.
- Of 420 answers 413 agree with Chrome 159. The others have a reason (ADR 0210).
- The review found that a script that changes the timing of such an animation put milliseconds into the percentages, and that a page with
  1,000 names in `timeline-scope` took 17 s: every box looked up every name. Only names that an animation asks for are looked up now.
- The data for this showed that a scroll container that is hidden and shown again keeps its offset. swb began at 0: a menu that a page closed and opened lost its place.
- The tests: see the entry above.

## 2026-12-31: web components in the HTML of the server

- The parser of a page makes shadow roots from `<template shadowrootmode>` (ADR 0205), at the start tag as Chrome does. html5ever had the hook; the sink gives the root as the
  contents of the template, so the rest of the parser did not change. Of 70 answers of a page 66 agree with Chrome 159.
- A forum that builds its pages this way looked nearly right before, because its scripts build the components again. The comparison of its boxes found the next error: `::slotted(*)` matched a slot that
  is assigned to another slot, so that slot had a box, and a picture beside it was 1043 px high and not 540. Only what arrives in the end is slotted.
- A gap came up and is next: `document.open()` and `write()` in frames do nothing (backlog, "Document replacement").

## 2026-12-31: HEVC video through the system

- The large video on the first screen of github.com is HEVC. FFmpeg's decoder for it stays out: the system has one that runs in hardware and in a process of its own, and the
  license fees are paid with it (ADR 0209).
- swb orders the pictures itself and leaves out those that need pictures from before a seek. Five files show Chrome's frames at 8 paused times each.
- The system takes changed parameter sets in a running session. The first version opened a new session for each change and lost the pictures that open groups share.
- One damaged file in about a thousand makes the decoder of the system run for ever, and the call never returns. Each session has a queue and a time limit of 5 s now. The test that damages the files
  found it; a decoder of somebody else needs such a test as much as our own code.
- The page then used five cores while the video played: a large drawing lies below it in the same layer, and each frame of the video drew it again. A video and a canvas
  have a layer of their own now (ADR 0212), and it is 1.1 cores.
- The full check on the Mac: 8873 tests passed and 5 failed. Two of `scroll_oracle` failed each time: their page has a blend mode, and since ADR 0212 it is drawn in layers, so
  the comparison of the layers with one picture ran on it for the first time. The differences are those that layers have (sampled lines of turned boxes, a heading at half a
  device px); the limits of these two pages say so now. The other three pass alone (docs/roadmap.md, "Load-sensitive tests"). Linux: the lint passes, the tests did not run.

## 2026-12-31: AV1 video

- A video on github.com stayed empty: it is AV1, and FFmpeg has no decoder of its own for it. swb has had one since AVIF images: `re_rav1d`. It decodes the packets
  of FFmpeg's demuxers now (ADR 0207).
- With the hand-written NEON code of the decoder a textured 1080p video takes 1.9 ms a frame, without it 13 ms. The feature needs only the C compiler on macOS, so it is on
  there.
- Chrome recorded the test files itself (`MediaRecorder` over a canvas). The frames at 24 paused times have Chrome's times and, within 3 levels, its colors.
- The decoder of dav1d works on several frames at once only if it is asked once for each packet. The first version asked until it said no, and each frame waited for the one before.
- The review found that frames before the start of an edit list were shown, that a caller who sends everything first would lose the last frames, and that `catch_unwind` does not contain a
  panic of the decode itself, as ADR 0055 had said for images too. The first two have tests now; the third is in the backlog. A test of all layouts of planes found a third error: gray
  video had the range of a JPEG.
- The checks are those of the entry above.

## 2026-12-31: gradients in color spaces, math functions, colors made of colors

- The header of airbnb.com had no background: swb dropped every gradient that names a color space, and style sheets made with current tools name one in all of
  them. All 14 spaces and the hue methods act now for the three kinds of gradients (ADR 0206).
- Gradients toward a corner had an angle of 45° in every box. In a wide box this is far from what the specification and Chrome have.
- Of 146 texts 141 agree with Chrome 159, and of 106 painted gradients 101 at each of 24 points. The others are departures with a reason (ADR 0206).
- The test of the texts found two older errors. `rotate(calc(3 * 45deg))` was invalid: only conic gradients took a computed angle. All properties that take an angle take
  one now. The text of math functions has Chrome's units (`calc(1in + 1px)` is `calc(97px)`). And `linear-gradient(oklab(0.5 0 0), blue)`, set by a script, was stored with `0px` in the color and then dropped.
- The page for the slowest case found a third: a linear gradient with 100,000 stops took 16 s, because the shader looks for the place of each pixel from the first
  stop on. More than 64 stops go through the shader of ADR 0206 now, in 0.3 s.
- The review found two errors at the edges: a transition hint before the first stop gave the color of the second stop to the area before both, and a `color-mix()` in
  a gradient `in srgb` lost its color space when the style attribute was parsed again. It also found that each tile of a tiled gradient computed its colors again.
- A test of sound stopped with an abort in every second run: the resampler copied into a channel layout without a start value, and FFmpeg frees what the target had.
  The line is as old as the sound, also in the original; what the stack holds decides whether it stops the browser. 0 of 300 runs fail now.
- The error in angles led to a comparison of 376 properties, values and selectors with Chrome. The missing math functions (`round()`, `sin()`, `hypot()` and 15 others) and
  units that multiply and divide are here now, and relative colors with `contrast-color()` (ADR 0208). What else is missing is in the backlog, "What Chrome 159 supports".
- A number that depends on the element (`opacity: calc(1em / 32px)`) waits for it as a declaration with `var()` does. No property needed code of its own for this.
- The review found two ways to stop the browser: each level of a nested relative color parsed all levels below it more than once, and the text of a sum of 100,000 terms was copied for
  each term. It also asked what a calculated value outside of its range is; swb had dropped `flex-grow: calc(-5)` since its first days, and Chrome takes 0.
- Colors with `none` had a rule for each function. One rule for all of them, "the component that means the same", replaced them, and the measured cases agree better:
  466 of 486, and the others differ in digits or in the text of percentages.
- The full check on the Mac: 8867 tests passed and 3 failed. All three compare with Chromium
  148: it had no missing components in `rgb()`, `hsl()` and `hwb()`, and no angles in `calc()` of
  `rotate`. The third counts the pixels of a page that differ: 107 more of them on a photo pass the
  tolerance, although the gradient over it is nearer to the reference (1.64 levels instead of 1.83
  in the mean). Their expectations are corrected, and they pass. Linux: linted, not run.

## 2026-12-31: icons in web components, files from scripts, radio buttons

- The icons of a large shop were white squares: their masks are in the shadow trees of its components, and swb looked in the document. A reference
  has its tree now (ADR 0204). Of 87 cases in shadow trees 24 agreed with Chrome before, 83 now; the other four are missing features.
- The specification gives a reference the tree of its rule. Chrome gives it the tree of the element, also for `:host` and `::slotted()`. Measured before it was built.
- `DataTransfer.items` works: upload widgets put files into it and give its `files` to an input. An input that has the list follows its later changes, as in Chrome.
- The test of that found an older error: `new FormData(form)` was empty for a form that a script made and did not put into the page. Such a form gives its
  entries now, also with controls that were removed from the page.
- Radio buttons of such forms had no groups: a script that builds a form and checks one button left the others checked. The groups follow Chrome in 155 of 162
  measured answers, outside the page and in it. In Chrome the newest button wins (inserted, moved, checked by its attribute, renamed), and a button that loses is as
  if the user had changed it.
- A box that takes its width from its height is at least as wide as its content (ADR 0202, section 5), as Chrome has it: 2,125 of 2,184 generated cases agree, 1,078 before.
  This removed 16 of the 34 departures of the M28 probe, and both of those for macOS.
- The review found that a script could make the same large file count many times, or copy it: files that scripts give to an input are at most 256 MB together now,
  and each one is held once. A script that checks and unchecks the buttons of a large group in turn costs a walk of the group each time, in Chrome too (1.2 s for
  8,000 buttons); swb stops that work for a task after 4 million nodes (`MAX_RADIO_WORK`).
- The full check on the Mac: 8,834 tests passed, 7 failed, all in tests that wait for a time or an order, beside builds in another tree. Six passed alone
  (one of them in 2 of 3 runs, again beside a build); the seventh is `probe_net` (1 of 3 alone, as before). Linux: linted, not run.

## 2026-12-31: size keywords, aspect ratios, percentage heights and the file field

- The button bar of a large site ran out of its page, because `min-width: fit-content` did nothing. The keywords of the content acted in one property of one kind
  of box. They act in all size properties and containers now (ADR 0202).
- Logos in headers with a fixed height were narrower than in Chrome: an image that stretches takes its width from its height, also when the header computes the
  sizes of its content.
- Icons with `height: 100%` in buttons, and icons with `width: 100%` in links that fit their contents, had no size and were invisible. In a table with a
  height, a box with `height: 100%` stood above its cell.
- Pages that go through all combinations were quicker to make than to choose cases by hand, and each of them found rules that the hand-made ones did not. Of
  44,494 cases 32,607 agreed with Chrome before, 43,046 now.
- A file field on macOS has a real button and the name of the file beside it (ADR 0195, section 9).
- The generated pages had no flex item with a ratio whose content is wider than the ratio makes it. A test of Chromium's answers from M28 had: there the
  new code gave 160 px in place of 300. 520 more cases agree now in all but 12, which are in the backlog. Keep the old tests next to the generated ones.
- The full check on the Mac: 8,830 tests passed, 3 failed. One was the error in flex items, one an outdated expectation, both corrected; the third
  is `probe_net`, which depends on the order of two answers (1 of 3 alone, as before). After the correction the six crates that it reaches
  again: 4,484 passed, 2 failed (`probe_net`, and a count of departures that is corrected). Linux: linted, not run.

## 2026-12-31: `@scope`

- A large shop puts the variables of its design in an `@scope` rule, and swb dropped it: the shop had no colors and spaces. The rule works now, with its
  interface for scripts (ADR 0201), in documents and shadow trees.
- What the specification leaves open was measured in Chrome 159: 103 sheets, most with a scope in a scope or in a style rule.
- Random pages differed from Chrome in 3 % of the cases, always with scopes in each other. A small program that
  follows the definition word by word agreed with swb in all of 480 pages, and with Chrome in 478: there Chrome's answer depends on what it styled before.
- The tests of changes passed at first with parts of the code taken out. Their random selectors were so special that a scope almost never
  matched. Now each part that is taken out makes one fail. To be done with every random test: break the code once and look.
- The full check on the Mac: 8,824 tests passed, 4 failed. Three were lists of what swb does not have or of the names on `window`, and are
  corrected; the fourth is a WebGL test that waits too short beside a build (3 of 3 alone, as before). Linux: linted, not run.

## 2026-12-31: flex and grid containers align as in Chrome

- Looked at 40 pages beside Chrome. The most frequent difference was the place of boxes in rows: links a few px too high, buttons in a
  column in place of a row, images without a height.
- Baselines (first and last), `wrap-reverse`, `safe`, percentage heights inside items, and form fields that shrink now act as in Chrome
  159 (ADR 0200). Of 100 random flex containers 53 were equal before, now 98 to 100; of 100 random grids 70, now 97 to 100.
- What an item with an `auto` height gives to a percentage inside is not yes or no: a flexible item in a column without a height has a height that is
  fixed, but no base for percentages. 10,288 cases, one for each way to combine them, agree in all but 20.
- 756 measured cases are a test now. They have no text, so they hold on each system.
- The full check on the Mac: 8,808 tests passed, 1 failed: `module_graph_probe_cases_match_chromium`, which depends on the order of the
  network answers (2 of 3 alone, as before). Linux: linted, not run.

## 2026-12-31: conditions of JavaScript that jump

- Counted first: 956 million instructions on eight large pages. The most frequent ones are moves, named reads, and chains of `x.tag === 5`, not
  the arithmetic of the benchmarks.
- A condition now jumps by itself, without a Boolean, and a call writes its result where it is used (ADR 0199). The small benchmarks take 6 % less time.
- 3,000 random conditions run as the test of each statement and as a value, and must agree in the result and in the order of the calls.
- Not done: the second parse of a function reads the functions inside it again (56 % of its text). The numbers are in the backlog.
- The full check: see the entry below.

## 2026-12-31: sheets that arrive and containers restyle what they reach

- The two causes that still computed all styles of a page are gone (ADR 0198): a sheet that arrives, changes or goes, and a query container whose
  size changes. The styles of eight large pages take 2.4 s in place of 4.8 s
  together, and all work of the pages 26.6 s in place of 29.6 s.
- A stylist now has parts, one for each sheet. A rule that came or went restyles the elements that it matches. This is enough: an
  element that no changed rule matches has the same rules in the same order as before.
- The random pages found a fault that is also in the original: an element with a running transition took the shared style of a sibling when the
  rule with `transition` went. In Chrome 159 the transition goes on.
- The check on 37 real pages: 9,770 partial results, each equal to a full computation.
- The full check on the Mac, together with the entry above: 8,803 tests passed, 4 failed. One was a fault of the change of the fields below (the scroll
  width of a field), and is corrected there. The other three are known to depend on the load; alone they pass. Linux: linted, not run.

## 2026-12-31: the text of fields

- The search field of a large site showed two texts on each other: its placeholder has `opacity: 0`, and `::placeholder` took only a color and a font. It is a
  box now, to which background, border, padding, opacity, transforms and shadows apply.
- A long text in a field ran over the icon at its right. It ends at the content box now, with an ellipsis if the style asks for one.
- Sizes measured in Chrome 159 show one rule that explains many cases: the height of a text field and of a select is that of one line of the first
  font, and nothing in the text or the placeholder changes it. A line height that is not greater than the font size does not apply to a text field at all.
- What is left is in the backlog ("Forms, the rest of the text fields").

## 2026-12-31: a change restyles only what its rules can reach

- Measured first: on most of eight large pages the styles were the largest cost of the page, more than the scripts. They now take
  4.7 s in place of 10.9 s together, and all work of the pages 29.1 s in place of 35.4 s (ADR 0197). A profile page
  computes 2,444 elements after its changes in place of about 50,000.
- No single cause stood out. Names of classes were compared as text again and again; a new shadow tree or a filled slot threw
  away all styles; and one rule without a useful key made the keys of all others worthless.
- Styles that are computed for fewer elements can be wrong without a sign, so most of the work was the check. Random pages with random
  rules compare each result with a full computation (150,000 pages in the longest run), and so do random shadow trees that a script changes.
  They found three faults that are older than this work and also in the original.
- The random pages did not find what the real ones did. A build that compares each result, on 34 real pages, showed two more: on a page with
  `@property` all styles counted as changed after each sheet that arrived, and on pages that end with a shadow tree the icons
  made with `<use>` lost the rules of the page. The second is in the full computation, so no comparison of the two on simple pages could
  show it.
- The review found no wrong style, but three pages that could stop the browser: many rules whose `:has()` can stand on any element, a subtree
  that is taken out again and again, and a slot with 100,000 nodes of fallback content. Each has a test with a time limit.
- The full check on the Mac: 8,786 tests passed, 3 failed that are known to depend on the load; alone each passed 9 times
  of 9. Linux: linted, not run.
- Next: sheets that arrive one by one and query containers, which still compute all styles: about an eighth of the work
  that is left on these pages. Then the JavaScript engine (docs/macos-port.md, "Next steps").

## 2026-12-31: M29 maintenance, the exit test and the exit measurements; M29 done

- Two read-only reviews gave 34 items. The cleanups change no rendering (`just snapshot` byte
  equal, 418 files): `columns/slice.rs` in four files, the containing blocks of the positioned pass
  in one type, shared helpers for edges and for the probe tests, stale backlog lines.
- The tools end swb too when they are killed (`leftovers.guard()` in `hostile`, the automation, the
  GUI, media and audio tools and the tests of the tools), not only Chromium. The private PipeWire
  daemon of `just pw-private start` stays until `stop`, as it must. `guard()` has a lock: four
  threads of `hostile` started four watchers, and one whose pipe closed would have ended swb
  processes that still ran.
- Measurements at f2e53fd0 (`out/m29/exit/`): 14 page fixtures equal the M28 exit; 15 of 17
  JavaScript fixtures too, the other two vary from run to run at the base as well (js-senko-rts:
  its low mode in 5 of 10 runs at the base, 6 of 10 now). All hostile sets pass (1,037, 42 and 10
  cases; the known failure `nest-div-100000`).
- Wikipedia with its references in two columns: geometry 0.9964 to 0.9978 at the widths of the
  zoom levels (0.41 before). At a zoom below 100 % it is 0.70 to 0.77: every reference is in
  Chromium's column, but margins are not truncated to 1/64 device px (known since M24). Each step of
  the error is at most 0.06 px, the sum at most 4.7 px over 9,600 px.
- Speed (`perf`, base 1c5b9728 against the final code, best of three runs of 20, six pages): equal
  within 1 to 2 % in every stage, also for hover and scroll.
- `m29_exit.rs`: the verdicts of the 7 works items (item 3 met, the others met with listed
  departures) and six guards (1,243 probe cases, the departure tables, the backlog lines, 15 hostile
  cases, the scores).
- The workflow of ADR 0078 in M29: a full check takes 11 to 14 minutes (33 to 45 before), the
  hostile set 9 minutes in the default build (31 before), the last check with media and WebGL 26
  minutes. From the commit of the last feature to this one: 0.9 hours (3.2 in M28), as the cleanup
  and the exit test started before that commit. A second review of a fix round found two
  regressions: it was worth its 10 minutes.
- Decisions for the owner's review (each taken as recommended):
  1. Lines beside a float that a column break moves are not laid out again (3 of 130 pages as on
     real sites): the design cuts one finished column. A second layout is in the backlog.
  2. The rounding of margins at a zoom below 100 % stays in the backlog: no visible difference.
  3. Find in page: swb has none, so columns needed nothing there. It is a feature of its own.
  4. Known differences in paint: masks, `opacity`, cut sticky boxes, and the rectangles of rotated or
     scaled boxes in columns (backlog).

## 2026-12-31: M29 step 3: the accuracy of columns

- 260 new pages, 130 as on real sites and 130 that mix everything, against
  Chromium 148: 168 matched after step 1, 197 match now; of the real ones 127
  of 130.
- Fixed: table rows with a height; absolutely positioned boxes across columns
  and in the balanced height, also in inline boxes; stretched flex and grid
  containers; margins and top edges of flex and grid items; the margins of
  floats and the boxes beside them; columns in columns.
- The three real pages that are left have lines beside a float that a break
  moves. The design (one strip, then cuts) does not lay out lines again; ADR
  0079 has a sketch of a second layout. Backlog.
- 13 of the 63 pages that differ do so without columns too (`direction: rtl`,
  the margin of the last child in a box with `min-height`).
- Three small pages that hang Chromium are a hostile case; swb lays them out
  in about 0.1 s.
- The review found three errors that the 260 pages did not show or that a
  vague cause in the list hid (a badge in a link, a stretched card, the top
  margin of a float at the top of a column). Its pages are cases now.
- A second review, of these repairs alone, found two regressions: a positioned
  box in an inline-block counted for the height of the columns, and a float
  with a negative top margin left its column. 57 cases more, 465 now.
- Three tests that wait in real time failed beside other test runs:
  `refresh_by_meta` (0.2 s to spare for four page loads),
  `blob_sheets_and_fonts` and `ends` of `websocket_probe` (a fixed wait, then
  a look at the server's log). The first has more time, the others wait for
  the entry in the log. Each passes 20 times alone and 10 times under load.
- The workflow of ADR 0078 after two steps: a full check takes 12 to 14
  minutes (33 to 45 before), a step 58 to 65 minutes of an implementer
  (median 81 before).
- Next: the end of the milestone (cleanup, measurements, exit test).

## 2026-12-31: M29 step 2: columns painted and read

- Boxes that continue in several columns are painted as Chromium 148 paints
  them. It paints borders, radii, shadows, outlines and groups for each
  piece, not the whole box and then cut, as the fork assumes. Backgrounds are
  placed in the whole box, inside the borders that the piece has.
- The rules between the columns are drawn from the rectangles that the layout
  keeps: a change of their color or style needs no layout.
- Scripts and observers see the whole box where they do in Chromium; the
  caret keys keep their place in the column. ADR 0079 has the table of the
  readers. The frame damage, the paint-only path and the scroll that moves
  pixels needed no code; their tests have sessions with columns now.
- 112 cases in `tools/probes/multi-column-paint.json`. The cases that stay
  different (masks, `opacity` and sticky boxes that are cut, dash patterns)
  run too: the test has swb's answer for each.
- The review found one error (`IntersectionObserver` ignored a transform on a
  cut box) and that a shadow with a negative spread has an edge at a break.
- Find in page is not in swb, so there was nothing to adapt.
- Next: step 3 (accuracy of the layout), then the end of the milestone.

## 2026-12-31: M29 step 1: the layout of columns, and the end of Chromium

- The properties and the layout of multi-column containers, from the fork
  (ADR 0079). The content is laid out once as one long column; the finished
  fragments are cut into columns.
- 394 of the 406 pages of the fork and 147 of 152 cases of swb match
  Chromium 148, among them Wikipedia's references at eight widths. The
  differences are listed in the test (`DEPARTURES`) and in the backlog.
- New against the fork: layout units of the page scale, no columns in
  buttons and `-webkit-box`, and limits that hold for spanners, table columns
  and empty pieces. No page of the snapshot changed; `perf` shows no cost
  without columns.
- The review found a quadratic loop (40,000 empty flex items beside a high
  one: more than 90 s, now 0.35 s). The fix round found a similar one for
  grid items across rows.
- The development machine ran out of memory and froze. A script of an agent
  ran generated column pages in Chromium, six at a time; some of them hang
  Chromium, which then takes about 0.4 GB of memory per second. The time-out
  of the script killed only `uv`: Chromium stayed and grew.
  - A watcher process now ends everything that a tool started when the tool
    or its `uv` ends in any way (`tools/swbtools/leftovers.py`).
  - The probe ends a page that hangs Chromium after 15 to 40 s and names it.
  - The tools put their temporary files in `tmp/`, also when they are not
    started by `just`; the instructions for agents no longer name the
    scratchpad, which is in `/tmp`.
- Next: step 2 (paint and the readers of the layout) and step 3 (accuracy).

## 2026-12-31: Faster checks, part 3: the load-sensitive tests

- 44 of the 48 entries left `tools/load_sensitive.toml`: a failure of one of
  those tests is real again. Four stay, each seen once.
- The proof is the new `just repeat FILE TEST...`: 20 runs alone and 10
  beside busy loops (5 and 3 for a test over 20 s). The busy loops did not
  show every fault; 6 to 60 copies of a test on one or two CPUs did.
- Four causes were in the product code, not in the tests:
  - `swb-net`: the loader lowered its count of unsent requests after it sent
    the completion. When the network thread lost the CPU between the two, a
    page in virtual time waited for an answer that it already had. The owner
    of the loader now lowers the count when it reads the completion
    (`unread_requests`).
  - `wait_until_loaded` jumped the virtual clock to due frames and idle
    periods, which it does not run: a page with one of them waited, at full
    CPU, until the deadline. It jumps to script tasks only.
  - `run_event_loop` with a very short time could end before its first turn.
    It now takes at least one.
  - The automation step `eval` gave a promise 30 s of real time and hid the
    time-out. It now has the patience of the step runner and logs the error.
- The other causes were in the tests: a fixed wait, a limit in real time, two
  network threads in a race. docs/testing.md has the table of causes and
  repairs. `race_game` runs 6 cases at once instead of 3: 229 s alone, 532 s
  before.
- The review found no fault in the product code, but one loss in the tests:
  the longer limits of the shared helpers also removed a guard, the 5 s after
  which a script that became too slow failed its test. The helpers of `engine`
  and `web` now fail a script that uses more than 10 s of CPU time, which
  does not depend on the load.
- The test run beside the review found one more: `websocket_probe` `talk`
  closed its connection before the last echoes had come. The case now waits
  for them; Chromium gives the same values.
- The WebGL checks, which no commit of M27 and M28 needed, showed a limit
  that had been passed unseen: a new script runtime has 525,351 bytes with
  the names of WebGL (524 KB without). The limit of that build is now
  527,000.
- The full check with media on this code: the 398 programs in 6.5 minutes
  and the media tests in 6, both green without one false failure.
- The hostile set: 9 minutes with 4 cases at a time on a quiet machine (31
  one after another). The 10 cases that stopped early in part 2 pass.
  `workers-large-messages-at-the-same-time` stopped early in 1 of 6 runs of
  the last commit and 3 of 6 of this one: the page had 4 s beside its 128
  busy workers. With 10 s both pass 10 of 10.
- Next: M29 (multi-column layout), when the owner says so. It is measured
  after two feature steps and at its end (ADR 0078).

## 2026-12-30: the memory of removed nodes comes back

- A node that left the document and that nothing reaches gives its memory back (ADR 0196). Before, an arena only grew, and after
  1,048,576 nodes ever made a page could make no more. A page that replaces 200 rows 800 times now stays at 77 MB; before it
  took 452 MB.
- The id of a node has a generation. An id that a table forgot to drop is harmless then: it names nothing. The dangerous mistake is
  the other one, a node that goes although something still needs it. So the engine can search in every turn of the event loop
  (`SWB_RECLAIM_STRESS=1`), and its own tests run that way.
- The mutation, resize and intersection observers no longer hold themselves. They live as long as what they observe, so a
  cycle of an observer, its callback and a removed tree goes too.
- The strict run found what the review and the ordinary tests had missed: the page forgot the element under the pointer when a script
  removed it, so the next `mouseover` did not come.
- The review found eight faults. Four are the same thought: a new node in an old slot is not what `NodeId::from_index` names, and
  an order of ids is not an order of creation. The others: the file input whose panel is open, the undo of a removed editor, the
  ids of a document that a script made, and an arena that was full before it searched.
- One of the new hostile pages, almost as many nodes as an arena holds, lost its scripts although there was room for them: after a search
  the page waited too long for the next one. Now three quarters of the room are enough for a search.
- 8,772 tests pass on macOS, and 3,453 of the engine, the bindings and whole pages with a search in every turn. One more failed in the
  full check (`module_graph_probe_cases_match_chromium`), load-sensitive and known (roadmap, "Load-sensitive tests"). The simulated check
  for Linux found an unused field of the number, date and color fields.
- Next: a faster JavaScript engine (docs/macos-port.md, "Next steps").

## 2026-12-30: number, date and color fields

- The fields for numbers, dates, times and colors are no longer text fields on macOS (ADR 0195): a number has arrows, a date has
  parts that digits and arrow keys fill, and the panels are the calendar, the clock and the color panel of macOS.
- The parts are boxes of layout with the pseudo-elements of Chrome, because pages hide the arrows and stretch the icon
  over the whole field. The keys, the events and the sizes were measured in Chrome 159.
- All unit tests passed while every date field was 6 px too high. Only the picture next to Chrome's showed it: the boxes of the parts
  counted the initial `border-width` although they have no border. The sizes of all types have a test against Chrome now.
- The review found ten faults. The two that matter most: what the user did in a second panel was lost, and a script could open
  panels again and again without a click. Each has a test.
- Found on the way: `Page::caret_area` did not count the place of a field in its parent, so the window of an input method
  was in the wrong place, also in the original. A selector with an unknown `::-webkit-…` pseudo-element made its whole
  rule invalid.
- 8,744 tests pass on macOS. Three more failed in the full check: two had listed the sizes of a color field and the rule
  `::-webkit-scrollbar` as differences from Chromium, which they no longer are; the third is load-sensitive and known (roadmap,
  "Load-sensitive tests"). On Linux, where the fields are text fields, the old sizes stay in the test.
- Next: the memory of removed nodes (docs/macos-port.md, "Next steps").

## 2026-12-30: gradients, patterns and masks of inline SVG

- Inline SVG has paint servers, `<mask>` and text in `<clipPath>`, and boxes of HTML can refer to clip paths and masks with
  `url(#id)` (ADR 0194). The label of the "Sign in" button of a payment company shows for the first time.
- 142 cells were measured in Chrome 159, and swb has the same colors at every compared point. Three things were not what one would expect: a
  missing mask hides a box of HTML but not an SVG element, a missing clip path still makes a stacking context, and
  percentages in a definition refer to the `<svg>` around the definition. swb had the last one wrong for clip paths since
  ADR 0023.
- The new hostile pages found a fault that is older than this work, and also in the original: a single circle in a small `viewBox`
  stopped the page, because the rasterizer calculates in fixed point. Far paths are now clipped before they reach it.
- 8,714 tests pass on macOS. Five more failed in the full check: two had listed `stop-color` as missing and are corrected, three
  are load-sensitive and known (roadmap, "Load-sensitive tests").
- Next: number, date and color fields.

## 2026-12-30: the style sheets of `@import`

- `@import` loads its sheet (ADR 0193). Before, swb read the rule and declared its layer, but the imported rules did not exist, so
  a page that splits its style in this way showed without a part of it.
- The specification does not say when the rest of the sheet applies, and Chromium has two answers: the sheet of a `link` waits for
  all its imports, the rules of a `<style>` element do not. The events have a rule of their own too: only a failed import of the sheet
  itself is an error.
- Most of the work was in the model, not in the loading. The rule owns a sheet like any other, so that the stylist, the scripts and
  the shadow trees each needed only a few lines.
- Measured on the way and corrected: which rules end the part of a sheet where `@import` may stand, the type and the encoding of
  linked sheets, and `@charset`.
- A chain of imports has no natural end. The depth and the bytes have limits; 32 small files that each import the next one twice would
  be four billion sheets.
- 8,701 tests pass on macOS. Three more failed in the full check. Two of them had expected the old behaviour (a sheet of any type) and
  are corrected; the third is load-sensitive and known (roadmap, "Load-sensitive tests").
- Next: SVG masks and text in clip paths (docs/macos-port.md, "Next steps").

## 2026-12-30: the window scrolls the page while the page is busy

- On macOS the wheel and the trackpad no longer wait for a script (ADR 0192). The window moves the kept layers of the last frame
  itself and tells the page how far. On a page whose script works 400 of each 450 ms, a scroll of 3.5 seconds shows 206 frames
  in place of 31, and the time in which the picture stands still falls from 2.9 seconds to 2 ms.
- The page has to know the wheel first where a listener can cancel it, and where something inside the page scrolls. So
  each frame brings the boxes of these places. The rest of the design follows from one rule: when the window is not sure, the
  page decides, as before.
- Nothing has to be corrected when the page catches up: an order says how far the window has moved, a frame says which orders it
  has, and both sides round with the same function.
- An idle page draws the next rows of tiles ahead, so that the window has something to show.
- The review found five real faults: a page with too much work in one tile drew it again for ever while it was idle; what had
  changed below the viewport a moment before was never drawn ahead; a panel that opened got the wheel only after up to
  0.4 seconds; boxes far below were unknown to a window that is far ahead; and a movement could reach the next document. Each
  has a test now.
- What still waits for the page: scroll containers and frames inside it, the keys, and pages that are one picture because their
  content blends with several layers (roadmap, "Kept layers").
- Next: `@import` in style sheets.

## 2026-12-30: the original's M28 merged

- The 14 commits of senko/swb up to b36795f1 are in: CSS nesting, the exact move of the pixels at a scroll, the Web
  Animations API, and a second set of CSS properties (3D transforms, `border-image`, smooth scrolling, scroll snap and more).
  They began in this port and were measured again there, so the original's version stays, as in the last merge
  (docs/port-differences.md, "Features that began here and that the original has now").
- On top of it again: columns, `font-kerning`, kept layers and drawing on several cores, images off the page's thread, the
  layout of the changed part, a thread for each page, and the trackpad. Its gestures had to fit into the original's
  scroll animations: the page follows the fingers at once, and snaps to the nearest position after the gesture.
- Events of a wheel in pixels are not notches. Without that, a mouse with fine steps would have started an animation for each
  pixel.
- The random scrolls of the original failed here in 12 of 2,500 cases, because the random pages of this port have composited
  groups and the original's have not. The error is in both: content that is fixed inside an element whose opacity is
  animated left old pixels behind at a scroll (ADR 0075, "Update").
- On two test pages the kept layers sample the copies of a border image and a text in perspective in another way than a full
  raster. That is not wrong to the eye; the scroll oracle allows it for these two pages only.
- 8,660 tests pass on macOS. Two more failed in the full check, both known: the order of network answers (roadmap,
  "Load-sensitive tests").
- Next: see docs/macos-port.md, "Next steps".

## 2026-12-30: each page of the window of macOS has a thread

- The window no longer waits for a page (ADR 0191). On large pages it did not answer for 0.6 to 3.5 of the first 8 seconds; now
  the longest answer takes 38 ms. Next to a busy page, a new tab, a change of the tab and typing in the address field
  take at most 16 ms.
- `gui/host.rs` is the page's half, `gui/view.rs` the window's. Orders go one way, state, news and frames the other way, all of them
  as data. Linux has the same two halves on one thread, so there is one code for both.
- What took the most care is what the window used to ask in the middle of its work: is the key taken, what is selected, where is
  the caret. Each of them is now a question with an answer that comes later, perhaps for a tab that the user has left.
- The review found one real fault there: the find bar opened when the page answered, so next to a busy page the letters after
  Command-F went into the page. The bar has the keyboard at once now, and shows after 100 ms or when the page leaves the key to it.
- The tests found that the thread of a closed tab never ended, because the network of its page can wake it and so keeps
  its channel open; and that a panic could get lost when the window looked at the page twice. A trial in the window with a build that
  panics on purpose found a client that waited for the answer of a dead page.
- A trial that had the wrong name of a variable found that the browser did not end while a download waits for the user's
  answer to macOS ("may swb use this folder?"). The window does not wait for that thread any more.
- "Half as many frames" on one page was the display: a new window opens on one with 30 Hz or on one with 60. Compare
  frame rates only with the display known.
- 8,599 tests pass on macOS. Three more failed in the full check, all of them known: two pass alone, and one fails now and
  then alone too (roadmap, "Load-sensitive tests").
- Next: a page's scroll without its script, or a process for each page.

## 2026-12-30: Faster checks, part 2: the full check in parallel

- `just check-all` (ADR 0078 sections 7 and 8) runs every check of a commit
  with one summary, bound to the git tree of the files. `just test` and
  `just test-media` run 6 programs at a time and repeat each failure alone.
  `just hostile` runs 4 cases at a time and repeats alone what the load can
  cause.
- Measured, each time while the owner's programs or an agent used the
  machine: the last check one after another took 46 minutes, the same
  checks with `just check-all` 16, 24 (the race game failed under load and
  ran again) and 14. All ran the same 398 programs and 7,202 tests. With
  media 24 minutes (60 to 65 before).
- Proof: a test and a build broken on purpose, each reported as REAL
  FAILURE. New load-sensitive tests: `script_animations`, `workers` and
  `media_playback_api`, all time limits or fixed waits.
- The hostile set in parallel: 16 minutes beside a full check (31 alone
  before). 10 of the 1,022 cases stopped at the 5 s script limit on the busy
  machine; all others gave the result of the M28 exit or better. The 10 run
  again on a quiet machine with the repair of the flaky tests.
- The review found no way to a false green in the run itself, but gaps
  after it: the comparison with the commit, a run that did not end, and
  undecided tests after a media build. All fixed, each with a test.
- CLAUDE.md "Maintenance": the end of a milestone runs its parts at the
  same time.
- This part came before the repair of the flaky tests, because that takes
  longer; so the repair already gets the fast check.
- Next: the repair of the flaky tests, then M29.

## 2026-12-30: Faster checks, part 1: the sessions of the implementers

- The owner found the last milestones too slow (M27 10.4 h, M28 14 h). An
  analysis of both: the implementers waited for 60 % of their time (builds,
  tests, `sleep` after the job had ended); the full check used 2 of 20
  threads; 17 of 20 full checks were red, almost always from tests that
  fail only under load. The owner approved a plan in three commits: the
  sessions of the implementers (this one), the repair of the flaky tests,
  the full check in parallel. The level of proof stays the same.
- ADR 0078: all builds and tests run at the lowest priority, so that the
  owner's programs go first; `just job` and `just wait` instead of
  `sleep`, which a hook refuses; `just test-crates` runs 6 test programs at
  a time and repeats failures alone; the list of load-sensitive tests is a
  data file; one build for all commands of the edit loop; the Python tests
  run 4 at a time.
- Measured: all 398 test programs 9.5 minutes (28 one after another), with
  the same programs and the same number of tests; the 204 of `style`, `web`
  and `engine` about 3; the Python tests 77 s (274).
- Changed from the plan: no kept worktrees for the implementers. Claude
  Code pins an agent to the worktree in which it starts. A fix round
  continues the same agent instead, so its build stays warm.
- Found by the parallel run: Chromium refuses a screenshot of a page that
  has no frame yet; the capture helper asks again.
- The review found two ways to a false green in the new test runner (failed
  doc tests that `just retry-undecided` forgot; a crash after a failed test
  that passed alone) and some smaller faults; all fixed, each with a test.
- The full check, one program after another for the last time: three tests
  failed, all on the list, and passed alone (`aborted_stalled_requests_...`
  1 of 3, beside other work).
- Next: the repair of the flaky tests.

## 2026-12-29: a layout of the changed part only

- A layout keeps its results, and the next one takes those of the boxes that are the same (ADR 0190). On twelve real pages
  the layouts after the first take 1.2 s together, 3.6 s before; on a news page one that a script asks for takes 1.7 ms, not 14.
- No change of the page needs a rule. Each layout still builds its box tree, compares it with the last one, and a box whose
  subtree is equal takes over its old number; results are kept by number and by the sizes that they were made for. The
  comparison names every field, so the compiler asks about a new one.
- That a layout is a function had to be made true first. A container that measured a box left its height behind for the
  boxes inside, and lines were placed by their position in the formatting context, which rounds by what is above.
- The check mode compares each such layout with one from nothing. 734 layouts of 24 real pages: no difference. The test that
  changes every element of 24 documents in 15 ways found the errors before that; deliberate errors showed two cases that it
  lacked.
- The review found what the tests could not: old results stayed for a while, by number and not by size, and 300 changes in
  a list of 20,000 paragraphs took 1.3 GB (154 MB now); and clip paths that refer to each other took exponential time to compare.
- Two tests knew more than they said. One took the address of the fragments for "no layout ran"; a repaint copies fragments
  that the memory shares, so it counts layouts now. The scroll oracle had no tolerance on macOS because no pixel had needed
  it: positions differ in the last bit now, and three pixels of a curve do, as on Linux.
- 8,590 tests pass on macOS; three more fail under load only and pass alone.
- A measurement that shows no change can be one of the old program: a build script had copied the last binary after a
  failed build. It deletes the binary first now.
- Next: pages apart from the thread of the window.

## 2026-12-29: the original's M25 to M27 merged

- The 31 commits of senko/swb up to 6f155a35 are in. Most of them took features from this port (from 71049cec) and measured
  them again in Chromium 148, so both sides had a version of `WebSocket`, `contenteditable`, the 2D canvas, XML, XPath,
  Resource Timing, `FontFace` and more. The original's version stays, because it was measured and reviewed twice; what it left
  out was put back on top of it (docs/port-differences.md, "Features that began here and that the original has now").
- Four switches for macOS are gone: the `Referer` and `Sec-Fetch-*` headers, `text-align` of boxes without offsets and the
  refresh of a page work on all systems now.
- What the compiler did not see: a trait method with a default body that the merge dropped. `EngineHost::set_control_value`
  was gone, the code compiled, and no script could set the value of a field. A script that compares the methods of every
  `impl` with those of both parents found it at once and found no other; it is worth running after each merge with many
  conflicts in trait code.
- Tests of both sides found the rest: a list that says "swb differs here" fails when swb does not differ any more, which
  named each place where one side had what the other side only listed.
- Chrome 159 (our measurements) and Chromium 148 (the original's) differ in small things: the `command` event is composed,
  `shadowrootslotassignment` counts, `FontFace` has `width`. swb keeps `width` and follows 148 in the other two.
- A test that failed under load was a real fault of macOS: a server that closes a kept connection between the check of the
  pool and the next read makes the system refuse the time limit of the socket (`EINVAL`), and the request was not repeated.
- The exit tests of the original pin its lists of departures and backlog lines. Nine tests failed because the port is closer
  to Chromium in those places (requests with `crossorigin`, preloads in Resource Timing, `caret-color`); the lists are shorter now.
- 8,585 tests pass on macOS; 2,050 of 2,071 WebGL pages of Khronos, as before.
- Next: a layout of the changed part only.

## 2026-12-29: images do not stop a scroll

- A page in a window has its images decoded and reduced on up to 4 threads of the loader, before their load ends (ADR
  0188). A scroll over 108 AVIF photos has no gap between its pictures any more; before, the gaps of a scroll of 5 s came to 5.1 s.
- The request carries the work, so the page knows no state between "loaded" and "decoded", and no order of events needed
  a rule. The one thing that changed for scripts is that a small image can finish before a large one that was asked for
  earlier, as with any network.
- The first version still stopped for 0.2 s at photos of 12 megapixels: the first draw made the reduced copies. The page
  knows the box of the image before the request, so the same thread makes them now.
- The scroll over real pages showed what the page of photos could not. A news page stood still for 5.2 s, before and after:
  its script asks for a size in the `load` event of each image, and one turn handled all images that were there. A turn
  spends 8 ms on them now, then the window draws; 0.4 s is left, which is one task of the page.
- The review found that a broken image in a frame could keep the room of a valid one, and that images far away got reduced
  copies that nobody reads.
- A test of the loader found that the thread for navigations never ended: each closed page left one.
- An image that arrives keeps the layout now if the layout read nothing of its size that is different (ADR 0189): 631 of 753
  images on eight real pages. The check mode of the paint-only path is the oracle for it, which made the test short.
- To keep the last layouts for sliders that change a style and take it back brought nothing on these pages. It is not in.
- Next: a layout of the changed part only. It is what the news page needs.

## 2026-12-29: M28 accepted; the M28 records

- The owner accepted M28 and the seven decisions of its review as
  recommended. The M28 plan and step results move from the roadmap to the
  milestone records ("M28", the text of 3e6b76ec); the roadmap keeps a
  summary. `m28_exit.rs` cites the milestone records.
- Next: before M29, an analysis of where the time of a milestone goes
  (M28: about 590 minutes of implementer sessions, more than half of it
  in builds, tests and waits for them), with the owner. M29 (multi-column
  layout) is planned after it.

## 2026-12-29: M28 exit test; M28 done

- `m28_exit.rs`: the verdicts of the 10 works items with their maps and
  seven guards (tests, 1,258 probe cases in 8 files, departure tables,
  backlog lines, 43 hostile cases, the exact damage oracle, scores). The
  hostile-file guard of the shared helpers also handles files whose
  helpers are not cases.
- M28 took from the fork CSS nesting (ADR 0074), a scroll that moves the
  pixels of the last frame, exact (ADR 0075), the Web Animations API (ADR
  0076), and the second set of CSS properties: `aspect-ratio` on
  controls, the rare records and small properties, `border-image`, 3D
  transforms, smooth scrolling and scroll snap (ADR 0077). Every value was
  measured again in Chromium 148; Chromium differed from the fork's
  Chrome 159 in `aspect-ratio` on selects and text areas, the start frame
  of a smooth scroll, the wheel and the keys, and the snap after a wheel.
- Decisions for the owner's review (each taken as recommended inside its
  step):
  1. The scroll that moves pixels is exact: no tolerance in the oracle
     (the owner's rule). The first wheel step at the top of github-swb is
     about 0.5 ms slower than a full raster; the other steps are faster.
  2. Chromium 148 on Linux animates wheel notches (120 px in about 195
     ms) and key scrolls (150 ms); the GUI does the same, tests and the
     automation API scroll at once unless they turn it on. The GUI still
     scrolls 48 px per wheel line, Chromium 120 px per notch (backlog;
     a change of the GUI's feel, so not changed without the owner).
  3. Web Animations: when a script animation and a CSS animation start in
     the same task, Chromium's composite order depends on a style flush
     between them (50px without, 35px with); swb follows Web Animations 1
     section 5.4.2 (35px).
  4. `contain: paint` and `content-visibility` flatten a 3D context in
     swb, as CSS Transforms 2 says; Chromium 148 keeps the 3D context.
  5. Costs: CSS nesting +2.2 % on the style sheet stage of GitHub; 3D
     transforms 0.015 to 0.03 ms of display list time on pages without 3D
     (backlog); 100,000 nested `<q>` take 574 MiB (a style copy per mark;
     backlog).
  6. Snapping: every scroll of a script, of the automation API, of the
     history and of the zoom snaps to the nearest position (the zoom and
     the history restore are not measured).
  7. Work: steps 1, 2 and 4 ran side by side (separate crates), the later
     steps were stacked on the patch of the step before; one stacked step
     did not compile after the fix round below it (step 6 on step 5), and
     the review found it.

## 2026-12-29: M28 maintenance and the exit measurements

- Two read-only reviews of the M28 code gave 17 items: stale ADR text,
  one mapping written twice, long functions split, the records sync and
  the 3D planes of the display list in their own modules, a generated
  view that makes a missing rare-property arm a compile error, shared
  probe-test helpers. `just snapshot` stayed byte equal (418 files). The
  rest went to the backlog.
- Two fixes: a scroll in a document without a layout keeps its offset
  again (an edge case of step 9), and the `swb-net` cache test waits for
  its third block instead of depending on the timing (it failed in 3 of
  10 full checks of M28).
- The exit measurements at e3cc702d: the page fixtures equal the M27
  exit, the JavaScript fixtures equal or higher, the hostile set passes
  (two cases that failed in the full run pass alone: the memory of
  `dialog-modal-over-100000-nodes` varies from 519 to 619 MiB at the same
  commit, measured against five commits of M28 and the base).

## 2026-12-29: M28 step 9, scroll snap

- Scroll snap from the fork's e03fbc72 (ADR 0077 section 13), measured
  again in Chromium 148 with 148 probe cases, 66 of them in a window with
  the real wheel and keys.
- Chromium 148 differs from the fork's Chrome 159 rules: after the wheel
  it snaps in the wheel's direction, not to the nearest position; headless
  wheel deltas add up and snap to the nearest.
- The review found that scrolls outside the snap code kept a stale snap
  element; the fix routes every scroll through one entry.

## 2026-12-29: M28 step 8, smooth scrolling

- Smooth scrolls of scripts, links and the history, and `scrollend`, from
  the fork's e03fbc72 (ADR 0077 section 12). Chromium 148 gives the
  fork's Chrome 159 curve; its start is one frame later than the fork's.
- Learned: Chromium on Linux animates wheel notches and key scrolls too
  (the fork did not). The GUI now does; tests keep instant scrolls.
  Side finding: the GUI scrolls 48 px per wheel line, Chromium 120 px per
  notch (backlog).

## 2026-12-29: M28 step 7, 3D transforms

- 3D transforms from the fork's e03fbc72 (ADR 0077 section 11): the
  fragment tree's matrix is projective; planes of a 3D context paint by
  depth; perspective layers are drawn with an inverse mapping.
- Changed from the fork after measuring Chromium 148: the scrollable
  overflow uses the parent's perspective, the edges of projected layers
  are anti-aliased from the group's bounds.
- The review found sites that still mapped boxes with the full map; for a
  box across the eye plane that gave the mirrored image only, so clicks
  on its visible part missed. Each site now has a test.

## 2026-12-29: M28 step 6, `border-image`

- `border-image` from the fork's e03fbc72 (ADR 0077 section 10), with the
  values of Chromium 148 (the full text form, slices that round half up).
- Learned: stacking a step on the code of a step whose fix round is still
  open breaks when the fix round changes the same lines: step 5's fix made
  a `match` exhaustive, and step 6 added five variants against the old
  catch-all. The review found it; a step that adds properties should
  start on the fixed tree of the step before.

## 2026-12-29: M28 step 5, rare records and small properties

- The properties that few elements set live in two shared records behind
  `ComputedStyle` (from the fork's e03fbc72, ADR 0077): 16 bytes per
  style for all of them; steps 6, 7, 8 and 9 add their properties there.
- 16 properties: `caret-color`, `scrollbar-color`, `text-align-last`,
  `quotes`, `paint-order`, `background-blend-mode` with an effect, ten
  more parsed without one. Chromium 148 differs from the fork's Chrome
  159 in the `page-break-*` names, the computed `background-blend-mode`,
  `orphans` up to 32767 and `quotes: auto` per language.
- Learned: Playwright hides the caret in screenshots; the probe tool
  shows it with `"caret": true`.

## 2026-12-29: M28 step 3b, the rest of the Web Animations API

- The constructors, the playback methods, `commitStyles()`, the events and
  the removal of replaced animations, from the fork's 0f84f148 (ADR 0076).
  All 28 rows that waited for this step match Chromium 148.
- Learned: Chromium decides at the call of `finish()` or `cancel()`
  whether an event comes (a listener added later in the same task gets
  none); swb does the same now. The fork had it as a departure.
- The JS collector got a late phase for the animations of lost elements
  (`crates/js`); a host that does not ask pays one test per collection.

## 2026-12-29: M28 step 3a, the Web Animations model

- `Element.animate()` from the fork's 0f84f148, cut to the model (ADR
  0076): the animations of scripts share the records, the timeline and
  the frames of the CSS animations; each animated property has an effect
  stack with `add` and `accumulate`.
- Chromium 148 gives the values that the fork measured in Chrome 159 on
  macOS in all 55 rows. Decision for the owner's review: when a script
  animation and a CSS animation start in the same task, Chromium's order
  depends on a style flush between them; swb follows the specification.
- The fork's model lost the `transitionend` of a transition that a script
  finished; fixed. The review's fast path keeps pages with CSS animations
  only at the cost of the base.

## 2026-12-29: M28 step 2, a scroll moves pixels

- A scroll of the viewport moves the pixels of the last frame and draws
  only what differs (from the fork's f32455ba, ADR 0075), with exact
  pixels as the owner asked: the fork's oracle allowed 1 % of the pixels
  off by 2 levels; swb's has no tolerance.
- Exactness came from three changes of the raster (the offset is
  subtracted after the scale, halves round up, linear gradients are drawn
  in bands of the page) and from damage for what still differs. Random
  scrolls at large offsets found two inexact frames in 30,000 (rounded
  borders) after the first version passed every test: tests at offsets
  near powers of two matter.
- A wheel step on github-swb takes about half the time; Wikipedia and BBC
  gain little (the copy of the move costs about what the raster saves; a
  ring buffer of rows would avoid it).
- Learned: the bench compared a cold region raster with a warm full raster;
  both stages start with empty caches now.

## 2026-12-29: M28 step 4, `aspect-ratio` on controls

- From the fork's dc4c69c2 (ADR 0077): buttons and the other controls
  follow `aspect-ratio`; flex and grid containers with a ratio grow to
  their content.
- The fork's 23 cases (Chrome 159, macOS) were not enough: the probe
  file of 551 cases showed three rules where Chromium 148 differs from
  the fork (selects and text areas in both axes, controls in a grid
  area, the flex base size of a stretched ratio item), and a rule for the
  content of every button. 61 departure rows stay.
- Step 4 ran beside steps 2 and 3a and is committed before step 2, whose
  review is still open.

## 2026-12-29: M28 step 1, CSS nesting

- Style rules in style rules, `&`, nested conditional rules and `@layer`,
  `CSSNestedDeclarations` and their CSSOM, from the fork's d790de38 (ADR
  0074). The stylist resolves `&` when it collects the rules, so the
  rule tables and the ancestor filter still apply; caps bound the size of
  the resolved selectors.
- The fork's Chrome 159 values became `css-nesting.json` (216 cases),
  measured in Chromium 148: 6 departure rows, none about nesting itself.
- Steps 2 (the scroll that moves pixels), 3a (the Web Animations model)
  and 4 (`aspect-ratio`) run beside step 1: they change other crates or
  start on top of step 1's patch.

## 2026-12-29: M27 accepted; the M28 plan

- The owner accepted M27 and the seven decisions of its review as
  recommended (2026-12-29).
- The plan and the step results of M27 moved to the milestone records
  ("M27", text of 6f155a35); the roadmap keeps a summary. `m27_exit.rs`
  cites the records.
- The M28 plan: 10 works items in 11 steps from the fork's commits
  d790de38 (CSS nesting), f32455ba (the scroll that moves pixels),
  0f84f148 (the Web Animations API), dc4c69c2 (`aspect-ratio` on
  controls) and e03fbc72 (the second set of CSS properties, split into
  five features), in the fork's order. The scroll that moves pixels must
  give exact pixels; otherwise it stays on a branch and the owner looks
  at a build. Step 8 measures whether Chromium on Linux animates the
  steps of the wheel. The fork's 3D transforms, the scroll and the model
  of the Web Animations go to `implementer-hard`.

## 2026-12-29: M27 exit test; M27 done

- `m27_exit.rs`: the verdicts of the 7 works items with their maps and
  six guards (tests, 1,950 probe cases in 15 files, departure tables,
  backlog lines, 34 hostile cases, scores). The helpers that the exit
  tests of M24 to M26 each copied are shared now; the three tests check
  at least what they checked.
- M27 added `WebSocket`, `EventSource` and `BroadcastChannel` (ADR 0072)
  and editable content with `execCommand`, `Selection.modify()`, the
  clipboard and compositions (ADR 0073), from the fork's commits
  9c082ed4 and 7fc3005c, every value measured again in Chromium 148.
- Decisions for the owner's review (each taken as recommended inside its
  step):
  1. The keys of Linux only; the fork's macOS keys are not taken. The
     fork's editing cases were measured again with Ctrl for the word keys.
  2. The fork's socket limits stay (64 sockets per page, 128 per
     process), with Linux's limit of 1024 open files as the reason.
  3. `BroadcastChannel` reaches the documents and workers of one page,
     not other pages (swb has one page per window); a broadcast that the
     budget cannot copy to every receiver goes to none.
  4. Departures: `permessage-deflate` (swb offers none); an event stream
     with a charset other than UTF-8 fails, as in Chromium; a closed
     `EventSource` keeps its TCP connection until the server sends or
     closes (backlog: the loader cannot wake a blocking read);
     `caret-color` is not done (backlog); a `DataTransfer` holds at most
     1,024 types (Chromium has no cap); 69 + 67 + 30 + 8 + 55 editing
     rows, each with what Chromium does and what swb does.
  5. Costs that a page controls: one `indent` costs time linear in the
     nesting depth, so a loop that nests 10,000 levels takes 14 s (the
     script time limit stops it); a motion step costs time linear in the
     text of its paragraph; the nodes of deleted inserts stay in the
     arena (no collection, limit 1,048,576 nodes).
  6. The page has a clipboard of its own (in memory); the window gives it
     the system's. The input method of the window has no window test:
     Xvfb has none. The owner can try typing, Ctrl+B, undo, copy and
     paste in a `contenteditable` page, and an input method, in the GUI.
  7. js-senko-rts is bimodal at the base too (backlog). The net media
     cache test failed in 5 of the 7 full checks of M27 (passes alone;
     the WebSocket tests in its binary are the suspected cause); the
     backlog item names the fix of the test.

## 2026-12-29: M27 maintenance and the exit measurements

- Exit measurements at f8377da9 on a quiet machine (`out/m27/exit/`): the
  14 page fixtures equal the M26 exit; the hostile set passes in the
  default (979 cases: 935 ok, the known failure `nest-div-100000`, 43
  skipped), media (42) and WebGL (10) builds.
- Learned: js-senko-rts is bimodal (pixels about 0.75 or about 0.998).
  The base 4ca064b1 gives 4 low runs of 6 with its own binary, the final
  code 6 of 9; the single run of the M26 exit was a high one. Not caused
  by M27; a backlog item.
- Maintenance: two read-only reviews; the code that `WebSocket` and
  `EventSource` shared moved to `live_table.rs`, the editing tests share
  one support module and one departure helper, grapheme steps exist once,
  stale ADR text fixed (ADR 0073; pointers from ADR 0028, 0031 and 0057 to
  ADR 0072). One contradiction was a doc error: the `DataTransfer` of an
  input event keeps its data, as the backlog said. `just snapshot` byte
  equal.

## 2026-12-28: M27 step 6, motion, the clipboard and compositions

- `Selection.modify()`, the caret keys, the clipboard events and the
  paste of markup through allow-lists, compositions and the input method
  of the window (ADR 0073 sections 10 to 13); 301 cases measured in
  Chromium 148.
- Decision: the page has a clipboard of its own (in memory) that the
  window replaces with the system's, so the shortcuts work the same in
  tests and in the window and no test touches the system clipboard.
- Learned: the window had two `arboard` handles (the address field and
  the page); on X11 two owners of the clipboard can take it from each
  other (review). Chromium 148 keeps 100,000 types in a `DataTransfer`
  (175 s to fill); swb stops at 1,024.

## 2026-12-28: M27 step 5, execCommand

- The formatting, block, link and insert commands and the
  `queryCommand*` methods (ADR 0073 sections 7 to 9); 839 cases measured
  in Chromium 148. The fork's 204 cases with these commands agree with
  Chromium 148.
- Learned: a command that changes nothing still fires `input` and makes
  an undo step in Chromium 148. `outdent` on 20,000 paragraphs used 24
  GB (quadratic); it now works from the last paragraph. Each
  `insertImage` left its parsed fragment in the arena, which has no
  collection (review).
- Decision: one `indent` costs time linear in the nesting depth, so a
  loop that nests 10,000 levels takes 14 s; the script time limit stops
  such a loop between two calls.

## 2026-12-28: M27 step 4, editable content

- The fork's editor (7fc3005c, its ADR 0168; swb's ADR 0073) for `contenteditable` and
  `designMode`: the edits, the events, the core commands and undo. The
  fork's 873 cases from Chrome 159 on macOS became probe cases with key
  steps; 737 of them (those of this step) measured in Chromium 148 on
  Linux, with Ctrl for the word keys.
- Learned: Chromium 148 makes every element editable in design mode,
  also under `contenteditable=false` (the spec lets the nearest attribute
  win). One key in a document of 100,000 elements costs a layout of
  50 to 90 ms, as the same change by a script does.
- Decision: no `caret-color` yet (swb has no computed value for it); the
  caret has the color of the text.

## 2026-12-28: M27 step 3, EventSource and BroadcastChannel

- `EventSource` on the streaming bodies of `fetch()` and
  `BroadcastChannel` on the port hub, from the fork's 9c082ed4 (ADR 0072
  sections 8 to 10), measured again in Chromium 148. The simulated probe
  server of the Rust tests got per-request answers, timed parts and held
  bodies.
- Decision: no messages between pages (the fork's `BroadcastGroup` for
  tabs stays out); a broadcast that the budget cannot copy to every
  receiver goes to none.
- Learned: the step was built on step 2 before its review fixes, and one
  fix removed a method as unused that this step calls; the stacked base
  did not compile until the method came back. A review fix that removes
  code must check the next step's patch.

## 2026-12-28: M27 step 2, WebSocket

- `WebSocket` and `CloseEvent` from the fork's 9c082ed4 (ADR 0072),
  measured again in Chromium 148 through the probe files of step 1. The
  Rust tests run the cases against a Rust version of the probe tool's
  socket server; `SocketDialer::to_address` sends the cases' URLs to it.
- Decision: the fork's limits stay (64 sockets per page, 128 per
  process); the reason is Linux's soft limit of 1024 open files, which
  the HTTP pool, fonts, media and the GPU process share.
- Learned: a page that queued 64 MiB on a fast server held the shared
  pump thread until all was written (review): writes now stop after
  256 KiB per turn, as reads do. A failed socket logged a warning each
  time; the hostile case with 10,000 constructors found it (now 20 a
  process, then debug).

## 2026-12-28: M27 step 1, sockets in the probe tool

- The probe tool's case server speaks WebSocket (RFC 6455, written on the
  Python standard library) with a script per socket resource, and a
  resource can answer each request differently and keep its body open,
  for `EventSource` reconnection.
- Three probe files measured in Chromium 148: `websocket.json`,
  `event-source.json`, `broadcast-channel.json` (68 cases). Chromium 148
  agrees with every value of the fork's Chrome 159 tests.
- Learned: Chromium splits a long message into frames of 31 to 131 KB,
  waits more than 5 s for the answer to its close frame, follows 301 and
  307 redirects of an event stream, and ignores the transfer list of
  `BroadcastChannel.postMessage()`.

## 2026-12-28: M26 accepted; the M27 plan

- The owner accepted M26 and the five decisions of its review as
  recommended (2026-12-28).
- The plan and the step results of M26 moved to the milestone records
  ("M26", text of 4ca064b1); the roadmap keeps a summary. `m26_exit.rs`
  cites the records.
- The M27 plan: 7 works items in 7 steps from the fork's commits
  9c082ed4 (sockets) and 7fc3005c (editing), with the later changes of
  their files up to the pin. The probe tool first gets a WebSocket server
  and event streams that change per request; then `WebSocket`,
  `EventSource` and `BroadcastChannel`; then editable content,
  `execCommand`, `Selection.modify()`, the clipboard and compositions.
  The fork's editing cases (Chrome 159, macOS) are measured again in
  Chromium 148 on Linux, with the keys of Linux.

## 2026-12-28: M26 exit test; M26 done

- `m26_exit.rs`: the verdicts of the 10 works items with their maps (tests,
  probe files and cases, departures, hostile cases, backlog lines) and seven
  guards. Its review found that departures built in code were counted by
  call sites (rows in loops escaped): the seven tests now assert their row
  counts. The probe row counts of `dom-xpath.json` (2,416) and
  `dom-view-members.json` (364) were one too low in the docs.
- Decisions for the owner's review of M26:
  1. The canvas departures: lossless WebP (Chromium is lossy below quality
     1), JPEG without chroma subsampling (pixels up to 172 levels off at
     sharp color edges), the blur of thin shapes (cause unknown), no taint
     for `drop-shadow(currentcolor)`, SVG bitmaps past swb's bitmap limits
     refused (Chromium makes 100000 x 100).
  2. Each worker that draws text loads its own system fonts (about 6 MiB;
     128 workers about 0.8 GiB): a thread-safe `FontContext` is a larger
     change, in the backlog.
  3. The set values of the initial-value table: only keywords (46 of 52
     measured other values still read the initial value).
  4. GitHub's polyfill of `command` no longer runs, because swb has the
     native members (the GitHub tests pass).
  5. Before the M27 exit test: move the helpers that the M24 to M26 exit
     tests copy into the shared exit guards (backlog).
- Next: the owner's review of M26. After it: the M26 plan and results move
  to the milestone records, then the M27 plan (editing and sockets).

## 2026-12-28: M26 maintenance and the exit measurements

- Exit measurements at 76f0820a (`out/m26/exit/`): the 14 page fixtures
  equal the M25 exit (the base of M26); the 17 JavaScript fixtures equal or
  higher (js-senko-rts 0.9981 to 0.9983, js-super-on-and-off-road 0.9862
  to 0.9864); the hostile set passes in the default (900 of 945 ok, the
  known failure `nest-div-100000`, 43 skipped), media (42) and WebGL (10)
  builds. `pointer-lock-motion` failed once under load (its steps send
  motions while a new lock is pending) and passed 3 of 3 alone: added to
  the load-sensitive items.
- Maintenance (two read-only reviews, 25 cleanups and 4 behaviour items
  found, 20 cleanups done by me): dead code in `swb-dom` and the command
  buttons, one borrow helper for the canvases of `swb-web`, one lookup of
  a canvas element's size, the PNG export in one function, comments
  without the fork's Chrome 159 values or ADR numbers, ADR 0051 marks what
  steps 8a and 8b superseded, the modules of steps 5 to 8b in
  `docs/architecture.md`. `just snapshot` byte equal (418 files). The
  behaviour items and five low-value refactorings are in the backlog.
- The step 8b review found that each worker had its own canvas budget;
  the shared cap is a rule for later features in workers: a budget that a
  page can multiply by starting threads needs a cap shared by the page.
- Next: the exit test `m26_exit.rs`, then the owner's review of M26.

## 2026-12-28: M26 step 8b, bitmaps, offscreen canvases, SVG images

- The fork's `ImageBitmap`, `OffscreenCanvas` and SVG images on canvases
  (3c61292c, a273dbfe; ADR 0071 sections 8 to 10), measured again in
  Chromium 148 (probe `canvas-2d-bitmaps.json`): the crop numbers wrap as
  `long`s, a missing resize side rounds up, `low` and `medium` resizing
  are equal, `none` and `from-image` both apply the Exif orientation, a
  canvas draws an SVG without a size at its own size, and `convertToBlob`
  settles after a `setTimeout(0)`.
- The two 2D context interfaces share one implementation
  (`context_members!`); a worker gets a canvas budget and the system
  fonts at its first text.
- Decision: the dedicated workers of one page share one canvas budget of
  512 MiB (the review found 128 workers with 512 MiB each). The system
  fonts of workers stay one copy per worker: sharing them needs a
  thread-safe `FontContext` (backlog).

## 2026-12-28: M26 step 8a, canvas shadows, filter and exports

- The fork's canvas layers, filters and encoders (3c61292c, ADR 0071
  sections 5 to 7), measured again in Chromium 148 (probe
  `canvas-2d-effects.json`). The fork's three box blurs blurred nothing
  below a deviation of 1.6; Chromium's edge follows a Gaussian within 3
  levels, so swb uses the kernel below a deviation of 8 and the boxes
  above it.
- Chromium keeps more of the peak of a small shape (a 1 px point at
  `shadowBlur` 2: alpha 57 against 37). One linear kernel does not give
  both this and the edges of wide shapes; the cause is a backlog item.
- Decision: WebP stays lossless (the `image` crate has no lossy
  encoder; a script that decodes the file gets the exact pixels), and
  JPEG has no chroma subsampling; both are listed departures.
- The owner restored Chromium build 1223 in the shared Playwright cache.

## 2026-12-27: M26 step 7, canvas text and paths

- The fork's canvas text, `Path2D` and patterns (3c61292c, ADR 0071),
  measured again in Chromium 148: Chromium shapes word by word unless
  kerning or legibility is asked for, synthesizes small caps at 0.7 of the
  size, and places `top`, `middle` and `bottom` by the OS/2 typographic
  em box; swb follows all three.
- The probe tool's Chromium 148 was missing during this step (another
  project's Playwright removed build 1223 from the shared cache); the
  implementer installed the same build privately in its worktree for its
  probes. The owner is asked to restore the shared copy.
- Decision: stroke coverage keeps swb's area sum where two half-covered
  edges share a pixel (Chromium combines them as 1-(1-a)(1-b)); a listed
  departure with its tolerance.

## 2026-12-27: M26 step 6, declarative roots and view members

- Declarative shadow roots of scripts, the view members and small
  `Document` members from the fork (0d6be9d4, ADR 0036 amendment),
  measured again in Chromium 148: `shadowrootslotassignment` is ignored,
  `attachShadow()` on a declarative root keeps the template's flags, the
  caret follows the element at the point (the fork took the nearest text).
- Decision: `lastModified` stays the current time (swb does not keep the
  `Last-Modified` header of a document; a listed departure).
- The full check: fmt, clippy and cargo-deny passed; `just tools-check`
  had 4 failures because Playwright's Chromium 148 (build 1223) was gone
  from `~/.cache/ms-playwright` (another project's Playwright removed it at
  17:53; none of the 4 tests reads step 6's code); `just test` then found
  one departure row of `small_gaps.rs` that step 6 changed (`ShadowRoot`
  has `getHTML` and `setHTMLUnsafe`), fixed and its test binary run again.

## 2026-12-27: M26 step 5b, control members and button commands

- `valueAsNumber`, `valueAsDate`, `stepUp()`, `stepDown()` and button
  commands from the fork (0d6be9d4), measured again in Chromium 148:
  `CommandEvent` is not composed, `close` names the button as the source
  of the toggle events, steps of dates take whole units (Chrome 159
  differed in each).
- Decision: swb keeps stepping numbers as doubles (Chromium steps in
  decimal; a listed departure).

## 2026-12-27: M26 step 5a, customized built-ins and ElementInternals

- Step 5 did not fit one session: 5a (customized built-ins,
  `ElementInternals`, `:state()`) and 5b (the control members and the
  commands) are separate commits.
- From the fork's 0d6be9d4 (ADR 0035 amendment); Chromium 148 differs
  from the fork's Chrome 159 values in the order of the form callbacks and
  the place of `is` in `outerHTML`.
- Review fix round: the cost of changes in trees outside the document,
  the size check of FormData values before the copy.
- Decision: `:state()` keeps the dependency on `:defined` (a change
  restyles the document); an own key is in the backlog.

## 2026-12-27: M26 step 4, fonts of scripts

- `FontFace` and `document.fonts` as in Chromium 148 (fork 0d6be9d4, ADR
  0051 section 13 amendment); the IDL generator knows `setlike`.
- Review: five should-fix findings in a fix round (the cost of waiting
  `load()` calls, a copy before a size check, the matching of rule faces
  with a missing descriptor measured in Chromium, stale references, the
  departure list).
- Decision: a missing weight or style descriptor matches as `normal` for
  all faces, as in Chromium (it changes the composite fonts of rule faces
  that differ only so; no page snapshot changed).

## 2026-12-27: M26 step 3, XPath

- XPath 1.0 from the fork (ADR 0070), with Chromium 148's rules measured
  in 2,416 probe rows; iterators become invalid after a change of their
  document's tree (a version per document, counted only after the first
  iterator).
- Review fixes: the version count starts only for iterators; a throwing
  resolver getter is reported, as in Chromium.
- Decisions: swb keeps limits on expressions (nesting 128, height 256)
  where Chromium has none; `namespace-uri()` keeps the empty string of
  XPath 1.0.

## 2026-12-27: M26 step 2, XML documents

- XML documents of scripts, `CDATASection` nodes, `XMLSerializer`, the
  XML parser of `DOMParser` and the XML documents of `XMLHttpRequest`
  (ADR 0069, fork 0d6be9d4, 39d14ac7, cf68aa15, e68bcf2e). `innerHTML`
  parses XML in an XML document (the fork parsed HTML there; Chromium 148
  parses XML).
- The fork's probe rows (Chrome 159) give the same values in Chromium 148.
- Review fixes: the type of a partly copied `CDATASection`; a declared
  UTF-16 label decodes as UTF-8.
- Decisions: the depth limit stays 512, the same as for HTML (Chromium:
  5,000; backlog); the error messages stay swb's (Chromium's come from
  libxml2).

## 2026-12-27: M26 step 1, set values and reflected members

- `getComputedStyle` gives the keyword that a page sets to a property of
  the initial-value table (60 properties, 8 prefixed names,
  `font-synthesis`, `text-emphasis`), and the CSS-wide keywords and
  `all`: the declaration goes through the cascade, and the computed style
  keeps it in one optional shared record, inherited by the properties
  that inherit. Layout, paint, the CSSOM, `CSS.supports` and `@supports`
  do not see it. Other values keep the initial value (listed departures).
- The obsolete members of the element interfaces and the string members
  of `ARIAMixin` (fork 4e721b24): 122 + 44 members equal to Chromium 148.
- Review fixes: a color alone in `text-emphasis`; `all` as a declaration
  of each property, so `revert-layer` decides over it (the departure
  "`all: revert-layer` acts as `unset`" went). The first full check found
  two departure rows that the step changed; the second check ran on the
  fixed tests.
- Decision: the values that are not one keyword keep the initial value;
  a grammar for each of the 60 properties would cost more than the pages
  need.

## 2026-12-27: M25 accepted; the M26 plan

- The owner accepted M25 and its decisions (2026-12-27). The open item,
  the initial-value table, takes the recommendation: the table stays,
  and `getComputedStyle` also gives the keyword values that a page sets
  (M26 step 1).
- The plan and the step results of M25 moved to the milestone records
  ("M25", text of e87e0e12); the roadmap keeps a summary.
- The M26 plan (roadmap): 10 works items in 9 steps (step 8 in two),
  from the fork's commits 0d6be9d4, 39d14ac7, 3c61292c, a273dbfe and
  4e721b24: the reflected members, XML documents and their parser,
  XPath, the fonts of scripts, custom elements and forms, declarative
  shadow roots and the view members, and the rest of the 2D canvas with
  SVG images. The fork's hand-written Chrome 159 outputs become probe
  cases in Chromium 148.

## 2026-12-27: M25 step 6, the exit test; M25 waits for the owner's review

- `crates/automation/tests/m25_exit.rs`: the verdicts of the 8 works
  items (4, 6, 7 and 8 met; 1, 2, 3 and 5 met with listed departures)
  with their maps and guards (roadmap, "M25 step 6: results").
- The decisions of M25 for the owner's review (each followed the
  orchestrator's recommendation; the entries of the steps give the
  reasons):
  1. Open: the initial-value table of `getComputedStyle` (step 4, ADR
     0067) gives the initial value also for a property that the page set
     but swb does not parse (it read `""` before; Chromium reads the set
     value). The table fixes miro.com; keeping the declared value of those
     properties would fix both.
  2. Behaviour changes that pages can see: web fonts over http(s) are CORS
     requests, so a font of another origin without
     `Access-Control-Allow-Origin` no longer loads (step 1, as Chromium);
     `fetch()` and XHR refuse `about:` URLs (step 2, as Chromium); rounded
     corners clip `<img>` content and `text-align` moves static positions
     on all platforms (step 4, measured in Chromium 148 on Linux; round
     avatars on github-swb).
  3. Left out: the `Gamepad` interfaces and events (step 3a);
     `IntersectionObserver` entries for elements of frames and the entry
     of a worker's script in its owner's timeline (step 3b); the fork's
     linear-gradient hints (step 4); image bands (step 5: faster, but one
     level of difference in the bbc snapshots).
  4. Method: step 3 split into 3a and 3b; step 3a and later steps started
     on top of the previous step's patch before its review; the
     maintenance before the exit test; the reviewer's fix for the unread
     `fetch()` bodies replaced by an eviction of the oldest (step 3b).
  5. Tests: three failures in the full checks counted as load-sensitive
     (`slow_replay` in step 2 and `media_element` in step 5, both shown to
     be older than their step; `youtube_watch` in step 3b, not reproduced
     in 13 runs, cause not found); js-super-on-and-off-road counted as
     within its spread (mean 0.0004 lower).
  6. Costs: the interpreter's fast path makes plain array reads 3 %
     slower (typed arrays 15 to 21 % faster, array writes 13 to 25 %).
- Next: the owner's review of M25. After it: the plan and the results of
  M25 move to the milestone records, then the M26 plan (DOM members, XML,
  the 2D canvas).

## 2026-12-27: M25 maintenance and the exit measurements

- Exit measurements at 0774ce63 on a quiet machine (`out/m25/exit/`):
  the 14 page fixtures at least at the base (github-swb up, the `<img>`
  clip); JS fixtures: js-senko-rts pixels 0.7505 to 0.9981, no real loss
  (js-ars-technica's 0.9980 was one run, three reruns give the base
  0.9990; js-super-on-and-off-road is within its spread, see below); the
  hostile set passes in the default (844 ok, the known failure
  `nest-div-100000`), media (42) and WebGL (10) builds. The timing of
  step 5 is in `docs/performance.md`.
- Decision for the milestone review: js-super-on-and-off-road varies from
  run to run in its animated scene: the base 0.9854 to 0.9868 (mean
  0.9861, 8 runs), the final code 0.9852 to 0.9862 (mean 0.9857, 10
  runs); outside the scene the pixels are equal, and two base runs differ
  in the scene as much as base and final. Counted as within the spread.
- Maintenance (two read-only reviews, one implementer, 40 items found, 30
  done): the referrer rules in one place (`document_referrer`,
  `swb_net::referrer_origin`), comments without the fork's Chrome 159
  values, the probe-test helpers shared in `probe_site.rs`, the image
  bands under a test switch with a test, ADR 0068 for the raster on
  threads, hostile case names without the `m25-` prefix, ADR and
  architecture pointers. `just snapshot` byte equal. The items that change
  behaviour or need a measurement are in the backlog ("M25
  maintenance").
- The maintenance runs before the exit test this time, because it renamed
  test helpers and hostile cases that the exit test maps.
- Next: the exit test `m25_exit.rs`, then the owner's review of M25.

## 2026-12-27: M25 step 5, the raster on threads

- Composites of large layers, opaque video frames and image fast paths
  run on up to 6 threads, from the fork's code (ec4716dc, db458fdc,
  6367f900); the pixels are those of one thread, the snapshots are byte
  equal. The paused-video fix is in.
- Decision for the milestone review: image bands stay off on all
  platforms (faster, but they change the bbc snapshots by one level);
  their code stays for the backlog item on bit-exact bands.
- The implementer's worktree was made in the fork's clone, because the
  orchestrator's shell had changed into it before the agent started; the
  agent worked in a clone of main, and the fork's clone is clean again.
  The orchestrator no longer changes into other directories.
- Next: the exit of M25.

## 2026-12-27: M25 step 4, rule lookup, Exif, conic gradients

- Rule lookup by the rarest class, initial values in `getComputedStyle`,
  Exif orientation, conic gradients and gradient masks, the `<img>` clip
  and static positions with `text-align`, from the fork's code
  (ac85ce0d, dc4c69c2, 5bab7c2f, 6dba543a, 4e721b24) measured again in
  Chromium 148. ADR 0067.
- The two measure-first items: Chromium 148 on Linux clips `<img>`
  content to rounded corners and moves static positions as the fork's
  macOS code did, so both are on for all platforms (one difference: the
  indent also applies after a block child).
- Decisions for the milestone review: the initial-value table hides the
  value that a page sets for a property that swb does not parse (it read
  `""` before; Chromium reads the set value); the fork's linear-gradient
  hints are not taken; WebP keeps its stored orientation (Chromium 148).
- The review found no must-fix item. The hint curve is now made once per
  gradient (it cost 6.5 times the time of a gradient without hints).
- Next: step 5 (raster threads, image bands, the paused video).

## 2026-12-26: the original's M24 is done, merged

- Merged the 3 commits of senko/swb up to f8b88997: the exit of page zoom, its maintenance and the changed rules for
  checks. 13 files had conflicts.
- A zoom during a load goes to the new site once its response head is in. The original notes the head where it reads a
  whole response. Here a navigation takes another way, because it can be a file to save, so nothing noted its head. It
  is noted there now, and the head of a file is not.
- The tabs share the zooms here. `Page::refresh_zoom` would have given the zoom of the shown site to the new one if a
  tab was shown while such a load ran; it changes the shown page only.
- The list of a `select` is placed with the zoom of the page that is shown.

## 2026-12-26: kept layers and the graphics card

- The window of macOS keeps the pixels of a page in layers and lets the graphics card put them together (ADR 0187). The
  page with an animation over its whole window takes 3 ms for a frame, 44 ms with the bands alone and 210 ms at first; in
  the window it shows every picture of the display. A step of a scroll takes 0.4 to 3 ms on five pages, 38 to 87 ms
  before.
- The division of the list is on all systems and has no part that knows Metal. A small compositor in software draws the same
  pictures for the tests, and the frame oracles of the engine compare every frame of their pages with one raster.
- What the measurements in the window found, and the benchmark did not:
  - The main thread waited 25 ms for each frame at a display of 30 Hz. A thread waits now.
  - Two small parts far from each other were one raster, with a filter over everything between them.
  - The parse of long `data:` addresses took 16 % of the main thread, at each use of the image. The key is kept now.
- The page has the rate of the display. A display of 30 Hz got two rendering updates for each picture.
- The last look at the log found a warning that the old way did not give: a blur was left out while a page loaded. A
  large layer that shrinks slowly had four times the pixels that it showed. Its resolution has finer steps now: 3 frames
  of the first 12 s take more than 30 ms, 13 before.
- The review found the errors that no page had shown: what a page that scrolls sideways puts above a fixed box, a
  `backdrop-filter` inside a turned box, and pages that could take gigabytes of textures. The tests had missed the first
  because they divided the list again for each scroll offset; a page does not.
- The window's code was linted once as on Linux (the conditions for macOS turned off by hand), which found four lines that
  only fail there.
- Next: decode images outside the page thread. 12 AVIF pictures that come into view stop a scroll for 0.55 s.

## 2026-12-26: a frame on 8 cores

- macOS draws a frame in 16 bands on 8 threads (ADR 0186). A page with an animation over its whole window takes 46 ms
  for a frame at 1440 x 900 CSS px and two device px, 210 ms before. Four pages are 2 to 4.5 times as fast.
- The raster of parts (ADR 0044 section 18) made this possible: any part of a frame has the bits of the full frame, and
  1,500 random lists check it for the bands. What several bands need (a composited layer, the coverage of a clip path)
  is made once.
- The work limits took the longest. Bands that share one budget leave out other groups than one pass does; so each has
  its own, with a limit for all of them, and one pass draws the frame when a limit is reached.
- The test of the video placement found an older defect: on a page with frames a video was not placed at whole device
  pixels.
- Next: do not draw what did not change, and let the graphics card put the frame together.

## 2026-12-26: the original's page zoom (M24) in the port

- Merged the 10 commits of senko/swb up to 55a22f9d: page zoom, with layout at the device scale (ADR 0063).
- The port had its own ways for both: a zoom in the GUI, and a device scale inside the font context and the style
  system, on macOS only. Both are gone. The original's explicit scale is the one mechanism now, with the rules of
  Chrome on macOS for the font metrics inside it (ADR 0006, "Device pixels").
- Measured in Chrome 159 on the way: the system font takes its tracking from the CSS size, so its text has the same
  width at one and at two device pixels per CSS pixel. `ShapeOptions::css_size` keeps that when text is shaped at the
  device size.
- The review found one defect of the merge: a tab that opened in the background got the zoom of the active page twice.
- Next: the drawing. A page with an animation over the whole window draws 4 to 11 frames a second on a Retina screen.

## 2026-12-26: M25 step 3b, Resource Timing

- Resource Timing with the buffer, `PerformanceObserver`,
  `Server-Timing` and the Timing-Allow-Origin check, an own `stack` on
  thrown `DOMException`s, and observers that take elements of frames,
  from the fork's code (6dba543a, ac85ce0d) measured again in Chromium
  148: 53 probe cases. ADR 0066.
- Five behaviours differ from the fork's code, because Chromium 148
  differs (roadmap, "M25 step 3b: results").
- Decisions for the milestone review: no `IntersectionObserver` entries
  for elements of frames (a departure; `ResizeObserver` has them); no
  entry for a worker's script in its owner's timeline; the reviewer's fix
  for the unread bodies (free the slot when the body leaves the table)
  would have lost the entries of bodies that arrive before the read, so
  the oldest unread body gives its slot instead.
- The step 3a check found two guards of the M22 exit test that the
  implementer had not run; the brief of the agents now names the exit
  tests.
- The step 3b check failed once in `youtube_watch.rs` (the comments 54 px
  higher after the description closes); 13 runs after it pass, also on
  one CPU. Decision for the milestone review: counted as load-sensitive
  (roadmap backlog); the cause is not found.
- Next: step 4 (its implementer runs on top of step 3b).

## 2026-12-26: M25 step 3a, console, compression streams, the fast path

- All methods of `console`, `CompressionStream` and
  `DecompressionStream`, `navigator.getGamepads()`, and a fast path of
  the interpreter for array element writes and typed array reads, from
  the fork's code (de0f4e5d, 4e721b24, 241ce14c, 6367f900) measured
  again in Chromium 148.
- Changed from the fork: the decompressor waits for back pressure, one
  chunk of 64 KiB at a time (the fork's made all output of a chunk at
  once); `getGamepads()` has 4 slots (Chromium 148 on Linux; the fork
  8); the typed array read is out of line, because the fork's form made
  plain array reads 10 % slower.
- Decisions for the milestone review: the `Gamepad` interfaces and
  events are left out (no gamepads in swb; backlog); `console` texts
  follow the Console Standard and Node.js, because the probe tool cannot
  read Chromium's console text.
- The review found no must-fix item. Two limits are now documented.
- Next: step 3b (Resource Timing), then step 4.

## 2026-12-26: M25 step 2, synchronous XHR and Blob URLs

- Synchronous `XMLHttpRequest` in a window and `blob:` URLs for images,
  scripts, modules, `import()`, style sheets and fonts, from the fork's
  code (a273dbfe, 05596c0e, 241ce14c) measured again in Chromium 148:
  69 probe queries, two departures. Blob images that nothing names give
  their pixels back. ADR 0065.
- Found by measuring, not in the fork: a style sheet takes its blob when
  its element is inserted, so a URL revoked in the same task still loads;
  an `open()` in the listener of a synchronous request ends `send()`
  quietly; `fetch()` and XHR refuse `about:` URLs.
- Decisions for the milestone review: step 3 is split into 3a (console,
  compression streams, `getGamepads`, the JS fast path) and 3b (Resource
  Timing, `DOMException.stack`, observers), because its five features
  are in four crates; step 3a started on top of step 2 before step 2's
  review, because the two touch other files.
- The review found no must-fix item. One fix: a count bound (4,096) for
  the Blob URLs that a task revoked, with a hostile case.
- Next: step 3a.

## 2026-12-26: M25 step 1, the referrer, Fetch Metadata and the refresh

- swb sends `Referer`, `Sec-Fetch-*` and `Upgrade-Insecure-Requests` on
  all platforms, from the fork's code (88484747, d790de38) measured again
  in Chromium 148: 239 probe cases (`tools/probes/referrer.json`), all
  run in `referrer_probe.rs`. Six behaviours differ from the fork's code
  because Chromium 148 differs (roadmap, "M25 step 1: results").
- A top-level document follows `<meta http-equiv=refresh>` and the
  `Refresh` header, at most 64 times in 10 s of page time, also on the
  virtual clock. The certificate store loads at the first HTTPS request.
- Behaviour change: web fonts over http(s) are CORS requests, as in
  Chromium. A cross-origin font without `Access-Control-Allow-Origin` no
  longer loads.
- Decisions for the milestone review: the probe test lives in
  `swb-automation` (it needs `run_steps`); `Sec-Fetch-User` without an
  activation follows the spec, because the probe tool's `evaluate`
  activates every page and Chromium cannot be measured there.
- The review found no must-fix item. Two fixes (refresh and
  `Sec-Fetch-User`, one source for the referrer rules) and three small
  cleanups.
- Next: step 2, synchronous XHR in a window and `blob:` URLs.

## 2026-12-26: the M25 plan (small features from the swb-macos fork)

- A static review of the fork swb-macos (104 commits, about 150k lines of
  hand-written code) found good code inside the features, but commits
  that mix unrelated features, behaviour that is on only on macOS in
  shared code, and expected values from Chrome 159 on macOS. The owner
  chose to take the shared-code features in five milestones, M25 to M29,
  and to leave out the HTTP cache, SRI and CORS, IndexedDB, WebAssembly,
  ICU4X, tabs and the macOS port itself (roadmap, "M25 to M29").
- The code comes from the fork's commit 71049cec and is adapted; every
  expected value is measured again in Chromium 148 with the probe tool.
- The license: `LICENSE` now names "the swb contributors", listed in
  the new `CONTRIBUTORS.md` (owner).
- Each step is committed after its review and the full checks; the
  owner reviews each milestone at its end. Decisions inside a step
  follow the orchestrator's recommendation and are listed in the devlog
  for that review.
- Scores at the base (f8b88997) for the exit: `just compare` and
  `compare --js --all`, kept in `out/m25/`.
- Next: step 1, the referrer and the Fetch Metadata headers.

## 2026-12-25: pages that hang the GPU, how to build

- macOS: a page that hangs the GPU loses its context, and after three times WebGL (ADR 0179 section 11). The system
  ends such work by itself and marks the contexts, but also the ones that were only in the way. So the time that the
  work ran, and a second restart within 10 s, decide who is guilty. A first version with the time alone failed its
  test: the same shader ran for 0.6 s, 2.9 s and 0.13 s in a row.
- The README starts with what this repository adds, and has the steps to build the application.
- The rules say now that this port has WebAssembly (ground rules), how to check on macOS, and which crates may have
  `unsafe` code (`CLAUDE.md`).
- A binary that ended before the browser sent its `Hello` gave "Broken pipe" as the reason; a test failed now and then on
  Linux because of that. It gives the true reason now (100 of 100 runs of the test pass).
- Checks on macOS: clippy and the tests of `swb-gl-ffi`, `swb-gpu`, `swb-gpu-ipc` and the GPU process. In the container:
  `just lint-webgl` and the parts of `just test-webgl`; two tests of `webgl.rs` fail there, as in the original (blits
  and texture uploads). The other checks did not run again.

## 2026-12-25: the port on Linux

- The checks of the original ran on this port's code for the first time, in a container on the port's Mac:
  Ubuntu 24.04, aarch64, Mesa 25.2.8 (llvmpipe), Chromium 148. That is `just fmt`, clippy for the four sets of features,
  cargo-deny, `just test`, `just test-webgl`, `just test-media`, `just media-asan` and `just tools-check`.
- One defect in the browser: a WebGL 1 program with 16 attributes and one more that nothing reads did not link on Mesa,
  because the text declared the unused one as an input. It is a variable of the shader now.
- Clippy found code that only macOS reaches; it has `cfg(target_os = "macos")` now. On ARM Linux `c_char` is
  unsigned, so a line of the FFmpeg bindings needed another form.
- Ten tests expected what only macOS does (a key, `Referer`, the languages of `Intl`, the time zone of the machine, reads
  of RGB pixels, new outputs of a program during a paused capture) or asked the disk too late. They hold on both
  systems now.
- The change of the ADR numbers from 0062 to 0162 had changed the same digits in two saved pages and in the data of two
  Python tests. They have the bytes of the original again.
- After a scroll, up to 8 pixels on the edges of curves differ by one sample of the antialiasing on Linux at scale 1.25;
  the damage oracle allows it there.
- Different also in the original's code in this container: two cases of `webgl.rs` by one level of 255
  (`blit-pixels`, `texture-pixels`), and `probe_net` `module_graph_probe_cases_match_chromium` (2 of 3 runs).
- The first view of the window on an X server without a screen equals the original's in every pixel.
- Results on the final code: 7,420 tests of the workspace passed and 6 failed under load; 5 of these pass alone, and
  `gpu_process_flag.rs` has a race of the original (roadmap, "Flaky tests"). With media: 2,570 passed, 2 failed under
  load and pass alone. With WebGL: every test but the two of the driver above. Python: 959 passed, 6 skipped.
- The hostile set ran on Linux: of 872 pages, 47 need another build, one is a known failure, and three
  (`append-focus-loop-js-on`, `shadow-host-context-nested-10000`, `xhr-retained-responses-js-on`) end outside
  their limits in the original's build too, on this machine. Three more depend on its speed. `canvas-many` keeps
  its canvases now: this port frees dropped ones, so the page never reached the limit. The 14 pages for WebGL
  pass; two have higher limits, because llvmpipe keeps images in the memory of the process.
- Not checked: x86-64, a real GPU, a real desktop session.

## 2026-12-25: the original's M23 is merged

- The original's last 5 commits (up to ad8163e5) are in: its fast raster paths for canvas images
  (step 8c), the runs of the voxel game on an NVIDIA GPU (8b), the exit test of M23 (9), the
  maintenance and the full builds (`just run-full`, `just lint-full`).
- The maintenance had split the files that this port had changed most (`gpu/src/execute.rs`,
  `gpu-ipc/src/command.rs`, the WebGL bindings), so 21 files had conflicts. The original's layout
  is kept; this port's parts are beside it in files of their own (`compressed.rs`, `levels.rs`,
  `pixel_buffers.rs`, `transform_feedback.rs`, `command/ext.rs`, `command/feedback.rs`).
- Both sides had a fast path for scaled images. There is one now, the original's
  (`paint/src/raster/image_fast.rs`), because it has the bytes of the general path; it got the
  threads and the opaque video frames of ours. It takes 2.2 ms for 2560 x 1636 pixels where ours
  took 1.6 ms, and the general path 54 ms.
- The exit test of M23 counts this port's cases: 17 more probe cases, 3 departures of the shader
  checker in place of 8, the higher score on the Khronos shaders.
- Checks: every crate's tests on macOS: 8,154 passed, 1 failed under load
  (`a_failed_resource_still_serves_its_cache`, 3 of 3 alone). All 2071 Khronos pages: 2050 pass, the
  same 21 others as before the merge. 36 real pages loaded without a crash. 17 of the 20 with 3D
  drew; Google Maps stopped at its consent page, the address of the deck.gl example is gone, and
  Sketchfab's home page was still loading. Four scenes in the window: 60 to 61 frames a second.
  A review with a clean context found no lost behaviour.
- Next: Linux.

## 2026-12-24: WebGL 1 and 2 on macOS: the rest of the interface

- The backend stays Apple's OpenGL 4.1 (ADR 0179, "Update (2026-12-24)"): what pages missed
  was in shared code, not in the backend, and a Metal backend is a new renderer.
- Shaders: uniform blocks and uniform buffers, GLSL ES 1.00, WebGL 1 (ADR 0180). Apple's GLSL
  compiler evaluates some expressions with an effect wrongly (the right operand of `&&` runs
  always, the object of `.length()` never); the emitter writes them as statements (ADR 0185).
  A driver test draws 123 such shaders: 49 were wrong on the software renderer before, 0 now.
- Textures and buffers: `ImageBitmap`, `OffscreenCanvas`, SVG images and videos as sources with
  their colors under alpha, their orientation and color space; pixel buffer objects; transform
  feedback; `drawingBufferStorage` (ADR 0181); copies, mipmap levels, blits and framebuffers
  as OpenGL ES 3.0 has them on Apple's drivers (ADR 0181 section 6).
- One list of extensions for both versions; float textures in WebGL 1; WebGL on
  `OffscreenCanvas`; `ImageBitmap` and canvases in messages; `transferControlToOffscreen()`, 2D and
  WebGL contexts and animation frames in dedicated workers, each with its own channel to the
  GPU process (ADR 0183).
- What WebGL pages need besides: XML in `DOMParser` (ADR 0182), blob URLs for images, scripts and
  fonts, synchronous `XMLHttpRequest` in a window (ADR 0184), longer script tasks in a window.
- Speed: records go to the GPU process while a script runs, images with a scale take a direct
  path on macOS.
- Dropped canvases and their contexts are collected when a page is near its limits
  (`web/src/reach.rs`): a search finds the objects that only the document's wrapper table keeps.
- Learned: a paused transform feedback that ends beside another program reads through a null
  pointer in Apple's software renderer, so any page could end the GPU process of all pages. A
  review found it; `end_in_driver` puts the right program in use first.
- Learned: a weak reference to a canvas has to be cleared in the collection that the search
  for dropped canvases runs, not in a later one, or a script gets a canvas without pixels.
- Checks: all 2071 pages of the Khronos suite for WebGL 1 and 2 ran in the release build on the
  accelerated renderer: 2050 pass, 1908 in the first run of the day. The roadmap has the 21 others by cause.
  Each part had a review with a clean context; each finding is fixed or in the roadmap.
- Next: Linux (nothing of this was compiled there), then a publication.

## 2026-12-24: WebGL 2 on macOS

- The GPU process of the original runs on macOS (ADR 0179): the system's OpenGL 4.1 core
  profile through CGL in place of EGL and OpenGL ES 3.0, loaded at run time. The layer
  `swb-gl-ffi` makes up the rest: a bounds check of every draw (OpenGL on macOS has no robust
  buffer access; an out-of-range draw crashes Apple's software renderer), primitive restart,
  the `LUMINANCE` and `ALPHA` formats, limits. Shared memory is POSIX shared memory, whose size
  the kernel lets a process set once. A thread ends the GPU process at 5 GiB of footprint.
  The shader checker writes GLSL 4.10 for Apple's compiler, around six of its faults.
- A page sees what it sees on Linux: WebGL 2 only, no extensions. `just app` builds the
  application with WebGL; the GPU process is the application's own binary and has no icon in
  the Dock.
- Learned: a socket that is sent over a socket must stay open in its sender on macOS until
  the receiver has it. Apple's compiler ends the process on an empty statement in a `switch`,
  and takes fewer calls as constant expressions than GLSL ES. Apple's software renderer draws
  about one frame of the voxel game a second; llvmpipe is much faster.
- Tests: the WebGL tests of Linux run on Apple's software renderer (`just check-macos webgl`),
  with 11 values of macOS next to the Linux values in the engine's test. The voxel game matches
  Chromium's answers from llvmpipe within the tolerances of Linux. 2,184 of 2,228 values of 13
  probe pages are the same in swb, in Chrome on this Mac and in Chromium on Linux.
- Speed, accelerated renderer, a canvas of 2560 x 1600: 60 frames a second headless and in the
  window. The window pays 2.2 cores for the CPU compositor; the frame goes from the GPU to
  memory and back.
- Next: a path that keeps the canvas frame on the GPU; the probe tool and the hostile runner on
  macOS; a Linux build of the shared changes, which nobody compiled.

## 2026-12-26: workflow review after M24

- Measured from the session transcripts: of the 45.5 h of M24, agents
  or checks ran for 17.7 h. The model time was small (about 5 h). The
  rest was waits: agents' own commit prompts (12.2 h), questions that
  stopped the orchestrator (17.0 h), the owner's GUI try with nothing
  started (10.1 h), and full checks in main with nothing else running
  (3.6 h). M22 and M23 show the same pattern.
- Changed in CLAUDE.md "Checks": implementers no longer run the full
  checks (clippy, the tests of the changed crates and `just
  tools-check` only); the orchestrator runs them once in main, and the
  next step can start during that run.
- Personal rules of one checkout go in `CLAUDE.local.md` (git-ignored).
  The owner's copy has the rules for agent commits, for questions while
  work can run, and for work while the owner is away.

- M24 (page zoom) is done: the owner's try passed, and the exit test
  gives every works item its verdict. The roadmap keeps a summary; the
  plan and the step results are in the milestone records.
- Maintenance: two read-only reviews (browser crates; tests and tools)
  found no browser bug. One implementer made 25 small changes: one test
  for a usable page scale (`swb_style::sane_scale`) instead of four
  copies, one scroll offset rule at every scale, the zoom view as a
  method of `ZoomState`, no second layout in `element_scroll`, fewer
  public items, step labels in comments replaced by reasons, shared
  helpers in the tools and the exit test. The probe tool now refuses
  more than 100 wheel notches, as swb does. `just snapshot` is equal
  (418 files) and `gui-zoom` passes 54 of 54 checks.
- Not applied (backlog, "Code quality"): one rounding helper for device
  px (the epsilons differ), the GUI's and headless viewport rule at a
  desktop scale, the map guards shared by the M23 and M24 exit tests,
  and smaller test helpers.
- Learned: an agent's own `git commit` waits for the owner's approval,
  also at night (the 10-hour fix round of step 6 waited 9.5 hours on
  one). The briefs no longer ask for a base commit.

## 2026-12-26: M24 step 6, the exit of page zoom

- The owner tried the zoom: all looks fine, also Wikipedia at every zoom
  and width up to 1920 px, so margins and paddings in device units (rule
  B) are not built. One zoom step per wheel notch on Wayland.
- New tools: the hostile set at a zoom (`hostile --zoom`), a robustness
  set for the GUI zoom (`gui-zoom --robust`), and a key trace with times
  per key for `gui-latency`.
- They found a bug: a zoom during a page load was lost. Chromium gives
  the zoom to the new site once its response head has arrived; swb now
  does the same, and maps clicks with the zoom of the page that is shown.
- Timing: a zoom step shows its first frame in 46 ms on Wikipedia and
  84 ms on GitHub; YouTube needs 0.4 to 2.1 s, nearly all in its own
  scripts that react to the new width. The owner put it in the backlog.
- Learned: `gui-latency`'s default settle of 1 s measured YouTube while
  it was still starting; heavy pages need `--settle 20`.
- Every miss of the comparison at the zoom levels has a known cause:
  rule B, or images that the fixtures lack. The hostile set passes at
  25 % and 500 % in all builds; one long page goes over its memory limit
  through the full-page screenshot, headless only (backlog).

## 2026-12-25: M24 step 5, page zoom in the GUI

- The GUI zooms: Ctrl+Plus, Ctrl+Minus, Ctrl+0 (also on the numpad) and
  Ctrl + wheel, with the page first, as in Chromium. The toolbar keeps
  its size; a "110%" button in the address field resets the zoom. The
  zoom is kept per site while swb runs.
- Clicks, selection, drag, the cursor, pointer lock and fullscreen map
  to the zoomed page. A new tool drives all of it on Xvfb (54 checks).
- All numpad keys now reach pages as numpad keys, as in Chromium.
- Not tried yet: a HiDPI desktop and Wayland. The owner's try comes
  next, with the decision on margins and paddings (rule B).

## 2026-12-25: M24 step 4f, the rest of Wikipedia at 110 %

- The remaining drift at 110 % is margins and paddings (rule B) alone:
  each one loses 1/64 of a device pixel in Chromium, and table cells and
  lists have many. Step 4d's share for B (5 %) was wrong: its emulation
  covered only line heights.
- With Chromium's truncated values injected, swb's Wikipedia equals the
  width-only score at every scale from 50 % to 110 %.
- A fix may be about 20 lines in the style crate, at the cost of
  `getComputedStyle` showing the truncated value (1.392px for 1.4px).
  The owner decides after trying the zoom.

## 2026-12-25: M24 steps 4d and 4e, line heights at a page scale

- Wikipedia's remaining zoom gap has two causes: Chromium rounds line
  heights (A) and margins and paddings (B) to 1/64 device px; swb did
  not. The line fit of step 4c is not involved.
- Step 4e does A at zoom levels other than 100 %: Wikipedia at 150 % and
  200 % now equals Chromium, 80 % went from -0.16 to -0.04, 110 % from
  -0.75 to -0.22. 100 % is unchanged.
- B is the larger change in central layout code. The owner wants to try
  the zoom in the GUI before deciding on it.
- Learned: the scaled Chromium references from step 1c gave false losses
  (Hacker News at 80 %); all were captured again. A large loss needs a
  fresh capture before it counts.
- Open: Wikipedia at 110 % keeps -0.22, more than the diagnosis
  predicted.
- Next: step 5 (the GUI).

## 2026-12-25: M24 step 4c, Wikipedia at the widths of the zoom levels

- Wikipedia at the CSS widths of 50 to 90 % and 125 % scored 0.41 on box
  positions. The cause is multi-column layout, which swb lacks: Chromium
  sets the references in 2 columns once their container is 878 px wide,
  so every box below them moves. A wide window at 100 % shows the same.
- A second, small cause: a line fit 1/64 px apart when a line starts
  inside a text item (5 boxes).
- No code change: the owner put both in the backlog. The probe file
  `wikipedia-widths.json` holds Chromium's values.
- Open: Wikipedia's gap at 110, 150 and 200 % itself (not the width) is
  not diagnosed; works item 6 needs it.
- Next: step 5 (the GUI).

## 2026-12-25: M24 step 4b, the `srcset` choice at an exact boundary

- At 150 %, Chromium picks the next larger `srcset` image where the
  smaller one is exactly as wide as needed (22 images of the BBC page);
  swb picked the smaller one. 104 new Chromium cases show that this
  depends on the last bit of single-precision values: Chromium takes the
  larger one at 150 % and 75 % only.
- swb now computes the zoomed viewport and `vw` in the order that fits
  all 138 measured cases, and a Rust test holds Chromium's answers. The
  fit is a black-box rule: another order could fit the same data.
- The probe tool gave swb a viewport one `f32` step too small at
  `--scale`, which hid the difference; it now gives the zoom's value.
- Found for step 5: the GUI divides the window by the desktop scale; at
  a desktop scale of 1.5 it needs the same product.
- Next: step 4c (Wikipedia at the zoomed widths), then step 5 (the GUI).

## 2026-12-24: M24 step 4a, layout at the device scale

- Under a page scale other than 1 (a zoom, or a HiDPI desktop), swb now
  rounds as Chromium does, in device px: border widths, text (shaped at
  the font size times the scale), line heights, `width` and `height`
  lengths, the values that scripts read, and the scroll offsets of the
  document and of elements. Each rule comes from 86 new probe cases at
  six or eight real device scales.
- A new test (`zoom_scale.rs`) runs these 86 cases in swb and compares
  them with Chromium's answers, so a later change cannot lose a rule
  unseen. It found two small differences (backlog).
- Works item 6: the scale effect of the fixtures went from -0.04 to -0.22
  (geometry) to about 0, except Wikipedia (step 4c). Hacker News at 90 %:
  -0.91 to 0.00. At 100 % nothing changes (`just snapshot` equal); the
  screenshots at scale 2 move towards Chromium.
- Learned: Chromium's line metrics at a scale above 1 round a system
  font's descent up and give the ascent the rest, but round each value of
  a web font. The rule fits all 640 probe cases; why is not known.
  Scroll offsets are whole device px of the page scale, not of the zoom:
  step 3's rule was right only on a desktop of scale 1 (review finding).
- Not done: margins, paddings and line heights stay in `f32` CSS px, not
  in Chromium's 1/64 device px. On a long page this adds up to about 1.5
  px (Wikipedia at scale 2); backlog.
- The timing run of works item 7 (owner's agreement): Chromium shows a
  zoom step on Wikipedia, YouTube and GitHub within 27 to 68 ms. swb's
  style, layout and display list take 13, 3 and 59 ms; GitHub runs the
  full style twice per step because of its own scripts (backlog). The
  budget is 100 ms in the GUI, measured in step 6.
- Next: step 4b (`srcset` at the exact width of a candidate), 4c
  (Wikipedia at the zoomed widths), then step 5 (the GUI).

## 2026-12-24: M24 step 3, the zoom in the engine

- The engine has page zoom (`page/zoom.rs`): the steps, the zoom per
  host, the document's viewport and scale from the window at zoom 1, the
  zoom keys after the page's `keydown`, Ctrl + wheel after the page's
  `wheel` event. The automation API has methods for them, and the probe
  tool runs Chromium's window cases in swb.
- A new Rust test runs 48 of Chromium's window cases in swb and compares
  the answers. At 100 % nothing changes (`just snapshot` equal).
- The map of hosts moved from the GUI (ADR 0063 as written) to the page:
  only the page sees every navigation before the first layout of the new
  document. ADR 0063 sections 1 to 4 are amended.
- Learned: Chromium keeps `scrollY` across a zoom step, not the visible
  paragraph (no scroll anchoring), and makes the offset whole device px;
  `innerHeight` is rounded to 1/64 px and then down. `innerWidth` follows
  no rule found yet (backlog).
- The review found a hang: Ctrl + wheel with a huge delta (from the
  automation API) looped forever in `f32`. Fixed, with a test.
- Next: step 4 (layout at the device scale); the timing run (owner's
  agreement).

## 2026-12-24: M24 step 1, the zoom survey

- Tools: window cases of the probe tool (Chromium with a window on a
  private Xvfb, keys and wheel through XTEST, because Playwright's input
  does not reach the browser's own shortcuts); `compare --scale Z` with a
  real device scale factor and `--width-only`; three case files.
- Chromium's zoom: 17 steps from 25 to 500 %, the page gets the key first
  and a cancelled `keydown` (or non-passive `wheel`) keeps the zoom, a held
  key zooms one step, one step per wheel notch, the zoom per host name
  (not per port), `scrollY` kept. Details: roadmap, "M24 step 1: results".
- Learned: DevTools' scale emulation is not a zoom. Under a zoom (and a
  real device scale factor), Chromium lays the page out in device pixels:
  line heights and border widths are whole device px, and text is shaped
  at the device size. swb lays out in CSS px and scales only the raster,
  which explains most of its gap at the zoom levels (Hacker News at 90 %:
  geometry -0.91). Step 4 is now that layout change.
- The BBC page's drop at every zoom level comes from the width and the
  fixture (missing `srcset` candidates, failed images laid out
  differently), not from the zoom.
- Step 2: ADR 0063 (page zoom). Its main decision: each rounding by
  which swb's layout copies Chromium at scale 1 (border widths, shaping
  sizes, ascent and descent, 1/64 px units) is made in device px at the
  page scale, `r(x * S) / S`; nothing changes at 100 %.
- Next: step 3 (the zoom in the engine); the timing run (owner's
  agreement).

## 2026-12-24: the M24 plan (page zoom)

- The owner chose M24: page zoom in the GUI as in Chromium and Firefox
  (Ctrl+Plus, Ctrl+Minus, Ctrl+0), the whole page and not only the
  text. M24 has no target page.
- Owner decisions: the zoom is kept per host while swb runs, not on
  disk; Ctrl + wheel zooms too; a percent button in the address field
  shows a zoom other than 100 % and resets it on click.
- The owner confirmed the works list (roadmap, "M24 plan"). The engine
  already lays pages out and draws them at any device scale (HiDPI), so
  the page scale becomes the desktop's scale times the zoom, and the
  toolbar keeps the desktop's scale.
- Risk: the zoom levels give fractional scales (0.67, 0.9, 1.1, ...);
  swb was compared with Chromium mostly at scales 1, 1.5 and 2. Step 1
  sizes the rendering gaps.
- The backlog item on thin toolbar lines at scales below 1 moved into
  step 5.
- Next: step 1, the survey.

## 2026-12-24: M23 done, target 16 accepted

- The owner accepted target 16 after the try in the GUI. The exit test
  records items 6 (WebGL off by default) and 9 (the try) as met; items
  1 to 9 are met, 2 and 4 with listed departures.
- The roadmap keeps a short summary of M23. The plan with the works list
  and the results of steps 1 and 2, which ADR 0060 and the exit test
  cite, are in `docs/milestone-records.md`; the other step results are in
  the roadmap at 16768761 and in the commit messages.
- The slow first 30 s of the owner's try: the GUI thread was busy all
  the time, about 80 % of it in the page's own work (about 50 ms per
  frame, 23 ms later). Backlog, "Performance".
- Next: the owner picks the next milestone.

## 2026-12-24: M23 maintenance, full builds

- The owner tried the voxel game in the GUI (works item 9): it works.
  The frame log: median 31 frames per second after the first 35 s in a
  1280 x 860 window, 10 to 18 in the first 30 s (cause not known;
  backlog). The owner keeps WebGL off in the default build (works item
  6), as `media`.
- Maintenance: two read-only reviews (27 items, no bug), one implementer
  for 21 of them. Step labels in names and comments replaced by what the
  code does; dead constants removed; narrower visibility; the large files
  of `swb-gpu-ipc`, `swb-gpu` and `web/src/webgl/` split along their
  parts. The browser takes the size of a pixel transfer from
  `swb-gpu-ipc`; `swb-gl-ffi` keeps its copy (ADR 0060 section 8) and a
  test compares the two. The exit tests of M22 and M23 share their guard
  helpers, the two GUI tools share `gui_checks.py`. `just snapshot`:
  no difference. Six items went to the backlog.
- `just build-full` and `just run-full` build with every feature of the
  crate `swb` (today `media` and `webgl`), so a new feature needs no new
  recipe; `just lint-full` in `just check-media` keeps the features
  building together.
- Next: the M23 closing commit (target 16 accepted, the exit test's
  items 6 and 9).

## 2026-12-24: M23 step 9, the exit test

- `crates/automation/tests/m23_exit.rs` maps the 9 works items of M23 to
  their tests, probe cases, answer files, tool runs, hostile cases and
  departures. Items 1, 3, 5, 6, 7 and 8 are met, 2 and 4 with listed
  departures; item 9, the owner's try, is open, with the owner's decision
  whether WebGL is on by default.
- The other targets keep their scores in the default and the `webgl`
  build; the hostile set passes (one stroke case is near its 5 s limit
  and stops under load, as in M22).
- The empty OpenStreetMap map seen twice in M23 is older than M23: under
  a fixed CPU load the M23 plan commit's build fails too (1 of 50 runs;
  the final build 5 of 50). Only the first tile is requested in a failing
  run; the cause is in the backlog.
- No test checks a reload with the saved world, the direction of mouse
  look or the Wayland pointer lock: the owner's try covers them.
- Next: the owner's try, then the maintenance of M23.

## 2026-12-23: small gaps of the macOS port: fonts and input methods

- `-apple-system` is an unknown family in Chrome 159 on macOS, so it is one in swb
  there. `font-stretch` moves the width axis of the system font; its `ch` and `ex`
  follow the font size.
- Fallback on macOS: Times first, then Core Text's list for the first font of the
  text. A web font has the list of its class (`post` and `sFamilyClass`, measured
  with changed copies of Georgia and Verdana). 44,726 of 48,856 character widths are
  Chrome's (before: 39,015).
- `font-kerning` is a property now, on all platforms; `none` turns `kern` off, and
  `font-feature-settings` wins over it.
- Text fields, the address field and the find bar show what an input method
  composes, and its window gets the place of the caret. Scripts see the result only.
  The text stays when the focus leaves, as in Chrome; password fields allow keyboard
  layouts only.
- Next: a person tries Pinyin and Japanese in the window.

## 2026-12-23: the original's M23 steps 5b3 to 8a, and the comparison

- Merged senko/swb up to aeb34522: WebGL renderbuffers, blits, queries and syncs,
  the speed of Canvas 2D, pointer lock, key events of modifier keys. The ADRs of the port moved
  to 0162 and up, because both sides had an ADR 0062.
- Pointer lock on macOS: the raw motion is in logical px and follows the zoom. A
  review found four cases where the lock met parts that only the port has; fixed: the
  notice comes before the find bar and the downloads, a click under a lock always goes to
  the page, another tab, a list or a panel of the system ends the lock, and a dialog gives
  the mouse back. The cursor moves into the page before a lock.
- `docs/port-differences.md` compares the port with the original. The regular expression of
  `media_gui.py` reads the frame log of the port again. `just check-macos` checks crates on
  macOS. The application carries the licenses of its parts.

## 2026-12-23: the plural of numbers with an exponent

- `Intl.NumberFormat` chose the words by the digits of the mantissa: `1E4 bit`. The library
  `formatjs` tests just this (`1E4 bits`) and replaces `Intl.NumberFormat` by its own if it
  is wrong; that one failed on imdb.com ("a client-side exception has occurred"). The words
  follow the whole number now.
- 3,080 texts with units, currencies and plural rules in five languages were compared with
  Chrome 159; 29 differ, nearly all of them the French plural of numbers with a negative
  exponent.

## 2026-12-23: conic gradients, masks of rounded boxes

- `conic-gradient()` and `repeating-conic-gradient()` work as backgrounds, border
  images and masks; the computed value is Chrome's. The canvas keeps its own
  conic gradient: it interpolates without premultiplying and dithers.
- Radial and conic gradients mask. A mask layer of a box with round corners is
  now clipped to the rounded painting area: gradient borders
  (`mask-composite: exclude`) had square inner corners.
- Chrome draws the curve of a transition hint as straight pieces through nine
  points (7/13 to 12/13 of the way to a late hint, the mirror image for an
  early one), measured on conic gradients to a quarter of a level. The radial
  gradient uses the same rule now and matches Chrome closer; the linear
  gradient used to ignore hints and draws them the same way.
- `background-origin: content-box` uses the content box, also for the canvas and
  tables. A `no-repeat` canvas gradient no longer fills the whole canvas.
- A mask layer composites only inside its `mask-clip` area (measured): a
  `content-box` layer with `subtract` shows the frame. `none` layers and images
  of size zero do not take part.
- Next: SVG `<mask>` and text in `<clipPath>` (roadmap, needs layout).

## 2026-12-23: multi-column layout

- `columns`, `column-count`, `column-width`, `column-fill`, `column-gap`, `column-rule`,
  `column-span`, and in columns `break-*`, `orphans` and `widows` (ADR 0177), on all systems.
- The content is laid out once in one long column, and the finished fragments are cut. A box
  in several columns is several fragments with one node, as an inline box on several lines, so
  most readers of the layout needed no change.
- 406 pages with the numbers of Chrome 159 are the tests; the list of departures in the test
  gives the reason for each that differs. The references of Wikipedia break at the same entries as
  in Chrome.
- Balancing ends after at most 42 walks over the content. 5,000 references cost no more than
  in one column.
- Of 400 random pages made from the constructs of real pages, 1 breaks in another place than in
  Chrome; of 304 made to be hard, 72 (most with `break-inside: avoid` on boxes higher than a
  column). Those stay as departures.
- Learned: pieces of an absolutely positioned box must go into the piece of the containing
  block in their column. As siblings in the first column they were painted below the later
  pieces; the rectangles were right, only the picture and `elementFromPoint` showed it.

## 2026-12-23: Resource Timing and `DOMException.stack`

- `performance` has entries of type `resource` for pages and workers, with the buffer of 250,
  `resourcetimingbufferfull` and buffered observers (ADR 0178). The loader decides what
  `Timing-Allow-Origin` lets out.
- A `DOMException` that a binding throws has a `stack`; `new DOMException()` has none, as
  Chrome 159 (measured).
- Not done: the worker script's own entry, module scripts in workers, media loads.

## 2026-12-23: editable content

- `contenteditable`, `designMode`, `execCommand` and `queryCommand*` work on all
  systems (ADR 0168): the caret with the keys of macOS, typing, Enter, lists,
  formatting, links, undo for each host, cut, copy and paste with markup, dead keys
  as compositions, `Selection.modify`. The page gets `beforeinput` with target
  ranges, `input`, the clipboard events and the mutation records in the order of
  Chrome.
- The rules come from measurements in Chrome 159: 921 cases of markup, keys and
  commands are the tests; 92 of them differ on purpose, each with its reason. The
  draft of `execCommand` was of little use, because Chrome does not follow it.
- An edit is one call of the engine without scripts, on the change functions that
  scripts use. Undo keeps the inverse of each change; a change that no longer fits
  after a script is left out.
- A key reads only the paragraph of the caret, not the document: 3 ms with the layout in a
  paragraph of 4,000 words, 11 ms in one of 4,000 lines (release). In a document of 100,000
  elements it takes about 0.25 s, all of it the layout, as after a change by a script.
- A paste keeps only the elements, attributes, URL schemes and CSS properties on
  lists; the review found that a list of forbidden names let an SVG animation of
  `href` through.
- Commands on a large selection were quadratic (bold on 8,000 spans: 2 s in a debug
  build), because each step asked for the index of a node; now 5 ms.
- A deletion over three or more paragraphs left those between, and a preserved line
  break (`pre`, `pre-wrap`, `pre-line`: chat inputs) was never deleted. `delete_across`
  is new: it cuts the text at both ends, removes what is between, and moves the rest only
  if it comes from another block. The test `deletions_keep_the_other_content` makes random
  content and checks that the content outside the selection and its lines stay; it needs
  no measurement and found faults that 700 measured cases did not show.
- That test finds only faults in content that it makes. It first had no images, no line
  breaks before blocks that are not editable and no selection ends between blocks, and
  missed two faults that a review found (a caret in a removed element, a block after
  the selection deleted). Now it has them, types a letter after each deletion and goes
  back and forth in the history. It then also found a lost line break after a join in an inline
  element, and text that went to the wrong end of a link with several lines.
- Tried by hand: ProseMirror, Lexical, Slate, Quill 1 and Trix.
- Text fields: `execCommand` works in them, Cmd+Z too; the rest is as before.
- Missing: see the roadmap ("GUI and input").

## 2026-12-23: CSS properties, second set

ADR 0175. All of it is the same on all systems, with values measured in Chrome 159.

- `scroll-behavior`, smooth `scrollTo()` and its relatives, `scrollend`, and scroll snapping
  with `scroll-padding` and `scroll-margin`.
- 3D transforms: all functions, `perspective`, `transform-style: preserve-3d`,
  `backface-visibility`, with hit testing and interpolation.
- `border-image`, `background-blend-mode`, `caret-color`, `scrollbar-color`,
  `text-align-last`, `quotes` with nested marks, `paint-order` on text.
- Kept without an effect: `scrollbar-gutter`, `break-*`, `page-break-*`, `orphans`, `widows`,
  `print-color-adjust`, `text-rendering`, `font-optical-sizing`, `forced-color-adjust`.
- Rare properties live in two shared records now; a page without them pays two empty pointers
  per style.
- Learned: Chrome snaps to an area larger than the port at every position in which the area
  covers the port, and it moves a scroll by a delta only in the direction of the delta. After
  the wheel the nearest position wins, whatever the direction was.
- Left: multi-column layout (with `column-rule` and `column-span`), `zoom`, `text-emphasis`,
  `shape-outside`, `image-orientation: none`.

## 2026-12-23: Subresource Integrity, and images with CORS

- `integrity` is checked (ADR 0176): scripts, style sheets, their preloads, modules, import
  maps and `fetch()`, in pages and workers. A file with another hash does not run and gives
  `error`, or a `TypeError` for `fetch()`.
- `crossorigin` of an image, a poster or a style sheet makes a CORS request. A page can read an
  image of another origin back from a canvas if its server allows it, and the rules
  of a style sheet too. Without the header, the image or the sheet fails, as in Chrome.
- The images of a document have the mode of their request in their key. An image that came
  without CORS stays unclean, whatever the page does with the same URL.
- Compared with Chrome 159 on two origins of a local server.
- `width` and `height` of an image without a box are its natural size, not 0. The world
  map of stripe.com, which reads its dots back from a canvas, needs both.
- Not done from the same plan: Resource Timing (measured, not written),
  `DOMException.stack`, and text in SVG `<mask>` and `<clipPath>`.

## 2026-12-23: WebAssembly

- Pages and workers have `WebAssembly` (ADR 0170): `validate`, `compile`,
  `instantiate`, their streaming forms, `Module`, `Instance`, `Memory`, `Table`,
  `Global`, `Tag`, `Exception` and the errors. A `Module` goes through
  `postMessage()` and `structuredClone()`.
- The new crate `swb-wasm` decodes, validates and interprets: the version 2.0 with
  vectors, tail calls and exceptions. No `unsafe` code, no machine code. The
  API is in `crates/web/src/wasm/`; the bytes of a memory move between the interpreter
  and the `ArrayBuffer` without a copy.
- Compared with Chrome 159 on about 360 expressions, with their errors; the
  differences are in a list in the test. The interpreter agreed with V8 11.3 on
  about 27,000 random modules.
- Speed: 3 to 14 times that of swb's JavaScript for the same work. V8 11.3 needs
  between a half and a twelfth of the time. A module of 24 MB is validated in about
  24 ms; a function compiles at its first call.
- Limits: 1 GiB for a memory, 2 GiB for a page. The time limit of scripts and
  `Worker.terminate()` end endless WebAssembly code; deep recursion through both
  sides is a `RangeError`.
- Missing: threads, garbage-collected types, 64-bit and multiple memories, the stack
  switching for promises (roadmap, "WebAssembly").
- duolingo.com no longer sends swb to its page "not supported" (WebAssembly and
  `Element.animate()` were missing). It shows only its cookie dialog; a script stops
  at `new FontFace()`, which is an illegal constructor in swb.
- Review fixes: a collection could free a global made for a number import before the
  instance had it; long `memory.fill` and copies without a loop ran past the time
  limit; exceptions count in the memory budget with their values;
  `instantiate(module, imports)` runs in the call, as in Chrome; the handlers of
  `try_table` need registers too; the validator counts the types of catch clauses and
  tail calls, and stops inside a body.

## 2026-12-23: Members of the DOM that pages expect

- A page that calls a missing member stops. imdb.com and duolingo.com stopped at `new
  FontFace()`, adobe.com at customized built-in elements. ADR 0173.
- New: fonts of scripts with the events of `document.fonts`; `extends` and `is`;
  `valueAsNumber`, `valueAsDate`, `stepUp()`; `command` and `commandfor`; `ElementInternals`,
  form-associated custom elements and `:state()`; `getHTML()`, `setHTMLUnsafe()` and
  `parseHTMLUnsafe()`; `part`, `checkVisibility()`, the caret at a point; XML documents,
  `XMLSerializer` and XPath 1.0.
- The tests are pages with Chrome's output next to them (`tests/dom_members/`). Chrome differs
  from the standards in small points, mostly in the XML serialization; swb follows Chrome.
- Learned: Chrome gives `document.fonts` no `length`; a throwing XPath resolver is reported and
  the call then fails with a `NamespaceError`.
- The review found that limits must count the finished thing: chains of operators times nesting
  gave a tree of 64,000 levels, and the walks of string-values were not in the work budget.
- Next: the look of the file input, then the members of `window`, `navigator` and CSSOM.

## 2026-12-23: The user's navigation wins, also without downloads

`window_opener` `the_user_leaves_the_pair` failed in about one run of four.
`PendingNavigation::by_user` was set only for a front end that saves files,
so with new windows but without downloads the page that opened a window
could still replace the navigation of the user while the request ran. The
window of swb turns both on. The flag is now set with either.

## 2026-12-23: Photos stand upright

A phone saves a photo as its sensor lies and writes the turn into the Exif
data. swb ignored it, so such photos lay on their side. `decode_raster`
turns and mirrors the pixels now; the natural size, backgrounds and
`drawImage()` follow, and the frames of animated images turn too. All eight
orientations of a JPEG look the same as in Chrome 159, and so do turned PNG
and APNG files; WebP was not measured. With two Exif records in one file, Chrome takes the first
and the decoder the last. `image-orientation: none` is not supported.

## 2026-12-23: IndexedDB

- Pages, frames and workers have `indexedDB` on all systems (Indexed Database API 3.0), and
  `navigator.storage` with `estimate()`. ADR 0169.
- The databases are a crate of their own, `swb-idb`, without JavaScript. All tabs and
  workers share them, with `versionchange` and `blocked` between them.
- In the macOS window the databases stay in the profile, one file each; a transaction is
  there completely or not at all. "Clear History and Site Data" removes them. Without a
  profile they are in memory.
- 19 cases run in Chrome 159 and in swb, in a window and in a worker, with the same lines.
- A review found that a worker had the first-party databases also in a frame of another site,
  and none with a `blob:` URL; that a file of a later format was overwritten; and that a
  version change that the disk refused lost the indexes that it had deleted. A test now lets
  each step of the disk fail.
- Learned: `range.lower` of an array key is a new array at each read in Chrome, while
  `cursor.key` and `keyPath` stay the same object.
- Missing: storage buckets, `getDirectory()`, `persist()` (gives `false`), and the removal of
  old origins when the space is used up.

## 2026-12-23: Initial values of unknown properties, and buttons with a ratio

Two pages were broken by small gaps.

- miro.com stayed invisible: its animation library calls
  `getComputedStyle(body).writingMode.endsWith("rl")`, and swb had no
  `writingMode`. A comparison with Chrome 159 found 335 names that a
  computed style of swb lacks. For 102 of them `getComputedStyle` gives the
  initial value now, which is what swb lays out and paints
  (`cssom/resolved/initial.rs`). `CSS.supports()`, `@supports` and the
  `style` attribute still say no.
- The cards of stripe.com are `<button>`s with an `aspect-ratio`, which swb
  ignored on form controls. Buttons follow it in both axes now, other
  controls in their height (measured in Chrome 159, 23 cases in
  `computed_style.rs`). Flex and grid containers with a ratio grow to their
  content as blocks do; before, the content ran out of them.

Found and planned: images are never fetched with CORS (so `getImageData` fails for them), there
are no Resource Timing entries for subresources, and text in an SVG mask is
not drawn.

## 2026-12-23: the HTTP cache, and preload links

- `link rel=preload` loads its file and fires `load` or `error`, and the use of the file takes
  the same download, on all systems (ADR 0172). samsung.com has its styles now: it turns
  its preloads into style sheets in `onload`.
- The window on macOS has an HTTP cache by RFC 9111, in memory (128 MiB) and in the profile
  (512 MiB, less on a full disk), with the cache modes of `fetch()`. Command+R validates the
  document, Shift+Command+R goes around the cache, back and forward ask for nothing. Linux
  and headless runs have no cache.
- Measured in the window (debug build, loaded machine): samsung.com/hr first 90 requests to
  the server and 1.5 to 2.1 s, then 5 and 1.0 s; after a restart of the browser 6 and 1.3 s.
  The article "Croatia" of Wikipedia: 43 and 1.4 to 1.6 s, then 4 and 0.4 to 0.5 s. An idle
  page with this cache used no CPU time in 10 s.
- The certificates of the system are read at the first request, not when the fetcher is made
  (0.18 s on a loaded machine), so the start of the window does not wait for them.
- `<script crossorigin>` is a CORS request with the right credentials, as in Chrome: without
  `Access-Control-Allow-Origin` it fails with `error`.
- Learned from Chrome 159: a preload is used once; no preload delays the window's `load`;
  two `fetch()` calls of one URL never share a download, two scripts do; a reload validates
  only the document.

## 2026-12-23: animations of scripts

- `Element.animate()`, the constructors `Animation`, `KeyframeEffect`,
  `DocumentTimeline` and `AnimationPlaybackEvent`, all methods of `Animation`
  (`reverse()`, `updatePlaybackRate()`, `commitStyles()`, `persist()` and the
  others), `updateTiming()`, `setKeyframes()`, and the events `finish`, `cancel`
  and `remove` (all systems; ADR 0044 section 24). stripe.com shows its page; it
  replaced itself with an error page before.
- The animations of scripts use the records, the time and the frames of CSS
  animations. Animated properties have an effect stack now, with `add` and
  `accumulate`. Two CSS animations of one property with implicit keyframes give
  Chrome's value (a correction).
- 55 test cases give the same values in Chrome 159 and swb
  (`engine/tests/script_animations`).
- Review fixes: effects of scripts take no part in transitions (`cancel()` on an
  element with a `transition` faded from the animated value), a read of a style
  after a DOM change and `animate()` gives the new value, and the animations of
  lost elements that fill or have no end are freed.
- Learned: headless Chrome with a virtual time budget draws no regular frames.
  Cases with `requestAnimationFrame` or `finish` events need real time.
- Learned: Chrome decides in `finish()` whether an animation has a `finish`
  listener. A listener that is added later in the same task gets no event.

## 2026-12-23: windows that know each other

- `window.open()` returns the new window, and the page there has its `opener`, so sign-ins with
  a window (Google, Apple, PayPal) can end: messages in both directions, `closed`,
  `close()`, `focus()`, `location`, names, `rel=opener`, `Cross-Origin-Opener-Policy` (ADR 0171).
- The pages of two tabs keep their own runtimes. Each sees the other as a window of another
  origin, through a hub of the front end (`engine/src/windows.rs`). For a window of the same
  origin a script can also read the `Location` and the name, and reload it.
- A review found that every frame of a page could navigate the windows that the page opened,
  and every frame of a window its opener. The frame that asks counts now, as measured, also for
  `close()`. The user's own way to another site cuts the pair.
- A tab behind the active one gets messages at once, but its timers stay slow. A window that
  closes itself shows the tab that opened it.
- Only front ends with tabs have the hub (macOS); elsewhere everything is as before.
- Missing: `popup.document`, `opener.callback()`, `MessagePort`s between tabs, the copy of
  `sessionStorage` (roadmap, "GUI and input").
- Checked in the real window with local pages: a sign-in in a window ended 53 ms after
  `window.open()`, the tab closed, and `focus()` showed the opener. Not checked: the sign-in
  of a real provider.
- Learned from Chrome 159: `open(url, '')` opens a window, `open('', name)` makes the
  caller the opener of the window that it finds, and a window may navigate the frame that opened it but not the page around it.

## 2026-12-23: review fixes of the 2D canvas

- A source without a bitmap and a huge size (`createImageBitmap`, `createPattern`) aborted
  swb; `transferToImageBitmap` allocated past the limits.
- A shadow or filter layer is now the window of the shape, not the whole canvas: 300 shadowed
  labels no longer use up the work of a task. 60 frames of 60 shadowed rectangles (blur 8) on
  1920 x 1080 take 0.43 s in a release build.
- Nested `addPath` no longer copies points; patterns of one image share their charge; a full
  canvas budget collects before it fails; `toDataURL('image/jpeg')` of a canvas without a
  context is a JPEG; the font box of `measureText` is the one of line boxes on macOS.

## 2026-12-23: the rest of the 2D canvas

- `measureText` (all of `TextMetrics`), `strokeText`, `letterSpacing` and the other text
  styles, `Path2D`, `roundRect`, `createPattern`, shadows, `filter`, `toBlob` (PNG, JPEG,
  WebP), `createImageBitmap`, `ImageBitmap` and `OffscreenCanvas` (windows and workers).
  ADR 0167. Values from Chrome are in `engine/tests/canvas_api.rs`.
- `toDataURL('image/jpeg')` now gives a JPEG (before: a PNG).
- Not done: `ImageBitmap` over `postMessage`, `transferControlToOffscreen`, `drawImage` of
  SVG images and videos.

## 2026-12-23: lists of selects, and files for file inputs

- A press on a drop-down `select` opens its list as a menu of macOS, with groups, lines
  and check marks; so do Space, the arrows up and down, and `showPicker()`. Before, only the
  keyboard changed a select, without a list. The engine gives the lines and the place
  (`Page::take_choice_request`), the front end the choice (`Page::give_choice`). The
  menu takes the release of the button, so the window sends it to the page after the
  choice.
- `<input type=file>` works on macOS: a click, a key, `input.click()` and `showPicker()`
  open the panel for files, `input.files`, `FormData` and a submission have the files, and
  `input`, `change` or `cancel` follow. Before, a click did nothing, so no site could take
  an image or an attachment.
- The engine asks and the front end answers (`Page::take_file_request`,
  `Page::give_files`). The interfaces and `input.files = list` exist on all systems; the
  Linux window has no panel, so the click still does nothing there.
- The bytes are read when the user chooses (Chromium: when a script reads them), so files
  have limits: 64 MB for one, 256 MB for a document. The user reads it if they are larger.
  Inputs outside the document lose their files for new ones, the oldest first: pages
  make such an input for each upload and forget it.
- The answer of the user consumes the activation, so a page cannot open one panel after
  the other.
- Missing: files dropped on a page or pasted, `webkitdirectory`, `capture`, larger files,
  and the look of Chromium (the button, then the name; here the name is on the button).
  List boxes (`size` > 1) still look like drop-downs.
- Checked in the real window: the list of a select with keys that a temporary piece of
  code posted, and that the panel for files opens. Not checked: a choice in that panel.

## 2026-12-23: `WebSocket`, `EventSource` and `BroadcastChannel`

- Pages and workers have the three interfaces on all systems (ADR 0165). The
  connections of sockets are in `swb-net`: a thread for the handshake, one pump
  thread for all open sockets, limits for both directions. A page that is slower
  than its server stops the reading.
- `EventSource` reads its stream as the body of a `fetch()` request.
- `BroadcastChannel` is an entry of the port hub; the tabs of the window form a
  group, so a message reaches the other tabs.
- A replay gives a socket a failed connection at once. An open socket does not stop
  the virtual clock.
- Not checked: the 1.fm fixtures are not on the Mac. The tests that use them
  (`engineio_polling.rs`, `onefm.rs`) have new expected values, because a replayed
  `WebSocket` now fails where none existed; they must run on the Linux machine.
- Learned: `closed` and `open` are members of the window, so a test script must not
  use them as counters.

## 2026-12-23: nested CSS rules, and the headers of Fetch Metadata

- CSS Nesting 1 (all systems): style rules in style rules, `&`, conditional rules and
  layers in style rules, declarations after nested rules (`CSSNestedDeclarations`), and
  their CSSOM. The answers for 24 sheets and the changes by scripts are those of Chrome 159
  (`engine/tests/css_nesting`). jsfiddle.net had almost no styles without it.
- The parser keeps `&`. The stylist replaces it: with the compounds of the parent when `&` is
  in the leftmost compound and the parent has one selector (`.a .b { &:hover }` becomes
  `.a .b:hover`, which the lookup tables and the ancestor filter understand), else with
  `:is(parent)`. The size of the result is bounded.
- Requests carry `Sec-Fetch-Site`, `-Mode`, `-User`, `-Dest` and
  `Upgrade-Insecure-Requests` on macOS (`net/src/fetch_metadata.rs`). facebook.com answered
  400 without them; microsoft.com and adobe.com refused swb too.

## 2026-12-23: macOS, the weight of text and static positions

- Text on macOS has the weight that it has in Chrome (`text/src/smoothing.rs`).
  The outline grows by 0.58 % of the font size, at most by 0.3 px, and moves up by
  the same amount; then one of four curves, selected by the color of the text,
  changes the coverage. On a Retina screen the ink differs from Chrome's by less
  than 2 % (before: up to 29 %).
- A positioned box without offsets at the start of a line follows `text-align`,
  on macOS (`ALIGN_STATIC_POSITIONS`). The video of apple.com stood half outside
  the page.
- `ResizeObserver` and `IntersectionObserver` take elements of other documents of
  the page (all systems). They threw a `TypeError`, which stopped airbnb.com. Such
  an element gives no entries yet; in Chromium it does.
- A rule whose selector ends in several classes is filed under the rarest of them
  when the first one has many rules already (`RuleMap::rarest_class`, all
  systems). Airbnb writes `.dir.x` for all its rules and puts `dir` on every element,
  so each element tried all rules, and a script reached its time limit. Now the page
  loads.
- `console` has all methods of the Console Standard (all systems). Scripts of
  a news site ended at `console.group()`.
- A page follows its own `<meta http-equiv=refresh>` on macOS
  (`REFRESHES_PAGES`); before, only the documents of frames did. One site was an
  empty page.
- Learned: a font of rectangles, whose edges are at known fractions of a pixel,
  separates the growth of an outline from the curve that follows it. Real letters
  mix both.
- Learned: pictures of pages at the `load` event miss the images with
  `loading=lazy`; take them with `--settle-ms`.
- Found: stripe.com replaces itself with an error page, because
  `Element.animate` does not exist.

## 2026-12-23: `Intl` for all languages

- `Intl.Segmenter`, `Locale`, `Collator`, `PluralRules`, `ListFormat`,
  `DisplayNames`, `DurationFormat` and `supportedValuesOf` exist, with ICU4X
  2.3 (ADR 0166). x.com, Spotify and Notion stopped without them.
- On macOS the dates, numbers and relative times are in 77 locales, from a
  pack of CLDR data. There `localeCompare` and the `toLocaleString` of arrays
  use their locales and options too; on Linux they ignore them as before.
- `NumberFormat` has compact, scientific and engineering notation, all
  rounding options and `formatRange`; `DateTimeFormat` has `dayPeriod`, the
  hour cycle of the locale and `formatRange`.
- The shell `swb-js` grows by 5.6 MB (5.0 to 10.7 MB). `localeCompare` without
  arguments is as fast as before; sorting with a `Collator` is three times faster.
- Learned: CLDR changes between two releases in many small places. The package
  was one release newer than Chrome; samples of each pattern measured in Chrome
  corrected it better than any rule.
- Learned: a parser that keeps its lists sorted is quadratic: a language tag
  with 100,000 variants took 10 s.
- Learned: `icu_collator` is quadratic after an equal start without a boundary
  (16 s for 200,000 units). swb skips the equal start itself; random texts
  against the crate found the two mistakes in the first version.
- `Intl` is created at its first read: its constructors made the heap of a new
  page larger than the goal in `lazy_interfaces.rs`.

## 2026-12-23: macOS, dialogs, the referrer and form controls

- `alert()`, `confirm()` and `prompt()` ask the user in the window on macOS
  (`Page::set_dialogs`). The time that the user takes does not count against
  the limit of a script. A sandbox without `allow-modals` gets none.
- Requests carry `Referer`, on macOS only (`swb_net::SENDS_REFERRER`). The
  policy comes from the element (`referrerpolicy`, `rel=noreferrer`), `fetch()`,
  `<meta name=referrer>` or the header `Referrer-Policy`, and a redirect can
  change it. `document.referrer` of a page follows the same rules.
- Sliders, `<progress>` and `<meter>` have the look of Chrome on macOS, and the
  mouse and the keys move a slider. Fields have round corners there.
- `accent-color` is parsed on all systems and colors the controls on macOS.
- Web fonts with the axis `opsz` get the optical size of the text on macOS, so
  the headings of MDN are as wide as in Chrome.
- `CompressionStream` and `DecompressionStream` (`streams/deflate.rs`: raw
  DEFLATE of `flate2`, the frames of zlib and gzip in swb). The live examples of
  MDN need them.
- `border-radius` clips images on macOS.
- The obsolete members that reflect attributes (`html-obsolete.idl`) and
  `ARIAMixin` (`aria.idl`) exist. MDN marks the current section with
  `ariaCurrent`.
- Two tests of `slow_replay.rs` that failed "under load" had a real race: a
  worker sends its completion before it counts it as sent, and a page that woke
  between the two waited for ever (virtual time only).
- Learned: a decoder of DEFLATE can read the whole input and hold output back, so
  only a call that gives nothing ends its loop.
- Learned: the referrer of a request must be fixed before each redirect, or a
  later response with `unsafe-url` gets the full URL that the first policy hid.
- Learned: the constructor of a document without scripts already starts its
  loads, so what its requests need must be in `DocumentInit`, not set later.

## 2026-12-23: M23 step 8c, fast raster paths for canvas images

- A reproduction of the voxel frame without WebGL showed where the
  render goes: the two full-window canvas images took 84 % (scale 1) and
  94 % (scale 2) of the instructions, in tiny-skia's pattern fill.
- New fast paths draw a single image 1:1 or with bilinear scaling with
  the general path's bytes: 5.0 times fewer instructions per frame at
  scale 1 and 3.3 times fewer at scale 2. Differential tests compare them
  with the general path; `just snapshot` does not change. The bilinear
  arithmetic was measured as a black box.
- In the GUI on the NVIDIA GPU: 49.7 frames per second at scale 1 (was
  36.1), 20.9 at scale 2 (was 11.0). The page's own work is now the
  larger part of a frame (about 27 ms at scale 2).
- Next: step 9, the exit test, the hostile cases and the owner's try.

## 2026-12-23: M23 step 8b, the voxel game on the NVIDIA GPU

- The budgets of works item 2 are met on the GPU: the first world frame
  at 2.55 s (budget 4 s), play in the GUI at 36 frames per second at 1280
  x 720 (budget 30). Headless the game plays at 52 to 59 frames per
  second.
- swb's WebGL frames equal Chromium's on the same GPU in all ten views.
- The GPU process needs at most 3.4 ms a frame; the per-draw `glGet` and
  the zero fill of `texStorage*` are no problem (backlog items closed).
- The GUI rasters the whole page in every frame of the game: 14 ms at
  scale 1, 61 ms at scale 2 (11 frames per second). The owner chose a
  step 8c for it before the try.
- Next: step 8c, fast raster paths for canvas images.

## 2026-12-22: macOS, the profile and downloads

- The window on macOS keeps cookies, `localStorage`, history, bookmarks, zoom and
  the last tabs in a folder (ADR 0164). The address field suggests pages from
  the history and the bookmarks.
- Responses that swb cannot show and links with `download` are saved to
  `~/Downloads`; the body goes from the network to the disk.
- On macOS, HTTP 204 and 205 leave the page as it is, and the page goes on loading
  while a navigation waits for its response.
- The address bar does not show a user name or a password, and shows the end of a
  long host, so that `https://bank.test@evil.test` looks like what it is.
- Learned: pages make a blob URL, click a link to it and revoke it in the same
  task, so its content must be read at the click.

## 2026-12-22: scrolling moves pixels

- A scroll of the viewport moves the pixels of the last frame and draws the
  exposed strips, fixed and sticky boxes and what the viewport's edge cuts
  (ADR 0044 section 23). A wheel step at scale 2 takes 3.2 ms instead of
  5.1 ms on the Wikipedia article and 7.4 ms instead of 21.8 ms on the GitHub
  page; the BBC page stays at 1.8 ms.
- Rounded borders composite only their four bands, and region rasters skip
  layers outside the parts, so full rasters are faster as well (GitHub 21.8 to
  10.3 ms).
- Learned: tiny-skia gives a path that leaves the pixmap other coverage on
  its curves, so cut curves are damage; and coordinates must be rounded at the
  old offset and then moved, or lines of text jump by a pixel at scale 1.25.

## 2026-12-22: macOS, tabs and the browser UI

- The window on macOS has tabs in the title bar, a menu bar, a context menu,
  find in page, zoom, search from the address field and dark mode (ADR 0163).
  Links that ask for a new window and `window.open` make tabs.
- The automation methods `window.*` drive the window and take its picture.
- Learned: `AppKit` moves a window for presses in a transparent title bar even
  when winit's view gets them; the view must say that it does not want that.

## 2026-12-22: macOS, faster frames

- Frames go to the window server in shared memory (`crates/macos`, ADR 0162),
  and large images and layers are drawn on several threads. The YouTube watch
  page went from 12 to 15 frames a second to 59 on a Retina screen.
- Learned: with a fixed division of the rows, the main thread waited longer for
  the threads that start late than it drew. A queue of small bands fixed it.

## 2026-12-22: macOS port, sound output

- The audio output of media builds runs on Core Audio on macOS
  (`media-ffi/csrc/coreaudio.c`), behind the C functions that the PipeWire
  output has (ADR 0047). `tools/ffmpeg/build.sh` builds FFmpeg 9.0.2 on macOS
  in 52 s.
- MP4, WebM, YouTube and the radio of target 10 play on macOS. YouTube shows
  only 12 to 15 frames a second on a Retina screen (macos-port.md, "Open
  problems").
- swb names macOS in its user agent string there (ADR 0030).
- Twelve public pages (Wikipedia, GitHub, BBC, OpenStreetMap, Apple and
  others) loaded with JavaScript in 1.5 to 6 s with at most 340 MB and
  without a panic.
- Learned: Core Audio reports neither the start of the sound nor the loss of
  the device, so the output counts its cycles.
- Next: [macos-port.md](macos-port.md), "Next steps".

## 2026-12-22: macOS port, device pixels, controls, emoji

- On Retina screens, line metrics and border widths round to device pixels
  on macOS, as in Chrome. The line boxes of 21 families at 20 sizes are equal
  to Chrome's at both scales.
- `disc`, `circle` and `square` are drawn as shapes on macOS
  (`layout/src/list_symbol.rs`), and text fields and selects have Chrome's
  sizes there.
- Emoji are drawn in color on macOS (`text/src/color_bitmap.rs`), with the
  pictures read one by one from the 190 MB font file, and dingbats come from
  Zapf Dingbats (ADR 0006).
- The tests of the crate `swb` build on macOS. A test of `canvas_text.rs`
  waits for its image now: the first `data:` fetch of the test's site loads
  the root certificates, about 200 ms on macOS.
- Learned: Chrome on macOS sizes a text field with the width of `x` and the
  ascent of the font, not with its average and maximum widths.
- Next: [macos-port.md](macos-port.md), "Next steps".

## 2026-12-22: macOS port, application and keys

- `just app` packs swb as `out/macos/swb.app` (`tools/macos/`), which starts
  with a double click and has JavaScript on.
- The window uses Command for its shortcuts on macOS, and text fields and
  scrolling follow the keys of macOS (`page/mac_keys.rs`). Option writes
  characters such as `@`; before, the page dropped them.
- Next: [macos-port.md](macos-port.md), "Next steps".

## 2026-12-22: macOS port, size of the system font

- `system-ui` text has the width of Chrome: the optical size axis and the
  tracking of San Francisco follow the font size (`text/src/system_ui.rs`,
  ADR 0006 "Update (2026-12-22)"). `FontQuery` has a new field `size`.
- Next: [macos-port.md](macos-port.md), "Next steps".

## 2026-12-22: macOS port, line height

- Times, Helvetica and Courier have the line height of Chrome on macOS: 15 %
  more, added to the ascent (`FontMetrics::line_ascent`, ADR 0006 "Update
  (2026-12-22)"). Times and Helvetica are the default fonts, so this changes
  most pages without fonts of their own.
- Next: [macos-port.md](macos-port.md), "Next steps".

## 2026-12-22: macOS port, JavaScript in the window

- The `swb` binary has a main stack of 16 MiB on macOS, and the check asks the
  thread for its real stack (`stack.rs`, ADR 0028 section 2). JavaScript works
  in the window.
- Learned: on macOS the size in the executable decides, and `getrlimit` does
  not show it.
- Next: [macos-port.md](macos-port.md), "Next steps".

## 2026-12-22: macOS port, system fonts

- The release build of `swb` for Apple silicon works without code changes,
  and the window opens. State, decisions and open
  problems: [macos-port.md](macos-port.md).
- System fonts come from Core Text (`text/src/source/coretext.rs`, ADR 0006
  "Update (2026-12-22)"). Chrome on the same machine gives the same text
  widths for the common families.
- Learned: Apple's Chinese system font has no outlines in a documented
  format, and some of Apple's fonts do not mark their italic faces.
- Next: JavaScript in the window, which the stack limit of macOS turns off.

## 2026-12-23: M23 step 8a, the voxel page with its own pointer lock

- Step 8 has two parts: 8a runs on llvmpipe without times; 8b measures
  the budgets on the NVIDIA GPU (owner's agreement: right after 8a).
- The voxel probe has 7 new cases with the browsers' own pointer lock
  (the stub of step 1 stays the default). swb equals Chromium in all 7:
  the lock on a click, mouse look, the pause menu when the lock ends,
  Resume. Headless Chromium sends motions back to (0, 0) around a lock;
  the init script drops negative motions in both browsers, so the sign of
  a mouse look is still untested.
- `swbtools gui-voxel` plays the voxel page in the GUI of a `webgl` build
  on a private Xvfb with llvmpipe: 16 checks pass (the grab, mouse look,
  W, Escape and the pause menu, Resume, focus loss, the window shows the
  page's frame).
- The other targets keep their scores in the default and the `webgl`
  build (works item 7). OpenStreetMap asks only for WebGL 1, so its
  thumbnails stay empty. One JS-on run of osm-zagreb under load had an
  empty map (backlog).
- Next: step 8b.

## 2026-12-23: M23 step 7b, pointer lock in the GUI

- The GUI now grants the page's pointer lock: it grabs and hides the
  cursor, sends the raw mouse motion to the page, and gives clicks and the
  wheel to the page while locked. Escape and the loss of the focus give
  the mouse back; Escape does not reach the page. A notice says "Press
  Esc to show your cursor". Results: roadmap, "M23 step 7b: results".
- The engine got `Page::pointer_lock_queued()`: a granted lock is active
  only after the next rendering update, and without it the GUI released
  the grab right after it answered.
- Xvfb's test pointer is an absolute device, so its raw motion gives
  positions, not distances: the GUI test checks that motion arrives, not
  its size. Wayland and the feel of mouse look (unaccelerated motion) are
  for the owner's try.
- Next: step 8, the voxel page against Chromium, budgets and the GUI.

## 2026-12-22: M23 step 7a, pointer lock and modifier keys in the engine

- Step 7 has two parts: 7a the engine, bindings, automation and probes;
  7b the GUI's cursor grab.
- Pointer lock for the top-level document, with the promise, the events
  and the mouse events of a locked mouse (the locked element as the
  target, frozen coordinates, the host's `movementX` and `movementY`).
  Headless Chromium grants a lock without an activation and keeps it on
  Escape; swb headless does the same. The engine asks its host
  (`PointerLockHost`), so 7b only has to grab the cursor in the GUI.
- Shift, Control, Alt and Meta alone now fire key events with their side;
  Shift alone sets the keyboard modality. The automation API now presses
  the modifier keys of a step with events, as Playwright does.
- 25 of 31 pointer lock cases and 37 of 37 modifier cases equal Chromium;
  the others are departures with reasons (frames, `pointerrawupdate`, the
  time of the exit event). ADR 0062. Results: roadmap, "M23 step 7a:
  results".
- Next: step 7b, pointer lock in the GUI.

## 2026-12-22: M23 step 6, Canvas 2D speed for the voxel game's HUD

- The owner allowed timing runs for this step (CPU only, no GPU).
- The voxel game's held tool (`drawHand`: a whole-canvas `clearRect` and
  25 rotated `drawImage` calls) went from 34 to 39 ms a frame to 8.6 to
  10.4 ms (walk and idle; Chromium 0.05 ms). The hand alone is 8.8 ms;
  the idle mean is above 10 ms because of the hit flash (a radial
  gradient over the whole canvas), 85 -> 27 ms. Results: roadmap, "M23
  step 6: results".
- The rotated draws now run each line only over the covered columns, and
  the nearest filter draws runs of one source pixel: along a line the
  rounded source position only moves one way, so the runs can be found
  with exact samples. Floors and roundings no longer call the library;
  a whole-canvas clear makes a new bitmap instead of copying the one the
  frame holds; gradient fills with `source-over` have a fast path.
- No pixel changed: each fast path is tested against the general path.
- Note for timing runs: the machine has performance and efficiency
  cores; the same code runs 1.8 times slower on an efficiency core
  (docs/testing.md).
- Next: step 7, pointer lock and key events for a modifier key alone.

## 2026-12-22: M23 step 5b3, WebGL renderbuffers, blits, queries, syncs

- The last part of step 5b: renderbuffers with multisample,
  `framebufferTextureLayer`, `blitFramebuffer`,
  `invalidate(Sub)Framebuffer`, `getInternalformatParameter`, queries,
  sync objects, the fragment output type rule of the draws,
  `getUniformIndices` and `getActiveUniforms`. Results: roadmap, "M23
  step 5b3: results". Step 5b is done.
- Query results come from the GPU process with the `Completed` of their
  flush and reach the page only between tasks. Sync objects need no
  driver object: a sync is signaled when the flushes of the task that
  made it completed.
- The shader checker now keeps the types of the fragment outputs, so the
  draws can check them against the color buffers.
- Next: step 6, Canvas 2D speed for the page's HUD.

## 2026-12-22: M23 step 5b2, WebGL textures and samplers

- Textures: the format and type table of WebGL 2, uploads from views and
  from image sources (image elements, 2D and WebGL canvases,
  `ImageData`), uploads over 64 MiB in parts, copies, samplers, every
  texture parameter, `getShaderPrecisionFormat` and the shadow sampler
  rule. Results: roadmap, "M23 step 5b2: results".
- The safety boundary is the number of bytes that the driver reads for
  each upload: `swb-gl-ffi` computes it by OpenGL ES 3.0.6 §3.7.2 and
  refuses shorter data. A driver test places an unreadable page right
  after the data of every format and type; llvmpipe reads no byte past
  it.
- The GPU process now fills `texStorage*` images with zeros, as WebGL 2
  requires; before, they held the driver's memory.
- Chromium's measured answers differ from the specifications in two
  places (`texSubImage3D` with `null`, `copyTexSubImage3D` into a missing
  level); swb follows Chromium (ADR 0060 section 19).
- Next: step 5b3, renderbuffers, blits, queries and syncs.

## 2026-12-22: M23 step 5b1, WebGL state, buffer ranges, vertex arrays

- The owner had step 5a's six patches committed, agreed to a test on the
  NVIDIA GPU (the GPU process's memory limit holds with room; ADR 0060
  section 17), and chose to do step 5b now, in three parts.
- 5b1: the state calls the voxel page did not need, `clearBuffer*`,
  buffer sub-data, copies and reads, uploads over 64 MiB in parts, vertex
  attribute values, instancing, range draws and vertex array objects.
  Results: roadmap, "M23 step 5b1: results".
- Vertex arrays touched the `unsafe` layer: it keeps a shadow per vertex
  array and still never binds vertex array object 0, so no page call
  can make the driver read client memory.
- Next: step 5b2, textures and samplers.

## 2026-12-22: M23 step 5a4b, the voxel page against Chromium

- The voxel page runs in a `webgl` build with a GPU process on llvmpipe:
  all 11 probe cases equal Chromium on the same driver, and the WebGL
  canvas of every view was measured bit for bit equal to Chromium's (the
  test asserts the works list's tolerance). Step 5a is done.
  Results: roadmap, "M23 step 5a4b: results".
- The page's probe needed `readPixels`; no state call of step 5b.
- Eight WebGL hostile cases found four faults: the driver's memory had no
  bound (a draw of 2^31-1 points grew llvmpipe by 2.4 GB a second), a
  passed deadline was noticed only at the next task, every resize
  reached the GPU process, and a warning per lost context. All fixed. The
  memory limit is not tested on the NVIDIA driver yet (step 8).
- Next: the owner decides about step 5b (the other WebGL calls, or the
  backlog); then step 6, Canvas 2D speed.

## 2026-12-22: M23 step 5a4a, WebGL in the engine

- Pages now reach the GPU process: the present into the canvas bitmap,
  reads of WebGL canvases, context loss and restore. Results: roadmap,
  "M23 step 5a4a: results".
- The first real pages found a GPU process bug: a context without a
  surface starts with a 0 x 0 viewport, so a page that never called
  `viewport` drew nothing.
- The present request moved into the rendering update: a headless run
  renders only for screenshots, but Chromium clears the drawing buffer
  after two animation frames also headless.
- 5a4a ran beside the 5a3b fix round, fenced off from the files the fix
  changed; the merge was clean.
- Next: step 5a4b, the voxel page's views against Chromium on llvmpipe,
  and the WebGL hostile cases.

## 2026-12-22: M23 step 5a3b, shaders, textures, framebuffers and draws

- The rest of the voxel page's WebGL calls work behind the feature:
  shaders and programs through swb's shader checker, uniforms, textures,
  framebuffers and draws with the index checks. Results: roadmap, "M23
  step 5a3b: results".
- The checker runs in the browser at `compileShader` and `linkProgram`;
  the GPU process gets only the checker's emitted text, and only for a
  link that passed.
- The page's load and first frame record the same calls as in Chromium,
  and a page draws through the real GPU process on llvmpipe.
- 5a3b ran while the full checks of 5a3a ran in main. Its base had two
  problems that main had fixed meanwhile (rustfmt, and an overload rule
  stricter than Chromium's); the agent took the fixes as a patch.
- Next: step 5a4, the engine: present, canvas reads, context loss; then
  the voxel page's views against Chromium.

## 2026-12-22: M23 step 5a3a, the WebGL 2 context in the browser

- `WebGL2RenderingContext` exists behind the Cargo feature `webgl`: the
  Khronos IDL with a new `[SwbFeature]` attribute of the bindings
  generator, ids, the shadow state, the error flags, the memory and
  context limits, the sink to the GPU process. The voxel page's state
  calls and buffers work; the other members set `INVALID_OPERATION` with a
  warning. Results: roadmap, "M23 step 5a3a: results".
- Step 5a3a ran while 5a2 was in review (separate crates); its patch
  then had two small conflicts in `justfile` and `docs/testing.md` with
  the 5a2 fixes, resolved by hand.
- The WebGL overloads needed buffer types in the Web IDL overload and union
  rules. That changes every API: the review checked the other generated
  code and found only `ImageData` and one union affected, both now closer
  to Chromium.
- The review found no panic with hostile scripts. It found that a lost
  context kept its copies of index buffers: a page that makes and drops
  contexts could hold gigabytes while its budget read 0. Fixed.
- Next: step 5a3b, shaders, textures, framebuffers and draws.

## 2026-12-22: M23 step 5a2, the GPU process

- The owner is away for the night and asked for no commits: each step is
  kept as a patch in `out/m23-patches/` and committed in the morning.
- `swb --gpu-process` runs the WebGL driver in its own process;
  `GpuHost` in the browser starts it, gives each page a channel, and
  kills and restarts it when a reply is late. Results: roadmap, "M23 step
  5a2: results".
- The GPU process takes its control socket on standard input, because
  taking a raw descriptor number needs `unsafe` code, which the browser
  crates do not have.
- The review sent hostile messages over a raw socket to the real process.
  Each ended only its channel. It found two bugs in the host: blame went to
  whichever page noticed a hang first, and a send could block without a
  limit. Blame now goes to the page with the oldest outstanding request,
  because the GPU process runs all pages' work in arrival order.
- The WebGL tests now also set `LIBGL_ALWAYS_SOFTWARE=1`, so that Mesa
  cannot pick a hardware driver before the renderer check.
- Step 5a3 splits into 5a3a (context, state, buffers) and 5a3b (shaders,
  textures, framebuffers, draws). 5a3a started while 5a2 was in review,
  because it changes other crates.
- Next: step 5a3a.

## 2026-12-21: M23 step 5a1, the GL binding and the GPU protocol

- Step 5a has four parts (roadmap, M23 plan); the owner asked that agents
  run nothing on the GPU and no timing runs without asking, because the
  machine is busy with other work. Everything runs on llvmpipe.
- `swb-gl-ffi` (from the experiment, now with the rules of ADR 0060
  section 8) and the protocol of `swb-gpu-ipc`. Results: roadmap, "M23
  step 5a1: results".
- The review audited all 103 `unsafe` blocks and found every SAFETY
  argument true. It found one stale thread-local: after a second display
  open, a context believed it was still current. The calls then ran with
  no context and returned zeros, with no error. A test now covers it.
- The declaration test compares each hand-written signature with the
  Khronos registry; it caught a deliberately wrong declaration.
- Next: step 5a2, the GPU process.

## 2026-12-21: M23 step 4d, link, reflection and the shaders for the driver

- `swb-glsl` links programs, gives the reflection that the WebGL calls
  need, and writes new GLSL ES 3.00 text for the driver: renamed names,
  clamped dynamic indices, zero values, guarded texel fetches. Results:
  roadmap, "M23 step 4d: results". Step 4 is done.
- Link score: 430 of 434 statuses equal Chromium's (the others need
  uniform blocks); reflection equal in 420 to 427 of 427 links.
- Before the GPU process exists, Chromium served as a test driver: every
  emitted shader compiled and every emitted program linked there. The
  first run found a statement that the emitter dropped.
- The review hunted for any dynamic index that reaches the driver
  without a clamp, because the emitter is the boundary between a page's
  shader and the driver.
- Measured: Chromium counts the resource limits at link, and
  `layout(location)` wins over `bindAttribLocation`; the ADR had both
  wrong (amendment, ADR 0061 section 11).
- Next: step 5a, the GPU process and the voxel page's WebGL calls.

## 2026-12-21: M23 step 4c, the semantic rules of the shader checker

- `swb-glsl` checks types, qualifiers, precision, constant folding,
  statements and all built-in functions of GLSL ES 3.00 (611 overloads,
  written from the specification). Results: roadmap, "M23 step 4c:
  results".
- Score against Chromium's recorded Khronos verdicts: all compile
  statuses equal except 7 uniform-block shaders (rejected on purpose),
  and every shared rejection fails at the same line. A test keeps the
  counts from dropping (`just glsl-scores`).
- The review looked for false rejections, which matter more than false
  accepts (a page that Chromium runs would stop drawing): 23,280
  generated valid shaders, none rejected.
- Measured: Chromium reports recursion and undefined functions after the
  parse, without a line, and counts the resource limits at link, not at
  compile. The ADR had both wrong (amendment, ADR 0061 section 10).
- The full check ran under the owner's video encoding (load average about
  35); a timed focus test of `swb-automation` failed and is now in the
  list of load-sensitive tests.
- Next: step 4d, reflection, link and the shaders for the driver.

## 2026-12-21: M23 steps 4a and 4b, the Khronos verdicts and the checker's front end

- Step 4 has four parts (roadmap, M23 plan). 4a and 4b changed separate
  parts (a tool, a new crate) and ran in parallel; one commit.
- 4a records Chromium's verdicts on the 60 Khronos GLSL ES 3.00 pages:
  795 compiles and 447 links, with reflection. The recorder must not
  change what a page sees: its first version asked for the location of
  long uniform names and so made a page's own checks fail. It also
  counted a `#version` after a blank line as GLSL ES 3.00; Chromium
  compiles such a shader as GLSL ES 1.00.
- 4b: the crate `swb-glsl` (preprocessor, tokens, parser, log, limits).
  No front-end error on the Khronos shaders that Chromium accepts, and no
  panic on any of them.
- The review found a macro path outside the token budget: 255 nested
  calls of `#define F(x) x` took 4 s and 4.7 GB. Every token that macro
  arguments take is now counted.
- Measured facts that the ADR got wrong (amendment, ADR 0061 section 9):
  Chromium counts LF CR as two lines, ends the source at a NUL, accepts
  anonymous structs.
- Next: step 4c, the semantic rules, the built-in functions and the
  conformance score.

## 2026-12-21: M23 step 3, the ADRs of WebGL2 and of the shader checker

- ADR 0060 (WebGL2 architecture) and ADR 0061 (the GLSL ES 3.00 shader
  checker). Summary: roadmap, "M23 step 3: results".
- The owner decided four points (ground rules, 2026-12-21, "the WebGL
  details"): the GPU process is `swb --gpu-process` (the owner asked
  first how Chrome and Firefox do it: on Linux both start their child
  processes from the same binary with an argument), one per browser;
  `VENDOR` and `RENDERER` are Chromium's strings; GLSL ES 1.00 and
  uniform blocks wait; step 5 has two parts (5a the page's calls, 5b the
  rest).
- A new probe of 20 cases measured Chromium on its software renderers:
  limits, context count, context loss, errors, compile logs, link logs,
  reflection, sync objects, the drawing buffer. Some facts changed the
  design: a fence never completes in the task that made it, so
  `clientWaitSync` never waits and needs no round trip; an unused uniform
  is not active; a canvas outside the document is never cleared.
- The review found that a checker that runs its phases one after the
  other can give a first error that is not the earliest in the source.
  The checker now pulls tokens through the preprocessor and checks each
  unit as the parser completes it.
- Learned: the GLSL ES 3.00 specification allows nothing but white space
  before `#version`; Chromium also accepts a block comment on the same
  line. The review's premise (comments allowed) was wrong, and the
  measurement settled it.
- Next: step 4, the shader checker (`implementer-hard`).

## 2026-12-21: M23 step 2, the WebGL experiment and the design decision

- An experiment on the branch `m23-webgl-experiment`: own EGL and OpenGL
  ES bindings loaded at run time, a minimal `WebGL2RenderingContext`
  without validation, the frame read back into the canvas. Results:
  roadmap, "M23 step 2: results".
- The voxel page renders bit for bit as Chromium does on the same
  driver, on the GPU and on llvmpipe, in all 10 views.
- Mesa's EGL crashed the process once (a segfault in `eglInitialize`),
  and an endless shader on llvmpipe blocks every later GL call in the
  process; only the end of the process stops it.
- A GPU process costs 0.95 ms a frame with the image through a pipe, and
  0.01 to 0.06 ms with shared memory (`memfd`), about the same as a
  thread.
- The owner asked about porting, embedding, crash rates and the other
  browsers, and chose a separate GPU process with shared memory, without
  a thread version (ground rules, 2026-12-21).
- The owner held the timing runs while the machine was busy, and let
  them run later. The runs checked a 1-second CPU sample and the GPU's
  use before each series.
- Next: step 3, the ADRs of the WebGL architecture and of the shader
  checker.

## 2026-12-21: M23 step 1, the survey of the voxel game

- Fixtures of the page (`sunvale`, committed) and a probe with fixed
  camera views, menus, mining, save and load, and WebGL call counts.
  Results: roadmap, "M23 step 1: results".
- Headless Chromium has four WebGL renderers here, without a window:
  SwiftShader, the GPU through Vulkan, the GPU through EGL, llvmpipe
  through EGL. The tools take `--webgl NAME`. The EGL ones use the same
  drivers as swb will, so a difference on the same driver is swb's.
- The four renderers differ by little except on water (the shader's
  `sin` of a large argument). That sets the tolerance of the frames.
- swb with a WebGL stub that does nothing: the start takes 2.45 s (budget
  4 s), and the game state equals Chromium's. A frame takes about 50 ms,
  and 34 to 39 ms of it are the page's hand, drawn with Canvas 2D. The
  interpreter is not the limit for 30 frames per second; Canvas 2D is. The
  plan gets a step for it (step 6).
- The game's controls use Shift alone for sprint; swb fires no key events
  for a modifier key alone. Step 7 takes it with pointer lock.
- The Khronos conformance suite is MIT. Its static shader cases are few
  (56), so step 4 records Chromium's verdict for every shader that the
  GLSL ES 3.00 pages compile.
- Learned: the 1-minute load average is a bad gate for timing runs when
  our own software renderers use 20 threads; a 1-second sample of
  `/proc/stat` is better.
- Next: step 2, the experiment on a branch (EGL and OpenGL ES bindings,
  frame time, read back, endless shaders on llvmpipe).

## 2026-12-20: the M23 plan (WebGL2, the voxel game)

- The owner chose the target of M23: the voxel game "Sunvale"
  (https://senko.net/vibecode-bench/2026/voxel-gpt-6.3-astra.html,
  target 16), one HTML file in WebGL2. Web Audio is out of scope; the
  page catches the missing `AudioContext` and runs silent.
- A static reading of the page: two GLSL ES 3.00 programs, a texture
  array, a depth texture for shadows, 32-bit indexed draws; no
  extensions. It also needs pointer lock, which swb lacks. swb shows the
  page's message "This world needs WebGL 2".
- The owner confirmed the works list (roadmap, "M23 plan"): the world
  renders and plays as in Chromium on the GPU, renders on llvmpipe
  without a GPU, every shader passes swb's own checker, hostile pages do
  not crash or hang swb, WebGL is a Cargo feature.
- Owner decisions: swb has no code for a specific GPU or vendor, only
  the standard EGL and OpenGL ES interfaces; the page's fixtures are
  committed; an endless shader runs on the NVIDIA GPU only with the
  owner's agreement.
- Risk: swb's JavaScript is about 40 times slower than V8 with its JIT,
  and the page builds its world and meshes in JavaScript.
- Next: step 1, the survey.

## 2026-12-20: the docs lint before M23

- The owner asked for a lint of the docs and a shorter roadmap. Seven
  read-only agents linted parts of the docs; one implementer moved the
  cited text and redirected the citations.
- `roadmap.md`: 17,493 → about 5,750 lines. Each done milestone is a
  short summary with a "Details" line that gives its devlog dates. The
  backlog is grouped by area (owner's choice) instead of by milestone:
  797 items, 31 old items removed as done or obsolete (with evidence),
  49 duplicates merged, 12 items added from the old step logs. A script
  checked that every old item is either kept or removed with a reason.
  "Pending decisions" is gone: ADR 0021 decided it on 2026-10-08.
- New `milestone-records.md`: the works lists of M8 to M22, the "Not in"
  lists and the step results that tests, ADRs and docs cite, copied
  word for word. About 120 citations in code comments and docs point
  there or to the new backlog areas.
- Owner decisions: targets 7, 8 and 10 are accepted; ground rule 6
  records the clean-room rule of ADR 0021; CLAUDE.md names
  `just tools-check` in `just check`, the `media-ffi` exception to the
  lints, `just check-media` in each maintenance, testing.md in the
  read-first list, and the "Flaky tests" area.
- Lint fixes: README.md (15 targets, the media build), targets.md (a
  blank line broke the table; long rows shortened), testing.md (claims
  that `box-shadow`, the ellipsis and `local()` fonts are missing; the
  hostile set's size, time and known failure), performance.md (the page
  load budgets in one table), architecture.md (threads), an ADR index
  (`docs/adr/README.md`) and the amendments in three ADR status lines,
  the license row and notice of the `youtube-watch` fixture.
- Learned: tests and ADRs cite roadmap sections by name, so a rewrite of
  the roadmap must keep the cited text somewhere. Cite
  `milestone-records.md` for works lists from now on, and new step
  results that a test needs belong in testing.md or an ADR, not only in
  the roadmap.
- Next: M23 (WebGL2) plan and works list.

## 2026-12-20: M22 done, target 15 accepted

- The owner tried git.kernel.org, YouTube playback and videojs.org live
  in the GUI with the media build of 6de3661d and accepted target 15
  (works item 9). The exit test records the verdict: all 9 works items
  are met.
- M22 added dedicated workers on their own threads, `isSecureContext`
  and `crypto.subtle` (SHA digests, HMAC, AES-CTR, AES-CBC and
  AES-GCM), the Streams Standard with bodies as streams, and
  `fetch()` bodies from the network in parts. The Anubis challenge of
  git.kernel.org solves itself in about 2 s.
- Next: M23 (WebGL2).

## 2026-12-19: M22 step 8, the maintenance

- Two read-only reviews of the M22 code found no dead code and no
  confirmed bug, and 35 items of duplication, names, sizes and docs. One
  implementer session made most of them; the review of its diff found
  no change of behaviour.
- The readable and the writable controller share one queue of chunks
  and sizes (`SizedQueue`). Helpers that were written two to four times
  are shared: the realm of an object, the range of an `ArrayBuffer` or
  view, the start of a controller, the listener checkpoints of a task
  (17 copies), the text of a `Blob` or `data:` worker script.
- The tests of `net/src/loader.rs` moved to their own file; the file
  was the largest of M22 (2,041 lines, now 1,198).
- One bug of the log: a worker's URL was cut at byte 120 for the log,
  but in full when byte 120 fell inside a multi-byte character.
- The media test that failed since M19 step 4a now starts its time
  after `appendBuffer()` returns. `just check` does not build the media
  tests of the engine, so it went unseen for three milestones; each
  maintenance now runs `just check-media`.
- Six items stay in the backlog, because they would change the order
  of events or of errors (one IDL mixin for `WindowOrWorkerGlobalScope`,
  one list of late answers, one step function for network bodies) or
  gain little.
- Next: the owner's try of git.kernel.org (works item 9).

## 2026-12-19: M22 step 7.3, the exit test

- `crates/automation/tests/m22_exit.rs` maps the 9 works items to the
  tests, the probe files and cases with Chromium's answers, the tool
  runs, the hostile cases and the departures with their backlog lines.
  Items 1 to 8 are met; item 9 (the owner's try) is open.
- The works list names three probe files for workers (36 cases); steps
  3.1 to 3.6 made four more (40 cases). The exit test maps all seven.
- The other targets equal the end of M21: with JavaScript off in every
  value; with JavaScript on in 14 of 17 fixtures. The three others
  (`ars-technica`, `senko-rts`, `super-on-and-off-road`) vary the same
  way at both commits in 7 runs each.
- The whole hostile set: 845 cases, 811 ok, the one known failure, and
  33 media cases skipped. The 68 cases of M22 are ok.
- The review found a guard that did not fail when a departure was added
  to the table of virtual time; it counts the entries now.
- Next: the maintenance of M22 (step 8), then the owner's try.

## 2026-12-19: M22 steps 7.1 and 7.2, the outline and the live pages

- The outline now follows `border-radius`: a corner whose radii are
  above 0 gets the outer radius radius + offset + width, as 78 Chromium
  screenshots show (`tools/probes/outline-radius.json`). The progress
  bar of git.kernel.org's challenge had 608 pixels that differed from
  Chromium, now 119 (the border rasterizer's antialiasing). The shots
  also show four older differences of borders and outlines (the dash
  pattern, the light side of black 3D styles, a degenerate outline,
  `corner-shape` on outlines): in the backlog.
- git.kernel.org in the window on Xvfb, live: the challenge shows,
  solves itself in about 2.5 s, and the list follows. A reload and a
  click on a repository show no new challenge. Two of about 30 loads got
  HTTP 502 from the server after the challenge was passed; 20 loads in a
  row afterwards did not, in swb nor from Python with the same cookies.
- YouTube plays live (480p, then 720p), videojs.org plays after a click,
  and BBC and Ars Technica behave as with the M21 binary.
- Next: step 7.3, the exit test.

## 2026-12-19: M22 step 6, `fetch()` bodies from the network in parts

- The loader delivers a `fetch()` response at its head and writes the
  body into an `Incoming` (`swb_net`): a buffer with readers that have
  their own positions (a clone is a second reader), the document's
  budget, a mode (collect or stream) and a cancel hook. The runtime reads
  it through `Source::Network` (chunks of what is there, at most 2 MiB)
  or through a read that waits for the end (`text()` and the others).
- Stream mode starts at the first read of `body`: the thread waits when
  1 MiB is buffered, and first leaves the pool of 8 (at most 32 such
  threads per page). One wake-up per runtime (`BodyWake`: a WAKE
  completion of the page's loader, a mail of a worker) and one task per
  body with news. Aborts, `cancel()` and the collection of the last
  reader stop the download; a full budget asks for a collection.
- In virtual time the body comes whole and shows 64 KiB per task.
  Chromium's messages are measured with a new probe file, whose server
  sends in steps and breaks connections. Tests under load in 8 copies
  found two lost wake-ups, now fixed.
- 1,000 small `fetch()` calls take 15 % less time; the first byte of a
  32 MiB body comes after 0.5 ms instead of 25 ms.
- The review found that 8 streams which send a little and stall stopped
  every other `fetch()` of the page, and that one reused `AbortSignal`
  kept every response alive. Streams now leave the pool at the first
  read of `body`, and the signal holds its responses weakly. An empty
  gzip or br body no longer fails (a new probe case shows that Chromium
  gives ""). All fixed, with tests that fail without the fixes.
- The full check in main failed one test of real time: the challenge
  page of git.kernel.org writes its hash speed only after 1 s of hashing,
  and since step 4 an idle machine solves the fixture's challenge in
  323 ms. The test passed only on a busy machine (also at 070fd904). It
  now waits for the progress bar or for the page of the solution
  (`workers::threads::the_workers_of_the_challenge_page_post_their_progress`).
- A media test fails since M19 step 4a, which made script work move the
  virtual clock: the 8 MB copy of an `appendBuffer` call takes 0.3 ms of
  page time, and the test wants 0. The media checks had not run since,
  because no commit changed the media crates. In the backlog, to fix in
  the maintenance of M22.
- Next: step 7, the GUI and the live pages, the exit test and the hostile
  cases.

## 2026-12-19: M22 step 5.3, bodies as streams

- `Request.body` and `Response.body` are `ReadableStream`s over the bytes
  of the body: one chunk, or chunks of 64 KiB for a Blob. The stream is
  made at the first read of `body`, so pages that call only `text()` pay
  for none. `new Response(stream)` keeps the page's stream;
  `Blob.stream()` and `File.stream()` exist (ADR 0058 section 4).
- `text()` and the other Body methods read a body with a stream through
  a new read request (`ReadRequest::Collect`, `fetch/consume.rs`) in a
  loop, and charge the collected bytes to the heap first. The promise
  settles in a task, as Chromium's: one task for bytes, two for a stream,
  a Blob or a clone (measured in 2 orders against microtasks, a message
  and timers). Before, a read of bytes settled at once.
- `clone()` shares the bytes, or tees with structured clones for the
  second branch. The probe file `streams-bodies.json` has 18 cases and
  equals Chromium except the listed departures. `just wpt`: 4,634 tests
  pass (4,394 before); `bodies` 1,247 (Chromium 1,245).
- The review found that a chunk whose buffer the page detached read as
  no bytes; Chromium rejects with `Failed to fetch`, and now swb does
  too. Fixed, with a test.
- Next: step 6, `fetch()` bodies that arrive from the network in parts.

## 2026-12-18: M22 step 5.2, writable streams, transforms, pipes

- `WritableStream` with its writer and controller, `TransformStream` with
  its controller, `pipeTo` and `pipeThrough`, and `TextDecoderStream` and
  `TextEncoderStream`, in pages and dedicated workers (ADR 0058 section 8
  item 2). As in step 5.1, the algorithms are natives with the
  standard's names. A pipe reads with a `ReadRequest::Pipe`, and its
  state is an internal object that the reader's request, the promise
  reactions and the signal hold.
- The standard leaves the order of the pipe's jobs open, and pages can
  see it. 19 probe cases fix Chromium 148's order: a write one job after
  each read, the source's state through the reader's `closed`, the
  destination's state through the writer's `closed` and `ready`, and the
  job counts of the shutdowns, of the actions and of a signal's abort,
  which Chromium runs in a microtask. Chromium 148 has no `cancel` of a
  transformer and uses the older abort and cancel algorithms of the
  sides; swb does the same. A page's `start` that returns a promise now
  starts a stream one job later, not three (also readable streams).
- `just wpt`: 4,394 tests pass (3,094 before). The search dialog of
  videojs.org, whose module extends `TransformStream`, now opens as in
  Chromium. Eight new hostile cases: endless writes and enqueues reach
  the heap limit, a transform piped into itself reaches the time limit,
  and 10,000 chained pipes (through `pipeThrough` or through their
  signals) do not nest.
- The review found a pipe that settled before its action: a shutdown that
  began while a chunk waited for its write, with a destination that was
  no longer writable, made `pipeTo` reject before the source's `cancel`
  ended. Fixed, with a test.
- Next: step 5.3, `body`, `new Response(stream)` and `Blob.stream()`.

## 2026-12-18: M22 step 5.1, `ReadableStream`

- `ReadableStream` with its default reader and controller, `tee`, async
  iteration and the queuing strategies, in pages and dedicated workers
  (ADR 0058 section 8 item 1). The classes are natives in
  `crates/web/src/streams/` with the standard's names. A read is a
  `ReadRequest` (`Promise`, `Iterate`, `Tee`), so tees and the iterator
  read without promises that a page could see.
- The generator has `async_iterable` and callbacks that return promises;
  promise-typed attribute getters reject instead of throwing (also
  `Animation.ready` and `FontFaceSet.ready`). The engine has
  `upon_settlement`, a promise reaction without a lookup of `then`.
- Chromium's order of settlements holds in 10 probe cases with 6 listed
  departures. `just wpt`: 3,094 tests pass (2,480 before). Nested tees
  past a depth of 32 defer their steps: 10,000 nested tees run on a
  4 MiB stack. The JS fixtures, the interaction tests of YouTube, Ars
  Technica and BBC, and the cost of a runtime do not change, so the names
  are on.
- The GC stress test found a read whose promise lost its root once it left
  the reader's list. The review found a queue that counted in the heap
  only at a sweep (`for (;;) c.enqueue(1)` grew it past the heap limit),
  and a `next()` after a `close()` with a waiting second `next()` that
  ended the page's async function with an internal error. Web IDL and the
  Streams Standard do not fit together there (Chromium hangs); swb ends
  the iteration. All fixed, with tests.
- Next: step 5.2, `WritableStream`, `TransformStream`, the pipes and the
  text streams.

## 2026-12-18: M22 step 4, `isSecureContext` and `crypto.subtle`

- `isSecureContext` is a flag of the realm: from the URLs of the document
  and its ancestors, and for a worker from its owner. On an insecure
  origin `crypto.subtle`, `crypto.randomUUID` and the clipboard are
  absent, as in Chromium (14 kinds of document and worker at three
  origins).
- `crypto.subtle` has what the targets use: `digest`, `importKey` (`raw`)
  for HMAC and AES, HMAC `sign` and `verify`, AES-CTR, AES-CBC and AES-GCM
  `encrypt` and `decrypt`. GCM and CTR are built on the `aes` and `ghash`
  crates, because Chromium takes GCM IVs of any length and a CTR counter
  of any width (ADR 0059).
- Chromium settles the promises of `crypto.subtle` before the call
  returns, also for 64 MiB, not in a later task as the specification
  says. swb does the same.
- The challenge of git.kernel.org takes 1.9 s on average at difficulty 5
  (447 kH/s per worker); with SHA-256 in JavaScript it took 105 s. A test
  runs the whole flow (challenge, answer, cookie, list) in virtual time.
- `just wpt crypto`: 1,572 of 3,022 tests pass (0 before; Chromium
  1,606). Ars Technica's AWS WAF script now uses `importKey` and
  `encrypt` of AES-GCM instead of its own AES in JavaScript.
- The review found no defect. Open questions and small items went to the
  backlog.
- The implementer's full check ran in a worktree without the local JS
  fixtures: 44 test files skip their fixture tests there. The check in
  main ran them and found one failure: the test of step 3.4 expected the
  challenge page to hash for more than 10 ms of page time. Now it checks
  the end: both workers hash, the page sends its answer after 6 ms of page
  time (205,090 hashes), and two runs are equal.
- Next: step 5.1, `ReadableStream`.

## 2026-12-18: M22 step 3.6, module workers and nested workers

- `new Worker(url, {type: 'module'})` works for http(s), Blob and `data:`
  URLs: static imports, top-level `await`, `import.meta`, redirects, the
  credentials of the constructor, CORS for other origins. The first
  messages wait until the evaluation returns, as in Chromium.
- `import()` works in classic and module workers, with the base URL of the
  script that calls it.
- A worker can make workers, 16 levels deep; the end of the parent ends
  its children. The stand-in of M12 is gone: all workers of the probe
  files run.
- The review found that Blob and `data:` modules ran with any MIME type
  (Chromium refuses them), and that each refused `Worker` held 2.6 KiB that
  no limit counted: 128 workers that each make 3,000 used 1.4 GiB. A page
  has at most 32,768 `Worker` objects now. (A charge of 4 KiB in the heap
  of each did not do: a worker of many has a small share of the heaps, and
  2,000 `new Worker` calls ended it.)
- Next: step 4, `isSecureContext` and `crypto.subtle`.

## 2026-12-17: M22 step 3.5, the network in workers

- Workers use the network: `importScripts`, `fetch()`, asynchronous and
  synchronous `XMLHttpRequest`, also with Blob and `data:` URLs. The
  requests go from the worker's thread to the loader, not through the
  page. All workers of a page share 4 of the 8 threads and take turns.
- A synchronous call blocks the thread of the worker alone; `terminate()`
  and the end of the page end it at once.
- In virtual time all answers come together in a fixed order, and a task
  that runs goes on for 20 ms of page time before the workers wait.
- Found: `terminate()` of many workers started their waiting requests one
  after the other; the URLs of scripts were not counted in any limit.
- The review found that a worker could read the errors of a script of
  another origin after it had imported 65,536 other scripts: the check
  looked for the script's URL in a table that was full. The place of an
  error now has the number of its script, also for code from `eval` and
  `Function`. It also found copies of Blobs that no limit counted, and
  timers of the page that ran up to 15 ms of page time late beside a
  worker that waits for the network. All fixed.
- Tests that depended on the load of the machine (the owner's remark): the
  tests that compare values with Chromium ran with the browser's limit of
  5 s for a task, and some sites need 3 to 4 s in the test profile. They
  have 60 s now (`AgentLimits::for_tests`), and the stress tests of the
  collector 120 s. The retries of the game tests are gone.
  `script_location.rs` failed for another reason: it counted requests
  that the next navigation may cancel before a thread takes them. It now
  has a part with exact numbers for each rule. The rows of the animation
  tests run in virtual time.
- Next: step 3.6, module workers, `import()` in workers, nested workers.

## 2026-12-17: M22 step 3.4, workers in virtual time

- Tests and `--virtual-time` run the workers of a page for real: one at a
  time with the page, in the order of the page time. The page gives turns
  to its workers before each task, each jump of the clock and each wait
  for the network. A hook at the time check of the interpreter stops a
  worker in the middle of a task. So the order of what the page and its
  workers do is the same in each run. (Corrected 2026-12-17: this entry
  said "the same result on any machine". The limits of time of scripts
  stay in real time, so a busy machine can still change a result.)
- Departures from ADR 0057 section 10: a worker that waits for a thread
  does not hold the clock; a terminated worker ends in its turn; the
  answers of the network come to the workers together, in their order.
- The stand-in of M12 is gone, except for a `Worker` in a worker (step
  3.6).
- Found: one more word in the `Vm` struct made a loop of calls 9 % slower.
  The deadline and the hook are in a box now.
- The review found no deadlock. It found two rules of the turns that no
  test checked (a message to another worker ends the turn of its sender; a
  worker of the queue starts when the thread is free) and two tests that
  failed with eight copies at once: one gave a worker 50 ms of real time to
  start, one has a limit of 5 s in the probe case. All four are fixed; 24
  runs, eight at a time, pass.
- Next: step 3.5, `importScripts` and the network in workers; then step
  3.6, module workers and nested workers.

## 2026-12-17: M22 step 3.3, the thread of a dedicated worker

- `new Worker(url)` runs a classic script on its own thread in real time
  (the GUI). The page and the worker talk through a pair of ports of the
  hub, whose objects are the `Worker` and the worker's global. An uncaught
  error is an entry of the same queue, so it keeps its place among the
  messages.
- One flag ends a worker: the termination handle of its runtime has a
  state that nothing clears. The page never waits for a worker's thread.
- Limits for all workers of a page together: 128 threads, 1,024 that
  wait, 512 MiB of heap, 256 MiB of messages, one document's timers, 4
  requests.
- Measured in Chromium (`workers-thread.json`): a same-origin script of
  type text/plain or text/html runs as a worker, the charset of its type
  counts, `postMessage()` still detaches after the end of the worker, and
  each message is a task of its own.
- Found: a loop of `reportError()` with a getter that does not end never
  ended, also on a page. Fixed.
- The review found that the scripts of many workers of one large Blob were
  counted nowhere (130 MiB for each worker), that `atob()` in a loop
  delayed `terminate()` by 13 s, and that the worker of a `data:` URL could
  revoke the page's Blob URLs. All fixed. While fixing: Blob URLs that a
  worker of a Blob made had the origin `null`.
- Next: step 3.4, virtual time.

## 2026-12-16: M22 step 3.2, the state that threads share

- Several threads can now use the port hub, the Blob URL store, the
  budgets and the console buffer (ADR 0057 section 5). `PortMail`,
  `ClockSeed`, `WorkerShared` and `LoaderHandle` are what the thread of a
  worker gets. No such thread exists yet, and pages see no change.
- Ports on their way from one runtime to another are in a set of the hub,
  so that the sweep of another thread cannot take them. A record that is
  dropped on its way closes its ports.
- Tests with several threads post, transfer, close and sweep at the same
  time; two runtimes on two threads talk through a port.
- Learned: the flag that stops the loader does not wake a thread that
  waits for a request. The loader takes the only sender away when it goes.
- Next: step 3.3, the thread of a worker.

## 2026-12-16: M22 step 3.1, the worker global

- The binding generator reads `[Exposed]`, `[SecureContext]` and
  `[Global]` completely. One list of classes serves windows and workers;
  the traits of a realm decide which names and members it has.
- `ScriptRuntime::for_worker` makes a runtime whose global is a
  `DedicatedWorkerGlobalScope`. It uses the binding state of a page over a
  host with an empty document. Nothing starts a worker yet, and pages see
  no change.
- 12 probe cases compare the global with Chromium 148. What swb has is
  equal in names, flags and messages; what it lacks is in lists in the
  test.
- Next: step 3.2, the state that threads share.

## 2026-12-16: M22 step 2, the ADRs for workers and streams

- ADR 0057 (dedicated workers): a thread and a runtime per worker; the
  same binding state as a page with a host that has an empty document;
  the port hub, the Blob URLs and the budgets behind locks; no time limit
  for workers, limits for their number and memory. In tests (virtual time)
  the page and its workers run one at a time in the order of page time, so
  that results do not depend on the threads.
- ADR 0058 (streams and bodies): the classes in Rust after the standard;
  stream objects only when a page asks for `body`; `fetch()` resolves at
  the head of a response, and back pressure starts when the page reads the
  stream, because many pages never read a body.
- Measured for them: a script runtime costs 1 ms and 0.8 MiB, 120 threads
  with one each are ready in 15 ms; Chromium's answers for bodies
  (`streams-bodies.json`).
- The review of the two ADRs found errors that the code would have shown
  late: a body whose `Response` is collected while `text()` waits, ports
  that another thread's sweep removes during a delivery, a lock held at a
  time check that blocks, limits per worker that multiply by 128.
- The step for workers has five features now instead of three.
- Next: M22 step 3.1, the worker global.

## 2026-12-16: M22 step 1, the survey

- The challenge page of git.kernel.org and its list of repositories are
  local fixtures. swb shows the challenge page as Chromium does and waits
  for ever, because its `Worker` is a stand-in. Results: roadmap, "M22 step
  1".
- Anubis's SHA-256 in JavaScript runs at 5 kH/s per thread in swb: 105 s on
  average. The goal of 30 s needs `crypto.subtle.digest`; the rest of the
  worker's loop costs 1.3 µs per hash.
- Traces in Chromium show what the targets really call, which is less than
  the text search of the plan found: workers on GitHub and OpenStreetMap,
  AES-GCM on Ars Technica, feature tests of streams elsewhere. No page
  calls RSA, byte streams or `CompressionStream`.
- Learned: the text search of the plan missed the AES-GCM calls in the
  obfuscated script of Ars Technica. A `crypto.subtle` without AES-GCM
  would break that script, which works today without `crypto.subtle`. To
  find what pages call, trace them.
- The site refuses headless Chromium (status 403). The fixtures come from
  swb's own recorder and from plain requests.
- New tool: `just wpt` runs a subset of the web platform tests in 2 s.
  437 tests pass in swb today, 4,607 in Chromium.
- The owner added AES-GCM to the works list of M22.
- Next: step 2 (ADR 0057 workers, ADR 0058 streams and bodies).

## 2026-12-16: M22 planned (workers, `crypto.subtle`, streams), M23 WebGL2

- The owner chose the next two milestones. M22 is dedicated workers,
  `crypto.subtle` as far as the pages in the tests use it, and streams;
  its target page is git.kernel.org behind its Anubis challenge (target
  15). M23 is WebGL2 with swb's own layer and its own shader checker, on
  the system's OpenGL ES driver. The owner confirmed the works list of
  M22 (roadmap, "M22 plan").
- Learned from reading the challenge and the fixtures (swb did not run
  on them): Anubis needs only workers, and `digest` for speed; its
  worker runs one long task when it hashes in JavaScript, so workers
  need their own time limits. hls.js takes `crypto.subtle` as soon as it
  exists, so `digest` alone would break its encrypted streams. YouTube's
  player takes another path once `ReadableStream` exists, and only the
  owner's try covers its playback.
- No code changed. Next: M22 step 1, the survey.

## 2026-12-16: M21 done, target 14 accepted

- The owner tried fullscreen during playback on the live page after step
  1: everything works. M21 and target 14 (the YouTube watch page) are
  done.
- The exit test `m21_exit.rs` holds the verdicts of the 4 works items,
  the map of the tests of the cause, and two guards. The hostile set
  passes with the media build (one media case failed once after the
  20-minute run of the whole set and passed 13 of 13 alone; recorded
  under "Load-sensitive tests").
- The maintenance of M21 is small: the maintenance of M20 ran the day
  before, and only the 20 lines of step 1 changed since. One parameter
  got a clearer name.
- Next: the owner picks the next target or milestone; no milestone after
  M21 is planned.

## 2026-12-16: M21 step 1, the root as the fullscreen element

- M21 is only the fix of fullscreen during playback (owner decision).
- The cause: YouTube's player requests fullscreen for the root element.
  swb treated the root like any top-layer element (`position: absolute`,
  `overflow: hidden`), so the root had no width and the page was empty.
  Chromium keeps the root's box and draws no backdrop for it.
- The local fixture showed the failure headless, so the live page was
  not needed. The fix is about 20 lines in the cascade and the
  user-agent sheet, with a probe case, a style test and a fixture test.
- Learned: the first value that differs along the chain of computed
  styles (here at the root) finds an empty page faster than the paint
  code. A probe case without a new user activation tests the activation
  rule, not the case that it names: the review's nested cases failed
  their second request for that reason.
- Next: the full check, the commit, the owner's try of fullscreen on the
  live page.

## 2026-12-16: M20 done

- The owner tried the live YouTube watch page in the GUI (media build)
  and accepted M20: every action of the works list works. Works item 6
  is met; target 14 stays in progress for M21.
- The video also played, which no M20 step worked on; it probably rests
  on the media and MSE code of M14 and M15 (not examined). Fullscreen
  during playback shows an empty page.
- Next: the owner decides the scope of M21 (playback).

## 2026-12-15: M20 maintenance

- Two read-only reviews (source; tests, tools and docs) and one
  implementer. Two long files are split (the bytecode module, the style
  invalidation index); the compile options, the code finish of scripts
  and stubs, the `fixture.json` readers (Rust and Python) and the
  rotating-box test pages each have one form now. `architecture.md`,
  `testing.md` and ADR 0044 describe the M20 code; closed backlog items
  are gone.
- No behaviour change: the snapshot equals the one before (412 files),
  and the YouTube, exit, animation and hostile tests pass.
- Learned: a rename with `sed` and no word boundary also renamed
  `_riff_chunk` to `_riffpng_chunk`; the main-tree diff read found it.
  One review item would have dropped the ADR 0044 departure "no
  `element.animate()`, no playback events" because CSS animation events
  exist; `element.animate()` and the `Animation` events are still
  missing, so the text was restated, not dropped.
- Next: the owner tries the live page in the GUI (works item 6).

## 2026-12-15: M20 step 8, the exit test

- The runs at 461a4335: every other target keeps its scores with
  JavaScript on and off; the YouTube page has pixels 0.9951 without
  JavaScript and 0.9406 with it; the heap peaks at 439 MiB of 512 MiB;
  the hostile set passes (744 of 778, the known failure, 33 media cases
  skipped).
- `m20_exit.rs` maps each works item to its tests, probe cases, tool
  runs and hostile cases, with guards that fail when the repository
  drifts from the map. Items 1 to 5 and 7 are met (four with listed
  departures); item 6 is partly met: the live page in the GUI waits for
  the owner's try.
- The review found two verdicts that claimed more than their tests: no
  test checked the consent dialog, and item 6 counted the replay as the
  live page. The YouTube test now compares the dialog's state with
  Chromium's at the load and after "Reject all".
- A hostile case that failed under load had a settle of 1.5 s for a 1.6
  s run; it now has 3 s.
- Learned: a tolerance on an element count can hide a whole dialog; a
  verdict needs one named check for each part of its item.
- Next: the maintenance of M20, then the owner's try of the live page.

## 2026-12-15: M20 step 7c, no frames for rotations out of view

- The comments spinner of the YouTube page below the fold asked for 59
  frames a second that changed no pixel (a quarter of a core). Two gaps
  in the visibility rule of ADR 0044: an absolutely positioned owner got
  no clip, and a `transform` animation without a clipping ancestor
  counted as visible.
- The clip search follows the containing blocks, and an animation of
  rotations only is bounded by the disc around its transform origin
  (ADR 0044 section 22). The idle page: 1.8 frames a second and 3.8 % of
  a core (Chromium 1.8 %).
- The review found missed frames with nested rotations: the first
  version folded the inner owner's boxes into the outer owner, but the
  inner owner turns too and reaches farther. The outer disc now holds
  the inner disc. Elements without a box no longer count as clips.
- Learned: a bound that holds for one moving box must hold for the
  boxes that move inside it too; the oracle case with one inner bar
  showed it at once.
- Next: step 8, the exit test.

## 2026-12-15: M20 step 7b, attribute keys for style invalidation

- One `:has()` rule of the YouTube page with only attribute selectors
  made almost every DOM insertion restyle about 3,400 elements: 99 % of
  the restyle work in the GUI session. A compound without an ID, a class
  or a type now has the key of its first attribute (ADR 0042
  amendment).
- YouTube session: elements restyled 544,000 to 9,600, style 4.8 s to
  0.41 s, 4.4 to 6.6 frames a second, a click to its frame 1.6 s to 0.07
  to 0.65 s, CPU during the trace 47 % to 34 %. Layout is now the largest
  cost. GitHub's clicks: style 245 ms to 158 ms.
- The review's request for a wider test series found an older bug: an
  element removed, changed and inserted again in one task, or moved out
  of a removed subtree, left stale styles on its old neighbours. Fixed.
- Learned: a random oracle can reach a path and still miss its bug when
  other rules of the page restyle the same elements. A mutation check
  showed the gap; a unit test with one rule per case catches it.
- Next: step 7c.

## 2026-12-15: M20 step 7a, the YouTube page in the GUI

- A trace (`youtube-session`) plays the consent click, scrolls to the
  comments and back, the description and a hover into the GUI on a
  private Xvfb; a probe records the same sequence in Chromium. Every
  state works in the window.
- swb is slow on this page: 4.4 to 4.7 frames a second (Chromium 60), a
  click takes 1.6 s to its frame. Drawing is cheap (7 ms); the time is
  in the page's scripts and the style and layout runs that they force.
- Fixed: elements that read query containers made every restyle after
  a DOM change a full one (256 in the session); now none.
- The owner chose two of the five larger causes for M20: attribute keys
  for `:has()` invalidation (7b) and the frames of off-screen infinite
  animations (7c). Incremental layout, the interpreter and the
  collector, and scroll by moving pixels go to the backlog.
- Learned: the fixture fixes the window size. The page sends its
  viewport size in a request body; at another height the replay has no
  entry, the comments never load, and their spinner runs for ever. A GUI
  run must use the viewport of the capture.
- Next: step 7b.

## 2026-12-14: M20 step 6c, `document.all`

- The owner chose step 6c. swb-js has the `[[IsHTMLDDA]]` slot of
  Annex B.3.6: such an object is false in a truth test, `typeof` gives
  `"undefined"`, it is loosely equal to `null` and `undefined`, and it
  can be called. swb-web has `HTMLAllCollection` and `document.all`.
- The YouTube share dialog's header shows now, and the interaction test
  lost its "share open" departure. test262: the 35 `IsHTMLDDA` tests
  pass. 317 probe queries match Chromium 148 except two listed
  departures.
- The slot is one bit of the host slot's tag, and a sticky flag of the
  heap keeps the check out of the interpreter's truth test until the
  first such object exists. `jsbench` does not change; on a page that
  read `document.all`, a loop of only truth tests of objects is 15 %
  slower.
- Learned: a benchmark row can move 5 to 12 % in every run with equal
  instruction counts under callgrind. The cause was the code layout of
  the relinked binary: a build that ignored the new flag showed the
  same rows. Compare instruction counts before blaming a change.
- Next: step 7, the page in the GUI.

## 2026-12-11: M20 step 6b, the interactions of the YouTube page

- The "..." menu, the share dialog, the search suggestions, the guide
  drawer and the hover preview open and close as in Chromium: a test
  compares 15 records of boxes, counts, focus and requests with
  Chromium's within 0.05 px.
- Two departures: the share dialog's header stays hidden because swb
  has no `document.all` (step 6c, proposed), and the automation's click
  scrolls further than Playwright's.
- Fixed: an inline-level `<button>` has the baseline of an inline-block
  (its last line, or the bottom of a last child that clips).
- The heap peaks at 439 MiB through the interactions and 10 minutes
  without input, under the 460.8 MiB mark.
- Learned: a missing global can change values far from where it is
  read. The page's sanitizer compares with `document.all`, which is
  `undefined` in swb, so every binding that went `undefined` turned into
  a placeholder string. An init script that defines the global was the
  quickest test of the cause.
- Next: the owner decides on step 6c (`document.all`) before step 7
  (the GUI).

## 2026-12-11: M20 step 6a, the `POST` match of the replay, the comments

- swb's replay hashes a `POST` body without the members that
  `request_body_ignore` names, as the capture tool does: one rule in
  `docs/testing.md`, a Rust and a Python implementation, 37 shared
  vectors. The YouTube `next` requests now find their entries.
- Two members of those bodies came from interfaces that swb lacked:
  `navigator.connection` and `navigator.deviceMemory` are new. The
  comments now load at the load, as in Chromium: `compare --js
  youtube-watch` geometry 0.4982 to 0.9843. A test follows the comments
  through the capture steps against Chromium's boxes.
- The script heap with the comments: 390 MiB at the level, 417 MiB
  sampled peak, under the 90 % mark (460.8 MiB) of the 512 MiB limit.
- Learned: to write a float as Python does, the shortest digits are not
  enough. Python takes the nearest text of that length, half to even,
  but only if it reads back as the same number, which can fail at a
  power of two. Each of the two rules missed about 2 % of a test set.
- Next: step 6b, the other interactions against Chromium (menus, share
  dialog, search suggestions, guide menu, hover preview).

## 2026-12-11: M20 step 5, white space in flex and grid, line clamp

- A text node of only white space is no longer a flex or grid item.
  `-webkit-line-clamp` on a vertical `-webkit-box` clamps, and
  `text-overflow: ellipsis` works (ADR 0046). 77 and 158 probe cases
  against Chromium 148.
- The YouTube description and related titles now match Chromium's boxes:
  `compare --js youtube-watch` geometry 0.2241 to 0.4982, pixels 0.9182
  to 0.9405. The rest is the comments (step 6), the player (M21) and the
  title font's width (backlog). No other score dropped.
- Learned: the "…" hides paint only. Chromium keeps the boxes and
  client rects of everything after it, and the blocks after a clamped
  line stack in normal flow; the first version removed the boxes and
  stacked the blocks at one y. Whether the clamp shortens the box
  depends on whether any content follows line N.
- Next: step 6, the page's states against Chromium's, the `POST` match
  of `youtubei/v1/next` in swb's replay, and the hover preview.

## 2026-12-10: M20 step 4b, animated images

- ADR 0056: animated GIF, WebP and APNG play, with the decoders of the
  `image` crate (no new dependency). One animation per URL; the page time
  drives it, so headless screenshots show the frame of the virtual time.
  The GUI wakes only at frame changes of images in view.
- Chromium's rules measured with the new probe query `watch`: delays of
  10 ms or less last 100 ms, a GIF loop count `n` plays `n + 1` times,
  all users of a URL run in step. 236 frames of 94 files and the YouTube
  preview match Chromium; 8 files are pinned decoder departures.
- The YouTube preview takes 1.2 % of a core in the GUI. The scores do not
  change (the preview loads on hover, step 6).
- Learned: the catch-up of a large animation needs a bound per play (a
  frame can be one play of decoding away), not only per call; without it
  a headless screenshot showed a wrong frame. An Xvfb run needs
  `env -u WAYLAND_DISPLAY`: with only `DISPLAY=:77` swb opened windows on
  the owner's desktop.
- Next: step 5, whitespace-only text in flex containers and
  `-webkit-line-clamp`.

## 2026-12-10: M20 step 4a, AVIF images

- ADR 0055: AVIF images decode with `re_rav1d` (a Rust port of dav1d,
  BSD-2-Clause, no C) behind swb's own HEIF parser. The other options
  were AGPL or MPL licensed, C libraries, or had only an `unsafe` API.
- 47 test files match Chromium's pixels within 3 levels; the 40 YouTube
  thumbnails within 1. `compare --js youtube-watch`: pixels 0.8433 to
  0.9182.
- Learned: the AV1 decode of detailed content is slow without `asm`
  (24.7 s for an 8192 x 8192 image on the page thread). AVIF now has a
  cap of 4096 x 4096 (at most 3.7 s); a decode off the page thread for
  all formats is in the backlog. The decoder decodes every hidden frame
  of an item, so swb refuses items with more than one frame.
- Next: step 4b, animated WebP and GIF.

## 2026-12-10: M20 step 3b, function bodies compile at their first call

- ADR 0054: a script's compile keeps the full parse and scope analysis;
  most functions get a stub and compile at their first call, after a
  second parse of their text with the captures of the stub.
- The compiled stubs give the same code as the compile at once on all
  211,780 stubs of the JS fixtures. test262 and the scores do not change.
- The YouTube page: compiled code 37.9 MiB instead of 79.5 MiB, live
  data 216 MiB instead of 263 MiB, load 1.35 s instead of 1.54 s.
- Learned: the counted heap fell less (316 to 320 MiB), because the
  object arena keeps about 100 MiB of free slots after the app's render
  burst. That is collection scheduling (backlog).
- Next: step 4, AVIF images.

## 2026-12-10: M20 step 3a, one key index per key list, a larger heap

- The key index of the engine's shapes belongs to the key list: the
  shapes of a prefix chain share one index. The YouTube page saves 14.9
  MiB.
- The heap limit is 512 MiB per runtime and 1 GiB per page (ADR 0028
  amendment). YouTube's runtime now stays alive: its heap levels at 331
  MiB, and the console has no error or warning. `compare --js`: geometry
  0.2241, pixels 0.8433.
- Hostile cases that fill the heap need up to 1.83 times the memory and
  stay within their limits; two cases and three tests sized for the old
  limit changed.
- Learned: the census reports KiB; the notes' "MiB" were KiB / 1000 and
  were recalculated for the docs.
- Next: step 3b, function bodies compile at their first call (ADR 0054).

## 2026-12-10: M20 step 2, `CDATASection`

- swb has the `CDATASection` interface and `createCDATASection()` (which
  throws in HTML documents, as in Chromium). YouTube's app now starts
  without a stand-in.
- With the heap limit raised for the test, the page runs 60 s and the
  ten input groups without a console error that Chromium does not have.
  The `RangeError` of step 1 was a 4 KiB buffer refused at the heap
  limit.
- Learned: the first view's other differences are layout (whitespace
  text in flex containers with `white-space: pre`, `-webkit-line-clamp`),
  the AVIF thumbnails and the replay of the `next` requests.
- Next: step 3a, one key index per key list and the larger heap limit.

## 2026-12-10: M20 plan and step 1, the YouTube page's fixtures and heap

- The owner started M20 (target 14, the YouTube watch page without
  playback). In swb the page's ShadyDOM polyfill throws at the missing
  `CDATASection`; with a stand-in, YouTube's app renders, and about 5 s
  later its script runtime passes the heap limit of 256 MiB.
- Step 1a (implementer; nothing in swb changed): the fixtures (JS off,
  committed, the public IP address replaced; JS on, local, 26 MB), the
  capture's steps, and Chromium's facts. Tool changes: allowed `POST`
  requests in a capture, and `request_body_ignore` for request bodies
  with a time stamp.
- Step 1b (diagnosis): no loop. The app's live script data levels off at
  about 250 MiB in swb against 92 MiB in Chromium; 73 MiB of it is
  compiled code, and three quarters of that belongs to functions that
  never run.
- The owner confirmed the works list (no Lottie animations, no chips:
  the page shows neither to a visitor who is not signed in) and chose the
  full heap fix: compilation at the first call, one key index per key
  list, a limit of 512 MiB per runtime.
- Learned: `performance.memory` without precise memory info rounds, so
  the survey's 20 MB was 100 to 120 MB. A page's HTML can hold the
  capturing machine's IP address: check every fixture before a commit.
- Next: step 2, `CDATASection` and the other gaps.

## 2026-12-09: target 13 accepted; end of M19

- The owner played the strategy game in the GUI and accepted target 13.
  M19 is done.
- Next: the owner picks the next step; the plan of 2026-12-04 has M20,
  the YouTube watch page without playback.

## 2026-12-09: M19 maintenance

- Two read-only reviews (source; tests, tools and docs) and one
  implementer. Three files over 1,500 lines are split (raster, the Canvas
  2D binding, the GUI); the two game tests share their probe code; four
  engine tests share one case site; dead code and duplicated helpers are
  gone.
- No behaviour change: the snapshot equals the one before (402 files),
  and the game, canvas, gradient and hostile tests pass.
- Learned: the stop fixup of the two gradients looks the same but is not
  (the radial one tracks hints); only the spreading is shared.
- Next: the owner plays the game in the GUI.

## 2026-12-09: M19 step 6, the exit test

- The tool runs (release build): no target lost a score. The racing
  game's JS-on pixels rose from 0.51 to 0.99 (step 4a's virtual time). The
  hostile set passes (736 cases; one known failure). The 35 game cases
  pass in 110 s.
- `crates/engine/tests/m19_exit.rs` maps each of the 8 works items to its
  tests and runs, with 8 guards. Items 1 to 6 and 8 are met with listed
  departures; item 7 is met by the GUI runs of steps 5 and 5b.
- Learned: a map's numbers need a source in the repository or in the
  run's files; the review found one claim that only a log outside the run
  directory showed.
- Next: the M19 maintenance, then the owner plays the game in the GUI.

## 2026-12-09: M19 step 5b, a cache of filter results

- The raster keeps the result of a filter group (the blur of a box
  shadow) and reuses it while the layer's pixels and the steps are the
  same. The key includes a hash of the pixels, so the output is the same
  byte for byte. Limits: 48 MiB and 128 entries.
- The composite of layers is an integer blend, equal to tiny-skia's for
  every input (exhaustive test).
- The game in play: 15.5 → 28.8 frames a second; the title 10.1 → 17.9.
  Snapshots and `compare` scores unchanged. About 6 ms of shadow work
  per frame is left (the fill of the shapes, the layers).
- Learned: the review found hash constants that came from a published
  hash without a credit; they are now numbers derived for swb. Check the
  provenance of "magic" constants in reviews.
- Next: step 6, the exit test.

## 2026-12-09: M19 step 5, the strategy game in the GUI

- The middle and right mouse buttons reach the page; F5 and Ctrl+R give
  the page `keydown` first; a cursor set by a script shows at once.
- On a private Xvfb the game plays: selection, orders, building, training,
  control groups, the menu, the middle-button pan, the screen edge.
- The first frame after a map change takes 4.1 s in the default window
  (4.4 s at scale 2), under the 5 s limit.
- Play runs at 15 frames a second. Learned: the script is not the cost;
  41 of the 55 ms of raster per frame are box shadows painted again in
  every frame. The owner added a shadow cache to M19 (step 5b).
- Next: step 5b, the shadow cache.

## 2026-12-09: M19 step 4b, the strategy game's costs and the budget

- The animation frame callbacks no longer count against the 30 s budget
  of long tasks (up to 5 s per frame): the game's terrain phase (66 s of
  slow frames) runs through, and the game plays after it.
- A fast path of `drawImage` (scaled, not rotated): the play frame went
  from 33 ms to 8 ms. The terrain chunk is 97 % interpreter; the bindings
  cost under 1 %.
- The review found that all callbacks of one frame were exempt: 1,000
  callbacks of 4.9 s in one frame would have run for 80 minutes. The fix
  round bounds the exempt time per frame.
- The first frame after a map change passes the 5 s task limit from 1600
  × 900. The owner kept the limit and plays in the default window.
- Learned: a budget that refills when a frame renders does not work in
  swb, which renders between any two tasks.
- Next: step 5, the game in the GUI.

## 2026-12-09: M19 step 4a, the strategy game's states in swb

- Step 4 is split: 4a (states, focus, keys, virtual time) and 4b (costs,
  the long-task budget, the first frame after a map change).
- `rts_game.rs` runs the 35 game cases: all 223 states equal Chromium's,
  `focus` included; the canvases differ within listed rules.
- The HTML focus fixup rule, timed as measured in Chromium (after a
  layout; a task of its own after a script read of the layout). F1 to
  F12, Pause, Insert and the lock keys reach the page.
- Virtual time moves inside a task with the work of the scripts (5 ns per
  interpreter step, ADR 0028 section 7): `compare --js
  super-on-and-off-road` pixels 0.5143 to 0.986, `senko-rts` geometry
  0.72 to 1.0.
- The review found one hostile case that the new clock changed (an
  endless animation frame callback needs a longer settle to reach the
  third termination).
- Learned: a step of 20 ns made the racing game's loading end after the
  comparison's settle time; the step needs a check against both games.
- Next: step 4b. The 30 s long-task budget stops the game's scripts in
  the GUI during the terrain phase (about 24 s of chunks on the title,
  24 s more after "Begin expedition").

## 2026-12-09: M19 step 3, the strategy game's interface

- CSS `radial-gradient()` and `repeating-radial-gradient()` paint (3a):
  the overlays darken the map as in Chromium. A gradient with one stop is
  valid now.
- `ch` and `ex` come from the element's first available font (3b, ADR
  0053): the cascade reads a table of measures, and the engine measures
  the fonts that styles used and restyles. A web font that loads late now
  restyles too (before, only the layout ran again). The shadow of a
  translucent box keeps its blur (a clip group's bounds missed the blur).
- `compare senko-rts` (JavaScript off): geometry 0.9827 to 1.0000, pixels
  0.9655 to 0.9997.
- The review found that the second style pass started CSS transitions
  from the 0.5 em stand-in at load; it is no style change event now.
- Learned: Chromium's CSS gradients use the same dither as its canvas
  gradients (180 of 180 points).
- Next: step 4, the game in swb (virtual time inside a task, real input).

## 2026-12-08: M19 step 2, Canvas 2D strokes

- swb's own stroker (ADR 0052): convex polygons filled once as a
  non-zero union, Chromium's hairlines for device widths up to 1, dashes,
  the miter cutoff in float32, and the line members of the API. The
  game's script now runs through its boot.
- The first session left the game's curves up to 152 levels off at edge
  pixels (the works item allows 81). The review sent it back: step 2b
  keeps the curves in the path next to their polygons and cuts them again
  for the stroke. Now all the game's curve keys but one are within 81.
- Learned: Chromium's dash ends on curves follow a polygon of 8 times a
  power of two sides per turn; `isPointInStroke` in a probe measures such
  geometry without pixels. A test bound taken from swb's own output must
  bound the number of differing pixels too, not only the largest
  difference.
- Next: step 3, the interface (`radial-gradient()`, `ch`, the shadow of
  a translucent box).

## 2026-12-08: M19 plan and step 1, fixtures and Chromium's answers

- The owner started M19 (target 13, the strategy game) and confirmed the
  works list with the speed rule of M18 (slow frames acceptable, no
  interpreter tuning).
- Step 1 (two implementer sessions, 1a and 1b; nothing in swb changed):
  the JS-off and JS-on fixtures of the page, probe files with Chromium's
  answers for strokes, CSS `radial-gradient()`, the `ch` unit, the
  interface, and 35 cases of the game's states with an init script of
  virtual frames, time, timers and random numbers.
- Learned: Chromium draws strokes up to 1 device pixel wide as hairlines
  and wider ones as the fill of their outline; swb's `ch` is 0.5 em for
  every font. With empty stubs for the stroke calls, swb's game states
  already equal Chromium's except the focus after a click that hides the
  button. A terrain chunk costs 0.65 s in swb (Chromium 25 ms, without
  JIT 330 ms): the 30 s long-task budget of a document limits the cases.
- Next: step 2, the Canvas 2D strokes (ADR 0052).

## 2026-12-08: M18 maintenance; end of M18

- The owner played the racing game in the GUI and accepted target 12.
- Maintenance: two read-only reviews (Rust source; tests, tools, docs) and
  one implementer: one base64 encoder, one hex color parser, one font face
  status type, the canvas budget named as such, shared guard helpers of
  the exit tests (M16 to M18), shared test helpers, the tool's key always
  released, outdated docs (the origin-clean rule in architecture.md, the
  test tables of testing.md, the credits of the gradient dither). No
  behaviour change (snapshot equal). The split of `canvas_2d.rs` and some
  test helpers wait in the backlog.
- Next: the owner picks the next step; the plan of 2026-12-04 has M19,
  the real-time strategy game.

## 2026-12-08: M18 step 7, the exit test

- The tools' runs: the other targets keep their M17 scores with JavaScript
  on and off; the canvas hostile cases pass; the game's slow cases pass in
  the release build.
- The exit test `m18_exit.rs` maps each works item to its tests and runs;
  no item is missed; items 1 to 6 and 8 have listed departures (curve
  edges, the GUI's 40 frames per second, glyph coverage at fractional
  positions, system fonts).
- Learned: Ars Technica's JS-on pixel score swings between two values from
  run to run (a random A/B headline); a hostile case's memory grew with
  the same code (the machine changed), so a regression check needs the old
  binary on today's machine, not only the old number.
- Next: the owner plays the game; then the M18 maintenance.

## 2026-12-08: M18 step 6, the racing game in the GUI

- The game runs in the window and can be played with the keyboard: 40
  frames per second in a race, no layout in a frame, one busy core
  (Chromium: 60 frames per second, 30 %). The interpreter is the limit.
- Fixed: `KeyboardEvent.repeat` (always false before); the page gets `blur`
  and `focus` when the window or the address bar takes the keyboard focus,
  so a key held while switching windows no longer sticks in the game.
- New: a GUI trace that starts a race and drives, `--query` for
  `gui-latency` and `animation-cpu`, a test of the game's frames in virtual
  time (paint only, crisp scaling, held keys, the window's blur).
- Next: step 7, the exit test.

## 2026-12-08: M18 step 5, the racing game in swb

- The owner came back and had steps 1 to 4 committed from the night's
  patches (011a000d to 273f75c1).
- The game's 54 probe cases run against Chromium in a new test: the game's
  state (positions, times, screens) is exact in all; the pixels differ only
  at the edges of curves (about 440 of 144,000 a frame). Five cases drive
  the game with keys through swb's own input path (new `keydown`/`keyup`
  steps).
- The common pixel difference was Chromium's gradient dither (an ordered
  8 x 8 pattern, measured); the game's light and shade layers amplified it.
  swb dithers the same way now; all gradient probe keys are exact.
- Learned: the apparent differences of the game's state were swb's 5 s task
  limit under load (the boot is one task of 3 s in release); under virtual
  time `performance.now()` stands still inside a task, so the game's
  time-sliced loading loops do not end their slices (backlog).
- Next: step 6, the game in the GUI.

## 2026-12-08: M18 step 4, text, `document.fonts`, `toDataURL`

- `fillText` with swb's text stack and the document's web fonts; `font`,
  `textAlign`, `textBaseline`; `document.fonts` (`load`, `check`, `ready`,
  ...); `toDataURL` (PNG). The game's pixel font draws byte for byte as in
  Chromium, and the game now draws its title screen with text.
- Ars Technica's WAF fingerprint also calls `stroke` and `strokeText`; they
  exist now and draw nothing (a real stroker is M19's), so the script runs
  without a console error and the temporary allowance of the Ars test is
  empty again.
- Learned: Chromium draws the fallback font until `document.fonts.load`
  resolves, and starts the web font's load when canvas text needs it;
  system fonts are hinted in Chromium.
- Next: step 5, the game in swb.

## 2026-12-08: M18 step 3, paths, `clip`, gradients

- Paths with lines, arcs, ellipses and Bézier curves, `fill` with both
  rules, an anti-aliased `clip` that every draw honours, `isPointInPath`, and
  linear, radial and conic gradients.
- Learned: Chromium's circles are polygons whose edge pixels its
  rasterizer covers unevenly (bottom rows less than top), so curves match
  only within 81 levels of alpha at edge pixels; rectangle paths and clips
  are byte-exact; gradients are dithered (within 4).
- Ars Technica's WAF script gets past `isPointInPath` and stops at text.
- Next: step 4, text, `document.fonts` and `toDataURL`.

## 2026-12-08: M18 step 2b, `drawImage`

- `drawImage` of canvases and images in its three forms, with Chromium's
  sampling: nearest, and bilinear in sixteenths (byte-exact for `low`);
  `high` is a Mitchell-Netravali filter. The composite operations of an
  image source, `globalAlpha`, a canvas drawn into itself, and the
  origin-clean flag (a tainted canvas refuses `getImageData`).
- Learned: Chromium throws InvalidStateError for a broken image but draws
  nothing for an image without `src`; a new `width` clears the taint, and
  `reset()` does not. `globalAlpha` on images rounds differently from fills
  in some cells (no formula found).
- The draws of a race frame take 5.4 ms in a release build; each draw
  spends from the work budget of the task.
- Next: step 3, paths, `clip`, gradients and `isPointInPath`.

## 2026-12-08: M18 step 2a, the core of Canvas 2D

- A new crate `swb-canvas` holds a canvas's bitmap (premultiplied 8 bit,
  copied on write after a frame took a snapshot) and its drawing state; the
  web bindings call it, and the renderer shows the bitmap as the canvas's
  replaced content. A draw damages the canvas's box only and lays nothing
  out (ADR 0051).
- `getContext('2d')`, the state and the transforms, `fillRect`,
  `clearRect`, the composite operations and the ImageData transfers, with
  Chromium's arithmetic fitted to the step 1 answers (the composite tables,
  the premultiplied round trips, the coverage of fractional rectangles). The
  CSS property `image-rendering` (nearest pixel for `pixelated` and
  `crisp-edges`).
- A `fillStyle` set and a `fillRect` cost 0.22 µs in a release build; the
  game's load (3.4 million of them) about 0.75 s.
- Next: step 2b, `drawImage`.

## 2026-12-07: M18 step 1, the racing game's fixtures and Chromium probes

- Fixtures of the game with JavaScript off and on, both committed with the
  author's attribution (owner's permission for this repository) and the
  font's license. The capture needed step groups for the server answers that
  the game asks for after its load, and a tool option that blocks every
  request other than GET, so that no record reached the game's server. The
  players' nicknames in the recorded high-score table are replaced by
  placeholders.
- 105 Canvas 2D probe cases and 49 cases of the game's states, with
  Chromium's answers (three byte-identical runs). An init script, the same
  in both browsers, makes the game's canvas a function of the frame count
  (frames on request at exact multiples of 1/60 s, a virtual
  `performance.now`, a seeded `Math.random`).
- Learned from Chromium: `fillRect` is anti-aliased but `clearRect` is not;
  the bitmap is premultiplied 8 bit (the round trip of every alpha is
  recorded); gradients are dithered (no exact equality); an unloaded web
  font draws the fallback until `document.fonts.load` resolves; setting the
  canvas `width` clears and resets everything.
- Next: M18 step 2, the Canvas 2D core (ADR 0051).

## 2026-12-07: M18 plan (the racing game)

- The game draws everything in one 480 x 300 canvas with Canvas 2D, which
  swb does not have (`getContext('2d')` is `null`), so its first script
  throws. Counted in Chromium: a race frame makes about 1,167 `fillRect`,
  1,149 `fillStyle` sets, 702 `globalAlpha` sets, 50 `drawImage` (8 of
  them full-screen layers with `lighter`, `multiply`, `screen` and
  `destination-out`) and 16 `fillText` in a pixel web font; the loading
  phase builds the sprites pixel by pixel (3.4 million `fillRect` in 9 s).
  Not used: strokes, shadows, filters, patterns, `measureText`.
- The game has switches for tests (`?demo`, `?t=N` fast-forward at boot,
  `?track=N`): with virtual time, its frames can be compared with
  Chromium's.
- Plan: 7 steps (fixtures and probes; the Canvas 2D core, ADR 0051; paths,
  clip, gradients; text and `document.fonts`; the game; the GUI; the exit
  test). The owner confirmed the works list without a frame-rate number:
  the game must be playable in the GUI; it runs silent (no Web Audio).
- Next: M18 step 1.

## 2026-12-07: M17 maintenance; end of M17

- The owner looked at the clock in the GUI ("the clock runs great") and
  accepted target 11.
- Maintenance: two read-only reviews (60 items), one implementer session.
  Duplicates merged where the copies were equal (animation element names,
  the mixed length text, the matrix product, the font features of text,
  the Bézier of the cull, layer and shape literals, the probe-row checks of
  the tests); `paint/src/raster.rs` split (layers, geometry helpers);
  clearer names; docs brought to the state after step 4. Copies that
  differ in rounding or rules stay apart and are listed.
- The tests got stricter: a stale departure row now fails
  `svg_text_dash.rs` (two rows had become equal), and `m16_exit.rs` checks
  `#[test]` as `m17_exit.rs` does.
- Behaviour unchanged: snapshot of 390 files equal, all scores equal, the
  hostile SVG and SMIL cases pass.
- Next: M18, the racing game (target 12).

## 2026-12-07: M17 step 4, the exit test and the cost of the clock's frame

- 4a (measurements): the clock in the GUI draws 60 frames per second without
  a long frame, and each frame repaints only a part of the clock. But swb
  used 8.3 to 9.3 % of a core, Chromium 6.0 to 6.4 %: works item 5 missed.
  All other targets keep their scores with JavaScript on and off; the
  hostile set passes (the known failure and one load-sensitive case).
- Cause (callgrind of the headless frame loop): 90 % of a frame was the
  region raster. It culled a path by its bounding box and then filled the
  whole path, so the month and year rings, whose boxes hold the damage but
  whose strokes pass outside it, were filled in every frame.
- 4c: a region raster skips a path whose outline touches no part of the
  region (`raster/cull.rs`, ADR 0044 section 18). The test is exact: the
  outline is cut into lines with an error bound, and a part that no line
  reaches is wholly inside or outside the fill, which one point decides.
  It is bounded for hostile paths. Raster per frame 1.0 -> 0.44 ms; GUI CPU
  5.3 to 5.8 %, below Chromium's. Review: the reach of a stroke used the
  larger column norm of the transform; under a shear a miter tip reaches up
  to √2 farther, and a part at the tip was skipped. Fixed with the largest
  singular value of the matrix, and a test.
- 4b: the exit test `crates/engine/tests/m17_exit.rs` (a module per works
  item, guards) and three tests of the clock's frames in virtual time (no
  layout, damage inside the clock, no console error). Verdicts: items 2, 3,
  5, 6 and 8 met; 1, 4 and 7 met with listed departures (ADR 0049).
- Learned: a bounding box is a poor cull for rings and arcs; the damage of
  one changed group is one box, so static content inside it is drawn again
  (damage per item would save about 1 % more; backlog).
- Next: the owner looks at the clock in the GUI; then the maintenance of
  M17.

## 2026-12-04: M17 step 3b, the breadth of SMIL and its limits

- 96 new Chromium probe cases (`tools/probes/smil-3b.json`) for what step
  1 left open. Findings that the code now follows (ADR 0049 section 4): a
  keyword switches after half of the duration for `from`-`to` (at exactly half
  it is still the first value) and at equal parts for `values`; colors
  interpolate in sRGB from the 8-bit values, not premultiplied; `none`,
  `url()`, system colors and `inherit` make a color animation have no effect;
  `additive` and `accumulate` form a sandwich ordered by the begin of the
  interval; a `by` animation without `from` is additive; an accumulated repeat
  adds the last value (also in the frozen one; transforms by component);
  `systemLanguage` and `requiredExtensions` switch an animation off, not
  `requiredFeatures`; dash lists of equal length interpolate, others switch at
  half; `d` interpolates after making commands absolute.
- Typed values (`Sampled`) replace the text of 3a, so that sums work; colors,
  lists and paths have their own modules.
- `smil.json`: 282 of 311 equal (236 before), `smil-3b.json` 91 of 96,
  `smil-clock.json` 44 of 44. Each departure has a reason in the test.
- Robustness: 11 hostile cases. A loop that sets an attribute of an animation
  element and reads a style on a 10,000-element SVG dropped the whole layout at
  each step and read all animation elements again at each seek: the attributes
  of animation elements are layout-free now, and a change reads its element
  alone. Two generic costs went to the backlog: the clock's `update()` gets
  slower with each call (also without animation elements), and a style read
  after any attribute change costs 0.33 ms on a 10,000-element SVG.
- Review: no must-fix. The underlying value of a `to` or `by` animation
  does not follow a later change of the target's attribute (backlog; the
  clock does not need it); three small items to the backlog; the reason
  of the `color-keytimes` departure now says that Chromium's rounding of
  an exact .5 is not known.
- Next: M17 step 4, the exit test (works items, the GUI CPU check), then
  the maintenance of M17.

## 2026-12-04: M17 step 3a, SMIL animation

- SMIL in inline SVG (ADR 0049): `<animate>`, `<set>` and
  `<animateTransform>` with offset times in `crates/style/src/smil/`
  (clock values, intervals in whole microseconds, the animation function,
  one timeline per `svg` element). Animated presentation properties are
  declarations above the normal author ones; an animated `transform` replaces
  the attribute's hint (author `transform` rules still win); animated geometry
  attributes (`r`, `width`, ...) are read by the SVG layout. The time control
  of `SVGSVGElement` and the interfaces of the animation elements (without
  members) exist.
- The clock moves: the 44 cases of `smil-clock.json` equal Chromium's (five
  pixels at the edges of label glyphs depart); 236 of the 311 cases of
  `smil.json` are equal, the rest is the departure list of
  `crates/engine/tests/smil.rs` for step 3b (colors, lists, `additive`,
  `accumulate`, `paced`/`spline`, syncbase, `min`/`max`, the members of
  `SVGAnimationElement`, geometry as CSS properties).
- Learned from Chromium's answers: SMIL time has a resolution of 1 µs (the
  time truncated, durations rounded): at 0.45 s a 0.3 s animation is at
  0.449999 s. An interval that ends before time 0 is dropped, also with
  `freeze`. Right after an `innerHTML` the computed style has the base
  value; new animations apply at the next frame or `setCurrentTime()`.
  Each `svg` element, nested ones too, has its own timeline.
- A frame of the clock is paint-only: the SVG dashes and paint opacities
  became paint properties, texts and animation elements are no SVG content
  hazards, a paint change of a text keeps its glyphs, and the text of an
  `<svg>` is shaped once per box tree. In the frame loop the clock draws 60
  frames per second at about 1.3 ms each; an SVG without animations draws
  none.
- Found: `getComputedStyle(...).transform` of SVG elements was `none`; it is
  now the `matrix()` (Chromium's value). swb's strokes of circles have 2 % to
  4 % more ink than Chromium's (backlog).
- Review: one must-fix. The clock's test passed only in the machine's zone
  (`Europe/Zagreb`): the page clock now carries a time zone
  (`PageClock::set_time_zone`), which each new script runtime takes, and
  the test gives swb the zone of each case; it passes with `TZ` set to
  UTC and to `America/New_York`. All its cases run in virtual time now.
  `THIRD_PARTY_NOTICES.md` names the SVG 1.1 time control methods; the
  reference box of `transform` percentages in `getComputedStyle` is a
  backlog item.
- Next: M17 step 3b.

## 2026-12-04: M17 step 2, SVG text and stroke dashes

- `<text>` in inline SVG is a shape that draws glyph outlines (ADR 0050):
  `FontContext::glyph_outline` in `text`; `svg/text.rs` in `layout` reads
  the characters (white space, `<tspan>`, position lists), the layout shapes
  them with its font context and the commands place the text chunks
  (`text-anchor`, `dominant-baseline`). New properties `text-anchor`,
  `dominant-baseline`, `vector-effect`, and the presentation attributes of the
  font and text properties. `getBBox()` and hit testing have the boxes of
  the pieces.
- Dashes were nearly right at the base (the odd list is repeated); the step
  adds `pathLength` and `vector-effect: non-scaling-stroke`. Found on the way:
  tiny-skia's stroker at its default resolution made a ring of r = 85 3 %
  thin (Chromium 0.5 %); strokes wider than a pixel are now stroked at the
  scale of the transform, but at least at a resolution of 4 (no upper
  limit: the review found that a cap of 16 made strokes in a small
  `viewBox` drawn large coarser than before). The dashes themselves stay at tiny-skia's measure: a finer
  measure moved the dash ends away from Chromium's, whose circle measure is
  0.1 % to 0.16 % short.
- Learned: Chromium's `getBBox()` of text has the font's rounded ascent plus
  descent and includes the ink overhang of the last glyph (`f`, italic `t`);
  with a scaling transform or `viewBox` it measures the font at the scaled
  size. The middle baseline is half the x-height.
- The test reads both probe files (55 and 96 cases) and lists its
  departures; the clock's labels draw, and the rest of the clock is step 3.
- Review: one must-fix (the cap of the stroke resolution, now removed, with
  a test at scales 1 to 1000); the ink floor of the test fell from 2 to 0.5
  units (one more departure: 13 px text has a row more of faint ink);
  `pathLength` is ignored on text; a translucent text is always one group;
  a slice by cluster cannot panic. The bench of the finer strokes showed no
  slowdown on OpenStreetMap, Ars Technica and Wikipedia. The text that is
  shaped again at each layout moves to step 3.
- Next: M17 step 3, SMIL.

## 2026-12-04: M17 step 1, the clock's fixtures and Chromium probes

- The owner confirmed the M17 works list without the midnight check, and
  allowed the commit of the fixtures with JavaScript on of the clock and
  the strategy game (the owner's pages) and of the racing game (with the
  attribution that its author asks for). `.gitignore` names each such
  fixture; `fixtures/js/senko-clock` is the first.
- Fixtures: `senko-clock` with JavaScript off (geometry 1.0000, pixels
  0.9999; the clock is empty without scripts, as in Chromium) and on
  (pixels 0.9965 at the start: no minute and second rings, no labels, no
  marker rotation).
- Probe files with Chromium's answers: `svg-text.json` (55 cases),
  `svg-dash.json` (96), `smil.json` (311), `smil-clock.json` (44). The
  probe tool gets `now` and `now_frozen` (a fixed page clock in both
  browsers) and `--compact`.
- Learned: each outermost `<svg>` has its own SMIL timeline from 0; a
  replaced SVG starts again at 0. A test samples Chromium at an exact
  time with `pauseAnimations()` and `setCurrentTime()`, so these and
  three other time methods of `SVGSVGElement` move into M17 step 3. An
  animation beats the attribute and normal CSS; `!important` beats it.
  An odd dash list is repeated; a circle's dashes start at 3 o'clock and
  go clockwise.
- Review: no must-fix; the docs now state the run-to-run variation of
  `ink`, the limit of a frozen clock after a wait, and the hostile cases
  for step 4 (moved from the notes to the roadmap).
- Next: M17 step 2, SVG `<text>` and the dash fix.

## 2026-12-04: M17 to M21 chosen; M17 plan

- Surveyed the target pages on the live sites with swb and Chromium
  (roadmap, M17, "Survey of 2026-12-04"): the clock, a racing game and a
  strategy game on canvas, and YouTube. The games and YouTube need a
  canvas 2D context, which swb does not have (`getContext('2d')` returns
  null).
- Measured: swb's interpreter takes about twice the time of V8 without
  JIT; on a per-pixel loop about 40 times the time of V8 with JIT. The
  racing game needs about 13 ms of script per frame in swb; the
  strategy game's terrain blocks make pauses of about 0.6 s.
- YouTube: the missing `CDATASection` stops the app; with a stub, the
  page renders close to Chromium until its script runtime passes the
  heap limit of 256 MiB (cause unknown). Chromium plays the video through
  SABR, with H.264 and AAC on offer.
- Owner decisions (ground rules, 2026-12-04): M17 the clock, M18 the
  racing game, M19 the strategy game, M20 the YouTube page, M21 YouTube
  playback; one target per milestone.
- M17 plan in the roadmap: SVG `<text>`, stroke dashes with an odd
  count, SMIL animation (ADR 0049 to come). The owner confirmed the
  works list without the proposed midnight check.
- Next: M17 step 1 (fixtures and Chromium measurements).

## 2026-12-04: M16 maintenance; end of M16

- The owner listened to the 1.fm station in the GUI: it works.
- Two read-only reviews (the media, network and engine media code with
  ADR 0047; the tests, Python tools and testing docs) listed 57 items
  and no bug. Most are applied: three files of 1,500 lines or more split
  by pure moves (`pipeline/shared.rs`, `pipeline/demux.rs`,
  `engine/src/media/backend.rs`), one copy of each duplicated helper in
  layout, the media and net tests and the live tools, `cli.py`'s parser
  per command, clearer names, and ADR 0047's M16 notes with a summary of
  what holds now. One review item was wrong: `Fetch::clock_running` has
  a caller (`media/cues.rs`).
- Not applied (backlog): the split of `net/src/media/tests.rs` (test
  code only; by hand without scripts it was too long for the session),
  one loopback check that would also accept `localhost.`, three long
  functions, the process readers of the older tools, four test response
  helpers.
- Behaviour unchanged: the snapshot of 384 files equals the one before,
  every score with JavaScript on and off is equal, the hostile media set
  passes 41 of 41 and `live-cases` 61 of 61, and the full checks with
  the sanitizers pass.
- M16 is done. Target 10, the 1.fm station, is done; the known miss is
  the page's "now playing" data (no `WebSocket`; owner decision).
- Next: the owner chooses the next milestone.

## 2026-12-04: M16 step 4, the exit test

- The long runs: three GUI runs of 10 minutes on the private PipeWire
  daemon (with the burst, without it, with a pause of 5 s) play without
  a gap; `playing` at 238 ms with the burst and 1,024 ms without; 0.33 %
  of a core over 30 minutes (Chromium's tree 1.28 %).
- Memory over 30 minutes: the first run rose 10.8 MiB beyond the stream
  cache between minutes 10 and 30. A second run with a page that only
  plays (no listeners, no polling) rose 1.3 MiB: swb's media path does
  not leak. The rise came from the test page, which read the element
  every second. That rise is not proportional to the page's work (100
  times the polling rate does not grow 100 times faster), so it looks
  like the garbage collector's pacing; backlog.
- The exit test (`m16_exit.rs`) maps each works item to its tests, probe
  cases and runs, and guards that every named test, probe case and
  hostile case exists. Verdicts: met 1, 3, 5, 8; met with listed
  departures 2, 4, 6, 7, 9; none missed. No other target's score went
  down.
- Learned: a memory measurement of a long run must use a page that
  keeps no state of its own; the test page's history and its polling
  were the largest growth in the run.
- Next: the owner listens to the station in the GUI; then the
  maintenance of M16.

## 2026-12-04: M16 step 3c, the 1.fm page on swb's replay

- swb's replay can send the stream's requests to a local live server
  (`--replay-route`), as the Chromium side does. On the 1.fm page, play,
  the spinner, the stop button, stop and play again give Chromium's
  events in Chromium's order; `playing` at 260 ms (Chromium 273 to 277).
- One layout bug: `width: fit-content` on an ordinary block counted as
  `auto`. Fixed in general code; the page's first view went from
  geometry 0.9911 to 0.9978.
- A target test holds the first view and the four phases. The review
  found that it failed under CPU load (±60 ms windows); it now checks
  order and states strictly and times only against a late bound.
- Chromium on every replay is now offline also for WebSockets.
- The process sampler has Pss and CPU per process, for the 30-minute
  memory check of step 4.
- Learned: a timing test that runs inside `just check` can only check
  order and upper bounds; exact times belong in the measurement tools.
- Next: step 4, the exit test of M16 (with the 30-minute memory check
  and the owner's listening test), then the maintenance.

## 2026-12-04: M16 step 3b2, the stream forms of Icecast and Shoutcast

- 38 probe cases of the forms that Icecast and Shoutcast servers send,
  measured in Chromium (three runs, committed answers): Chromium plays
  every form as the plain stream and ignores the content type.
- swb failed on the Shoutcast status line `ICY 200 OK` (ureq rejects
  it); a connector of the media streams rewrites it to `HTTP/1.0`.
- The review confirmed a hang on a server that claims ranges and a
  length but sends from byte 0 at the pace of the media: FFmpeg's probe
  of the MP3 tag at the end made swb read and discard the stream for
  hours. Such a seek now fails at once when the measured rate cannot
  reach it in 10 s.
- `swbtools live-cases` runs 61 cases (23 + 38) against Chromium's
  answers; all pass with listed departures.
- Learned: the rate of a paced server is not the rate of its first
  second (the burst); the sample needs its second half.
- Next: step 3c (the 1.fm page on swb's replay, the replay tool offline
  for WebSockets, the process sampler).

## 2026-12-03: M16 step 3b1, robust live streams

- A TCP reset on a live stream is a wait, as in Chromium, not the end:
  a `ureq` connector marks the reset after the response started, so the
  byte source can tell it from an orderly close. Other loads keep
  ureq's results.
- A seek on a live stream after the 64 MiB cache dropped its start goes
  to the first cached byte; `buffered` and `seekable` start there.
- Eight hostile live streams (fast, stopped, garbage, 40 at once, huge
  bit rate, a timestamp jump, a reset) pass, each with a peak memory
  bound.
- The review found a race: a new reader's first block could be evicted
  before its first read (a wait for ever). Fixed in the fix round.
- Learned: ureq maps socket errors to a clean end inside its body
  reader, so only the transport sees the difference. The step 2c test
  of a lost connection used a body with a length and did not cover it.
- Next: step 3b2 (the stream forms of Icecast and Shoutcast, measured
  in Chromium first).

## 2026-12-03: M16 step 3a, the element on live streams

- The 23 probe cases of step 1b now run on swb in real time against a
  committed file of Chromium's answers (`swbtools live-cases`); 23 of 23
  pass, with the departures listed per case and field.
- swb reads a live stream only 2.25 s ahead of the decoder, as Chromium
  does, so an element that is not played (the 1.fm page makes one at
  each stop) reads about 130 KB and not up to 15 MiB. `seekable`,
  `buffered`, the idle edge with `canplaythrough` and seeks follow
  Chromium.
- Found: ureq takes a TCP reset for the end of a body without a length,
  so swb ends a live stream where Chromium waits and reconnects. Step 2c
  covered only the errors that ureq reports. Moved to step 3b.
- Learned: wide wildcards in a departure list hid a race (the review
  asked to narrow them; the narrowing found it). A fix round that adds a
  test file must also run the media file table test.
- Next: step 3b (stream forms, hostile live streams, the reset).

## 2026-12-03: M16 steps 2b to 2e, a live stream that waits

- A stream whose network pauses is no longer a media error: `waiting`,
  `stalled` 1.1 s later, and playback again where it stopped when the
  data comes, as in Chromium (40 s pause on the recording: `waiting`
  61.76 s, Chromium 61.75 s; `stalled` 62.90 s, 62.84 s; resume 70.5 s,
  70.75 s). A lost connection is a wait, not `ended`; a close by the
  server gives `durationchange` and `ended`.
- The byte source hands out the bytes of a block as they arrive (2c), so
  the recording without the burst plays without a stall and starts
  1,250 ms after the click (Chromium 1,555 ms).
- The page's Socket.IO polling works in swb, but the page's client never
  tries it: its WebSocket transport reports the failed `new WebSocket`
  before anyone listens, and the client waits for its connect timeout.
  Chromium without `WebSocket` does the same. The fix is `WebSocket` for
  pages (backlog; owner to decide).
- Silent servers can no longer hold all 16 pipeline places: under
  contention the stream that waited longest fails with a network error.
- Learned: fixing one early event can remove a hidden margin. Step 2e
  made `waiting` come at Chromium's time by decoding the packets that
  waited in the backlog, and the 2 s lead that those packets gave after
  a resume went with them: a server that sends at the bit rate after a
  pause then ran dry three more times. The resume now waits for a lead
  that grows at each network underrun (0.25, 0.5, 1 s), as Chromium's
  does; one later `waiting`, as in Chromium.
- Owner, after the commit: `WebSocket` for pages stays in the backlog
  (the page's "now playing" data is a known miss of M16), and the works
  list is confirmed with 30 minutes against 10 for the memory check.
- Next: step 3 (the element's states on live streams, the probe cases on
  swb, the other stream forms, hostile live streams).

## 2026-12-03: M16 steps 1b and 2a, live audio without stutter

- Step 2a fixed the stutter: the demux thread of an audio-only pipeline
  keeps at most 2 s of packets in its backlog, so it refills the sample
  ring instead of reading to the live edge and blocking there. Ten
  minutes of the 1.fm recording on the private PipeWire daemon: no gap,
  no jump.
- Step 1b measured Chromium on live streams: it plays after the first
  32 or 64 KiB without a lead, reads 2.3 s ahead, never fails a stream
  while the connection is open, treats a lost connection as a wait and
  reconnects, and ends only when the server closes. swb differs in each
  of the last three; steps 2b and 3 follow Chromium. The page's "now
  playing" data comes over a WebSocket, which swb lacks (owner to
  decide).
- tunein.com is out of scope (owner).
- Learned: the review found that the media file table test lists every
  file of `fixtures/media`, which the step's tool checks did not run; a
  step that adds a test file runs the media tests too.
- Next: step 2b (a stream that waits is no error) and 2c (the byte
  source hands out data as it arrives) side by side, then step 3.

## 2026-12-03: M16 plan and step 1a, why live audio stutters

- The owner accepted target 9 (videojs.org) and started M16, live audio
  streams, with the 1.fm station (target 10). The plan and a draft of
  what "works" means are in the roadmap.
- The station's server sends 34 s of audio at once and then the bit
  rate, so the guess of 2026-11-27 (the byte source's 64 KiB blocks)
  could not be the whole cause.
- Step 1a recorded 10 minutes of the stream (local only), made a local
  server that replays it as the station sends it, and a gap finder for
  the record of the private PipeWire daemon. The stutter reproduced in
  every mode: 1 s of sound, about 1 s of silence, every 2 s. The owner
  hears the same.
- Cause: the demux thread reads the whole burst into its audio backlog
  and then blocks in the byte source at the live edge, waiting for the
  next 64 KiB block (2 s of audio), while the 1 s sample ring runs dry. A
  one-line experiment (a small backlog for audio-only streams) removed
  every gap. A second defect: a stream whose network pauses for 10 s
  fails with a media error.
- Learned: the levels of each queue in the log (ring, backlog, byte
  source waits) found the cause at once; parallel GUI runs with sound
  disturb the recorder, so timing runs go one at a time.
- Next: step 1b (Chromium on live streams, tunein.com, budgets) and step
  2a (the fix) at the same time.

## 2026-12-03: M15 maintenance; end of M15

- Two read-only reviews (media, network, web bindings and ADR 0048; the
  engine, GUI, tests, tools and docs) listed 45 items and no bug. Most
  are applied: the cue clock and the MSE tests in their own files,
  `engine/src/media/source.rs` split in four, one copy of each helper of
  the hero tests and of the probe-case runners, shared helpers of the
  hostile media cases, dead code, and the plan text of ADR 0048 that the
  steps made outdated (it is now accepted).
- Not applied: three splits of long functions or files (low value), a
  test of the Rust and Python reducers on one record (backlog: they round
  halves differently), and moves that would change public signatures or
  tool imports.
- Behaviour unchanged: the snapshot of 382 files equals the one before,
  the JavaScript-on scores are equal, the hostile media set passes 33 of
  33, the full checks with the sanitizers pass.
- M15 is done. Target 9, videojs.org, is done: the hero plays, with the
  known misses of works items 8 to 10 in the backlog.
- Next: after M15, live audio streams (target 10, the 1.fm station):
  plan first.

## 2026-12-03: M15 step 7b2, the exit test

- `crates/automation/tests/m15_exit.rs` maps each of the 12 works items
  to the tests that check it and fills the gaps against Chromium: the
  first view, the volume slider, the time display, the ten digits, the
  exit by the fullscreen button, the console errors, the error dialog
  without media, and a guard that every case of the 14 probe files has a
  test or a listed reason.
- Verdicts: items 1 to 7, 11 and 12 met (2, 5, 7 and 11 with listed
  departures); 8 to 10 missed as recorded in steps 7a and 7c. No score of
  another target went down; the videojs.org page with the playing hero
  scores geometry 0.93 and pixels 0.999 with JavaScript on.
- Learned: the menu test that failed in 2 of 3 runs depended on real
  time. A completion that came while swb waited asked for no hover
  update, and the only update in that group came from the page's
  analytics retry. `accept_completion` now asks for it.
- Next: the maintenance review of M15.

## 2026-12-02: M15 step 7b1, hostile streams and text tracks

- The owner confirmed M15's list of 12 works items, with the misses of
  steps 7a and 7c recorded as misses, and tested the player on the live
  site by hand (a congested network): it works as the list says.
- The hostile-page set has 24 new cases for the player's APIs: broken
  and endless segments, boxes that lie about their size, appends past
  the quota, thousands of buffers and ranges, extreme time stamps,
  oversized WebVTT files, cue and track floods, fullscreen request
  loops. All pass; the worst peak is 460 MiB.
- Learned: three event queues of text tracks had no bound. A script
  that flips a track's mode or retimes a cue in a loop held up to 1.4
  GiB. Each queue now stops at 65,536 events per element.
- The ADR's box nesting limit described a check that is not needed (the
  reader does not recurse); the ADR now says so.
- Next: step 7b2, each works item against its tests, the other targets
  with JavaScript on and off, the build without media.

## 2026-12-02: M15 step 7c, the hero's main thread

- Measured where the window's main thread spends its 98 % while the
  videojs.org hero plays: raster 50 %, a full restyle 17 %, the page's
  animation frame script 13 % (mostly React), layout 7 %. The video
  itself is about a fifth; the page around it is the rest.
- Learned: the page asks for 43 frames a second because Video.js 10
  writes the slider's position on every animation frame, and each write
  restyles the whole document, because the skin's `@container` rules stop
  swb's targeted restyle. The init script's rectangle poll costs under 1
  point of a core, so the budgets keep it.
- The 2160p memory peak is bounded: the page's copies of the 2160p
  segments, the 2160p pipeline (frame queue and decoder threads), and
  the allocators' freed pages.
- Two small fixes in paint: video frames are drawn without reading the
  page under them, and 2160p frames are halved twice as fast (plain 4K
  page: main thread 52 % to about 34 %). The hero's numbers did not move
  beyond the noise; the known misses stay.
- Owner decision: there is no second part of 7c. The large causes (the
  restyle on each frame, a layer for the video, scaling on the video
  thread, raster on its own thread, script speed) are backlog lines and
  do not extend M15.
- Next: step 7b (hostile streams, each works item against its tests, the
  other targets, the build without media), then the maintenance review.

## 2026-12-02: M15 step 7a, the hero in the GUI

- `swbtools media-gui` runs the videojs.org hero in the window (release
  build, 1280 x 720, the replay) with real X input: play by a click,
  seeks by clicks on the time slider, quality choices by the menu, and
  sound only through the private PipeWire daemon. `--init-script` now
  works in the window, so the page's events reach the tool as console
  lines, with or without sound.
- Escape in the window went straight to the browser's stop, so the
  player's menus never closed on it. The page now gets it first.
- Met: CPU 108 % while playing (limit 200 %), memory +227 MiB at 720p,
  `canplay` 456 ms, the first frame 89 ms after the click, seeks 91 and
  44 ms, no dropped frames while the page is still, no audio gap at the
  rendition switches.
- Missed: dropped frames while the menu moves, sound up to 118 ms ahead
  of the picture (one frame period is 41.7 ms), and +640 MiB at the
  peak after choosing 2160p. Learned: the cause of the first two is one
  load, the main thread at 98 % while the hero plays, where Chromium's
  renderer uses 35 %. The budgets of the misses stay at swb's level and
  are listed in code as known misses.
- Next: step 7c finds where the main thread's time goes and reduces it,
  then step 7b (hostile streams, each works item against its tests, the
  other targets, the build without media).

## 2026-12-02: M15 step 6b, slow replay, spinner and rendition switches

- swb's replay has a slow mode, `--replay-slow RULE`, with the rule text
  of the Chromium replay tool. A delay counts in page time: in tests the
  virtual clock jumps over it, so a 6 s stall takes no real time and gives
  the same result each run. No thread sleeps.
- With the segment 1 answers 6 s late, the videojs.org hero stalls, shows
  its spinner 500 ms later and hides it when the data comes, and hls.js
  picks its renditions as in Chromium. The four choices of the quality
  menu give Chromium's states too. Neither needed an engine change: the
  missing part was the slow replay.
- Learned: hls.js ends the stream only after its audio track switch
  completes at a 100 ms tick. In Chromium the burst of appends after the
  stall spans a tick; in swb's virtual time appends take no page time, so
  `endOfStream()` comes 4 s earlier. Listed as a departure.
- The 8 remaining entries of `videojs-departures.json` are outside M15's
  works items; they stay, with backlog lines.
- Next: step 7, the exit test, in two parts: 7a the hero in the GUI (the
  budgets, the audio sync), 7b the hostile cases, each works item against
  its tests, the other targets and the build without media.

## 2026-12-02: M15 step 6a, the player's input

- Step 6 is split: 6a is the player's input (keys, auto-hide, seek by the
  time slider, menus); 6b is swb's slow replay, the spinner and the
  rendition switches.
- The four scenarios ran three times in Chromium with and without
  picture-in-picture; swb now gives Chromium's state after each of 56
  groups, with one hero test per scenario. The keys and the auto-hide
  were equal before any fix.
- The time slider did not work: it calls `setPointerCapture`, which swb
  lacked, so its `pointerdown` handler threw. Pointer capture is now
  implemented and measured (7 probe cases), including a drag that ends
  over an iframe: the captured pointer's events go to the capture target,
  and the frame gets none.
- The Settings menu did not focus its first item: `focus()` in the
  animation frame after `showPopover()` failed when an ancestor had a
  transition. `resize` now comes before `seeked` at a seek to another
  rendition.
- The playhead after a seek differs by Chromium's decode time, which
  swb's virtual clock does not count; the tests compare the seek targets.
- Next: step 6b, the slow replay, the spinner and rendition switches.

## 2026-12-02: M15 step 5, fullscreen

- The Fullscreen API, its style and the GUI window in fullscreen work as
  in Chromium on 33 probe cases in 4 files, except the listed departures
  (picture-in-picture names, `visualViewport`, the window size that
  headless Chromium reports, two focus details). The videojs.org
  fullscreen scenario (button, `f`, double click) gives Chromium's states;
  the thumbnails reference now comes from a Chromium run with the
  fullscreen button.
- Measured: the fullscreen element blocks the rest of the document like a
  modal dialog; one activation gives one request in the whole frame tree,
  and the failed call's `fullscreenerror` comes before the other call's
  `fullscreenchange`; a frame that navigates leaves fullscreen; an element
  that entered through `webkitRequestFullscreen` gets only `webkit` events.
- The GUI hides the toolbar and makes the window borderless. Escape always
  leaves, and the page never sees it. swb draws "Press Esc to exit full
  screen" for 4 s, so a page cannot pass a drawn address bar for swb's own.
  Checked on Xvfb `:77` with real X events; the borderless window itself
  needs a window manager and is not checked.
- The review found that one click could make two frames fullscreen, that a
  frame that navigated kept the window fullscreen, and that Escape left
  waiting promises unsettled; all are fixed, with tests.
- Next: step 6, the rest of the player (keyboard shortcuts, auto-hide,
  spinner, rendition switches under a slow replay).

## 2026-12-02: M15 step 4b, cues on the media clock and timeline thumbnails

- `activeCues`, `cuechange`, `enter`, `exit` and `pauseOnExit` work on the
  media clock and match Chromium on 9 probe cases. Chromium departs from
  the specification in several places (events merged by time across
  tracks, no `exit` for a removed cue, `pauseOnExit` also at a seek, no
  active cues before the first seek or play); swb follows the
  measurements.
- The cue records stay in the bindings; the engine gets only the next cue
  boundary of each media element as a due time. An update during playback
  costs 0.2 µs with 100,000 cues; in real time the engine wakes for cues at
  most every 16 ms per element.
- The videojs.org timeline thumbnails match Chromium, compared with a
  Chromium run without the fullscreen and picture-in-picture buttons
  (swb has no fullscreen yet, so its time slider is wider). Step 5
  regenerates the reference.
- The player log found that cue times were not Chromium's doubles
  (`6.9719999999999995`); the parser now divides whole milliseconds once.
- The review found missed cues that fired again at every script edit at
  the same position (unbounded memory in a loop) and a pause flag that
  leaked; both are fixed. A new engine test showed that the start of
  playback was treated as a seek for missed cues; it now has its own
  cause.
- Next: step 5, fullscreen.

## 2026-12-01: M15 step 4a, WebVTT and text track objects

- The WebVTT parser, the text track objects, `addTextTrack` and the
  loading of `track` elements match Chromium on the nine cases of
  `vtt-tracks.json` that do not need the media clock; two rows differ in
  the serializer of a processing instruction (backlog).
- The records live in the bindings, not in the engine as ADR 0048 planned:
  the cue objects, Blob URLs, events and the fetch are all there. Step 4b
  passes the cue times to the engine for the media clock.
- The file limit is 4 MiB, not 16 MiB: the parse of 4 MiB takes 18 to
  26 ms in release, 16 MiB would pass the 50 ms of one task. Measure
  parser costs with `--release`: the `dev` profile builds the workspace's
  crates at `opt-level = 1`.
- On videojs.org the storyboard track loads (36 cues). Video.js then sets
  the thumbnail's transform, which made 45 groups of the `videojs` test's
  "Media" departure equal Chromium; the review traced the change to that
  one field.
- The review found a `track` that moved to another media element lost
  when a script read the new list first, and the cue text cap bypassed
  by line ends; both are fixed, with tests against Chromium's answers.
- Next: step 4b, cue times on the media clock and the timeline
  thumbnails on hover.

## 2026-12-01: M15 step 3c, hls.js on the videojs.org page

- The player log of the hero in Chromium (three runs each of `idle`,
  `play-end` and `quality`, kept in `out/m15-f3c/`) and in swb (`swb
  --headless --init-script`, `tools/player/swb_run.py`) agree on every
  call of hls.js on `MediaSource` and `SourceBuffer` and on the element's
  events. The differences that remain are listed with reasons (text
  tracks are step 4, fullscreen step 5, the rest is timing).
- The quality menu's four choices play as in Chromium. A real-time run
  showed a stall at the 2160p choice that virtual time never showed: a
  removal cut the GOP that the packet feed had copied, and the GOP that
  replaced it was out of the feed's reach. The feed now restarts in such
  a GOP. The review found that a restart gave out frames again (an older
  frame while paused, about 21 ms of audio twice); after the fix, video
  frames before the restart point are decoded and dropped, and audio is
  trimmed at that point.
- Costs on the page thread are within the proposed budgets except one:
  4 frames of 480 drop in 20 s at 720p, each one at a full garbage
  collection of the page's heap (20 to 25 ms). The fix (an incremental
  or generational collector, or less garbage per frame) is in the
  backlog.
- `XMLHttpRequest` needed no change for the 20 MB segments; a body is in
  the heap twice until its request is collected (backlog, with the
  hostile case that the obvious fix breaks).
- Next: step 4a, WebVTT and the text track objects.

## 2026-12-01: M15 step 3b2, configuration changes during playback

- At a new init segment with other configuration bytes (a rendition
  switch of hls.js, or `changeType`) the track's decoder drains and a new
  decoder replaces it; no frame is lost. Equal bytes keep the decoder, also
  when hls.js appends 540p, 720p and 540p again.
- `resize` and `videoWidth` change at the first frame of the new size.
  The two resize cases of `mse-playback.json` equal Chromium's rows.
- On the videojs.org fixture the hero now plays to the end after a click
  on play: 720p from 3.96 s (Chromium 3.99 s), `ended` at 35.9 s, no
  `waiting`.
- The review found no defect in the threads of a switch (a stress test of
  1,086 switches with seeks, closes and suspends in between); the fix round
  added tests of interrupted switches, counted the audio configurations in
  the backlog's byte limit, and frees a queued decoder after the state
  lock, not under it.
- Next: step 3c, hls.js on the page (its requests, the quality menu, the
  costs on the page thread).

## 2026-12-01: M15 step 3b1, playback from the track buffers

- An element with a `MediaSource` plays. The pipeline of ADR 0047 has a
  second input, the packet feed over the track buffers; two new C
  functions make a decoder from an init segment's configuration bytes and
  a packet from a frame's bytes. One decoder configuration per track:
  configuration changes are step 3b2.
- Every case of `mse-playback.json` except the two resize cases equals
  Chromium's rows, with 3 listed departures.
- 3 new measurements: untagged H.264 in a `MediaSource` converts with
  BT.709 (BT.601 as a file); the 1 s start rule applies only at position
  0; seeks to 2.01 to 2.04 s near the end of the data wait.
- In virtual time the page's network completions now wait while a source's
  pipeline decodes an append. Without that, the order of `loadeddata` and
  the page's next fetch depended on thread speed.
- On the videojs.org fixture the hero plays after a click on play and
  stops with `waiting` at 3.88 s, where hls.js switches to the 720p
  rendition (a new decoder configuration).
- The review found that the feed lost the rest of a GOP that grew after
  the feed copied it (a GOP over two appends, or an append that continues
  in a second task): 15 of 25 frames in the test. The feed now continues a
  GOP from the last frame it gave out, by a sequence number per frame,
  which also keeps a GOP of more than 4,096 frames whole when a removal
  cuts its front between two copies.
- Next: step 3b2, configuration changes (the rendition switch).

## 2026-12-01: M15 step 3a, Media Source Extensions without playback

- `MediaSource`, `SourceBuffer` and `SourceBufferList` exist, with swb's
  own reader of the ISO BMFF byte stream and coded frame processing in
  integer microseconds (`swb_media::mse`, plain Rust, every build). The
  track buffers' bytes come from the page's media budget.
- The engine test runs the probe files of step 1b in swb: every row equals
  Chromium's, except the listed departures and what needs playback.
- 8 new probe rows decided rules that ADR 0048 left open: Chromium applies
  edit lists and `mehd`, refuses `base-data-offset`, does not detach an
  appended buffer (the ADR said it did), trims audio frames across
  `appendWindowStart`, and rounds times to the microsecond with halves up.
- `textTracks` alone broke the videojs.org hero (the player then sets
  `track.track.mode`), so `HTMLTrackElement.track` came forward from step 4.
- On the videojs.org fixture hls.js appends and the video waits at
  `readyState` 1 for playback (step 3b).
- The review found that samples sharing bytes in the `mdat` multiplied an
  append's memory (64x measured), and that the track buffer did quadratic
  work per frame (a GOP of 40,000 frames: 0.5 s); fixed with tests, with
  the other findings (held bytes on the budget, eviction with an empty
  video track, out-of-range `remove()` times, lease tests).
- Learned: the fixes of single quadratic paths did not converge (each
  round left another: a long GOP next to dense key frames, overlaps that
  recompute the whole range, eviction one GOP at a time). The third round
  bounds the work in general: the track buffers count their steps, a task
  stops after 500,000 steps (about 6 ms) and the append goes on in the next
  task, and an append fails after 10^9 steps (about 10 s). Eviction runs in
  one batch. Real streams take at most 1.3 million steps per append.
- Next: step 3b1, playback from the track buffers with one configuration
  per track; then 3b2, configuration changes.

## 2026-11-30: M15 step 2, ADR 0048 "Media Source Extensions"

- Decision: swb reads the ISO BMFF byte stream itself and FFmpeg only
  decodes. A spike compared this with an FFmpeg demuxer per append on
  all 90 segments of the Mux stream and the 28 test segments: swb's
  frame table equals `ffprobe` in decode times, sizes and key flags
  (12,245 frames), and its presentation times are Chromium's; the
  demuxer shifts them by 8.5 to 16.7 ms, costs 31 ms per 20 MB append and
  accepts segments that Chromium refuses.
- Appends run on the page thread in a task: the largest segment (19.8 MB)
  costs 6 to 8 ms, against 32 to 47 ms in Chromium.
- A second spike fed a decoder with packets from Rust across a rendition
  switch: no frame lost, the new size at the segment boundary, the same
  pixels as the M14 demuxer path.
- The quota and eviction follow Chromium's measured numbers and come from
  the page's media budget. Text tracks and fullscreen have short sections.
- A new probe case: Chromium starts playback at 0 when the first data
  starts by 0.98 s.
- The review found three gaps in the design, now fixed in the ADR: a feed
  that waits for an append would have tripped the 10 s watchdog of ADR
  0047 (Chromium survives a 15 s stall); times in floating point seconds
  would have dropped Mux's first GOP (hls.js's offset and the first frame
  differ by 3.3e-9 s), so times are integer microseconds; and memory and
  work per frame had no bound (now 64 bytes per frame charged, 1,000,000
  frames per track buffer, 100,000 frames per task, incremental ranges).
  The facts that the design states without a measurement are marked, with
  probe rows for steps 3a and 3b.
- Next: step 3a, the API objects, the byte stream reader and coded frame
  processing.

## 2026-11-30: M15 step 1, the diagnosis of the videojs.org player

- M15 planned in detail (roadmap): 12 works items from the owner's list
  of 2026-11-20, in testable form. The diagnosis ran as two parallel
  sessions with separate tool files: 1a the page, 1b the APIs. Report:
  `docs/player-diagnosis.md`.
- 1a: a new local fixture, `fixtures/js/videojs-player`, has the whole
  stream of one visit (11 playlists, 100 segment URIs, 334 MB). The rendition
  URLs are signed per visit, so `capture --hls-all` fetches every URI of
  each playlist in the same browser context. `replay --slow` delays or
  stalls chosen responses in Chromium. An init script logs every call of
  the player to the media APIs; 11 scenarios ran three times each.
- 1b: 41 small fragmented MP4 test streams and 10 probe files (96 cases:
  Media Source Extensions, workers, WebVTT and text tracks, fullscreen),
  three equal Chromium runs each.
- Findings that changed the plan: the page makes no worker (its build of
  hls.js 1.7.4 transmuxes on the page thread), so the owner moved
  dedicated workers to the backlog. Without `HTMLMediaElement.textTracks`
  hls.js stops silently, so an empty list comes with the first Media
  Source Extensions step. Of the members that M14 left out, only the
  picture-in-picture ones change the player (its button).
- Numbers for the design: Chromium's quota is 150 MiB per video buffer
  and about 10.4 MiB per audio buffer, eviction takes whole GOPs from the
  start; ranges merge at gaps up to one frame; playback stops before a
  gap. FFmpeg's mov demuxer reads an init segment plus a media segment,
  but ignores a second `moov` and reports no gap. The hero costs Chromium
  83 % of a core and 670 MiB while it plays at 1280 x 720.
- Also: `crates/media/tests/files.rs` lists only the files directly in
  `fixtures/media` (the new `mse/` directory holds segments).
- Next: step 2, the ADR for Media Source Extensions.

## 2026-11-27: M14 maintenance; end of M14

- Two read-only reviews (the media pipeline, `swb-media-ffi`, the byte
  source and ADR 0047; the engine, layout, paint, GUI, tests, tools and
  docs) listed 47 items and two minor bugs. 37 are applied, some in part:
  one sample-to-time conversion; shared helpers of the media tests (the
  strict `evaluate`, the page builders, the frame-loop driver, the busy
  threads, the pipeline setup) and of the Python tools (`procfs.py`);
  `pipeline/mod.rs` (1,727 -> 1,090 lines) and `media/controls.rs`
  (1,208 lines -> `controls/` with four files) split along their parts;
  one name for each thing (`Receive`, `Notify`, `DemuxWorker`,
  `VideoWorker`, the units in `next_due_us` and `controls_next_due_ms`);
  dead code (`MediaError::NotBuilt`, unused pipeline methods, FFI fields
  that nothing read); plan text of ADR 0047 that the features made
  outdated; `media-diagnosis.md` marked as the report of the base commit.
- Copies that differ in rounding, error kind or message stay separate.
  The rest, the two bugs and the C side of the FFI fields are in the
  backlog.
- Behaviour unchanged: the snapshot of 382 files equals the one of
  dc2d82e, the JavaScript-on scores are equal, `just check-media` with the
  sanitizers and the 18 hostile media cases pass.
- Also: target 10, a live radio stream on 1.fm (owner, after M15; the
  owner hears live audio stutter), captured with a click on play;
  targets row 9 has videojs.org's score since M14 feature 6a (the
  player's error dialog until M15).
- Next: M15, the videojs.org player (plan in detail first).

## 2026-11-27: M14 feature 10c, the exit test

- Mapped each works item of M14 to its tests (the module docs of
  `crates/engine/tests/media_exit.rs`) and filled the gaps against
  Chromium: every format from the default controls with JavaScript on and
  off; the real files; the Wikipedia page with its video; the media API on
  videojs.org. Two new probe files, three equal Chromium runs each.
- The gaps found three bugs: the frames of a full range H.264 stream after
  the first used the wrong coefficients (swscale rebuilt its context at
  every call for the `yuvj` formats), a press on an audio panel toggled
  playback, and the hit area of the audio timeline was too small.
- All eight works items are met. Departures, each asserted with its
  backlog item: Chromium's Ogg duration grows after a seek; `ended` after a
  seek to the end of an audio file; the audio-style controls of a
  `<video>` with an audio-only file. Item 5 keeps the one budget of 10b
  that is not met (a covered window with a playing video).
- Review: a departure hid every other difference of its row, and the
  budget test checked entries, not limits; both fixed.
- Next: the M14 maintenance review, then M15.

## 2026-11-27: M14 feature 10b, the budgets in the GUI

- `swbtools media-gui` (a private Xvfb and a capped scope per case, the
  states of 7b and 9, the start, seek and sync times, `--audio
  pw-private`, `--check`) replaces the measurement scripts of features 7b,
  8 and 9, which were not in the repository.
- Measured on the release build with media, three runs each, idle
  machine: 1080p 42 % of a core and 169 MiB above the idle page (Chromium
  24.9 %), Wikimedia 51 % and 242 MiB (21.6 %), 4K 516 MiB and 109 %
  (93 %), no dropped frame, the idle states 0.0 %, the M4A 0.2 %,
  `loadedmetadata` 18 ms, first frame 50 ms, a seek 65 ms. The limits are
  the worst of the runs plus 25 %: the 150 % ceiling is now 55 %.
- A covered window with a playing video costs 11.6 %: the one budget of
  the diagnosis that swb does not meet as written (paused: 0.0 %).
- Sync on the private daemon: `media - video` at most 17 ms over 180 s and
  after ten seeks (one line of 37,000 at 34 ms, while another process
  used 10 % of a core).
- The two wake-ups per frame are winit's redraw turn; drawing at once
  halves them at no CPU gain and bypasses the Wayland frame callback, so
  it stays. The conversion at 2558 x 1626 is 9 % of a core: no C change.
  The main thread's page raster of each frame is the larger cost
  (backlog).
- Review: the tool passed the owner's `PIPEWIRE_REMOTE` and `PULSE_SERVER`
  (if set) to swb in the sound mode, and a SIGTERM left Xvfb and swb
  running; both fixed and tested. The variables were not set on the
  development machine, so no run reached the owner's daemon.
- Next: 10c, the exit test of M14.

## 2026-11-27: M14 feature 10a, hostile media and bounded memory

- Feature 10 (the exit of M14) did not fit one session: it is now 10a
  (hostile media and bounded memory), 10b (the budgets in the GUI) and
  10c (the exit test).
- Measured first: 16 videos at the frame size limit passed 16 GiB (the
  scope's cap killed them), and 1,000 paused 1080p videos held 10 GB.
- The open pipelines share 2 GiB for their decoded frames. A run
  reserves its queue and 3 pixmaps when it knows the frame size, takes a
  shorter queue when the budget is short, and waits with its place when
  even 2 frames do not fit; the bytes go back with its place. A frame that
  grows in the stream past the declared size grows the run's share or
  fails the run. Videos above the 4K frame decode on 2 FFmpeg threads.
- The frames that elements keep while their pipelines hold no place have
  256 MiB per document: elements without a box lose theirs first, then
  painted frames become reduced copies at their box size, then frames go.
  16 videos at the frame size limit now need 2.3 GiB, 1,000 paused 1080p
  videos 2.6 GB, and 100 visible paused 1080p videos all show their
  frame.
- Chromium was measured for each hostile file: it plays larger frames (up
  to 16384 x 8192), 100-stream MP4 and Ogg files and a frame size that
  changes in the stream; it waits on a stalled open with `stalled` after
  3 s and fails a shifted `Content-Range` with code 4. swb keeps its frame
  limit (one such run would pass the budget); the other departures are in
  the backlog. Ten new hostile cases, and `just hostile-media` runs the 18
  cases that play media with the media release binary.
- The review found that a waiter for frame bytes was failed by the 10 s
  no-progress limit, that a file could declare a small frame and then
  switch to the largest one (16 such videos passed 4 GiB), and that the
  first retained budget left 64 of 100 visible videos black. All fixed.
  A second review checked the fixes and found that the reduced copies ran
  without a bound on the page thread; one sync now converts at most 8 Mpx
  (about 15 ms in a release build) and later syncs continue.
- Next: feature 10b, the budgets in the GUI.

## 2026-11-27: M14 feature 9, the default controls respond

- The default controls of `<video>` and `<audio>` work by mouse: play and
  pause (the button and a click on the picture), seek by a click or a
  drag on the timeline, mute, the volume slider, replay after the end. The
  actions go through the script API paths, so the events, the promises
  and the autoplay rules are the same as for a script.
- Chromium was measured before the code (five probe files). Facts that
  changed the design: a press on a control gives the page no pointer or
  mouse event at all, but moves the focus to the media element; a click
  on the picture plays or pauses in the click's default action, so
  `preventDefault()` stops it and a capturing `stopPropagation()` does
  not; the controls hide 2.5 s after the last move and fade in 0.7 s.
- Cost: a change of the controls builds the display list again without a
  layout, and their timers join the next due time of the frame loop.
  Shown controls cost 9 % more CPU (budget 10 %); hidden controls and
  paused controls under a still pointer cost nothing.
- The review found that a press on a control did not move the focus, that
  the picture test's departure rectangles had no bound (a wrong icon or a
  wrong digit passed; each rectangle now has a cap of bad pixels per
  state), and that the audio mute and menu buttons overlapped (Chromium's
  are 32 px boxes, measured). While measuring the focus, the fix round
  found that Chromium's volume slider unmutes a muted element; swb now
  does the same.
- The tighter picture test showed one departure that the old rectangles
  hid: with the volume slider open, Chromium drops the slash of the time
  text. It is a listed departure and a backlog item.
- Next: feature 10, the exit test of M14.

## 2026-11-26: fewer and faster check runs

- Feature 8 ran the full checks about six times (the implementer, the fix
  round, three times in main): about 2 h 15 min, where one green run on
  the committed code gives the same guarantee. Two of the reruns in main
  came from load-sensitive tests: `cargo test` stopped at the first
  failing binary, so each flaky failure cost a full rerun.
- CLAUDE.md "Checks": the implementer runs the full checks at hand-back,
  a fix round runs clippy and the tests of the crates it changed, main
  runs the full checks once on the final code. Tests run with
  `--no-fail-fast` and as the last step of the check recipes (a failed
  test no longer skips cargo-deny, the tools' tests or the sanitizers);
  a known load-sensitive failure that passes alone needs no full rerun.
- Dev builds keep line tables only: a cold build of the test binaries
  158 s instead of 232 s, a target directory 29 GB instead of 83 GB
  (each test binary 168 MB instead of 540 MB), so target directories can
  stay between commits.
- `just test-media` runs only the crates that the feature builds again;
  the other crates' test binaries are the same as in `just test` (about
  7 min of test time ran twice). `just check-media-no-asan` leaves out
  the sanitizers for media commits that do not change `crates/media` or
  `crates/media-ffi`.
- Next: M14 feature 9, the default controls.

## 2026-11-26: M14 feature 8, audio output through PipeWire

- In the GUI, `<audio>` and `<video>` play their sound through PipeWire:
  one stream for the process, one mixer for all elements (32 slots),
  `volume` and `muted` with a 10 ms ramp, and the element's clock follows
  the device.
- The mixer's real-time callback never waits for a lock, allocates or
  frees: a slot is an atomic state and a mutex that both sides only
  `try_lock`, so no unlock is a system call and no last reference to a
  ring is dropped on the real-time thread. A test with a counting global
  allocator shows 0 calls (the allocator's `unsafe` is in
  `swb-media-ffi`, the one crate that has it).
- No measurement played sound on the development machine: every run with
  the output used a private PipeWire daemon (a null sink, no device, no
  session manager) after a proof that its clients cannot reach the
  owner's daemon. Recording the null sink checks the output by numbers:
  levels, frequencies and the sum of two elements are exact.
- The audio clock needed a rule that the ADR did not have: a null sink
  reports a delay of 0 but plays a cycle's frames after its callback, so
  the clock uses at least one cycle of delay. Over 180 s of a looping
  1080p file the frame drawn is at most 16.0 ms from the audio clock
  (frame period 33.3 ms), with no frame dropped.
- A page thread held for 2 s no longer starves the sound: the demux
  thread refills the ring on a timed wait.
- The review found a bug older than this feature: an MP3 or ADTS file
  decoded nothing after a seek to the start, so a looping MP3 was silent
  after its first round. The audio-only seek went to `target - 200 ms`,
  a negative time for a target under 200 ms, which those demuxers refuse,
  and the error was logged at `debug!` only. The seek time is now never
  below 0, and a failed seek retries at the start with a `warn!`.
- The review also found a race in the mixer (a stalled callback could
  fade a new source in a reused slot) and a test that failed under load
  because a global counter saw a parallel test's calls. Both are fixed.
- The stream now runs on for 0.5 s after the last source left. The
  restart at each loop wrap cost less than the review estimated (the
  measured gap is 16 ms before and after): the gap comes from the leave
  and the join, so a gapless loop is a backlog item.
- Next: feature 9, the default controls.

## 2026-11-26: M14 feature 7b, the GUI frame loop for video

- A playing video now draws each frame in the window at its time, and
  only its rectangle is redrawn. The frame decision reads the frame queue
  of each painted video; it converts nothing.
- Measured in a 1280 x 720 window on Xvfb: 1080p 30 fps at 30 frames a
  second with no drops and 42 % of one core (Chromium 25 %); the 2558 px
  Wikipedia file at 25 with 50 %; the 4K file at 24 with 110 %
  (Chromium 93 %). Paused and ended videos cost 0.0 % CPU.
- A video that nobody sees converts no frames: outside the viewport (with
  a margin of one viewport), `visibility: hidden`, skipped contents, a
  hidden frame document, a minimized or covered window. Wayland does not
  report a minimized window, so there the videos keep converting.
- Found: since feature 5, a seek while playing (the wrap of a `loop`)
  made the video thread drop the next frames as late; the picture froze
  for 1.3 s at each wrap.
- The review found the cause of extra wake-ups (a notify at each decoded
  frame) and a measuring error: 47.95 is the 4K file's time base, not its
  frame rate (24.02). Wake-ups of a painted 1080p video went from 95 to
  64 a second, of a hidden one from 65 to 12. The review of that fix
  found that its first version lost the end of a seek while playing.
- Chromium pauses a muted `autoplay` video that is out of view and plays
  it again when it is scrolled back; swb does not yet (backlog).
- Next: feature 8, audio output through PipeWire.

## 2026-11-26: M14 feature 7a, video frames in paint (headless)

- Feature 7 is split: 7a is what a headless screenshot shows, 7b the GUI
  frame loop.
- A `<video>` now shows its poster or its decoded frame by Chromium's
  rules: 42 placement and natural-size cases and 24 poster cases match
  Chromium's pixels within 3 levels, except 2 points.
- The color rule is measured: Chromium converts an untagged stream as
  BT.709 from 720 lines and as BT.601 below (718 lines is BT.601); the
  width and the area play no part. The stream's tag wins over the
  frame's, so the Wikipedia VP8 file is BT.709. The existing code already
  did this.
- Chromium rules found on the way: a frame snaps by its rounded origin
  and its rounded size (267 px for 266.67); `border-radius` clips the
  video's content; the #333 default poster shows only until the first
  frame; a loaded poster stays after `play()` until a frame comes.
- Odd frame sizes differed from Chromium over wide areas. Cause:
  `swscale` scales the chroma of a 321 px frame by 161/321, not by 2.
  swb now converts such frames from a padded copy.
- The review of the fixes found a heap overflow from feature 3:
  `swscale` wrote up to 60 bytes past the end of the frame buffer for
  widths that are not a multiple of 16 (854, 1366), in media builds only.
  ASan did not see it, because FFmpeg is not instrumented; a sentinel
  after the buffer did. `swscale` now writes into the caller's buffer
  only for widths that are a multiple of 64, else into its own buffer
  with slack, and the visible part is copied (about +2 ms per frame for
  the 2558 px Wikipedia file). A sentinel test with 7 new files fails
  without the fix.
- The hostile case with 16,000 videos found a quadratic image sync
  (60 s; 1.9 s after the fix). The review found a screenshot that ran
  page timers and could wait 30 s; the settle now steps only the media,
  for at most 2 s.
- Open: each video keeps one converted frame with no byte budget
  (feature 10); `<img>` is not clipped by `border-radius`.
- Next: feature 7b, the GUI frame loop.

## 2026-11-26: M14 feature 6b, the playback API

- `play()` and its promise, `pause()`, seeking and `#t=`, the end and
  `loop`, `played`, `volume` and `muted`, `autoplay` and the activation
  policy, `new Audio()`, removal and late failures. All cases of
  `media-playback` (30), `media-autoplay` (27), 13 new playback cases and
  99 API edge rows match Chromium in virtual time, within the probe's
  rounding of times. Frames and sound are still missing (features 7
  and 8).
- Chromium rules found on the way: a load drops the element's queued
  tasks, also those already handed to the page; the selection's stable
  state must be a marker in the queue; a muted video that a script
  unmutes before any activation pauses; a cut file plays to its
  duration, so feature 5's end-of-data rule is gone.
- Every `--eval`, `eval` step and `page.evaluate` now gives a user
  activation. The tests that read activation did not change. The
  automation's own scripts (`focus`) give none.
- Late failures: the first rule (fail 0.5 s after the start) fitted two
  files and failed a later damage before an earlier one. New Chromium
  rows on damaged files gave the rule: fail where the decoder stopped,
  less 0.2 s.
- Runs under load found three results that depended on thread speed: a
  second `timeupdate` at the end, the order of `loadeddata` and `seeked`
  for a `#t=` fragment, and two rounding errors that made virtual time
  return to one due time for ever after 15 s of playback. All are fixed;
  the clock compares whole microseconds.
- Next: feature 7, video frames in paint.

## 2026-11-25: M14 feature 6a, the core of the media element

- `<video>` and `<audio>` select a resource (`src`, `<source>` with
  `type` and `media`), load it through the pipeline and fire their events
  in Chromium's order: 62 of the 65 `media-states` cases, the load part of
  the 45 `media-fetch` cases and 149 `canPlayType` answers match. It works
  with JavaScript off; without the feature `media` a load fails with code
  4 and makes no request.
- Events in virtual time come in lockstep: the page delivers the events
  of one unit of media work before it steps the next, so listeners see
  the same values on every run. A test under load found a race between a
  report and the next update (2 of 25 runs); `has_unread_reports` closed
  it.
- New probe rows: Chromium seeks in a resource that answers 200 with
  `Accept-Ranges: bytes` by reading the body again from the start; the
  byte source does the same. Three new MP4 files confirm the timeline
  rules of feature 5 without a change. `canplaythrough` comes together
  with `loadeddata` in every row.
- videojs.org now shows Video.js's error dialog, because its HLS `src`
  fails. The review measured Chromium without `MediaSource`: it shows the
  same dialog. The diagnosis had said otherwise and is corrected. The
  dialog stays until M15.
- The review found that virtual time could move while a pipeline's place
  passed to a waiting pipeline (the 1,000-element test failed 2 of 47
  runs under load). The handover is now pending work. Also fixed: a
  removed element that stopped loading, real-time events that waited for
  data that Chromium does not wait for, 16 places per page instead of per
  process, a quadratic scan of `<source>` children, and no bound on the
  bytes read and dropped for a seek on a server that ignores `Range`.
- Next: feature 6b, the playback API.

## 2026-11-25: M14 feature 5, the media pipeline

- `swb-media` plays a resource with a demux thread and a video thread per
  pipeline, driven by the page thread with the page clock's time. Audio is
  the master; late frames are dropped. Close, suspend and seeks never wait
  for a thread (runs and epochs). At most 16 pipelines are open.
- In virtual time, 20 test files play with the frames and samples of the
  in-order decode, the same on every run, also under load and under the
  sanitizers. The start and duration rules per container make the 25
  metadata rows equal to Chromium's; the 5 departures of feature 3 are
  gone.
- Release build: 1080p decodes and converts at 1,058 fps, 4K at 230 fps;
  5 s of real time drop no frame. Paused pipelines use no CPU.
- The review found two hangs: a file whose video lies far ahead of its
  audio stopped virtual time for good, and the 10 s no-progress limit of
  the ADR was missing. Now each thread records what it waits for, and a
  pipeline that waits only on its owner plays on; a backlog of audio
  packets keeps video flowing. A watchdog thread fails a stuck pipeline
  with code 3 and detaches its threads.
- A second review ran the tests under load and found a lost wake-up: the
  page thread took a frame from a full queue without waking the video
  thread, and virtual time hung. Both queues now wake the other thread on
  every change, and the watchdog wakes threads that missed a wake-up. The
  pipeline tests pass with two busy loops per core.
- The MP4 start-time rule rests on one probe row; feature 6a adds rows.
- Next: feature 6a, the core of the media element.

## 2026-11-25: M14 feature 4, the media byte source

- `swb-net` reads media with `Range` requests into a cache of 64 KiB
  blocks (64 MiB per resource, 512 MiB per page), on a pool of at most 16
  threads. A seek far from the cache opens a new request; a reader blocks
  until its bytes are in, and `cancel` wakes it at once.
- The 161 MB 4K file reads through a local server and through the replay
  with a peak of 64 MiB. FFmpeg's demuxer opens and seeks over the network
  source as from the file.
- Replay answers `Range` from a whole recorded body; `swbtools
  media-fixture` records a media file, which `capture` cannot.
- The review found a race in the pool's counters and a hang after
  `resume`; both are fixed with tests. ureq's stable API cannot limit one
  read, so a server that stalls without closing keeps a fetch thread
  (backlog).
- The diagnosis text said that `Content-Length` and `Accept-Ranges` decide
  seeking in Chromium; that was not measured, and feature 6a measures it.
- Next: feature 5, the media pipeline.

## 2026-11-25: M14 feature 3, the FFmpeg build and the boundary

- `just ffmpeg` builds the pinned FFmpeg 9.0.2 into `out/ffmpeg/` (30 s;
  checksum and signature checked). The Cargo feature `media` is off by
  default; `just check-media` and a CI job build and test with it.
- `swb-media-ffi` holds the C boundary and is the only crate with
  `unsafe` code; `swb-media` has the byte sources, the metadata and
  decoding with exact seeks. ASan and UBSan found nothing.
- Against Chromium: frames within 3 levels at 1,292 points, the metadata
  of 25 files equal; 5 start or duration rows differ and go to feature 5.
- `swb --version` names FFmpeg and its configure line; `swb --licenses`
  prints the notices.
- Next: feature 4, the media byte source.

## 2026-11-24: M14 step 2, ADR 0047 (media playback)

- ADR 0047 decides the FFmpeg build (9.0.2, pinned and signed; only the
  needed demuxers, decoders and parsers; LGPL-2.1 or later), the license
  rules, the Cargo feature `media` (off by default), the C boundary with
  the one crate that may use `unsafe`, the media byte source, threads,
  the media clock, audio output, video in paint, the element and the
  limits for hostile media. Updates of ADRs 0003, 0020 and 0028.
- A spike (not committed) checked it: FFmpeg builds in 24 s and adds
  about 8.2 MB; every test file decodes through Rust read and seek
  callbacks; ASan and UBSan found nothing; 1080p decodes at 11 to 16 %
  of a core; PipeWire played silence with 10.7 ms delay.
- Finding: Chromium caps the Cb-to-B coefficient of its YUV conversion
  at 2.0. That explains the 13-level difference of the diagnosis; with
  the cap, FFmpeg's conversion is within 3 levels of Chromium.
- Next: feature 3, the FFmpeg build and the boundary.

## 2026-11-24: M14 plan and feature 1, the media diagnosis

- M14 (media playback) is planned in detail (roadmap). The owner
  confirmed the list of what "works" and moved `playbackRate` other
  than 1 to the backlog (ground rules, "Decisions from 2026-11-24").
- Diagnosis (`docs/media-diagnosis.md`): 37 generated test files
  (`fixtures/media/`, 2.0 MB), three real files kept local (Mux's
  `highest.mp4` and `audio.m4a`, the Wikipedia VP8 video) and a local
  1080p transcode, nine probe files with 332 Chromium cases, a `Range`
  server and a `shot` step in the probe tool, and `swbtools media-cpu`.
- Findings that change the plan: Mux's `highest.mp4` is 4K, not 1080p;
  Chromium reads media with open-ended `Range` requests in chunks, which
  swb's loader (one buffer, at most 64 MiB) and replay cannot serve, so
  M14 gets a feature for a media byte source; the element feature is
  split in two. The poster stays until `play()` or a seek. Chromium
  plays 1080p at 25 % of a core and 0 % when paused.
- Next: the ADR for media (step 2), with an FFmpeg build spike.

## 2026-11-24: M13 maintenance; end of M13

- Two read-only reviews (style, css, text, web and ADR 0044; paint,
  layout, engine, GUI, tests and tools) listed 42 items and no bug. 29
  are applied, some in part: shared code for the longhand bit sets, the
  `animation-*` and `transition-*` list parsing, the nested rasterizer
  of transform and composited layers, rectangle outsets, the merge of
  overlapping rectangles, the exit-record tools and the Rust exit tests;
  `cascade.rs` (4,231 -> 2,213 lines) and `raster.rs` (2,518 -> 1,886)
  split along their parts; clearer names; plan text of ADRs 0040, 0044
  and 0046 that M13 made outdated.
- Copies that differ in arithmetic or output stay separate (a filter
  margin sum before the float cast, the point choice of the two exit
  tests): a merge would change pixels or data files. The rest is in the
  backlog.
- Behaviour: the snapshot of 382 files is byte-equal to the one of
  ef7a92b, and `compare --js --all` gives the same scores.
- M13 is done. Next: plan M14 (media playback) in detail.

## 2026-11-24: M13 feature 6, the exit test of videojs.org

- `crates/automation/tests/videojs.rs` checks the owner's list of M13
  against Chromium's replay with the page's animations on: the first view
  (rectangles, texts, pixel points), the animations and transitions at
  sampled times (every animation paused and seeked to 0, 0.5 and 0.95 of
  its duration), the events in order, the console, and the first view
  with JavaScript off. 618 problems without the departures file; the
  departures left are media (M14, M15), PostHog's bot warning, the theme
  swatches (a listed departure of feature 5) and `scrollbar-color`.
- The test found five defects in swb, all fixed: vendor-prefixed
  `hyphens` aliases (Tailwind's Safari fallback applied), three cases of
  the set of completed transitions after a script's `finish()`, the
  `color` transition at a change of the used color scheme, a missing frame
  after a script's `blur()`, and the order of `wheel` and the scroll
  (with only passive listeners, Chromium scrolls first).
- Lessons: a test helper can hide a bug (the first version read the style
  after `finish()`, which hid the stale value; a departure for the result
  was the wrong answer). A departure's cause must be measured, not
  guessed: the "8-bit color" cause was a color-scheme rule. Sampling
  groups must wait out the page's own timers (the spring's 180 ms).
- Budgets met (release, GUI on Xvfb): frame p90 8.7 ms, max after the
  first paint 27.4 ms, move to frame p90 2 ms, 60 frames per second, idle
  CPU 0 % at rest and 12 % with the marquee in view; `load` 0.18 s.
- Next: the M13 maintenance review, then M14 (media playback).

## 2026-11-24: M13 feature 5, CSS transitions

- ADR 0044, section 20. The `transition-*` longhands are typed values
  (`calc()` times, `linear()`), and transitions run as records of the
  document's animations: in every style change event the cascade compares
  each element's before- and after-change style, starts, reverses and
  cancels transitions by CSS Transitions 1 §3, then computes the style
  with their values. Script reads that can start a transition run the
  style pass. Events, `CSSTransition` and the frame paths of the
  animations (paint-only frames, composited groups) follow.
- Two review rounds found the hard part: children of an element whose
  inherited value transitions. Chromium starts the child's own transition
  one frame later, towards the parent's end value: the child's
  after-change style inherits the parent's style without its animations
  and transitions. swb keeps that style per parent in a side table (a
  field in `ComputedStyle` pushed every style into the next allocator size
  class) and carries it with shared styles; without that, siblings that
  shared a style restarted their children's transitions every frame.
- Cost: declaring `transition: all` on 20,000 elements first made a
  restyle 12 -> 263 ms and each transition kept two whole styles (11 KB);
  now the restyle is 16 ms and a transition keeps one value.
- Not done: the interpolation of `interpolate-size: allow-keywords` (the
  player's menus, M15). Snapshot byte-equal, no score down, GUI budgets
  met with hover transitions running.
- Next: feature 6, the M13 exit test.

## 2026-11-23: M13 feature 4c, frame budgets

- ADR 0044, section 19. The two budgets that feature 4b missed are met,
  and so is the idle CPU at the marquee: videojs frame max 42.5 -> 27.3
  ms, move to frame p90 60 -> 12 to 28 ms, the marquee at rest 30 -> 12 %
  CPU.
- A profile came first. The hero reveal draws its content into a transform
  layer whose scale and opacity change in every frame, so no exact cache
  can help it; the marquee frame paid the coverage of three rounded clips
  over their whole extent.
- The raster cache keeps the coverage of clips and the layers of
  composited groups, keyed by all inputs of their pixels; the budgets'
  charges are recorded and replayed, so a hit draws what a raster without
  the cache draws. The oracles render every frame also without the caches.
- Composited groups are the one rule that changes pixels: an element with
  a running `transform` or `opacity` animation draws its content once into
  a layer and then only draws that layer with the animated values. Only
  the layer's edges differ from the static path. The reveal frames went
  from 40 to 9 ms; the first paint pays for it (33 -> 51 ms).
- The review found a cache entry kept as complete although a budget had
  left part of it out (the skip flags were already set by an earlier
  item), and keys that the memory limit did not count. Both fixed.
- Next: feature 5 (CSS transitions).

## 2026-11-22: M13 feature 4b, damage rectangles and region raster

- ADR 0044, section 18. A frame compares its display list with the last
  frame's and rasterizes only the rectangles that changed into the kept
  pixmap of the window; the pixels equal a full raster bit for bit.
- The diff walks both lists once: equal items cost nothing, different
  groups cost their bounds, inserted items are found by a short
  lookahead. Images and frames compare a media key (the decoded image and
  its content generation, the frame documents' stamps), which prepares
  video frames for M14.
- A smaller pixmap is not exact: tiny-skia's coverage of a path changes up
  to 10 px inside the pixmap edge. The region raster draws all rectangles
  in one pass into a scratch pixmap of full size and only culls items and
  limits per-pixel drawing. For the same reason an opacity group whose
  bounds change is damaged whole (the review found it with random pairs
  of lists).
- Two oracles: random rectangles with garbage on the fixtures, and frame
  sequences rendered with damage against full renders. They found the
  `backdrop-filter` rule, a border that paints outside its box, and clips
  that the builder closed in the wrong order.
- Hover changes on videojs: 30 ms -> 0.2 ms (median). GUI trace: pointer
  move to frame median 48.5 -> 1.8 ms; CPU 40 % -> 20 %.
- Missed: frame max and move-to-frame p90 (full rasters of the hero
  reveal and of wheel steps), and the idle CPU at the marquee and the
  bars of videojs (30 %): large layers are still drawn in full once per
  frame.
- Next: the owner decides between a layer cache and scroll shifting
  first, or feature 5 (CSS transitions).

## 2026-11-22: M13 feature 4a, paint-only frames

- ADR 0044, section 17. A restyle that changes only paint properties
  (colors, opacity, transforms, shadows, outlines, text decoration lines,
  ...) keeps the layout: the fragments get the new styles, the scrollable
  overflow is computed again where a transform changed, and the display
  list is built again. The classification is a table in the style crate
  plus two conditions (the containing blocks of fixed and absolute boxes
  stay).
- Equal styles share one `Arc`, so the refresh matches fragments by owner
  and style object. The check mode (a full layout and display list next
  to each paint-only frame, debug builds) found this in its first run: an
  unchanged element got the new style of another.
- What layout bakes from styles (placeholder text, collapsed border
  colors, SVG structure, the backgrounds of row groups) lays out again.
- Hover layouts on the fixtures go to 0 runs per change; Wikipedia hover
  p90 15.8 -> 3.9 ms. The videojs frame is still about 31 ms of raster
  (feature 4b).
- The review found no wrong frame; a misplaced `cfg` had made the check
  module dead code in release builds (12 warnings).
- Next: feature 4b (damage rectangles, region raster).

## 2026-11-22: M13 feature 3c, animation events, promises and frames

- ADR 0044, section 16. The animation events (`animationstart`,
  `animationiteration`, `animationend`, `animationcancel`) are queued per
  document and dispatched in the rendering update, after the `ready` and
  `finished` promises, in Chromium's order (time, tree order,
  pseudo-element, position in `animation-name`).
- `cancel()`, `finish()`, `startTime`, `ready`, `finished` and
  `document.timeline`. Base UI waits for `finished` before it closes a
  popup; the promise now settles in every case, and a rejected one
  reports no `unhandledrejection`. Promises settle in the order of
  creation, so virtual-time runs repeat; Chromium's order within one
  update is different and not explained by a simple rule.
- Swb's styles are lazy, so a script that set `animation` and read
  nothing started no animation. The rendering update now computes styles
  on pages with `@keyframes`.
- The visibility test of the frame loop: an animation that cannot change
  pixels in the viewport gets no painted frames, only updates at its
  event times. videojs.org at rest: 29 -> 2 frames per second, CPU 98 %
  -> 10 % during the trace and 0 % after.
- The review found that animations inside an `<svg>` froze in the GUI:
  the fragment tree has no box for a `<circle>`, so the test found no
  bounds. A frame oracle now checks that no pixel changes without a
  frame request; it found only that case.
- The `js-ars-technica` pixels alternate between 0.9980 and 0.9990 with
  the same binary: the page picks an A/B group with `Math.random`.
- Not done: `getKeyframes()` with computed values (backlog; Chromium's
  property order differs between keyframes of one rule).
- Next: feature 4a (paint-only frames).

## 2026-11-21: M13 feature 3b, CSS animations run

- ADR 0044, section 15. Each document has a `DocumentAnimations` with
  the records of its animations. The cascade computes an element's
  style once from its declarations and again with the values of its
  animations, so `em`, `var()` and `currentcolor` in keyframes and the
  inheritance of animated values work as in Chromium.
- The rendering update advances the timeline, also without scripts.
  Headless runs update only at the event times of the animations (10 s
  of an infinite 1 s animation cost 11 updates); the GUI updates at
  each frame, or at each step of a `steps()` animation.
- Scripts get `getAnimations()`, `play()`, `pause()`, `currentTime` and
  the keyframe effect, enough for the probe rows that seek. All of them
  pass, except the events, promises, `cancel()` and `finish()` of
  feature 3c and the transitions of feature 5.
- A probe case measured that Chromium gives a `steps()` keyframe easing
  the left limit in the before phase, but not in the after phase.
- The comparisons and the snapshot run with `--animations off`, as
  Chromium's references do, and give the same numbers as before. With
  animations on, one videojs frame costs 32 ms, 30 of them raster:
  features 4a and 4b are for that.
- The review found three costs that grew with the page: the matching of
  an element's names to its records (50,000 names: 26 s), a scan of all
  records for each task (20,000 animations and 20,000 timers: 19 s), and
  `element.getAnimations()` (20,000 calls: 2.2 s). All are now below
  1 s, with hostile cases.
- The Wikipedia test with scripts began to fail on 2026-11-21, 30 days
  after the capture: the cookie jar compared an expiry that the page
  computed from its fixed clock with the system time. The jar now takes
  the page clock.
- Next: feature 3c (the rest of the API, events, the frame scheduling
  of offscreen boxes).

## 2026-11-21: M13 feature 3a, the model of CSS animations

- The first feature 3a (the values of CSS animations) was too large for
  one session. It is now 3a (the model), 3b (running animations) and 3c
  (the API and frames).
- ADR 0044, section 14. The `animation-*` properties exist: twelve
  longhands, the `animation` and `animation-range` shorthands and the
  `-webkit-` aliases, with the texts of `element.style`, `cssText` and
  `getComputedStyle` that Chromium writes. Chromium's shorthand leaves
  out `animation-composition` but resets the timeline and the range.
- The easing functions, the timing model of Web Animations and the
  `@keyframes` sets are plain functions with unit tests from Chromium's
  rows. The interpolation of computed values covers the table of ADR
  0044 section 4: a matrix pair with percentages is kept until layout
  knows the box, and registered custom properties interpolate by their
  syntax (Tailwind 4 registers its gradient colors, and feature 5 needs
  them).
- The review measured more of Chromium: `@keyframes` inside
  `@container` count, `@-webkit-keyframes` is an alias, offsets are
  `f64`, literals saturate to the `f32` range and `calc(1s/0)` is a
  valid time. The math functions of times now go through the one
  `calc()` parser of the crate, and `@keyframes` rules are shared with
  the sheet instead of copied.
- Nothing runs yet, so no page changed: snapshot and compare are equal,
  the style time is unchanged.
- Next: feature 3b (running animations: records, timeline, the cascade
  input, `getAnimations()`).

## 2026-11-21: M13 feature 2c, text clips and rounded layers

- ADR 0046, section "Feature 2c". `background-clip: text` paints: a
  mask group draws the shapes of the box's text (glyphs, strokes,
  decoration lines), with the text of the descendants that paint in the
  box's layer. The rules come from 60 boxes in Chromium: positioned
  boxes and boxes with an effect leave the mask, and overflow clips of
  descendants do not cut it. The ADR 0046 plan asked for a new raster
  layer kind; the existing mask group already had the work budget and
  the clips.
- Gradients and images were not clipped by rounded corners at all. Now
  they are, with the inner radii for `padding-box` and `content-box`
  and with `corner-shape`. The first version cost 3 ms of raster on
  videojs.org (a clip group around a hero gradient of 1,180 x 570 px);
  only the rows with the corners paint in a group now.
- The player's spinner icons had zero size: a viewport of width 0 got a
  viewBox scale of 0, where Chromium uses no viewBox transform. JS-off
  videojs is at geometry 1.0000 and pixels 0.9999. What remains with
  scripts is the player, which needs media (M14, M15).
- The review found that the text mask counted only glyphs: one
  decoration rectangle per ancestor and fragment let 250 nested boxes
  take 31.5 GB. The lines of all ancestors are now one rectangle per
  line kind, and every shape counts against the bounds: 552 MiB. The
  review also found that the clip group of a rounded box at a
  fractional position blended its first and last row; it is now
  snapped to device pixels as the fills are.
- Next: feature 3a (CSS animations, values).

## 2026-11-21: M13 feature 2b, colors that keep their space

- ADR 0046. Computed `oklch()`, `oklab()`, `lab()`, `lch()` and
  `color()` keep their space and float coordinates, and
  `getComputedStyle` writes them as Chromium does. Tailwind 4 writes
  every color of videojs.org as `oklch()`; feature 3a needs the space to
  interpolate colors in Oklab. Paint stays 8-bit sRGB, and no fixture
  pixel changed.
- New: `font-variant-ligatures`, `font-variant-numeric` and the
  `font-variant` shorthand (OpenType features), `line-break`, the units
  `lh` and `rlh`, and nine properties that parse without a visible
  effect.
- The backlog item "the gradient over the player darkens too early" was
  not about colors. Gradient layers ignored `background-size`,
  `-position` and `-repeat`, so the player's overlay covered the whole
  video. The JS-off pixel score of videojs rises from 0.7481 to
  0.9999.
- The review found that one display item per gradient tile let 60,000
  small boxes take 11.9 GiB. A gradient item now has a tile, and the
  rasterizer repeats it. The review also found that `lh` used the
  parent's line height, `rlh` ignored the root's, and `line-break:
  anywhere` did not break around punctuation and in Japanese text; all
  three now equal Chromium.
- Not done: the paint of `background-clip: text` (feature 2c, with
  gradients clipped by rounded corners and the player's icons), the
  layout of `-webkit-line-clamp` and `subgrid` (backlog; ADR 0046 has
  the plans).
- Next: feature 2c.

## 2026-11-21: M13 feature 2a, static CSS of videojs.org

- ADR 0045. New: `translate`, `rotate`, `scale`, `box-shadow` and
  `text-shadow` (drawn), `text-wrap` with `balance` and `pretty`,
  `-webkit-text-stroke`, `-webkit-text-fill-color`, `isolation`,
  `corner-shape`.
- Shadows are made from the existing filter and clip groups, so the
  rasterizer has no new code. A blur is a `blur()` group; the outer
  shadow is clipped to the outside of the border box.
- `balance` keeps the greedy line count (2 to 6 lines) and breaks where
  the sum of the squared line widths is smallest. `pretty` breaks the
  last four lines again when the last line is one short word. The rules
  are fitted to Chromium's line breaks in 213 paragraph and width pairs;
  they are not Chromium's algorithm.
- The logo had width 0: percentage heights did not resolve in the
  content sizes of a container. Now they resolve against the
  container's definite height.
- The review found that `white-space: normal` lost against an earlier
  `text-wrap: nowrap`. `white-space` is now the shorthand of
  `white-space-collapse` and `text-wrap-mode`, with Chromium 148's
  grammar; no target page changed.
- The review also found that a 1,000 px text stroke on 5,000 words took
  9.4 s. The used width is now at most twice the font size; Chromium
  itself draws no stroke from 8,191 px, and neither does swb. The case
  takes 0.1 s.
- Scores of videojs, JS off: geometry 0.9096 -> 0.9759, pixels 0.7216 ->
  0.7481; JS on: geometry 0.8347 -> 0.8852, pixels 0.9139 -> 0.9529.
  The shadows raise the pixels of github-swb and wikipedia.
- Process: running `just check` in the main checkout while the
  implementer built in its worktree filled the disk twice. Builds now
  run in one tree at a time.
- Next: feature 2b (the other static CSS, colors that keep their space).

## 2026-11-20: Next target videojs.org; plan of M13 to M15

- The owner chose the front page of videojs.org: CSS transitions and
  animations, audio and video playback (ground rules, 2026-11-20).
- First look with `curl`: the hero is a Video.js 10 player that plays a
  Mux HLS stream (fragmented MP4 segments of 4 s, about 36 s, 8
  renditions from 360p to 2160p, H.264 High profile with B-frames, AAC-LC
  in separate audio renditions) with hls.js over Media Source
  Extensions. hls.js runs its transmuxer in a `Worker` when one exists,
  so the M12 stand-in would stop it. A metadata track gives the timeline
  thumbnails. The style sheets have 9 `@keyframes` and about 170
  transition declarations.
- Playwright's Chromium 148 decodes H.264 and AAC, so the references can
  include video frames. It also answers "maybe" to `canPlayType` for
  HLS; the page does not ask.
- FFmpeg's own H.264 and AAC decoders are LGPL (FFmpeg's `LICENSE.md`
  lists its GPL parts: filters, some x86 code, external encoders such as
  x264), so a static build without GPL parts is LGPL-2.1 or later.
- Plan: M13 CSS transitions and animations, M14 media playback, M15 the
  player (roadmap).
- M13 step 1, the diagnosis (`docs/videojs-diagnosis.md`): fixtures and
  references with JS off and on, seven step groups, four probe files
  (three equal Chromium runs each), the probe flag `animations`, the
  tools `animation-survey` and `animation-cpu`, the GUI trace
  `videojs-page`. swb already runs the page and its step groups without
  a console error and with Chromium's state records. The gaps: static
  CSS (29 properties, more than the five of the first look; `text-wrap`
  changes the hero title), the logo (an inline SVG with width 0), the
  animation APIs, and the cost of a frame (30 ms for a repaint of the
  hero).
- The references turn animations off with a style sheet that the tools
  inject after the load, not with Playwright's flag. Feature 3 adds a
  swb option with the same effect from the start of the document, so the
  other targets' scores do not depend on the animation code.
- Plan changes: static CSS in two features (2a, 2b); the cost of a frame
  before the transitions.
- M13 step 2: ADR 0044 (CSS animations and transitions), accepted. The
  model lives in the style crate, one per document; the timeline
  advances in a new step of the rendering update, also with JavaScript
  off; animated values enter the compute step of the cascade. 18 new
  probe cases measure interpolation (Chromium's 2D matrix decomposition
  matches the 3D algorithm of Transforms 2 reduced to 2D, not the 2D
  algorithm of Transforms 1), easing precision (exact to 6 digits for
  any duration), the event order (code point order of the property
  names) and the script overrides. Headless mode updates animations only
  at their event times; the GUI asks for frames only for visible,
  changing animations, and a `steps()` animation only at its steps.
  Paint-only frames keep the layout; damage rectangles come from a diff
  of display lists.
- Decided by the orchestrator: computed `oklch()` and the other
  non-legacy colors keep their space (feature 2b). Tailwind 4 writes all
  colors as `oklch()`, and Chromium mixes them in Oklab. Features 3 and 4
  split into 3a/3b and 4a/4b.
- Next: feature 2a (running), then 2b.

## 2026-11-19: README and CI

- The README starts with a CI badge, a screenshot and the quick start;
  the status section is short and points to the targets, the roadmap and
  this log.
- CI on `main` had failed since 2026-10-22, each time at the first
  failing test binary, so later failures stayed hidden. A run like
  CI (a clean worktree without `fixtures/js/`, `--no-fail-fast`) and runs
  of the frame tests on one CPU core found two causes:
  - `restyle_oracle.rs`: the JS-fixture test asserted that the oracle
    ran, also when no fixture loaded. It now skips without fixtures; the
    page-fixture test fails if one of its fixtures is missing.
  - Seven `msg-*` cases of `tools/probes/web-frames.json` posted messages
    to a frame and then navigated it to `peer.html`, which the test
    server answered at once from another thread. When that thread won,
    swb committed the navigation before the message tasks (HTML allows
    both orders: different task sources). `peer.html` now has a delay of
    100 ms in these cases; Chromium's values with the delay are
    unchanged (three equal runs), and 6 runs on one core pass.
- Casablanca (`builtins_date.rs`) had failed on CI before; the skip for
  newer tzdata already fixed it.

## 2026-11-19: M12 maintenance; end of M12

- Two read-only reviews found 39 clean-ups and no bug or dead code; 34
  are applied. Most are duplicates that two parts of one feature made:
  the probe-case harness of three automation tests, the helpers of the
  OSM and GitHub records tools, the "rounded corner" test in five places
  with two meanings. The largest paint files lost their blend, group,
  background and resize-handle code to their own modules.
- The rasterizer now treats a corner with one zero radius as square, as
  the display list builder and the spec already did; no page of the set
  has such a corner, and the snapshot is identical.
- M12 is done: the OpenStreetMap target works with JavaScript on and off
  (roadmap "What works means", items 1 to 14), with one pixel departure
  in the exit test. Next: the owner chooses the next milestone.

## 2026-11-19: M12 feature 5: exit measurement and the cost of blend groups

- The exit items are met: swb reaches `load` in 0.20 s against a budget
  of 0.40 s (Chromium's jitless task 0.129 s); JavaScript off scores
  1.0000 / 0.9993.
- `gui-latency --urls` reads the page URL during a GUI trace. In the
  `osm-map` trace each drag moves the map by exactly the drag vector. The
  wheel notches, run as steps, give Chromium's zoom and center. A first
  Chromium run disagreed only because `replay` pauses 600 ms between
  steps, which turned the burst into separate notches.
- The measurement found a regression from feature 4: Leaflet's CSS gives
  each tile `mix-blend-mode: plus-lighter`. Once swb honoured it, each tile
  became a layer and the tile pane an isolating layer, and a frame took
  17.9 ms instead of 9.5 ms. Two fast paths fix it: a blend group of one
  image draws the image directly with the blend operator, and a layer of
  opacity 1 is composited by rows. A frame now takes 8.8 ms. The feature
  3 build was the baseline that showed the regression; the M11 latency
  targets alone would not have, since 38 ms is under the 50 ms goal.
- Review: the fast paths match the layer path in 20 more cases. Fixed: a
  mostly translucent layer drawn by runs was slower than one draw (it now
  falls back), a URL read without an answer hung the tool (10 s timeout).
- Next: the end-of-milestone maintenance.

## 2026-11-19: M12 feature 4: the OpenStreetMap exit test, blend modes and rounded borders

- `crates/automation/tests/osm_zagreb.rs` runs the load and the 60 step
  groups in one page and compares them with Chromium without WebGL in
  all groups: with WebGL the layer thumbnails differ from group 29 on,
  not only from the Transport Map group. `swbtools replay
  --chromium-arg=ARG` passes the flag. `swb --steps` takes Playwright's
  `:visible` and `>> nth=N`, so the step file needs no translation.
- The first version passed at once and could not fail: it chose its pixel
  points where swb already equalled Chromium, and its records had no
  rectangles. The review found three swb bugs that it missed. The test
  now compares the rectangles of the visible elements (0.1 px), the
  outline paths (1 px), the console by counts, and pixel points chosen
  from Chromium's screenshots alone. Without its departures list it
  reported about 620 problems per sequence.
- In Chromium without WebGL, the Transport Map click leaves the map
  without tiles for all later groups. A second test runs the steps
  without that group, so search, query, directions, the object pages,
  History and Export are checked on a map with tiles. History's changeset
  list loads in this sequence, so the live request that the owner
  approved for it was not needed.
- Fixes, each measured in Chromium first: a float with a negative margin
  box no longer makes a line's intrinsic width smaller (checkbox labels
  wrapped); a transparent border side keeps its corner and the join of
  two sides stays straight (Bootstrap's spinner is a "C"); rounded boxes
  snap to device pixels; partly rounded borders paint side by side and
  the background stays inside opaque borders (the pagination);
  `mix-blend-mode` (the "(i)" icons use `difference`); the `resize`
  property and the text area's resize handle. ADR 0043. A rounded
  `overflow` clip, which swb draws as a layer, must not isolate a blend:
  without that rule the icons stayed white.
- One departure is left: the "+" glyph of the zoom button (icon-font
  rasterization, 13 levels). JS on pixels 0.9977 -> 0.9982, JS off
  0.9992 -> 0.9993; the other targets keep or raise their scores.
- Review: no panic or runaway cost on stress pages. It found four cases
  where the new blend did not match Chromium: a box with a rotate or
  scale transform (the blend group sat inside the transparent transform
  layer), a blend together with `backdrop-filter`, a blended box in an
  iframe (a frame document is an isolated group), and SVG elements. Fixed
  and measured, with a test for the rounded-clip rule and two hostile
  cases.
- Next: feature 5, JS off and the exit measurement, then the
  end-of-milestone maintenance.

## 2026-11-18: M12 feature 3: hover after layout, SVG symbols, completions after a frame

- swb updated `:hover` only when the pointer moved. Chromium hit-tests a
  still pointer again in the next frame after the content under it
  changes, also after a scroll, and sends the boundary events without
  `mousemove`. `Page::refresh_hover` is now the first step of each
  rendering update and runs only after a change that can move the hit
  result. Bootstrap's tooltip after a panel closes now shows (groups 29,
  31, 36, 37). Cost: the GitHub wheel-to-frame p90 went from 16 to
  26–28 ms (target 50), because the hover now follows the scroll.
- The hover circle of groups 48 to 60 was still missing. Its cause was
  timing, not hover. Turbo changes the sidebar in three steps around a
  `fetch`. In Chromium a frame runs between the request and the response,
  and its layout moves another link under the pointer. In virtual time
  the replayed response arrived at once. Chromium measurement: a request
  that a click starts completes after exactly one frame in every run,
  while one from a timer or the parser gets 0 or 1. swb now holds the
  completion of a request started during an input event until the next
  rendering update (virtual time, after `load`).
- The directions panel: the step icons are `<use>` of a `<symbol>`,
  which drew nothing; a symbol instance is now a viewport. The pins
  already drew, but under the inputs: their container is a grid item
  with `z-index: 0`, and swb applied `z-index` only to positioned boxes.
  The "OSRM" select had two chevrons because swb had no `appearance`
  property. The gloss of the pins needs SVG gradients (backlog).
- Results: the records of all 60 groups equal Chromium without WebGL in
  every field. The other targets keep their scores, and the JS-off
  snapshot is identical.
- Review: no panic or hang. It found that `appearance` did not match
  Chromium (initial value, compat keywords, the CSSOM alias, the name
  list) and that `transform`, `x` and `y` on a symbol and some invalid
  sizes drew differently. Fixed and measured with two probe files.
- Next: feature 4, the exit test `osm_zagreb.rs`.

## 2026-11-18: M12 feature 2: small gaps and a `Worker` stand-in

- The OSM page now runs without the stub: `Worker` exists and accepts
  messages but runs no script (a `warn!` once per document); `postMessage`
  still serializes its message and detaches the transfer list, so the
  errors are Chromium's. No `SharedWorker`: Craigslist keeps its legacy
  path. GitHub no longer logs that it has no `Worker`, as in Chromium; the
  other targets keep their scores and consoles.
- `Attr` is a `Node` without being a node of the arena: the generated glue
  of a `Node` member raises an internal exception for an `Attr`, and
  `glue::run` answers the member in `dom/attr_node.rs`. A new `NodeData`
  variant would have touched every exhaustive match in the DOM, style,
  layout and the serializers. Bootstrap's tooltips now show.
- `getContext` returns null for every id. Null alone was not enough for
  OSM: MapLibre builds its error message from the type of the
  `webglcontextcreationerror` event, and OSM parses that message as JSON.
  swb fires the event first, and OSM then behaves as in Chromium without
  WebGL.
- `ImageData` with Chromium's size errors; swb asks the script heap
  before it allocates the pixels. The GIF without a color table decodes
  (Chromium draws its pixels black; Leaflet's empty frame is transparent).
  A focused text field scrolls to its caret only after a user action: a
  script that sets `value` keeps the scroll, as in Chromium.
- Results: geometry 1.0000, pixels 0.9977 on the original fixture; the 60
  groups equal Chromium without WebGL except the hover after a layout
  change (groups 29, 31, 36, 37 and 48 to 60), which is the next feature.
  New tests: `osm_gaps.rs` (14 probe cases), `osm_gaps_limits.rs`, three
  hostile cases.
- Review: no blocking bug. Fixed: the argument count of the `Node`
  operations of an `Attr`, `compareDocumentPosition` of attributes on two
  elements, `ImageData` read a redefinable `length` property, and a GIF
  without a color table with broken data decoded as transparent instead of
  failing. The rest is in the backlog.
- The roadmap numbers the remaining M12 features 2 to 5, as the commits
  do. Next: feature 3, pointer events after a layout change and SVG
  `<use>`.

## 2026-11-18: M12 feature 1: diagnosis and tools (OpenStreetMap)

- Recording: the site's sidebar calls are `POST`s with the page's CSRF
  token, which the server checks against the session cookie of the same
  visit, so the steps cannot be added to an old capture. New `capture --js
  URL NAME --steps FILE`: one live visit records the load and the 60 step
  groups of items 3 to 12 (403 responses, all `POST`s answered 200), with
  a cap on responses (`--max-responses`, 1000). Three live runs; the
  fixes between them: selectors that matched hidden duplicates, an
  Overpass query repeated within a minute (429), and the route moving the
  map for the groups after it. `capture` now keeps the URL fragment.
- The two "Query features" `POST`s go to one URL with different bodies.
  The manifest has a new optional field `request_body` (a hash of the
  body), written only for such groups; Rust and Python read it the same
  way (the review found a malformed value, an empty body and a tie in the
  replay-pattern fallback treated differently, now fixed and tested on
  both sides). A recorded response no longer removes the entry without a
  hash of the same URL.
- Chromium's replay: the 60 groups give equal records in two runs; items
  1 to 12 work. JS off (`fixtures/pages/osm-zagreb`): geometry 1.0000,
  pixels 0.9992.
- swb (report `docs/osm-diagnosis.md`): only `new Worker` stops the page.
  With a `Worker` stub the first view equals Chromium's and all 60 groups
  run in one `swb --headless` run (new `screenshot` step), 5 to 10 s. The
  records equal Chromium's except a Bootstrap tooltip (`Attr` is not a
  `Node` in swb) and one hover highlight (no mouse events when the content
  under a still pointer changes). The Transport Map is a vector map: its
  click breaks the layer panel, as in Chromium without WebGL. The page
  parses no XML (the API answers JSON) and awaits no worker answer.
- Owner decisions: five raster maps in item 4, with the Transport Map
  failing as in Chromium without WebGL; dedicated workers and XML
  documents leave M12; the exit test compares pixels only with the layer
  panel closed. M12 now has four features and no ADR.
- Budget on an idle machine: 3 x 0.142 s + 0.012 s = 0.44 s (0.73 s under
  a load of 16 from another program: the task time follows the load).
  swb reaches `load` in 0.21 s. GUI trace `osm-map`: pointer move to frame
  p90 13 ms. Probe files for workers (16 cases), XML (10) and the small
  gaps (10).

Next: step 3, feature 1: the small gaps and the `Worker` stand-in.

## 2026-11-17: M12 plan: OpenStreetMap

- The owner chose the next target: the OpenStreetMap map of Zagreb's
  central square (zoom 16, with a marker), logged out, with JavaScript on
  and off. The vector maps (WebGL) are out; search, directions, "Query
  features" and the object pages are in, with recorded answers.
- First analysis on a local capture (`fixtures/js/osm-zagreb`): the main
  script stops at the missing `Worker` (MapLibre makes its worker pool
  while the script runs), so swb shows the header and an empty map
  (geometry 0.40, pixels 0.46). With a `Worker` stub in a copy of the
  fixture, the first view matches Chromium (geometry 1.0000, pixels
  0.9977), and the zoom button and a drag work. Other gaps: `ImageData`,
  XML documents (the "Map Data" overlay and the object pages), a GIF
  without a color table, a `TypeError` after the zoom click.
- `swbtools capture` drops the URL fragment, so the replayed page opened
  at another zoom without tiles; the fragment was added to the fixture by
  hand, and feature 1 fixes the tool.
- Plan (roadmap, M12): diagnosis and the recording of the interaction
  steps; ADRs for workers and XML documents; dedicated workers; small
  gaps; the map; XML documents; the sidebar; JS off; exit and
  maintenance. targets.md has the new row; ground-rules.md the owner's
  decisions.

Next: feature 1, the diagnosis.

## 2026-11-17: M11 maintenance; end of M11

- Two read-only reviewers (the css and style crates; the engine, the GUI,
  the tests, the tools and the docs) listed 33 items and no bug. I chose
  29; one implementer session applied 28 of them without a change of
  behaviour:
  - Duplicates: one engine function for the targeted restyles after state
    and DOM changes (`run_targeted`; the differences of the DOM path stay:
    the form refresh, the kept layout, its counters and log texts);
    `Change::target()` for the three journal drains; `FullReason` instead
    of a second enum for the DOM fallbacks; `FrameKey` holds the
    composer's `ToolbarKey`; shared test helpers for seven cascade test
    files and four engine tests.
  - Names and parameters: `RestyleInputs` replaces five of the nine
    parameters of `restyle_states` and `restyle_targeted`; `StateRestyles`
    is `RestylePaths` (it counts the DOM restyles too; JSON keys
    unchanged); the test-only items of the selector analysis are private.
  - Docs: ADR 0041's implementation notes use the names of ADR 0042;
    testing.md lists the DOM restyle, pseudo-element and frame tests;
    performance.md lists the restyle keys of feature 6, and the `perf`
    table shows its two fallbacks.
- Skipped: `same_result` through `first_difference`; they differ in two
  cases (trailing empty slots, empty pseudo-element entries), and the
  merge would make the oracles weaker.
- Proof of no behaviour change: JS-off snapshot identical (370 files);
  `compare --all --js` as at feature 7 (Ars Technica gives pixels 0.9901
  or 0.9891 from run to run with both binaries); hostile set 524 of 525
  (the known `nest-div-100000`); `--bench` hover change on GitHub with
  JavaScript 16.5 ms (16.6 ms before).
- Backlog: four items of low value (roadmap, "Backlog from M11") and an
  untested suspicion of a reviewer: the state path does not refresh the
  form controls before its targeted restyle.
- README: one line on the speed of hover and clicks.

Next: the owner chooses the next milestone.

## 2026-11-17: M11 feature 7, exit measurement

- The first exit run missed every GUI latency target (GitHub move p90
  674 ms, Ars Technica 895 ms). The log showed why: the long waits were
  pauses in the owner's recorded input, and the events before them
  changed nothing, so the GUI drew no frame for them (correct since
  feature 2). The tool gave them the time to the next input.
- The frame log's batch line now says whether the batch requested a
  frame, and `gui-latency` measures "to frame" only for those events. The
  backlog item of feature 2 is closed.
- Exit: GitHub move p90 35 ms (target 100), wheel 15 to 19 ms (50), press
  at most 36 ms (150); Ars Technica idle CPU 1.5 % (5 %), move p90 49 to
  52 ms (50: at the target; the rest is the raster of the whole page);
  hover change GitHub 17 ms, Ars Technica 15 / 11 ms, Wikipedia 2 ms.
  Scores and the hostile set unchanged.
- A suspected undrawn hover change turned out to be the restyle of the
  next press (a batch line is printed at the end of its batch).
- Next: the end-of-milestone maintenance.

## 2026-11-17: M11 feature 6, restyle of the elements that a DOM change affects

- Decision: after feature 5, a GitHub click still took 168 to 191 ms from
  release to frame in the GUI (target 150 ms). A Code popover click ran
  two to three full restyles of 26 to 28 ms, all after DOM changes
  (attributes and small insertions). Feature 6 was needed.
- ADR 0042 (style invalidation for DOM changes) came first. Feature 5's
  analysis now also gives the dependencies on classes, IDs, attributes,
  `:empty`, structural pseudo-classes and `:has()`; one index serves states
  and the DOM. The drain keeps the old styles aside; the flush restyles the
  elements that the journal's changes can reach, with feature 5's walk.
  `:has()` outside the subject compound, and a dependency in any compound
  of its argument, now get anchors instead of a full restyle (ADR 0041
  revised).
- The layout stays when only attributes that layout does not read changed
  and no computed style changed. A first version left the layout in place
  until the flush, so scripts read old geometry (Wikipedia's JS test); the
  layout is now moved aside at the drain and put back only when no style
  changed.
- A latent gap of feature 5 came out: after the bound of the container
  passes, the targeted pass kept stale query results. It now falls back to
  a full restyle when the old container log does not hold the new sizes.
- GitHub Code popover: the restyles after its DOM changes 78 to 11 ms. GUI
  release to frame median 92 ms on the owner trace (target met); the new
  `github-clicks` trace 178 to 90 ms. GitHub load style 457 to 153 ms.
- Tests: an oracle with random DOM changes on the page fixtures, an oracle
  on a generated page with rules of each selector shape, the engine check
  mode on the JS fixtures' interaction steps. JS-off snapshot identical.
- The review found a stale style that no oracle showed: a class change in
  one task and the removal of the same element in the next lost the old
  class for the removal's lookups. Fixed, with a unit test. The random
  oracles miss such cases because rules without keys restyle the siblings
  anyway (backlog). A race between GUI composition tests (from feature 3)
  failed `just check` once; fixed.
- Next: feature 7 (exit measurement and end-of-milestone maintenance).

## 2026-11-15: M11 feature 5, restyle of the elements that a state change affects

- ADR 0041 (style invalidation for element states) came first. A change
  of hover, active, focus, focus-visible or focus-within now restyles only
  the elements that a selector lets it affect. The analysis follows
  Selectors 4: where the state pseudo-class sits in the selector gives
  the reach (the element, its children or descendants, its following
  siblings and their subtrees, `:has()` anchors), and two keys filter the
  elements. A walk from the root enters only the paths to them, so the
  Bloom filter, tree scopes and query containers are those of a full walk.
  Fallbacks keep the full restyle where the pass cannot be exact.
- Hover change with its render: GitHub 46 to 18 ms, Ars Technica 26 to
  15 ms, Wikipedia 16 to 2 ms (JS off; JS on alike). The style run of a
  GitHub hover change is 1.2 ms; layout and the render remain. In the GUI
  trace of GitHub, style time went from 6.3 s to 0.7 s.
- Oracles compare each targeted restyle with a full one: random changes on
  the page fixtures, and a check mode of the engine (debug builds) on the
  page and JS fixtures. The review found a `use` element that got a style
  on hover but no instance (its icon was not drawn) and a quadratic case
  with many nested roots; both fixed, with tests. One oracle failure on
  the GitHub JS fixture, seen once in 53 runs, is not explained (backlog).
- The owner asked to pause after this feature. Next: feature 6 (restyle
  after DOM changes), only if the click and load numbers stay above their
  targets; then feature 7 (exit measurement and maintenance).

## 2026-11-15: M11 feature 4, cheaper style comparison and pseudo-elements

- A GitHub hover change spent most of its time comparing old and new
  styles (2,131 custom properties per element, SipHash lookups); Ars
  Technica's spent much in the cascade of `::before` and `::after` that
  have no box. Custom-property maps now have a fingerprint, are `Eq`, and
  are interned in a pool seeded from the previous style pass, so the
  comparison of unchanged elements is a pointer check; rules carry a
  `sets_content` flag, and pseudo-elements without one are not cascaded.
- Hover change with its render: GitHub 92 to 41 ms, Ars Technica 38 to 22
  ms, Wikipedia 29 to 13 ms (JS off; JS on alike). Rendering unchanged.
- I took the paint-only item out of the feature: fragments hold their own
  styles, so skipping layout needs a restyle of the fragment tree, for 2
  to 4 ms (backlog).
- Next: feature 5. 82 % of the remaining GitHub style run is selector
  matching over all elements; restyling only the elements that the
  changed state can affect removes it.

## 2026-11-15: M11 feature 3, frame composition in the GUI

- The GUI keeps a page pixmap and a chrome pixmap (toolbar and status
  bubble) between frames, rasterizes the page only when the page changed
  and the toolbar only when its state changed, and converts both into the
  window buffer in one pass, without the blending copy (`draw_pixmap`).
  The status bubble comes and goes without a raster of the page.
- Composition time per frame: 6.8 ms to 0.5 ms at 1280 x 900, 42.6 ms to
  3.4 ms at 5120 x 1400. The latency of a GitHub hover is unchanged (the
  restyle dominates; features 4 and 5).
- Next: feature 4, the cost of the style comparison and of
  pseudo-elements.

## 2026-11-15: M11 feature 2, frame scheduling in the GUI

- The GUI coalesces pointer moves (the page sees the last move of a batch,
  applied before any input whose meaning depends on it, before a redraw
  and at the end of the batch) and draws a frame only when
  `Page::frame_outdated()` or the toolbar's state says so;
  `pre_present_notify` paces frames on Wayland; the window title and cursor
  are set only on change. ADR 0040 is accepted.
- GitHub with the owner's input and JavaScript on: the move reaches the
  frame that shows it at p90 0.71 s instead of 4.0 s, wheel p90 0.23 s
  instead of 1.6 s, CPU 25 % instead of 56 %. Ars Technica without input:
  3 % CPU instead of 95 % (the page's 10 ms timer no longer draws).
- Learned: winit delivers `RedrawRequested` after the turn's window events
  and before `about_to_wait`, so the frame of a turn must apply the pending
  move first, or it shows a stale state and a second frame follows. The
  review found it; an A/B run showed that the tool's "to frame" had counted
  the stale frame (p90 0.49 s reported, 0.71 s true).
- Next: feature 3, the composition of a frame.

## 2026-11-15: M11 plan and feature 1, measurement tools

- The owner reported slow input in the GUI on GitHub and Ars Technica
  (scrolls that lag 4 to 5 s, hover menus and clicks that take seconds,
  100 % CPU). Diagnosis (docs/performance.md, "Interaction in the GUI (M11
  diagnosis)"): headless runs, the GUI on Xvfb with XTest input, a stack
  sampler, and two sessions of the owner recorded on Wayland
  (`WAYLAND_DEBUG=1`). Causes: a hover change restyles and compares every
  element (GitHub: 2,131 custom properties per element make the comparison
  71 % of a change) and often lays out again; the GUI handles every
  pointer move at once, so a batch of moves becomes seconds of work before
  the next frame; the GUI redraws after every task, also when nothing
  changed (Ars Technica's 10 ms timer: up to 95 frames per second, 100 %
  CPU without input); each frame allocates, rasterizes and copies the
  whole window. The owner chose this as M11 (roadmap, "M11: Interaction
  performance"); ADR 0040 (proposed) describes the GUI side.
- Feature 1 (`implementer`): `--bench` interaction stages (hover grid and
  scroll steps, each with its render), a frame log in the GUI
  (`RUST_LOG=swb::gui=debug`, times on `CLOCK_MONOTONIC`), and
  `swbtools gui-latency`: the GUI on a private Xvfb, XTest input through
  `ctypes` (no copyleft Python dependency), traces in `tools/traces/`
  (among them the owner's two sessions, pointer data only). The baseline
  reproduces the diagnosis: a GitHub hover change 93 / 96 ms (JS off / on,
  with the render); the owner's GitHub input with JavaScript on gives a
  move-to-frame p90 of 4.0 s; Ars Technica without input 94 to 95 % CPU
  and 49 frames per second with JavaScript on, 0 with it off. The review
  found that the tool skipped the frame drawn inside an event's own batch
  (winit draws a turn's frame before `about_to_wait`); fixed, and the
  baseline measured again.
- Learned: under X11, winit reports a wheel notch as two wheel events (the
  press and the release of button 4 or 5), so the GUI scrolls twice per
  notch there (backlog; Wayland is not affected). A GUI window that an
  agent opens on the desktop takes the owner's keyboard focus: GUI
  experiments run on Xvfb only.
- Next: feature 2, frame scheduling in the GUI (ADR 0040).

## 2026-11-15: M10 maintenance; end of M10

- Two read-only reviewers (the script layer: `web`, `webidl`, `js*`; the
  rest: DOM, rendering, engine, tools, docs) listed 24 items and no bug. One
  implementer session applied 19 of them (three in part) and I applied two,
  without a change of behaviour:
  - Dead code: the pre-graph module path (`Runtime::eval_module_at` and
    four helpers). Its tests run through the module records with one
    helper (`tests/common::eval_module`); the refusal of requests and
    top-level `await` had no subject left and became a test that they
    parse. `ScriptRuntime::waits_for_style_sheets`, `CE_LATER`.
  - Duplicates: one brand check for generic host data
    (`bindings::glue::generic_data`, about 25 copies); one toggle task for
    popovers and dialogs (`popover::ToggleKind`); one `state::Place`; the
    UTF-16 offset helpers of `Range` and the form controls; the probe rows
    of seven engine tests (`tests/common/probe_rows.rs`); `swbtools`
    writes the five probe case files with one function.
  - Names and splits: `html/selection.rs` is `html/text_selection.rs` (the
    `Selection` API is `selection.rs`); `dom/top_layer/popover.rs`,
    `style/cascade/scoping.rs` and `layout/inline/lines.rs` moved out of
    their large files without a change; the hostile cases of
    `write_cssom_modules.py` are in four modules (516 case names, same
    order).
  - Docs: docs/testing.md lists the tests and probes of M10 that had no
    row, and says why `tools/github_swb_records.py` is not in the package;
    ADR 0035 notes that no probe case waits since 4c.
- README: the rendering and script features of M10, the seven targets and
  GitHub's interactions with JavaScript on. docs/targets.md: GitHub is
  `done`.
- Proof of no behaviour change: JS-off snapshot identical (370 files);
  `compare --all --js` equal to the base (Ars Technica gives pixels 0.9901
  or 0.9891 from run to run with both binaries); hostile set 516 cases, all
  ok except the known `nest-div-100000`; test262 41,842 pass; the
  generated bindings and probe test cases unchanged.
- Skipped: a four-line copy of `ToUint32`; the long functions that the
  review named are under clippy's limit. Left: split
  `hostile_cases/dom.py`; `node_iterator::AwayPointers` as a `Place`; a
  `VmError` brand-check helper for the other 20 copies.

Next: the owner reviews the GitHub target and chooses the next milestone.

## 2026-11-15: M10 4c: custom elements in the parser (feature 4 complete)

- A token sink between html5ever's tokenizer and tree builder reads one
  `Cell` per token. After a tag token for which the tree builder created
  an element with a defined name, it ends the token; html5ever keeps a
  placeholder, and the sink records the insertion and maps the placeholder
  to the element that the constructor returns (ADR 0035 section 8 and "4c
  implementation notes").
- The constructor runs in a task of its own with the
  throw-on-dynamic-markup-insertion counter raised: `write`, `writeln`,
  `open` and `close` throw Chromium's `InvalidStateError` there (`writeln`
  names `write()`, measured). The element sees no attributes and no
  parent; the token's attributes and the insertion follow with
  `attributeChangedCallback` and `connectedCallback`.
- The parser also pauses after a token whose tree changes queued
  reactions. Chromium runs the reactions of the adoption agency's first
  move inside the token; html5ever cannot stop there, so swb runs them
  after it (departure).
- The 4 waiting `parser-sync*` probe cases and 5 new ones match Chromium;
  4 new hostile cases (100,000 parsed custom elements flat and nested, a
  constructor that writes, one that defines and removes elements).
- No target defines an element before its markup: scores, the JS-off
  snapshot and GitHub's DOM are unchanged. The parse without a definition
  costs 0.7 to 1.2 % more (the token sink); totals within 0.15 %.
- The review found a parser panic that existed before 4c: a script that
  adopts an element open in the parser into another document left the
  parser with a handle to the empty comment that the arena keeps in its
  place. The sink now tests for such handles (one flag test while no
  subtree left) and drops what goes into them. Also fixed: the nesting
  limit of parser constructions (44 as in Chromium) and the 0:0 position
  of a thrown primitive or `DOMException`.
- Next: the end-of-milestone maintenance.

## 2026-11-15: M10 9c: GitHub's interaction tests (feature 9 complete)

- With 9a and 9b, items 3 to 8 and 10 of the M10 list equal Chromium's
  replay: the header menus, the Code popover, the branch selector, "Go to
  file", the "..." button, 13 navigations and 75 Tab stops. The page's
  errors are the same three failed fetches in both browsers.
- Three new tests in `github_swb.rs` (interactions 16.5 s, Tab order
  7.2 s, navigation 15.1 s); the records come from three equal Chromium
  runs (`tools/github_swb_records.py`). The departures stated in the tests:
  no `box-shadow`, anchor positioning, the scrollbar width of a scroll
  container, no `Worker`. The header's error state appears at another Tab
  stop in each run of both browsers, so the Tab record is relative to the
  header.
- The intermittent focus on the hidden `More items` button: a style sheet
  that a script added and that was still loading (a lazy chunk the
  fixture lacks) emptied the styles and the layout. Every rectangle was 0,
  the nav's `IntersectionObserver` saw no item fit and showed the button,
  and Tab went to it. Chromium keeps rendering with the sheets it has, so
  now only the parser's `link` elements block rendering. 0 of 15 Tab runs
  fail (before: 4 of 10 under load).
- Scores and the JS-off snapshot unchanged; callgrind within 0.1 %.
- Next: sub-feature 4c (synchronous custom element construction in the
  parser), then the end-of-milestone maintenance.

## 2026-11-14: M10 9b-3: Range contents, createContextualFragment, geometry

- The five contents operations are iterative functions of `swb_dom`:
  they walk the paths of the boundary points below the common ancestor,
  copy the partly contained nodes first, then move runs of children
  level by level. A run of children that leaves runs the live range steps
  once, so a range at the bottom of a 100,000-level chain or over 100,000
  children costs nodes plus boundary points.
- Chromium 148 records the changes in another order than the standard:
  the start's side, the end's side, then the middle; a zero-count replace
  data still records. swb follows Chromium.
- After a contents operation moved the selection's range, Chromium's
  selection reports `Range` and `forward` until its next change (the
  `deleteFromDocument` quirk, also after `extractContents`). swb does the
  same.
- `createContextualFragment` parses in the context of the start's element
  and leaves the fragment's scripts runnable; its custom elements are
  upgraded at creation.
- Range geometry comes from the engine's boxes and text fragments, one
  rectangle per line; empty parts, line ends and preserved line breaks
  give rectangles of width 0, which `getBoundingClientRect` leaves out
  (measured).
- 6 new probe cases; every row equals Chromium's except `Range.expand`
  (absent). The review found three geometry differences (a rotated line,
  an empty preserved line, a collapsed space before `<br>`), now fixed
  with a seventh probe case. swb blurs a focused element in the removed
  contents before the walk, Chromium during it: a departure.
- Two `LATER` rows of `css_small_features.rs` that waited for
  `createRange` now match. Scores and the JS-off snapshot unchanged;
  callgrind within 0.02 %.
- Next: 9c, the interaction test of GitHub.

## 2026-11-14: M10 9b-2: Selection

- The document's selection is one live range entry in the arena, with
  its direction, a generation, a "changed" flag and the text control that
  owns it. The engine's `DocumentState::selection` is gone: gestures
  write the DOM state, and the highlight and copy read boundary points
  through keys over a shadow-including tree order. The display list is
  rebuilt when the selection generation changes the visible selection, so
  a script's selection repaints without a DOM change.
- `Selection` and `getSelection` (an own property of the window, and on
  `Document.prototype`); `selectionchange` at the document shares the
  queue of the text controls' events, so it coalesces as in Chromium.
- 7 new probe cases (31 in total), three equal runs each:
  - `containsNode`: Chromium answers from the caret positions that show
    the selection, not from the DOM range. swb models this in
    `ranges/visual.rs`; the model fits all 50 measured rows.
  - Decision 5: a script's change while a text control has the focus
    sets the control's selection to 0,0 and ends its ownership; the
    focus stays. The runs were equal, so swb follows Chromium.
  - Frames: a click into a frame keeps the parent's selection unless the
    selection contains the `iframe`; then it collapses before it.
- Gestures now match Chromium: select all ends at `(body, childCount)`; a
  click below the content puts the caret there; copied text keeps the
  spaces around form controls.
- The review found that a `getRangeAt` during a drag (which renames the
  selection's entry) restarted the drag; the drag now compares a count of
  replacements. A queue full of `select` events no longer drops the
  document's `selectionchange`.
- Scores and the JS-off snapshot unchanged; callgrind JS off within
  0.06 %; GitHub JS on final DOM 1.24 to 1.27 s (budget 1.514 s). GitHub's
  clicks log no `getSelection` error.
- Next: 9b-3, the contents operations, `createContextualFragment` and the
  range geometry.

## 2026-11-14: M10 9b-1: live ranges

- ADR 0039 (Range and Selection): boundary points live in the arena as
  plain data, in UTF-8 bytes; one selection per document, owned by the
  DOM; three sub-features (9b-1 live ranges, 9b-2 `Selection` and the
  native tie, 9b-3 the contents operations and the geometry).
- Chromium 148, 85 probe cases in two files: in 46 kinds of DOM change,
  Chromium follows the standard's live range steps. Departures: offsets
  inside a surrogate pair, and `Attr` is no node.
- 9b-1 adds `AbstractRange`, `StaticRange`, `Range` without the contents
  operations and the geometry, and `document.createRange`. The DOM change
  functions run the steps; an arena without ranges pays one `Option`
  test. `splitText` moved into `swb_dom`. The removal search is shared
  with `NodeIterator`.
- The review measured quadratic work inside one native call: 20,000
  children and 20,000 ranges, then `textContent = ''`, took 9.1 s. The
  time limit is checked only between native calls. Batched changes now
  run the steps once per batch: "replace all", a fragment's insertion and
  removal. `normalize` collects its steps per parent in old indices and
  maps every boundary point at a parent in one pass. Five hostile cases at
  100,000 went from more than 40 s (killed) to 0.85 to 1.26 s.
- Scores and the JS-off snapshot unchanged; callgrind JS off within
  0.05 %. GitHub's `getSelection` error on each click stays until 9b-2.
- Next: 9b-2, `Selection`, `getSelection` and `selectionchange`, tied to
  the native text selection.

## 2026-11-14: M10 9a: TreeWalker and ariaNotify

- Diagnosis of feature 9: the header menus, the "..." button, the
  navigations and the Tab order already equal Chromium's replay. Two
  missing APIs broke the rest: `createTreeWalker` in the focus code of
  the React app (React Router then replaced the whole app, so no overlay
  opened) and `getSelection` in a click listener (an error on every
  click).
- 9a adds `document.createTreeWalker` and `TreeWalker` without an arena
  entry (the root as a host word, the current node as a document key and
  node id, the filter traced). Chromium 148's `nextNode` returns `null`
  when the current node is outside the root's tree; the standard filters
  the same node for ever. swb follows Chromium.
- Chromium 148 has native no-op `ariaNotify`; without it GitHub's
  polyfill added a `live-region-<uuid>` element. swb now has the no-op.
- The Code popover, the branch selector and the file finder open as in
  Chromium. Scores and the JS-off snapshot unchanged; callgrind within
  0.02 %. The review found a test gap (a walker after its filter threw),
  now covered.
- Next: 9b, live `Range` and `Selection` (ADR first).

## 2026-11-14: M10 8b: GitHub first-view test; feature 8 complete

- `crates/automation/tests/github_swb.rs` compares GitHub's first view
  with JavaScript on against Chromium's record: rectangles and texts of
  the header, the repository header, the branch bar, the latest-commit
  line, the 21 file rows and the sidebar, the hydration state of the 5
  React islands (element and React fiber counts), 42 pixel points, the
  console and the 8 `fetch` calls. `github.rs` keeps the platform checks
  and the relative times.
- Rectangles compare within 1 px: with 3 px (as in `bbc.rs`) the test did
  not catch an undone 8a fix. Mutations of the page's CSS, its import map
  and swb's line alignment fail the test.
- Time (release, median of 7): `load` 0.597 s, final DOM 1.198 s (budget
  1.514 s).
- Found: the avatars' rounded corners and the `box-shadow` line under the
  tabs are missing (backlog).
- Next: feature 9, the interactions (items 3 to 8 and 10).

## 2026-11-14: M10 8a: line-relative alignment, breaks around atomic inlines

- Diagnosis of feature 8: with features 1 to 7, GitHub's page works with
  JavaScript on. The DOM after the load equals Chromium's replay, the
  React islands hydrate, the fetches render, the console is empty and the
  relative times match. All differing boxes came from two inline layout
  bugs, which 8a fixes. The integration test is 8b.
- `vertical-align: top` and `bottom` (CSS 2.2 §10.8.1; a known failure
  since M0): a line with such boxes is built twice. The rules come from
  Chromium 148: the tallest line-relative box grows the line box away from
  its edge, the first of equal heights counts, and a box inside a shifted
  inline box moves with that box, even out of the line box.
- The `white-space` of an atomic inline's parent decides whether the line
  breaks at its edges, and the start of an isolated box (`li`, `bdi`,
  `dir`) after an atomic inline in text that wraps is an opportunity.
  GitHub's language list wraps as in Chromium. The review found one
  regression (an atomic inline in a `nowrap` box before an isolated box)
  and added 45 probe cases; 115 cases match Chromium.
- GitHub: geometry 1.0 with JavaScript on and off (0.92 and 0.91
  before), pixels 0.9980 and 0.9975. Other targets unchanged; the JS-off
  snapshot changes only GitHub and the layout test. GitHub JS on: `load`
  0.588 s, final DOM 1.184 s; new budget 1.514 s (measured on an idle
  machine). After `load`, swb spends 404 ms in 16 whole-document style
  flushes (backlog: incremental restyle).
- Next: 8b, the integration test `github_swb.rs`.

## 2026-11-14: M10 7b: small CSS features; feature 7 complete

- `@property` (a registry in the cascade, `CSSPropertyRule`),
  `color-mix()` as float colors and mixes that follow `currentcolor`,
  `field-sizing: content`, `content-visibility` as a property, and the
  formatting context, stacking context, containing block and clip of
  `contain: layout` and `paint`. Decisions in ADR 0038 section "7b"; 196
  probe cases against Chromium 148.
- `content-visibility: auto` gets containment but does not skip
  off-screen boxes: GitHub's JS-off page has no `auto` element, so skipping
  cannot change a score. Chromium computes relevance only after the first
  frame.
- `Color` stays `Copy` and 8 bytes: float colors and mixes live in a
  process-wide table. The review filled it from one page (1.1 million
  mixes in 6 s of script); now a full table gives 8-bit colors, and only
  a mix with `currentcolor` fails. A table per document is backlog.
- The review also found 31.7 GB of memory for 10,000 `@property` rules
  and 50,000 elements that each declare a custom property: each map
  copied all initial values. A registered property that is missing from
  a map now has its initial value. The older cost (each declaring element
  copies its parent's whole map) is backlog.
- The cascade visits only the longhands that have a winner (a bitset).
  Callgrind JS off against 581abaa: Wikipedia −1.48 %, Ars Technica
  −0.37 %, BBC −0.04 %. Scores and the JS-off snapshot unchanged; GitHub
  JS on `load` 0.615 s.
- Next: feature 8, the first view of GitHub with JavaScript on.

## 2026-11-14: M10 7a: container queries

- Feature 7 is split: 7a `@container` (ADR 0038), 7b the other small CSS
  features. `@container` with names and the size features in the range
  syntax, `container-type`, `container-name`, `container`, the `cq*`
  units and `CSSContainerRule`. The query container lookup follows
  Chromium 148 (42 probe cases): the nearest flat tree ancestor with the
  name whose type supports every queried axis; a container without a
  usable box shadows the outer ones; an unknown feature makes the query
  false; names are not scoped by tree.
- Style and layout stay two whole-document stages. Style uses the
  container sizes of the last layout; after layout, if a query result or
  a unit changed, both run again, at most 4 extra times per flush. The
  first rendering of a page whose queries are true at the real size costs
  one extra pass; no target page needs one. `getComputedStyle` of an
  element inside a container forces a layout.
- `container-type` and `contain: size`, `inline-size` and `strict` now act
  in layout (an empty box's intrinsic sizes and auto height, or
  `contain-intrinsic-size`); only `container-type` makes an independent
  formatting context.
- The review found three bugs, all measured: the first version gave
  `contain: size` alone a formatting context (a regression: margins no
  longer collapsed through it); a `cq` value in a custom property of an
  ancestor's `style` attribute resolved against the viewport; some query
  edges of a container of height 0 (`(aspect-ratio)`, `calc(1px / 0)`,
  `lh`) differed.
- Scores unchanged JS on and off; the JS-off snapshot changes only GitHub
  at 700x900 (the repository tabs lose their icons under 48rem, as in
  Chromium); callgrind +0.20 % (Wikipedia), +0.07 % (Ars Technica),
  +0.01 % (BBC); one extra pass costs 28.6 ms on GitHub (JS on).
- Next: 7b (`@property`, `field-sizing`, `color-mix()` with
  `currentcolor`, the computed value of `content-visibility`).

## 2026-11-14: M10 6e: modal inertness; feature 6 complete

- While a modal dialog is in the top layer, everything outside it is
  inert: no hit, focus, Tab stop, `:hover`, `:active` or selection, and an
  inert `iframe` gets no input. One inherited style flag (`modal_inert`,
  set at the root and cleared at the dialog) serves the hit regions, SVG
  hit shapes, frames and selectable text; focus reads the DOM
  (`Document::is_modal_inert`). Hits outside the dialog fall to its
  backdrop, whose element is the dialog, so `elementFromPoint`,
  `elementsFromPoint`, `:hover` and `:active` needed no code.
- Found in Chromium: a click on the text, padding or backdrop of any open
  dialog (also a non-modal one, also a `<dialog popover>`) focuses the
  dialog if no control is nearer; Tab under a modal dialog leaves the
  document after the dialog's last control, and Shift+Tab enters at the
  last. A dialog that shows as a popover is displayed (the UA rule had hid
  it).
- The review found two bugs, both measured: a press on a dialog's text or
  backdrop fired no `selectstart`, and a click on a `<dialog popover>` did
  not focus it. Also: the blocking dialog is kept per top-layer change
  (O(1) to read), one `is_open_dialog`, a focus test that could not fail.
- 44 new probe cases; all `inert-*` rows run except `inert-selection` (no
  `getSelection`); 2 departures (`interactivity`). Targets unchanged;
  JS-off snapshot identical; callgrind +0.03 % at most; GitHub `load`
  0.464 s. A modal dialog over 100,000 buttons takes 16.8 s for 30 Tab
  presses and 30 clicks, nearly all of it the older whole-document restyle
  at each focus change.
- Feature 6 (popover, dialog, top layer) is complete. Next: feature 7
  (smaller CSS features).

## 2026-11-14: M10 6d: dialogs

- `HTMLDialogElement` (`show`, `showModal`, `close`, `requestClose`,
  `returnValue`, `closedBy`) on the same algorithms and host trait as
  popovers. Modal dialogs enter the top layer with their `::backdrop`;
  `method=dialog` closes the dialog with JavaScript on and off.
- Close watchers: each dialog that a script opens gets one; `closedby`
  decides at the request. `cancel` is cancelable by the standard's rule.
  The measured `xo-escape-cancel-click-between` needs the standard's step
  that lowers the allowed number of groups after each request (6c lacked
  it). Chromium skips that step at an Escape with nothing open, so swb
  does too (a departure from the standard).
- The review found three bugs, all measured: the step above at an empty
  Escape; a `cancel` listener that removes or reopens its dialog, or calls
  `requestClose()` again, still got the dialog closed (fixed with a serial
  per watcher); a dialog that is not rendered took the focus. Also fixed:
  `returnValue` goes with an adopted dialog.
- Found in Chromium: `requestSubmit()` of a dialog form without a
  submitter sets `returnValue` to `""`; a dialog with nothing focusable
  focuses itself; a dialog that is not rendered blurs the focused element.
- All dialog probe rows and the 9 modal layout cases run; 2 departures.
  Targets unchanged; JS-off snapshot identical; callgrind -0.07 % to 0 %.
- Next: 6e (modal inertness).

## 2026-11-13: M10 6c: popover interaction

- Light dismiss at `pointerdown` and `pointerup`, close watchers in groups
  with HTML's allowed number of groups, and Escape in the key default,
  with JavaScript on and off. The groups count the user activations of
  the frame tree; Escape, a move and a wheel are no activation (measured).
- Invokers work without scripts: `swb_dom::with_invoker` is the one rule
  for the script path and the engine's click path (invoker in a link,
  above a label, a control inside the invoker). A showing popover follows
  its invoker in the Tab order; focus returns to the previously focused
  element at hide.
- A first test run of the Tab order looped without end for invokers inside
  each other's popovers and took 117 GB of memory; the OOM killer stopped
  the owner's terminal. Each popover is now visited once, and test
  binaries run under a memory limit (85c2c4e).
- From the review: a frame keeps its activation through a navigation to
  the same site, and the new document reads it (swb cleared it by origin
  and the document read nothing); one Tab press computes the popover
  scopes once with shared ancestor climbs (+0.35 s per Tab at 10,000
  nested popovers, gone; the remaining 0.85 s is restyle and relayout,
  older than 6c).
- 100 new probe cases; 3 departures. GitHub: the click on "..." hides the
  hover tooltip by light dismiss. Targets unchanged; JS-off snapshot
  identical; callgrind +0.04 % at most.
- Next: 6d (dialogs).

## 2026-11-13: M10 6b: the top layer renders

- A top-layer element leaves its place in the box tree. If the walk
  reaches it there, its `::backdrop` box and its own box become children
  of the initial containing block, laid out against the ICB (`absolute`)
  or the viewport (`fixed`) and painted after the root stacking context
  in layer order, without the clips, transforms and groups of its
  ancestors. `z-index` does not change that order. Hit testing needed no
  new code.
- `::backdrop` is a styled pseudo-element that inherits from its
  element; `overlay` computes; in the top layer `position: static` and
  `relative` compute to `absolute` and `display: contents` to `block`.
  Chromium 148 answers in new probe cases: the UA's backdrop rules apply
  only in the top layer; the static position is the origin, also inside
  a positioned ancestor; an absolutely positioned top-layer box extends
  the scrollable area, a fixed one does not; a popover in fallback
  content or in a closed `details` renders nothing.
- The review found two box-tree defects (boxes for popovers that their
  ancestors do not render; `display: contents` lost the children), both
  fixed with probe cases. 10,000 nested open popovers held one computed
  style per box and backdrop (153 MiB); equal neighbour styles in the
  layer are now shared (120 MiB).
- 24 layout cases match Chromium (11 wait for 6d's `showModal` or for
  backlog items). GitHub's hover tooltip renders on top at Chromium's
  box. Targets unchanged; JS-off snapshot identical; callgrind +0.12 % at
  most.
- Next: 6c (light dismiss, Escape, invokers with JavaScript off, focus).

## 2026-11-13: M10 6a: popovers in the DOM and for scripts

- `swb_dom::top_layer` holds the top layer, the auto and hint lists and
  the toggle tasks of an arena, and runs HTML's popover algorithms
  behind `TopLayerHost`. The web layer's host fires `beforetoggle` and
  queues `toggle` (one task per element: a new toggle replaces the queued
  one); the engine's host for pages without scripts fires nothing (6c
  uses it for invokers). `showPopover`, `hidePopover`, `togglePopover`,
  `ToggleEvent`, `popoverTargetElement`, `popoverTargetAction`, invokers
  with scripts, `:popover-open`.
- Chromium 148 differs from the current standard in nested shows inside
  `beforetoggle`, in hint popovers and in the messages; swb follows the
  measurements (ADR 0037 "6a implementation notes").
- The review found four defects, all fixed and measured: the
  `popoverTargetElement` table lost its entries when the nodes moved to
  another arena; `hidePopover()` did not throw in a document that is not
  fully active; an invoker inside a link did not follow the link (Chromium
  opens the popover and follows it); an element of another document as
  target or `source` threw. The fix round also found that an open
  non-modal dialog shows as a popover. 7 new probe cases; the table has 68
  cases and 266 queries, the 6a rows match except 4 departures.
- GitHub's popover polyfill no longer runs, so no sheet is adopted (as in
  Chromium); targets unchanged; JS-off snapshot identical; callgrind
  +0.03 % at most; binding rows +0.9 % at most.
- Next: 6b (the top layer in rendering).

## 2026-11-13: M10 feature 6: ADR 0037 (popover, dialog and the top layer)

- ADR 0037 decides the design before the code: the top layer, the popover
  lists and the dialog state in `swb_dom` (three bits in the element flag
  byte, a per-document state behind `Option<Box<_>>`), the HTML algorithms
  with a host trait so that scripts and pages without scripts use one
  implementation, coalesced `toggle` tasks, internal close watchers for
  Escape, light dismiss at `pointerup`, top-layer boxes as children of
  the initial containing block painted after the root, `::backdrop` as a
  styled pseudo-element, and modal inertness as an internal inherited
  style flag.
- What GitHub needs (Chromium replay with a tracer): 10 popovers (9 auto
  tooltips shown by script on hover, `tool-tip` manual), `:popover-open`,
  the top-layer rendering and light dismiss. The "..." button of the
  latest-commit line expands the message in the page; the diagnosis's
  open popover was the hover tooltip. With `popover` in swb, GitHub's
  popover polyfill stops running, as in Chromium. No other target uses
  these features.
- Probe files `web-top-layer.json` (61 cases, 237 queries) and
  `top-layer.json` (22 layout cases), three equal Chromium 148 runs.
- The first draft said that Chromium's first `cancel` is cancelable
  without a user activation. A control showed that the probe tool gives
  each page an activation (Playwright's evaluations after `load` count as
  a user gesture, and a history-action activation does not expire); in a
  cross-origin frame without activation Chromium follows the HTML
  Standard. The swb tests must give probe pages the same activation.
- Decisions: five sub-features (6a popover model and bindings, 6b
  rendering, 6c popover interaction, 6d dialogs, 6e modal inertness);
  `hint` popovers in; removing `open` from a modal dialog keeps it modal,
  as in Chromium; `command`, `interestfor`, the `CloseWatcher` interface,
  the `inert` attribute and the `toggle` event of `<details>` to the
  backlog.
- Next: 6a.

## 2026-11-13: M10 feature 5d: events and focus through shadow trees

- The event path follows DOM "get the parent" (assigned slots, hosts) with
  retargeting, `relatedTarget` per struct, clear targets and the
  closed-tree flags of `composedPath()` (ADR 0036 sections 7 and 8, "5d
  implementation notes"). Path nodes are held as node ids and get a
  wrapper only when a listener or a script needs one: the `dispatchEvent`
  binding row (bubbling, 10 levels) is 19 % cheaper.
- The engine's pointer, mouse, wheel, click and key events go to the real
  hit or focused element; the interim target of 5b is gone. The
  activation target is searched on the path: a link, button or checkbox
  inside a shadow tree activates, and a click on shadow content inside a
  light link follows the link, with scripts on and off.
- Focus: `activeElement` retargeted, `:focus` on the hosts of the focused
  element's trees, `delegatesFocus`, the Tab order by focus navigation
  scopes (hosts and slots; no recursion; documents without shadow trees
  keep the old code).
- The probe case `focus-shadow` gave other values in one of three
  Chromium runs because its `autofocus` focused an element at load; it now
  sets the attribute later. swb does not process `autofocus` (backlog).
- Review: an `Event` of a frame's realm dispatched at the page's nodes
  read node ids in the frame's arena (path nodes now carry their
  document); Shift+Tab was trapped at a delegating host with a `tabindex`,
  and `focus()` on a delegating host moved a focus that was already inside
  it (both measured in Chromium, two new probe cases, 41 in all). The
  implementer had shrunk two hostile cases from 10,000 to 2,000 hosts
  because each `slotchange` crossed every later slot (50 million path
  structs). Now an engine event skips its path when no listener or handler
  of its type can exist (the types ever listened in the runtime, the `on*`
  attribute names an arena ever had), and the cases are back at 10,000
  hosts. A delta review of the fixes found no defect (two edge cases of
  events from another realm went to the backlog).
- Results: all target scores unchanged with JS on and off; JS-off snapshot
  identical; callgrind +0.03 % at most; binding rows within 0.6 %; GitHub
  load 0.48 s. New hostile cases `shadow-event-path-deep` and
  `shadow-tab-scopes-100000`.
- Feature 5 (shadow DOM) is complete. Next: feature 6 (popover, dialog
  and the top layer).

## 2026-11-12: M10 feature 5c-2: constructable style sheets and `adoptedStyleSheets`

- `new CSSStyleSheet(options)`, `replace`, `replaceSync` and
  `adoptedStyleSheets` of `Document` and `ShadowRoot`. The array is a
  `Proxy` over an `Array` with native traps (ADR 0036 section 6); each
  change goes to the engine's list of the scope, which the stylist reads.
- Measured in Chromium 148 (four new probe cases): `baseURL` has no effect
  (the document base URL at construction counts); `replace()` resolves at
  once; a root that moves to another document loses its adopted sheets
  (but not into its document's template contents); the last place of a
  sheet that is adopted twice counts; Chromium keeps the cascade layer
  order of an earlier style update in some cases, also for `<style>`
  elements: swb keeps the specification's order (departure).
- GitHub: the popover polyfill now adopts one constructed sheet in the
  document and the 24 roots instead of prepending a `<style>`; the 24
  roots share two scoped stylists. Scores unchanged (geometry 0.9115,
  pixels 0.9934); load 0.59 s.
- Hostile cases `shadow-adopted-many` (65,537 entries, 10,000 roots with
  10 KB sheets) and `shadow-adopted-push-pop-loop`. The first version's
  constructor threw `QuotaExceededError` past the style memory; now the
  sheet is made without rules.
- The implementer session stopped at a usage limit after `just check`
  passed, before its hand-off; the orchestrator made the patch from its
  worktree.
- Review: no defect in the observable array (25 paths with re-entrant
  scripts, in both GC modes). Fixed: each style query looked at every root
  with adopted sheets (6,000 nested roots passed the script time limit;
  now 539 ms, as without the sheets), and a held array kept its sheets
  after its root moved to another document until the getter ran (new probe
  query, measured: Chromium empties it at once).
- The system's tzdata went from 2026b to 2026f during the work (new rules
  for Morocco); the Casablanca Date test now skips on newer data (backlog).
- Next: 5d (events and focus).

## 2026-11-11: M10 feature 5c-1: style scoping in shadow trees

- 5c is split into 5c-1 (style scoping) and 5c-2 (constructable sheets,
  `adoptedStyleSheets`): one agent session cannot do both.
- The `<style>` and `<link>` sheets of a shadow tree apply to that tree.
  `swb_css` parses `::slotted()` and `::part()` and matches `:host`,
  `:host()` and `:host-context()` against the featureless host. The
  document's stylist holds one scoped stylist for each distinct list of
  shadow sheets, each with its own layer order.
- The cascade gives each matched rule a context in shadow-including
  order. Measured in Chromium 148 (nine new probe cases): the outer
  context wins for normal declarations, the inner for `!important`; the
  `style` attribute is in its element's context; presentational hints
  stay below all author rules; `:host-context()` uses flat-tree
  ancestors; `::part()` reaches one tree only.
- GitHub: the popover polyfill falls back to a `<style>` (no `new
  CSSStyleSheet()` until 5c-2) and adds it only to `tool-tip`'s root.
  `tool-tip` gets its `:host` style and has no box, as in Chromium.
  Scores unchanged.
- The first matcher version cost Wikipedia 1.5 % more instructions; a
  const `SHADOW` parameter on `Matcher` keeps the host steps out of
  document matching. Final callgrind: Wikipedia +0.29 %, Ars Technica
  +0.07 %, BBC +0.01 %. JS-off snapshot identical.
- The new hostile case `shadow-styles-100000` found two quadratic paths
  in the 5a sheet code (sibling order, sheet positions): 21.8 s at the
  script time limit before, 4.6 s now.
- Review: a `revert-layer` of one context replaced the floor of another
  (new case `revert-layer-contexts`, measured); `:host(:hover)` alone did
  not make a hover restyle (the arguments of `:host()` and
  `:host-context()` were not state dependencies); `:not()`, `:is()` and
  `:where()` after `::part()` accepted any argument (now as measured in
  Chromium). All fixed, with tests that fail without the fixes. Callgrind
  after the fixes: Wikipedia +0.19 %, Ars Technica +0.07 %, BBC +0.04 %.
- Next: 5c-2 (constructable sheets and `adoptedStyleSheets`).

## 2026-11-11: M10 feature 5b: the flat tree in rendering

- `swb_dom::flat` gives the flat tree without a cached copy. Measured
  first: a slot that a nested host takes stays in the flat tree and passes
  its styles on (CSS Scoping §3.3 uses the assigned nodes; ADR 0036
  section 4 said the flattened list, now corrected). An element outside
  the flat tree has computed values that inherit from nothing (measured).
- Style walks the flat tree; the document's author rules match only
  elements of the document's tree scope, so GitHub's rules do not style
  the `relative-time` spans. Counters, the box tree, tables, hit testing,
  the scroll chain, `offsetParent`, `innerText` and the `:hover` chains
  follow it. `elementFromPoint` retargets; `ShadowRoot.elementFromPoint`
  and `elementsFromPoint` are new. `assign()` and other changes of
  assigned lists restyle.
- Until 5d, input events from shadow content go to the outermost host, so
  a click on a relative time in a link follows the link.
- GitHub with JavaScript on: geometry 0.8904 -> 0.9115, pixels 0.9884 ->
  0.9934; 22 relative times render the replay's text (the 23rd is in a
  span that is hidden at this width, as in Chromium). Other targets
  unchanged; JS-off snapshot identical; callgrind +0.16 % at most
  (Wikipedia); binding rows within +0.4 %.
- The new hostile cases `shadow-nested-100000` and
  `shadow-slot-passthrough-10000` found two quadratic paths (the restyle
  flag of `attachShadow` in nested trees, the linear search of the
  `:hover` chain); both are linear now.
- Review: `document.elementsFromPoint` dropped every element that the
  retargeting repeated; Chromium drops only a repeat of the element
  before it (case `hit-test-retarget-repeats`: `h, x, h, html`). Fixed.
  Three copies of the tree-scope rule became `swb_dom::FlatScopes`.
- A new session continued the work from the step patches after the first
  session stopped; the step checkpoints of the brief made this cheap.
- Next: 5c (style scoping and constructable sheets).

## 2026-11-09: M10 feature 5a: shadow trees and slots in the DOM

- `swb_dom` has shadow roots (ADR 0036 sections 1 to 3): a node kind
  `ShadowRoot`, a flag byte in the element data (its size stays 64) and a
  per-arena shadow state that exists after the first `attachShadow`.
  `attachShadow` has Chromium's checks and messages, also the custom
  element disable-shadow flag. Connectedness goes through hosts; adoption,
  clones of clonable roots and transplants between arenas carry roots.
- Named and manual slots are assigned eagerly in the change functions;
  `slotchange` fires in the mutation observer microtask after the
  observers' callbacks. Three measured places follow Chromium where it
  differs from the DOM text (ADR notes).
- Shadow-including walks: custom element upgrades and callbacks, sheet
  owners (collected, not applied until 5c), images, iframes (outside
  `window.length`, measured), radio groups and other form state.
- GitHub with JavaScript on: the 24 roots exist with the replay's texts,
  the custom element callbacks reach the replay's 35 and 76 (feature 4's
  open part), the console has no error (47 before). Rendering does not
  change until 5b; all scores equal the base; binding rows within +1 %.
- Probe: 25 cases, 137 queries; 64 match Chromium, 4 departures, 69 wait
  for 5b to 5d.
- Review: forms treated controls in a connected shadow tree as detached
  (a radio group kept two checked radios); fixed, with the probe case
  `forms-in-shadow`. Four quadratic paths became linear (prepended slots,
  the slot walk of detached subtrees, removal from assigned lists, the
  transplant cleanup), each with a hostile case; `slotchange` signals
  survive a termination.
- Next: 5b (the flat tree in rendering).

## 2026-11-09: M10 feature 5: ADR 0036 (shadow DOM)

- ADR 0036 decides the design of shadow DOM before the code: a new node
  kind `ShadowRoot`, a flag byte in the element data and a per-arena
  shadow state (no field in every node: it would grow each node from 104
  to 112 bytes); named and manual slots assigned eagerly in the change
  functions, which also make the `slotchange` signals; shadow-including
  walks for custom elements, sheets, images, frames and forms; a flat-tree
  iterator without a cache behind a one-branch fast path; scoped rule
  indexes and a cascade context step; `adoptedStyleSheets` as a `Proxy`
  over an array; events through "get the parent" with retargeting; the Tab
  order from focus navigation scopes.
- What GitHub needs (Chromium replay): 26 `attachShadow({mode: "open"})`
  calls, 24 live roots. `relative-time` holds `<span part="root">4 days
  ago</span>` with no style or slot; `tool-tip` has one `<style>` of
  `:host` rules and a default slot, and stays a closed popover. No
  `composedPath`, `slotchange`, `delegatesFocus`, `::slotted` or
  `::part` by the page; in swb two polyfills (`command`, `popover`) also
  observe and style every root.
- Probe files `web-shadow-dom.json` (21 cases, 119 queries) and
  `shadow-dom.json` (16 layout cases), three equal Chromium runs. I
  re-measured six JavaScript cases and all layout cases: equal.
- Decisions: four sub-features (5a DOM, 5b flat tree in rendering, 5c
  style scoping and constructable sheets, 5d events and focus);
  `:host-context()` and `::part()` in, `exportparts`, declarative roots
  and the engine's selection through shadow trees to the backlog.
- Next: 5a.

## 2026-11-09: M10 feature 4b: custom element reactions of DOM operations

- The mutation sink of a document is now a dispatcher: the mutation
  observer registry and the custom element reactions, installed at the
  first `observe()` or `define`. Without either no sink exists.
- Reactions (ADR 0035 section 7): `connectedCallback` and upgrades at
  insertion, `disconnectedCallback` at removal (removals before additions),
  `attributeChangedCallback` through every attribute API, `adoptedCallback`
  through a new sink report, also for moves between the arenas of frames
  (queued elements are re-keyed); upgrades of clones, `importNode` and the
  fragment parser's copy. `[CEReactions]` now also wraps the named setter
  of `CSSStyleDeclaration`.
- Probe file: 53 cases, 134 queries, three equal Chromium runs; all match
  except the 4 `parser-sync*` cases (4c) and the departures. Until 4c the
  parser's elements with a defined name are upgraded from the backup
  queue.
- GitHub: 12 connected and 7 attribute callbacks, all from upgrades;
  Chromium's replay has 35 and 76. The difference is the 23
  `relative-time` elements, which fail at `attachShadow` (feature 5).
  Scores unchanged everywhere.
- Review: no crash, the reactions matched Chromium in every measured
  case. Fixes: a constructor that moves its own element to another arena
  (the construction stack is re-keyed), a quadratic re-key (a per-document
  count), no callbacks for definitions of a navigated-away window (HTML's
  "check if we can run script"), `Runtime::stop()` closes the reactions,
  `upgrade()` of a node of another document returns as in Chromium,
  tests for the work count and the backup queue, the origin of each
  callback in the log. A style write that changes nothing is a departure.
- Next: feature 5, shadow DOM (new ADR); 4c after feature 8.

## 2026-11-09: M10 feature 4a: custom element definitions and upgrades

- `customElements` (ADR 0035 sections 1 to 6): `define` with Chromium's
  checks, order of reads and messages; `get`, `getName`, `whenDefined`,
  `upgrade`; `HTMLElement` as a constructor base with the construction
  stack; `createElement` runs the constructor inside the call and reports
  a failure with Chromium's `HTMLUnknownElement` fallback; upgrades at
  `define`; the element queues, the reactions stack, the backup queue and
  Chromium's limit of 43 nested invocations; `[CEReactions]` in the
  generated glue with a fast path; `:defined` from the element state, also
  with JavaScript off. The engine only made `construct`,
  `is_constructor`, `set_prototype` and a host flag public.
- Probe file `web-custom-elements.json` in `probe_net`: 70 queries match
  Chromium, 6 departures (scoped registries, customized built-ins,
  `ElementInternals`, `moveBefore`, `toolFillCallback`), 39 wait for 4b and
  4c.
- GitHub with JavaScript on: geometry 0.79 to 0.89, pixels 0.975 to 0.988;
  the 10 elements on the page are upgraded at their `define`; the console
  errors now come from the missing `attachShadow` (feature 5). Other
  targets unchanged; JS-off snapshot byte-identical.
- Cost without a definition (callgrind, seven binding rows): within +1 %.
  The fix round brought `createElement` from +1.3 % to -1.3 % (the hyphen
  comes from the name check; no lowercase copy for a lowercase name) and
  omits `[CEReactions]` on `createElement`, which enqueues nothing itself.
- Review: correct on 19 more Chromium cases. Fixes: a byte budget for
  definition names and `whenDefined` keys (1 MiB names reached 6.4 GiB);
  a fast-path scope whose body makes the first definition (an inserted
  inline script) now runs the backup queue before it returns; one state
  lookup per scope. I measured two messages the implementer had not.
- Next: 4b (the reactions of DOM operations).

## 2026-11-08: M10 feature 4: ADR 0035 (custom elements)

- ADR 0035 decides the design of custom elements before the code. The
  element state (`undefined`, `failed`, `uncustomized`, `precustomized`,
  `custom`) and the definition number live in the DOM's element data;
  `:defined` follows the state, also with JavaScript off. The engine needs
  no interpreter change: `super()` into a native constructor already passes
  `new.target`; only `construct`, `is_constructor`, `set_prototype_of` and a
  second host flag become public. Definitions belong to the agent and
  registries to windows. The reaction queues are Rust data shared with the
  documents' mutation sinks. `[CEReactions]` wraps the generated calls with
  a fast path of one flag load while no definition exists. The parser
  pauses after a token that creates a defined element (4c).
- What GitHub needs (Chromium replay of the fixture): 75 `define` calls (70
  from module scripts before `DOMContentLoaded`, 5 after `load`), 10
  elements upgraded at their `define`, 25 synchronous constructions in
  `createElement`, 35 connected and 76 attribute callbacks. The parser
  never builds a defined element on the first load.
- 37 Chromium cases in `tools/probes/web-custom-elements.json`. Surprises:
  Chromium stops at 43 nested reaction invocations without a report;
  `createElement` reports a failing constructor and returns an
  `HTMLUnknownElement`; `innerHTML` and `cloneNode` upgrade inside the
  call; Chromium 148 has scoped registries; `x-a!` is a valid name. I
  re-measured nine cases, including the depth limit.
- Decisions: customized built-ins throw `NotSupportedError`; the limit of
  43 as in Chromium; scoped registries and `ElementInternals` to the
  backlog; the order 4a, 4b, features 5 to 8, then 4c (the parser).
- Next: 4a.

## 2026-11-08: M10 feature 3b-2: import maps, `modulepreload`, GitHub

- Import maps (ADR 0034 section 9): inline `<script type=importmap>`
  (`src` fires `error`), parsed with `serde_json` with HTML's
  normalization, merged as HTML says (a key of an earlier map stays; a rule
  that would change an already resolved specifier is ignored), scopes.
  Errors reach `window.onerror` with Chromium's texts (measured,
  `msg-importmap-*`). Resolution looks up prefixes in hash maps under a
  byte budget; the map holds at most 65,536 entries and the resolved
  module set 4,096 records and 1 MiB. `import.meta.resolve` uses the maps.
- `modulepreload`: one module fetch into the module map, not parsed and
  not run until a graph needs it; `load` or `error` at the link; it does
  not delay `load`.
- The base URL of `import()` for each kind of code, measured in Chromium
  first: a classic script uses its base URL from when it was prepared,
  also when another frame calls its function (the frame's module map gets
  the request); a string timer uses the base URL when it runs; a handler
  and code without a script use the document's URL, not `<base>`; a
  cross-origin script without `crossorigin` is rejected at once with
  Chromium's text.
- GitHub: the 9 module scripts load their modules with the import map and
  run in document order (a new test with the local fixture). The 7
  console errors left all come from the missing `customElements`
  (feature 4). Feature 3 has met its exit; all targets keep their scores.
- Probe file `web-module-graph.json`: 93 cases, 16 departures. Some
  Chromium values depended on the run: V8 caches `eval` and `Function` by
  source text, so equal texts in two cases share a base URL (the cases now
  use unique texts), and some events raced (now with delays or sorted
  queries).
- Review: one bug, script numbers per document (a frame's function called
  by the top page used the top's base URL); fixed with a table per runtime
  whose entries name their realm. Also byte budgets for the resolved
  module set, the scope lookups and the merge, no copy of every old
  attribute value in `setAttribute`, no empty scopes.
- Next: feature 4, custom elements (new ADR).

## 2026-11-08: M10 feature 3b-1: the module graph in the page

- Module scripts load their graphs (ADR 0034 sections 8, 10, 11). Each
  document has a module map: one entry per URL with its fragment, one
  request for URLs that differ only in the fragment, the text parsed when
  a graph needs it, at most 65,536 entries. The engine fetches modules in
  the queue of the scripts (`fetch_module`, `module_fetched`).
- The runtime installs the module hooks before the first compile, so
  `import()` and `import.meta` run in pages. Specifiers resolve against the
  module's URL (other code: the document's base URL) with Chromium's
  texts; a lone surrogate before the fragment fails, as in Chromium.
  `import()` loads its root's whole graph before it answers; a failed
  fetch anywhere rejects with `Failed to fetch dynamically imported
  module: <root>`. `import.meta` has `url` and `resolve`.
- When `import()` settles (measured in Chromium, 16 cases
  `import-call-timing-*`, three runs each): in a task of its own, also for
  a module that has run, a stored failure and a stored parse error; only
  an unresolvable specifier rejects at once. The fetches of `import()` do
  not delay `load`, but a script element that joins one makes it delay
  `load`. After a Stop the module fetches fail and the map keeps the
  failures (Chromium does not fetch again).
- A script element is ready when its graph is loaded and linked; graph
  errors and rejections of top-level `await` reach `window.onerror` with
  Chromium's places; a failed fetch fires `error`.
- Probe cases: 64 of `web-module-graph.json` run in `probe_net`, 17
  queries are listed departures (`msg-cycle-*`, the base URL of `import()`
  in an event handler for 3b-2, three orders that depend on Chromium's
  scheduling or on `data:`). The 11 import departures of M9 went.
- Hostile cases: chains and rings of 10,000 modules, 40,000 `export *`
  edges, 100,000 export names, 100,000 `import()` URLs past the map's
  limit, a top-level `await` that never settles, 10,000 modules that
  import one module.
- Targets: all scores unchanged with JavaScript on and off. BBC's module
  script runs as before. GitHub's module scripts now run and stop at
  `customElements` and at the bare specifier `react` (no import map yet).
- Review: no correctness bug. Fixes: dropped and terminated fetches no
  longer leave map entries that wait forever; the `import()` timing cases;
  a script element that joins an `import()` fetch delays `load`; GC tests
  (the trace of the map's error list was redundant: handles carry a
  generation). A Chromium measurement corrected the reviewer's guess that
  Chromium fetches again after a stop (it keeps the failure).
- Next: 3b-2 (import maps, `modulepreload`, the base URLs of `import()`,
  GitHub's 9 module scripts in Chromium's order).

## 2026-11-08: M10 feature 3a-3: `import()` and `import.meta` in the engine

- New instructions `ImportCall` and `ImportMeta` (ADR 0034 section 4).
  Each code object knows its script or module (`None`, a script's number
  from the host, or the module record); `import()` uses the topmost frame
  that has one, else the realm. Eval code and functions made by `Function`
  take the active script or module of the call.
- EvaluateImportCall converts the specifier, checks the options with
  Chromium 148's messages (measured, `msg-import-call-options`) and calls
  the host's hook; ContinueDynamicImport loads, links and evaluates the
  graph in the jobs of the specification and resolves the promise with
  the namespace. Imports in flight are heap data that the collector
  traces. `import.meta` is a null-prototype object made on first use,
  filled by a host hook.
- Without module hooks the compiler keeps the old refusal of `import()`
  and `import.meta`, so pages do not change until 3b-1 installs the hooks.
- The order of rejections changed: a module's top-level promise is now
  rejected before those of its async parents (leaf to root), as the
  current draft, test262 and Chromium 148 do (measured,
  `tla-rejection-order*`). The 3a-2 review had compared with Node.js 22,
  whose V8 has the older order.
- `swb-js`: `import()` from scripts and modules with the confined loader;
  `import.meta.url` is the file URL.
- test262: all 631 `import()` tests, 22 of 22 `import.meta`, 251 of 251
  top-level `await`, also with `--stress`; no group lost passes.
- Review: no correctness bug. Fixes: a test for the module in the data of
  an import in flight, the shell loader's root check before any file
  access, docs. Backlog: `eval` and `Function` scan the whole stack when
  no frame has a script.
- Next: 3b-1 (the module graph in the page).

## 2026-11-08: M10 feature 3a-2: top-level `await` in the engine

- A module with top-level `await` runs its body as an async function (ADR
  0034 section 3): ExecuteAsyncModule gives the suspended module function
  the generator kind `AsyncModule`, keeps a new promise in the record and
  attaches an internal reaction to it; `await`, the end of the body and
  the handler over the body work as in an async function.
- Evaluate follows ECMA-262 2025 §16.2.1.6.1.3: `evaluating-async`,
  `[[AsyncEvaluationOrder]]`, `[[PendingAsyncDependencies]]`,
  `[[AsyncParentModules]]`, AsyncModuleExecutionFulfilled with the sorted
  list of gathered ancestors, AsyncModuleExecutionRejected with the
  top-level promises rejected after those of the parents. Both walks are
  loops with explicit stacks (chains of 10,000 async parents).
- A termination marks the modules it reaches as terminated: they never run
  again, and the promises that wait for them stay pending.
- test262: 240 of 251 top-level-await tests (the other 11 need `import()`),
  also with `--stress`; 9 more passes in the class and object groups
  (`await` in computed keys).
- Chromium shows a module that waits for an async function as
  `at async x.js:2:5` in stack traces (measured, cases `msg-tla-stack` and
  `msg-tla-dependency-stack`); swb does the same.
- Review: the order of bodies, of ancestors run from a job, and of
  rejections matched Node.js (black box) on about 365 random graphs. Two
  guards had no test (a cycle root with an error stops the gathering; a
  termination keeps an earlier error); the test262 runner counted a module
  test whose promise never settles as a pass. All three are fixed.
- Next: 3a-3 (`import()` and `import.meta`).

## 2026-11-08: M10 feature 3a-1: static module graphs in the engine

- The engine has module records (ADR 0034 sections 1, 2, 5, 6):
  `crates/js/src/module/` loads a graph through the host's
  `HostLoadImportedModule` hook (answers now or later, by token), links it
  (Tarjan's DFS; ResolveExport with indirect and star exports and
  ambiguity, memoized; GetExportedNames; InitializeEnvironment) and
  evaluates it without top-level `await` (cycles, cached errors, a
  termination that ends the graph). Every graph algorithm is a loop with an
  explicit stack.
- A module compiles as one function (`CodeKind::Module`): its prologue
  puts the environment cells in place (`ModuleCell`), initializes `var`
  bindings and hoisted functions and suspends; Evaluate resumes it. Imports
  are captures of the exporter's cells: live bindings and the dead zone in
  cycles. Namespace objects are a new object kind whose internal methods
  are engine hooks on the host-hook paths.
- `swb-js --module FILE` runs a file as a module, with a loader confined to
  the file's directory. The test262 runner runs module tests: 350 of 350
  static module tests, also in the stress mode; other groups gained 15
  passes from module tests in them.
- `Runtime::eval_module_at` uses the records: a module with `export` and
  no request now runs in the page. Modules with requests, `import()`,
  `import.meta` and top-level `await` stay refused in the page until 3b-1.
- Review: a pure write to an import in its dead zone threw the
  `ReferenceError`; Chromium (and the specification) throws the
  `TypeError`, while the forms that read first (`++`, `+=`, `??=`) throw
  the `ReferenceError`. The test of the loader's directory confinement
  passed with the check removed; it now uses a real file outside the root,
  a symlink and an absolute path. The ResolveExport memo matched a
  specification oracle on 8,000 random graphs.
- Messages that the implementer guessed, measured in Chromium (20 cases
  `msg-*` in `web-module-graph.json`): import attribute keys, the module
  type, `defineProperty` on a namespace, the `stack` of a link error (one
  line), and three texts for a namespace binding in its dead zone
  (`[[Get]]`, `[[GetOwnProperty]]`, the key enumeration). Errors of
  circular re-exports differ (Chromium: "Detected cycle", another location
  and order; backlog).
- Next: 3a-2 (top-level `await`).

## 2026-11-07: M10 feature 3: ADR 0034 (JavaScript modules)

- ADR 0034 decides the design of modules before the code: module records
  as heap objects with the spec's load, link and evaluate algorithms (all
  iterative); a module compiled as one function that suspends after its
  prologue at link time, so hoisted functions exist in cycles; imports as
  captures of the exporter's cells (live bindings, TDZ); top-level
  `await` on the async-function machinery; namespace objects as a new
  exotic object kind; the host's module map holds the records.
- 25 Chromium cases in `tools/probes/web-module-graph.json`: the order of
  graphs, the errors of descendants and where they are reported, cycles,
  live bindings, namespaces, import maps, `modulepreload`, `import()`.
- GitHub's static graph has 95 modules, depth 2, no cycle; 16 bare
  specifiers need the import map. Parse and compile of the 5.4 MB of
  modules: about 0.26 s (17 % of the load budget).
- Orchestrator decisions: five sub-features (3a-1 static graphs, 3a-2
  top-level `await`, 3a-3 `import()` and `import.meta`, 3b-1 the graph in
  the page, 3b-2 import maps and `modulepreload`); JSON and CSS modules to
  the backlog; parse on first use; `import()` from a cross-origin classic
  script without `crossorigin` rejected at once, as in Chromium.
- Next: 3a-1.

## 2026-11-07: M10 feature 2: min-content size of flex containers

- swb gave a row flex container the widest item as its min-content size.
  GitHub's header navigation shrinks to that size and was 402 px wide
  instead of 627 px (390 boxes of the JS-off dump).
- Measured in Chromium 148 (`tools/probes/flex-intrinsic.json`, 374
  cases; widths of the container in a float in a 0, 100 and 3000 px box):
  a single-line row is the sum of the items' contributions (with margins)
  and the gaps, for the min-content and the max-content size (percentage
  gaps count 0); a wrapping row takes the largest unlimited contribution
  for its min-content size and the sum of the limited contributions for
  its max-content size, at least the min-content size; a column takes the
  largest. A definite `flex-basis` limits the contribution of an item that
  cannot grow (at most the basis) or shrink (at least the basis); then
  `max-width` applies, then the minimum width (`min-width` wins over
  `max-width`); a table item is never narrower than its min-content width.
  Chromium does not use the spec's flex-fraction algorithm (§9.9.1).
- The automatic minimum size (§4.5) is now one function
  (`flex::automatic_min_main`) for flex layout and intrinsic sizes.
- Review: an item with `min-width` above `max-width` and a definite basis
  lost its `min-width` (Chromium 60, swb 30); fixed. My check of the fix
  found that a table item went below its min-content width (Chromium
  142.38, swb 40 for two tables); fixed. Two unit tests did not catch the
  removal of their rule; they now do, apart from the max-content floor of
  wrapping rows, which no consumer in swb shows.
- Tests: the layout test `flex-min-content` (Chromium's boxes);
  `intrinsic-sizes` passes and left `known-failures.txt`; 7 unit tests;
  the hostile case `flex-min-content-nesting` (200 levels: 0.05 s).
- Scores: GitHub JS off geometry 0.6978 to 0.9221, pixels 0.9911 to
  0.9939; JS on 0.5881 to 0.7909, 0.9720 to 0.9749. The other targets are
  unchanged with JavaScript on and off.
- Next: feature 3, ES modules (`implementer-hard`, ADR first).

## 2026-11-07: M10 feature 1: cascade layers

- `swb_css` keeps `@layer` statements and blocks (named, dotted, anonymous,
  nested) and the `layer` of `@import`, instead of flattening the blocks.
  `swb_style` has one layer tree per document (`layers.rs`); the cascade sorts
  by origin, layer rank, specificity and order, and reverses the layer order
  for `!important`. The CSSOM has `CSSLayerBlockRule` and
  `CSSLayerStatementRule`, and `CSSImportRule.layerName` and `supportsText`.
- Measured in Chromium 148 (`tools/probes/cascade-layers.json`, 215 cases,
  three equal runs): a declaration inside a `@media` that does not match, a
  false `@supports` or a sheet that does not apply does not give a layer its
  place, so the ranks follow the media evaluation; `@import url(missing)
  layer(a)` counts; `revert-layer` drops the declarations of its own layer
  and of all layers above it, whatever their importance, and falls to the
  presentational hints and the UA sheet; presentational hints lose to every
  author layer; CSS-wide keywords are valid layer names.
- Review: no correctness bug; 66 of 67 extra cases match (the one left is
  `adoptedStyleSheets`, feature 5b). The ranks were computed again at every
  style flush and `getComputedStyle` (60,000 layers and 2,000 flushes:
  1.93 s); the layer tree now keeps the last ranks, keyed by the `@media`
  chains that hold declarations.
- Scores: GitHub JS off geometry 0.1576 to 0.6978, pixels 0.9344 to 0.9911;
  JS on 0.1425 to 0.5881, 0.9167 to 0.9720. The other targets are unchanged
  with JavaScript off, and BBC with JavaScript on (no other fixture has
  `@layer` in its CSS). Style time of GitHub unchanged (24 ms); the
  stylist build 64 to 66 ms.
- Next: feature 2, the min-content size of a non-wrapping flex row (GitHub's
  header navigation).

## 2026-11-07: M9 fix: a button inside a link (BBC's side menu)

- The owner found it while testing BBC for acceptance: the items of BBC's side menu did not
  navigate. They are `A[href] > BUTTON > SPAN`. swb took the `button` as the activation
  target, as the DOM standard says, and a button without a form does nothing. Chromium and
  Firefox follow the link (Ladybird does not).
- 548 cases measured in Chromium 148 (`tools/probes/web-nested-activation.json`, three
  equal runs). The rule is `swb_dom::click_target`, shared by the scripts' dispatch and the
  engine's input without scripts: a button that does not act (`type=button`, no form owner,
  disabled) is skipped; a link or label inside a button that acts yields to it unless it is
  the target itself; the pointer's `mousedown`, `mouseup`, `click` and `dblclick` stop below a
  disabled button. Enter and Space on a focused element follow the same rule. File and
  color inputs take the click; SVG links count as links, also without scripts.
- The review found a walk through nested labels that searched for a control at each label
  (20,000 nested labels: 1.08 s against 0.08 s); one search per walk now. Chromium checks
  the button again after the `click` listeners, swb before them (a departure, backlog).
- Tests: the 548 cases (94 also without scripts); BBC tests for the items "Sport" and
  "Artificial Intelligence" (Chromium's requests); a hostile case with 10,000 levels of
  links and buttons. JS-off snapshot identical; `compare --js` unchanged.
- Owner's acceptance (JavaScript on): Ars Technica and the Craigslist posting are accepted;
  BBC is accepted after the owner checked this fix (the side menu's links navigate).

## 2026-11-07: M10 plan: GitHub

- The owner chose github.com/senko/swb (the repository's front page, logged out) as the
  next target, with JavaScript on and off, and confirmed the list of what "works"
  (roadmap, M10). What replay cannot test stays out; CSS anchor positioning goes to the
  backlog.
- The diagnosis ([github-diagnosis.md](github-diagnosis.md)): with JavaScript off, swb
  scores geometry 0.1576 and pixels 0.9344. Two causes: swb flattens CSS cascade layers
  (GitHub has 39 % of its rules in layers; with the layer order emulated, geometry 0.66), and
  it takes the widest item as the min-content size of a flex row (Chromium: the sum). With
  JavaScript on, nothing of the page runs: 8 of its 9 module scripts import other modules,
  which swb refuses. The page also needs custom elements, shadow DOM, popovers, React 19
  hydration and some missing APIs.
- Tools: the Chromium reference of the GitHub capture was scrolled by 394 px, because the
  page asks for smooth scrolling and the tools scrolled back with an animation; they now
  scroll at once. `substitute` turns raster `data:` URLs in CSS into SVG ones of the same
  size. New JS-off fixture `fixtures/pages/github-swb`; probe files `github-nav.json` and
  `github-css.json`.
- Plan: nine features (cascade layers, flex min-content, ES modules, custom elements, shadow
  DOM, popover and the top layer, smaller CSS features, the first view, the interactions).
- Next: M10 feature 1, cascade layers.

## 2026-11-07: M9 maintenance; end of M9

- Two read-only reviewers (the script layer: `web`, `webidl`, `js`, `dom`; the rest: engine,
  rendering, tools, docs) listed 55 items and no bug. One implementer session applied 42 of
  them and I applied three (the roadmap backlog), without a change of behaviour:
  - Duplicates removed: one delivery of a `message` event for windows and ports; one console
    store per runtime; one `SecurityError` constructor; the `file:` origin rule of links; the
    same-site test of the cookie jar; the walk over a frame's ancestors for the site for
    cookies and the storage partition; the `raw()` helper of the four case generators; test
    helpers of the frames tests (evaluation, JSON comparison, `settle`, `OnePage`) and of the
    target tests in `tests/common/mod.rs`.
  - Dead code and names: `DocumentState::is_frame_document`, test-only `pub` items; the
    rendering update is `page/rendering_update.rs` (it was `page/frame.rs`, next to
    `page/frames.rs` for `iframe`s).
  - Splits along existing seams: `web/src/state.rs`, `runtime.rs`, `message_port.rs` and
    `scripts.rs`; `webidl/src/emit/iface.rs`; `engine/src/page/frames.rs` (commit and load
    state); `paint/src/display_list.rs` (items, builder, tests) and `raster.rs` (borders,
    masks, tests); `tools/swbtools/hostile_cases.py` became a package.
  - Comments and docs: module comments say what the code does, not which feature added it;
    statements that named done work as future work; the module lists of
    `docs/architecture.md`; counts in `docs/testing.md`; the roadmap backlog lost five items
    that M9 resolved and one duplicate.
- The shared JSON comparison of the frames tests reports a key that only one browser gives
  (one of the three copies counted it as `null`).
- README: JavaScript, frames, the six targets, the JS toggle and the stack limit it needs,
  and all third-party material of the binaries.
- Proof of no behaviour change: JS-off snapshot identical (362 files); `compare --js` of the
  six JS fixtures equal to the base; hostile set 412 cases, all ok except the known
  `nest-div-100000`; test262 40,574 pass; the generated bindings and test cases
  byte-identical.
- Left: one access rule for cookies and storage, one helper for the checks of a node from
  another document, one error page for the top level and frames.

Next: the owner chooses the next milestone.

## 2026-11-07: M9 feature 15: `NodeIterator` and BBC's consent dialog

- `document.createNodeIterator`, `NodeIterator` and `NodeFilter`. DOMPurify in Sourcepoint's
  rendering app needs them; with them the app runs to its end, and BBC's consent dialog renders
  in its cross-origin frame as in Chromium. `compare --js bbc`: pixels 0.2463 to 0.9977,
  geometry 0.9992 to 1.0000.
- The position of each iterator is plain data in the arena of its root, and every removal runs
  the pre-removing steps before the node leaves. An arena without iterators pays one comparison
  per removal. Chromium differs from the text of the standard in five rules, measured on every
  tree of up to five nodes: for example a removal of an ancestor of the root changes nothing,
  and `innerHTML` runs the steps for all children while the tree is whole. swb follows
  Chromium.
- A reference or a candidate that another document adopts stays the reference there, as in
  Chromium; the iterator keeps a pointer into the other arena.
- `NodeFilter` is a callback interface with constants: the WebIDL generator and `crates/js` now
  make an interface object without `prototype` and `[[Construct]]` for it. test262 unchanged.
- BBC: "I agree" and "I do not agree" close the dialog, with the two console errors of
  Chromium's replay. "Manage options" starts the privacy manager, whose page is not in the
  fixture, so it stays 0 x 0 in both browsers. `bbc.rs` now covers all eight items of the
  list. Load 0.370 s, hydrated 3.196 s (budget 4.60 s).
- `document.open`, `write` and `close` on frame documents are not done: Chromium calls them on no
  document during BBC's load and the consent clicks (an init script in every frame), so they
  went to the backlog.
- Three reviews found no panic. They found, and this commit fixes: a removal far from a deep
  pointer walked the pointer's ancestors (100,000 removals reached the time limit; now 0.96 s);
  entries of dropped iterators stayed until the next `createNodeIterator`; a reference in a
  subtree that moved to another arena was read through its old id; a filter that moved the
  root lost the accepted node; the ADR said Chromium hung on a caught nested call (it answers;
  a longer form crashes its renderer).
- Found and left in the backlog: Tab does not enter a frame that a script focused, and
  `vertical-align: top` aligns as `baseline` (the dialog's arrows sit 5 px low).
- Next: the end-of-milestone maintenance of M9.

## 2026-11-06: M9 feature 14b: storage keys, `storage` events, cookies and referrer of frames

- A frame's `localStorage` and `sessionStorage` are partitioned by top-level site. The key is
  one string: the origin, and for a third party NUL and the site. A cross-site ancestor
  counts, so A > B > A' has an area of its own. A key that cannot be computed gives
  `SecurityError`, and so does a `Storage` object of a retired document.
- A change of an area queues one `storage` task for every other document of its key. Those
  documents have one origin and so one runtime, and nothing crosses runtimes. Waiting events
  count in the writer's message budget.
- `document.cookie` in a frame follows the site for cookies of the frame's requests.
  `document.referrer` of a frame has a value. `about:` frames have the creator's
  `document.domain`.
- The Craigslist favorites work through the site's hidden storage frame: favorite, unfavorite,
  favorite again and a reload give Chromium's 17 records. Geometry 0.9804 to 1.0000: the 5
  extra boxes were the favorites item, which the page hides when the frame answers.
- Playwright starts Chromium with third-party storage partitioning off, so the probe showed
  none at first. `CHROMIUM_ARGS` repeats Playwright's list without that feature. A run of all
  of `web-frames.json` with the new switch shows no older value that depends on it. Compare
  the list when Playwright changes (docs/testing.md).
- Three reviews found no way to read the area of another key. They found, and this commit
  fixes:
  - A commit could hang: a listener that writes through another frame's `Storage` object makes
    new events for its own document for ever, and the flush before a commit had no bound. It
    now fires what waits at its start, for at most 100 ms.
  - A frame of another origin that went to `about:blank` left a document that its parent could
    read, whose referrer was the frame's full URL with its query. New measurements showed the
    rule wrong in more forms: only the initial document of a frame gets a URL.
  - A downgrade from `https:` gave the origin. The spec gives nothing.
  - No test covered the whole chain of ancestors, and the hostile case of the 64 MiB total
    passed through the quota of an area. Each test now fails under its mutation.
- Limits are in the backlog of the roadmap. The ones to know: `referrerpolicy` is not read, an
  `about:blank` that another origin navigates to keeps the parent's origin (older), and
  `c.a.localhost` under `a.localhost` counts as cross-site, which Chromium does not do.
- Next: feature 15, BBC's consent dialog, which starts with `createNodeIterator`.

## 2026-11-06: M9 feature 14a: messages and ports across runtimes

- `window.postMessage` and `MessagePort` work across runtimes (ADR 0031 "Done (feature
  14a)"). A message is plain data: a `Serialized` record, the sender's origin text and
  frame number, and its number from the page-wide counter. The sender's task leaves it
  in a page-wide hub, which ends the runtime's slice, and the page hands it to the
  runtime of the target's document between tasks. The target's task checks `targetOrigin`
  and deserializes.
- A port id is unique in the page. The hub holds ports' queues as plain data, and each
  runtime has a table of its port objects.
- A message counts for its sender until it is delivered or dropped, and a port for the
  runtime that made it. So a frame cannot use up the top level's budgets.
- `contentWindow` and `contentDocument` of a node of a retired document are null.
- Chromium 148: 80 new cases, three equal runs each. Eleven new hostile pages.
- Three reviews found no way across the boundary and no panic, and in the cases that they
  measured the order of messages between runtimes equals Chromium's. They found, and this
  commit fixes:
  - A frame could end the top level's scripts with a message: the estimate of a record is
    no bound, and the heap may hold at most 90 % after a collection. A message may now fill
    the heap to 7/8 of its limit, a collection measures it near that end, and one that does
    not fit gives `messageerror`.
  - Empty messages counted no bytes: 30 frames held 929 MiB in them. The budget adds 512 bytes
    per message.
  - The hostile cases could not fail on a script that stopped early. They check end markers
    now, which found two cases that did not reach their end.
- My own first two fixes for the heap were wrong, and only tests showed it: a test that passed
  on the old code, and a rule that refused later large messages. The commit has the third form.
  Time that a frame's large messages take to deserialize no longer counts in the target's long
  tasks.
- BBC: 30 messages cross in one load. Sourcepoint's rendering app now runs and stops in
  `DOMPurify` at `document.createNodeIterator`, which swb lacks, so feature 15 gets this
  item. Scores are unchanged, and the BBC test has a row for the three console errors of
  this path.
- Next: feature 14b, storage keys, `storage` events, `document.referrer`, and the
  Craigslist favorites.

## 2026-11-06: M9 feature 13b: one script runtime per origin

- Each origin of a page has a runtime of its own, made at its first need. Frames of
  another origin and sandboxed frames run their scripts (ADR 0031 "Done (feature 13b)").
- A key stays with its runtime by its type: `FrameScript` gives a document's key only for
  its agent, and the registry answers for the agent of the running task. No script of
  another runtime runs inside a native: unloads, focus events, the container's `load` and
  navigations wait in `AfterTask`.
- The event loop takes the earliest task across runtimes, with a page-wide sequence
  counter. The rendering update runs per document in tree order, whatever the runtime.
- Budgets: 32 runtimes; heap 256 MiB per runtime and 512 MiB per page; long tasks 30 s and
  60 s. The top level's runtime keeps its share, so frames cannot end its scripts. A
  runtime at the heap limit goes alone. A runtime with no live document goes at the next
  turn.
- Five reviews found no way across the boundary. They found, and this commit fixes:
  - The activation was page-wide: a click anywhere let any frame navigate the top level.
    It is per frame now, as measured: its own, from a frame inside it, or from its origin.
  - A frame of a `file:` page got the sandbox's `SecurityError`, because `file:` origins are
    opaque too. The commit now records the sandbox on the document.
  - The Blob URL, held blob, message and mutation record budgets were per runtime: 12
    sandboxed frames held 3,250 MiB with almost empty heaps. The frames share one budget
    now, and the top level's runtime has its own, as with the heap. The waiting records of
    a runtime that stopped or went stayed counted; they go at once now.
  - `pageshow` fired after `unload`, also in one runtime.
- Chromium 148 lets a frame navigate a top level that has had no activation at all, also
  in a headed browser and without any test tool. swb refuses, by the owner's decision.
- Scores unchanged. BBC has 3 runtimes and stays at 62 % of its budget. Its Sourcepoint
  frame stays 0 x 0 (Chromium: 1280 x 800), most likely because no message reaches the parent
  until feature 14; not measured.
- Next: feature 14, messaging and storage across documents.

## 2026-11-06: M9 feature 13a: the cross-origin `Window` and `Location`

- A proxy without a target has the real rules now: every internal method, with
  Chromium's values and error texts, for frames of another origin and frames with an
  opaque origin (ADR 0031 "Done (feature 13a)"). Such frames still run no scripts;
  13b gives each origin a runtime.
- One function per (name, realm), at most 16 per realm, and one `Location` per frame,
  kept in the proxy. Generated natives take a cross-origin `this` through
  `[SwbCrossOrigin]`. A navigation through a `Location` waits for the end of the task.
  `postMessage` to such a frame checks its arguments and goes nowhere until feature 14.
- Chromium 148: 22 new cases and 4 that had no data yet, three runs each. The rules
  differ from HTML in nine places, each measured (for example `w.focus === g.focus`
  across frames, and `w.location` is one object for callers of all realms).
- The review compared about 2,400 values with Chromium and found no way across the
  boundary. It found that a write to `location` took its sandbox flags when the page
  started the navigation, after the task, and not at the write; this also held for
  same-origin frames. It now has the flags of the write, in both directions. A native
  that returns a promise now throws for a cross-origin `this`, on every interface
  measured, in place of a rejected promise. New tests: the table of functions across a
  collection, and the slot that retires at the last generation.
- Next: 13b, runtimes per origin.

## 2026-11-06: M9 feature 12b2: nodes across documents, the caller's document, input with scripts in frames

- A node of another document of the runtime is now an ordinary argument. A move
  takes the subtree from one arena and puts a copy into the other, iteratively,
  and keeps the wrappers: the same objects with a new host word. A taken node stays
  as an empty detached comment, so an old id never reads wrong data; what holds
  an old id follows `DocState::moved`. Mutation observers belong to the agent. An
  IDL argument with `[SwbAnyDocument]` is a `NodeRef`; any other keeps the `TypeError`.
- `postMessage` has the caller's `source` and `origin`. `location` resolves against
  the entry document; `fetch`, XHR and `pushState` against the window's own, as
  measured. `javascript:` links and forms run in their target.
- An exception goes to the window of the function's realm; `unhandledrejection`
  goes per promise.
- `Page::in_frame` keeps the runtime: frame listeners get pointer, wheel, key, focus
  and blur events. Window focus and blur of frames, `document.hasFocus()`, script
  `focus()` into a frame, and `allow-top-navigation-by-user-activation` with input.
- Chromium 148: 36 new cases, three runs each.
- Found in two reviews, then fixed:
  - A move that did not fit could lose its subtree: the room check counted less than
    the put needed for template contents, and a script in the removal steps could
    fill the target after the check. The check and the put now share one formula,
    and the check runs again right before the take.
  - Moving the parent of many observed nodes was quadratic (the review measured 4.5 s
    for 200,000 nodes; the hostile case now takes 0.75 s for its whole page). A stale
    list of a node that moved many times walked the whole chain on each read (the
    review measured 12 ms per read at 400,000 moves); now once.
  - A `javascript:` link whose bytes hide the scheme did nothing in a frame without a
    realm; Escape counted as a user activation; `unhandledrejection` interleaved
    windows; an `iframe` matched `:focus`, which it never does in Chromium.
  - The first fix for the hidden link had no origin check, so a frame of another
    origin could have run a script in a same-origin frame by naming it; a re-read and
    the review of the fixes found that before any commit. It now needs the same
    origin, and a target for a new browsing context runs nothing.
- A control case showed that the probe tool gives each page an activation at its load,
  so a case about activation must wait past its five seconds.
- Known limit: repeated moves grow the arena, so a subtree that moves back and
  forth in a loop ends at the node limit. Focus re-entrancy and a few other
  measured differences stay as departures (ADR 0031).
- Next: feature 13, runtimes per origin and cross-origin objects, on the owner's
  request.

## 2026-11-05: M9 feature 12b1: scripts in same-origin frames

- A frame document of the top-level document's origin runs its scripts in a
  realm of the page's runtime (ADR 0031 "Done (feature 12b1)"): classic and
  module scripts, `defer`, `async`, `document.write`, the load events in
  Chromium's order, timers, animation frames, observers and media queries per
  document.
- Window members: `contentWindow`, `contentDocument`, `frames`, `length`, index
  and named access, `parent`, `top`, `frameElement`, `opener`, `name`, `closed`,
  `origin`, and `location` of a frame with the sandbox rules. `--eval-frame` and
  the automation `page.evaluate` now run in frames.
- `appendChild` of an `iframe` makes the frame inside the call, with `load` for
  `about:blank`; a removal destroys it inside the call. A navigation started at
  insertion keeps the `Window` of the initial document. A kept window of a removed
  frame works as measured.
- Design: the page shares a frame registry with its runtime for the length of a
  task, and a document is lent at the first switch to it, so a task costs the
  documents it touches. A frame that no script touches has no realm. 256 realms
  per runtime.
- Chromium 148: 22 cases `scripted-*`, three equal runs.
- Found in two reviews, then fixed:
  - A sandbox without `allow-scripts` ran scripts once a parent had read
    `contentWindow`, because `scripts_off` only stopped script elements. It now also
    stops handler attributes, `javascript:` URLs and that window's timers. The
    reviewer proposed to stop animation frames too; the measurement said no:
    they run in Chromium, as do observers and listeners that the parent adds.
  - A navigation read its sandbox flags at the commit. It now has those of its
    start, also for a change of `sandbox` later in the same task.
  - `document.cookie` and `localStorage` did not work in `about:blank` and
    `about:srcdoc` frames; they now use the creator's URL.
  - A time limit in a frame's `load` listener held the page's load until the
    timeout. `delete window[0]` returned `true`. A script that only an
    ISO-2022-JP escape hides, or that only the HTTP `charset` can show, lost its
    realm.
- Known limit: the budget of 256 realms counts every document that ever had a
  realm, so a long-lived page that replaces same-origin frames with scripts stops
  running scripts in new frames after 255 (roadmap, backlog from M9).
- Next: 12b2, adoption across arenas, the incumbent document, the window that gets
  an error, input events to frame listeners.

## 2026-11-05: M9 feature 12a: `WindowProxy` and per-document binding state

- Plumbing for scripts in frames (ADR 0031 section 5, ADR 0026 section 17,
  ADR 0028 M9 notes). A runtime still has one document, so no page changes,
  except `Object.freeze(window)`, which now throws as in Chromium.
- `js`: public `create_realm`, the global this value of a realm, and
  `ObjectKind::WindowProxy`, which forwards to its target. `this`,
  `globalThis`, sloppy `this`, indirect eval and getter receivers give the
  proxy; the raw global object never reaches script. A proxy without a target
  throws `SecurityError` through host hooks; feature 13 writes the
  cross-origin rules. A native now runs in its own realm, and `HostSlot` holds
  the object's realm.
- Inline cache: `SiteCache::WindowProperty` names the target by identity and
  checks the watch epoch. A retarget misses by identity. `window.x` had no
  cache before: reads now take 0.48 of the old time, writes 0.32.
- `web`: the top-level window sits behind a proxy. `WebState` keeps the
  agent's state, and `DocState` holds what names a node or belongs to a
  `Window`. A native switches to the document of its `this`; the common path
  costs one load and one comparison. The host data word of a wrapper packs
  document key and node index, and a node of another document gives a
  `TypeError` until 12b adopts across arenas. Tasks remember their document.
- Found in review, then fixed: the documents of a runtime share the cell that
  says a mutation registry asks for attention. A record from a hook of B was
  lost if the next native belonged to A, and a termination left B's observers
  dead. A switch now queues what the leaving document asked for, and a
  termination resets every document. `create_realm` now stops at 2,048 realms.
- Chromium 148: `windowproxy-top`, 14 queries, three equal runs. It found the
  `Cannot freeze` and `Cannot seal` errors, the immutable prototype error, the
  proxy as getter `this`, and the wording of index keys in set and define.
- Costs: geomean over 114 `vm_bench` rows 1.0017; bindings per iteration
  0.96 to 1.01; pages by callgrind -0.04 % to +0.2 %; BBC hydrated in 2.83 s
  (budget 4.60 s). A bare `document` read costs +2.5 % per iteration, because
  the proxy is its `this` and the brand check looks through it.
- test262: 40,574, unchanged. JS off: snapshot identical. JS on:
  `compare --js` unchanged. 5 new hostile cases.
- Next: 12b, scripts in same-origin frames.

## 2026-11-05: M9 feature 11: input in frames

- Frame documents take the pointer, the wheel, the keys, focus, Tab and
  selection (ADR 0031 section 8). Input in a frame runs the page's own
  input code with the frame's document in `Page::doc` (`Page::in_frame`).
  Routing (the hit test through frames, the focus chain, the scroll chain)
  runs in the page's context, once per document on the path.
- Hit test: `DisplayList::hit_test_with` reports a frame, and
  `Page::route_at` maps the point into the frame's viewport. All frames
  share one work budget of 40 ms for the call. The depth is bounded by 32.
- Hover is per document. A press of the primary button that starts in a
  frame keeps the following pointer events in that frame until the release.
- Links and forms navigate the frame of their `target` (`_top`, `_parent`,
  names; `_blank` and unknown names stay in the source frame). A
  cross-origin frame does not navigate the top level (Chromium allows it
  after a click; swb has no activation tracking).
- The sandbox now gates navigation and forms (found in review, then
  measured): a sandboxed frame navigates itself and its descendants, and
  the top level with an `allow-top-navigation` token; without
  `allow-forms` its forms do not submit; without `allow-popups` `_blank`
  does nothing. Without a sandbox, a frame may navigate a frame whose
  document, or the document of one of whose ancestors, has its origin. So a
  cross-origin frame may not navigate its parent. Names compare exactly.
- Wheel and scroll keys chain from the frame to the parent. `scrolling=no`
  hands them on. A wheel turn at the end of a frame does not carry over.
- The focus is a chain of frames. The parent's `activeElement` is the
  `iframe`, which does not match `:focus`. Tab treats a frame as its
  content; a frame with nothing focusable is a stop of its own.
  `hasFocus()` now follows the window's focus.
- Chromium 148, 79 probe cases (`focus`, `wheel-scroll`, 77 `input-*`),
  three equal runs. The parent's scripts see boundary events on the
  `iframe` only, never `mousemove` or `wheel` over a frame's content. A
  press in a frame leaves the parent silent. Hidden and `tabindex=-1`
  frames are skipped by Tab. Removing the focused frame sets the parent's
  `hasFocus()` to false. A click into a frame clears the parent's
  selection, but a frame keeps its selection when it loses the focus. 14
  queries read what a frame's scripts logged and wait for feature 12.
- Automation: `page.frames`, `frameId` on `dom.*`, `page.consoleMessages`
  and the point-taking `input.*` methods. `page.evaluate` with a `frameId`
  errors until feature 12. Tools: `--eval-frame=PATH`, the `frame` option
  of the probe tool and of replay.
- Two fixes found on the way: lazy images in frame documents never loaded
  with JavaScript on (the check ran for the page's document only), and a
  Tab collected all element boxes once per element (55 ms per Tab on 1,000
  frames; now once per step).
- JS off: snapshot identical. JS on: `compare --js` unchanged. Instructions
  per `mouse_move`: Hacker News 11,116,714 → 11,116,752; Ars Technica
  32,013,379 → 32,008,862; 1,000 visible frames 147,416 → 180,358.
- Next: feature 12 gives `in_frame` the frame's script runtime, so frame
  scripts see these events.

## 2026-11-05: M9 feature 10b: frame rendering

- Frame documents paint (ADR 0031 section 4). The parent's display list
  has `DisplayItem::Frame` with the `iframe` element and its content box.
  The rasterizer gets the frame's list through `ImageSource::frame` and
  draws it in place, clipped and moved to the snapped corner of the box
  minus the frame's scroll offset. So the `iframe`'s opacity, transform,
  clip, rounded corners, filter and mask apply, and the strip's budgets
  cover the frames. Fixed and sticky boxes use the frame's viewport.
- `Page::prepare_frames` brings layouts and display lists up to date
  before each rendering, so the first paint and both screenshots show
  frames. A change in a frame document rebuilds only its list.
- `color-scheme` is a property now. A frame's canvas is transparent when
  the used schemes of its `iframe` and its root are the same, else white
  or rgb(18, 18, 18), and a dark root has white default text (frames only;
  the top-level document stays as it was).
- Chromium 148, 19 probe cases, three equal runs. A `backdrop-filter` in a
  frame reads through it to the parent. A frame at `left: 10.5px` starts
  at pixel 11. Web fonts of a frame do not reach its parent or siblings.
- Each frame document has its own web fonts: the font context holds one
  document's face set and exchanges it around the frame's calls (ADR
  0022), so the top-level text path has no new step.
- New page-wide budgets: 256 MiB of fonts, SVG images in the image budget,
  one 128 MiB cache of SVG renderings, 4 Mi frame items per strip, 1,024
  nested groups in frames.
- JS-off fixture report: all fixture frames are `display: none`; snapshot
  identical. JS on: `compare --js` unchanged, because no frame on the
  targets paints yet. BBC's consent frame sits in a `display: none`
  container until scripts run in frames. A test page with visible frames:
  pixels 0.8946 → 0.9998. Raster of 1,000 small frames: 12 ms.
- Cost for pages without frames (callgrind, Hacker News, per iteration):
  total +0.9 %, style +1.8 % (one more property, `ComputedStyle` 16 bytes
  larger), display list -0.2 %, raster +0.3 %. An idle `render` with 1,000
  offscreen frames takes 0.34 ms (0.042 ms with no frames).
- Review fixes: `only` in `color-scheme` stands first or last in the list
  (`light only dark` is invalid, as in Chromium); a test that a frame's
  text paints the glyphs of its own web font next to a parent with a face
  of the same family.
- That test found a bug from 10a. With JavaScript off, a `srcdoc`
  navigation takes no network completion, so `wait_until_loaded` ended
  before layout had found the web fonts and background images of the page
  and its frames. A screenshot then showed the fallback font. The wait now
  lays out when the load looks done, and checks again.
- Feature 10 is complete. Next: M9 feature 11 (input in frames).

## 2026-11-05: M9 feature 10a: frame tree and loading

- Feature 10 is split: 10a loads and lays out frames, 10b paints them.
- Each `iframe` in a document of the page gets a frame with its own
  `DocumentState` (`engine/src/frames/`, ADR 0031 section 2): first an
  `about:blank` document, then its `srcdoc` or `src`. A change of `src`
  or `srcdoc` and the frame's own `meta refresh` navigate it. Removal
  destroys the frame with its child frames and requests.
- The loader has clients: the requests of a document carry its client,
  and their completions go to that document. A frame document's request
  has the destination `iframe` and its own site for cookies, so a
  cross-site frame sets and sends only `SameSite=None; Secure` cookies.
  `sandbox` without `allow-same-origin` gives an opaque origin.
- A frame delays its parent's `load`, and the `iframe` gets its `load`
  event first (Chromium's order). `iframe` is a replaced element with the
  default size 300×150 (Chromium's boxes within 1 px). A frame document
  lays out in its container's content box.
- Limits: 1,000 frames, depth 32, 64 navigations per frame in 10 s,
  recursion refused when two ancestors have the URL.
- Frame documents run no scripts yet (feature 12), and their content
  does not paint yet (10b).
- Review fixes, in two rounds:
  - With JavaScript on, the removal of the last frame that delayed `load`
    left the page without a `load` event.
  - `srcdoc` and `about:blank` documents use the parent's base URL
    (before: `about:srcdoc`, so relative images made no request).
  - Frames inherit the sandbox flags of their parent frame.
  - `meta refresh` accepts white space alone after the delay.
  - Page-wide budgets for frame documents: 64 MiB of source, 1 Mi nodes,
    64 MiB of unread bodies, 512 MiB of decoded images, 8 MiB of style
    sheets. Before, 200 frames with a 700 KB `srcdoc` took 3.4 GB, and
    1,000 frames loading a 10 MiB file were killed at 4.4 GiB.
  - After a document did not fit, the parse of the next ones stops at
    16 Ki nodes until 64 Ki nodes have gone. A document that reaches this
    limit shows the error document, not its first nodes.
  - The fixtures are about four orders of magnitude below the budgets.
- JS off: snapshot identical; three more requests, all from the fixtures
  (Ars Technica's two tag-manager frames, Craigslist's storage frame).
  JS on: `compare --js` unchanged except Ars Technica (extra elements
  1 → 0). Load times unchanged within the 50 ms resolution of the runs.
- Next: M9 feature 10b (frame rendering).

## 2026-11-05: M9 feature 9: `MessageChannel` and `MessagePort`

- `MessageChannel` and `MessagePort` in one document (ADR 0031 section
  7). A port registry per runtime holds the entanglement and a queue per
  port. A port object holds its entangled port, so a pair that nothing
  reaches is collected together, and a freed object removes its entry.
- Each port has at most one task in the event loop; the next one is
  queued after the listener returns. This gives Chromium's measured
  order against timers and window messages. Port messages have no timer
  clamp, and timers and animation frames still run during an endless
  ping-pong.
- Ports transfer through `port.postMessage`, `window.postMessage` and
  `structuredClone`, with Chromium's error messages. `MessageEvent.ports`
  is one frozen array (before: a new array at each read).
- Budgets: 65,536 waiting messages and 256 MiB for window and port
  messages together, 65,536 live ports. Chromium has no limits.
- Review fix: a port that travels has no object, so the collector
  cannot free it. Ports that travel only in the queues of other
  travelling ports (`c.port1.postMessage(1, [c.port2])` in a loop) were
  never freed, and after about 32,768 iterations the page could make no
  more channels. A sweep now removes the travelling ports that no live
  port, queued task or window message reaches; it runs when enough
  ports have gone since the last one. Also: the message count is given
  back when a transfer fails, the ports of a window message that cannot
  be deserialized are closed, and the port-limit warning is logged once.
- Chromium 148: 10 probe cases, 106 queries, three equal runs. The
  queue starts on any assignment of `onmessage` or `onmessageerror`
  (also `null`), not on `addEventListener`; a received port starts
  disabled; `close()` drops later messages, without a `close` event.
- BBC: React's scheduler uses `MessageChannel` now. The load time and
  the `bbc.rs` record do not change.
- JS-off snapshot identical; `compare --js` of the six JS fixtures
  unchanged.
- Next: M9 feature 10 (frame tree, loading and rendering).

## 2026-11-05: M9 feature 8: BBC test and load-time budget

- `crates/automation/tests/bbc.rs` tests the items 2 to 8 of the BBC
  list against three equal Chromium runs: the cookie banner and its
  cookies, the menu with its News section, both carousels, the Save
  popover, the language dropdown, Register and Sign In, and eight wheel
  steps with the image counts and the requested image URLs. One load has
  26 step groups; a second load follows the banner's settings link. Both
  tests take 7 s in the dev profile. No item failed in swb.
- Review fix: the carousel record read the section (1280 px wide),
  not the row of cards that scrolls, so only the arrows' state was
  checked. It now records the row: Next moves the two rows to their
  ends (`scrollLeft` 1088 of 2336 px and 996 of 2244 px in a scroller of
  1248 px), Previous moves them back to 0, in both browsers.
- The consent frame: Chromium's record run clicks "I agree" in the
  frame in a first group that swb does not run (no frames yet). swb's
  state at the load equals Chromium's state after that group.
- Two differences to Chromium are in the backlog. Scroll anchoring:
  Chromium scrolls the first wheel step 16 px less, so the test sets
  `overflow-anchor: none` in both browsers. The focus fixup rule: when
  "Yes, I agree" hides the focused button, Chromium moves the focus to
  the body; swb keeps it. Chromium's values for both are in
  `tools/probes/web-bbc-gaps.json`.
- Budget: `load` at 0.34 s, the hydrated page at 2.79 s, against
  4.60 s. Chromium hydrates before `load` and swb after it, so the
  hydrated page is the point to compare. Shares of the 2.79 s: script
  execution about 85 %, compile of the 88 scripts 9 % (244 ms), style
  and layout 4 %, image decoding 2.5 %. An instruction profile had
  shown compile at 34 %: compile runs at about 9 G instructions per
  second, the interpreter at about 1.7 G.
- Scope change: the roadmap planned incremental restyle after
  `insertRule` for this feature. Style and layout take 4 % of the time,
  and the budget is met, so it is not built (backlog, with lazy
  compilation and off-thread image decoding).
- JS-off snapshot identical; `compare --js` of the six JS fixtures
  unchanged.
- Next: M9 feature 9 (`MessageChannel` and `MessagePort`).

## 2026-11-04: M9 feature 7: module scripts without imports

- `type=module` scripts, inline and external, run when they need no
  other module. They go through the lists of `defer`, `async` and
  ordered scripts, and a module map per document runs each URL once.
  The fetch is in CORS mode with the strict JavaScript MIME check.
  `Runtime::eval_module_at` runs a module as a strict function with
  `this` undefined and module-local declarations.
- Refused with a warning and an `error` event: `import`, `export`,
  `import()`, `import.meta`, top-level `await` (Chromium runs them; no
  target needs them; GitHub's modules import).
- Chromium 148: 46 probe cases, 53 queries, three equal runs. Findings:
  modules run after the parse in order with `defer` scripts; `type` is
  matched exactly; `nomodule` applies to classic scripts only; a URL
  with another query or fragment is another module; every module
  request has `Origin`.
- BBC: `dotcom-bootstrap.js` runs and the cookie banner appears as in
  Chromium (boxes within 0.02 px). "Yes, I agree" sets `ckns_explicit=2`
  and `ckns_policy=111` as in Chromium; no script error.
  `compare --js bbc`: geometry 0.9915 → 0.9992, missing elements
  22 → 2 (the consent frame). Load 0.31 s → 0.35 s.
- The banner showed a flex rounding error: items of 20 %, 60 % and
  20 % of 976 px wrapped onto two lines. Chromium truncates each size
  to 1/64 px before it adds them up for the line break; swb's line fit
  now does the same (review fix: a fixed tolerance was not enough),
  with a layout test from Chromium's boxes.
- Replay: a request with `Origin` gets that origin as
  `Access-Control-Allow-Origin` (the fixtures keep only `content-type`).
- JS-off snapshot identical; the other JS fixtures unchanged; test262
  unchanged (40,574 pass).
- Next: M9 feature 8 (BBC performance and test).

## 2026-11-04: M9 feature 6: CSSOM style sheets and rules

- `document.styleSheets`, `sheet` of `style` and `link`, `CSSStyleSheet`
  (`cssRules`, `insertRule`, `deleteRule`, the legacy `rules`, `addRule`
  and `removeRule`), `CSSRuleList`, `CSSRule` and its subclasses (style,
  `@media`, `@supports`, `@import`, `@font-face`, `@keyframes`),
  `MediaList`, `HTMLStyleElement.disabled`.
- The parsed sheet is the CSSOM object: `swb_style::cssom::sheet` holds
  shared sheets and rules. The engine builds the stylist from them, and
  the bindings change them. `insertRule` parses only the new rule; a
  change makes the stylist dirty, and the next flush builds the rule
  index once from the kept declaration blocks.
- BBC's scripts use the CSSOM through styled-components only: 786
  `insertRule` and 18 `deleteRule` calls during the load, the same in
  Chromium and swb. Chromium behaviour: 12 probe cases, 59 queries,
  three equal runs (exception messages, `cssText` forms, sheet lifetimes,
  `SecurityError` for the rules of a sheet from another origin).
- BBC hydrates: Register and Sign In, the carousel arrows, and 122 images
  with 51 placeholders, as in Chromium. The only script error left is
  the module script (feature 7). `compare --js bbc`: geometry
  0.1087 → 0.9915; pixels 0.3720 → 0.2471, because the consent frame
  and the cookie banner cover Chromium's viewport and swb shows the
  page under them. Load 0.30 s (budget 4.60 s); with 1.5 s of page time
  the run takes 2.64 s, most of it in scripts after `load`.
- Review fixes, in two rounds:
  - The style data that scripts make is limited to 128 MiB per
    document (estimated). Before, 300 inserts of a 1.8 MB rule took
    29 GB. The estimate follows the parsed form: a text check before the
    parse, then a charge per kept entry (`all:initial` is about 150
    longhand entries, about 13 KB for 16 bytes of text). It covers
    `insertRule`, script-made sheet text, every `rule.style` write and
    `selectorText`. A rule's charge for its declarations follows the
    block after the last write, so a per-frame write does not add up.
  - Sheets that do not apply (`media=print`) stay unparsed. The JS-off
    load of a page with large print sheets is back to 64 ms (314 ms
    before the fix).
  - `ownerNode` processes pending DOM changes first. A write of a
    `style` element's children or text gives a new sheet, as in
    Chromium (90 probe queries now).
- JS-off snapshot identical; the other JS fixtures unchanged.
- Next: M9 feature 7 (module scripts).

## 2026-11-04: M9 feature 5: `backdrop-filter`

- `backdrop-filter` uses the grammar, computed value and serialization
  of `filter`. A value other than `none` makes a stacking context and a
  containing block for absolute and fixed descendants. Chromium 148 has
  no `-webkit-backdrop-filter`, so swb has no alias either.
- Paint: a new display item before the box's own painting. The raster
  takes what the backdrop root painted before the box, clips it to the
  border box with its rounded corners, runs the `filter` steps on it and
  draws the result source-over. The `filter` budgets apply.
- Chromium measurements (131 probe cases, three equal runs): the edge
  of the blur mirrors the backdrop (`abcd|dcba`), and the mirror is made
  once before the three box-blur passes. Backdrop roots are the root
  element, `opacity` < 1, any `filter` (also an identity filter), masks,
  `clip-path`, `backdrop-filter` and `will-change` of these; transforms,
  `overflow`, fixed position, `isolation` and `contain: paint` are not.
  The box's own opacity applies to the backdrop and the box separately.
- `will-change: opacity|filter|backdrop-filter|mask|clip-path` now makes
  a stacking context, and `will-change: filter|backdrop-filter` also a
  containing block (review fix; measured). The JS-off snapshot does not
  change.
- Ars Technica's grid settings dialog: 21 pixel points of the blurred
  backdrop are within 3 levels of Chromium. Ars Technica meets its list
  in roadmap M9. Load 0.66 s (budget 1.74 s); the frame with the
  full-viewport `blur(8px)` takes 36.5 ms (release), 6.5 ms without it.
- Departures (ADR 0033): a backdrop inside a rotated, scaled or skewed
  group is empty; the backdrop ends at the edge of the surface (the
  review showed that a box taller than the window gets a wrong band at
  the window edges in the GUI; backlog); `drop-shadow()` at the box edge
  reads transparent pixels where Chromium reads the mirrored image;
  `mix-blend-mode` does not exist in swb.
- Next: M9 feature 6 (CSSOM sheets and rules).

## 2026-11-01: M9 feature 4: lazy images

- `img loading=lazy` waits until its box comes within 3000 px of the
  viewport vertically or 1500 px horizontally. Both distances were
  measured in Chromium 148; they do not depend on the viewport size or
  on the way the page scrolls. An element without a box never loads.
- With JavaScript off, Chromium loads every image at once: the HTML spec
  turns lazy loading off without scripting, so that a page cannot track
  the scroll position through image requests. swb does the same, and
  the JS-off output does not change.
- Ars Technica requests 20 photos at load (before: 45) and 37 after a
  scroll to the end and back, the same sets as Chromium. BBC requests 21
  images (before: 72). `compare --js` scores do not change: the
  references show the same pixels either way.
- The review found that one hidden lazy image made a page that changes
  the DOM in every frame 25 times slower (a full layout and a walk of all
  boxes per frame). The check now lays out only for a scroll, a viewport
  change or a new lazy image, and otherwise uses the layouts that happen
  anyway: 30.7 s → 1.49 s (1.10 s without the image).
- ADR 0032. BBC's placeholder timeline needs hydration (feature 6) and
  moves to the BBC test of feature 8.
- Next: M9 feature 5 (`backdrop-filter`).

## 2026-11-01: M9 feature 3: `Intl`, minimal

- `Intl.DateTimeFormat`, `NumberFormat`, `RelativeTimeFormat` and
  `getCanonicalLocales` for `en`, `en-US` and `en-GB`; other locales
  resolve to `en-US`. The `toLocale*String` methods of `Date`, `Number`
  and `BigInt` use them when they get `locales` or `options`; without
  arguments the output does not change.
- The scope came from an inventory of the six JS fixtures: Ars Technica
  formats its story times and dates, BBC its dates, times, durations and
  "yesterday"/"today", Wikipedia uses only `Intl.Collator` (not done).
- Data: CLDR 48 files for `en`, `en_001`, `en_GB` and `root`, and the
  currency digits of `supplementalData.xml`, through a new generator
  (`swbtools js-intl-data`): about 3,000 strings, and `swb-js` grows by
  about 300 KB. No ICU: three locales do not need it (ADR 0027
  section 10).
- The pattern for a set of options comes from UTS #35 skeleton matching.
  The spec leaves the distance rules open; they were fitted to 256 option
  sets in Chromium (253 equal). Chromium 148 prints U+0020, not U+202F,
  in all measured times.
- Craigslist: the site chooses its legacy path by `SharedWorker`, not by
  `Intl`, and its formatjs checks still load the polyfills. Its scores
  do not change.
- Ars Technica shows "5:59 PM" as Chromium does. `compare --js
  ars-technica`: geometry 0.9077 → 0.9956; the other JS fixtures
  unchanged. JS off: snapshot identical. 1,206 probe snippets (81
  departures); six test262 `intl402` groups in the ratchet.
- The review found nine differences from Chromium (currency digits,
  `01 minutes`, invalid tags and options accepted, zone aliases, an
  empty `dayPeriod` result) and a 400 MB copy of a long numeric string;
  all fixed.
- Next: M9 feature 4 (lazy loading).

## 2026-11-01: M9 feature 2: `document.write` during the parse

- `document.write`, `writeln`, `open` and `close` from a script that the
  parser runs. The parser keeps the insertion point as a stack, one level
  per running parser script; the tokenizer reads only the written text
  until it is used up, and then the rest of the document. A written
  inline script runs inside `write`; a written external script blocks
  the parse as in the spec. html5ever's tokenizer did not need a change.
- Bounds, measured in Chromium where it has one: a script that writes
  itself runs 22 times, and the 22nd write is ignored without an error.
  Written text that waits behind a blocking script is capped at 64 MiB
  per document, and at most 100,000 written scripts run per document
  (Chromium has neither cap). The review found that scripts that each
  write two copies of themselves reached 1.1 GiB before the task time
  limit stopped them; the script cap stops them at 284 MiB.
- Departure: a write or `open()` without an insertion point (from a
  timer, a listener, an async script, or after the parse) replaces the
  document in Chromium; swb ignores it with one warning. Feature 15
  brings `document.open` for frame documents.
- Ars Technica has no script error left, and its two A/B scripts request
  their beacon URLs at the same point of the parse as in Chromium.
  `compare --js ars-technica`: pixels 0.9886 → 0.9896; the other JS
  fixtures unchanged. JS off: snapshot identical.
- Next: M9 feature 3 (`Intl`, minimal).

## 2026-11-01: M9 feature 1: small DOM gaps, Ars Technica test

- Alpine.js now starts on Ars Technica. Two defects stopped it: no
  `ShadowRoot` interface (Alpine tests `instanceof ShadowRoot`), and the
  parser gave a parsed `xmlns` attribute the empty prefix, so its name
  was `:xmlns`. The prefix is now null, as in the HTML parser spec.
- Also new: `document.domain` (the setter checks, then has no effect, as
  in Chromium's origin-keyed agent clusters) and `originAgentCluster`;
  empty `navigator.plugins` and `mimeTypes` (Chromium headless is empty
  too); `window.postMessage` to the own window with the message queue
  limits of ADR 0031 section 11; `:focus-visible` with the input
  modality (73 Chromium cases: after a mouse click, a script `focus()`
  does not show the ring).
- Tools: `compare --js` leaves out `script`, `style`, `link`, `meta`,
  `noscript` and unboxed `iframe` elements. A tree alignment was tried
  and not kept: it scored the failed BBC hydration much lower and gave
  no gain on Ars Technica. A `record` step reads page state between
  steps.
- `ars_technica.rs` drives items 1 to 6 of the Ars Technica list (the
  consent dialog, the sections menu, the theme switch, the two dialogs,
  the view switcher, the sticky header) and equals Chromium's records
  and pixel samples. Only the two `document.write` errors remain.
- `compare --js ars-technica`: geometry 0.8997 → 0.9077, pixels 0.9885
  → 0.9886; the other JS fixtures unchanged. JS off: snapshot identical.
- Next: M9 feature 2 (`document.write` during the parse).

## 2026-11-01: M9 plan: Ars Technica and BBC with JavaScript, frames

- The owner chose the next milestone: Ars Technica and BBC with
  JavaScript on, frames in, media out (ground rules). A second rule:
  a feature that works without JavaScript in other browsers works in
  swb with JavaScript off once swb has it; frames therefore render with
  JavaScript off too.
- Diagnosis (roadmap M9 step 1): three small defects stop Alpine.js on
  Ars Technica (no `ShadowRoot`, `Attr.name` `:xmlns`, no
  `document.write`); BBC does not hydrate because swb has no CSSOM for
  sheets and rules (styled-components), and its cookie banner is a
  module script. Both lack `Intl`, lazy loading and `backdrop-filter`.
  `compare --js`: Ars Technica 0.9006 / 0.9895, BBC 0.1087 / 0.3720.
- Design: ADR 0031 (frames), accepted. One script runtime per origin
  per page (Chromium 148 keys agent clusters by origin, measured), the
  `WindowProxy` object kind, one document state per frame, nested
  display lists, `postMessage` and `MessageChannel`, frames with
  JavaScript off, page-wide limits. 21 probe cases in
  `tools/probes/web-frames.json`.
- The owner confirmed the "what works" lists of both pages and the
  ADR's decisions (no joint session history, the page-wide limits,
  storage keyed by top-level site and origin, no top-level navigation
  from cross-origin frames).
- Next: M9 feature 1 (small DOM gaps, `compare` alignment).

## 2026-11-01: M8 maintenance; end of M8

- Two reviewers read the Web API layer (`web`, `webidl`) and the other
  M8 code, the tools and the docs; one implementer session applied 28
  of the 34 items. Six were wrong or would change behaviour.
  - Duplicates removed: one helper fires a trusted event at an object
    target (six copies before); one `window_object` for the SameObject
    getters of the window; one rejected-promise helper; one MIME
    essence parser; one set of segment builders for ellipses and
    rounded rectangles in layout; the CSSOM string helpers use those of
    `swb_css`; the test helpers of the engine, automation and web tests
    live in `tests/common/mod.rs`.
  - Dead code removed, and twelve `net` exports narrowed to
    `pub(crate)`. The tools lost the code for a swb without `--js`,
    `--now`, `--eval` or `--steps`.
  - Splits along existing seams: `performance/` (navigation timing),
    `raster/gradient.rs`, and `probe.py` into case parsing, output
    format and the case server.
  - Docs: statements that named done features as future work, wrong
    counts and file names (module lists, architecture, testing,
    automation, ADR 0028).
- Proof of no behaviour change: the JS-off snapshot is identical;
  `compare --js` unchanged (senko-net 0.9990, Hacker News 0.9986,
  Wikipedia 0.9967, Craigslist 0.9976 pixels); hostile set as before.
- Left: the quote handling of `charset=` and `boundary=` differs (a
  behaviour change, backlog); two test `settle` helpers with other
  bounds; the rounded rectangle of the rasterizer keeps its own path.
- Process: the first M8 build-up filled the disk (about 320 GB of build
  output in three trees). Debug builds are now cleaned after each
  commit, agent worktrees are removed after their hand-off, and agents
  stop below 60 GB free.

Next: the owner chooses the next milestone.

## 2026-11-01: M8 feature 12d, link preview and search typeahead; exit of feature 12

- The Wikipedia fixture has 15 more entries, recorded with `swb
  --record-missing`: the REST summary of the previewed link and its
  image, the typeahead and ULS modules, and the search responses for
  "web" with their thumbnails.
- The link preview and the search typeahead (Codex, Vue 3) equal
  Chromium's in DOM, attributes, `aria-*` state and rectangles, without
  an engine change. The test now drives the suggestions, ArrowDown,
  ArrowUp, Escape and a click outside: 55 step groups, 56 records.
- Not drawn: `box-shadow` (the shadows of the preview and the menu) and
  the ellipsis of `text-overflow` (backlog).
- Exit of feature 12: `compare --js` geometry 0.9991, pixels 0.9967
  (JS off 0.9977 and 0.9936); `load` at 0.285 s of 0.7 s; no script
  error. Target 3 has its JavaScript text.

Next: feature 12 was the last feature of M8; the end-of-milestone
maintenance (CLAUDE.md) follows when the owner starts it.

## 2026-10-31: M8 feature 12c, filter and premultiplied gradients

- `filter` and `-webkit-filter`: all filter functions, parsed, computed
  and serialized as in Chromium; painted as one layer per element, with
  `blur()` and `drop-shadow()` (`url()` parses and paints as `none`). A
  filter makes a stacking context and the containing block of absolute
  and fixed boxes, except on the root element.
- Linear gradients interpolate in premultiplied space, so a fade from a
  transparent color has no gray band.
- Wikipedia's dark theme: the logo and icons are inverted and the images
  dimmed as in Chromium. Dark viewport pixels 0.9514 → 0.9966; the light
  theme is unchanged. The Wikipedia test checks 23 pixel colors after
  the night and day clicks.
- New tool options: the probe query `pixels`, and `swbtools replay
  --screenshots`, `--pixels`.
- The first session stopped when the disk was full (the build output of
  three trees, about 320 GB); a second session finished from its patch.
  Debug builds are now cleaned after each commit.
- Learned: Chromium paints a repeating gradient whose stops are all at
  one position with the last color. The Craigslist load task needs 3.4 s
  of CPU time against the 5 s wall-clock task limit, so on a busy machine
  the page's script is stopped and `compare --js` drops to 0.77; compare
  it on an idle machine.

Next: 12d (typeahead search and a link preview).

## 2026-10-31: M8 feature 12b, contentEditable and clip-path shapes

- `HTMLElement.contentEditable` and `isContentEditable`, without editing.
  `:read-write` now matches every element in an editing host. With them
  VisualEditor starts on Wikipedia (`ve-available`, the accesskey link)
  without a new error.
- `clip-path` basic shapes: `inset()`, `circle()`, `ellipse()`,
  `polygon()`, `path()`, `rect()`, `xywh()` and the geometry boxes. They
  are parsed, computed and serialized as in Chromium (199 probe
  queries), painted for boxes and SVG elements, and hit testing ignores
  the parts outside the clip. Popups now skips its SVG fallback, so
  `compare --js` has no extra boxes.
- The Wikipedia test records the VisualEditor and Popups state.
- Learned: Chromium always fills `path()` with the even-odd rule; the
  default SVG reference box is the stroke box; ResourceLoader writes
  module CSS at animation frames, so the number of `style` elements in
  `head` depends on frame timing (Chromium 4, swb 3, same CSS text).

Next: 12c (the dark theme: `filter`, premultiplied gradients).

## 2026-10-31: M8 feature 12a, tools and test base for Wikipedia

- Diagnosis of feature 12: Wikipedia loads in 0.29 s without a script
  error, and most of its features already behave as in Chromium. The
  gaps are `contentEditable`, `clip-path` shapes, `scroll-margin`, the
  dark theme (`filter`, gradients) and multicol (backlog). Forced style
  runs stay far below the limit, so the style of one element on demand
  is not needed. Split: 12a to 12d (roadmap).
- New command `swbtools replay`: replays a JS fixture in Chromium, runs
  step groups and writes a page record after the load and after each
  group. It reproduces the Craigslist records. Steps `back` and
  `forward` in `--steps` and the probe tool.
- `scroll-margin` and `scroll-padding` for the fragment scroll,
  `scrollIntoView()` and focus scrolling. The anchor scroll of the
  Wikipedia table of contents is now the same as in Chromium (it was
  75 px too far).
- New integration test `wikipedia_web_browser.rs`: 48 step groups, 49
  records equal to Chromium's; 8 s.
- Learned: a click on Wikipedia costs 5 style runs and 4 layout runs in
  swb; Chromium fires `popstate` before the fragment scroll.

Next: 12b (`contentEditable`, `clip-path`).

## 2026-10-31: M8 feature 11e, Chrome-compatible user agent

- The owner decided that swb sends Chrome's user-agent string with
  swb's token at the end (ADR 0030): `... Chrome/148.0.0.0
  Safari/537.36 swb/0.1.0`. `vendor`, `userAgentData` and
  `window.chrome` stay as they were.
- Leaflet now zooms two levels per wheel notch, as in Chromium; the
  Craigslist test sends Chromium's wheel delta (120). `compare --js`
  is unchanged on the three targets.
- Risk, not measured: bot-protection services can see that the
  connection does not look like Chrome's.

Next: feature 12 (Wikipedia), when the owner asks for it.

## 2026-10-31: M8 feature 11d, Craigslist test and exit of feature 11

- Compared the map checks that were left with Chromium. Double click,
  context menu and the SVG circle are equal. After a drag the map is
  equal, but swb fires no `click`. The wheel zooms one level where
  Chromium zooms two: Leaflet halves the wheel delta when the user
  agent does not contain "chrome".
- New integration test `craigslist_posting.rs`: one load of the local
  fixture, 12 step groups (thumbnails, zoom, drag, double click, context
  menu, wheel, reply, print, share, "copy URL"), 13 records equal to
  Chromium's; 5 s.
- Exit of feature 11 met: geometry 0.9804, pixels 0.9976 against the
  legacy reference (left: the favorites item, which needs the hidden
  storage frame); load 3.32 s against the budget of 3.65 s; no script
  error that Chromium does not have.
- Learned: Leaflet picks its wheel factor from the user agent string.
  Whether swb sends a Chrome-compatible user agent is a decision for
  the owner (backlog).

Feature 11 is complete. Next: feature 12 (Wikipedia), when the owner
asks for it.

## 2026-10-31: M8 feature 11c2, window APIs for the Craigslist page

- `alert`, `confirm` and `prompt` are dismissed as in Chromium under
  automation (`undefined`, `false`, `null`); the log shows at most 100
  messages per window. `print()` fires `beforeprint` and `afterprint`,
  or sets the print-when-loaded flag before `load`.
  `navigator.clipboard` rejects `readText` and `writeText` with
  `NotAllowedError`.
- Learned: Chromium's clipboard result depends only on the embedder's
  permission, not on a click or focus. Chromium ignores most `print()`
  calls without a user activation, and which ones depends on the order
  of calls in a browser session; swb has no activation model and always
  fires the events.
- On the page: the reply panel is removed after the failed request
  without a script error, the share menu has 7 choices, "copy URL" and
  print work as in Chromium. Scores unchanged (geometry 0.9804, pixels
  0.9976).
- The map's fullscreen control turned out to be CSS only, so the
  Fullscreen API stays in the backlog.

Next: 11d, the integration test and the exit check of feature 11.

## 2026-10-30: M8 feature 11c1, CSS from scripts for the Craigslist page

- Leaflet uses `translate3d` and the class `leaflet-fade-anim` only if
  `WebKitCSSMatrix` exists, and the thumbnail slider sets `left`,
  `transition-duration` and `transform` only if `'transition' in
  style`. swb now has `DOMMatrixReadOnly`, `DOMMatrix` (`WebKitCSSMatrix`
  is the same object), `DOMPointReadOnly` and `DOMPoint`, and the
  properties `transition` (five longhands), `will-change`,
  `touch-action`, `perspective` and `perspective-origin` with the
  `-webkit-` aliases. The properties are parsed, cascaded, computed and
  serialized, but have no effect on layout and paint.
- An element that sets none of these properties pays one pointer in
  `ComputedStyle`; the style stage changed by +1.3 % (noise about 1 %).
- Learned: Chromium keeps `f64` for the numbers of `matrix()` and for
  angles, but `f32` for lengths and scale factors; it reduces huge angles
  to one turn before the sine; it hangs on `new
  DOMMatrix('perspective(none)')`. The probe tool's Chromium injects
  `transition: none !important`, so the probe cases do not read initial
  transition values.
- `compare --js craigslist-posting` (legacy reference): geometry 0.9412
  → 0.9804, size 0.9542 → 0.9804, relative 0.9150 → 0.9739, pixels
  0.9976. The map pane, slide and tile states after a thumbnail click
  and zoom in and out equal Chromium. JS-off output unchanged.

Next: 11c2, `alert`, `confirm`, `prompt`, `print` and
`navigator.clipboard`.

## 2026-10-30: M8 feature 11b, layout gaps of the Craigslist page

- Auto margins in the cross axis of a flex container now take the free
  space of the line (css-flexbox-1 §8.1, §9.6), win over `align-self`
  and are 0 when the item overflows. On the Craigslist page,
  `section.body` (`margin: 0 auto` in a column flex container) is now
  centred, and about 140 boxes move by 150 px.
- The reply row was 1 px taller. The cause was not the inline-block
  baseline: the flag characters of `.flagIcon` come from a fallback
  font, and swb added that font's ascent and descent to the line height.
  Chromium does this only for `line-height: normal`; swb now does the
  same. This rule comes from probes, not from a spec text.
- Learned: `getComputedStyle` margins already reported the used values;
  the 300 px `margin-right` of the diagnosis was the unplaced item.
- `compare --js craigslist-posting` (legacy reference): geometry
  0.2484 → 0.9412, pixels 0.7040 → 0.9976. JS-off output and the other
  JavaScript targets are unchanged. Probe file with 45 cases, three
  layout tests.

Next: 11c, the web APIs of the page (`WebKitCSSMatrix`, style
declaration properties, `alert`, `navigator.clipboard`, fullscreen).

## 2026-10-30: M8 feature 11a2, global memory allocator

- Measured glibc, mimalloc 2 and 3, and jemalloc (`tikv-jemallocator`)
  as the global allocator. All three candidates load the Craigslist page
  in 3.34 to 3.47 s (glibc 4.09 to 4.28 s; budget 3.65 s), shorten the
  JS-off pipeline by 8 to 12 % and lower the `jsbench` geomean to 0.92
  to 0.94. All three raise the peak RSS (Craigslist 221 MiB with glibc;
  272 with jemalloc, 285 and 346 with mimalloc 2 and 3).
- Both mimalloc versions push two hostile XHR cases past their memory
  limit (up to 2,043 MiB against 1,100; glibc 511, jemalloc 600 to
  707). The cause is not known. Decision: jemalloc, in `swb`, `swb-js`
  and the `vm_bench` example, on every target except Windows with MSVC,
  where the crate does not build (the system allocator stays). ADR 0029.
- Learned: after a large heap is freed, jemalloc returns the memory to
  the system (277 → 122 MiB); glibc and mimalloc keep it. The cost is
  about 35 MiB more RSS on small pages.
- The page loads in 3.41 s. test262, the JS-off snapshot, `compare
  --js` and the hostile set are unchanged.

Next: 11b, layout (auto margins in the cross axis of a flex column, the
1 px of the reply row).

## 2026-10-30: M8 feature 11a, engine speed for the Craigslist page

- Feature 11 started with a diagnosis session. The page's boot script
  tests `window.SharedWorker`; swb has none, so the site serves its
  legacy path: ES5 bundles and a JavaScript `Intl` (formatjs), because
  swb has no `Intl` either. Decision: swb takes that path (no
  `SharedWorker` that does not work, no `Intl` in M8). The four legacy
  files were captured into the local fixture. New tool options
  `--no-shared-worker` and `--no-intl` make Chromium take the same path:
  its rendering is identical, but its jitless task time grows from
  0.149 s to 1.217 s, so the budget of the page is now 3.65 s.
- The owner kept frames out of M8: the site's hidden storage frame
  stays without a document, so the favorites item stays visible and the
  favorite button does nothing (a departure; the geometry exit is 0.95).
- On the legacy path one task ran 5.7 s, past the 5 s task limit
  (Chromium jitless: 1.2 s). Callgrind showed three defects: `split`
  copied every result into a cache that never hit, `a[i]` had no fast
  path for dense arrays (reads past the end walked the prototypes
  through the general steps), and `concat`/`slice` called the species
  steps for every plain array. 11a fixed these and more (small arrays
  in one allocation, function shapes, root shapes, inline truthiness
  tests, kept mark bit vectors). The task now takes 3.97 s and the page
  loads in about 4.1 s; the budget is not met.
- Learned: freeing a large block right after a sweep had freed many
  small ones made glibc consolidate them, a quarter of each collection
  pause. With jemalloc preloaded the page loads in 3.32 s.
- Review: no defect in about 150 cases against Node.js (normal and
  stress). Fixed: a minimum growth of 4 elements cost 33 % more memory
  for arrays that keep one pushed element (an empty array now grows to
  exactly what it needs; load time unchanged), more tests, the heap text
  in performance.md.
- test262 unchanged (40,286 pass, 43 fail, normal and stress); `jsbench`
  geomean 0.99 to 1.00. `compare --js` Craigslist pixels 0.775 → 0.704:
  the page now runs to its end and shows the layout gaps of 11b and 11c.

Next: 11a2, a global memory allocator (mimalloc or jemalloc, by
measurement; ADR 0029).

## 2026-10-30: M8 feature 10b, XMLHttpRequest, image events, Blob and FormData; end of feature 10

- `XMLHttpRequest` (asynchronous; a synchronous `open` throws),
  `XMLHttpRequestUpload`, `ProgressEvent`. The request takes the API
  path of 10a; the events of a response run in one task in Chromium's
  order. An `upload` listener with a body forces a preflight.
- `load` and `error` of images (also `new Image()` outside the
  document and the parser's images) and of `link` style sheets;
  `complete`, `naturalWidth`, `currentSrc`, `img.decode()`. The engine
  watches the `img` elements and queues the events; the page delivers
  them before the window `load`.
- `Blob` (shared vectors, bounded), `File`, `FileReader`, Blob URLs for
  `fetch` and XHR, `FormData` with the `formdata` event (also at form
  submission) and the multipart body, `Response.blob()` and
  `formData()`, `navigator.sendBeacon` with the 64 KiB quota.
- Tests: probes `web-xhr.json`, `web-image-events.json`,
  `web-blob-formdata.json`; the Rust tests run all their cases against a
  simulation of the probe server.
- Learned: Chromium fires `load` again when a script sets the same
  `src`; a GET with an `upload` listener sends no preflight; Chromium
  fires `upload.abort` for a GET aborted after the response headers
  (the standard does not); the multipart boundary is
  `----WebKitFormBoundary` and 16 letters and digits; the beacon quota
  comes back when the request ends.
- Review fixes: four ways for a page to hold gigabytes outside the
  script heap (retained XHR responses, small slices of large Blobs,
  Blob URL requests in a loop, request headers). Bytes held by script
  objects are now charged to the heap when they arrive, and a task ends
  with a collection when one is due; the four hostile cases stay under
  0.5 GB. Also: the image watch table drops finished watches, two
  `abort()` event orders follow Chromium, and an XHR that the page did
  not reference lost its events when a collection ran.
- Delta review and its tests: waiting Blob URL requests and
  `FileReader` reads kept dropped blobs alive (now 256 MiB per
  document). The document's handler map traced the `on*` handlers of
  XHR, `FileReader`, `AbortSignal` and `MediaQueryList` objects as roots,
  so every XHR with an `onload` handler lived until the document ended;
  the handlers now live in the object's own data. That change showed two
  objects that could be collected before their last event (a
  `FileReader`, an `AbortSignal.timeout()` signal); a test in the GC
  stress mode covers them.
- JS off: snapshot identical; runtime heap +687 bytes. Hostile set
  259 cases (15 new). `compare --js` of the three JS targets unchanged:
  Craigslist still lacks four polyfill files that its boot script
  injects.

Next: feature 11 (the Craigslist posting page). Its first step:
capture the four missing polyfill files into the fixture.

## 2026-10-30: M8 feature 10a, fetch and CORS

- `net` knows all methods, the request, credentials and redirect
  modes, the CORS check, the preflight with a cache and the filtered
  responses. `net::fetch_request` applies them in the loader's workers,
  in one place. Cookies go as the credentials mode says.
- The replay answers preflights, reflects the origin and reads
  `replay_patterns` from `fixture.json`, as the Chromium routing does.
  The local Craigslist fixture needs 22 entries instead of 481.
- New: `fetch`, `Headers`, `Request`, `Response` (the body is read
  whole; `body` is `null`; `blob()` and `formData()` wait for 10b),
  `AbortController`, `AbortSignal` (`abort`, `timeout`, `any`, the
  `signal` option of `addEventListener`). At most 64 requests per
  document run and 16,384 wait.
- Tools: the probe's case server has two origins, status, headers and
  `OPTIONS` answers per resource and a request log, so a probe can show
  whether a preflight ran and whether cookies went. The hostile runner
  can start a server that never answers.
- Learned: Chromium's `*` in `Access-Control-Allow-Headers` also covers
  `Authorization`; an unread body rejects after an abort. ureq reused a
  pooled connection that an HTTP/1.0 server had closed, and 15 of 40
  parallel requests failed until a retry was added. With `fetch`
  present, MediaWiki no longer loads `web2017-polyfills`: Wikipedia
  `compare --js` geometry .425 → .999.
- Review fixes: the memory of `fetch()` outside the script heap is
  bounded by a budget of 256 MiB per document (64 large responses with
  a busy page went from 3.9 GB to 0.29 GB, 64 large request bodies from
  4.4 GB to 0.41 GB); `fetch()` requests have 8 workers of their own,
  at most 6 per host, so a hung server cannot block the page's loads; a
  POST is never sent twice (ureq does not tell whether a connection
  came from the pool, so non-idempotent methods use a new connection);
  `redirect: 'manual'` to `ftp:` or `file:` is an opaque redirect, as
  in Chromium. The delta review found that a navigation kept the old
  document's hung calls in their places; they are now dropped as on a
  stop.
- JS off: snapshot identical; runtime heap +645 bytes. Hostile set 244
  cases, 243 ok + the known failure (9 new).

Next: 10b (`XMLHttpRequest`, `sendBeacon`, `FormData`, `Blob`,
`FileReader`, `load` and `error` of inserted images and style sheets).

## 2026-10-30: M8 feature 9b2, constraint validation; end of feature 9

- `forms/validity.rs` computes the ten validity states of a control on
  demand: required, `email` and `url` types, `pattern` with the `v`
  flag, length after a user edit, `min`/`max`/`step` of numbers and of
  the date and time types, bad input, custom messages. One computation
  serves style (`:valid`, `:invalid`, also of `form` and `fieldset`;
  new `:user-valid` and `:user-invalid`), the script API
  (`ValidityState`, `validationMessage`, `checkValidity()`,
  `reportValidity()`, `setCustomValidity()`) and the blocked
  submissions, with scripts on and off.
- `validationMessage` gives Chromium's English texts, measured for each
  state and type. `invalid` events and focus follow Chromium: every
  failing control gets an event, and focus goes to the first control
  whose event nobody canceled.
- New: `labels` (a live `NodeList`); the `select` and `selectionchange`
  events of text controls.
- Learned: an unnamed radio button is never missing; a read-only
  checkbox is barred from validation. A `pattern` match runs in Rust
  during style, outside the interpreter's time checks, so the matches
  of one pass share a step budget; a match that runs out of steps
  counts as valid.
- Review fixes: the cache of compiled patterns is bounded (a loop of new
  patterns grew to 1.6 GB); one match has its own step limit, and a
  result that depends on the steps the other matches of the pass used
  is not remembered (an unrelated control stayed valid for good). The
  delta review found two more: a cheap match was charged 20,000 steps,
  so a style update decided only 100 patterns; compiles had no bound
  (300 slow patterns took 28 s in one style update; a pass now compiles
  at most 128 KiB of pattern text).
- JS off: snapshot identical; `compare --js` scores and console errors
  unchanged; runtime heap +77 bytes. Hostile set 235 cases, 234 ok +
  the known failure (7 new).

Feature 9 is complete. Next: feature 10 (network from scripts).

## 2026-10-30: M8 feature 9b1, forms from scripts (first half)

- Most of the 9b list was done in 6c1, 6d1 and 6d2. A new probe file
  (`web-forms-script.json`, 111 queries) found the remaining gaps against
  Chromium. Fixed: the dirtiness flag is per option, as the standard says
  (it was per select); a `type` change keeps the value (sanitized) and the
  checkedness; a checked radio button moved to another form wins its new
  group; keys on a select fire `input` and `change`; `output` follows its
  value mode flag on reset; an indeterminate checkbox is not `:checked`.
- New: the selection members of `input` and `textarea`
  (`selectionStart`, `selectionEnd`, `selectionDirection`, `select()`,
  `setSelectionRange()`, `setRangeText()`) over `TextEdit`, with UTF-16
  offsets for scripts (`web-forms-selection.json`, 33 queries).
- Learned: native work that a script repeats (100,000
  `setSelectionRange()` calls on a 20 MiB value) needs
  `Runtime::check_time`: the interpreter's countdown does not see the time
  spent in native calls. `[LegacyOverrideBuiltIns]` on the form (a control
  named `submit` hides `form.submit` in Chromium) makes every property read
  of a form build its control list; measured 14 times slower with 5,000
  controls, so swb leaves it out.
- Review fixes: the removal of `type` now runs the type change steps; a
  `selected` attribute write keeps the form state valid instead of a
  rebuild of the document's forms (a loop over 3,000 options took 1 s).
- JS off: snapshot identical; `compare --js` scores and console errors
  unchanged; runtime heap unchanged. Hostile set 228 cases, 227 ok + the
  known failure (3 new).

Next: feature 9b2 (constraint validation, `labels`, selection events).

## 2026-10-30: M8 feature 9a, observers

- `MutationObserver`: a registry of Rust data is the document's mutation
  sink from the first `observe()`; records are JavaScript objects only at
  delivery or `takeRecords()`. The delivery microtask is queued after
  native calls and at checkpoints, so promise jobs keep Chromium's order.
  An observer lives from `observe()` to `disconnect()`; at most 131,072
  records and 500,000 transient registered observers wait.
- `IntersectionObserver` and `ResizeObserver` run in the rendering update
  after the animation frame callbacks. Frames are due while observers
  exist and something changed (DOM, style, layout, scroll offsets,
  viewport); a page that only observes stays idle.
- Learned from Chromium: its record order for a move inside one parent,
  `normalize` and `splitText` differs from the DOM standard (`dom` now
  follows Chromium); `textContent` with the same text replaces the node
  when an observer exists; the parser makes a microtask checkpoint before
  each parser-inserted script (HTML has the step; swb lacked it); the
  order of intersection callbacks of several observers changes between
  runs.
- Review fixes: the record bound fits the 256 MiB heap now (131,072
  records; 1,000,000 stopped the scripts at delivery); the work of the
  mutation sink counts against the task's time limit; the observer and
  target lists are indexed, so 100,000 targets cost milliseconds; resize
  sizes are layout units and percent root margins whole pixels, as in
  Chromium.
- Probes: 342 queries in three files, three equal Chromium runs; 8 listed
  departures. `compare --js` scores and console errors unchanged; JS off:
  snapshot identical; runtime heap +574 bytes. Hostile set 225 cases, 224
  ok + the known failure (6 new).

Next: feature 9b (forms from scripts).

## 2026-10-29: M8 feature 8b, cookies and storage

- `document.cookie` reads and writes the page's jar through the
  non-HTTP API of RFC 6265bis: scripts never set, replace, delete or
  read `HttpOnly` cookies. Fixture replay has an in-memory jar that only
  scripts fill. Documents that are not `http:`/`https:` or have no
  browsing context read "" and ignore writes; `data:` throws.
- `localStorage` and `sessionStorage`: `Storage` objects with named
  properties over a store that the page owns, per origin, in memory.
  Chromium's quota: 5,242,880 UTF-16 code units per area. swb adds
  100,000 keys per area and 64 MiB over all areas. No `storage` event:
  there is no second document in M8.
- Learned from Chromium: a cookie rewritten with a new value moves
  behind the others, with the same value it keeps its place;
  `Partitioned` needs `Secure`; `__Host-` accepts `Domain=<IP host>`;
  a tab in a script's cookie rejects it; `file:` pages share one
  storage area; the key order of `Storage` is a hash order.
- Review fixes: a cookie rewritten with the same value moved behind the
  others; the total storage bound counted UTF-16 units of UTF-8 strings,
  and a shorter value kept the allocation of the longer one.
- Targets: Wikipedia's `document.cookie` error is gone. Its scripts now
  run further and ask for `web2017-polyfills` (no `IntersectionObserver`
  and `fetch` yet), a `load.php` batch that the fixture lacks, so 10
  collapsible tables stay hidden: `compare --js` geometry .181 → .425,
  but size .705 → .465 and relative .635 → .461 until features 9a and
  10a. Other targets unchanged; JS off: snapshot identical. Hostile set
  219 cases, 218 ok + the known failure (3 new).

Next: feature 9a (`MutationObserver`, `IntersectionObserver`,
`ResizeObserver`).

## 2026-10-29: M8 feature 8a2, `navigator`, `performance`, `crypto`, text codecs, idle callbacks

- `navigator` with stable values that do not claim to be Chromium;
  `userAgent` is swb's string. `webdriver` is false: swb's automation
  is not WebDriver.
- `performance`: the entry buffer with `mark`, `measure` (all option
  forms, Chromium's errors), `getEntries*`, `clear*`, `timing`,
  `navigation` and the navigation entry. The runtime records the load
  milestones; the request phases are 0 (the loader gives no times).
  `PerformanceObserver` delivers in a task after the microtasks of the
  script, as Chromium does.
- `crypto.getRandomValues` and `randomUUID` over `getrandom`; `atob` and
  `btoa` with the forgiving base64; `TextEncoder` and `TextDecoder` over
  `encoding_rs`.
- `requestIdleCallback` is step 4 of the event loop: a period runs when
  no task and no frame is due and lasts until the next task or frame, at
  most 50 ms. A loop of idle callbacks runs 20 times a second and does
  not keep `waitForIdle` waiting. In virtual time `timeRemaining()`
  charges 0.1 ms per call, so loops on it end.
- The generator got static readonly attributes, the buffer source types
  and frozen `FrozenArray` results; `js` got `freeze`,
  `write_buffer_bytes` and `buffer_range`.
- Learned from Chromium: the observer callback runs before a later
  `setTimeout(0)`; `disconnect()` does not allow the other form of
  `observe()`; `getEntries()` sorts stably by `startTime`; documents
  without a browsing context are hidden; the order of idle callbacks and
  animation frames varies between runs; the navigation entry keeps the
  URL of the navigation after `replaceState`.
- Review fixes: the navigation entry's `name` followed `replaceState`;
  `measure()` copied the whole entry buffer at each mark lookup.
- Targets: `compare --js` scores unchanged; no target error was about
  these APIs (the remaining Wikipedia error is `document.cookie`,
  feature 8b). Runtime heap +2.9 KB. Hostile set 216 cases, 215 ok + the
  known failure (5 new).

Next: feature 8b (cookies and storage).

## 2026-10-29: M8 feature 8a1, `URL`, `location`, `history`, `structuredClone`

- Feature 8a is split: 8a1 does URLs, `location`, `history` and
  `structuredClone`; 8a2 does `navigator`, `performance`, `crypto`, the
  text codecs, idle callbacks and visibility.
- `URL` and `URLSearchParams` on the `url` crate with the standard's
  API setters. The crate left an inconsistent URL after an empty host
  on a non-special URL with a port; the setters refuse that case.
- `structuredClone`: a record outside the heap, made and read by
  iterative walks, with `transfer` of `ArrayBuffer`. A small API in
  `js` reads and makes the objects with internal slots (`Date`, `Map`,
  buffers, errors).
- `location` and `history`: navigations from scripts are requests that
  the page carries out after the task; `pushState`, fragment changes,
  `history.length` and `state` act at once through the document's copy
  of the history. 50 entries with their states.
- Learned from Chromium: `popstate` fires inside the `location.hash`
  setter and `hashchange` later as a task; a navigation to the same URL
  replaces the entry; a `location` navigation before the `load` event
  finished replaces it too.
- Review fixes: `location.replace` carried `history.state` into the
  next document, also of another origin, and so did a reload that the
  server redirected to another origin; a same-URL navigation with a
  fragment added an entry; the traversal queue had no bound (a loop of
  `back()` and `go(0)` used 758 MiB).
- Probes `web-url.json`, `web-location-history.json`,
  `web-structured-clone.json`. Craigslist's `location` reads work.
  JS off: snapshot identical. Hostile set 211 cases, 210 ok + the known
  failure (4 new).

Next: feature 8a2.

## 2026-10-29: M8 lazy interfaces

- The Web IDL interfaces are created at their first use. The runtime
  creates the realm, `Window` and `EventTarget`, the named properties
  object, the `CSS` namespace and the serializer. Every other interface
  (interface object, prototype with its members, factory functions) is
  created when a script reads its name on the window, or when the
  bindings make an object of the class (a wrapper, an event, an
  exception).
- Engine: a third internal value, `Value::Lazy`, marks a global
  property whose value the host creates at its first read. The heap's
  [[Get]] walks hand it to the generic path; `[[GetOwnProperty]]` and
  the global lookup create it; the inline caches never hold it. A
  creation runs in a no-GC region and is rolled back when it fails
  (ADR 0028 section 5, "Lazy interfaces notes", and section 6 item 9).
- Generator: a table of the window's properties in the old order, a
  dispatch from class to `define`, and the built-ins that the
  interfaces use, read before any script runs.
- Runtime creation: 1.20 MB → 445 KB of heap, 3.3 → 1.5 ms
  (senko.net). Scripts see no difference: the window's keys, attributes
  and order, the probe files, `compare --js`, test262 and the JS-off
  snapshot are unchanged; the review compared 190 more script cases
  with the base build. Hostile set 207 cases, 206 ok + the known
  failure (2 new).
- Learned: one native function object costs about 370 B, and the
  bindings make about 2,050. Creating the accessor functions only when
  a script reflects them would cut the cost of the interfaces that
  pages use (backlog).

Next: feature 8a (location, history, navigator, performance, URL).

## 2026-10-29: M8 feature 7b2, the rendering update, `innerText`, `matchMedia`

- The scroll methods return `undefined`, and a rejected promise instead
  of an exception when an argument does not convert (Chromium 148). The
  generator has `[SwbRejectsOnError]` for this. Pages that call
  `scrollTo(5)` no longer stop their script.
- `innerText` and `outerText`: the rendered text from the styles (the
  specification's rendered text collection steps, which Chromium follows
  exactly; a style flush, no layout), and the setters with `br`
  elements.
- `matchMedia` and `MediaQueryList` with `change` events after a resize
  or a color scheme change; media queries serialize as in Chromium.
- The rendering update: `resize`, `scroll`, media query changes and
  `requestAnimationFrame` callbacks in HTML's order, on a 60 Hz grid of
  page time (virtual time in headless). Each callback is a task with its
  own deadline. Style and layout stay lazy. A page whose only work is an
  animation loop counts as idle.
- `getBBox`, `getTotalLength` and `createSVGRect` (Chromium's
  `SVGRect`, not `DOMRect`): Leaflet on Craigslist and Wikipedia's
  startup check now see SVG support.
- Probes `web-inner-text.json`, `web-match-media.json`,
  `web-render-update.json`, `web-svg-geometry.json`; the probe tool has
  the steps `viewport` and `colorScheme`. `--eval` runs the due tasks
  between two expressions, as Chromium does between Playwright calls.
- Feature 7 is done: the three JS targets load without forced style or
  layout runs (Wikipedia 90 ms, Hacker News 24 ms, Craigslist 19 ms with
  JavaScript on), and the probe files of feature 7 differ from Chromium
  only in the listed departures.
- Review fixes: `getBBox` and `getTotalLength` compute all the elements
  of an `<svg>` once per layout (a loop over 4,000 paths took 2.1 s,
  now 10 ms). No frame is due after the scripts were stopped: a
  pending scroll kept the virtual-time loop of a stopped page from
  advancing. Elements that swb does not draw (in `defs`, in a nested
  `<svg>`) are listed departures of `getBBox`.
- JS off: snapshot identical, perf within noise. Hostile set 205 cases,
  204 ok + the known failure (4 new). Runtime +19 KB (about 1.20 MB).

Next: feature 8a (window and document APIs), after the lazy creation
of the interface objects (backlog).

## 2026-10-28: M8 feature 7b1, geometry and scrolling from scripts

- Feature 7b is split: 7b1 does the geometry, the scrolls from scripts,
  the window's metrics and the backlog items marked 7b; 7b2 does
  `innerText`, `matchMedia`, the rendering update with
  `requestAnimationFrame` and the SVG geometry methods.
- CSSOM View for scripts: `getBoundingClientRect`, `getClientRects`,
  `offset*`, `client*`, `scroll*`, the scroll methods of the window and
  of elements, `scrollIntoView`, `scrollingElement`, `elementFromPoint`,
  `elementsFromPoint`, `innerWidth`, `devicePixelRatio`, `screen`,
  `screen.orientation`; `DOMRect`, `DOMRectReadOnly`, `DOMRectList`.
- Learned from the probes: Chromium's rectangles are in layout units
  (content size, each padding and each border snapped to 1/64 px),
  transformed boxes in `f32`; `offset*` and `client*` are rounded, not
  pixel-snapped; scroll offsets are whole px; `scroll` events come in
  the order the targets scrolled, also after a scroll back.
- Each read that can lay out flushes once per change and checks the
  task deadline. Two indexes (the boxes of a layout, the client
  rectangles at a scroll state) make reading every element one walk
  (100,000 elements in 1.06 s with JS on).
- Dispatched mouse events get `offsetX` and `layerX` from layout.
  `focus()` scrolls before the next geometry read of the task, not at
  each call, so focus loops stay cheap. `img.width` is the rendered
  width. HTML boxes with `pointer-events: none` are not hit, also for
  the user's clicks with JavaScript off.
- Probes `web-geometry.json` (25 cases, 162 queries) and
  `web-scroll.json` (7 cases, 113 queries), 38 departures with reasons;
  `web-input-real.json` checks `scrollY` after real input.
- Review fixes: a scroll coordinate beyond the `f32` range scrolls to
  0, as in Chromium. Open from the review: the scroll methods throw on
  conversion errors (Chromium returns a rejected promise and the script
  goes on; first item of 7b2), and the scroll of `focus()` is lost if
  the element is removed or hidden before the next geometry read.
- JS off: snapshot identical, perf within noise. Hostile set 201 cases,
  200 ok + the known failure (5 new). Runtime +37 KB (now about
  1.18 MB). The three JS targets force no style or layout run during the
  load.

Next: feature 7b2, `innerText`, `matchMedia` and
`requestAnimationFrame`.

## 2026-10-28: M8 feature 7a2, `getComputedStyle` and layout from scripts

- A script task can lay out: the page lends its font context with the
  document state for each task. 7b's geometry uses the same path.
  Forced runs show in `flushes`.
- `getComputedStyle(element, pseudoElt)` returns a new, live, read-only
  `CSSStyleDeclaration` at each call, as Chromium does. It gives the
  values of every property that `style` computes, in Chromium's form:
  colors with `currentcolor` resolved, lengths in px, sizes, margins,
  paddings and insets from layout in 1/64 px units, transforms as
  `matrix()`, shorthands. `::before`, `::after`, `::marker` and
  `::placeholder` get their own cascade, also without a box.
- A style value needs only the style of the element (the element style
  on demand of 7a1); a layout value needs a layout and one walk of the
  fragment tree per layout.
- Learned: a style or layout flush inside one native call is invisible
  to the interpreter's countdown. A loop of style writes and layout
  reads on 50,000 elements ran past 30 s; the binding now checks the
  task deadline after each read, and the loop stops at the 5 s limit.
- Probe `web-computed-style.json`: 23 cases, 316 queries (with the 843
  values of 7a1 read through `getComputedStyle`); 46 departures with
  their reasons. Three layout differences that now show through
  `getComputedStyle` are in the backlog.
- Review fixes: a margin, padding or inset of a length without a
  percentage is the computed value, not snapped to layout units, as in
  Chromium (`padding: 0.4em` at 16px gave `6.39062px`; Chromium gives
  `6.4px`). If the runtime ever loses the document state, the page now
  takes the system fonts instead of keeping the empty font context.
- JS off: snapshot identical, perf within noise. Hostile set 196 cases,
  195 ok + the known failure (3 new). Runtime +288 bytes.

Next: feature 7b, geometry, scrolling from scripts, `matchMedia` and
`requestAnimationFrame`.

## 2026-10-28: M8 feature 7a1, style from scripts: invalidation, counters, `element.style`

- Feature 7a is split: 7a1 is everything except `getComputedStyle`,
  which is 7a2.
- The journal drain marks the styles dirty only for changes in the
  document. Changes in detached subtrees and in template contents keep
  the styles.
- `focus()` after a DOM change computes the style of the element and
  its ancestors only (`compute_element_styles`, "the style of one
  element on demand" of ADR 0028 section 9). A unit test checks that
  the result equals the full restyle. 2,000 times "append an input,
  `focus()`" on a page of 20,000 elements reached the 5 s task limit;
  now they take 0.21 s.
- Style and layout runs are counted per document, with the runs that
  script queries force apart (`flushes` in `--bench` and `page.info`).
  The loads of the three JS targets force none.
- `element.style`: a `CSSStyleDeclaration` over the `style` attribute
  with Chromium's serialization of specified values (843 measured
  values) and of shorthands. The property names are named properties
  of the object, as in Chromium, so feature tests see what swb parses.
  `CSS.supports` and `CSS.escape`.
- Decisions (ADR 0028 "Feature 7a notes"): the declaration block keeps
  Chromium's text per longhand, validated by swb's parsers; the new
  extended attribute `[SwbPropertyNames]`; `grid`, `mask` and
  multi-layer backgrounds are kept as written.
- Learned from the probes: the property names are own, enumerable data
  properties of each declaration; `delete style.color` is true and
  changes nothing; important declarations move to the end of
  `cssText`; numbers have 6 significant digits; `#hex` and `hsl()`
  become `rgb()`, but color names stay names.
- Review fixes: `outline: auto` sets `outline-style`, as in Chromium
  (it set the color); `CSS.supports` takes `!important` in a
  declaration; the declaration blocks of elements that are not
  connected go when 4,096 blocks exist, since nodes live as long as
  their document and the blocks of thrown-away elements stayed too.
- JS off: snapshot identical, perf within noise. Hostile set 193 cases,
  192 ok + the known failure (5 new).

Next: feature 7a2, `getComputedStyle`.

## 2026-10-25: M8 feature 6d2, the user's input as DOM events

- With JavaScript on, the engine's input is DOM events: pointer and
  mouse events with the hover chains, `click`, `auxclick`, `dblclick`
  and `contextmenu`; `wheel` and `scroll`; `keydown`, `keypress` and
  `keyup`; `beforeinput`, `input` and `change` for edits; focus events
  for every focus change by the user. The default actions run only if
  no listener canceled the event.
- Decision (ADR 0028 "Feature 6d2 notes"): the user's input is the task
  source "user interaction" without a queue of its own. The embedder's
  call is the task and runs at once; the other sources run only in
  `Page::pump`. Each event is one dispatch task, so a listener that
  removes the target changes what follows.
- The trusted `click` runs the activation of 6d1, and the engine skips
  its own action. `summary` and `javascript:` URLs (links and form
  actions) are new; a string result does not replace the document.
- Learned from the probes: a canceled `pointerdown` also suppresses
  `mousedown`, the focus change and the selection; `contextmenu` fires
  on the press on Linux; Enter on a link clicks after `keydown` and
  without `keypress`, Space clicks on `keyup`; `change` fires before
  `blur` and compares with the value before the first edit; the window
  gets `blur` when Tab leaves the page; `wheel` is cancelable only with
  a non-passive listener.
- The probe tool has `steps` (click, type, key, wheel), and swb has
  `--headless --steps=JSON`, so real input runs the same way in both.
  New probe file `web-input-real.json` (45 cases), no difference in
  swb.
- Feature 6 is complete. The Hacker News test passes: `hn.js` runs, its
  `click` listener runs once per click, and the links and the search
  form work as with JavaScript off. `compare --js hacker-news` equals
  the JS-off scores; load time 20 ms with JavaScript on, 19 ms off.
- Review fixes: after the document's scripts stopped at the time
  limit, every click did nothing; input now works as with JavaScript
  off. An image button sends the click point. Pointer moves collected
  the boxes of the whole page for `offsetX` at each move (100,000
  elements, 200 moves: 5.1 s against 1.0 s with JS off); the boxes are
  now cached per layout and scroll position (1.6 s against 1.4 s). A
  `javascript:` URL runs in a queued task, and not for another target
  or a Ctrl, Shift or Alt click, as in Chromium.
- Hostile set 188 cases, 187 ok + the known failure (six new); JS-off
  snapshot identical, perf within noise.

Next: feature 7a, style and layout invalidation from the journal.

## 2026-10-25: M8 feature 6d1, input events from scripts

- Feature 6d is split: 6d1 is the script side, 6d2 the engine's own
  input as DOM events.
- 18 event interfaces from UI Events, Pointer Events and HTML, with
  constructors, init dictionaries and Chromium's conversions, and the
  `createEvent` names that Chromium accepts.
- All `on*` handlers on `HTMLElement`, `SVGElement`, `Document` and
  `Window`. Content attributes compile at their first use with the
  scope chain of document, form owner and element; `return false`
  cancels; `window.onerror` gets five arguments.
- `focus()`, `blur()`, `activeElement` and `hasFocus()` fire the focus
  events in Chromium's order. `click()` and a dispatched `click`
  `MouseEvent` run the activation behaviour: checkboxes and radio
  buttons, links, submit and reset buttons, labels. `submit()`,
  `requestSubmit()` and `reset()` fire their events. The page carries
  out the navigations and scrolls that a script asks for after the
  task.
- Learned from the probes: `click()` fires a `PointerEvent` with
  `pointerId` -1; a nested `focus()` inside a `blur` handler stops the
  first focus change (no `focusin`); removing, disabling or hiding
  (`hidden`) the focused element blurs it, `display: none` does not.
- Two new probe files (149 and 199 queries). A runtime costs 368 KB
  and about 0.9 ms more, for about 480 handler accessors.
- With JavaScript on, the Craigslist posting now differs from JS off in
  17,803 pixels (94,935 before).
- Review fixes: `click()` on a `label` that contains its `input`
  overflowed the stack, because the click at the control bubbled back
  to the label. The label now ignores a click that comes from its
  control, and a flag per label stops other loops (new hostile case).
  Handlers that `body` forwards to the window have no document scope;
  moving the focused element blurs it; `hidden` on an ancestor does not.
- A runtime now costs about 1.13 MB and 3.1 ms at creation, past the
  limit in ADR 0028; lazy creation of the interface objects comes
  before 8a.

Next: feature 6d2, the engine's input as DOM events.

## 2026-10-25: M8 feature 6c2, `Image`, `Option` and the SVG interfaces

- `new Image(width, height)` and `new Option(text, value,
  defaultSelected, selected)` work as in Chromium: `name`, `length`,
  the interface prototype, the error for a call without `new`,
  subclassing with `class extends` and `Reflect.construct`. The
  generator writes `[LegacyFactoryFunction]`; `js` has one new API,
  `Runtime::define_constructor`. test262 and jsbench are unchanged.
- 38 SVG element interfaces and `SVGAnimatedString` come from the SVG 2
  IDL, cut to the members that need no layout. The prototype chains and
  constructor names of the SVG elements match Chromium, and unknown SVG
  names give `SVGElement`. `className` is a live `SVGAnimatedString`;
  `ownerSVGElement`, `viewportElement`, `dataset`, `tabIndex` and
  `classList` work on SVG elements.
- Learned from the probes: `viewportElement` is the nearest `svg`,
  `symbol` or `image` ancestor, and the SVG `tabIndex` is -1 (0 for
  `a`).
- Two new probe files (151 and 102 queries). The SVG departures of the
  older tests are gone, and the older probes lost 14 differences. A
  runtime costs 36 KB more.
- Not done: the SVG geometry members (`getBBox`, `createSVGRect`;
  feature 7b). Target scripts test for them and take their non-SVG
  path. A detached `img` from `new Image()` loads only when it is
  inserted.
- Review fixes: `ownerSVGElement` under `foreignObject`; `new
  Option()` selectedness without the dirty mark (a new engine path
  from the attribute change steps); `SVGStyleElement.disabled`; the
  factory functions read `new.target.prototype` first. A non-object
  `prototype` of `new.target` stays a documented departure (Web IDL
  against Chromium's `Object.prototype`).
- Performance: every attribute write dropped the cache of
  `children`, so a `for...of` loop that writes to the children was
  quadratic (100,000 children: 5.4 s). The child lists now cache
  against `Document::structure_generation`, which only child-list
  changes bump (0.42 s). JS-off load time is 1 % higher on the large
  fixtures; part of it is code placement.

Next: feature 6d, input as DOM events.

## 2026-10-24: M8 feature 6c1, HTML element interfaces and form controls

- Every HTML element has its interface: prototype chains, constructor
  names, `instanceof` and `toString` match Chromium. Unknown names give
  `HTMLUnknownElement`, valid custom element names `HTMLElement`, and
  the document is an `HTMLDocument`. The constructors throw `Illegal
  constructor`.
- The reflected attributes come from the HTML standard's IDL: strings,
  URLs, enumerated attributes with Chromium's missing and invalid value
  defaults, booleans, numbers with their limits, `relList` with
  `supports`, `htmlFor`. `a.href` and the other URL members of `a` and
  `area` use the `url` crate.
- Form controls keep their state in the engine. Scripts read and write
  `value`, `checked`, `selectedIndex` and `selected` through
  `EngineHost`; the writes reach the rendering and the `:checked`,
  `:valid` and `:placeholder-shown` queries. A write to a control that
  has no state yet (a new `input`) waits as a seed for the next rebuild.
  A radio button that a script checks now wins over its group, as HTML
  says.
- Collections: `table.rows`, `tBodies`, `tr.cells` and the insert and
  delete methods, `select.options`, `selectedOptions`, `form.elements`
  with `RadioNodeList`, `fieldset.elements`.
- Learned: with `[LegacyOverrideBuiltIns]` on `form`, every property
  read of a form (`f.appendChild`) rebuilt the control list after each
  change; a loop of 8,000 appends took seconds. `form` has no override
  now (18 ms), so a control named `submit` does not hide `form.submit`.
- The probe `web-html-elements.json` has 62 cases (671 values). The
  older probes lost 13 differences. A runtime with all the interfaces
  costs 725 KB of heap (464 KB before) and the same 1.6 ms to create.
- `new Image()`, `new Option()` and the SVG interfaces move to 6c2:
  `[LegacyFactoryFunction]` needs a `js` API for a native constructor
  with a given prototype.
- Review fixes:
  - Values that scripts write to text controls bypassed the memory
    limits: 400 writes of one 5 MB string reached 6.4 GB and an
    allocation abort. A budget of 32 MiB per document now ends such a
    script; it is low because a visible control costs 70 to 180 bytes
    per character in layout.
  - Fixed against Chromium: a removed select keeps its selectedness;
    `cloneNode` copies value and checkedness; `option.text` skips
    scripts; an inserted checked radio button wins; range clamping,
    `:indeterminate`, the value at a `type` change, the `host` setters.
  - A loop of `checked = true` on new radio buttons rebuilt the form
    state per write (6,000 radios: 4.5 s); now 0.04 s. 30,000
    `option.selected = true` writes went from the time limit to 0.2 s.
- With JavaScript on, the Craigslist posting has no script error but
  differs at the top of the page; Wikipedia stops at a `TypeError`
  (`reading 'match'`). Features 11 and 12 take them up.

Next: feature 6c2, `Image`, `Option` and the SVG interfaces.

## 2026-10-24: M8 feature 6b, DOM queries and markup

- Selectors from scripts: `querySelector`, `querySelectorAll` (a static
  list), `matches`, `closest` and `webkitMatchesSelector` use the
  selector parser of `css` and the matcher of `style`. The new
  `style::Matcher` makes no pass over the document. `:scope` is the
  start element, the dynamic pseudo-classes follow the engine's states,
  and an invalid selector throws Chromium's `SyntaxError`.
- Live lists: `getElementsByTagName`, `...NS`, `getElementsByClassName`,
  `getElementsByName` and the document collections (`forms`, `images`,
  `links`, `scripts`, `anchors`, `embeds`, `plugins`, `applets`). They
  cache their nodes per DOM generation. The lists that scripts make are
  not in the registry, so the collector can free them. `window[name]`
  with several elements gives a live `HTMLCollection`.
- Markup: `innerHTML`, `outerHTML` and `insertAdjacent{HTML,Element,
  Text}` serialize and parse with the HTML algorithms, with Chromium's
  exceptions. The serializer is iterative: a read of a tree 100,000
  levels deep takes 5 ms. Scripts in markup do not run; style sheets and
  images in it apply and load.
- More documents: `DOMParser` (`text/html`), `document.implementation`
  (`createHTMLDocument`, `createDocumentType`, `hasFeature`) and
  `template.content` make documents in the same arena. Nobody renders
  them, their scripts do not run, and each has its own quirks mode and
  scripting flag, so `noscript` in them is markup.
- `hn.js` now runs to the end. The missing `getElementsByClassName` was
  its last error; with JavaScript on, Hacker News still matches its
  JS-off boxes and pixels (821 of 821, 0 pixels).
- The probe `web-dom-query.json` has 78 cases (406 values, three equal
  Chromium runs). swb matches except two departures: a new list object
  per `getElementsBy*` call, and U+FFFD for a lone surrogate in markup.
- Learned: a descendant selector that fails high in a chain of 100,000
  levels walks all ancestors of each element, which is quadratic in the
  depth; without a bound one query ran for over 60 s. One query now
  stops after 100,000,000 steps with a warning (0.7 s).
- Eleven new hostile cases: 166 of 167 pass, plus the known failure
  `nest-div-100000`. JS-off snapshot identical, JS-off page loads within
  1 %.
- Review fixes:
  - `closest` had no step bound (91 s on 100,000 levels); it now stops
    at the query bound (1.2 s). The bound also counts each selector of
    a list, so a list of 200,000 selectors takes 1.0 s, not 9.2 s.
  - Live lists rebuilt in full after each change, so a drain loop
    `while (r.children.length) r.removeChild(r.children[0])` was
    quadratic (50,000 children: 3.06 s). Lists now walk only as far as
    the item asked for, and each node keeps its child count and
    element-child count, so `length` of `children` and `childNodes` is
    O(1). The same loop takes 0.07 s; memory grows by 8 bytes per node
    (0.5 % on a page of 900,000 nodes).
  - An `innerHTML` write of `<p>x` makes 2 nodes instead of 3: the
    parse reuses an empty fragment, and `insertAdjacentHTML` keeps one
    stand-in `body` per document.
  - Found, not fixed: in the `table` fragment case, html5ever ignores
    `tbody` and `tfoot` after `thead` (backlog).

Next: feature 6c, the HTML element interfaces.

## 2026-10-24: M8 feature 6a, DOM tree changes and attributes

- Scripts can now change the DOM: `insertBefore`, `appendChild`,
  `replaceChild`, `removeChild`, `append`, `prepend`,
  `replaceChildren`, `before`, `after`, `replaceWith`, `remove`,
  `cloneNode`, `importNode`, `adoptNode`, `normalize`, `textContent`,
  `nodeValue`, the `CharacterData` methods, `splitText`,
  `compareDocumentPosition`, `isEqualNode` and the namespace lookups.
  The exceptions come in Chromium's order and with its messages.
- Attributes: `getAttribute`, `setAttribute`, `removeAttribute`,
  `toggleAttribute`, the NS variants, `attributes` (`NamedNodeMap`),
  `Attr`, `id`, `className`, `classList` (`DOMTokenList`) and `dataset`
  (`DOMStringMap`). All attribute writes go through one function, so the
  hooks see each of them.
- Nodes come from `createElement` (with options), `createElementNS`,
  `createTextNode`, `createComment`, `createDocumentFragment`, and the
  constructors of `Text`, `Comment` and `DocumentFragment`. `children`
  is a live `HTMLCollection`; `getElementById`, `referrer` and
  `defaultView` complete the `Document` accessors.
- Each insertion runs the steps of script elements: inline scripts run
  inside the call, and a script that an earlier one removed does not
  run. `src` and `async` added by a script, text changes in a script and
  `cloneNode` of a started script follow HTML.
- The change journal of the DOM already reached the engine. New engine
  tests check that an inserted, moved or removed element changes the
  boxes, that `class`, `id`, `style` and text changes restyle and
  relayout, and that an inserted `style`, `link` and `img` apply or
  load. A moved form control gets its form owner from its new
  ancestors.
- Lists cache their nodes per DOM generation and drop stale caches.
  `getElementById` among thousands of equal ids walks the tree once per
  generation. A tree of 100,000 nested divs built by `appendChild`
  renders in 0.5 s (the node walks are iterative).
- The probe `web-dom-mutation.json` has 476 cases, equal in three
  Chromium runs. swb matches all but two: `Attr` is not a `Node` in swb,
  and `setAttribute('Q:C')` next to a namespaced `q:c` replaces it (the
  standard; Chromium adds a second attribute). Where Chromium departs
  from the standard elsewhere, swb follows Chromium: looser attribute
  names, `classList.add()` without tokens creates `class`, `namedItem`
  prefers ids, and `textContent` keeps a single Text node that already
  has the new data.
- JS-off snapshot identical, JS-off page loads within 3 %, hostile set
  155 ok + 1 known failure with nine new cases.
- Review fixes:
  - `createElement(name, {is})` set an `is` attribute. The implementer
    had not measured it; Chromium sets none.
  - Token list reads parsed the whole attribute at each call. Now the
    parsed tokens stay for the DOM generation: an indexed loop over
    5,000 tokens went from 4.8 s to 2 ms.
  - A chain built bottom-up (wrap the tree in a new parent, repeat) was
    quadratic in three places: the search for inserted scripts, the
    form-owner reset and the engine's walk of the change journal. Now
    the script search and the connection test advance in turns, the
    reset walks only subtrees moved from a parent (removals clear the
    parser's form pointers, so a detached subtree holds none), and the
    journal walk skips subtrees it visited. 100,000 levels: from over
    the 5 s limit to 0.3 s.

Next: feature 6b, queries and markup.

## 2026-10-24: M8 feature 5c, scripts in the HTML parser

- Scripts now run where the parser finds them. The runtime drives the
  parse through `EngineHost::parse_step`. Inline scripts run at their
  end tag, each as its own task. Parser-blocking scripts and the style
  sheets that block scripts make the parser wait, and parser tasks in
  the event loop continue it.
- "The end" follows HTML: readiness `interactive`, deferred scripts in
  order, `DOMContentLoaded`, the scripts that run as soon as possible,
  then `load` and `pageshow` when nothing delays the load event. The
  engine decides that from the requests after a layout. Navigation fires
  `pagehide` and `unload`. `page.waitForLoad` now waits for the `load`
  event; requests that scripts start later do not count.
- `document.readyState`, `document.currentScript`, `HTMLScriptElement`,
  and `load` and `error` at script elements. `createElement` and
  `appendChild` came forward from 6a: inserted external scripts are
  async or in order, inserted inline scripts run inside the insertion.
- The engine fetches the scripts: at most 64 at once, the others wait in
  a queue. It checks the status, the MIME type and nosniff, and decodes
  the text.
- Error positions of inline scripts count from the document. The parser
  finds the start of each script's text, and `js` has a new
  `Runtime::eval_named_at`. Functions that an inline script defines and
  a timer calls later also report document positions, as in Chromium.
- Chromium was measured with a new probe option: `resources` serves
  files with delays from a local HTTP server. Two Chromium orders differ
  from HTML, and swb follows them: `DOMContentLoaded` and `load` fire at
  once, not in queued tasks, but the end of the parse waits for a task
  for a document from HTTP(S) and after any wait of the parser. Only a
  file document that never waited ends at once, so a 0 ms timer of an
  inline script runs after `load`. The probe `web-scripts.json` (38
  cases) matches Chromium except module scripts, which swb does not run.
- Departures: module scripts, import maps and SVG scripts do not run; no
  preload scanner; `stop` fires no readiness events; errors of
  cross-origin scripts are not muted.
- JS-off snapshot identical, JS-off page loads within noise (−1.6 % to
  +0.5 %), hostile 146 ok + 1 known failure with four new cases (script
  chains, held script text), test262 unchanged.
- Review fixes:
  - When a document's scripts stopped (time limits, the long-task
    budget) while the parser waited for a script, the parse never went
    on and `load` never came. Now the page drops the script fetches and
    the parser runs to the end without scripts.
  - "The end" waited for a task only while subresources loaded. The
    first probe cases came from `file:` URLs, which hid the HTTP rule;
    16 new cases measure it (above). So for the common page shape, an
    external script and then an inline script that sets a 0 ms timer,
    the timer now runs before `DOMContentLoaded`, as in Chromium.
  - A lone CR ended a line in error positions; Chromium counts only LF
    and CRLF.
  - Two quadratic costs: the column of each script start was counted
    from the line start (80,000 scripts on one line: 12.7 s, now
    0.4 s), and each finished async script was removed from a list
    (200,000 inserted scripts: 9.3 s, now 1.8 s).
  - Fetched script text that has not run had no limit outside the JS
    heap. Now at most 256 MiB per document; later scripts fail with an
    `error` event. The loader itself still queues whole bodies without
    a bound (backlog).
- Exit of feature 5: senko.net and Hacker News render the same with
  JavaScript on and off (all boxes, 0 pixels differ). `hn.js` runs at
  the end of the body and stops at the missing `getElementsByClassName`
  (6b).

Next: feature 6a, tree changes and attributes.

## 2026-10-24: M8 feature 5b, the event loop

- Documents with JavaScript on have an event loop. The binding state
  keeps one task queue, ordered by due time in page time and then by the
  order of queuing. Timers are due when they expire; other tasks (the
  notification of rejected promises, finalization cleanups) are due when
  they are queued. This gives the order that Chromium shows.
  `Page::pump` runs due tasks for at most 16 ms and returns the time of
  the next one. The GUI calls it after each batch of window events and
  sleeps until then; the headless server calls it in its loop; the load
  waits run due tasks while the page loads.
- Every task runs under the 5 s deadline and ends with a microtask
  checkpoint. The checkpoint also runs after each listener of an event
  that the engine fires and after a timer callback.
- `setTimeout`, `setInterval`, `clearTimeout`, `clearInterval` (string
  handlers, extra arguments, ids shared by both kinds),
  `queueMicrotask` and `reportError`. A new probe,
  `tools/probes/web-event-loop.json`, has 48 Chromium 148 values: the
  order of tasks, microtasks and timers, the nesting clamp (Chromium
  uses HTML's threshold, so the seventh nested timer waits 4 ms, and
  keeps the level in microtasks), timer arguments and ids, error events
  and the clock. swb matches 46; the two others are error positions.
- Uncaught exceptions of scripts, timers, listeners and microtasks fire
  a cancelable `ErrorEvent` at the window. Only an event that no
  listener canceled gives the console line. Unhandled rejections fire
  `unhandledrejection`.
- The page clock runs in real time or in virtual time
  (`--virtual-time`), from the system time or from a fixed start
  (`--now MS`). `Date.now()`, `performance.now()`,
  `performance.timeOrigin` and `Event.timeStamp` use it. `compare --js`
  starts swb's clock at the fixture's capture time, as Chromium's, and
  runs 1.5 s of virtual time after the load. The headless runner has
  `--settle-ms`, the automation API has `page.waitForIdle`, and
  `page.evaluate` and `--eval` wait for promises that timers settle.
- Limits (ADR 0028 section 16): a runtime that reaches the heap limit is
  dropped, and the page stays. The long tasks of a document (50 ms or
  more) may run for 30 s in total, so a page of 1,000 scripts of 4.9 s
  stops after 30 s instead of 80 minutes. At most 1,048,576 timers and
  their arguments per document. After 1,000 console lines, a document's
  lines go to the debug log.
- `js`: `queue_microtask`, `promise_is_handled` and the locations of
  errors and throws. A first version grew the `Vm` struct by one field
  and made the "1M small objects" benchmark 45 % slower; the throw site
  now shares an existing field. jsbench geomean −0.7 %, test262
  unchanged.
- Nine new hostile cases pass (143 cases: 142 ok, 1 known failure).
  JS-off snapshot unchanged; JS-off page loads within ±1.5 %.
- Review fixes:
  - An interval scheduled its next run from the end of the callback, as
    HTML says. Chromium keeps a grid of beats from the first due time: a
    20 ms interval whose first callback runs 30 ms fires at 20, 50, 60,
    80. swb now does the same and matches five measured cases.
  - Each string handler kept its own copy of the code outside the JS
    heap, so `for (;;) setTimeout(s, 1e9)` with a 20 MB string used all
    memory. Now at most 32 MiB of handler code per document.
  - A chain of tasks that are due at once (an `unhandledrejection`
    listener that rejects again) kept virtual time still, so
    `--settle-ms` ran until the real time-out. Each task now moves
    virtual time by 0.01 ms.
  - `page.waitForIdle` and `page.evaluate` in virtual time block the
    server for at most 30 s.
  - In real time, `Date.now()` is the system time, so it stays correct
    after the machine was suspended.
- Next: feature 5c, script processing.

## 2026-10-24: M8 feature 5a, the DOM event core

- `EventTarget` keeps listeners and dispatches events. The listeners of
  nodes and of the window live in the binding state (a node with
  listeners has a wrapper, so both live as long as the document); a
  target made by `new EventTarget()` keeps them in its own data. Each
  list is per event type with an index by callback and capture: adding,
  the duplicate check and removal take constant time, and a dispatch
  copies only the listeners of its type. At most 262,144 listeners per
  document (ADR 0028 section 16), because these lists are outside the JS
  heap.
- `addEventListener` takes `capture`, `once` and `passive` in both
  forms, with the default passive value of touch and wheel events at the
  window, the document and its body; `signal` waits for `AbortSignal`.
- The dispatch follows DOM §2.9: the path up to the document and then
  the window (not for `load`), the capture and bubble passes,
  `stopPropagation`, `stopImmediatePropagation`, `cancelBubble`,
  `preventDefault` with `cancelable` and passive listeners,
  `returnValue`, `composedPath`, `window.event`, and the dispatch flag
  with Chromium's `InvalidStateError` messages. An exception in a
  listener goes to the console in the words of Chromium's `error` event,
  and the dispatch goes on; a time-limit termination ends the task.
- `CustomEvent`, `ErrorEvent`, `PromiseRejectionEvent`,
  `PageTransitionEvent` and `document.createEvent` (for these
  interfaces). The engine fires a trusted event at a node or the window
  as a task (`Page::dispatch_event`) for 5c and 6d. The generator now
  handles unions with `undefined`.
- A new probe, `tools/probes/web-events.json`, has 65 Chromium values;
  swb matches all but four expected ones (no `signal`, no `error` events
  until 5b, `PromiseRejectionEvent.promise` as an `object`). Four new
  hostile cases (nested dispatch, an endless listener, many listeners on
  one target, the listener limit). JS-off snapshot unchanged.
- Review fixes: a dispatch found each struct's adjusted target by a scan
  back to the start of the path (O(depth²)); it now finds them once. A
  type's list builds its index only from 8 listeners, and the listener
  limit is 262,144 per document (was 1,048,576): the hostile case for
  the limit used 590 MiB, now 141 MiB.
- Next: feature 5b, the event loop and timers.

## 2026-10-23: M8 feature 4c2, the runtime of a document and the first DOM bindings

- Each document with JavaScript on gets a script runtime
  (`swb_web::ScriptRuntime`), created at the commit and dropped with the
  document. The engine lends its `DocumentState` for each task through
  the trait `EngineHost` and takes it back by downcast; that drains the
  task's journal.
- The global object is the `Window` (generated `init_global`, immutable
  prototype) with `WindowProperties` in its chain; `window[id]` uses the
  DOM's id index and `window[name]` a cache keyed by the DOM generation.
  Wrappers live in a vector indexed by `NodeId`, the `[SameObject]`
  objects in a side table; both are traced, so identity, expandos and
  `WeakMap` keys hold for the document's life.
- Bindings: the read-only tree accessors of `Node`, `Element`,
  `CharacterData`, `Document` (with HTML's `title`, `body` and `head`
  and their setters), `DocumentType`, the `ParentNode` and
  `NonDocumentTypeChildNode` mixins, and the live `childNodes`, whose
  cache by DOM generation makes a loop over it walk the children once.
  `Node`'s tree-changing members left the IDL until 6a. `Event` and
  `EventTarget` are stand-ins until 5a.
- `console` has `log`, `info`, `warn`, `error` and `debug` in Chromium's
  shape; lines go to the log and to the buffer of
  `page.consoleMessages`. `page.evaluate` and `swb --headless --js
  --eval EXPR` return the value as JSON (`--eval` in the probe's
  contract, so `just probe --with-swb` compares `js` rows).
- Inline classic scripts run in tree order after the parse (5c moves
  them into the parse). After three tasks that reach the 5 s limit, a
  document runs no more scripts. The refusal of JavaScript on a small
  stack moved from the GUI into the engine
  (`PageConfig::scripts_allowed`).
- A new probe, `tools/probes/web-dom-tree.json`, has 74 Chromium
  values; the tests use them, with five departures (no element
  interfaces beyond `HTMLElement` and `HTMLHeadElement`, no
  `HTMLDocument`) and one for `window[name]` of several elements.
- Feature 4 exit: `document.title` gives Chromium's value on all page
  fixtures; RSS returns after a navigation; a runtime takes 1.25 ms to
  create. JS-off snapshot unchanged, perf within 2 %, test262
  unchanged, the hostile set as before with three new cases.
- Review fixes: errors that throw a `DOMException` read as `Name:
  message` in `--eval`, `page.evaluate` and the console (the engine's
  description does not call the accessors; the serializer does);
  `page.evaluate` replaces lone surrogates, which strict JSON parsers
  refuse; `--eval` exits with an error when the navigation fails and
  requires `--headless`.
- Next: feature 5a, the event core.

## 2026-10-23: M8 feature 4c1, legacy platform objects and iterables

- Feature 4c was split into 4c1 (the generator) and 4c2 (the runtime per
  document) after 4b.
- The generator makes the indexed and named properties of Web IDL §3.9.
  The interface that declares a getter, setter or deleter gets trait
  functions for the supported indices and names and the special
  operations. Every class whose instances have them (also by
  inheritance) gets hooks for [[GetOwnProperty]], [[Set]],
  [[DefineOwnProperty]], [[Delete]], [[PreventExtensions]] and
  [[OwnPropertyKeys]], with `[LegacyOverrideBuiltIns]` and
  `[LegacyUnenumerableNamedProperties]`. Refused writes in strict code,
  definitions and deletions throw Chromium's messages ("Failed to set an
  indexed property [0] on 'NodeList': Indexed property setter is not
  supported."); `Object.freeze(list)` throws "Cannot freeze".
- `iterable<V>` uses the `Array.prototype` functions; `iterable<K, V>`
  gets default iterator objects with an "X Iterator" prototype, `next`
  and `forEach`.
- `js`: hooks for [[PreventExtensions]] and for the messages of
  refusals (asked only when the engine throws, so sloppy writes stay
  silent); a `set` hook can hand the property to the ordinary steps;
  hook keys keep their order. [[SetPrototypeOf]] is not a hook: any
  object can carry an immutable-prototype mark, so the global object,
  `Window.prototype` and its ancestors stay cacheable. test262 unchanged
  in both modes; jsbench geomean −0.6 %.
- `NodeList` is in `dom.idl`. Tests: interfaces shaped like `NodeList`,
  `HTMLCollection`, `HTMLOptionsCollection`, `DOMStringMap`, `Storage`,
  `HTMLFormElement` and `Headers`, in both GC modes, against a new probe
  (`tools/probes/web-legacy.json`). Where Chromium departs from Web IDL
  (`Reflect.defineProperty` answers, key order, writes through another
  receiver), swb follows Web IDL.
- Review fixes: the exception prefixes of the special operations are
  made only for an exception (each `list[i]` read allocated two strings);
  the key list of `[[OwnPropertyKeys]]` is reserved with a failure
  check; a test ends a run at its deadline inside a named setter's
  conversion.
- Next: feature 4c2, the runtime per document.

## 2026-10-23: M8 feature 4b, the WebIDL generator and the binding glue

- New crate `swb-webidl`: a parser for the WebIDL subset of ADR 0028
  section 5 (errors with file and line), a checked model (partials,
  mixins, typedefs, extended attributes) and the generator of the glue.
  Per interface, it writes a trait of hand-written functions and the
  native functions that check `this`, convert the arguments (Web IDL
  §3.2), resolve overloads, call the trait and convert the result;
  `types.rs` has the dictionaries, enumerations, unions and callbacks.
  `just bindings` writes the checked-in output; a test fails when it is
  stale.
- New crate `swb-web` with the support code: conversions in both
  directions, exceptions with Chromium's messages and member prefixes,
  `DOMException` (it inherits from `Error.prototype`, as in Chromium),
  overload selection, `[Reflect]`, `[LegacyUnforgeable]`,
  `[Replaceable]`, `[PutForwards]`, `[Global]`, callbacks. The glue of
  `EventTarget`, `Event`, `Node` and `DOMException` is generated from
  the DOM, Web IDL and HR-Time IDL (license headers, notices). The
  behaviour of `Node` and `EventTarget` comes in 4c and 5a; the glue is
  generic over the host type, so it compiles and registers without
  them.
- `js`: `ClassId::from_index`, `begin_interface`/`end_interface`
  (`constructor` last, as Chromium lists it), public entries to the
  abstract operations the conversions need. jsbench within noise.
- Tests: a test IDL with a member for each type and extended attribute,
  run through the runtime with a fake DOM; the browser's glue with a
  stand-in host (names, descriptors, lengths, constants, messages); all
  in both GC modes; expected values from a new probe
  (`tools/probes/web-bindings.json`).
- Review fixes: a dictionary that inherits from itself made the
  generator allocate without end, and a typedef that refers to itself
  overflowed its stack; both are now errors. A record whose keys convert
  to the same string (lone surrogates) keeps one entry with the last
  value, as Web IDL says.
- The first review run ended when the machine ran short of memory:
  `/tmp` is a RAM disk, and agents had left copies of the tree and
  build directories there. Briefs now keep builds out of the scratchpad.
- Next: feature 4c, the runtime per document.

## 2026-10-23: M8 feature 4a, the embedding hooks in `js`

- Host classes (ADR 0028 section 6): a registry per runtime with
  parents, numbered in the order of registration, so generated glue can
  use constants. Per realm, each class gets an interface object and a
  prototype linked to the parent's, with methods, accessors and
  constants. A host object has a class and host data: a word (a
  `NodeId`) or generic data that the collector traces, in 12 bytes, so
  an object stays 88 bytes. A wrong `this` gives Chromium's
  `TypeError: Illegal invocation`; interface objects throw Chromium's
  `Illegal constructor` messages (probe
  `tools/probes/web-embedding.json`).
- Hooks for six internal methods. A class with hooks makes exotic
  objects: the heap's walks stop at them as at a proxy, the runtime's
  generic methods call the hooks, and the inline caches never store
  them. Host objects of classes without hooks (wrappers, the global
  object) stay ordinary and cacheable. ADR 0028 said that all host
  objects are uncacheable; that would leave every wrapper access
  uncached.
- `init_global` makes the realm's global object a `Window` host object
  with its prototype chain (and a named properties object on it). The
  global becomes a dictionary; global reads stay cached, +3 % on a
  micro row, `fib(27)` unchanged.
- The host state has a trace method and is a root. A native ends the
  task with `terminate(reason)`: uncatchable, and repeated at each time
  check until the outermost run returns. Event handlers compile as
  direct eval code with a captured chain of object environments
  (element, form, document; `@@unscopables` honoured); `toString`,
  `name`, the lookups and the early errors match Chromium. A script
  charges the real size of its source text; `set_heap_limit`.
- Tests: a test host (a class tree, a `Window` global with a named
  properties object, a legacy indexed object, a named-property object)
  and tests for termination, handlers and host data, all in both GC
  modes. test262 unchanged in both modes. jsbench geomean −0.4 %; two
  rows lose 15 to 20 % to a moved collection (the real source size, as
  M7 13e predicted).
- Review fixes: direct `eval` in a handler sees the scope objects; the
  `onerror` parameters are separated by ", " as in Chromium; a native
  that drops the termination error no longer lets the task end as a
  success; `Reflect.ownKeys` on a host object with hooks lists indices
  first; error messages name host objects by their constructor
  (`#<NodeList>`, `#<Window>`).
- Next: feature 4b, the WebIDL generator.

## 2026-10-23: M8 feature 3b, the engine for scripts

- `Page` is split into the page (history, pending navigation, loader,
  font context, viewport, pointer state) and a boxed `DocumentState`
  (the DOM and its parser, sheets, stylist, styles, layout, images, web
  fonts, requests, forms, scroll offsets, selection, element states). The
  box is `'static`, so feature 4c can lend it to a script runtime for a
  task (ADR 0028 section 2). Style, layout and the queries are its
  methods; the loader is shared through an `Rc`, the font context is an
  argument.
- With JavaScript on, the page parses with `HtmlParser` in steps (no
  script runs yet) and drains the change journal after each step:
  sheets, images and posters start to load as their elements are
  inserted. `Page::change_dom`, and a lent state that comes back, drain
  the same way. The drain reconciles the touched elements in tree order
  (a moved link keeps its sheet, a removed one loses it, a new `src`
  loads) and marks styles or the stylist dirty. Style and layout run on
  the next frame or query; a flush after no change does nothing.
- The stylist keeps each sheet parsed, so a rebuild makes only the rule
  index again; the `stylesheets` stage is 10 % faster on the large
  pages. Title, base URL, tree order and form controls (with dirty
  flags) are derived data keyed by the DOM generation.
- With JavaScript off, the parse and the one walk are as before. The
  snapshot does not change, also with `--js`. A test checks that the
  journal and the walk find the same loads for every fixture and layout
  test.
- Review fixes: with distinct image URLs, each parser step scanned all
  images (20,000 images with a script after each took 40 s; now
  0.25 s). A network completion that arrived while the state was lent
  was lost and the page never finished loading; completions now stay
  queued until the state returns. A removal scans the sheets only when
  the removed subtree held a `style` or `link`.
- Next: feature 4a, host classes and the embedding hooks in `js`.

## 2026-10-23: M8 feature 3a, the DOM for scripts

- The `dom` crate gets what scripts need (ADR 0028 section 3). A
  resumable parser (`HtmlParser`) drives html5ever's tokenizer and
  stops at each HTML `script` end tag; the caller keeps the document
  and lends it to each step. A test pauses at every script end tag of
  all fixtures and layout tests and gets the same tree as one parse.
- All changes go through change functions that follow the DOM
  algorithms (pre-insert, replace, replace all, remove, adopt,
  attributes, character data) and return `DomError`. Each change goes
  to a journal (drained by the engine), to an installed mutation sink
  (for mutation observers) and to a generation counter. An id index
  serves `getElementById`; `parse_fragment` parses with a context
  element; an arena holds more documents, and each node knows its node
  document.
- Limits per arena: 1,048,576 nodes and 256 MiB of text, names and
  attributes. The change functions return an error; the parser stops
  with a warning. Two new hostile cases reach them.
- Design changes, recorded in ADR 0028: the parser borrows the
  document per step; the sink lives in the document (html5ever's sink
  cannot hold a borrowed one without `unsafe`); the parse without
  scripts records no journal (recording costs 2 to 3 % of the parse
  time); the id index starts at the first lookup.
- `NodeId` stores index + 1 in a `NonZeroU32`, so links take 4 bytes;
  this pays for the new bookkeeping. Parse time +1 to +4 % against M7;
  the JS-off snapshot does not change.
- Review fixes: a lookup among many elements of one id walked siblings
  for each pair (1 s for 30,000 duplicates); it now walks the tree once.
  The journal overflows past 16 MiB of old attribute values. The byte
  limit counts names and a record size per attribute.
  `replaceChildren` on a document checks against the current children,
  as the DOM standard says.
- Next: feature 3b, the engine's document state and the parse in steps.

## 2026-10-22: M8 feature 2, the JavaScript setting

- The setting: `--js` (`--javascript on|off`), the session option
  `javascript`, `page.setJavaScript`, and `page.info` (`javascript`
  for the setting, `documentJavascript` for the shown document). In
  the GUI, a "JS" toolbar button and Ctrl+Shift+J. Off by default. A
  change applies to the next document; a reload applies it.
- Each document has a scripting flag (`Document::scripting`), so two
  pages in one process can differ. With it on: the parser reads
  `<noscript>` as raw text (its `<link>` and `<img>` do not load), the
  serializer and the DOM dump follow; `@media (scripting)` matches;
  `noscript` gets no box; a video shows controls only with `controls`;
  `<canvas>` is a replaced element (300×150 by default) that paints
  only its background and border. No script runs yet.
- Measured in Chromium (26 probe cases, all boxes equal): a `noscript`
  with an author `display: block` still gets no box; a video without
  `controls` paints only its poster (the dark default fill belongs to
  the controls); huge canvas sizes clamp.
- Stack (ADR 0028 section 2): the headless runner and server run the
  page on a thread with a 16 MiB stack. The GUI reads the process stack
  limit with `rustix` (now a direct dependency) and keeps JavaScript
  off below 8 MiB.
- The JS-off snapshot does not change. `compare --js` now runs swb with
  `--js`: senko-net and Hacker News keep geometry 1.0000; the
  Craigslist posting's pixel score goes from 0.6897 to 0.7747 (its
  `noscript` notice is gone).
- Next: feature 3a, the resumable parser and the change journal.

## 2026-10-22: M8 feature 1, test tools with JavaScript on

- `reference --js NAME` and `compare --js NAME` render the local
  fixtures with JavaScript on (`fixtures/js/`). References go to
  `out/js-reference/`, reports to `out/compare/js-NAME/`, scores to
  `out/js-scores.json`; nothing of it is committed. The reference waits
  for `load`, network idle (at most 15 s) and 1 s more, and does not
  scroll. Three runs give the same boxes on the four M8 fixtures.
- CORS in replay: the CDP `Fetch` domain pauses preflight requests, so
  the routing answers them itself (204, permissive) in capture and
  replay, and never sends them to the network. A response to a request
  with an `Origin` header gets that origin and
  `Access-Control-Allow-Credentials: true` instead of `*`, which
  credentialed requests reject. The new survey of Ars Technica and both
  Craigslist pages shows no CORS errors. The JS-off references do not
  change (byte for byte).
- Craigslist requests `manifest.js` with a version of
  `floor(Date.now() / 300000)` in the path. Two fixes: `replay_patterns`
  in `fixture.json` (one wildcard path segment; Python replay only for
  now), and a fixed start time: the page's `Date` starts at the
  fixture's capture time. Playwright's clock replaces the timers and
  `requestAnimationFrame` with its own code, so an init script shifts
  `Date` by a constant offset instead.
- Probe option `"javascript": true`. With `--with-swb`, the `js` queries
  of such cases also run in swb with `--eval EXPR`; docs/testing.md
  defines the output (one JSON line per expression), which feature 4c
  implements. Until swb has `--js` and `--eval`, the probe prints `not
  supported` and does not fail. `compare --js` reads swb's flags from
  `swb --help` and runs swb without JavaScript (with a warning) until
  feature 2 adds `--js`.
- Baseline of swb without JavaScript against Chromium with JavaScript
  (geometry / pixels): senko-net 1.0000 / 0.9990, hacker-news 1.0000 /
  0.9986, wikipedia-web-browser 0.1810 / 0.9735, craigslist-posting
  0.0000 / 0.6897.
- Next: feature 2, the JavaScript setting and the scripting flag.

## 2026-10-22: M8 step 2, ADR 0028 and the feature plan; new targets

- The owner changed the targets: Ars Technica and BBC use JavaScript
  mostly for ads, consent dialogs in frames and video, so they come
  later. Wikipedia stays without its video player (media playback is a
  milestone of its own). A survey of candidates with the step 1 tools:
  - github.com/senko/swb: 75 custom element definitions, 24 shadow roots,
    `popover`, module scripts that load about 130 files with `import()`:
    a later milestone for web components. It also found an swb CSS bug
    (the header menu buttons lose their padding; backlog).
  - A Craigslist search page: no special features, but about 140,000
    elements created and removed and 1,119 layouts in Chromium: it needs
    incremental layout. Later.
  - A Craigslist posting: 111 ms of script time, jQuery and Leaflet,
    nothing visible without JavaScript. Chosen as the third M8 target
    (target 6, fixture `craigslist-posting`, JS-off scores 1.000 and
    0.9994). Its hidden storage frame is not needed: the page renders
    the same in Chromium when the frame does not load.
  - Stack Overflow: a Cloudflare challenge page for headless Chromium and
    for swb. Dropped.
- ADR 0028 (written by a design session from the survey, the
  specifications and memo 5.3): the crates `web` and `webidl` (binding
  glue generated from WebIDL, checked in), one runtime per document, the
  document state lent to the runtime for each task, a resumable parser
  and a change journal, nodes that live as long as their document, one
  wrapper per node, the HTML event loop with 5 s per task, style and
  layout on demand, the CORS check, no frames and no media in M8.
- Owner decisions: the W3C Software and Document License for IDL data
  files (ADR 0003 update); the defaults of ADR 0028.
- The roadmap has the 12 features of M8: test tools, the setting and the
  scripting flag, the DOM and engine for scripts, the embedding, events,
  the event loop and the parser, the DOM core and input events (Hacker
  News), style and layout from scripts, window and document APIs,
  observers and forms, network, the Craigslist posting, Wikipedia.
- Review: no blocking error in the ADR. Fixed: the event core moved
  before the event loop (5a), the DOM core (6a to 6d) and network (10a,
  10b) split into sessions; `readyState` follows "the end" of the
  parser; mutation observers get their records at each primitive change
  (a sink of the `dom` change functions), not from the journal; the
  global object stays cacheable for the inline caches; the stack-limit
  check needs `rustix` as a direct dependency; `document.write`, the
  CSSOM sheet API and the canvas context come with later targets; the
  deviations (synchronous XHR, `write` after the parse) are stated; the
  timer clamp threshold is measured in Chromium first.

## 2026-10-22: M8 step 1, the script survey

- Owner decisions: the M8 targets are the five target pages with
  JavaScript on (they render like Chromium with JavaScript on, no script
  error breaks them, their JavaScript features work); fixtures with
  JavaScript on stay local (`fixtures/js/`, git-ignored), because they
  contain the sites' scripts. Recorded in the ground rules and the new
  M8 section of the roadmap.
- Tools: `capture --js` records a page with JavaScript on into
  `fixtures/js/NAME/`. `js-survey` replays it in Chromium four times:
  with a tracer (an init script that wraps the members of the Web API
  interfaces and counts calls, reads, writes and `new` per phase), with
  JIT and with `--js-flags=--jitless` for the DevTools performance
  metrics, and with JavaScript off for the screenshot difference. Each
  run has a 300 s limit.
- Report: `docs/js-survey.md`. Senko.net and Hacker News need no
  JavaScript. Wikipedia: 14 scripts (1.1 MB, all first-party), 176
  members, no errors in replay; features: appearance (dark mode, text
  size, width), pinned menus, collapsibles, a sticky header, reference
  previews, search suggestions, the video player. Ars Technica: 214
  scripts (5.2 MB, mostly third-party), 364 members, 3,141
  `getComputedStyle` calls during parse, `document.write`; a consent
  dialog covers the page. BBC: 93 scripts (5.1 MB, 60 % its own), 272
  members, 955 ms of script time in Chromium without JIT; a consent
  dialog in a cross-origin iframe covers the page.
- Review: no blocking findings. Fixed: the per-run time limit (a page
  that blocks its main thread stopped the survey), a test that the
  tool's own calls are not counted, three limits of the method in the
  report.

## 2026-10-22: M7 maintenance; end of M7

- Feature 14 (modules) is postponed: of the script tags of the five
  target pages, only one BBC script has `type="module"`, and it has no
  `import` or `export`. The roadmap says how the engine integration
  runs it.
- M7 exit: test262 subset 40,286 pass, 43 fail (stress the same),
  parse-only 42,240. The roadmap lists each failure with its reason and
  the skipped tests in the scope of ES2025 (174 `cross-realm`, 68 that
  need `nativeFunctionMatcher.js`, the module tests).
- Two reviewers read the JavaScript crates, the Python generators and
  the docs; two implementer sessions applied the lists.
  - Duplicates removed: the test helpers of the hostile tests (one
    `tests/common` module), the `@@species` getter (6 copies), the
    incompatible-receiver and not-a-function messages, the
    relative-index clamp, `syntax_error`, the "Invalid regular
    expression" message, the compile error constructors, the parse
    error kind mapping, the line-terminator sets of the compiler, the
    shared parts of the Unicode table generators (the tables are
    byte-identical).
  - Dead code removed: `ParseError::unsupported` (always empty), two
    intrinsics that nothing read, test-only helpers. The `js` crate
    re-exports only what an embedder names.
  - Splits along existing seams: `bytecode/` (verifier, eval
    metadata), the compiler's assignments, calls and statements, the
    Map and Set operations (`object/collection.rs`), `@@replace`
    (`regexp_replace.rs`).
  - Docs: ADR 0026 no longer describes the spike as future work, says
    how built-ins are defined, and marks section 12 as the design of
    the engine integration with what exists now; `docs/testing.md` has
    all shell options; stale comments that named features as future
    work are gone.
- Two small fixes: the test262 runner reads the front matter of files
  with CR line ends (one test that needs `nativeFunctionMatcher.js` is
  skipped now instead of failing); the compiler's position scan skips
  every white space character between tokens, as the lexer does.
- Left: the regexp matcher's line terminator test, the digit value
  helpers of the lexer and the `await` path (hot paths), and the split
  of ADR 0026 (its sections are referenced by number).
- `vm_bench`, geometric mean per run: session 1 0.996 and 0.999 of 13e,
  session 2 0.998 to 1.004 of session 1. No row was slower by more than
  5 % in both runs except `date: new Date(y, m, d)` (6 to 8 %), which
  runs no changed code and has the same instruction count in
  callgrind.

## 2026-10-22: M7 feature 13e, compiler and memory; end of feature 13

- Dead-zone checks: the scope analysis drops the check for a reference
  in a closure that is created after the declarator (not a function
  declaration, which is created at scope entry; not in a `switch`
  scope). ADR 0026 section 4 has the rule and its reasons. Five
  expectations of the scope tests lost a check; three captured
  constants read in a closure loop take 8 % less time.
- Source text: scripts with only Latin-1 units already kept one byte per
  unit. Seven of the 60 BBC scripts have 1 to 130 wider units (quotes,
  the euro sign) and kept two bytes for every unit. `SourceText` keeps
  one byte per unit and a sorted list of the wide units: 4.71 → 3.54 MB.
- Array patterns on a plain array use the array and an index in
  registers in place of an Array Iterator. The shortcut is valid at the
  watch epoch of 13a while the slots of `@@iterator` and `next` hold the
  built-in functions and no object of the chain has `return`. If a
  `return` appears while the pattern runs, the close makes the Array
  Iterator at the stop index. `const [a, b] = pair` 288 → 52 ms
  (Node.js 76).
- Measured and dropped: charging the real size of the source text in
  the heap accounting moved a collection and made the `toLowerCase` and
  `regexp replace` rows 13 and 25 % slower with equal instruction
  counts.
- `out/notes/stress-9b-r1.js` runs in 0.2 s with `--stress`; the 13.5
  hours do not reproduce. Stress mode collects at each allocation, so
  its time grows with the live heap; the weak structures add nothing.
- 13f (lazy compilation) is not started: the BBC scripts compile in
  176 ms, and the parse with the scope analysis (75 ms) would stay.
- Geometric mean 0.957 of 13d over 108 programs; 2.05 times
  `node --jitless` (3.4 times at the start of feature 13). test262
  unchanged.
- Review: no correctness defect. About 200 dead-zone cases and 190 array
  pattern cases (prototype changes before and during the pattern,
  `return` added from defaults and getters, `yield` in a default with
  `return()` and `throw()`) gave the Node.js output, also in stress
  mode. No row moved by more than 5 % in both A/B runs except
  `regexp: test` (+3 to 5.5 %, a row that runs none of the changed
  code). Fixed: the line index of a Latin-1 script copied the whole
  text; the close of a pattern record without its array now raises the
  same internal error as the step. Backlog: a second shape in the
  pattern cache; the catch parameter pattern has no dead zone (also at
  13d).

## 2026-10-22: M7 feature 13d, strings and collections

- The rest of feature 13 is split into 13d (strings and collections),
  13e (compiler and memory) and 13f (lazy compilation, only if needed).
- Callgrind on the string rows: a method read on a string cost about
  290 instructions (the general `[[Get]]`), a short copy 276, and
  `padStart` made six strings. Method reads on strings, numbers and
  booleans and the `length` of strings now have a site cache entry.
  Strings of one unit below 256 come from a table of atoms. Local fixes:
  exact-size copies, one-pass case conversion, `padStart` in one
  buffer, a slice scan in `indexOf`.
- `Map` and `Set` string keys keep 32 bits of their keyed hash in the
  padding of the string. `toFixed` with up to 20 digits computes in
  128-bit integers (290 → 121 ns) and agrees with the exact path on 30
  million random doubles.
- Dense elements have a start offset, so `shift` takes constant time
  (100,000 shifts 3,500 → 11 ms). The first version put the offset next
  to the element count and made every object 8 bytes larger; the
  `record_sizes` test caught it, and the count moved into the new
  vector type.
- `indexOf` 186 → 111 ms, case conversion 478 → 279, `for`-`of` over a
  string 69 → 34; geometric mean 0.86 of 13c, 2.21 times
  `node --jitless`. test262 unchanged; new tests in
  `tests/small_items.rs`.
- Review: no correctness defect (the start offset in every element path
  and in the collector, shifted objects collected, caches on primitives
  after prototype changes, all bitwise results, Latin-1 case mapping,
  `toFixed` against the exact path). It traced the 10 % loss of
  `array: read-modify-write` to the integer results of `|` on doubles:
  with `Value::Int` on the double path, the integer paths of `|`, `&`,
  `^` and the shifts were 25 % slower (also with the double path out of
  line); with `Value::number`, a loop of bitwise operators on doubles was
  8 % slower. The item gained 1 to 3 %, so 13d drops it. Also fixed: the
  `split` pieces of two-byte units took a handle each.

## 2026-10-22: M7 feature 13c, callbacks from natives

- Callgrind on `forEach` showed 1,397 instructions per element: 686 in
  the re-entry of the interpreter (`Runtime::call`) and 460 in the
  search of the prototype chain for the next index. Natives that call
  script functions in a loop are now native loops: the native returns
  its state, the interpreter runs its steps, and each call is a frame of
  the same interpreter loop (908 instructions per element). The state's
  heap values live in registers on the value stack, so a step needs no
  rooting. An element in the receiver's dense vector skips the chain
  search.
- Converted: the array and typed-array callback methods, `sort` with a
  comparator, `replace` with a function. Proxy traps, promise jobs and
  the consumers of iterator helpers were tried as loops and were not
  faster (a loop with one call costs as much as a re-entry; the helper
  consumers lost to instruction cache misses), so they keep the
  re-entry.
- Iterator results have one shape per realm; `for`-`of` over a generator
  resumes the frame and takes the yielded value without the result
  object (266 → 69 ms for 1M values); String and `RegExp` String
  Iterators step without result objects (`matchAll` 150 → 88 ms).
- `forEach` 66 → 51 ms, `reduce` 71 → 49, `filter` 77 → 57; geometric
  mean 0.97 of 13b. Recursion through callbacks now ends at the frame
  limit (4,999 levels instead of 408). test262 unchanged; new tests in
  `tests/callbacks.rs`.
- Review: about 430 probe cases (step order on proxies, arrays and typed
  arrays changed by the callback, sort comparators, `replace` callbacks,
  exception routing through nested loops and re-entries, the `for`-`of`
  fast paths with patched `next`) give the same output as 13b in normal
  and stress mode; deep recursion through callbacks ends with a
  `RangeError` (peak RSS at 4,999 levels 11.6 MB). One defect fixed: an
  uncaught error from a callback reported the offset of the loop's call
  instead of the throw (only the `swb-js` shell shows it). One nit
  fixed: the array and typed-array loops share `Found` and `Method`.

## 2026-10-22: M7 feature 13b, call paths

- Callgrind on `fib(27)` showed 1,089 instructions per call, about 450
  of them in the call and the return, and a `Value` copied in five
  pieces at every register access. The call now reads the callee in one
  lookup, binds a sloppy `this` in place, checks the limits together and
  drops the frame record in place; the check for a due collection is
  one comparison; a native call pushes one handle scope; `Value` has an
  8-byte tag (two moves per copy). `Root` stays at 16 bytes: it records
  property keys as their string or symbol values.
- Arguments objects after the first of a realm are made from a template
  in one step (7,414 → 2,940 instructions per call).
- fib 42.6 → 29.8 ms, closure counter 64 → 47 ms, calls with
  `arguments` 513 → 214 ms; geometric mean 0.85 of 13a. The interpreter
  loop is not sensitive to code alignment, and a smaller `match` was
  slower, so the layout stays; the 8 % fib loss of 7d did not
  reproduce. test262 unchanged; new tests in `tests/calls.rs`.
- Review: no defect (GC rooting of keys without `Root::Key`, every path
  that changes the live size, call semantics, arguments templates after
  changes to the first object; peak memory within 2 MB of 13a under a
  64 MiB limit). Two nits fixed: a comment on an unreachable arm, one
  local for the template condition.

## 2026-10-22: M7 feature 13a, property access caches

- Feature 13 (performance) starts with a baseline: 95 `jsbench`
  programs at a geometric mean of 3.4 times `node --jitless`. The slow
  rows come from property access, object creation, calls, calls of
  natives and callbacks from natives; the roadmap splits the feature in
  sessions 13a to 13e by these causes. Startup is 2 ms, so lazy
  built-ins are not needed.
- Every named access, global access and object literal has a site of
  its own now, with one cache entry. An entry checks the receiver's
  shape handle (with its generation, so a reused shape slot never
  matches); entries that depend on the prototype chain also check a
  watch epoch that each change of a prototype's or the global object's
  keys, attributes or prototype increments. A miss walks the chain once
  and fills the entry. Global lexical bindings keep their position;
  global-object properties depend on the epoch and the number of
  lexical bindings (a later `let` can shadow them). Literals with plain
  data properties are made in their final shape.
- `o.x` loop 367 → 135 ms, 1M small objects 239 → 76 ms, fib 63 → 42
  ms; geometric mean 0.86 of base. test262 and the target scripts are
  unchanged.
- The faster literals exposed an arena effect in a hostile test: objects
  allocated at the end of a long slot vector keep its capacity counted
  as live (backlog).
- Review: no correctness defect (the reviewer compared hundreds of
  programs on prototype, attribute, global and literal changes with the
  base build, Node and stress mode). A megamorphic site is faster than
  before; a loop that changes a prototype in each iteration is 7 to 15 %
  slower (each change increments the epoch). Fixed: an add to a watched
  object no longer fills an entry that can never hit; a comment on why
  entries filled before a setter runs cannot go stale; the credits.

## 2026-10-21: M7 feature 12b, Date.parse forms and zone names; end of feature 12

- The first session's reader of `Date.parse` matched Chromium on
  130,000 texts, but its design (an ISO phase, a token scanner with a
  keyword table, a digit limit, objects that compose the day, the clock
  and the zone) and the equivalent-year formula came from the author's
  memory of V8's source. Recalled engine code counts as read code (ADR
  0025), so the owner chose a rewrite, as in feature 4. The CLDR zone
  names of that session stayed; the reader was removed before the
  second session started, and its scratch work was not given to it.
- The second reader is a grammar of named forms, each with a source:
  ISO 8601 and RFC 3339 for the ISO variants, RFC 5322 (with the
  two-digit year rule of section 4.3), RFC 850, `asctime`, and probes
  in Chromium 148 for the written English and numeric forms. Texts
  outside the forms are NaN. On about 600,000 compared texts swb never
  gives a value where Chromium gives NaN or another value; the cost of
  the rewrite is NaN for Chromium's quirks (a number alone, minute 60,
  stray tokens): 501 snippets KNOWN in six classes.
- Zone names: Chromium takes the metazone of the present, not of the
  printed date, and decides the saving flag outside 1970 to 2038 at an
  equivalent year. The years were measured with seven zones whose rules
  change from year to year: one year fits each of the 14 kinds of year.
- test262 runtime unchanged (40,286); the targets behave as before.
- Review: one defect, fixed: a non-ASCII unit glued to the date in the
  free text gave a value where Chromium gives NaN (`ĀJul 1 2024`). Probes
  showed that Chromium counts non-ASCII units as word characters, skips
  every word but a month before the first number (also `GMT`, `PM`,
  `T`), and reads a signed six-digit year only at the very start of the
  text. swb now does the same; a leftover keyword `T` and a number cap
  that looked like the withdrawn design are gone. About 260,000 texts
  compared again: no value where Chromium has NaN, no different value.

## 2026-10-18: M7 feature 12a, Date

- Feature 12 (`Date`) is split into two sessions: 12a the time values
  and the built-in, 12b Chromium's other `Date.parse` forms and the long
  zone names of `toString`. There is no `Intl` in M7, so
  `toLocaleDateString("en-GB", {...})` in the target scripts goes to
  the backlog; without arguments the `toLocale*String` methods give
  Chromium's en-US text.
- The calendar is exact in integers over the whole range of time
  values; `MakeDay` and `MakeTime` work in doubles as the spec says.
- Time zones come from `jiff` (ADR 0027), which was already in the lock
  file through `env_logger`; `tz-rs` is smaller but has no API for
  skipped and repeated local times. Outside `jiff`'s range of years
  the zone code shifts by whole 400-year cycles. The host sets the
  clock and the zone; the test262 runner uses a POSIX rule with
  daylight saving time, so the scores do not depend on the machine.
- The probe tool has a `time_zone` setting. 11,670 Chromium results in
  seven zones (UTC, Berlin, New York, Kolkata, Adelaide, Lord Howe,
  Apia) are a test, also in stress mode. Chromium differs from the
  spec in a few places (KNOWN): `setFullYear` reads the time value
  after the conversions, `getTimezoneOffset` drops the seconds of old
  local mean times, `Date.parse` rolls "2000-02-30" into March.
- test262 runtime 39,515 → 40,286; `built-ins/Date` and
  `annexB/built-ins/Date` pass all tests that run. bbc-js/s5.js now
  runs to its end.
- The review found no defect. Nits fixed: a shared table of weekday
  names, a section number, imports, an `expect` for the fixed test
  zone. To the backlog: the snippets with instants after 2026 depend
  on the future rules in the system tzdata, the size of the test data,
  and the KNOWN items that pages see as V8 does them.

## 2026-10-18: M7 feature 11c, typed-array methods, Atomics, base64; end of feature 11

- The 25 remaining methods of `%TypedArray%.prototype`, `Atomics` on
  `ArrayBuffer`s and the base64 and hex methods of `Uint8Array`. This
  ends feature 11. test262 runtime 38,347 → 39,515, and 36,369 → 39,515
  over the three sessions.
- Loops without a callback run on the bytes of the buffer in chunks of
  16,384 elements and charge the time countdown after each chunk, so a
  `for (;;) big.sort()` over 64 MiB ends at the deadline. A first
  `indexOf` read one value per element and took 75 ms for 20 searches
  over 1M elements; the chunk loops take 4.4 ms, as `node --jitless`.
- The default sort counts the one-byte types and the two-byte types of
  262,144 elements or more, and sorts keys of the others (below that
  size the keys are faster than a table of 65,536 counts); NaNs go
  after the numbers with their bit patterns. The sort
  with a comparator is a top-down merge sort whose comparator calls
  equal Chromium's (435 measured sequences; `Array.prototype.sort` calls
  the comparator in another order).
- 8,263 snippets measured in Chromium 148 are a test, also in stress
  mode. The differences that stay: the `toLocaleString` arguments
  (ECMA-402), a content-type check that V8 does not make, `setFromBase64`
  into a full target (V8 reads on; the proposal and test262 stop), and
  the text of a few objects in messages.
- `Atomics` and `Uint8Array` are in the test262 subset. The runner skips
  tests that make a `SharedArrayBuffer`, which Chromium 148 does not
  have on a normal page.
- The review found no defect in memory safety or writes after user code.
  Fixed: the default sort of floats reserved 8 bytes per element for
  the NaN list, so `new Float64Array(2**25).sort()` was a RangeError at
  the default heap limit; small arrays of two-byte types cleared 65,536
  counters per sort (20,000 sorts of 8 elements took 1.7 s);
  `fromBase64` reserved 3/4 of the string length before it read
  anything. A delta review checked the fixes.
- A timing test in `language_hostile.rs` (a `parseInt` loop against a
  deadline) fails about 1 run in 6 when its file runs in parallel, also
  at 788905a. It is in the backlog.

## 2026-10-18: M7 feature 11b, typed arrays

- The 12 typed arrays and `%TypedArray%`, with every argument form of
  the constructors, length tracking over resizable buffers and V8's
  messages. A typed array is one more object kind over the `BufferView`
  of 11a. A canonical numeric key is an element or no property, and
  never walks the prototype chain.
- The heap answers what runs no script code. Conversions and `BigInt`
  elements go to the runtime through the same `Generic` results as
  proxies.
- Performance: keeping the other paths fast took three rounds with
  callgrind. The kind tests are now one comparison of adjacent enum
  variants, and the typed paths are out of line. `Array` loops and `o.x`
  changed by at most +0.7 % instructions (a first version cost +7.7 % on
  `o.x`). `ta[i]` loops run as fast as `Array` loops.
- Spec over V8 in four places (KNOWN), among them the order in which
  `new T(typedArray)` reads its source. The hostile callback cases use
  Chromium's output: Node.js 22 (V8 12) differs from Chromium 148 there.
- The test262 runner accepts `dir` lines below a group, so the method
  tests of 11c stay out until 11c. test262 runtime 37,011 → 38,347; the
  25 failures of 11a pass.
- The review found one defect: a `start` conversion in `slice` that
  shrinks a length-tracking array to no element made the empty copy an
  internal error (Chromium returns the new array). A copy of 0 bytes now
  checks no range; a test covers it. The byte-by-byte copy of an
  overlapping `slice` is now charged before the work.

## 2026-10-18: M7 feature 11a, ArrayBuffer and DataView

- Feature 11 (binary data) is split into three sessions: 11a buffers,
  11b typed arrays, 11c the other typed-array methods, `Atomics` and
  base64/hex.
- An `ArrayBuffer` owns its bytes as a Rust vector outside the arenas
  (`object/buffer.rs`). The heap counts the vector's capacity, so
  buffers count in the heap limit and the collection threshold; a
  detached buffer gives its bytes back at once, `transfer` moves the
  vector. Allocation reserves first and then allocates fallibly. A
  buffer that does not fit is a `RangeError` ("Array buffer allocation
  failed"), as in V8, not a termination.
- Zero-fills and copies charge one step per 128 bytes. Endless loops of
  64 MiB and 256 MiB operations end within 21 ms of a 200 ms limit.
- `DataView` converts the arguments first and then reads or writes in
  place, so a `valueOf` that detaches or shrinks the buffer is seen.
  Reads of Number types allocate nothing. The element types and their
  byte encoding (with binary16 in `js-text`) are ready for the typed
  arrays of 11b.
- Probes: Chromium 148 has no `SharedArrayBuffer` in a normal page
  (`crossOriginIsolated` is false) and no immutable buffers, so swb has
  neither. V8's limits (2^35 − 1 bytes, `maxByteLength` 2^35 − 4096) and
  all messages come from 733 probe snippets; 724 are equal, 9 KNOWN.
- The review found no defect. One nit: a buffer could take the heap to
  the full limit, but a collection ends the script above 90 % of it, so
  a script that kept buffers and dropped them after the `RangeError`
  ended with a termination. The room for buffers now ends at the same
  90 % line.
- test262 runtime 36,369 → 37,011. The 25 new failures call typed array
  constructors without the feature tag; they need 11b.
- `getInt32` loops are 5 times slower than `node --jitless`, almost all
  of it the cost of a native call (feature 13).

## 2026-10-18: rustls 0.23.46

- `just audit` reported three advisories for rustls 0.23.45
  (RUSTSEC-2026-0346, 0347, 0348). None affects swb: it has no custom
  session store, no ECH and not the `brotli` feature. 0.23.46 fixes all
  three; only `Cargo.lock` changes.
- One informational advisory remains: `ttf-parser`, through winit, is
  unmaintained (backlog).

## 2026-10-18: M7 feature 10b, BigInt in the language; end of feature 10

- Scripts can use `BigInt`. Literals are constants of the code object
  (`-1n` is one constant) and give their decimal text as property keys.
  A literal above swb's size limit is a `SyntaxError` before the
  compile, as V8 gives one above its own limit (measured, also in
  functions that never run).
- The interpreter's integer and double fast paths stay as they were:
  all other operands already took the general paths, which now apply
  `ToNumeric` and call the arithmetic of `js-text`. Every operation is
  charged to the time countdown (16 work units per step) before the
  work, and every result to the heap. A first version made `i++` three
  instructions slower through a shared store; the integer arms store
  directly now (`sum 10M integers` −5 % instructions).
- `BigInt` with `asIntN` and `asUintN`, the prototype methods, wrapper
  objects, `ToBigInt`, `ToBigInt64` and `ToBigUint64` (for the typed
  arrays of feature 11), the comparisons with Numbers and strings (exact,
  both string widths), V8's messages, `console.log` as Node.
- Comparisons by value: an audit found no comparison of two values by
  handle; all go through `Heap::equal` or the table's SameValueZero.
- The review found one defect: the decimal text of a `BigInt` in an
  error message was not charged. An endless loop of `big in big` with a
  value at the limit (35 ms per text) never reached a time check. The
  text is built behind a shared borrow, so the countdown is now a `Cell`
  and the text lowers it without a check; the next step runs the check.
  All 165 error paths of the review end within 40 ms of the deadline
  (one with a collector pause, 130 ms). Also from the review: the
  operators charge before the work (they charged after), and one
  message constant is shared instead of copied.
- Tests: 850 snippets equal to Chromium 148 in normal and stress mode,
  Node's `console.log` forms, hostile cases. test262 runtime 36,000 →
  36,369; ars-js/s02.js now takes its BigInt branch.
- Next: feature 11, binary data.

## 2026-10-18: M7 feature 10a, BigInt arithmetic

- Feature 10 is split into 10a (the arithmetic) and 10b (the language).
  One target script needs BigInts: protobuf's 64-bit integers on Ars.
- The arithmetic is a library module of `js-text` (`bigint/`), without
  heap or engine types; the engine's placeholder type is now the
  library's type. Sign and magnitude in 64-bit limbs, normalized.
  Schoolbook multiplication; Knuth's Algorithm D for long division and
  a short path for one-limb divisors, both with Möller and Granlund's
  reciprocal division (the hardware 128-by-64 division is a slow library
  call). Shifts and bitwise operators work on the two's complement form
  and read only the limbs that the result depends on.
- Size limit: 2^18 bits. At the limit the slowest operation, `toString`
  in radix 10 (quadratic), takes 32 ms in a release build; 2^19 bits
  would give 126 ms. Chromium allows 2^30 − 64 bits (KNOWN). Every
  result above the limit fails before work in proportion to its size,
  all allocation is fallible, and each operation has a cost in work
  units for the time countdown.
- `Natural` of the number conversions stays separate: sharing would put
  fallible allocation and 64-bit limbs into the hot paths of `toFixed`
  and `parseInt`.
- Tests: 6,636 reference cases from Python's `int`, 40 of them with
  Algorithm D's add-back step (found by a simulation of the quotient
  estimate in the generator).
- The review found no defect. Its own check of 40,352 cases against
  Python, in a debug build with overflow checks, gave no difference. Its
  nits: a right shift costs more per limb than the cost model charged
  (now 3 units per limb), an overflow guard in the parse cost, and a
  sentence in performance.md about the limbs that a result reserves.
- Next: 10b, BigInt in the language.

## 2026-10-18: M7 feature 9b, weak collections; end of feature 9

- `WeakMap`, `WeakSet`, `WeakRef` and `FinalizationRegistry`. The weak
  tables reuse the hash table of `Map` with handle keys; symbols that
  are not registered are keys too.
- The collector marks `WeakMap` entries as ephemerons in a second
  phase, only when a `WeakMap` is live. Each entry is visited once, and
  a value whose key is not marked yet waits in a list under the key
  until the key is marked, so long chains cost linear time in any
  order. The sweep removes dead entries, clears dead `WeakRef` targets
  and moves the cells of dead targets to the registry's pending list
  before any slot is freed.
- A first version checked for waiting values at every mark and made
  collections 10 % more expensive for heaps without `WeakMap`s. The
  check now exists only in the second phase, and the drain skips the
  kind dispatch for plain objects: collections execute 7 to 12 % fewer
  instructions than before.
- `ClearKeptObjects` runs at the end of `run_jobs`, once per microtask
  checkpoint as HTML does. Cleanup callbacks run in a host task
  (`run_finalization_cleanup`), never during a collection, and a
  registry that script dropped calls nothing.
- test262 runtime: 35,666 → 36,000, the same in stress mode; no failure
  in the four groups. 318 snippets give Chromium 148's results, with no
  difference from the spec.
- The review found no defect. It checked that every mark of a key in
  the second phase wakes its waiting values, the sweep order, rooting
  in callbacks that collect, and 47 more snippets in Chromium. Its nits:
  `register` now reserves its memory before it stores the cell, and the
  docs say that the host clears the kept set also after a script that
  threw. The unbudgeted side memory of the marking went to the backlog.
- Feature 9 is done: test262 runtime 35,233 → 36,000.
- Next: feature 10, `BigInt`.

## 2026-10-17: M7 feature 9a, Proxy

- Feature 9 is split into 9a (`Proxy`) and 9b (the weak collections).
  Four target scripts use `new Proxy`: a reactive store on Ars, a lazy
  object that forwards all 13 traps and a module namespace on BBC.
- Proxy objects have the 13 internal methods of §10.5 with every
  invariant check and V8's messages, and `Proxy.revocable`. The heap
  stays free of script code: its prototype walks stop at a proxy before
  any effect, and the runtime takes the generic path (`vm/proxy.rs`).
  Heap methods that change objects refuse a proxy, so a missed call
  site gives an internal error, not a wrong write.
- Calls through a proxy without a trap are tail calls. The other proxy
  levels charge the shared recursion budget (2 KiB per level, measured
  at most 960 B), so a chain of a million proxies gives a `RangeError`,
  not a stack overflow.
- swb follows V8 where the spec leaves the order to the implementation
  (`for-in` over proxies) and where V8 throws (the error names the trap
  or the target that returned `false`). It follows the spec in two
  orders of `with` that V8 does not.
- test262 runtime: 35,233 → 35,666, the same in stress mode;
  `built-ins/Proxy` 273 pass, 0 fail. 672 snippets give Chromium 148's
  output except five (KNOWN). Hostile tests: chains, traps that call
  themselves, endless prototype chains through traps, a million keys.
- The review found no defect. It checked about 130 paths that read
  objects and called every built-in function with five kinds of proxy
  (5,940 calls, also in stress mode): no internal error. Its nits: a
  conversion that read an unexpected proxy as an empty object is now an
  internal error, and one record lookup less per new property. Two
  spec details of globals and the chain limit went to the backlog.
- Next: 9b, the weak collections.

## 2026-10-17: M7 feature 8c, Unicode property sets; end of feature 8

- `\p{...}` and `\P{...}` have their code point sets. A generator in
  `tools/swbtools` writes the sets of General_Category (with the
  groups), Script, Script_Extensions, the binary properties of ECMA-262
  table 66 and the properties of strings of table 67 from the UCD and
  emoji files 17.0.0. They are delta-encoded ranges in `js-text`, about
  82 KB of the binary, decoded when a pattern uses them.
- The parser builds each set once per property, `\P` and `i`, and keeps
  one node for repeated escapes, so 10,000 `\p{L}` with `iu` compile in
  1 to 2 ms. The set-node cache of 8a has no per-set limit now; a tree
  holds at most 2^22 set ranges.
- With `v` and `i` a lone General_Category value such as `\p{Lu}` is
  case folded as in Chromium. The spec text leaves it unfolded, but it
  folds `\p{gc=Lu}`, the same value; this looks like an omission in the
  text.
- The review found that `\p{RGI_Emoji}` (about 3,800 strings) was an
  alternation tried at every position: a million characters took 43 s.
  Classes with more than 8 strings and the properties of strings now
  compile to a trie with a sorted table per node, and the prefix scan
  skips positions that cannot start a string: 5 ms. A node where a
  string ends tries the longer strings first, so the order of the spec
  stays. Lookbehind uses a trie of the reversed strings. A delta review
  compared the trie with the alternation in the spec order in 36,960
  matches and found no difference.
- 299 probe cases with `\p` give Chromium 148's results, except six
  cases of `\p{ASCII}` with `iv` and U+017F (ſ) or U+212A (Kelvin
  sign): the spec folds them into the set, Chromium does not. Chromium
  agrees with Unicode 17.0.0 on all property sets of the cases.
  test262 runtime: 35,233 (was 34,707), the same in stress mode;
  `built-ins/RegExp` has 1,854 passes and 1 failure (needs `Date`).
- The stress mode now collects at every safepoint only for the first
  65,536 of a run, then less often. The generated property tests loop a
  million times, and the stress run of test262 took 75 minutes; now it
  takes about 10.
- Feature 8 summary: test262 runtime 32,775 → 35,233; target scripts
  that compile 46 → 84.
- Next: feature 9, Proxy and the weak collections.

## 2026-10-17: M7 feature 8b, the `RegExp` built-in

- Regular expression literals compile. A literal is compiled at its
  first evaluation and the program stays in the literal's constant;
  each evaluation makes a new object. All 84 target scripts compile now
  (were 46). Without a DOM, 56 of them run to the end; the others stop
  at host objects (`window`, `document`), typed arrays or `Date`.
- `RegExp` has the constructor, `exec`, `test`, `toString`, `source`,
  the flags, `compile`, `RegExp.escape`, the five symbol methods with
  the RegExp String Iterator, and the legacy static properties
  (`RegExp.$1` and the others) as V8 has them. `String.prototype` has
  `match`, `matchAll` and `search`, in V8's key order.
- The matcher runs in slices of 32,768 steps. Between two slices the
  time check and a safepoint run, so catastrophic backtracking stops at
  the deadline, and a collection during a match changes nothing. A
  backtrack stack beyond 256 MiB, or beyond the room under the heap
  limit, is V8's `RangeError` "Maximum call stack size exceeded".
  Chromium throws it at about ten million loop iterations, swb at about
  four million, because a choice point is larger (backlog).
- The global loops of `match`, `replace` and `split` run natively when
  the `RegExp` object, `RegExp.prototype` and `RegExp` keep their
  recorded shapes. Then no skipped step can be observed.
- 453 snippets give Chromium 148's output, also in stress mode. swb
  follows the specification, not V8, in the read order of `flags` and
  for a RegExp String Iterator after its `exec` throws.
- test262 runtime: 34,707 (was 32,805), the same in stress mode;
  `built-ins/RegExp` 1,333 pass, 1 fail (needs `Date`), 531 unsupported
  (`\p{...}`, 8c). Parse-only unchanged (42,240).
- Speed against `node --jitless`: a global `replace` 0.5 times, `exec`
  loops 2 times, `split` 3 times, `match` 7 times, `matchAll` 16 times;
  all linear.
- Review: about 200 more snippets measured in Chromium, all the same
  apart from the documented differences. Fixed: `@@split` took its fast
  path before it converted `limit`, so a `valueOf` of the limit that
  replaced `exec` was not seen; an object limit now takes the spec
  path. The heap accounting of shared programs, the time limit in all
  symbol methods and 10M-unit inputs had no findings.
- Next: 8c, the code point sets of `\p{...}`.

## 2026-10-17: M7 feature 8a, the regular expression engine

- Feature 8 is split into three sessions: 8a the engine, 8b the
  `RegExp` built-in and the string methods, 8c the Unicode property
  sets.
- `js-regexp` parses patterns in the grammar of `u` and `v` and in the
  web grammar of Annex B.1.2, with all early errors and V8's messages.
  The parser keeps open groups and nested classes on an explicit stack;
  the check of a literal builds no tree.
- The compiler emits a backtracking program: enum instructions, counter
  registers for counted quantifiers, one-instruction loops for atoms of
  one character, backward code for lookbehinds. The matcher is a loop
  with a backtrack stack and an undo log.
- The matcher stops after a given number of steps and continues on the
  next call with the same state. 8b runs the time check and the heap
  check between two calls, without a borrow of the input string. The
  backtrack memory stops at a limit that the caller gives.
- Case-insensitive matching canonicalizes classes at compile time: the
  toUppercase rule without `u`, simple case folding with `u` and `v`.
  `\p{...}` names are checked from tables generated from UCD 17.0.0;
  their code point sets come in 8c.
- 475 matches, 491 patterns and 46 literals give Chromium 148's
  results, also in one-step slices, apart from seven cases where swb
  follows the specification and Chromium does not (`\q{...}` with `iv`,
  the script value `Hrkt`). test262 parse-only: 42,240 (was 41,882);
  runtime: 32,805 (was 32,775), the same in stress mode. All 84 target
  scripts parse, and their 1,142 literals compile.
- Review: the matcher gave Chromium's results on about 690,000 cases.
  Three kinds of pattern made one compile take seconds to minutes and
  up to 10 GB: a `v` class of 100,000 characters (35 s), 20,000
  `\k<name>` of a duplicate name (3.1 GB), a million `\W` with `iu`
  (107 s). A class now merges its ranges once, the references of one
  name share one group list, and the parser keeps one node for each
  small set. All three now take milliseconds. Also fixed: backtracking
  counts each popped frame as a step, and the undo log checks the memory
  limit before it grows. The delta review found no bug; one message
  difference and a modifier difference in Chromium went to the backlog
  and the ADR.
- Speed: most benchmark patterns take 0.3 to 1.5 times the time of
  `node --jitless`.
- Next: 8b, the `RegExp` built-in.

## 2026-10-17: M7 feature 7d, async iteration; end of feature 7

- Async generators are generator objects with the queue of requests of
  §27.6. `next`, `return` and `throw` make the request's promise, append
  the request and resume a suspended generator in the caller's
  interpreter loop; the frame gives the promise to the caller when it
  next suspends. A chain of 100,000 delegating generators ends with a
  `RangeError` at the frame limit, without Rust recursion.
- `yield` awaits its operand and resolves the head request; more waiting
  requests continue the frame at once. The value of a return request is
  awaited before the frame resumes, so the `yield` code is that of a
  sync generator. The end of the body completes the request and drains
  the queue.
- `for await` and `yield*` in async generators are the loops of 7a with
  awaits and an awaited close. Sync iterables go through the
  Async-from-Sync Iterator, which closes the sync iterator when a value
  rejects (the 2023 change; Chromium 148 has it, Node.js 22 does not).
  `Array.fromAsync` is a state machine of internal reactions.
- 329 Chromium 148 cases give the same output, also in stress mode. swb
  follows the specification where V8 differs: a rejected return value at
  `yield*` (V8 calls the delegate's `next`) and four error paths of
  `Array.fromAsync` (V8 closes the iterator more often, calls `return`
  in every job without end when the close fails, and ignores a `length`
  that it cannot set).
- Eight new instructions share the out-of-line arm of 7c. Unrelated
  `vm_bench` rows moved by up to 9 % in both directions (mean +0.3 %);
  `fib(27)` is 8 % slower although it runs 3 % fewer machine
  instructions. Four layouts gave the same effect (backlog, feature 13).
- Review: no blocking finding; about 230 more cases measured in
  Chromium. Fixed: a termination during a drain of the queue that a job
  started left the generator draining, so later requests stayed pending;
  now it completes the generator, as when a termination removes a frame.
- Runtime test262: 32,775 (was 27,701), the same in stress mode;
  parse-only unchanged. 4,835 async-flag tests pass (were 886).
- Target scripts: no script stops at an async generator or `for await`;
  46 of 84 compile, the other 38 stop at regular expression literals.
- Feature 7 is complete: runtime test262 went from 26,091 to 32,775
  passes.
- Next: feature 8, regular expressions.

## 2026-10-17: M7 feature 7c, `async` functions

- Async functions, arrows and methods run on the generator machinery.
  The first instruction makes the result promise and an internal
  generator object that no script sees; the body runs at once until the
  first `await`.
- `await` is `PromiseResolve(%Promise%)` and an internal reaction on the
  promise. The frame moves into the generator object, and the caller
  gets the result promise. The reaction's job resumes the frame at the
  host level, so a chain of awaiting functions costs no Rust stack. The
  job order is that of Chromium 148: one job for a native promise or a
  value, two for a thenable, three for a promise of a subclass.
  `vm/promise.rs` did not change.
- One handler over the whole code of the function rejects the promise
  on a throw, also in the parameters. A termination never becomes a
  rejection; a suspended function stays suspended and can resume in a
  later task. A function that waits for a promise that no one can
  settle is garbage.
- `return` resolves the promise while the frame is still on the stack,
  because Chromium 148 shows the function in the stack of an error that
  a `then` getter makes. Stack traces show the awaiting functions
  (`at async f`) at their `await`, as in Chromium; V8's lines for
  `Promise.all` are missing.
- 275 Chromium 148 cases give the same output, also in stress mode.
  Runtime test262: 27,701 (was 26,919), the same in stress mode;
  parse-only unchanged. 886 async-flag tests pass.
- Speed: four layouts of the new interpreter arms moved unrelated
  `vm_bench` rows by 3 to 6 % in both directions. One out-of-line arm
  for the three instructions keeps the mean change at +0.2 %.
- Target scripts: 46 of 84 compile (were 39); 37 stop at regular
  expression literals and one at an async generator.
- Next: 7d, async iteration.

## 2026-10-17: M7 feature 7b, `Promise` and the job queue

- A promise is an object kind: state, result, `[[PromiseIsHandled]]`
  and reaction pairs. The fulfill and reject reactions of one `then`
  share their capability, and a single pair needs no vector. A handler
  is empty, a function or an internal continuation, so `await` (7c)
  attaches to a promise without function objects.
- `NewPromiseCapability(%Promise%)` whose resolving functions no script
  sees (`then`, `Promise.resolve`) makes only the promise. Subclasses,
  `withResolvers` and the combinators get real resolving functions.
  Built-in functions have internal slots now; each combinator call keeps
  its shared state in one internal array.
- The job queue is a FIFO of the runtime. It is a GC root and counts as
  live heap, so a queue that grows without end stops at the heap limit.
  `run_jobs` drains it with a tick and a safepoint per job. A
  termination ends the drain as a termination and leaves the other jobs
  in the queue.
- The probe pages cannot run timers, so the runner of the probe file
  waits with a chain of `then` jobs; the same runner runs in swb-js.
  256 Chromium 148 cases (shape, messages, job order) give the same
  output, also in stress mode. Chromium 148 has the ES2025
  `Promise.try`, so two newer test262 tests fail.
- The shell runs the jobs after each script. It reports an unhandled
  rejection as `Uncaught (in promise) Error: message` with the stack and
  exits with 1. The test262 runner runs the async tests (`$DONE`).
- Runtime test262: 26,919 (was 26,277), the same in stress mode;
  `built-ins/Promise` 635 pass; parse-only unchanged.
- Speed: 100k `then` steps take 29 ms (`node --jitless` 4 ms). Most of
  the cost is the native call and the closures (feature 13). Nested
  executors run through re-entry and stop at about 400 levels (Chromium
  3,000; backlog).
- Next: 7c, `async` functions.

## 2026-10-17: M7 feature 7a, generators complete

- `yield*` compiles to a loop in the generator's code. `DelegateCall`
  calls the delegate's `next`, `throw` or `return`, by the resume mode,
  as an ordinary frame. `DelegateResult` reads `done`, and `value` only
  when done. `YieldDelegate` gives the delegate's result object to the
  caller unchanged.
- The Chromium 148 probes fixed the details: `next` always gets one
  argument, only `done` is read while the delegate runs, and the error
  messages depend on the syntactic form of the operand.
- A delegate generator resumes as a frame of the same interpreter loop,
  so a chain of 100,000 delegating generators ends at the frame limit
  with a catchable `RangeError`, as in Chromium.
- `GeneratorFunction` uses the source building and parse of the
  `Function` constructor with a `function*` prefix.
  `%GeneratorPrototype%` has `constructor` now.
- Speed: in an A/B run against the previous commit, an out-of-line
  `DelegateCall` arm made an unrelated integer loop 25 % slower, so the
  arm stays inline. The run also found an older heap accounting effect
  (slot vectors counted with their whole capacity) that makes one string
  row vary by 8 % (backlog).
- Runtime test262: 26,277 (was 26,091), the same in stress mode;
  parse-only unchanged.
- Next: 7b, `Promise` and the job queue.

## 2026-10-16: tail calls for deferred and bound calls

- The crash from the 6c review: `f = Function.prototype.call.bind(f)`
  10,000 times, then `f()`, aborted the process with a Rust stack
  overflow. Each level was a recursion `invoke` → `call_native` →
  `invoke_deferred` → `invoke` → `invoke_bound` → `invoke_deferred`,
  which pushed no frame and charged no recursion budget. Chromium 148
  returns the result for 100,000 levels of `call`, `apply`,
  `Reflect.apply` and `bind`.
- Both recursive calls are tail calls, so `invoke_tail_calls` runs them
  in a loop, in one window at the top of the value stack that each next
  call replaces: no Rust stack and no value stack in proportion to the
  chain. 200,000 levels take 0.2 s. `invoke` keeps its old shape for
  ordinary functions and natives; the loop has its own dispatch. Each
  level ticks and charges its argument copy: without that, `call` over a
  million copies of `call` was quadratic work that the time limit did
  not stop (found while testing the fix).
- Speed: a first version, in which every call went through the loop's
  dispatch, made call-heavy `vm_bench` rows 5 to 20 % slower. With the
  separate cold loop, the mean change over all rows is +0.3 %.
- The 32,768-unit limit of bound names stays: without it, 100,000 binds
  need 128 to 256 MiB, because rope rebalancing copies (backlog).
- Runtime test262 unchanged: 26,091, the same in stress mode.
- Next: feature 7 (generators, promises, `async`).

## 2026-10-16: M7 feature 6c, iterator helpers; end of feature 6

- The abstract `Iterator` constructor, `Iterator.from`,
  `Iterator.concat`, and the 11 methods of `Iterator.prototype`. Chromium
  148 does not have `zip`, `chunks`, `windows`, `join` or `includes`, so
  they are not in scope.
- A helper is a native state machine with the generator states. The
  closure variables of the specification are fields of the helper
  object; `next` and `return` run one pass of the closure. A re-entrant
  call throws "Generator is already running".
- A step over a built-in iterator or another helper takes no result
  object (6b's `builtin_step`). Each level of a helper chain charges 2
  KiB of the recursion budget, so chains deeper than about 2,000 end
  with a catchable `RangeError` (Chromium: about 5,000).
- Measured in Chromium 148: 499 cases, all equal in swb. Found on the
  way: V8 words a `return` that is not callable differently in helpers
  and in `Iterator.from` wrappers; a `take` limit above 2^53 − 1 is a
  `RangeError` in test262 but not in Chromium.
- The implementer stopped a hung probe browser with `pkill -f chrom`,
  which ended every Chrome process on the machine. CLAUDE.md now says:
  stop only the processes you started, by PID.
- Review: no blocking bug. Recorded: `return` through a helper chain
  ends at about 400 levels (`next` at about 2,000), and two closing
  details where swb follows the specification and Chromium does not.
  Found, older than 6c: about 10,000 nested bound functions overflow
  the Rust stack and abort the process (backlog, first item to fix).
- Runtime test262: 26,091 pass (was 25,672), the same in stress mode;
  `built-ins/Iterator` 415 pass, no failure. Feature 6 took test262
  from 23,222 to 26,091.
- Next: the bound-function crash, then feature 7 (generators,
  promises, `async`).

## 2026-10-16: M7 feature 6b, `Map` and `Set`

- One table type (`object/table.rs`): a vector of entries in insertion
  order, where a delete leaves an empty entry, and an open-addressing
  index of positions with the hash stored per entry. Compaction runs at
  half deleted entries. The positions of the iterators live in the table
  and compaction corrects them; `clear` uses an epoch, so it costs O(1)
  per iterator. The list of unfinished iterators is weak: the collector
  does not trace it, and the table drops the dead handles.
- Hash: the keyed hasher of `js-text` for numbers and handles, the atom
  table's SipHash for strings, so a page cannot choose collisions.
  Feature 9 can reuse `Heap::key_hash` for `WeakMap`.
- `Map`, `Set`, `Map.groupBy`, the seven ES2025 set methods,
  `getOrInsert` and `getOrInsertComputed`, with V8's messages (1,490 of
  1,499 measured cases are a test). Chromium has a limit of 2^24
  entries; swb has the same limit and message.
- `for`-`of` and the natives that consume iterables step the built-in
  Array, Map and Set iterators without a result object.
- Speed: `set` and `get` are 2 to 3 times slower than `node --jitless`,
  most of it the native call (about 75 ns); `for (const [k, v] of map)`
  5 times, because of the destructuring (feature 13).
- Review: two quadratic cases while unfinished iterators block the
  compaction. The LRU idiom (`m.delete(m.keys().next().value)` after
  each `set`) scanned the deleted entries at the start with each new
  iterator: 400,000 steps took 13.7 s. A key deleted and added again
  lengthened its probe at each step, because deleted entries stayed in
  the index: 3 million steps took more than 2 minutes. Fixed: a `head`
  count of the deleted entries at the start, where every scan begins,
  and deletion from the index with Knuth's Algorithm R (backward shift
  for linear probing). Now 0.9 s and 2.1 s. The review of that fix
  found a third case: a full iteration per step walked the deleted
  entries in the middle (400,000 steps: 14 s). Fixed: a deleted entry
  keeps, in its unused hash field, a skip to a later position, and each
  scan shortens the path (path splitting, from union-find); now 0.43 s.
  Both fixes had their own review.
- Runtime test262: 25,672 pass (was 25,091), the same in stress mode;
  the four new groups have no failures.
- Next: 6c iterator helpers.

## 2026-10-16: M7 feature 6a, `Array`

- Feature 6 is split into 6a `Array`, 6b `Map` and `Set`, 6c iterator
  helpers (roadmap). Chromium 148 has `Map.prototype.getOrInsert` and
  `Iterator.concat`, so they are in scope; it does not have
  `Iterator.zip`, `chunks`, `windows`, `join` or `includes`.
- `Array` is complete except `fromAsync` (feature 7): `from`, `of` and
  every method of `Array.prototype`, in Chromium 148's key order and
  with V8's messages (608 of 615 measured cases are a test).
- The natives have an element access layer (`object/element_access.rs`,
  `builtins/array_access.rs`): a dense array is read and changed in its
  vector where no script can see the difference; a prototype chain of
  ordinary objects lets the loops go from one stored index to the next;
  anything else takes the specification's steps at every index. A
  sparse array of length 2^32 − 1 now costs its stored elements in
  `reverse`, `shift`, `splice`, `sort` and the searches; V8 loops for
  37 s to minutes.
- New arrays from natives use a dense builder. With it and a cache of
  the last result, 100,000 splits into 8 pieces take 20 ms (were 99 ms).
- `sort` is a stable merge sort of an index permutation, written from
  Knuth and from Sedgewick and Wayne. 100,000 integers take 15 ms
  (`node --jitless` 19 ms); with a comparator 113 ms (23 ms), because
  each call from a native re-enters the interpreter (feature 13).
- Found on the way: a rope loop could end at the heap limit with little
  live data, because the rebalance cannot collect. A safepoint now also
  collects near the limit; the cause is in the backlog.
- Review: no correctness bug in about 1,200 cases of callbacks that
  change the array and of receiver states, compared with Node.js 22.
  Fixed: input in order cost more comparator calls than in V8 (now
  n − 1). Recorded: two spec-conforming differences from V8 (`concat`
  above 2^32 − 1, `sort` of a frozen one-element array); `shift` on a
  large dense array moves the whole vector, 7 times slower than
  `node --jitless` for a queue of 100,000 elements (backlog).
- Runtime test262: 25,091 pass (was 23,222), the same in stress mode;
  `built-ins/Array` 2,804 of 3,083 (was 966); parse-only unchanged.
- Next: 6b `Map` and `Set`.

## 2026-10-16: M7 feature 5d, Unicode string functions; end of feature 5

- `js-text`: `unicode/case.rs` (the Default Case Conversion with the
  full mappings and `Final_Sigma`, simple case folding), `normalize.rs`
  (UAX #15: fully expanded decomposition tables, so nothing recurses; a
  stable sort of each run of marks; one-pass composition; a quick
  check), `collate.rs` (the order of `localeCompare`). The tables come
  from UCD 17.0.0 through `swbtools js-unicode-tables`
  (`js_case_tables.py`, `js_norm_tables.py`).
- `js`: `builtins/string_unicode.rs`. The common case is short Latin-1
  text: one pass without tables, and the same string back when nothing
  changes. Long text converts in slices of 16,384 units, which check
  the length limit, reserve heap and charge time.
- `localeCompare`: the specification's requirements, and within them
  an order close to Chromium's for Latin, Greek and Cyrillic: base
  letters on the canonical decomposition by simple case folding, then
  marks, then case with lowercase first, then code points. It agrees
  with Chromium on 600 random word pairs, and on 25,184 of the 25,200
  pairs of Chromium's sorted list (the others have Ђ). ICU's collation
  is not in scope.
- Measured: all 1,114,112 code points give Chromium 148's results for
  the case functions and the four forms of `normalize` (Chromium 148
  has Unicode 17.0); `NormalizationTest.txt` passes in full; a sample
  of it is a test (Unicode License v3, text in
  `THIRD_PARTY_NOTICES.md`).
- Speed against `node --jitless`, 10-unit strings: `toLowerCase` 124 ns
  (24 ns), `normalize('NFC')` 142 ns (43 ns), `localeCompare` 159 ns
  (40 ns).
- Review: one bug. The one-pass Latin-1 path of the case functions had
  no length check and no heap reservation: `'ß'.repeat(3e8)
  .toUpperCase()` made a string longer than V8's limit, and with a
  300 MiB heap limit the process reached 719 MB. Fixed: that path is
  only for strings of at most one slice. Also fixed: the string builder
  of 5b reserved 4 bytes per unit without a cap, so a result too long
  for a string ended at the heap limit where V8 throws `RangeError`
  (now it reserves by the text's width, at most for the maximum
  length, as `JSON.stringify` does since 5c); the generator downloads
  `NormalizationTest.txt` for the full test, as the docs say; the
  license text.
- Runtime test262: 23,222 pass (was 23,081), the same in stress mode;
  parse-only unchanged. Feature 5 took test262 from 21,621 to 23,222.
- Next: feature 6 (arrays and collections).

## 2026-10-15: M7 feature 5c, `JSON`

- `js`: `builtins/json.rs` (`parse`, `rawJSON`, `isRawJSON`,
  `Symbol.toStringTag`), `json_parse.rs` (the grammar of ECMA-404 and
  V8's messages), `json_revive.rs` (`InternalizeJSONProperty` with
  `context.source`), `json_stringify.rs`; `ObjectKind::RawJson`; heap
  helpers for fresh objects (`create_fresh_data_property`,
  `push_fresh_element`, `presize`).
- No JSON walk recurses on the Rust stack: each is a loop over a vector
  of open levels. Depth limits (ADR 0026 section 15): V8's `parse` has
  none, so swb's has none (the heap and time limits end an absurd
  text); `stringify` ends at 100,000 levels, 4,000 with a gap or a
  replacer, the reviver walk at 4,000, with `RangeError: Maximum call
  stack size exceeded`, so that a `toJSON` that makes a new object at
  each level ends in an error that script can catch.
- Measured in Chromium 148: 824 cases (`tools/probes/js-json.json`),
  806 of them a test. They give the 17 families of `SyntaxError`
  messages and when each is used, the context window (a source of at
  most 20 units is shown whole, else 10 units on each side with
  `...`), the cycle message, and the quirk that a `space` between 0 and
  1 gives line breaks without indentation.
- Speed: `parse` of a 1.4 MB text 5.8 ms (`node --jitless` 3.1 ms; was
  9.4 ms before a cache of member names, size hints from the last
  container at the same depth and fresh-property stores); `stringify`
  5.0 ms (1.9 ms).
- Review: no blocking bug. Fixed: the parse records of the reviver were
  outside the heap accounting (20 million elements reached 1.8 GB RSS
  at a 1 GiB limit; now the parse checks them every 1,024 records);
  `stringify` reserved 4 bytes per output unit, so an output too long
  for a string ended the script at the heap limit where V8 throws a
  `RangeError` (now it reserves by the buffer's width, at most for the
  maximum length); an error message copied the whole source (now only
  a source of at most 20 units). A hostile test covers the records.
- Runtime test262: 23,081 pass (was 22,888), the same in stress mode;
  parse-only unchanged.

## 2026-10-15: M7 feature 5b, `String`

- `js`: `builtins/string.rs` (the statics, character access, `concat`,
  `repeat`, `padStart`, `padEnd`, `slice`, `substring`, the trims,
  `isWellFormed`, `toWellFormed`), `string_search.rs`,
  `string_replace.rs` (`replace`, `replaceAll`, `split`,
  `GetSubstitution`), `string_iter.rs`, `string_annexb.rs`, `uri.rs`.
- Decisions:
  - `replace`, `replaceAll` and `split` look up `Symbol.replace` and
    `Symbol.split` only on objects, as test262 and Chromium 148 do
    (Node.js 22 also looks them up on primitives).
  - `GetSubstitution` is complete with captures and named captures, so
    that 8b only adds the `RegExp` side.
  - `repeat`, `padStart` and `padEnd` make ropes by doubling:
    `'ab'.repeat(2 ** 28 - 12)` is a few nodes until its code units are
    read.
  - Searches: a needle of fewer than 16 units by a scan for its first
    unit, a longer one by Knuth-Morris-Pratt; `lastIndexOf` runs the
    same search on the mirrored strings. All search, copy and URI work
    is charged to the time countdown.
  - V8's messages and its quirks (the receiver message of `trimStart`
    names `trimLeft`), measured in Chromium 148: 318 cases in
    `tools/probes/js-strings.json`, which are also a test.
- The test262 runner's default time limit in stress mode is now 30
  times longer: `decodeURI/S15.1.3.1_A2.5_T1` takes 185 s with a
  collection at every safepoint.
- Review: one bug. `$<` in a replacement template scanned for `>` before
  it checked for named captures, without a time charge, so a template of
  many `$<` was quadratic (a 4-million-unit template ran 8 s past a
  0.3 s deadline). Fixed: the spec's order, and one charged scan per
  template that remembers the next `>`. Nits fixed: a time charge in
  chunks for the quote scan of the HTML methods, docs.
- Runtime test262: 22,888 pass (was 21,621), the same in stress mode;
  parse-only unchanged. The remaining failures of the new groups wait
  for `RegExp` (8b), case mapping and `normalize` (5d), `BigInt` (10)
  and `Array.prototype.lastIndexOf` (6).

## 2026-10-15: M7 feature 5a, ropes

- `js`: a string is flat text or a rope node (`string/rope.rs`: two
  children, the length, the width and the depth). Decisions (ADR 0026
  section 15):
  - A result of at most 1,024 code units is a flat copy. The limit
    comes from memory, not speed: 128 to 1,024 run at the same speed,
    but after 2 million appends a collection keeps 27.6 MB with 256
    and 7.3 MB with 1,024 (fewer string slots per append); 2,048 is
    10 % slower.
  - A short piece merges into the edge leaf of the other operand, one
    or two levels down, so that appends, prepends and both in turn fill
    leaves and do not make chains.
  - At depth 256 the concatenation first rebalances the operand in
    place into a balanced tree of its leaves. A flatten at the limit
    would be quadratic for pieces too long to merge: 100,000 appends
    of 1,000 units take 0.2 s.
  - One access API: `Heap::text` after `Runtime::flatten` (a safepoint)
    or `Runtime::flatten_no_gc` (for paths whose callers do not root
    the string). The flatten is iterative, checks the heap limit before
    it allocates, charges time while it copies and keeps the result in
    the same string. Builders and messages copy or read a rope leaf by
    leaf. Equality and order walk the leaves of both strings without a
    flatten. Keys, atoms and the strings of `String` objects are flat.
  - The collector marks the children of a rope through its work list.
- Speed: 200,000 appends of `'ab'` 0.07 s (was 1.9 s; `node --jitless`
  0.03 s), 2 million 0.57 s (was over two minutes), 1 million
  alternating appends and prepends 0.35 s (was 19.6 s). An empty loop
  over a global variable takes 0.33 s for 2 million iterations, most of
  the rest of the gap (feature 13). `vm_bench`: the append case 23.8 →
  2.1 ms; "new Error and read stack" 5 % slower from code layout.
- Tests: 17 unit tests of the rope code, `tests/strings.rs` (24 cases
  checked against Node.js 22, each also in stress mode; `length` does
  not flatten, an index read flattens once), 5 hostile tests.
- Review: no bugs; the GC safety of every flatten call checked, also
  in stress mode with a small heap limit. Two items went to the
  backlog: the comparisons of long strings charge no time, and an index
  read of a rope cannot collect before its flatten, so it ends at a
  heap limit where a collection would make room.
- Runtime test262 unchanged at 21,621 (stress mode the same),
  parse-only 41,882.

## 2026-10-15: M7 feature 4, numbers

- `js-text`: `number/` with the parsers (StringToNumber, `parseFloat`,
  `parseInt` in one pass: at most 800 kept significant digits and a
  sticky digit, Clinger's fast path, then Rust's float parser), the
  formats (`toFixed`, `toExponential`, `toPrecision` exact on
  natural numbers of 32-bit limbs, a tie picks the larger value;
  `toString(radix)` with the shortest digits that read back, the
  closest of them; the en-US `toLocaleString`), the
  exact sum of `Math.sumPrecise` (a 2,176-bit fixed-point accumulator)
  and `Math.f16round`.
- `js`: `builtins/number.rs`, `builtins/math.rs`, `parseInt` and
  `parseFloat` in `global.rs`, `vm/random.rs` (xorshift128+). The time
  charges grow with the digits made or scanned.
- Tests: a table of 4,724 format cases (`js-text/tests/data/`, with
  the scripts that write it: Node.js 22 for `toFixed`, `toExponential`
  and `toPrecision`, Chromium 148 for `toLocaleString`, an own `BigInt`
  reference for `toString(radix)`), a table of 1,209 `parseInt` cases,
  property tests of the radix digits, case tables in
  `tests/builtins_number.rs`, hostile tests of the conversions under
  the time and heap limits.
- Provenance: the review found that the first version of
  `toString(radix)` and of `parseInt` in radixes that are not powers of
  two followed the step structure of V8's code. The implementer's notes
  said it was derived from black-box runs, but its first model in double
  arithmetic already had V8's small details; most likely it came from
  the model's memory of V8. The owner decided to rewrite both from the
  literature. A new session that did not see the old code wrote them:
  `toString(radix)` after Burger and Dybvig's free-format algorithm in
  exact arithmetic (with one change: the first digit place comes from
  the value, so that the result is the closest also for subnormals),
  `parseInt` exact in all radixes. A `BigInt` reference written from the
  definition by search gives the test expectations. Chromium differs
  often, and V8's digits often do not read back as the number.
- Reviews: the first review found no bugs; its nits were a time charge
  for number scans about 4 times too low (now one step per 6 code
  units, plus a charge for the parse of up to 800 decimal digits) and
  the message of `Math.sumPrecise` for strings (until feature 5). The
  review of the rewrite checked it against an own oracle in Python
  (12,770 `toString` and 6,580 `parseInt` cases, all equal) and found
  only nits in comments.
- Learned: Chromium's `toLocaleString` rounds the shortest decimal
  digits, not the exact value (`(1.0005).toLocaleString()` is "1.001").
  `Math.hypot` with scaling by the largest value and Kahan's summation
  gives V8's results.
- Runtime test262: 21,621 pass (was 20,639), the same in stress mode;
  parse-only unchanged (41,882).

## 2026-10-15: M7 feature 3f, `new Function`, Annex B.3.2.2 and mapped `arguments`; end of feature 3

- `js-syntax`: `parse_dynamic_function` parses the source of a
  `Function` call in V8's form `(function anonymous(P\n) {\nbody\n})`
  once and checks with positions what the specification's separate
  parses check, with V8's messages; `anonymous` is not bound. A
  parameter list stops at the limit of 65,534.
- `js`: the `Function` constructor (`vm/create_function.rs`): ToString
  of the arguments, the text built under the heap check, parse and
  compile charged like eval code, the function's code kept and the
  script's dropped, the prototype from `new.target`. V8's stack frames.
- Mapped arguments (`object/arguments.rs`): a mapped element holds its
  parameter's cell; the internal methods follow §10.4.4. A first design
  with a separate boxed map cost 17 % on calls that create the object;
  this one costs nothing measurable.
- Annex B.3.2.2: global block function vars are created only if no
  lexical declaration has the name and `CanDeclareGlobalVar` allows it;
  never an error. V8 throws a `SyntaxError` there; swb follows the spec
  and test262.
- Learned: the interpreter loop is sensitive to code size; an arm with
  an inlined slow path made fib 6 % slower. Rare paths stay out of line.
- Review: no findings except nits; about 70 parameter and body pairs of
  `Function` (comment, string, template and line-terminator tricks)
  accepted or rejected as in Node, about 90 mapped-arguments cases
  equal to Node, also in GC stress mode.
- Runtime test262: 20,639 pass (was 20,296), the same in stress mode;
  parse-only unchanged (41,882). 39 of 84 target scripts compile; the
  7 that use `Function` stop at regular expressions or `async`.
- Feature 3 is complete (six sessions, 3a to 3f, 2026-10-14 and 15):
  runtime test262 went from 8,429 to 20,639 passes; the compiler
  rejects only `yield*`, `async`, `for await`, modules, `import()`,
  `import.meta`, regular expression literals and `BigInt`. Next:
  feature 4 (numbers); feature 8a (regular expressions) can run in
  parallel, and with feature 7 (`async`) it unblocks the 45 target
  scripts that do not compile.

## 2026-10-15: M7 feature 3e, `eval` and `with`

- Plan: the last session of feature 3 is split in two; `new Function`,
  Annex B.3.2.2 and mapped `arguments` move to 3f.
- `js`: the global `eval` and direct `eval` calls (`vm/eval.rs`):
  PerformEval with the early errors of the call site,
  EvalDeclarationInstantiation (conflict checks, Annex B.3.2.3 and
  B.3.4) in Rust before the eval code runs, the vars of sloppy eval
  code in the caller's variable environment, eval code as a frame of
  the interpreter loop. A function with a direct `eval` keeps a scope
  description (`compiler/eval.rs`); its eval code captures the cells of
  its caller like a closure; `this`, `new.target`, `super`,
  `super(...)`, `arguments` and private names come from the caller.
- `with` (`vm/env.rs`, `compiler/dynamic.rs`): object environment
  records with `@@unscopables`, dynamic references with the analysis's
  counts, the `with` object as `this` of calls; code outside their
  reach is unchanged.
- Exact completion values (`UpdateEmpty`); V8's stack frames of eval
  code. `js-syntax`: functions with a direct `eval` capture every name
  that eval code can reach; the well-known names live in one table per
  process (a small eval took 12 µs, now 3 µs).
- Review: no correctness bugs; about 200 probe cases equal to Node 22,
  also in GC stress mode. Fixed: eval code with many functions that
  call `eval`, inside a function with many names, cost functions x
  names in one compile without a time or memory bound (500 functions
  and 20,000 names ran 5 s past a 2 s deadline). The call now checks
  the cost before the compile and throws the `RangeError` of the
  capture limit past 2^20 captures; below it, a compile takes at most
  0.6 s. A delta review found the same growth without a nested `eval`
  (a cell that a function uses is captured by every function around
  it: 250 levels and 60,000 names took 3.5 s); the capture plan itself
  now stops at the limit. Documented: two deviations from V8 that
  follow the spec. Backlog: closures charge no time per capture.
- Runtime test262: 20,296 pass (was 18,550), the same in stress mode;
  parse-only unchanged (41,882). 39 of 84 target scripts compile.
  Next: 3f, `new Function`, Annex B.3.2.2 and mapped `arguments`.

## 2026-10-15: M7 feature 3d, private names

- `js-syntax`: a class body with private names has one implicit
  binding (`%private`) for its private environment; private names are
  indices into it and take no register (the limit of about 64,500
  private names per class from 1b is gone; 100,000 work, as in V8).
- `js`: private fields, methods, getters and setters, instance and
  static (`vm/private.rs`, `object/private.rs`): new Private Names for
  each class evaluation, private fields as shape entries under private
  symbols (not enumerated, not affected by freezing), one brand per
  instance for the private methods (as in V8), the static ones checked
  by the constructor's identity; `#x in o`, optional chains, calls
  with `this`, updates, compound and logical assignment, destructuring
  and loop targets, nested classes. V8's messages, stack frames
  (`#m`, `get #g`) and positions.
- Review: no findings; about 70 probe cases equal to Node 22, also in
  GC stress mode, among them every key enumeration path (no private
  symbol leaks), private fields on arrays, functions, bound functions,
  String and error objects, and double stamping through a constructor
  that returns another object.
- Runtime test262: 18,550 pass (was 15,881), the same in stress mode;
  parse-only unchanged (41,882). 39 of 84 target scripts compile; none
  uses private names. Next: 3e, `eval`, `with` and `new Function`.

## 2026-10-15: M7 feature 3c, classes without private names

- `js`: class declarations and expressions (`compiler/class.rs`,
  `vm/class.rs`): the heritage with V8's `TypeError`s, the inner and
  outer bindings with their dead zones, methods, accessors, static
  members, generator methods, computed keys (once, in order), public
  fields and static blocks through the parser's two initializer
  functions, default constructors made by the compiler, `super(...)`
  with the `this` binding and its checks, `super` properties in every
  assignment form and in object literal methods (home objects in class
  slots of the closure).
- Derived constructors: `this` starts uninitialized; the result check
  runs in an epilogue outside the handlers. Field initializers and
  `super(...)` are frames, so long class chains need no Rust
  recursion.
- Stack traces and `Function.prototype.toString` follow V8 for
  classes; `console.log` prints `[class A extends B]`.
- Review: no bugs in the class machinery; about 280 probe cases equal
  to Node 22, also in GC stress mode. Fixed: the heritage and computed
  keys of a class in sloppy code ran as sloppy code (§11.2.2 says all
  parts of a class are strict; `class C extends (x = Object) {}`
  created a global). The code object now lists the instruction ranges
  of class definitions in sloppy code, and the instructions whose
  result depends on strictness check them. Backlog: V8 names instances
  of classes `#<K>` in messages, swb `#<Object>`.
- Runtime test262: 15,881 pass (was 12,958), the same in stress mode;
  parse-only unchanged (41,882). 39 of 84 target scripts compile; none
  stops at a class now. Next: 3d, private names.

## 2026-10-14: M7 feature 3b, iteration and destructuring

- `js`: `for`-`of` with iterator closing (§7.4.11) on `break`,
  `continue` and `break` to outer labels, `return`, throws and the
  return of a suspended generator, through an implicit `finally` block
  of the existing completion machinery (`compiler/iterate.rs`). A
  failure of `next` does not close the iterator. Iterator records live
  in three registers; `next` of script code runs as a frame. Spread in
  array literals, calls, `new`, optional and member calls.
- Destructuring in declarations, parameters, `catch`, loop heads and
  assignments with the order of §13.15.5 (`compiler/pattern.rs`),
  defaults with NamedEvaluation, array and object rest; parameters with
  the TDZ of later parameters, rest, unmapped `arguments`, `length`
  (`compiler/params.rs`). `js-syntax`: a parameter that is a whole
  element keeps its argument's register (60,000 parameters with
  defaults work).
- Fast paths that are not observable: the built-in Array Iterator
  steps without result objects; spread and array rest copy arrays
  without holes in bulk (`[...a]` of 1M elements: 103 ms before, 3 ms;
  `node --jitless` 1.4 ms).
- Review: no bugs; about 300 probe cases equal to Node 22, also in GC
  stress mode (iterator closing on every abrupt path, patched
  iterators during a loop, generators suspended in loops and
  defaults). Fixed: docs of the argument list limit and of the
  iterator state after a failed step; a spread now releases its
  iterator after the loop. Mapped `arguments` aliasing, which the
  split had wrongly listed as done, moves to 3e; the shared scope of a
  `catch` parameter and its block goes to the backlog.
- Runtime test262: 12,958 pass (was 10,065), the same in stress mode;
  parse-only unchanged (41,882). 38 of 84 target scripts compile (were
  16). Next: 3c, classes.

## 2026-10-14: M7 feature 3a, `for`-`in`, object literals, optional chains, tagged templates

- Plan: feature 3 (language semantics) is split into five sessions
  (3a to 3e in the roadmap), ordered by the test262 tests that each
  construct blocks: before the split, the compiler rejected about
  1,920 `test/language/` tests at `class`, 1,710 at destructuring,
  560 at `for`-`of` and 375 at `for`-`in`, and 1,420 tests of the
  built-ins groups stopped at `for`-`in` (`propertyHelper.js`).
- `js`: `for`-`in` (`vm/for_in.rs`, `ForInStart`/`ForInNext`) with
  V8's choices where §14.7.5.9 leaves them: the keys of the object and
  its prototypes are collected at the start, a key that
  `[[HasProperty]]` no longer finds is skipped, added keys are not
  visited (50 mutation and order cases equal to Node 22). The key list
  is an internal heap object, reserved first and counted in the heap;
  each key and each prototype walked costs a time step.
- Getters, setters and spread in object literals, the run-time names
  of methods and accessors with computed keys (`vm/literal.rs`),
  optional chains, tagged templates (one frozen template object per
  site and realm, cached in the code object) and `new.target`.
- Review: no bugs; 1,500 probe cases equal to Node, also in GC stress
  mode; 11 hostile scripts end by the time or heap limit. Fixed: V8's
  messages for an assignment to a call in an update or a `for` head,
  the callee text of a tagged template, and the key list of a
  `for`-`in` left in a register after `break`. Backlog: reads, `in`
  and `[[Set]]` along a long prototype chain are not charged per
  prototype (a loop of failed reads on a chain of 100,000 objects ran
  7 s past a 100 ms limit).
- Runtime test262: 10,065 pass (was 8,429); 1,289 of the 1,428
  built-ins tests that stopped at `for`-`in` pass. Parse-only
  unchanged (41,882). Next: 3b, iteration and destructuring.

## 2026-10-10: M7 feature 2c, errors, `stack` and the rest of `Function`; end of feature 2

- `js`: `AggregateError`, `cause`, `Error.prototype.toString`, and
  the `stack` property in Chromium's format, measured in Node 22
  (frame lines, `new`, methods, the 10-frame default), with V8's
  `Error.captureStackTrace` and `Error.stackTraceLimit`, which two BBC
  scripts feature-test. Every error object has an own `stack`
  accessor; the frames are captured at creation (at most 200) and the
  text is built at the first read. Source positions and the names of
  anonymous functions in traces follow V8 (`compiler/positions.rs`,
  `compiler/debug_names.rs`).
- `Function.prototype.toString` for all function kinds,
  `Function.prototype.caller` and `arguments`; `Array[@@species]`,
  `Array.prototype[@@unscopables]`, ArraySpeciesCreate, `indexOf`,
  `slice`. The test262 runner accepts `nativeErrors.js`; `jsdiff`
  removes Node's own frames, so printed stacks compare.
- Cost: 1M `throw new Error` take about 440 ms (was 245 ms;
  `node --jitless` 1,254 ms); other benchmarks unchanged.
- Review: about 40 stack traces and 30 function texts equal to Node,
  also in GC stress mode; retained errors count against the heap
  limit. Fixed: `new.target` now hides the frames up to its own call,
  as in V8 (without it, every subclass of `Error` would show an extra
  `at new E` line); the internal name of a constructor in a frame;
  the message of a refused `map` result; `jsdiff` kept no user frames
  whose path contains `node:`. Backlog: the legacy `caller` of sloppy
  functions, `Error.prepareStackTrace`.
- Runtime test262: 8,429 pass (was 7,215); new groups `Error`,
  `NativeErrors`, `AggregateError`, `Function`, `Array`. Parse-only
  unchanged (41,882).
- Feature 2 is complete: runtime test262 went from 4,235 to 8,429
  passes. About 1,150 tests of the new groups wait for `for`-`in`
  (feature 3), because `propertyHelper.js` uses it. Next: M7
  feature 3, language semantics, after a pause that the owner asked
  for.

## 2026-10-10: M7 feature 2b, symbols, `Boolean` and iteration

- `js`: the 13 well-known symbols and the `Symbol.for` registry (keyed
  by atom) as roots of the runtime (`vm/symbols.rs`); `Symbol` and
  `Symbol.prototype`; `Boolean`; `@@toPrimitive` in ToPrimitive;
  `instanceof` with `@@hasInstance` (one loop, also over bound
  chains); `@@toStringTag` in `Object.prototype.toString` and on the
  built-in objects. `%IteratorPrototype%` (`@@iterator` only; the
  iterator helpers are feature 6), the array iterator,
  `Array.prototype.keys`, `values`, `entries`, `@@iterator`, and
  `@@iterator` on arguments objects. The iterator operations of §7.4
  for natives (`vm/iter.rs`), used by `Object.fromEntries` and
  `Object.groupBy`.
- GC stress mode found that a thrown value is not rooted while it
  propagates as a Rust error: a native that calls `return` on an
  iterator after an error must root the value first. The rule and its
  helper (`hold_error`) are in ADR 0026 section 15.
- Review: about 400 cases equal to Node, also in GC stress mode; no
  other site holds a thrown value across a safepoint. Fixed: messages
  quoted whole script strings (134 MB for a 128M-unit string; now cut
  as V8 does, at 100 units plus `<...>`, and other quotes at 1,024
  units, where V8 does not cut); the message of a write to a symbol
  primitive; intrinsics that are set late are `None` until set, not
  the global object; three `console.log` formats.
- Runtime test262: 7,215 pass (was 6,679); the new groups `Symbol`,
  `Boolean` and `ArrayIteratorPrototype` pass 89, and about 40
  `test/language/` groups gained passes. Parse-only unchanged.

## 2026-10-10: M7 feature 2a, `Object`, `Reflect` and `bind`

- Feature 2 is split into three sessions (roadmap): 2a `Object`,
  `Reflect` and the property paths; 2b symbols, `Boolean` and
  iteration; 2c errors and the rest of `Function`.
- `js`: `Object` (all static functions except `fromEntries` and
  `groupBy`), `Object.prototype` with the Annex B accessor methods and
  `__proto__`, all of `Reflect`, `Function.prototype.bind`, `isNaN`,
  `isFinite`, `Math.pow`. New modules `builtins/descriptor.rs`,
  `integrity.rs`, `object_proto.rs`, `reflect.rs`, `global.rs`, and
  `vm/internal.rs` (the internal methods for natives).
- Bound functions: a call walks the chain in a loop (100,000 levels
  work). Natives can end in a deferred `[[Construct]]` with
  `new.target`. The name of a bound function is limited to 32,768
  code units until strings have ropes (feature 5): each bound function
  stores a flat copy, so a loop of `f = f.bind()` stored O(n²) units
  and reached the heap limit at 20,000 levels.
- Property paths: String objects are exotic (the heap answers for
  their characters without allocation); `ArraySetLength` converts
  string and object values; the cycle check of `[[SetPrototypeOf]]`
  charges the time countdown; `%Object.prototype%` is immutable. A
  native that lists the keys of an object charges the countdown and
  checks the heap limit before it allocates the list (a String object
  lists one key per character).
- Review: about 190 cases equal to Node, also in GC stress mode, and
  no rooting error. Fixed: bound calls did not charge the copy of
  their bound arguments (142 s past a 1 s limit); key lists of large
  String objects were allocated outside the heap limit (an abort at
  2^28 characters); an own `undefined` index property was hidden by a
  String object on the prototype chain; two messages. Removed
  `Runtime::define_accessor` (backlog M6); the tests define accessors
  in script.
- test262 runner: loads `propertyHelper.js`, `compareArray.js`,
  `isConstructor.js`, `fnGlobalObject.js`, `nans.js` and
  `decimalToHexString.js` after `sta.js` and `assert.js`. Runtime
  test262: 6,679 pass (was 4,235); the new groups `Object`, `Reflect`,
  `isNaN`, `isFinite`, `global`, `ThrowTypeError` pass 1,836, the
  `test/language/` groups 608 more. 1,153 tests of the new groups wait
  for `for`-`in` in the compiler (feature 3), because
  `propertyHelper.js` uses it.

## 2026-10-10: M7 feature 1c, modules, eval and Annex B; end of feature 1

- `js-syntax`: `parse_module` (imports and exports with import
  attributes and string names, all `export default` forms,
  `import.meta`, top-level `await`, no HTML-like comments, the module
  early errors, the module records of ParseModule); `import()` with
  options, also in scripts; `parse_eval` with the early errors of the
  call site (`new.target`, `super`, `super()`, `arguments` in field
  initializers, the caller's private names). Scope analysis: `with`
  bodies and the var scopes of sloppy functions with a direct `eval`
  (also an `eval` in the parameters, §10.2.11) are dynamic
  environments; each reference in their reach records how many of them
  to check before its static binding, so the data stays linear.
  Functions with an `eval` get every implicit binding that eval code
  may use. Annex B.3.2/B.3.3 block functions get their var binding,
  decided after the parse. Module scope: top-level bindings belong to
  the module function, exported ones are cells, imports are captures.
- `js`: the compiler rejects module code, `import()` and `import.meta`,
  compiles dynamic references with their static fallback (no `eval`
  and no `with` at run time yet), and copies hoisted block functions
  into their var bindings in function code. The parse-only test262
  mode parses module tests with the Module goal.
- Parse-only test262: 41,882 pass (was 40,604), none unsupported; the
  358 failures are regular expression syntax (feature 8a). Runtime
  test262: 4,235 pass (was 4,231). All BBC and Ars scripts parse at
  49 MB/s. Their deepest member chain is 16 links, `else if` chain 5,
  nested function expressions 10: far below the compiler limits that
  the spike found (about 2,700, 1,360, 370), so no change is needed.
- Review: no wrong verdict in about 350 module probes, 140 eval
  contexts, 120 Annex B programs run in swb-js and Node, and 4,000
  prefixes. Fixed: a 1a message for `({...a = 1} = x)` that the patch
  had changed, the position of `export async`, the namespace re-export
  in the module contract. Deviations from V8 that follow the spec or
  test262: a block function named `arguments`, nested block functions
  of one name.
- Feature 1 (the full ES2025 syntax) is complete. Next: M7 feature 2,
  fundamental objects.

## 2026-10-10: M7 feature 1b, classes and async

- `js-syntax`: classes (declarations and expressions, `extends`,
  constructors, methods, accessors, generator and async methods,
  static members, fields, private names, `#x in o`, static blocks)
  and the `async` forms (functions, arrows through the `async(...)`
  cover, methods, async generators, `await`, `for await`), with their
  early errors and V8's messages and positions, measured in Node 22.
  Private names are bindings of a class body scope; the parser checks
  them when the outermost class ends. The field initializers of a
  class belong to one synthetic function for instance fields and one
  for static fields and static blocks. `super` resolves to implicit
  home object and active function bindings, so arrows capture it like
  `this`. Annex B.3.2.4 duplicates of generators and async functions
  are errors now (planned for 1c).
- `js`: the compiler rejects the new forms with "not supported yet".
- All 60 BBC and 24 Ars scripts parse (were 34 and 19), at 48 MB/s.
  Parse-only test262: 40,604 pass (was 28,203); the 358 failures are
  regular expression syntax (feature 8a), the 591 unsupported tests
  use modules (1c). Runtime test262: 4,231 pass (was 4,152).
- Review: about 1,000 targeted sources and 1,700 prefixes compared
  with Node, no verdict difference. Fixed: a class named `await` in
  an async arrow head was accepted; unresolved private names cost
  names times nesting depth (now merged smaller into larger: 0.62 s to
  0.07 s at 300 levels and 80k names); the dead `async` reference of
  an async arrow head forced a capture; five messages and positions.
- Open: `await` in field initializers follows V8, not the spec
  (test262 has no test); a class with more than about 64,500 private
  names does not fit the registers (feature 3).
- Next: M7 feature 1c, modules and the rest of the scope analysis.

## 2026-10-09: M7 feature 1a, patterns and the remaining expressions

- `js-syntax`: destructuring (declarations, parameters, `catch`, `for`
  heads, assignment through the cover grammar), spread and rest,
  default parameters, `for`-`in` and `for`-`of`, optional chaining,
  tagged templates, `new.target`, `BigInt` literals, `yield*`,
  accessors and computed keys in object literals, `with`; their early
  errors with V8's messages and positions, measured in Node 22. The
  cover conversion stays linear: the names, scopes and functions of a
  cover expression are logged per open scope, and an arrow moves only
  its own part. Functions with parameter expressions get a separate
  body scope (§10.2.11); `let` and `const` in `for`-`in`/`of` heads get
  per-iteration cells and a TDZ for the right side.
- `js`: the compiler rejects the new forms with "not supported yet"
  before it compiles anything (`compiler/support.rs`).
- test262 has a parse-only mode with its own scores: 28,203 pass, 364
  fail (358 regular expression syntax). The runtime scores rose from
  3,762 to 4,152 (negative syntax tests). 34 of 60 BBC and 19 of 24 Ars
  scripts parse; the rest stop at `class` or `async`.
- Review: no wrong verdict in about 1,300 sources and 36,000
  truncations compared with Node; all 53,655 passing parse verdicts
  were also checked in Node. Fixed: error positions (the tests now
  check them) and some messages.
- Next: M7 feature 1b, classes and `async`.

## 2026-10-09: M6 maintenance of the JavaScript crates

- Two reviewers read `js-text`, `js-regexp`, `js-syntax` and the Python
  tools, and the crate `js` with the docs; one implementer applied the
  lists. Duplicates removed: the radix parser (the exact one of the
  lexer, now in `js-text`, also serves StringToNumber, so `"0x..."`
  strings above 2^53 now convert exactly, as in V8), the two
  multiplicative hashers (one keyed hasher in `js-text`), messages
  defined in both crates, array-length checks in four places, value
  descriptions for messages and `console.log`. Dead code removed (about
  ten unused API items, an unused instruction operand, the unused
  `js-regexp` dependency of `js`). `test262.rs` and `vm/property.rs`
  are split into modules; the modules of `js` are private; comments no
  longer refer to spike sessions. `swb-js --dump-ast` prints the AST.
- Behaviour: the tests, the test262 totals (3,762 pass) and the
  benchmark rows are unchanged within noise. No browser crate depends
  on the JavaScript crates, so `just snapshot` was not needed.
- M7 feature 1 is split into three sessions (roadmap). The Ars
  Technica scripts (24, external and inline) are in `out/ars-js/` and
  the BBC scripts in `out/bbc-js/`, git-ignored.
- Next: M7 feature 1a, patterns and the remaining expressions.

## 2026-10-09: M6 spike session 6, tools; end of the spike

- `swb-js`: a shell with `print`, `console.log`, `$262`, the limits,
  the GC stress mode and exit codes per result. `just test262` runs the
  subset of test262 (98 groups of `test/language/`, 10,183 tests) in
  0.3 s: 3,762 pass, 1,028 fail, 3,476 use syntax outside the subset;
  no panics, the same counts in stress mode. A scores file per group
  may only go up. `just jsdiff` compares output with Node.js 22;
  `just jsbench` measures against `node --jitless`
  (docs/performance.md).
- Review: no wrong verdict of the runner (each pass was checked in
  Node). Fixed: an unreadable test file counted as a pass, runs on part
  of a group lowered or broke the scores, a recursive
  `$262.evalScript` overflowed the Rust stack (re-entrant `eval` now
  charges the recursion budget), the shell did not stop on a closed
  output pipe, `jsdiff` stopped at a timeout.
- Spike report: docs/js-spike-report.md. The architecture of ADR 0026
  holds; the spike's choices are in section 14. The costs for M7: calls
  5x, property access 5x, object literals 11x slower than V8's
  interpreter (global cache, inline caches, literal shapes in feature
  13); string appends 83x (ropes in feature 5).
- `js-spike` merges into `main`. Next: M7 feature 1 (full syntax).
  M6 step 4 (the on/off setting) comes with the first engine
  integration.

## 2026-10-09: M6 spike session 5, exceptions, limits and built-ins (`js-spike`)

- `js`: a handler table per code object; a throw searches it from the
  top frame down and restores the value stack, handle scopes and no-GC
  regions at the handler. `finally` keeps the pending completion in two
  registers; each block exists once. Generators resume with a mode
  (`next`, `throw`, `return`). Termination (time limit, heap limit,
  host request) skips every handler; the runtime stays usable after it.
  A time countdown with a deadline and a termination handle for other
  threads. The first built-ins in `src/builtins/`: `console.log` in
  Node's format, the error constructors, `Object.keys`, `Array` with
  `push`, `join`, `forEach` and `map`, `Function.prototype.call` and
  `apply` as deferred calls, `String()` and `Number()`. `js-syntax`:
  `switch`.
- Measurements against `node --jitless`: a loop inside a `try` 1.15x,
  `forEach` over 1M elements 9.7x. The countdown costs about 5 % on an
  integer loop; handle scopes per element in native loops cost nothing
  measurable.
- Review: 6,000 random programs with nested `try`, loops, `switch` and
  generators gave the same output as Node, also in GC stress mode. The
  time limit had a gap: built-ins and string concatenation counted as
  one step whatever their size, so a loop of `Object.keys` calls on a
  large object ran 101 s past a 100 ms deadline. Now they charge steps
  in proportion to their work, and the hostile cases end within 3 ms
  of the deadline. Also fixed: three messages, a cap on key length and
  total output in `console.log`.
- test262 (commit 2e0a567, 2026-10-08) is downloaded for session 6.
- Next: spike session 6, the `swb-js` shell, `just test262`,
  `just jsdiff` and the benchmarks.

## 2026-10-09: M6 spike session 4, compiler and interpreter (`js-spike`)

- `js`: a compiler from the AST and the scope analysis to a register
  machine (12-byte instructions, constant pool, property sites, line
  table, verifier; each function separately, code objects created in
  one no-GC region); an interpreter with one value stack and one frame
  vector, without Rust recursion for script calls, accessor calls and
  generator resumptions; native functions with a handle scope and
  deferred calls; closures with cells; generators that move their frame
  into the generator object; the realm with the global object and the
  global lexical record; conversions and operators; the embedding API
  (`Runtime`, `eval`, native functions, errors). Error messages follow
  V8, measured in Node 22.
- Measurements (release) against `node --jitless`: `fib(27)` 4.7x, a
  10M-step integer loop 1.0x, `o.x = o.x + o.y` 4.7x, a closure counter
  3.1x, 1M object literals 10.6x slower. The time goes to global lookup
  by name and the generic `[[Get]]`, `[[Set]]` and define paths; inline
  caches and literal shapes come in M7 feature 13. Code: 5.5 bytes per
  source byte; parse and compile at 29 MB/s.
- Review: no rooting error and no panic in about 500 scripts in normal
  and GC stress mode. Fixed: Number-to-string broke exact ties upward
  (810 of 5,076 test doubles differed from Node), a string or object
  written to an array's `length` ended the script with an internal
  error, a wrapper for `this` stayed in the native's handle scope, the
  global declaration checks ran after earlier bindings were created,
  host calls could pass internal values to script, and five messages.
- Next: spike session 5, exceptions, limits and the first built-ins.

## 2026-10-09: M6 spike session 3, heap, objects and GC (`js-spike`)

- `js`: an arena per kind with (index, generation) handles; a
  stop-the-world mark-and-sweep collector with mark bits beside the
  arenas, a work list and large vectors marked in parts; weak tables
  for atoms, shape transitions and root shapes; roots from the VM,
  persistent roots, handle scopes; safepoints, reservations, the heap
  limit and a stress mode. A 16-byte `Value` with the three equality
  algorithms; flat strings of both widths and atoms; shapes with root
  shapes per prototype, shared key lists and dictionary mode; dense and
  sparse elements; the ordinary internal methods and the array exotic
  object, with accessors returned to the caller as call requests.
- Measurements (release): GC pause 16 ms for 1 million objects with 3
  properties each; 202 ns to allocate such an object; 3.1 ns per handle
  access; 169 bytes per object.
- Review: no path freed a live object, but the limit did not bound
  memory (539 MB resident at a 128 MB limit, because arenas kept their
  peak size), a heap near the limit collected at every safepoint, and a
  no-GC region could switch the limit off. Fixed: the limit counts the
  slots of every arena, a sweep gives back the free tail with a
  generation floor for reused indices, a live size above 90 % of the
  limit after a collection ends the script, safepoints in no-GC regions
  check the limit. A second review of the fixes found that counting the
  doubled vector capacity could end a script at 75 % live data; the
  limit now counts slots up to the length (the resident pages), and
  handle-scope tokens carry an id. Resident growth in the three-phase
  test: 48 MiB at a 128 MiB limit.
- ADR 0026 got section 14 (changes from the spike).
- Next: spike session 4, the compiler and the interpreter core.

## 2026-10-09: M6 spike session 2, parser and scope analysis (`js-spike`)

- `js-syntax`: an AST arena (`Expr` at most 24 bytes, `Stmt` 32; node
  types for the whole grammar), a recursive-descent parser for the
  subset of roadmap step 3.2 with re-scanning for `/` and template `}`,
  arrow parameters converted from the parenthesized expression, early
  errors with V8's messages (about 400 cases measured in Node), and
  "not supported yet" outside the subset. The scope analysis runs over
  tables after the parse, without recursion: registers, cells, globals
  by name, captures through each function in between (flat closures),
  temporal-dead-zone flags, per-iteration `let` cells, `arguments` and
  arrow `this`. `js-text` got the shared recursion budget (approximate
  stack bytes, 4 MiB by default, weights measured in a debug build).
- 72 MB/s for parse and analysis of a 5 MB generated program, about 31
  bytes per token. 3 of 60 BBC scripts are inside the subset; the rest
  stop at `for`-`in`, destructuring, spread and other M7 constructs.
- Review: mapped `arguments` did not make parameters cells; `var`
  declarations were quadratic in the block depth (14 s for a 206 KB
  hostile script); flat-closure captures could amplify memory (523 MB
  from 510 KB); resolution was O(depth) per reference. Fixed: cells for
  mapped parameters, constant-time `var` checks, limits on captures, a
  resolution cache, an explicit `needs_tdz` flag, a register reserve for
  temporaries, three messages. Annex B.3.3 (functions declared in blocks
  in sloppy mode) is missing; it is in M7 feature 1. Right-nested `?:`
  chains stop at about 1,360 terms (backlog in the roadmap).
- Next: spike session 3, the heap, values, strings, objects and GC.

## 2026-10-09: M6 spike session 1, crates and lexer (branch `js-spike`)

- The four crates of ADR 0026. `js-text`: code units of both widths
  (`Str16`, `String16`), code points, UTF-8 conversion, and the
  identifier and white-space classes from UCD 17.0 (new `swbtools
  js-unicode-tables`; the UCD helpers moved to `tools/swbtools/ucd.py`,
  the line-break tables regenerate unchanged). `js-regexp`: a flag check
  only. `js-syntax`: the complete lexer of clause 12 and Annex B.1, on
  demand by goal symbol, with checkpoints for re-scanning and a name
  interner. `js`: a skeleton.
- The BBC scripts (3.5 MB) lex in about 28 ms (125 MB/s); interning is a
  quarter of that.
- Review: no lexer bug. Fixed: one strict-mode flag became an enum of
  the four legacy forms (Chromium has a message for each); the name
  cache used the Fx hash constant, now Fibonacci hashing (Knuth, in
  credits); `-->` at the input start no longer depends on the goal
  symbol; the regular expression error type is non-exhaustive.
- Next: spike session 2, the subset parser and the scope analysis.

## 2026-10-09: M6 step 2, architecture of the language core

- ADR 0026, written from the memos, the specifications and the
  literature only. Main choices and why:
  - Four crates (`js-text`, `js-regexp`, `js-syntax`, `js`), so that
    each can be tested alone and the regular expression engine can grow
    in parallel; `js-text` holds the code units and Unicode data that
    the other three share.
  - An AST first: cover grammars by conversion (linear), scope analysis
    over the whole function nest, captured variables in cells created
    at the declaration, so that generator frames can move.
  - A register machine with Rust enum instructions, a verifier pass and
    a handler table; `finally` with a stored completion.
  - Arenas with (index, generation) handles, stop-the-world
    mark-and-sweep, handle scopes for native code, collections only at
    safepoints, a stress mode.
  - Two string widths with ropes; shapes with transitions and the
    prototype in the shape; dense and sparse elements; no inline caches
    at first.
  - Numbers: Rust's shortest formatting and correctly rounded parsing,
    plus an own exact routine for radixes and fixed formats (no `ryu`).
  - One shared budget for all Rust recursion.
- A `reviewer` session checked ADR 0026, the roadmap and the step 1
  docs (the step 1 commit had no reviewer session; ground rule 15). It
  found an instruction-size conflict with cache operands (now property
  sites), an undefined order of collection and heap-limit checks (now
  reservations as safepoints), gaps (root shapes per prototype, the
  state after termination, a shared text crate, the stack size, extra
  arguments) and dependency errors in the M7 order (iterators before
  the language semantics, `BigInt` before typed arrays, weak
  collections with ephemerons, the regular expression feature split so
  that only its crate part runs in parallel). All fixed. No section
  number was wrong.
- Roadmap: the spike (M6 step 3) is six sessions on the branch
  `js-spike`; M7 is the ordered feature plan of the language core (14
  features).
- Next: spike session 1 (crates, `js-text`, the lexer).

## 2026-10-09: M6 step 1, JavaScript study memos

- Five `analyst` sessions (in parallel, read-only) wrote the study memos
  in `docs/js-study/` from QuickJS, QuickJS-ng, MicroQuickJS (MIT,
  license checked), MuJS (now on Codeberg) and Duktape with its design
  notes, plus the literature. Each memo is about 7,000 words. The
  orchestrator reviewed each against the rules of ADR 0025 (no code,
  pseudocode, source identifiers, opcode or field lists); all passed
  without changes except a status line. The uncertain ECMA-262 section
  numbers were checked against the draft.
- Main findings for the design: none of the five engines has inline
  caches, lazy parsing or a linear-time regular expression fallback;
  only the QuickJS family has generators, `async`, `BigInt`, weak
  references, modules and spec-exact `RepeatMatcher`. MicroQuickJS is
  closest to an index-handle heap (moving collector, registered roots,
  offsets instead of pointers). Script-to-script calls without host
  recursion: Duktape and MicroQuickJS. The BBC scripts: 3.5 MB, about
  1.1 million tokens, 16,000 functions, nesting at most 36 brackets and
  10 functions deep; several files are one line of up to 485 KB.
- Memo 1 cites ES2025 section numbers, memos 2 to 5 the current draft;
  clause 27 differs by three (README notes this).
- Next: step 2, the architecture ADR of the language core.

## 2026-10-09: JavaScript decisions

- Discussed with the owner how to add JavaScript without a third-party
  engine. Decisions are in the ground rules and ADR 0025: the
  specification, test262, literature and black-box tests are the main
  sources; `analyst` sessions read a few small engines with permissive
  licenses (QuickJS, MuJS, Duktape) and answer written questions in
  memos without code; all other sessions read only the memos. Our own
  parser. Edge libraries (number formatting, time zones, ICU4X) are
  allowed. Node.js and test262 are test tools only. An on/off setting,
  off by default. All scripts run, whatever their origin. The user-agent
  string stays.
- A rule by origin would block the sites' own code: BBC loads 55 of its
  60 scripts from `static.files.bbci.co.uk`, Ars Technica from
  `cdn.arstechnica.net`. A later ad and tracker blocker would use URL
  lists.
- ADR 0021 now also names Ladybird and the browsers' JavaScript engines.
  New agent type `analyst`; the other agent types do not read JavaScript
  engine source.
- Next: M6 (roadmap): the study memos, then the architecture ADR, then a
  spike on a branch.

## 2026-10-09: M5 maintenance

- Two read-only reviewers (layout, paint and text; the other crates,
  tools and docs) listed duplication, names and outdated docs; one
  implementer applied the selected items. `just snapshot` is
  byte-identical before and after (346 files); the compare scores do
  not change.
- Code: `grid::layout` merged with `layout_grid`, duplicate arms in the
  button layout merged, `build_flex_items` renamed `build_item_boxes`
  (it builds grid items too), `MAX_CACHED_MASK_BYTES` renamed
  `MAX_CACHED_MASK_PIXELS`, one `is_rendered` test for focus. Engine test
  helpers (`TestSite`, `open_url`, `center`, `click`, `key`) moved to
  `tests/common`. Tools: small duplicates in `pixels.py`, a dead field,
  constants for literals.
- Docs: ADRs 0006, 0013, 0017 and 0019 match M5; docs/performance.md has
  a new baseline for all five fixtures (BBC 25 ms, Ars 40 ms, Wikipedia
  37 ms).
- Skipped, with reasons in the roadmap backlog: the two sources for
  hidden details content (style and attribute), the doubled marker style
  of a `details` with `display: list-item`.
- M5 is complete. The owner accepted target 5.

## 2026-10-09: final pass on BBC (M5 item 4)

- The text pixel differences on all pages were glyph edge coverage, not
  positions: swb and Chromium use the same advances and quarter-pixel
  offsets, but tiny-skia resolves edges to 1/4 px. Glyph masks that the
  cache keeps are now filled at 4 times the size and averaged down (ADR
  0006 update). Review: large glyphs paid 16 times the cost on every
  use; they are now filled directly, with the hostile case
  `huge-glyphs`.
- Single images are scaled into their pixel-snapped rectangle (the 1–2 px
  lines at the edges of BBC images).
- Engine tests for the BBC links and `:hover` rules; no bug found.
- Scores: BBC pixels 0.9987 (full page 0.9987), Hacker News 0.9988,
  senko.net 0.9989. 148 snapshot images change.
- Target 5 is done. Next: the M5 maintenance.

## 2026-10-09: grid buttons, `scrollbar-width` (M5 item 3)

- `<button>` with `display: grid` or `inline-grid` lays out its content
  as a grid. Measured: Chromium centers only flow content of a button
  vertically; flex and grid content is laid out as in a plain container
  (stretch, `align-content`). swb centered flex content before; fixed.
- `scrollbar-width: auto | thin | none`; `none` hides the GUI scroll
  indicator (the BBC carousels). The viewport follows the root element.
- BBC geometry 0.9660 → 1.0000. Other fixtures unchanged.
- Review: no bugs. A release-only stack overflow in the `deep_nesting`
  test exists on main too (backlog).
- Next: M5 item 4, the final pass.

## 2026-10-09: `details` and `summary` (M5 item 2)

- The content of a closed `details` is laid out in a `::details-content`
  box with size, layout and paint containment, as Chromium's
  `content-visibility: hidden`. After layout the boxes move to
  `BoxFragment::hidden`: the box dump reports them, paint, hit testing,
  selection, Tab and scrolling do not see them.
- A click, Enter or Space on the first `summary` toggles `open` (not a
  click on a link or field in it). A `details` without `summary` gets the
  default summary ("Details").
- Measured: inside disclosure markers are 1.0592 em wide and keep the
  line height.
- Review: no blocking bugs; closing a `details` now also removes a
  selection in its content. The other findings went to the backlog.
- BBC geometry 0.8786 → 0.9660, no missing boxes; the open menu matches
  Chromium. Other fixtures unchanged.
- Next: M5 item 3, grid buttons and `scrollbar-width`.

## 2026-10-09: M5 plan, full-page and state comparison (M5 item 1)

- The owner accepted target 4 (Ars Technica).
- M5 plan (BBC): after M4 the page has geometry 0.8786 and pixels 0.9985.
  What remains: the content of the closed `details` menu (229 missing
  boxes) and its toggle, `display: grid` on `<button>` in the off-screen
  drawer, `scrollbar-width`, and text pixels. `quotes`, complex `:not()`
  and `::-webkit-scrollbar` from the old list are not needed.
- `compare --full-page` compares full-page screenshots (Chromium live,
  swb `--full-page`) with a score over the union of both areas and a
  list of differing regions; `compare --click SELECTOR` compares the
  state after clicks in both browsers (Playwright; swb's automation
  API). The full-page arrays are uint8 and processed in bands of 512
  rows (review: the first version used about 700 MB for BBC).
- Playwright's full-page capture does not change Chromium's layout.
- Full page: BBC 0.9981, Ars 0.9966. No layout difference and no missing
  paint feature below the first viewport. The differences are sub-pixel
  glyph positions inside words (item 4) and 1–2 px lines at the edges
  of scaled images.
- Next: M5 item 2, `details` and `summary`.

## 2026-10-09: M4 maintenance

- Two read-only reviewers (paint and layout; the other crates, tools and
  docs) listed duplication, dead code, names and outdated docs; one
  implementer applied the selected items. `just snapshot` is
  byte-identical before and after (338 files).
- Paint: the path cost model moved from `svg/` to `paint/src/path_cost/`
  (it serves inline SVG and SVG images). One helper makes the dash
  outline for both. Layer pushes take named structs (`NewLayer`,
  `LayerKind`, `SvgClipLayer`). The inline SVG raster tests moved out
  of `raster.rs` (4,257 → 3,662 lines). Module docs list path items,
  SVG clip groups, rounded clips and image reduction.
- Layout: Bezier evaluation is in `layout/src/bezier.rs` (six copies;
  the derivative-root solvers stay apart, because their thresholds
  differ and the cost numbers would change). One circle constant
  (`KAPPA`), one SVG length table, one warn-once counter for the SVG
  limits.
- Other crates: the engine's copy of `element_ids` and a second opacity
  parser are gone; constants that two crates share say so.
- Tools: `reference` and `layout-refs` wait for web fonts like `probe`;
  `substitute` uses the shared MIME parser.
- Docs: README status, roadmap (M4 done), testing.md (`substitute`, font
  waits), ADR 0021 (`wuff` is a library, not an engine port),
  architecture.md (`CountBudget`, module list).
- Backlog: the `font-variation-settings` table is not cleared per
  document; typed web font sources; the performance baseline.

## 2026-10-08: M4 item 9, final pass on Ars Technica

- Four causes behind the last 4,964 differing pixels:
  - The underline bars of the view selector were 14 px too far right.
    The box tree put an absolutely positioned child that follows text
    into the anonymous flex item around that text, so its static
    position came after the icon and the gap. In a flex or grid
    container the child now ends the anonymous item and is a child of
    the container, as in Chromium (layout test `abspos-flex-text`).
  - The round thumbnails use `overflow: hidden` with
    `border-radius: 50%`. Overflow clips now follow the rounded padding
    edge (radii reduced by the border widths), also for deferred
    positioned descendants.
  - The thumbnail grid looked coarser in swb because bilinear sampling
    of a 5× reduction aliases. Raster images drawn at less than half
    their size are now averaged 2×2 until the scale is at least 0.5,
    then sampled bilinearly.
  - Chromium paints inline SVG from the pixel-snapped origin of its
    content box; swb now does too (scale-aware). The logo differs in
    51 px instead of 820.
- The `:hover` rule forms of the page's Tailwind sheet work without a
  change (new engine test). The probe tool cannot hover, so this is not
  compared with Chromium.
- Review fixes (ADR 0024): the averaging first ran at every raster;
  200 large images drawn at 50×50 cost 4.1 s per frame. The reduced
  levels are now kept with the decoded image (at most its own size)
  and made lazily, and one frame averages at most 64 Mpx; 2,000 small
  draws of a 4000×3000 PNG take 0.10 s. A rounded clip is a layer
  group; when the layer budget ran out, 150 nested rounded boxes drew
  nothing. They now fall back to a rectangle clip. Four hostile-page
  cases.
- Ars geometry 0.9963 → 1.0000, pixels 0.9952 → 0.9992. Target 4 is
  done. BBC images below the first viewport are smoother; its scores do
  not change.
- Backlog: the word "LIST" is 0.36 px narrower than in Chromium, which
  shifts the next buttons by a fraction of a pixel.

## 2026-10-08: M4 item 8, raster cost of fills with thin separate spans

- The review of item 7 found that an anti-aliased fill of separate thin
  shapes cost far more than the model charged: a comb of 2,000–4,000
  teeth 0.25 px wide on 1,200 × 780 px took 5–6 s per frame and was
  drawn; the area under a noisy chart of 40,000 points took 1.6 s.
- Measured (tiny-skia public API, 183 new timings): coverage steps in
  quarter pixels in x and y. The extra time comes from spans that lie
  inside one pixel and cover part of it; a span that crosses a pixel
  boundary ends a group. A row costs the inside spans of each group
  times the pixels they touch (2–5.3 ns per pair, at most about 7.7 ms
  per row at 1,200 px). The time grows linearly with the teeth, not with
  their square. Fills without anti-aliasing and strokes are cheap.
- New `paint/src/svg/spans.rs` finds the spans at sample rows (crossings
  in x order, winding under the fill rule), with margins for rounding
  and slope, and charges 6 ns per pair. An O(n) bound from the sweep
  runs first; the count runs only when the bound is large and the count
  fits into the rest of the budget, and its own work is charged. Inline
  fills, clip coverage and SVG images use it (images: counted at 17
  scales; the size search now goes down from the requested size).
- The combs, stacked combs and the area are rejected in 0.05 s. The
  paths of item 7 still draw. Over all timings the real time is at most
  0.88 of the charged time. Five hostile-page cases. Snapshots unchanged.
- Review fixes. Dashes are separate shapes: a dashed stroke wider than
  a pixel is now charged from its outline (tiny-skia's public
  `Path::dash` and `Path::stroke`), counted like a fill. A line 780 px
  wide with 0.2 px dashes took 6 s; it and 15 such lines are rejected in
  0.05–0.15 s, inline and in SVG images. Strokes without dashes need no
  span charge (measured: 800 parallel lines with 0.15 px gaps take
  45 ms). Counting the spans of SVG images has a budget per document
  (2 billion units, 0.6 s): 30 images of a 250,000-segment walk decode
  in 2.2 s instead of 7.8 s. Four more hostile-page cases.
- The item 7 bench read `/proc/thread-self/schedstat`, which on this
  kernel advances in 4 ms steps; the new bench uses
  `CLOCK_THREAD_CPUTIME_ID`.
- Backlog: some fast fills are charged as slow because the model cannot
  see rounding and sub-pixel position (diagonal hatching of 1,000 thin
  filled lines: 106 ms real, rejected; the area of 20,000 points: 0.6 s
  real, rejected). Slanted edges whose spans change between sample rows
  are estimated from the samples, not bounded. Decoding SVG images of
  very many segments costs about 40 ms per 250,000 segments outside the
  counting budget, with no limit per document.

## 2026-10-08: M4 item 7, raster cost of dense paths

- The review of item 6 found pages that take minutes to draw: the path
  cost estimate charged a segment about 9 ns, but one path of 40,000
  curves across 100 rows takes 2.6 s in tiny-skia (the old estimate:
  1 ms).
- Measured (tiny-skia 0.12.0, release build, CPU time of the thread,
  315 timings; tables in ADR 0023 part 3): the fill time fits the edge
  rows (rows that each edge crosses) and the pairs of edges that cross.
  Pairs that overlap in y but do not cross cost almost nothing. Two
  edges can cross only if their bounding boxes overlap, so the model
  counts those pairs.
- New `paint/src/svg/edges.rs` counts rows and box pairs in O(n log n)
  (Fenwick trees over x). A stroke of at most 1 device pixel is a
  hairline: its time follows its length (18–60 ns per pixel), with no
  pair term. Inline fills and strokes, clip coverage and the SVG image
  estimate (ADR 0011; an exact term at the rendered size) use it. Over
  the measurements the real time is at most 1.02 of the charged time,
  except for the known gap below. Hit tests have a work budget (about
  40 ms). `SvgPath::fill_bounds` is cached: each clip reference walked
  all segments.
- A first version counted all pairs that overlap in y. Its review found
  that it rejected realistic paths: noisy line charts of 10,000–40,000
  points, a histogram of 5,000 bars, a random walk of 60,000 segments,
  SVG images of 100 paths of 400 curves. These now draw in 0.06–0.38 s
  (images at 1,000 px at a lower resolution).
- The repro pages take 0.1–0.6 s (before: 22 s to more than 120 s).
  Five hostile-page cases. The target pages do not change; their paths
  use at most 0.1 % of the budget.
- Open: an anti-aliased fill whose edges do not merge into long spans
  is charged 5 to 15 times too little. A comb of 2,000–4,000 separate
  teeth takes 5–6 s per frame and is drawn; the area under a noisy
  chart takes 3.3 s. This is item 8, next. The review of the fix also
  found that one edge far outside the window merged the x columns of
  the pair count, so a chart with a long baseline was rejected; the x
  columns are now cut to the window.
- Backlog: the weights follow the slowest case of each kind, so some
  paths that draw in time are rejected.
- ADR 0021 now also covers ports of the engines it names, such as
  tiny-skia. An agent read tiny-skia's source for the first version of
  this model; no code was copied, and the owner kept the model.

## 2026-10-08: M4 feature 6, inline SVG part 2

- `clip-path: url(#id)` on `g`, `a`, `use` and shapes, as a property or
  a presentation attribute. `clipPath` supports `clipPathUnits`, its own
  `transform`, `clip-rule`, shapes and `use` children, and `clip-path`
  on the clip path (intersection); cycles are cut. As in Chromium, the
  id is looked up in the whole document, and an invalid reference leaves
  the element unclipped. A clip that is one axis-aligned rectangle
  becomes a clip rectangle; it is dropped when it covers the content box
  (all Ars icons). Other clips are a layer multiplied by the coverage of
  the clip shapes (new display item `PushSvgClip`).
- `use` draws a copy of the referenced element whose styles inherit from
  the `use`. The style crate computes these instance trees
  (`style/src/cascade/use_instances.rs`): at most 20,000 elements and
  16 levels per document, no copy for a cycle.
- Box dump: `g`, `a`, `use` and the shapes get their fill bounding boxes
  in page coordinates, as Chromium reports them; `defs`, `clipPath`,
  `title` and elements with `display: none` get none. New layout test
  `tests/layout/inline-svg-boxes.html`.
- Hit testing: a shape is hit by its geometry (`pointer-events`). An
  SVG `a` with `href` is a link with the pointer cursor.
- `shape-rendering: crispEdges` and `optimizeSpeed` draw without
  anti-aliasing (BBC icons).
- Six hostile-page cases (`use` expansion and cycles, clip chains,
  layers and shapes).
- Scores: Ars geometry 0.7978 → 0.9963, no missing boxes; BBC 0.8053 →
  0.8786; pixels unchanged. The 229 boxes still missing on BBC are the
  content of closed `details` (M5).
- Review fixes: the `use` expansion walked `display: none` subtrees
  without counting them (10.4 s → 0.15 s on a test page); clip shapes
  with their own `clip-path` ran full-layer passes that the work budget
  did not count (19.9 s → 0.58 s). A `use` inside a `clipPath` now
  keeps the `clip-path` of its target, and the clipped-out part of a
  shape no longer takes clicks. Two new hostile-page cases.

## 2026-10-08: M4 feature 5, inline SVG part 1

- swb draws inline `<svg>` with its own code (ADR 0023). resvg stays
  for SVG images only. The outer `<svg>` is a replaced box. Its
  `width`/`height` attributes follow Chromium 148 (measured): they act
  as presentation attributes and as the natural size, an invalid value
  is `100%`, and the ratio of the attributes wins over the `viewBox`.
  SVG descendants get no CSS boxes and no text runs.
- Style: the fill and stroke properties, presentation attributes as
  author-level hints with specificity 0 (the `transform` attribute
  through `svgtypes`), two SVG 2 user-agent rules.
- Layout (`layout/src/svg/`): `g`, `a`, `path`, `rect`, `circle`,
  `ellipse`, `line`, `polyline` and `polygon`; path data with swb's own
  arc conversion (SVG 2 implementation notes); `viewBox` and
  `preserveAspectRatio`. Paint: new `FillPath` and `StrokePath` items,
  rasterized with tiny-skia; group opacity as layers; a clip at the
  content box.
- Limits: 50,000 shapes and 1,000,000 path segments per document,
  groups 64 deep, dash arrays of 256 entries, strokes with more than
  100,000 dashes drawn solid, a work budget for paths per strip. Seven
  hostile-page cases.
- The probe tool compares `ink` with swb (`--with-swb`).
  `tools/probes/inline-svg.json` has 16 cases; all sizes match.
- Scores: Ars geometry 0.7740 → 0.7978, pixels 0.9898 → 0.9952; BBC
  geometry 0.7775 → 0.8053, pixels 0.9942 → 0.9985. The count of
  missing boxes went up (Ars 217, BBC 202): Chromium reports boxes for
  `g` and the shapes, which part 2 adds.
- Review fixes: each `<g>` with `opacity` below 1 took a layer, and
  20,000 such groups took 80 s. Now at most 256 layers per document;
  past the limit the group opacity multiplies the alpha of each child
  paint, and the same page takes 1.9 s. A group with one shape and one
  paint needs no layer. Path fills cost about 2.6 ns per pixel, opaque or not,
  so the work budget now counts every pixel as blended. `<style>` in
  SVG is now a document style sheet; as in Chromium, a `type` other
  than empty or `text/css` turns off a `<style>` element, also in HTML.

## 2026-10-08: M4 feature 4, web fonts part 2

- New properties `font-variation-settings` and `font-feature-settings`
  (`style/src/font_settings.rs`), and the same two descriptors in
  `@font-face`. As in Chromium, the computed value is sorted by tag and
  keeps the last value of a repeated tag, and the `font` shorthand
  resets both. At most 64 tags per declaration.
- Axis values come in this order: font matching, the `@font-face`
  descriptor, the property. This also applies to variable system fonts.
  Synthetic bold ignores the property (measured in Chromium 148).
- The metric descriptors `size-adjust`, `ascent-override`,
  `descent-override` and `line-gap-override` apply in the text crate
  (shaping, metrics, glyph masks), so layout code did not change. The
  overrides are ratios of the size after `size-adjust` (measured).
- `src: local()` matches the full name or the PostScript name of a
  system font, ignoring ASCII case and spaces, and loads without a
  request. `local("Arial")` does not match in Chromium either, so the
  fallback faces of both target pages never load.
- Ars geometry 0.6908 → 0.7740, pixels 0.9544 → 0.9898: the headings
  now use `wght` 660. BBC is unchanged. New: probe file
  `tools/probes/web-fonts-2.json` (16 cases), a variable test font made
  for swb (`crates/text/tests/webfonts/swb-variable.ttf`, CC0, with its
  build script), five hostile-page cases.
- Review fix: each distinct `font-feature-settings` list needs its own
  shape plan, and the plan lookup is linear, so 60,000 distinct lists
  took 11.1 s. A font instance now keeps at most 32 plans (0.81 s).
- Tools: `just review-tree reset` failed when the review worktree held
  a patch that touched files changed by the new commit; it now checks
  out with `--force`.
- Backlog: in Chromium, `letter-spacing` other than 0 turns off optional
  ligatures; `ex` uses 0.5em in swb; automatic `opsz`; named instances
  of variable fonts in `local()`.

## 2026-10-08: M4 feature 3, web fonts part 1

- `@font-face` works (ADR 0022). Style parses the descriptors
  (`style/src/font_face.rs`) and keeps the rules with their `@media` and
  `@supports` conditions. The text crate owns the face set
  (`text/src/web.rs`): web families shadow system families of the same
  name, CSS Fonts 4 §5 matching selects a composite font, and its faces
  are checked per character, the last rule first.
- A face loads only when text needs it, and for a line box only the face
  that covers U+0020 (measured in Chromium). The engine loads the faces
  after layout (each URL once, `src` entries in order) and lays out again
  when a font arrives. Font loads count as pending requests, so headless
  rendering waits for them. `local()` fails until part 2. All
  `font-display` values act as `swap` with an infinite swap period.
- WOFF and WOFF2 decoding: the `wuff` crate (MIT) with swb's own Brotli
  and zlib decompressors. A read of its source for robustness found two
  gaps, which swb closes: WOFF 1.0 tables that overlap or repeat, and
  allocation of the declared size before decompression. Limits: 32 MiB
  file, 32 MiB decompressed, 64 MiB decoded.
- Variable fonts get `wght`, `wdth`, `slnt` and `ital` from the font
  properties, clamped to the descriptors (moved from part 2: both Ars
  families are variable). Synthetic bold and oblique follow rules
  measured in Chromium 148 with the probe tool's new `ink` query. The
  probe tool also got `files` (fonts next to the page); 32 cases in
  `tools/probes/web-fonts.json`. Seven new hostile-page cases.
- Review fixes: itemizing text with many loaded faces in one composite
  font took time proportional to characters × faces (49 s for 1,000
  faces and 300,000 characters that no face has). Now itemization keeps
  the result per distinct cluster and checks at most the last 256 faces
  of a composite (0.2 s). The probe tool now waits for
  `document.fonts.ready`, because one Chromium measurement differed
  between runs.
- Scores: Ars geometry 0.1830 → 0.6908, BBC 0.0240 → 0.7775 (pixels
  0.9587 → 0.9942). Ars pixels went down, 0.9595 → 0.9544: the
  headings use `font-variation-settings: "wght" 660` (part 2), so swb
  draws them at `wght` 700, wider, and the cards below move.

## 2026-10-08: M4 feature 2, `:host` and `sizes="auto"`

- `:host`, `:host()` and `:host-context()` parse and match nothing (no
  shadow trees), so Tailwind's base rule `:host,html{...}` now applies
  to html. Chromium rejects `:host()` with a complex selector or a list.
- `sizes="auto"` on lazy images: the candidate is selected after layout
  from the content-box width (`engine/src/page/auto_sizes.rs`) and again
  when the width, viewport or scale changes (at most 8 times per image);
  the old image stays until the new one loads. New in style: `contain`
  and `contain-intrinsic-size` (full syntax); the user-agent rule for
  such images; size containment for replaced elements; the
  `aspect-ratio: auto w/h` hint of `img` attributes (before: `video`
  only).
- Chromium 148, measured: for eager images `auto` is `100vw` and ends
  the list (the spec skips it); swb does the same. With JavaScript off,
  `loading=lazy` defers nothing. For lazy images on a fast local file,
  the chosen source depends on timing (first request against layout);
  the probe file keeps only the cases that do not.
- Correction of the previous entry: the new Ars capture has the same
  103 resources as the first one. Chromium loads the `100vw` candidates
  too, for the hidden (`display: none`) copies of the card images. The
  fixture is in this commit, substituted (86 images; its three font
  families are under the OFL and stay): 4.17 MB instead of 9.25 MB. Ars
  geometry 0.1491 → 0.1876 on the first capture; on the new, substituted
  capture geometry 0.1830, pixels 0.9595.

## 2026-10-08: M4 Ars Technica, `aspect-ratio`

- The owner added two targets, in this order: Ars Technica (target 4,
  M4) and BBC (target 5, M5), both with JavaScript off. Both fixtures
  were captured. Baselines: Ars geometry 0.0531, pixels 0.7841; BBC
  geometry 0.0290, pixels 0.9583. Both pages are close in structure;
  most differences come from web fonts, inline SVG and, on Ars, boxes
  with `aspect-ratio`. The M4 plan is in the roadmap (seven features).
  The BBC fixture is in this commit; the Ars fixture follows after
  `sizes="auto"` (feature 2), because swb now loads 1536w image
  candidates where Chromium loads 384w ones.
- Owner decision: the repository is public, so fixtures must not publish
  photos or commercial fonts. New `swbtools substitute`
  (`just substitute`, docs/testing.md): every raster image becomes a
  generated placeholder of the same size and format; every font without
  a free license becomes DejaVu Sans in the same format (not Liberation,
  the fallback of the test fonts, so the fixture still shows whether a
  browser uses the web font). The BBC fixture is substituted (67
  images, 6 BBC Reith fonts); new baseline geometry 0.0240, pixels
  0.9586.
- Decision: swb draws inline SVG with its own code. ADR 0003 allows
  resvg only for SVG as an image format (`<img>`, CSS images).
- Feature 1, `aspect-ratio` for non-replaced boxes
  (`layout/src/aspect.rs`): blocks, floats, inline-blocks, flex items,
  grid items and absolutely positioned boxes take an `auto` axis from
  the other axis; min and max sizes transfer as for images; a height
  from the ratio is definite for percentage children and grows to the
  content (`min-height: auto`) unless the box is a scroll container.
  Rules measured in Chromium (`tools/probes/aspect-ratio.json`, 22
  cases). On Ars, all 61 `aspect-video` and `aspect-square` boxes now
  match Chromium: geometry 0.0531 → 0.1491, pixels 0.7841 → 0.9592,
  page height 7,420 → 9,505 px (Chromium 9,626).

## 2026-10-08: M3 maintenance

- Two read-only reviewers (layout; the other crates, tools and docs)
  listed duplication, dead code, names and outdated docs; two
  implementers applied the selected items in separate crates. `just
  snapshot` is byte-identical before and after.
- Layout: shared helpers for width/height limits, `auto` self-alignment
  and the alignment edge (new `align.rs`, one `Edge` for grid and
  positioned layout), box-sizing conversion, margins and point/rect
  arithmetic; module docs and a module map in `lib.rs`.
- Other crates: the HTML integer and float microsyntaxes are in
  `dom/src/microsyntax.rs` (five copies removed). As the spec says, `-0`
  now parses as 0 (`maxlength`, `rowspan`, `colspan`, `span`); this is
  the only behaviour change. `escape_html` is in `net`; `mul_255` in
  paint; the shorthand parser is split by property group.
- Tools: `browser.session` and `browser.load_html` replace five copies of
  the Chromium start-up and page loading; Chromium now closes also when
  a page load fails.
- Docs: README status, architecture (flex, replaced and intrinsic
  sizing, the two `calc()` implementations, microsyntaxes), roadmap
  backlog (parsed but unused properties, missing media query units).

## 2026-10-08: Shared tools for the agent workflow

- The owner accepted target 3 (Wikipedia) and closed the question of why
  Chromium source was read (ADR 0021, "Follow-up").
- New tools that the serial agent workflow (CLAUDE.md) relies on, all in
  docs/testing.md:
  - `swbtools probe` (`just probe`): JSON case files with HTML documents
    and queries (boxes, client rects, computed values, script values),
    run in Chromium with the test settings and, with `--with-swb`, in
    swb, compared box by box. It replaces the one-off Playwright scripts
    of M2 and M3. First use: swb and Chromium both give no width to
    columns that only spanning cells cover (a row of `colspan=1000`
    cells is a few px wide in both).
  - `swbtools hostile` (`just hostile`): 64 generated hostile pages, one
    or more for each limit in ADRs 0007, 0010, 0011 and 0015–0019, plus
    generic ones, each run with a time and memory limit and a watchdog.
    Known failures: generated `content` text without a size limit (the
    high-priority bug, next task) and html5ever's quadratic deep nesting
    (100,000 nested `div`s: 13 s).
  - `tools/review-tree.sh` (`just review-tree`): the persistent review
    worktree `../swb-review` with its own target directory.
- CI: `cargo deny --offline` failed on GitHub because the build downloads
  only the crates of the host platform; the workflow now runs
  `cargo fetch --locked` first.
- Generated content limit (the high-priority robustness bug of M3): box
  construction keeps at most 1 MiB of generated text per box tree
  (`MAX_GENERATED_TEXT`; `::before`, `::after`, `::marker` and marker
  numbers) and drops the rest with one warning. 100 KB of `content` on
  3,000 elements took 10 s and 13 GB; now 0.16 s and 84 MiB. At 4 MiB the
  block variant still took 940 MB (inline layout of short words is
  memory-heavy; backlog), so the limit is 1 MiB.

## 2026-10-07: Provenance and attribution

- A provenance audit compared swb with the Chromium, Skia and Servo
  sources that `credits.md` lists. The owner decided to keep the code
  ported from BSD-3 and MPL-2.0 sources with attribution (a clean-room
  rewrite may follow) and to replace data derived from LGPL files with
  measurements.
- New: `swbtools measure` (`tools/swbtools/measure.py`, docs/testing.md)
  measures Chromium 148 black-box. `tools/tests/test_measure.py` compares
  the results with swb's data.
- Text field families (`layout/src/control.rs`): of about 450 candidate
  families, 34 make Chromium size text fields with the width of `0`: the
  31 of the old list and `Kai`, `Lucida Grande` and `#PilGi`. The match is
  on the first family of `font-family` and case-sensitive (`helvetica`
  uses the average width); names that start with `.` are not special.
  swb matched case-insensitively and treated `.` names as special; it
  now does what Chromium does (new layout test
  `forms-zero-width-families`).
- Font size keywords: the measurement confirms the old tables (the 16px
  row is the same in quirks mode). A quirks mode page from
  `page.set_content` after a standards mode page in the same tab kept the
  standards table; the tool loads files instead.
- `ua.css`: the form control rules are rewritten from the HTML Standard
  (spec order, unsupported properties left out) and from measured
  computed values; ruby, frameset, `meter` and `progress` rules cite the
  spec text or the measurement; the `map` and `output` rules (the initial
  value) are gone. Changes where the old rules differed from Chromium:
  disabled checkboxes, radio buttons and image and file inputs keep a
  transparent background; color inputs are `border-box`; range inputs
  have `color: #9d968e`; a text area's placeholder inherits `white-space`
  (it wraps); `marquee` has `text-align: start` (the spec's `initial`)
  and `white-space: nowrap`. `just snapshot` is unchanged. Kept on
  purpose, with comments: the select background (`Field`; Chromium
  computes rgb(239, 239, 239) but draws white) and
  `ButtonBorder` (#767676 in swb, black in Chromium, whose native look
  draws gray).
- Attribution: comments at the derived Chromium code (table layout, grid
  track sizing, sticky offsets, `try_opportunity`, `blocks_content_sizes`,
  the check mark), the Skia data (metric-compatible classes, fake bold
  widths); the Servo-derived `CollapsedMargin` and `BlockMargins` moved
  into their own file with the MPL-2.0 header
  (`layout/src/collapsed_margin.rs`, because the MPL-2.0 applies per
  file); new sections in `THIRD_PARTY_NOTICES.md` with the license
  texts. ADR 0021 records the findings and the decision. Corrected `credits.md`, ADRs 0006, 0010, 0015 and 0017,
  and comments in `floats.rs`, `image_source.rs` (spec order of the
  `<source>` checks, same result as measured), `submit.rs` and
  `raster.rs`.
- Workflow change (owner decision): the M3 workflow (five parallel
  workstreams, stacked reviews, many rebases, everything on the largest
  model) cost far more than the code needed. New rules in CLAUDE.md
  ("Workflow", "Agents"): one feature at a time on `main`, one review per
  feature, typed sub-agents with an explicit model and reasoning effort
  (`.claude/agents/`: `implementer-hard`, `implementer`, `reviewer`,
  `measurer`), short reports, shared measurement tools, and no reading of
  other engines' source code (ADR 0021).

## 2026-10-04: M3 Wikipedia

- M3 runs as five parallel workstreams (floats, positioning, grid, masks,
  scrolling), each in its own worktree. The integrator merges them one
  after another, with a clean-context integration review and a commit
  for each.
- Masks (ADR 0018): `mask-image`, `mask-mode`, `mask-repeat`,
  `mask-position`, `mask-size`, `mask-origin`, `mask-clip`,
  `mask-composite` and `mask`, with Chromium's property model: pure
  aliases (`-webkit-mask-image`, `-size`, `-repeat`), legacy syntaxes
  (`-webkit-mask`, `-webkit-mask-clip`, `-origin`, `-composite`,
  `-position`), and `mask-position` as a shorthand of
  `-webkit-mask-position-x/-y`. `@supports` answers as in Chromium, so
  Wikipedia takes its mask branch. A masked box paints into a layer that
  is multiplied by the mask (alpha or luminance; layers composited with
  `mask-composite`, the bottom layer's operator ignored). Mask images
  load like background images. Measured in Chromium: a failed image
  hides the box, masks do not change hit testing, and a masked box is a
  stacking context but not a containing block. The root element's mask
  and opacity also apply to the canvas background, as in Chromium.
  Limits: 32 layers per box; one memory budget for the layers of all
  open opacity and mask groups (beyond it, opacity groups draw without
  opacity and mask groups draw nothing); a mask work budget (a mask group
  starts only if its work fits). Wikipedia's menu, language, chevron and
  ellipsis icons match the reference (pixels 0.8848 → 0.8859). The
  author's two review rounds found a hang (tiled gradient masks), a
  regression (large opacity groups in full-page screenshots) and smaller
  bugs. The integration review found that full-page screenshots of long
  pages went blank when page-high groups exceeded the budgets: full-page
  screenshots are now rasterized in strips of the viewport height (at
  least 16 Mpx, `swb_paint::rasterize_in_strips`), and the budgets apply
  per strip. It also found that `mask-clip: no-clip` must cover the
  descendants that have their own layer (positioned, opacity, mask). A
  review of those fixes found unbounded gradient-tile work in nested
  masks, a seam at the last strip (it had other budgets), and inexact
  strip offsets at fractional scales: mask groups are now admitted with
  all their work (layer pixels, a cost per row, gradient tiles), the
  strips of a screenshot have equal heights and budgets, and strips are
  drawn in place with the device coordinates of one pass. All fixed with
  tests.
- Scroll containers (ADR 0019): `overflow: auto | scroll | hidden`
  boxes scroll (`hidden` only for scripts and scroll into view). Layout
  computes the scrollable overflow rectangle of each scroll container as
  Chromium does (about 70 cases measured): in-flow margin boxes, line
  boxes and the content height with the end padding, plus the border
  boxes of descendants; hanging `pre-wrap` spaces do not count. The
  engine keeps one offset per element, in whole CSS px and clamped after
  each layout; a scroll rebuilds only the display list. Absolutely
  positioned boxes whose containing block is outside a scroller, and
  fixed boxes, do not move with it (also through block-in-inline
  structures). The wheel scrolls the innermost scrollable container and
  chains outwards; keys use the scroll chain of the focused or last
  clicked node; focus, fragments and automation clicks scroll every
  container into view; selection and hit testing work in scrolled
  content. A root with `overflow: hidden` scrolls for scripts but not
  for the user. The GUI batches wheel events and shows overlay scroll
  indicators. Automation: `dom.scrollTo`, `dom.scrollInfo`,
  `input.wheel`; layout tests can scroll elements first
  (`data-scroll`). Fixture scores are unchanged (nothing on them
  scrolls at 1280×800). Three integration reviews found, among others,
  abspos boxes in positioned inline boxes that did not scroll, a root
  with `overflow: hidden` that scripts could not scroll, one display
  list rebuild per wheel event, and full-page screenshots that reset
  element offsets; all fixed with tests.
- Grid (ADR 0017): CSS Grid Layout 2 without subgrid and masonry.
  Style: the grid longhands and shorthands, `justify-items` and
  `justify-self` (`place-*` set them now), `@supports`. Layout:
  placement and auto-placement (sparse, dense, both flows, named lines
  and areas), Chromium's track collection of ranges and sets, the track
  sizing algorithm as in Chromium, the grid sizing algorithm with
  Chromium's extra row pass, item alignment, intrinsic sizes and
  baselines. Limits: lines clamped to ±10,000, a span budget per layout
  pass, work budgets for placement and named lines; because tracks are
  sets, `repeat(100000, ...)` costs as much as one track. The final
  layout of an item reuses its measuring layout when the result cannot
  differ (without this, Wikipedia's nested grids made layout 25% slower;
  now +5%). Grid scroll containers: as in Chromium, their in-flow
  content is the area of their tracks after content alignment, and items
  count only with their border boxes. Wikipedia: the table of contents
  sits beside the article; size 0.6175 → 0.8100, relative 0.4587 →
  0.7728, geometry 0.0099 → 0.0345; pixels 0.8858 → 0.8722 until floats
  exist (the text is now in its column, where Chromium wraps it around
  floated images). 13 new layout tests match Chromium. The author's
  review found 4 bugs (parser prefixes, image widths with percentage
  heights, measuring-layout reuse with a percentage `flex-basis`,
  stretched size keywords). The integration review found more: the
  measuring layout was reused where a definite height changes the
  result (`min-height`, `max-height`, auto-repeat rows); named areas and
  line names were rebuilt for every layout (20,000 areas shared by 3,000
  grids took 90 s; now they are indexed once per declaration, 0.1 s);
  the grid baseline ignored baseline-aligned items (§11.6); explicit
  `stretch` on images; border-box `min-width`/`max-width` counted the
  padding twice in intrinsic sizes (also outside grid); inline flex and
  grid scroll containers use their first baseline. All fixed with tests.
- Positioning (ADR 0016): absolute, fixed and sticky positioning, 2D
  transforms and `clip: rect()`. Layout puts a placeholder fragment at
  the static position of each absolutely positioned box (block, inline,
  flex and grid layout); after layout, one walk lays out each box in its
  containing block and replaces the placeholder, so each box is laid out
  once, also inside cached flex items and cells. Static positions, the
  CSS 2.2 §10.3.7/§10.6.4 rules, inline containing blocks, flex static
  positions, sticky offsets (Chromium's algorithm, nested sticky boxes,
  sticky boxes in scroll containers) and painted element boxes match
  Chromium in 18 new layout tests, among them reductions of Wikipedia's
  title bar, dropdowns, search field, thumbnails and sticky table of
  contents. Paint: transform groups (matrix, fixed, sticky) in the
  display list, resolved with the scroll offset when rasterizing and
  hit testing; translations are exact, other transforms draw into a
  bounded, anti-aliased layer that shares the per-strip budgets with
  opacity and mask layers. Positioned boxes with `z-index: auto` no
  longer form stacking contexts; positioned boxes keep only the clips of
  their containing block chain; fixed boxes escape all ancestor clips
  except `clip`. Scroll containers: transformed boxes are containing
  blocks for scrolling too, and out-of-flow boxes count in scroll
  ranges. Full-page screenshots keep the viewport layout and draw at
  scroll offset 0, as Chromium does. Wikipedia: geometry 0.0345 →
  0.1577, size 0.8100 → 0.9592, relative 0.7728 → 0.9217, pixels 0.8722
  → 0.8730, no missing element boxes (was 542). Hacker News at 700×900
  now scales its vote arrows (`transform: scale(1.3)` in its narrow
  layout). The integration review found the `inset: 0; margin: auto;
  height: fit-content` centering idiom broken (intrinsic height keywords
  stretched), self-alignment of abspos boxes ignored (now CSS Position 3
  §4.4, measured in Chromium), fragment navigation to a fixed element
  that scrolled the viewport, full-page screenshots of a scrolled page
  that differed from Chromium, and hostile pages that took 1–39 s (an
  opacity group around a tiny fixed box became a full-surface layer;
  sticky offsets were recomputed per group; the display-list build was
  O(items × depth)). Fixed: the display list collects items in chunks
  and computes group bounds in one pass, sticky offsets are cached per
  frame, fixed content has its own bounds; those pages take 2–31 ms.
  Typed URLs that differ only in the fragment scroll without a reload;
  selection honours `clip: rect()`; `html { position: absolute }`
  works.
- Floats (ADR 0015): an exclusion space per block formatting context
  (`layout/src/floats.rs`), the float placement rules of CSS 2.2
  §9.5.1, lines shortened by floats that move down when they do not fit,
  floats in inline content on the line if they fit, clearance with
  Chromium's margin rules (a block that clears floats waiting for its
  container's position goes exactly to the clearance offset), boxes that
  establish a BFC beside floats, auto heights that include floats, and
  intrinsic sizes with floats. Block layout knows positions in the BFC:
  containers whose top margin can still collapse wait in a chain, and
  their floats are placed when the chain resolves, without a second
  layout. Paint phases (CSS 2.2 Appendix E): block backgrounds, floats,
  inline content; positioned boxes keep tree order. Floats count in the
  scrollable overflow of scroll containers, and abspos boxes next to
  floats get Chromium's static positions. Limits: 10,000 floats per
  BFC, a work budget per layout pass, at most 64 attempts per line.
  Wikipedia: size 0.9592 → 0.9631, relative 0.9217 → 0.9377, pixels
  0.8730 → 0.8903. The author's two reviews found 2 resource risks and
  11 layout differences; the integration review found opacity and masks
  on inline boxes ignored, positioned boxes out of tree order, the
  forced clearance offset, lines in `nowrap` containers, and hostile
  pages that took up to 130 s (now under 1 s); all fixed with tests.
- Flexbox: the flex container's own `min-height` and `max-height` take
  part in the flex algorithm (single-line cross size, column main size
  and line breaking, multi-line cross size); `align-content: stretch`
  grows lines before items stretch; the container's baseline comes from
  the visually first item of the first line, synthesized from its
  border box (CSS Flexbox 1 §8.5, measured in Chromium). Wikipedia's
  icon buttons were 36 px lines instead of 32 and the page toolbar 36 px
  instead of 33; the header and toolbar now match. Known failures
  `flex-container-min-size`, `inline-flex-baseline` and
  `flex-align-content-stretch` pass.
- Media elements (ADR 0020): `<video>` and `<audio>` are replaced
  elements. A video's natural size is its poster's; without a loaded
  poster it has none (300×150 without a ratio, as in Chromium). `width`
  and `height` on `<video>` map to `aspect-ratio: auto w/h`, and the
  computed `aspect-ratio` keeps `auto` (fixes an M2 backlog item). New
  `object-position`; `<img>` and posters use `object-fit` and
  `object-position`. Posters load like `<img>` sources; media resources
  are never fetched. The controls approximate Chromium's with scripting
  disabled (always shown); their parts drop out at sizes measured in
  Chromium. Children (`<source>`, `<track>`, fallback content) get no
  boxes. Wikipedia: the video thumbnail now has its size, so the page
  below it is no longer 80 px too high; with floats and the flex fixes,
  geometry 0.2073 → 0.5136, pixels 0.9378 → 0.9766, no extra boxes.
- Responsive images: `<img srcset>` with `x` and `w` descriptors,
  `sizes`, and `<picture>`/`<source>` (`media`, `type`, `sizes`,
  `width`/`height`) (`engine/src/image_source.rs`, `css/src/sizes.rs`;
  ADR 0011 and 0007 updates). Measured in Chromium 148: candidates are
  sorted by density, and the first with density ≥ the device pixel
  ratio wins, else the densest. Natural sizes are divided by the density
  (also for SVG and `object-fit`). A selected `<source>` with `width` or
  `height` replaces both dimension attributes of the image. Sources are
  selected again after viewport or scale changes; an image keeps its
  source until the new one has loaded. Wikipedia's footer icons now have
  Chromium's sizes (size 0.9669 → 0.9694, relative 0.9476 → 0.9501).
  Two reviews found a negative-zero density bug, cancelled loads that
  never retried, and unbounded waiting lists; all fixed. The Wikipedia
  fixture gained the six 2x thumbnails that swb now requests at scale 2,
  and one icon of the 700 px layout (recorded with `--record-missing`).
- CSS counters: `counter-reset`, `counter-increment`, `counter-set`,
  `counter()` and `counters()` in `::before`, `::after` and `::marker`,
  and the `list-item` counter. A pass at the end of style computation
  (`style/src/counters.rs`) resolves counters to text and computes the
  ordinal values of list items; layout no longer numbers list items
  (ADR 0007 update). Where Chromium 148 differs from CSS Lists 3, swb
  follows Chromium (measured with DOM snapshots): the scope of a nested
  reset, `display: contents`, markers that use HTML ordinal values,
  `list-item` without presentational hints. The unit tests are generated
  from Chromium output; a review fuzzed about 13,000 values against
  Chromium. Wikipedia: the backlink letters of the references (geometry
  0.5136 → 0.5382, size 0.9694 → 0.9862). A provenance check against
  the Blink files that were read found no copied code.
- Line breaking and text measurement: break opportunities follow
  Chromium (URLs break only after `-` and `?`, a break after every run of
  spaces, UAX #14 for Unicode 17 with measured tailorings), with
  `word-break: break-all | keep-all`, `hyphens: none`, `overflow-wrap:
  break-word | anywhere` and `word-break: break-word` (in layout and
  min-content); rules at element boundaries (isolating boxes, `nowrap`
  box ends, atomic inlines in nowrap text); text widths as Chromium
  computes them (the font size truncated before shaping, item widths
  rounded up to 1/64 px, a 1/64 px fit tolerance); synthesized small
  capitals; right-to-left scripts shaped right to left with context;
  multicol containers are block formatting contexts. The first line
  breaker was a port of Blink's LGPL `text_break_iterator.cc`; a review
  found it before the commit, and a clean-room agent rewrote
  `text/src/linebreak.rs` from UAX #14, the Unicode data and about
  360,000 measured strings (`swbtools linebreaks`; tables generated from
  the measurements; 27 known differences listed). Wikipedia geometry
  0.5382 → 0.9733, pixels 0.9766 → 0.9936; Hacker News pixels 0.9909 →
  0.9981. The known failure `nowrap-atomic-inlines` passes. A review of
  the combined change found the kerning scale (now the 16.16 scale of the
  size), small-caps line metrics in fallback fonts, `bidi-override`
  shaping and smaller items; all fixed. With the counters, Wikipedia
  geometry is 0.9978 (pixels 0.9936): target 3 is done.
- Text: a variable font with a malformed `wght` axis (min > max) no
  longer panics; the axis range includes the default value, as in
  HarfBuzz.
- `just snapshot DIR` (`tools/snapshot.sh`) writes swb's rendering of
  all fixtures and layout tests, to check that a refactoring changes
  nothing (testing.md). The M2 maintenance pass used it first.

## 2026-10-04: M2 maintenance

- End-of-milestone review of the whole codebase. Five clean-context
  agents each reviewed a group of crates (css and style; layout and text;
  dom and paint; engine; net, automation, swb and the Python tools) in
  their own git worktree; the integrator merged the patches and fixed the
  shared docs.
- Behaviour is unchanged. A snapshot script wrote the layout dump, the
  DOM dump and full-page screenshots (1280×800, 700×900, and 1280×800 at
  scale 2) of every fixture, and the layout dump and a screenshot of
  every layout test. The snapshots before and after the changes are
  byte-identical, for each agent's patch and for the merged result.
- Dead code removed: unused helpers in css (`Declaration::parser`,
  `MatchingContext::clear_caches`, `Stylesheet::parse`), layout
  (`Rect::size`, `Rect::outset`, unused table builder methods and
  parameters), net (`impl Extend for Headers`) and engine
  (`TextEdit::select`).
- Duplication removed: style's Bloom filter keys come from the parsed
  selector (`Selector::ancestor_keys`) instead of serializing and
  re-tokenizing each selector; one shrink-to-fit width; shared table
  helpers; one word lookup for double clicks and text fields; one
  "nearest link" search; one editability rule for form controls; the
  history entry holds its `Commit`; shared test helpers in every crate.
- Narrowed many `pub` and `pub(crate)` items; corrected wrong spec
  section numbers and anchors (tables, form encodings), outdated module
  docs and comments; dated update notes in ADRs 0004 to 0010 and 0013.
- The reviewers found 10 bugs (one panic on a malformed system font).
  They are listed in the roadmap ("Backlog from the M2 maintenance
  review").
- M3 plan: five workstreams (floats, positioning, grid, masks,
  scrolling). `@font-face` and `@import` moved to "Later": the Wikipedia
  page uses neither.

## 2026-10-03: M2 Hacker News

- The owner accepted Hacker News (target 2).
- The owner allowed the Public Suffix List (MPL-2.0) as a one-off license
  exception (ADR 0014). `deny.toml` now declares the real license of the
  `psl` crate (the crate metadata says only MIT/Apache-2.0, and its copy
  of the list has the license header removed) and allows MPL-2.0 for that
  crate only, and only `swb-net` may depend on it. `THIRD_PARTY_NOTICES.md`
  states the license for binaries; it also names the WHATWG-derived
  stylesheets (CC BY 4.0), which binaries contain too. `fixtures/pages`
  has a note that the page snapshots are third-party material.

- Cookies: an RFC 6265bis jar in the `net` HTTP client with Chromium's
  defaults (Lax by default, schemeful sites, a 400-day cap, 180 cookies
  per domain and 3300 in total), the Public Suffix List through `psl`,
  `Request::initiator` for `SameSite`, `Request::post` and the `Origin`
  header, automation `cookies.get` and `cookies.clear` (ADR 0012). The
  list's data is MPL-2.0 (decided later the same day: ADR 0014).
- Tables (ADR 0010): Chromium's LayoutNG algorithm for column widths,
  row heights and cell alignment, automatic and fixed layout, separated
  and collapsing borders, captions, column and row backgrounds, the
  anonymous table fixup; `-webkit-center` for blocks; the quirks-mode line
  height and table cell rules; boxes for `<br>` and for inline elements
  around blocks. Hacker News geometry went from 0 to 0.9876 (the rest is
  the search field, which needs forms); Wikipedia size 0.58 → 0.62. 20
  new layout tests against Chromium. The author's review found three bugs
  (memory of block-in-inline boxes, a `display: none` sibling that split
  anonymous tables, column backgrounds painted per spanned column); the
  integration review found more: trimmed trailing spaces added a strut in
  quirks mode, table `min-height` was ignored, `<img>` with a table
  display lost its image, row gradients restarted in every cell, floats
  did not make a cell non-empty, and hostile tables could cost quadratic
  time (grid placement) or much memory (collapsed borders). All fixed
  with tests; grid placement now uses a segment tree, and collapsed
  borders have a budget per layout pass. Two findings (struts in list
  items, row backgrounds under hidden empty cells) were checked against
  Chromium and are not bugs.
- SVG images (ADR 0011): resvg 0.48 (no `text` feature), detection by
  MIME type as in Chromium, natural sizes and the CSS default sizing
  measured against Chromium (24 `<img>` cases), rendering at device
  resolution with a size cache, only `data:` URLs inside SVG images.
  Three adversarial review rounds with about 75 attack files found
  crashes (reference cycles and chains that overflow the stack in usvg)
  and unbounded costs (`<use>`, markers, arcs, entities, CSS, masks,
  filters); each is bounded before conversion or rendering. Each frame
  has an SVG rendering budget; when it runs out, images use a cached
  rendering of another size or stay blank until a repaint. The Hacker
  News logo and vote arrows now match Chromium (pixels 0.9901 →
  0.9909).
- Two integration reviews of the SVG work found: a cost estimate that
  missed canvas area outside the image box (a crafted file could render
  for tens of seconds), infinite sizes from extreme aspect ratios, NaN in
  the cost bound, a redraw loop in the first per-frame budget design
  (replaced by the simpler budget above), nondeterministic choice of a
  cached rendering, and replaced-element sizing bugs that also affected
  raster images: `max-width` and `max-height` together (now the full CSS
  2.2 §10.4 table), definite heights of images in row and column flex
  containers (the known failure `flex-replaced-item` now passes). All
  fixed with tests; 3 new layout tests against Chromium. Wikipedia pixels went down 0.8854 → 0.8850: its SVG images now
  render, at positions that are wrong until floats and grid exist (M3).
- Forms (ADR 0013): control state outside the DOM (`Forms`, keyed by
  node), one editing model (`TextEdit`) for page fields and the address
  bar, controls as atomic boxes with Chromium's sizes and light theme,
  activation of buttons, checkboxes, radio buttons, labels and links
  around controls, the HTML form submission algorithm with the
  urlencoded, multipart and text/plain encodings, `POST` navigations
  that keep their body and initiator in history ("Confirm form
  resubmission" on back/forward), automation `input.type` and
  `dom.value`. The integration review found a CSRF-relevant bug (a
  reloaded `POST` lost its initiator, so it was sent without `Origin` and
  with same-site cookies), a duplicate `POST` on reload during a pending
  submission, quadratic time in disabled fieldsets, and activation and
  spec details; all fixed with tests. `swb_net::Response::redirected`
  lets a post/redirect/get to the same URL drop the body.
- Flex containers: max-content widths now include `column-gap`
  (Wikipedia geometry 0.0072 → 0.0099; pixels 0.8850 → 0.8848).
- Hacker News is done: geometry 1.0 (818 elements), pixels 0.9909; the
  search form submits to hn.algolia.com, links and history work.
- M2 ran as four parallel workstreams (cookies, tables, SVG images,
  forms), each in its own worktree and with its own commit. Each
  workstream had one or two integration reviews after the merge; they
  found real bugs in every workstream.
- Next: end-of-milestone maintenance for M2, then M3 (Wikipedia).

## 2026-10-02: M1 maintenance

- End-of-milestone review of the whole codebase. Five clean-context
  agents each reviewed a group of crates (css; style; layout and text;
  dom, paint and engine; net, automation, swb and the Python tools) in
  their own git worktree. The integrator merged the patches, made the
  changes that cross crates, and fixed the docs.
- Behaviour is unchanged. The layout agent compared full-precision
  fragment-tree dumps of all layout tests and fixtures (at several
  viewport sizes) before and after its changes: byte-identical. Scores
  and layout tests are unchanged.
- Removed dead code: unused CSS parser entry points and helpers, unused
  style value types (`BackgroundLayer`, `Sides`, `Corners`,
  `ContentItem::Attr`, `GridAutoFlowDirection`), `dump_subtree`, the
  `markup5ever` dependency, an unused manifest helper in the tools.
- Removed duplication: one CSS-wide keyword table; one 1-to-4 value
  expansion for box shorthands; one `@supports` condition-or-declaration
  fallback; `Fragment::move_by`; one `percent_decode` (exported by
  `net`); the viewport limits and the network thread count now live in
  the engine (`check_viewport_size`, `check_scale`,
  `PageConfig::DEFAULT_NETWORK_THREADS`); `Page::is_fully_loaded`
  replaces a copy in the automation crate; shared engine test helpers.
- Split `engine/src/page/mod.rs` (1,220 lines) into `mod.rs`,
  `loading.rs`, `pipeline.rs` and `scroll.rs`. The moved code is
  unchanged apart from visibility (`pub(super)`).
- Narrowed `pub` items, fixed wrong spec section numbers, added spec
  URLs, corrected module docs, ADR 0006 and 0007 details,
  `architecture.md`, `testing.md`, `performance.md` and `credits.md`.
- Fixed a flaky test: `connection_refused_is_an_error` connected to a
  port that a concurrently running test server could take; it now uses
  port 0.
- The reviewers found 12 bugs and 3 undocumented paint simplifications.
  They are listed in the roadmap ("Backlog from the M1 maintenance
  review").

## 2026-10-02: M1 senko.net, automation API

- The owner checked senko.net (hover, Tab, Enter, selection, copy) and
  copy and paste into Wayland applications, including middle-click paste:
  target 1 is accepted.

- Automation: the `automation` crate (tungstenite server, one thread per
  connection, methods executed on the page thread, `HeadlessBrowser`,
  blocking `Client`), `swb --remote-port PORT` in headless and GUI mode, a
  Python client (`swbtools.automation`). ADR 0008 accepted with changes: no
  events yet (a tungstenite connection cannot write while it waits for a
  read), an `Origin` check so web pages cannot drive swb, `browser.close`.
- Interaction (ADR 0009): mouse down/move/up and key events in the
  engine; hover, active, focus, focus-visible and target states with a
  restyle only when a selector depends on the state, and no relayout when
  no style changed; cursor shapes; Tab order per the HTML spec; links follow
  on release, not on press.
- Text selection: the box tree records a source map from processed text to
  DOM offsets, text fragments carry caret stops, and a selection is a pair
  of DOM text positions. Copy uses the `innerText` rules. The GUI copies
  with Ctrl+C (arboard; X11 fallback on GNOME) and sets the primary
  selection.
- Measured in Chromium 148 and matched: selection colors, the focus ring of
  `outline-style: auto` (and the UA rule that links get `outline-offset:
  1px`), the 4 px drag threshold.
- `swb --record-missing DIR` and `just capture-missing NAME`: add only the
  missing responses to a fixture. Added the two footer SVGs that swb
  requests to the Wikipedia fixture (scores unchanged).
- `swb --bench N` and `just perf`: per-stage timings; the baseline is in
  [performance.md](performance.md). Wikipedia: 30 ms for the whole pipeline.
- `dom.outerHtml` needed an HTML serializer (`swb_dom::outer_html`);
  `dom.querySelectorAll` uses `swb_style::query_selector_all`.
- senko.net is done: geometry 1.0, and hover, focus, selection and the
  narrow layout look the same as in Chromium side by side.
- Review before the commit: three clean-context reviewers (layout, paint,
  style and dom; engine interaction; automation, binary, tools and docs)
  reported about 40 findings, no panics. Fixed with tests: a full restyle
  on every scroll step on pages with `:hover` rules (now `:hover` waits for
  the next mouse movement, as in Chromium); the old page's stylesheet
  applied to the new document for `:target`; `user-select: none` text
  selected and copied; tabs between table cells; the cursor one movement
  behind `:hover` rules; focus on hidden elements; skip links; triple
  click selected the whole block instead of the paragraph; the selection
  highlight now fills the line box; focus rings enclose images in links;
  disabled controls in disabled fieldsets; the `browser.close` reply lost
  when swb exited quickly; keepalive pings that broke long requests in the
  Python client; server limits (request size with close code 1009, 16
  connections, a 10 s deadline for the handshake; all tested except the
  deadline).
- A second review of the fixes found 9 more issues, fixed with tests: the
  line box of text in relatively positioned inline boxes, a trailing tab
  in copied text, focus rings around clipped overflow, Chromium's exact
  "center if needed" rules for large elements, `tabindex` with leading
  zeros, and the server tests above.
- Next: M2 (Hacker News): tables, SVG images, forms, cookies.

## 2026-10-02: M0 foundation

- Built all crates of the pipeline. Five crates were written by
  sub-agents in parallel from written specifications (`net`, `css`, `text`,
  `style`, and the Python tools); the integrator wrote `dom`, `layout`,
  `paint`, `engine` and `swb`, and integrated everything.
- Captured fixtures for the three targets and their Chromium references.
- First comparison results (test fonts, 1280×800):
  - senko.net: all 65 element boxes match Chromium within 0.1 px.
  - Hacker News: readable; geometry 0 because tables are laid out as
    blocks (M2).
  - Wikipedia: readable; geometry 0.007 because of missing grid, floats
    and SVG (M3).
- Bugs found by comparing with Chromium and fixed:
  - Anonymous boxes inherited the initial border width (3 px) without the
    "style none means width 0" rule.
  - Blink floors the ascent half of the leading.
  - `overflow: clip` (the UA style of `img`) does not remove the flex
    automatic minimum size; only scroll containers do.
  - Piece grouping dropped the start of an inline box at a line start.
  - Chromium shapes across inline element boundaries (kerning between a
    space and a link's first letter) and removes trailing spaces at line
    ends, so split inline boxes end before them.
  - Nested positioned boxes were painted before their positioned
    ancestor; paint order now uses stacking contexts.
  - With system fonts, Chromium maps `serif` to Times New Roman,
    `sans-serif` to Arial, `cursive` to Comic Sans MS and `fantasy` to
    Impact (Chrome's default font settings), not to fontconfig's choice.
- Added `--with-chrome` to render the whole window headless, so the user
  interface can be checked without a display.
- Review before the first commit: three clean-context reviewers (layout;
  dom/paint/engine/swb; net/text) reported about 70 findings, most verified
  against Chromium. The same agents then fixed the agreed subset with
  regression tests: stack overflows on deep documents, exponential flex
  layout, quadratic text processing, infinite geometry, unbounded memory
  (glyph cache, image decoding, `file:` devices, content-coding chains),
  paint order and clipping of positioned boxes, hit testing in paint order,
  border colors with radii, seams at fractional scales, fragment
  navigation and history, cancelled requests on navigation, and many
  layout details (markers, margins, baselines, `vertical-align`,
  `text-transform`). The rest is in the roadmap backlog; layout items have
  a failing layout test each (`tests/layout/known-failures.txt`).
- A final review of the fixes found a few more problems, fixed with tests:
  the first version of the flex cache stored a deep copy per nesting level
  (memory proportional to depth × page size); fragment children are now
  shared. Also quadratic paths in itemization, box construction and the
  toolbar; gaps in rounded borders; fragment scrolling before images
  load; `file:` loads from web pages are now blocked as in Chromium.
- Next: M1 (automation API, hover, text selection), then tables (M2).

## 2026-10-02: Project start

- Initial Q&A with the owner. Requirements and answers recorded in
  [ground-rules.md](ground-rules.md).
- Installed the Rust toolchain with rustup (Debian's rustc 1.85 is too old
  for current winit and image crates).
- Checked the three initial targets:
  - senko.net: 5.6 KB, inline `<style>`, flexbox, media queries, no scripts.
  - Hacker News: 34 KB, table layout, one stylesheet, SVG logo, one script
    (not needed for reading).
  - Wikipedia "Web browser": 415 KB, two `load.php` stylesheets, Vector 2022
    skin, JavaScript not needed for reading.
- Wrote ADRs 0001–0005: ADR process, Rust, dependency policy, engine
  structure, testing strategy.
- Next: M0 vertical slice (see [roadmap.md](roadmap.md)).
