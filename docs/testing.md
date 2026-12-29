# Testing

This document describes the test infrastructure and how to use it. The
strategy and its reasons are in [ADR 0005](adr/0005-testing-strategy.md).

## Overview

| Level                  | Where                                   | Runs Chromium                     |
|------------------------|-----------------------------------------|-----------------------------------|
| Unit tests             | each crate, `#[cfg(test)]`              | no                                |
| Layout tests           | `tests/layout/*.html` + `*.boxes.json`  | only to regenerate `*.boxes.json` |
| Line break tests       | `crates/text/tests/linebreak.rs` + `crates/text/tests/linebreak/` | only to measure again |
| Font size and width tests | `font_size_rule_matches_chromium` in `crates/text/src/shape.rs` + `crates/text/tests/chromium-font-sizes.txt`; `crates/text/tests/font_widths.rs` + `chromium-font-widths.txt` | only to measure again |
| Page fixtures          | `fixtures/pages/<name>/`                | only to capture and to regenerate `reference/` |
| Scores (ratchet)       | `fixtures/scores.json`                  | no                                |
| Engine tests           | `crates/engine/tests/page.rs` (navigation, history, fragments, cancellation, hit testing, display list) | no |
| Interaction tests      | `crates/engine/tests/interaction.rs`    | no                                |
| Form tests             | `crates/engine/tests/forms.rs` (editing, activation, submission, POST history; a recording in-memory fetcher) | no |
| Details tests          | `crates/engine/tests/details.rs` (`details` and `summary`: toggling with the mouse and keyboard, hidden contents, default summary) | no |
| SVG image tests        | `crates/engine/tests/svg_images.rs`     | no                                |
| `clip-path` tests      | `crates/engine/tests/clip_path.rs` (M8 feature 12b: every case of `tools/probes/clip-path.json`: the grammar of `inset()`, `circle()`, `ellipse()`, `polygon()`, `path()`, `rect()`, `xywh()` and the geometry boxes with `CSS.supports`, `element.style` and `getComputedStyle` (about 500 values); the ink and box of 14 pages of clipped boxes in a screenshot (shapes of all kinds, reference boxes, transforms, children, inline boxes, tables, flex items, replaced elements, SVG elements with the three reference boxes); the stacking context; `elementFromPoint` and the hit test) | no |
| `filter` and gradient tests | `crates/engine/tests/filter.rs` (M8 feature 12c: every case of `tools/probes/filter.json` and `tools/probes/gradients.json` with Chromium's values: the grammar, `element.style` and `getComputedStyle` of about 400 filter values, the alias `-webkit-filter`, the cascade and `var()`, hit testing and the scroll size, the boxes and offset parents of the children of filtered boxes, and about 140 cases of colors at points in a screenshot: the color functions, blur profiles, drop shadows, stacking contexts, the order with `opacity`, `clip-path` and masks, root and body, inline boxes, transforms, overflow, images, and gradients with transparent stops, also repeating); unit tests in `crates/paint/src/filter/tests.rs` (the steps against Chromium's numbers) and `crates/paint/src/raster/tests/gradient.rs` (the stops) | no |
| `radial-gradient` tests | `crates/engine/tests/css_radial_gradient.rs` (M19 step 3a: every case of `tools/probes/css-radial-gradient.json`, 37,010 points, against Chromium's `tests/data/css-radial-gradient.json`; a channel may differ by 3 levels (the dither: swb has none): 27,460 points are equal, 8,488 within 2, 13 within 3; the rows of `DEPARTURES` (1,080 points: `background-repeat: round`, `background-origin: content-box`, `background-attachment: fixed` below the first screen, dashed borders, anti-aliased edges, the shadow of a translucent card, `in <color space>`) are listed with their counts) and the computed `background-image` of 35 forms (`tools/probes/css-radial-gradient-style.json`, `tests/data/css-radial-gradient-style.json`, three equal runs); hostile cases `radial-gradient-extreme-values`, `-many-stops`, `repeating-radial-gradient-tiny-periods`, `radial-gradient-masks` and `-tiles-in-60000-boxes`; unit tests in `crates/paint/src/raster/radial.rs` (the ending shape, the stops, hints, repeating, the shading) and `raster/tests/radial.rs` (items, tiles, clips, scale 2, masks) and in `crates/style/src/parse/image.rs` (valid and invalid forms) | no |
| Conic gradient and mask tests | `crates/engine/tests/css_conic_gradient.rs` (M25 step 4, ADR 0067: the 4 cases of `tools/probes/css-conic-gradient.json` (the angles, positions, stop lists, repeating gradients, tiles, rounded boxes and 14 masks of conic, radial and linear gradients with the composite operators) with the colors of a point every 7 px against Chromium 148's `tests/data/css-conic-gradient.json`, a channel may differ by 3 levels, the rows of `DEPARTURES` (anti-aliasing at curves, pixels exactly on a hard stop at the start angle, tiles of 33.3 px) are listed with their counts; the computed `background-image` of 25 forms (`tools/probes/css-conic-gradient-style.json`); the specified value of each form parses again); unit tests in `crates/paint/src/raster/conic.rs`, `ramp.rs` and `crates/style/src/parse/image.rs`; hostile case `conic-gradients-10000-stops` | no |
| Exif orientation tests | `crates/engine/tests/exif_orientation.rs` (M25 step 4, ADR 0067: the 7 cases of `tools/probes/exif-orientation.json`: the eight orientations of JPEG and PNG, WebP and APNG files, unusual and damaged Exif data, backgrounds, `object-fit`, `image-orientation`, `drawImage()`; the files are made by `tools/make_exif_cases.py` into `crates/paint/tests/data/exif/`; answers in `tests/data/exif-orientation.json`; `DEPARTURES`: two Exif segments, `image-orientation: none`); unit tests in `crates/paint/src/image.rs` (the eight values by the position of three marks, unusual data, the hostile segment at every byte) and `image_animation/tests.rs` (every frame of an APNG); hostile case `exif-hostile-images` | no |
| Initial value tests | `crates/engine/tests/computed_initial.rs` (M25 step 4, ADR 0067: 176 properties of `tools/probes/computed-initial.json` against Chromium 148's `tests/data/computed-initial.json`: 103 have the initial value in swb, the rest are listed by prefix in `NO_VALUE`; and the detection (`CSS.supports()`, `@supports`, the `style` attribute and `in`) that still says no); unit tests in `crates/style/src/cssom/resolved/initial.rs` | no |
| Set value tests | `crates/engine/tests/computed_set_keywords.rs` (M26 step 1, ADR 0067 amendment: the 13 cases of `tools/probes/computed-set-keywords.json` against Chromium 148's `tests/data/computed-set-keywords.json`, three equal runs: 292 pairs of a property and a keyword in a `style` attribute and in a rule in upper case, the inheritance of each property in a parent, a child and a grandchild, the CSS-wide keywords, the cascade (layers, `!important`, specificity, order, `revert`, `revert-layer`, media and supports rules), invalid values after valid ones, `font-synthesis`, `text-emphasis` and the prefixed names (also a color alone), `all` (also against `revert-layer` and `revert` in layers), pseudo-elements, restyles after class, attribute and rule changes, and 52 values that are not one keyword; `DEPARTURES` and `OTHER_VALUES` list the answers that differ); unit tests in `crates/style/src/set_keywords.rs` | no |
| Obsolete member tests | `crates/engine/tests/obsolete_members.rs` (M26 step 1: the 122 obsolete members of the element interfaces and the 44 string members of `ARIAMixin` of `tools/probes/obsolete-members.json` with 8 to 13 values, the content attribute set, empty and removed, against Chromium 148's `tests/data/obsolete-members.json`, three equal runs; `DEPARTURES` is empty) | no |
| Font face tests | `crates/engine/tests/font_faces.rs` (M26 step 4, ADR 0051 section 13: the 13 cases of `tools/probes/font-faces.json` against Chromium 148's `tests/data/font-faces.json`, three equal runs: the arguments, descriptors and sources of `new FontFace()`, loads of URLs and buffers, the events of `document.fonts` and their order, `setlike`, `check()` and `load()` with the faces of scripts, text and canvas that use them, frames; `departures()` lists each difference with its reason); `canvas_text.rs` `the_set_is_a_set_of_faces_without_length_and_item`; hostile cases `font-faces-*` (`hostile_cases/font_faces.py`: 10,000 faces, 12 buffers of 30 MB, buffers that are no font, `load()` in a loop, add and delete while text lays out) | no |
| XPath tests | `crates/engine/tests/dom_xpath.rs` (M26 step 3, ADR 0070: the 14 cases of `tools/probes/dom-xpath.json` against Chromium 148's `tests/data/dom-xpath.json`, three equal runs: `paths`, `axes`, `document-order`, `node-tests` and `predicates` (the fork's page `xpath.html` and more: every axis from an element and an attribute, unions for each result type), `functions` and `syntax` (the core library with `NaN`, `Infinity`, `-0`, empty node-sets, fractional `substring()` arguments, `round(-0.5)`, `translate`, `normalize-space`, `lang`, `id` with several tokens; the 350 expressions of syntax errors with their messages), `result-strings` (the fork's page `xpath_results.html`), `api` (the members, result types, resolvers, context nodes, `Attr` results, errors and prototypes), `mutation` (125 changes and whether an iterator is invalid after each), `names-html` and `name-contexts` (the rules for names in an HTML document, from HTML, SVG, MathML and no-namespace context nodes), `xml-documents` (documents of `DOMParser` and `createDocument()` of step 2) and `limits`); `DEPARTURES` (`departures()`) lists each difference with its reason (ADR 0070 section 4); unit tests in `crates/dom/src/xpath/` (`eval.rs`: limits of hostile expressions, held bytes, hidden walks, set comparisons, strings of numbers; `tests.rs`: tokens, the order of errors and of resolver calls, names in HTML and XML documents, the merge of `//`, the whitespace of `number()`, `round(-0)`, `id()` of a detached node, the tree versions); `dom-xpath.json` is written by hand: the page of a case runs its rows at load into the list `L`, and the one `js` query of the case reads `L` (a row is one line `label: value`); hostile cases `xpath-*` (`hostile_cases/xpath.py`: deep nesting, long expressions, many evaluations on a page of 50,000 elements, unions and walks that are quadratic, `string()` of 10 MB, a resolver that evaluates again, an iterator over a changing page) | no |
| XML document tests | `crates/engine/tests/dom_xml_parser.rs` (M26 step 2, ADR 0069: the 160 rows of `tools/probes/dom-xml-parser.json` (`trees`, `namespaces`, `errors`, `limits`), the 10 cases of `tools/probes/web-xml.json` and the matrix of MIME types and declared encodings (a UTF-16 label decodes as UTF-8) of `tools/probes/web-xhr-xml.json` against Chromium 148's `tests/data/dom-xml-parser.json`, `web-xml.json` and `web-xhr-xml.json`, three equal runs), `dom_xml_documents.rs` (`tools/probes/dom-xml.json`: the 38 rows of `XMLSerializer`, `createDocument` and `new Document()` of the fork's page `xml.html`, measured again; `dom-xml-documents.json`: 43 rows of the members, the XML setters of `innerHTML` and its relatives, processing instructions, selectors and names in XML and XHTML documents, `CDATASection` operations (also the partial copies of ranges), `adoptNode` and `importNode`, the clone of a document with a declaration), `dom_cdata.rs` (the case `xml-documents` of `tools/probes/dom-cdata.json`, no departure), `xhr_documents.rs` (`send(document)`: the bodies and types of `tools/probes/web-xhr-send-document.json`, measured with the log of the probe server); `DEPARTURES` (`departures()`) lists each difference with its reason; unit tests in `crates/dom/src/xml.rs` (`CDATASection`, the declarations, the fragment parser), `xml/parse_tests.rs` (the parser: events, line ends, namespaces and their errors, entities, about 60 errors with Chromium's positions, the bounds, a loop over every prefix of three sample documents and every one-character change) and `xml/build.rs` (the error document, scripts, templates, the limits, deep and wide documents); hostile cases `dom-parser-xml-*`, `xml-serializer-*`, `xml-inner-html-setter-js-on` and `xml-cdata-sections-js-on` (`hostile_cases/xml_documents.py`) | no |
| Static position tests | `crates/engine/tests/static_position_align.rs` (M25 step 4, ADR 0067: the 18 cases of `tools/probes/static-position-align.json` against Chromium 148's `tests/data/static-position-align.json`; `DEPARTURES`: a float of the same inline formatting context, `direction: rtl`) and `crates/layout/src/static_position_tests.rs` | no |
| Image clip tests | `crates/engine/tests/img_radius_clip.rs` (M25 step 4, ADR 0067: the 17 images of `tools/probes/img-radius-clip.json` with the colors of a point every 6 px against Chromium 148's `tests/data/img-radius-clip.json`; at most 12 points of a row may differ at the curve) | no |
| Rule lookup tests | `crates/style/tests/rule_lookup.rs` (M25 step 4, ADR 0067: the same cascade in standards and quirks mode and for later sheets, and 20,000 rules under one class: 7 ms, 1.27 s without the rarest-class bucket) and `crates/style/src/stylist.rs` (the bucket sizes); hostile case `rules-one-class-20000` | no |
| Raster thread tests | `crates/paint/src/raster/parallel.rs`, `composite.rs`, `tests/image_fast.rs`, `tests/region_cull.rs` (M25 step 5, ADR 0068: bands and rows each visited once; a large layer on threads gives the bytes of `draw_pixmap` at odd sizes, places and clips; video frames and a 640 x 360 draw equal the general path; a large image in parts equals the full raster, also with the image bands on (`TEST_BANDS`); `time_of_bands` and `time_of_a_scaled_canvas` are ignored measurements) and `crates/media/tests/pipeline.rs` (ADR 0047: `a_video_that_becomes_painted_before_its_frame_is_taken_gets_the_pixels`); hostile cases `many-large-layers-on-threads`, `huge-image-pixel-for-pixel` and `paused-video-shown-and-hidden-in-a-loop` (`hostile_cases/raster_threads.py`, the last with `--media`) | no |
| `conic-gradient` and gradient mask tests | `crates/engine/tests/css_conic_gradient.rs` (the pages of `tools/probes/css-conic-gradient.json` with Chrome 159's colors every 7 px: stops, hints, repeating, tiles, border images, radial and conic masks, `mask-composite`, rounded gradient borders; and the computed values) | no |
| `backdrop-filter` tests | `crates/engine/tests/backdrop_filter.rs` (M9 feature 5, ADR 0033: every case of `tools/probes/backdrop-filter.json` (131 cases) against the Chromium output in `tests/data/web-backdrop-filter.json` (`uv run --project tools swbtools probe --json tools/probes/backdrop-filter.json > crates/engine/tests/data/web-backdrop-filter.json`; run it three times and check that the outputs are equal): the syntax and computed values of about 400 values (the probe sets the property name of the `filter` syntax cases), that `-webkit-backdrop-filter` is no property, the cascade, the containing block and offset parents (also of `will-change`), drop-shadow at the box edge, and colors at points: the edge of a blur (the box is the backdrop, mirrored at its edges), the functions, the backdrop root (19 kinds of ancestor), the box's own opacity, filter, clip path and mask, the area (rounded corners, the border, `overflow` clips), the paint order, nested backdrop filters, transforms, scrolled content, fixed and sticky boxes; `SWB_PIXELS` lists the eight rows where swb departs, with reasons); unit tests in `crates/paint/src/raster/tests/backdrop.rs` (the rasterizer: edges, roots, own layers, budgets, hostile boxes) and `crates/paint/src/filter/tests.rs` (the mirrored blur with Chromium's edge values); the pixels around the Ars Technica grid settings dialog in `ars_technica.rs` | no |
| Editing tests (ADR 0073) | `crates/engine/tests/editing.rs` and `editing_input.rs` run the cases of Chromium 148 (their files are described in the sections on M27 below); `editing_mac.rs` has the keys of macOS (Option and Command, measured in Chrome 159; it builds on macOS only). On macOS the undo in a text control selects the deleted text again, as Chrome does there. | only to measure |
| CSS nesting tests      | `crates/engine/tests/css_nesting.rs`: `css_nesting/page.html` writes its rules and styles into the page, `css_nesting/chrome.txt` is the answer of Chrome 159 | only to measure again: open the page in Chrome |
| Cascade layer tests    | `crates/engine/tests/cascade_layers.rs` (M10 feature 1, ADR 0007 "Cascade layers": every case of `tools/probes/cascade-layers.json` (215 cases: the 7 `layer-*` cases of `github-css.json` as `gh-layer-*`, the order of statements, blocks, nested, dotted and anonymous layers, `@import ... layer`, layers across `style` elements, declarations in `@media` and `@supports` that do not apply, invalid preludes and CSS-wide keywords as names, `!important`, the `style` attribute, presentational hints, custom properties, `@font-face`, `revert-layer` and `revert`, and the CSSOM objects `CSSLayerBlockRule` and `CSSLayerStatementRule` with `insertRule` and `deleteRule`) against the Chromium output in `tests/data/web-cascade-layers.json` (`uv run --project tools swbtools probe --json tools/probes/cascade-layers.json > crates/engine/tests/data/web-cascade-layers.json`; run it three times and check that the outputs are equal). `cascade_layers_match_chromium` runs every row with JavaScript on; `cascade_layers_without_javascript` runs the `color`, `width` and box rows with JavaScript off, from the screenshot and the layout (no departures listed); unit tests in `swb_css` (`parser.rs`: preludes), `swb_style` (`layers.rs`: ranks; `cascade.rs`: order across sheets and media, `!important`, `revert-layer`; `cssom/sheet/tests.rs`: the rule objects) | no |
| Window tests           | `crates/engine/tests/window_opener.rs` (ADR 0171): the pages of several tabs with a small front end: `window.open()`, `opener`, messages, names, `close()`, `Cross-Origin-Opener-Policy`; the values are those of Chrome 159 | no |
| IndexedDB tests        | `crates/engine/tests/indexed_db.rs` and `crates/web/tests/indexed_db.rs` (ADR 0169): the cases of `engine/tests/indexed_db/cases.js` against the lines of Chrome 159 in `cases.json`; see "IndexedDB" below | no |
| Socket tests           | `crates/engine/tests/sockets.rs` (ADR 0165): `WebSocket`, `EventSource` and `BroadcastChannel` against a server on 127.0.0.1 (`sockets/server.rs`); the values are those of Chrome 159 | no |
| WebAssembly tests      | `crates/wasm/tests/` (ADR 0170): `execution.rs` (the instructions, with modules written by `common/mod.rs`) and `hostile.rs` (malformed and huge modules, endless loops, deep recursion). `crates/web/tests/web_assembly.rs`: the scripts of `web_assembly/` record expressions with their values and errors, and the text files are the records of Chrome 159; also with the GC stress mode. `crates/web/src/wasm/tests.rs`: the collector, the budgets, the time limit. `crates/engine/tests/web_assembly.rs`: responses and workers | no |
| `appearance` tests     | `crates/engine/tests/appearance.rs` (M12 feature 3 review fixes: every case of `tools/probes/appearance.json` with Chromium 148's answers in `tests/data/appearance.json`: the computed value per element (`none` initially, `auto` from the user-agent sheet for controls), the compat keywords, the `CSS.supports` keyword set, `-webkit-appearance` in the CSSOM, `-moz-appearance`, the cascade) | no |
| Flex min-content tests | M10 feature 2: `tools/probes/flex-intrinsic.json` (334 cases of flex container widths in a float in a 0 px, 100 px and 3000 px wide box, so the width is the min-content, a middle and the max-content size; directions, wrap, gaps, item properties, `flex-basis` limits, replaced and nested items, and contexts: flex item and table cell with `min-width: auto`, float, inline-block, abspos, grid tracks, `inline-flex`) and `tools/probes/github-nav.json`: `just probe --with-swb ...` shows the rows; 13 cases differ for reasons outside the feature (`min-width` and `max-width: min-content` on blocks (`width` works since M16 step 3c, `tests/layout/block-width-keywords.html`), `contain: size` items, `flex-basis: min-content`, percentage-width images, the max-content width of a column wrap container). The layout test `tests/layout/flex-min-content.html` (containers in a 0 px box and in flex items, a table cell, a grid and an inline-flex box, with Chromium's boxes) and `intrinsic-sizes.html`; unit tests in `crates/layout/src/intrinsic.rs` (`tests`); hostile case `flex-min-content-nesting` | no |
| Frame tests            | `crates/engine/tests/frames.rs` (M9 feature 10a, ADR 0031 sections 2 to 4 and 11: the cases `geometry`, `about-blank`, `load-order`, `cookies-frames`, `javascript-off`, `limits`, `self-embed` and `sandbox` of `tools/probes/web-frames.json` against the Chromium output in `tests/data/web-frames.json` (`uv run --project tools swbtools probe --json tools/probes/web-frames.json --case geometry ...` with these cases; three runs, equal apart from the server ports). Frame documents run no scripts yet, so the tests read them through `Page::frame_document` and the other frame accessors where the probe uses scripts; `QUERIES_LATER` lists the queries that wait for features 12 to 15. Feature 10b: `crates/engine/tests/frames/paint.rs` runs the `pixels` rows of the cases `transparency`, `javascript-off` and `paint-*` of the probe file with Chromium's values (frame content at points, `opacity`, `transform`, `border-radius`, `clip-path`, `filter`, masks, a frame scrolled by a fragment, nested frames, a `srcdoc` frame with a relative image, fixed and sticky boxes, web fonts next to a parent with the same family name, hidden frames, `backdrop-filter`, stacking, `color-scheme`, fractional positions, 1,000 frames, the full page; the case `paint-past-budget` runs with `just probe --with-swb` only, because swb departs on purpose), the syntax of `color-scheme`, the widths of the web fonts of each document, the first paint, other scales and scroll offsets, repaints after an image, a style sheet and a viewport change (the parent's display list stays: `FlushCounters::display_list_runs`), the hit test on a frame and a hidden frame that gets a box. Unit tests in `crates/paint/src/raster/tests/frame.rs` (clip, origin, scroll, canvas, groups, fixed content, nesting, culling, the item budget, deep groups), `crates/style/src/color_scheme.rs`, `crates/engine/src/web_fonts.rs` and `resources.rs` (budgets). The layout test `tests/layout/frames-visible.html` has Chromium's boxes. The review added the cases `sandbox-nested`, `srcdoc-base` and `srcdoc-no-base` (Chromium's values, three equal runs; merge new output into `tests/data/web-frames.json` with the same indent of 1), the `getComputedStyle` fields of the `iframe` elements in `geometry`, the site for cookies through a three-level chain (the requests of a leaf frame and its image), the budgets for frame documents (source bytes, nodes, style sheets; images in `resources.rs` unit tests, the arithmetic in `frames/budget.rs`), and guards for the load after the removal of a frame (JavaScript on), a completion after removal, a move in one task, `iframe` elements in a fragment, a `template` and a `createHTMLDocument` document, and a removal in the container's own `load` listener. A simulated server (`Sim`) serves a case on three origins (`127.0.0.1:8000`, `127.0.0.1:8001`, `localhost:8001`) with a cookie jar and delays. Engine tests of the frame tree (insertion, `src` and `srcdoc` changes, the same `src` again, moves, removal of an ancestor, a page navigation, stale ids), the load state (nested frames delay the load, frames made later do not), recursion, the limits, the viewports (content box, clamp, a hidden frame) and a refreshing frame; unit tests in `crates/engine/src/frames/` (ids, the navigation window, `sandbox` tokens), `document/frames.rs` (refresh contents) and `swb_net` (`Loader` clients, the site for cookies of frames)) | no |
| `WindowProxy` and document tests | `crates/engine/tests/frames/window_proxy.rs` (M9 feature 12a, ADR 0031 section 5: every query of the case `windowproxy-top` of `tools/probes/web-frames.json` against the Chromium output in `tests/data/web-frames.json` (three equal runs; `DEPARTURES` lists one row): identities, the prototype chain, descriptors, keys, `delete`, extensibility, `defineProperty`, index keys, global bindings, accessors with the proxy as their `this`, brand checks with `undefined`, `{}`, a proxy and a child of the window as `this`, events at the window, tasks and callbacks, collections, `JSON`, structured clone); `crates/js/tests/window_proxy.rs` (the realm API and its limit, the global this value, forwarding, a retarget with its caches, cached sites after each change of a property and of the chain, a proxy as a prototype and as a proxy target, the hooks of a proxy without a target, natives in their own realm, the GC stress mode); `crates/js/src/object/cache.rs` (the cache entry); `crates/web/tests/documents.rs` (two documents in two realms of one runtime through the public API, normal and in the GC stress mode: wrappers, `[SameObject]` objects, listeners, timers, `document`, functions of the other realm, natives that follow `this`, re-entry and the current document after a throw, hooks of platform objects, a node of another document as an argument, observers, also after a hook of another document and after a termination, engine events, a new document of a known frame); `crates/web/src/window_proxy.rs` (a proxy without a target: `SecurityError`); hostile cases `window-proxy-*` (5) | no |
| Scripts in frames      | `crates/engine/tests/frames/scripted.rs` (M9 feature 12b1, ADR 0031 section 5): every query of the cases `scripted-*` of `tools/probes/web-frames.json` (`uv run --project tools swbtools probe --json tools/probes/web-frames.json --case scripted-... > run.json`, three runs, equal apart from ports; appended to `crates/engine/tests/data/web-frames.json`), and of `geometry`, `load-order`, `self-embed`, `windowproxy`, `sandbox`, parts of `about-blank` and `limits`, against Chromium 148's values with the page's real frames; `DEPARTURES` lists each difference with its reason. The test also checks what no probe can see: the first need of a realm, other origins, the budget of realms, console messages by frame. `crates/web/tests/documents.rs` tests two documents of one runtime without a page, with and without the GC stress mode (`ScriptRuntime::expose_window_for_tests`), also retirement and the takeover of a window; `crates/js/tests/window_proxy.rs` the index keys; `crates/automation/tests/headless.rs` (`evaluate_and_console_take_a_frame_id`) `frameId` with scripts. Hostile cases `scripted-*-js-on`. Feature 12b2: `crates/engine/tests/frames/nodes.rs`, the cases `nodes-*` (every native with a node argument, what goes with a moved node, realms, scripts, styles, form controls, `Attr` arguments), `errors-*` (the window of an exception and of a rejection), `caller-*` (`postMessage`, URLs through another window, `javascript:` with a `target`) and `focus-by-script*`, against Chromium 148, with a `DEPARTURES` list. `crates/dom/src/transplant.rs` has unit tests of the move (also 200,000 levels deep); `crates/web/tests/documents.rs` moves nodes with and without the GC stress mode. Hostile cases `nodes-*-js-on` | no |
| Cross-origin objects   | `crates/engine/tests/frames/cross_origin.rs` (M9 feature 13a, ADR 0031 "Done (feature 13a)"): every query of the cases `cross-origin`, `nested-origins` and the 18 cases `xo-*` of `tools/probes/web-frames.json` against Chromium 148's values (three runs, equal apart from ports): descriptors and internal methods, the functions by realm and `this`, `postMessage`, the `Location`, navigations and who may ask, `javascript:` URLs, children through a cross-origin window, A > B > A', focus, a frame that is gone, one site across a change of target; `DEPARTURES` lists each difference with its reason; the realm past the budget, a loop of writes to a `Location`; unit tests in `crates/web/src/window_proxy.rs` and `crates/js/tests/window_proxy.rs` | no |
| Runtime per origin tests | `crates/engine/tests/frames/agents.rs` (M9 feature 13b, ADR 0031 sections 5, 6 and 11: the cases `agents-*` and `xo-top-*` of `tools/probes/web-frames.json` with Chromium's values, a log between origins in a cookie; a `frame` in a query runs there through `evaluate_in`; documents with equal keys and equal node indexes in two runtimes; which runtime holds a document; the order of tasks across runtimes; a runtime at the heap limit alone, also the top level's; the budget of runtimes; the cap on long tasks). `crates/automation/tests/frame_input.rs` runs `agents-input-click` and `xo-top-click-*`, with a cookie jar in its fetcher | no |
| Messages across runtimes | `crates/engine/tests/frames/messages.rs` (M9 feature 14a, ADR 0031 "Done (feature 14a)": the cases `msg-*` and `port-*` of `tools/probes/web-frames.json` with Chromium's values, each order case in the forms same origin, same site and cross site, and `post-message`, `message-channel`, `document-domain`, `document-domain-setter`, what the frames of `cookies-frames` report; a log between origins in a cookie, and a log in the frame read with a query's `frame`; what no probe can show: a message goes with its document, a message in hand counts as work, whose budget a message and a port count in, what a runtime that goes or stops gives back, what frees a pair across runtimes, `messageerror` for a message that does not fit); unit tests in `crates/web/src/message_port/hub.rs` (the hub, the budget, chains of a million ports in queues). Hostile cases `post-message-flood-of-the-parent-js-on`, `post-message-ping-pong-of-two-origins-js-on`, `transfer-of-10000-ports-to-another-runtime-js-on`, `port-ping-pong-across-runtimes-js-on`, `channels-with-one-end-in-another-runtime-js-on`, `ports-in-queues-in-a-long-chain-across-runtimes-js-on`, `large-message-to-a-frame-in-a-loop-js-on`, `flood-of-a-frame-that-navigates-in-a-loop-js-on`, `flood-of-a-frame-that-is-removed-js-on`, `runtime-at-the-heap-limit-with-waiting-messages-js-on` | no |
| Storage, cookie and referrer tests of frames | `crates/engine/tests/frames/storage.rs` (M9 feature 14b, ADR 0031 section 3 and "Done (feature 14b)": the cases `storage-key-*` (chains of top-level navigations: a frame of origin L under two sites and as a top level, same-site frames, A > B > A'), `storage-event-*` (the events of `setItem`, the same value, `removeItem`, `clear`, `onstorage`, the order against timers and messages, retiring and navigating documents, nested and sandboxed frames, `document.domain`, frames of other origins), `storage-retired-write`, `cookies-frames-script`, `referrer-*` (initial documents, `srcdoc`, `data:`, nested frames, the source of links, forms, `location` writes of siblings, `iframe.src`, reload, fragment, sandbox, `file:`; `referrer-policy*` only for the default policy) and `domain-about-frames` of `tools/probes/web-frames.json` with Chromium's values (three equal runs; the probe tool turns third-party storage partitioning on, which Playwright turns off; hosts `a.localhost` and `b.localhost` are other sites); what no probe can show: the budget of waiting events and its bytes and that it gives back, a removed frame's events, a frame under a `data:` page (no key), documents of one key in one runtime. `crates/net/src/cookies/tests.rs` and `crates/web/src/storage.rs` (areas per key and quota per key), `crates/engine/src/referrer.rs` (the value for each target) have unit tests. Craigslist: `craigslist_posting.rs` (the groups "favorite", "unfavorite", "favorite again" and "reload" with Chromium's records, and the states). Hostile cases `storage-events-flood-with-100-listening-frames-js-on`, `storage-value-at-the-quota-in-a-loop-with-listeners-js-on`, `storage-clear-in-a-loop-with-listeners-js-on`, `storage-total-over-30-origins-js-on`, `storage-events-for-a-frame-that-navigates-in-a-loop-js-on`, `storage-object-of-a-retired-document-js-on`, `storage-events-in-a-chain-of-nested-frames-js-on` | no |
| Pointer lock and modifier key tests | `crates/automation/tests/pointer_lock.rs` (M23 step 7a, ADR 0062: the 31 cases of `tools/probes/pointer-lock.json` and the 37 of `tools/probes/modifier-keys.json` against Chromium 148's values in `tests/data/pointer-lock.json` and `tests/data/modifier-keys.json` (`uv run --project tools swbtools probe --json --compact FILE`, three runs; `exit-then-request-same-task` is not compared: Chromium's answer changes from run to run): the promise before `pointerlockchange`, a request that needs no activation and consumes none, `WrongDocumentError`, `InUseAttributeError`, `NotSupportedError` for `unadjustedMovement`, the same element again, a request while locked on another element, an exit and the removal of the locked element, requests from the handlers, `pointerLockElement` through shadow roots, the mouse events while locked (the locked element is the target, the coordinates of the lock, `movementX` and `movementY`, no boundary events, hover unchanged), Escape as a key of the page (headless), and the events of Shift, Control, Alt and Meta alone (`key`, `code`, `location`, `keyCode`, `repeat`, flags, no `keypress`, no default action, `:focus-visible` modality, user activation); `DEPARTURES` lists five cases where swb differs, each with its reason (frames, `pointerrawupdate`, the time of the exit event). Engine tests of the host interface (`PointerLockHost::Ask` and `Refuse`, `end_pointer_lock`, the window losing the focus, a navigation, held modifiers); unit tests in `crates/engine/src/document/pointer_lock.rs` (the checks of a request, the queue bound) and `crates/engine/src/input.rs` (the keys). Hostile cases `pointer-lock-loop`, `pointer-lock-many`, `pointer-lock-remove` and `pointer-lock-motion` (`tools/swbtools/hostile_cases/pointer_lock.py`) | no |
| Frame input tests      | `crates/automation/tests/frame_input.rs` (M9 feature 11, ADR 0031 sections 4, 8 and 10: the cases `focus`, `wheel-scroll` and the 77 cases `input-*` of `tools/probes/web-frames.json` run with the input steps of the probe (`swb_automation::run_steps`) against a simulated server, and each query is compared with Chromium 148's value (`crates/engine/tests/data/web-frames.json`: `uv run --project tools swbtools probe --json tools/probes/web-frames.json --case input-... > run.json`, three runs, equal; append the cases to the data file with the same indent of 1), and since feature 12b2 the cases `activation-*`, `javascript-link-clicked-in-frame` and `window-name-target`. They cover: the events that the page's scripts see when the pointer enters, moves in, presses in and leaves a frame (also a press that starts in the parent and moves over the frame, and one that starts in the frame and leaves it), `:hover` and `:active` in both documents, the hit rules (`pointer-events: none`, `visibility: hidden`, a cover above the frame, `opacity: 0`, a rotated frame, a click on the border), the links of a frame with every `target` (`_top`, `_parent`, `_self`, a name, a fragment, from the parent by the frame's name, a form with `target`, cross-origin frames), what a frame may navigate (`input-target-*`: the sandbox tokens, nested sandboxes, the origin rule, exact names; their first query reads the locations through the engine API, the second counts the `load` events in the page's script), forms in a frame (typing, Enter, a checkbox, a select, a submit button), Tab through frames (forward, backward, nested, a frame without a focusable element, hidden frames, `tabindex`), focus after a click into a frame with `:focus` and `:focus-visible`, a focused frame that is removed, navigated or hidden, scroll keys and the wheel through nested frames, `scrolling=no`, a double click, drags and select all. Scripts of the page and of its frames run as written, also the `c:` entries. A snapshot string that the test builds from the engine API (`snapshot`) remains only for the selection (swb has no `getSelection`). `DEPARTURES` lists the queries where swb differs on purpose (the count of the session history, the position of Tab after a removed frame, `_blank` and unknown names in one tab). `crates/engine/tests/frames/input.rs` has engine tests that no probe covers: hit tests through frames (the border, `pointer-events`, covers, a transform with a rounded clip, nested frames), the cursor and the hovered link from the frame, a hover rule that repaints the frame, the press and the drag that stay in the frame, links with `target`, a fragment link, a `POST` form into a frame, a cross-origin frame that navigates the top level after a click, the wheel and scroll-key chains, no new display list for the parent after a frame scrolled, Tab, focus after navigation and removal, keys and text in a frame's fields, selection (a word, a paragraph, a drag, select all and copy of the focused document), the lazy images of a frame, and 1,000 frames over each other. `crates/automation/tests/headless.rs` (`page_frames_lists_the_frame_tree`, `methods_take_a_frame_id`) tests `page.frames` and `frameId`; `frame_input.rs` also tests the frame paths of steps and `--eval-frame` (`resolve_frame`); `crates/swb/src/main.rs` has unit tests of the order of `--eval-frame` and `--eval`; `tools/tests/test_probe.py` tests `frame` in queries and steps (also in Chromium and with `--with-swb`), `tools/tests/test_replay.py` the steps files; `crates/paint/src/display_list/tests.rs` has unit tests of `hit_test_with` for frames. Hostile cases `frames-1000-over-each-other-pointer-moves` (also with JavaScript on), `frames-nested-32-hit-through-transforms-and-clips`, `frames-1000-tab-through-focusable-elements`, `frames-1000-tab-without-focusable-elements`, `frame-target-link-clicked-in-a-loop-js-on` and `frame-self-link-clicked-300-times` | no |
| Referrer, Fetch Metadata and refresh tests | `crates/automation/tests/referrer_probe.rs` (M25 step 1, ADR 0064): every case of `tools/probes/referrer.json` (about 230: the `Referer` of every kind of request under the eight policies from `<meta name=referrer>`, the `Referrer-Policy` header of documents and style sheets, `referrerpolicy` and `rel=noreferrer`, redirects that change the policy, `fetch()` options, `Request` objects, `XMLHttpRequest`, `sendBeacon`, `EventSource`, workers and modules, frames, `srcdoc`, links, areas, forms and scripts that navigate with a click, a timer or none, `document.referrer` against the header; `Sec-Fetch-*` and `Upgrade-Insecure-Requests` of every destination and mode to the same origin, another port, another site and across redirects, with and without a user activation; the refresh by `meta` and by the header at the top level and in frames with delays 0 to 3, fragments, a base, invalid contents, inserted, changed and removed elements, loops) runs with its steps (`swb_automation::run_steps`) against a simulated probe server (`Sim`: `__log`, `OPTIONS`, delays, status and header lists, `Request::computed_headers` for the headers that the network fetcher adds) and each query is compared with Chromium 148's value (`crates/engine/tests/data/referrer.json`: `uv run --project tools swbtools probe --json tools/probes/referrer.json --case NAME ...`, three runs, equal apart from ports and the number of the case folder; the case names with `refresh-` need the files of that tool run to be recorded one case at a time, because a page that navigates while the probe tool looks at it fails the run). The cases wait in real time, so the test runs the cases of one family on threads of their own. `DEPARTURES` lists the queries where swb differs on purpose (the history of Playwright's page has one more entry; `@import` sheets are not loaded; `crossorigin` on `img`, `link` and classic scripts is not a CORS request). Unit tests: `crates/net/src/referrer.rs` (the eight policies, credentials, 4096 bytes, the list of the header), `fetch_metadata.rs` (destinations, sites, redirects), `network/tests.rs` (`the_referrer_is_sent_for_each_hop`: the wire, with a redirect that changes the policy), `crates/engine/src/referrer.rs` (`document.referrer` of frames, the `url()` scan of a sheet, the policy of elements), `crates/engine/tests/page_refresh.rs` (a page that refreshes itself or another without a delay stops at the limit of 64, in real and virtual time; the referrer of a refresh; a user navigation ends it), `document/frames.rs` (refresh contents), `tools/tests/test_probe.py` (the case server logs `Referer`, `Sec-Fetch-*` and `Upgrade-Insecure-Requests`). Hostile cases `refresh-*` (a page that refreshes itself or another without a delay by header and by `meta`, real and virtual time; `Refresh` values that a server can send; `refresh-header-values-in-frames`) and `referrer-*` (`Referrer-Policy` with 4,000 subresources; a URL of 100,000 bytes; the server mode `refresh` of `hostile.py`) | no |
| Synchronous XHR and Blob URL tests | `crates/automation/tests/blob_sync_probe.rs` (M25 step 2, ADR 0065): the cases of `tools/probes/sync-xhr.json` (events and states of a synchronous request in a window, `NetworkError` for a refused connection, a CORS failure and an `abort()` in the listener, the restrictions on `timeout` and `responseType` in both orders, timers and messages that wait for `send()`, a request that waits behind slow `fetch()` calls, redirects, `Referer` and `Sec-Fetch-*`, preflights, `data:`, `blob:` and `about:`) and `tools/probes/blob-urls.json` (images, classic scripts, modules, `import()`, style sheets and fonts of Blob URLs by type and by revoke time, the requests of a blob style sheet, sandboxed and scriptless frames, canvas taint) run against the simulated probe server of `tests/common/probe_site.rs` (shared with `referrer_probe.rs`) and each query is compared with Chromium 148's value (`crates/engine/tests/data/sync-xhr.json`, `blob-urls.json`: `uv run --project tools swbtools probe --json tools/probes/FILE.json`, three runs, equal apart from ports, case numbers and UUIDs). `DEPARTURES` lists the two queries where swb differs on purpose (style sheets are applied whatever their type; a blob image takes its content after the microtasks and shares its decoded image between elements). Unit tests: `crates/engine/src/blob_images.rs` (unused images go, detached ones are packed above the pixel budget and come back, the last used keeps its pixels, files go above their limit, a packed image waits for room in the page budget), `crates/web/src/file_api/urls.rs` (the revoked entries of a task, the bounds of their bytes and their count), `crates/net/src/builtin.rs` (a `blob:` request needs its content), `crates/engine/src/document/tests.rs` (`a_synchronous_request_*`: it does not wait behind queued calls and it ends at its limit). The Blob row of `probe_net.rs` (`blob-urls`) and the XHR case `errors` have no departure for synchronous requests and Blob images any more. Hostile cases `sync-xhr-hung-loop-js-on`, `sync-xhr-slow-server-js-on`, `blob-urls-revoked-during-loads-js-on`, `blob-urls-tiny-revoke-loop-js-on`, `blob-images-churn-js-on` | no |
| Resource Timing tests | `crates/automation/tests/resource_timing_probe.rs` (M25 step 3b, ADR 0066): the 53 cases of `tools/probes/resource-timing.json` run against the simulated probe server (`tests/common/probe_site.rs`) and each query is compared with Chromium 148's value (`crates/engine/tests/data/resource-timing.json`: `uv run --project tools swbtools probe --json tools/probes/resource-timing.json`, three runs equal apart from ports and the case number; one case for each query, so the entries of one query do not reach another). The cases: the entries of the elements of a document and of `fetch()`, `XMLHttpRequest`, `sendBeacon`, dynamic scripts, `import()` (`initiatorType`, sizes, status, `renderBlockingStatus`, which times are 0, the order of the times), which requests make an entry (failures, 404, aborts, timeouts, `data:` and `blob:`, unread bodies, redirects, `redirect: 'manual'`, `no-cors`), another origin with and without `Timing-Allow-Origin`, the attributes and `toJSON`, the buffer (250, `setResourceTimingBufferSize`, the event and its handlers), `PerformanceObserver` (`buffered`, `droppedEntriesCount`, a callback that makes requests), frames (the parent's entry only for the document of the container), workers, `Server-Timing`, the `stack` of a `DOMException` (descriptor, first line, frames, `new DOMException()`, `structuredClone`, `Error.stackTraceLimit`) and the observers of elements of a frame, a `DOMParser` document and a `template`. The queries return strings and flags, not times: `ALL` of the file makes a line for each entry with the sizes, the zeros of the times and `ok` for their order. The departures are the `DEPARTURES` of the file (the `stack` as a data property, no entry for the script of a worker in its owner's timeline, `supportedEntryTypes`, no entries of an intersection observer for a frame's element, a hidden frame, the type of a web font, no preload and no `input type=image`), each with its reason. `crates/web/tests/resource_timing.rs`: the buffer, the event, the bounds and the observer with entries that the test hands to the runtime; `crates/net/src/loader/tests.rs` and `crates/net/src/timing.rs`: the times and sizes of a completion, the TAO check, `Server-Timing`. Hostile cases: `tools/swbtools/hostile_cases/resource_timing.py`. |
| Nested activation tests | `crates/automation/tests/nested_activation.rs` (M9, the BBC side menu, ADR 0028 "Nested activation": the 548 cases of `tools/probes/web-nested-activation.json` with Chromium 148's values in `tests/data/web-nested-activation.json` (`uv run --project tools swbtools probe --json tools/probes/web-nested-activation.json > run.json`, three runs, equal; a throw-away script wrote the cases, so the JSON is the source: edit it, and measure new cases the same way with `--case` and merge them into the data file). Each case puts interactive elements in each other (a `button` in a link: with and without form owner, `type`, `disabled`, in a form, with the `form` attribute; `input` of all types; a link, a form, a `label`, a `summary`, a `details`, a `select`, a `span` with a `tabindex` in a link; a link, a `label`, a `details` in a button that acts; a link or a button in a `label` or `summary`; levels in between), clicks the inner element or the span in it (the pointer, `click()`, `dispatchEvent`) or presses Enter or Space on the focused inner or outer element, also with `preventDefault()` and `stopPropagation()` at the inner element, the outer one and the document, and with listeners that remove the button, the link or `href`; and reads one string (`R()`: the `click`, `submit`, `reset`, `change` and `toggle` events that ran, the history length, the query and fragment of the URL and the state of checkboxes and `details`; `window.name` keeps the log across a navigation). The cases `disabled-events-*` log the pointer events of a pointer on and in a disabled control. The test runs all cases with scripts (the history length is lowered by 1, because the probe's page starts from `about:blank`; `DEPARTURES` lists 8 rows with the value that swb gives and the reason; the `toggle` event of `details` is not implemented, so the test drops it) and the 94 cases that have `"markup_only": true` (plain markup, steps of clicks and keys) with JavaScript off, against the same values (the URL and the states). Unit tests in `crates/dom/src/activation.rs` (the rule with roles by tag name, a chain of 200,000 elements, and 20,000 nested labels with a count of the control searches). The BBC side menu: `bbc.rs` (`bbc_menu_sport_link_navigates`, `bbc_menu_sub_link_navigates`). Hostile case `nested-links-and-buttons-10000-levels-click-js-on` | no |
| SVG text and dashes    | M17 step 2, ADR 0050. `crates/engine/tests/svg_text_dash.rs`: every case of `tools/probes/svg-text.json` (55) and `svg-dash.json` (96) in swb with Chromium's answers from `tests/data/svg-text.json` and `svg-dash.json`; `ink` within 4 % (text) or 1.5 % (dashes) and the box of the ink within 1 px, `pixels` within a quarter of the coverage on edges and 20 at solid points, `js` and `style` rows by value (`js` rows with `getBBox` or `getBoundingClientRect` within 1.05 px, the other numbers within 0.06; `boxes` rows within 0.5 px). The departures are the `DEPARTURES` list of the file (a row of the list that is equal to Chromium's now fails the test), each with its reason (`text` API, `rotate`, `paint-order`, gradients, `direction`, per-`tspan` baselines, scaled font metrics). Unit tests: `crates/layout/src/svg/tests.rs` (text placement, `text-anchor`, `dominant-baseline`, white space, position lists, limits, `pathLength`, `vector-effect`), `crates/style/src/svg_attributes.rs` (the text attributes), `crates/text/tests/bundled.rs` (`glyph_outline`). Hostile cases `svg-text-*` in `hostile_cases/svg_text.py` | no |
| SMIL animation         | M17 step 3a, ADR 0049. `crates/engine/tests/smil.rs`: every case of `tools/probes/smil-clock.json` (44, the clock page with its fixed clock and `earth-clock.js`) and `smil.json` (311) in swb with Chromium's answers from `tests/data/smil-clock.json` and `smil.json`; the rows run in order, each `ink` and `pixels` row on a screenshot after the `js` rows before it. `js` rows by value with numbers within 0.01, also inside strings (`685.15px`, `matrix(...)`), and boxes (`lines`, `labels`, `rect=`, `bbox=`) within 1.05 px; `ink` within 1.5 % and its box within 1 px; `pixels` within 64 per channel. `smil-clock.json` must be equal but for `PIXEL_DEPARTURES` (five points on the edges of label glyphs); a `smil.json` case must be equal unless it is in `SMIL_DEPARTURES` (29 cases at step 3b, by reason: not in M17, no paint servers, CSS geometry properties, not SMIL), and a listed case that is equal fails the test (the list is out of date); the same for the 96 cases of `tools/probes/smil-3b.json` (step 3b: visibility and string switches, colors, `to` and `by` underlying values, dash lists, `points`, `d`, `additive` and `accumulate`, `set` without `to`, conditional processing, percentages) with `SMIL_3B_DEPARTURES` (5 cases). `SMIL_SHOW_DEPARTURES=1` prints the failing rows of the listed cases. The clock's answers assume the time zone `Europe/Zagreb` of the development machine. Unit tests: `crates/style/src/smil/` (clock values, intervals, repeats, freezes, the µs grid, values and transforms, timelines, precedence, frames, hostile numbers). Hostile cases `smil-*` in `hostile_cases/smil.py` | no |
| SMIL clock frames and path culling | M17 step 4, ADR 0044 section 18, ADR 0049 section 6. `crates/engine/tests/clock_frames.rs` (needs `fixtures/js/senko-clock`, which is committed): 60 frames of 17 ms of the clock page in virtual time with painted frames: each region frame equals a full render (`DamageOracle`), paths are skipped (`cull_counts`), each tick asks for a frame, a frame lays nothing out, the damage lies in the clock's box, and the console has no error. `crates/engine/tests/region_oracle.rs`, `region_raster_equals_full_raster_on_the_clock`: the region raster of random parts equals the full raster of the clock at scales 1 and 1.5 and three scroll offsets. `crates/paint/src/raster/tests/region_cull.rs` (10 cases): what a region raster skips of paths (fills, strokes, dashes, curves, the limits). | no |
| M18 exit test          | M18 step 7b, ADR 0051 section 16. `crates/engine/tests/m18_exit.rs`: a module per works item of the racing game (1 to 9) with its map (tests, probe cases, tool runs, hostile cases, departures, what no test checks) and guards (every named test exists; every case of `race-game.json` and `canvas-2d.json` has an answer and an item; the hostile canvas cases; `CANVAS_GAP_ERRORS` empty; the game's JS-off score row at 1.0; the ignored release test). The counts are in the file. Reads files only. See "Exit tests (M15 to M27)" below. `fixture_scores.rs` `the_racing_game_without_javascript_is_chromiums_screenshot` (every pixel of the JS-off page within 2 levels of Chromium's screenshot). | no |
| M19 exit test          | M19 step 6b, ADR 0052 section 7. `crates/engine/tests/m19_exit.rs`: a module per works item of the strategy game (1 to 8) with its map (tests, probe cases, tool runs, hostile cases, departures, what no test checks) and guards (every named test exists; every case of `rts-game.json`, `canvas-strokes.json`, `css-radial-gradient.json`, `css-ch-unit.json` and `rts-interface.json` has an answer and an item; the ignored test of all game cases; the subset that `just check` runs covers items 2, 4, 5 and 6; the hostile stroke cases; `rts_game.rs` counts a console error as a difference; the game's JS-off score row). The counts are in the file and in ADR 0052 section 7. Reads files only. See "Exit tests (M15 to M27)" below. `fixture_scores.rs` `the_strategy_game_without_javascript_is_close_to_chromiums_screenshot` (the pixels of the JS-off page against Chromium's screenshot). | no |
| M20 exit test          | M20 step 8b. `crates/automation/tests/m20_exit.rs`: a module per works item of the YouTube watch page (1 to 7) with its verdict, its map (tests, probe cases, tool runs, hostile cases, departures, what no test checks) and guards (every named test exists; every case of the M20 probe files has an item and its answer where a test reads it; the 26 animation behavior cases name a covering test or a backlog line; each group of the capture steps is run by a test; the M20 hostile cases; the JS-off score row at 0.995; the heap bound of 460 MiB in `youtube_watch.rs`). Reads files only, so it runs in every build and without the local fixture. See "Exit tests (M15 to M27)" below. `fixture_scores.rs` `the_youtube_watch_page_without_javascript_is_close_to_chromiums_screenshot` (the pixels of the JS-off page against Chromium's screenshot). | no |
| M21 exit test          | M21 step 2. `crates/automation/tests/m21_exit.rs`: the 4 works items of the fullscreen fix (target 14) with their verdicts in the table at the top, the map of item 2 (`TESTS`: the probe case `root-fullscreen`, the style unit test of the root, the fixture test of the player's fullscreen button) and of item 3 (`HOSTILE`), and guards (every named test and hostile case exists; `root-fullscreen` has Chromium's rows and `fullscreen_api.rs` runs it). Reads files only. See "Exit tests (M15 to M27)" below. | no |
| M22 exit test          | M22 step 7.3. `crates/automation/tests/m22_exit.rs`: the 9 works items of M22 (workers, `crypto.subtle`, streams; target 15) with their verdicts in the table at the top, a module per item with its map (tests, probe files and cases, answer files, tool runs, hostile cases, departures with their backlog lines, what no test checks) and guards (every named test and hostile case exists; every case of the M22 probe files has the count of its map, Chromium's answer where a test reads it and a test or a reason; the sizes of the tables of departures; the 67 hostile cases of the five files are exactly the named ones; the ratchet of the web platform tests is at least the numbers of 96fe4c66; the JS-off rows of `fixtures/scores.json`). Reads files only. See "Exit tests (M15 to M27)" below. | no |
| M23 exit test          | M23 step 9b. `crates/automation/tests/m23_exit.rs`: the 9 works items of M23 (WebGL2 and the voxel game "Sunvale"; target 16) with their verdicts in the table at the top, a module per item with its map (tests, probe files and cases, answer files, tool runs, hostile cases, departures with their backlog lines, what no test checks) and guards (every named test, file and hostile case exists; every case of the 8 probe files of M23 has the count of its map, Chromium's answer where a test reads it and a test or a reason; the sizes of the tables of departures; the 14 hostile cases of the two files are exactly the named ones; the Khronos score of the shader checker is at least item 4's numbers; the JS-off rows of `fixtures/scores.json`; no line of a `Cargo.toml` can turn on `webgl` in a default build). Reads files only. See "Exit tests (M15 to M27)" below. | no |
| M24 exit test          | M24 step 6d. `crates/automation/tests/m24_exit.rs`: the 9 works items of M24 (page zoom) with their verdicts in the table at the top, a module per item with its map (tests, probe files and cases, answer files, tool runs, hostile cases, departures with their backlog lines, what no test checks) and guards (every named test and file exists, also the Python tests; every case of the 4 probe files of M24 has its answer where a test reads it and a test or a reason; the sizes of the departure tables of `zoom.rs`, `zoom_scale.rs` and `zoom_loading.rs`; the backlog lines of the maps exist; `ZOOM_STEPS`, `MIN_ZOOM` and `MAX_ZOOM`; the trace `zoom-steps`; the rows of `fixtures/scores.json` that item 6 names). Reads files only. See "Exit tests (M15 to M27)" below. | no |
| M25 exit test          | M25 step 6. `crates/automation/tests/m25_exit.rs`: the 8 works items of M25 (small features from the fork) with their verdicts in the table at the top, a module per item with its map (tests, probe files and cases, answer files, tool runs, hostile cases, departures with their backlog lines, what no test checks) and guards (every named test exists, also the `family!` tests of the probe tests; every case of the 12 probe files of M25 (356) has its answer with rows, is claimed by one part of its map and has a test that names the probe and the answer file, a `family!` call whose prefix fits it, or a reason; the sizes of the departure tables of the probe tests; the backlog lines of the maps exist; the 29 hostile cases of the 6 hostile files of M25 are exactly the named ones; the five `vm_bench` rows of item 4; the rows of `fixtures/scores.json`). Reads files only. See "Exit tests (M15 to M27)" below. | no |
| M26 exit test          | M26 step 9. `crates/automation/tests/m26_exit.rs`: the 10 works items of M26 (DOM members, XML, the 2D canvas) with their verdicts in the table at the top, a module per item with its map (tests, probe files and cases, answer files, tool runs, hostile cases, departures with their backlog lines, what no test checks) and guards (every named test and file exists; every case of the 15 probe files of M26 (128) has its answer with rows (`web-xhr-send-document.json` has none: its test holds the values), is claimed by one part of its map and has a test that names the probe and the answer file, and the 10 cases of `web-xml.json` the same; the sizes of the departure tables, the tolerance files and the calls that make the departures of the probe tests; the backlog lines of the maps exist; the 57 hostile cases of the 10 hostile files of M26 are exactly the named ones; the key and line counts of three answer files; the rows of `fixtures/scores.json`). Reads files only. See "Exit tests (M15 to M27)" below. | no |
| M27 exit test          | M27 step 7. `crates/automation/tests/m27_exit.rs`: the 7 works items of M27 (sockets and editing) with their verdicts in the table at the top, a module per item with its map (tests, probe files and cases, answer files, tool runs, hostile cases, departures with their backlog lines, what no test checks) and guards (every named test and file exists; every case of the 15 probe files of M27 (1,950) has its answer with rows (a list file: one row for each case; `editing-focus.json` has none: its test holds the values), is claimed by one part of its map and has a test that names the probe and the answer file, and no other socket or editing probe file exists; the sizes of the `DEPARTURES` tables of the three socket probe tests and of the four JSON departure files of the editing tests; the backlog lines of the maps exist; the 34 hostile cases of the 5 hostile files of M27 are exactly the named ones; the rows of `fixtures/scores.json`). Reads files only. See "Exit tests (M15 to M27)" below. | no |
| Canvas 2D tests        | M18, ADR 0051. `crates/engine/tests/canvas_2d.rs`: the 108 cases of `tools/probes/canvas-2d.json` against Chromium's answers (below, "The test of the Canvas 2D cases"); `canvas_taint.rs` (the origin-clean flag of `drawImage` by response, redirects and opaque origins); `canvas_text.rs` (missing font files, `document.fonts`, text that starts a face load, `toDataURL`, `stroke`); unit tests in `crates/canvas` | no |
| Canvas 2D text and paths | M26 step 7, ADR 0071. `crates/engine/tests/canvas_text_paths.rs`: every key of the 26 cases of `tools/probes/canvas-2d-text-paths.json` (`TextMetrics` for 10 fonts and 6 baselines and 155 strings, the text styles and their state, `strokeText`, `roundRect`, `Path2D` (SVG data, `addPath`, the forms of `fill`, `stroke`, `clip`, `isPointInPath`), `isPointInStroke`, patterns and their taint) against Chromium's answers in `tests/data/canvas-2d-text-paths.json` (680 keys, three equal runs); the pixel lists of a key may differ by the bound in `tests/data/canvas-2d-text-paths-tolerances.tsv` (as the strokes test; `SWB_TP_REPORT=<file>` writes the measurement, keep the lines with four fields whose third is not `other`), numbers by the tolerances and other departures with their reasons in `tests/canvas_text_paths/tables.rs`; `SWB_TP_DUMP=<file>` writes swb's results. A case with `resources` (`pattern-cross-origin-taint`) runs against a fake server, with a PNG for the SVG of the probe. Unit tests in `crates/canvas/src/text/tests.rs`, `measure.rs`, `path2d.rs`, `pattern.rs`, `paths/tests.rs` and `crates/engine/src/document/canvas_hooks.rs`. Hostile cases `canvas-paths-*` (7, `hostile_cases/canvas_paths.py`) | no |
| Canvas 2D effects and exports | M26 step 8a, ADR 0071 sections 5 to 7. `crates/engine/tests/canvas_effects.rs`: every key of the 11 cases of `tools/probes/canvas-2d-effects.json` (the shadow and `filter` members and their state, shadows of fills, paths, strokes, text, images, under transforms, clips, global alpha and 21 composite operations, the blur from 0 to 100, every CSS filter function and chains, `em` and `rem`, `url()`, `toBlob` and `toDataURL` in every type with decoded pixels, the quality, the order of the callback, the tainted canvas) against Chromium 148's answers in `tests/data/canvas-2d-effects.json` (three equal runs); the pixel lists of a key may differ by the bound in `tests/data/canvas-2d-effects-tolerances.tsv` (as the text and paths test; `SWB_FX_REPORT=<file>` writes the measurement, keep the lines with four fields whose third is not `other`), numbers and departures with their reasons in `tests/canvas_effects/tables.rs`; `SWB_FX_DUMP=<file>` writes swb's results. The case `fx-blob-taint` runs against a fake server (its SVG images taint as in Chromium since M26 step 8b). Three more tests in the file check what the probe cannot read (the canvas is tainted in Chromium): the color of `drop-shadow()` with `currentcolor`, `em` and `rem`, a detached canvas. Unit tests in `crates/canvas/src/layer/tests.rs` (windowed layers equal whole layers, the kernel, the work of 2,000 shadows), `crates/paint/src/canvas_export.rs` and `crates/style/src/cssom/canvas_filter.rs`. Hostile cases `canvas-effects-*` (5, `hostile_cases/canvas_effects.py`) | no |
| Canvas 2D bitmaps | M26 step 8b, ADR 0071 sections 8 to 10. `crates/engine/tests/canvas_bitmaps.rs`: every key of the 16 cases of `tools/probes/canvas-2d-bitmaps.json` (`bm-interface`, `bm-sources`, `bm-crops`, `bm-options`, `bm-exif`, `bm-close`, `bm-taint`: `createImageBitmap` of every source with crops (negative, out of bounds, wrapped numbers), the resize and flip options, the Exif orientation of eight JPEGs, errors and messages, `close()`, patterns and taint; `oc-window`, `oc-blob`, `oc-worker`: `OffscreenCanvas` in a window and in a dedicated worker with draws, shadows, filters, text, `transferToImageBitmap`, `convertToBlob` and its order; `svg-draw`, `svg-image-props`, `svg-bitmap`, `svg-bitmap-size` (the size of the bitmap of a whole SVG image, 0.4 to 100000 px), `svg-sources`, `svg-taint`: SVG images of 11 shapes with 3, 5 and 9 argument draws, scaled and rotated contexts, patterns, bitmaps, `data:` and `blob:` URLs and taint) against Chromium 148's answers in `tests/data/canvas-2d-bitmaps.json` (three equal runs); a pixel list may differ by the bound of its key and other parts by a listed departure, with their reasons in `tests/canvas_bitmaps/tables.rs` (a departure that is equal now and a bound that is too wide fail the test); the cases with `resources` run against a fake server at `http://a.test` (`$OTHER` is `http://b.test`; a resource can have `status`, `headers` and a redirect); `SWB_BM_REPORT=<file>` writes every difference, `SWB_BM_DUMP=<file>` swb's results. Unit tests in `crates/canvas/src/tests.rs` (`take_bitmap`, the limits), `crates/layout/src/replaced.rs` (the concrete size), `crates/web/src/canvas_bitmap.rs` (the size of a resize) and `canvas_hooks.rs` (the decoder of blobs). The tests of earlier steps changed with it: `osm_gaps.rs` (the case `offscreen-canvas-and-image-bitmap` equals Chromium's), `worker_global.rs` and `workers.rs` (the lists of missing names). Unit tests of the shared worker cap in `crates/canvas/src/document.rs` and `crates/engine/tests/workers/limits.rs` (`the_workers_share_one_canvas_budget`). Hostile cases `canvas-bitmaps-*` (7, `hostile_cases/canvas_bitmaps.py`) | no |
| Canvas 2D strokes      | M19 steps 2 and 2b, ADR 0052. `crates/engine/tests/canvas_strokes.rs`: every key of the 30 cases of `tools/probes/canvas-strokes.json` against Chromium's answers in `tests/data/canvas-strokes.json`; a key's pixel lists may differ by its measured bound in `tests/data/canvas-strokes-tolerances.tsv` (the largest channel difference and the number of pixels that differ; `SWB_STROKE_REPORT=<file>` writes the measurement: keep the lines with four fields whose third is not `other`, `awk -F'\t' 'NF==4 && $3!="other"'`), the reason of each key (by pattern, else by case) and the other departures in `tests/canvas_strokes/tables.rs`; `SWB_STROKE_DUMP=<file>` writes swb's results. `tools/probes/canvas-stroke-geometry.json` (2 cases: where `isPointInStroke` finds the end of a dash on circles and ellipses, and the edges of stroked circles; answers in `tests/data/canvas-stroke-geometry.json`, three equal runs) holds the measurements of ADR 0052's curve rules; no test reads it. Unit tests in `crates/canvas/src/stroke/tests.rs`, `hairline.rs`, `path.rs`. Hostile cases `canvas-stroke-*` (7) | no |
| Racing game tests      | M18 steps 5 and 6, ADR 0051 sections 14 and 15. `crates/automation/tests/race_game.rs`: the 54 cases of `tools/probes/race-game.json` (about 6 minutes; two slow cases in an ignored release test; `SWB_RACE_CASES=a,b`, `SWB_RACE_REPORT=1`); `crates/engine/tests/race_frames.rs` (frames, damage, held keys, nearest-sampling scale; 5 tests, about 30 s); `damage_oracle.rs` `a_canvas_that_changes`; `fixture_scores.rs` (the JavaScript-off game page); `crates/automation/tests/real_input.rs` (the `keydown` and `keyup` steps hold a key until `keyup`) | no |
| Strategy game tests    | M19 step 4a, ADR 0028 section 7 (virtual time inside a task). `crates/automation/tests/rts_game.rs`: the 35 cases of `tools/probes/rts-game.json` against Chromium's answers: the game's state exact in all 223 snapshots, canvas hashes, grids and block means and `pixels` rows within the `DEPARTURES` rules (`just check` runs ten cases in about a minute; all 35 take about 3 minutes in the ignored test; `SWB_RTS_CASES=a,b`, `SWB_RTS_REPORT=1`, `SWB_RTS_WORKERS=n`); `crates/automation/tests/focus_fixup.rs`: the cases of `tools/probes/focus-fixup.json` (the focus fixup rule) and `function-keys.json` (F1 to F12, Pause and the lock keys) and 100,000 focus changes; unit tests in `crates/engine/src/input.rs` (the key table) and `crates/web/src/clock.rs` (the work of the scripts moves the virtual time); hostile cases `virtual-time-*` and `focus-fixup-100000-changes`. See "The strategy game test, the focus fixup and the function keys (M19 step 4a)" | no |
| Voxel game probe       | M23 step 1a (no test yet): `tools/probes/voxel-game.json` (11 cases) and `voxel-init.js` with Chromium's answers in `crates/engine/tests/data/voxel-game.json` (67 snapshots: views, calls per frame, the game's state; "Probe the voxel game" below) | yes, to regenerate |
| Inline SVG tests       | `crates/engine/tests/inline_svg.rs` (sizes, the box dump of the `<svg>` and its descendants, painting at other scales, page styles, `<style>` in the SVG, the content-box clip, the baseline, links, `clipPath`, `use`, `shape-rendering`, hit testing of shapes); `tests/layout/inline-svg-boxes.html` (the boxes of `g`, shapes and `use` against Chromium) | no |
| Scrolling tests        | `crates/engine/tests/scrolling.rs` (scroll containers: wheel, keys, scroll into view, paint, hit testing) | no |
| Positioning tests      | `crates/engine/tests/positioning.rs` (fixed and sticky boxes while scrolling, clips, z-index order, transforms, `clip`; hit testing and pixels) | no |
| Media tests            | `crates/engine/tests/media.rs` (video posters and their requests, `object-fit`, controls and the default poster in pixels, hit testing) | no |
| Media decoding tests   | M14 feature 3, ADR 0047; they need FFmpeg and run only with the feature (`just test-media`, `just media-asan`; see "Media builds" below). `crates/media/tests/files.rs`: every file of `fixtures/media/` opens and decodes to its end or fails with its error kind (`NotMedia`, `Unsupported`, a decode error; a table that must list every file), the metadata of the 25 rows of `format-metadata-table` (`tools/probes/media-states.json`, Chromium's values in `tests/data/format-metadata.json`, three equal runs) through the timeline rules per container (`timeline()`, M14 feature 5; no departures), the codec information; `frames.rs`: 1,625 points of 56 frames of 24 cases of `tools/probes/media-frames.json` (Chromium's pixels in `tests/data/media-frames.json`, `probe --json` of the `frames-times-*` and `frames-color-*` cases at scale 1, among them 14 untagged sizes (M14 feature 7a) and the two `frames-color-odd-columns-*` cases (854 x 480 and 322 x 242 with smooth gradients; their points include the last 8 and 9 columns, which swscale's own tail got wrong by up to 84 levels; fix round 2 of 7a); three equal runs, a fourth equal too, the first run differed in one case) within 3 levels, opaque frames, seeks to an exact frame (also inside a frame, back, past the end, with a start time, and in the 1280 x 720 file that decodes with frame threads), the color rule, `the_untagged_files_follow_the_height_rule`, and `the_wikimedia_file_converts_by_its_container_tag` (reads the local `fixtures/js/media/wikimedia-web-browser-demo.webm` and skips with a message when it is absent; Chromium's pixels in `tests/data/media-frames-real.json`, case `real-frames-color-wikimedia-vp8` of `media-real-files.json`, three equal runs); `audio.rs`: the sines (440 Hz left, 660 Hz right, by zero crossings and RMS) of ten formats, the first sample at a seek target within one sample and the samples after a seek against the same span decoded in order (0.007 tolerance: a shift of one sample fails; WebM may differ by 0.5 ms, its time resolution), the container order; `sources.rs`: short reads and `Interrupted`, a source that fails during the open and while decoding (`Source`, code 2), a read error that the open survives (not reported again),  a source that panics, a source without seeking, the size limits (`webm-vp9-16400x16.webm`, `webm-vp9-8192x4416.webm`), 17 streams (`mka-pcm-17-streams.mka`: the demuxer keeps 16). `crates/media-ffi/tests/license.rs` (the five license strings, the configure line against `tools/ffmpeg/configure.txt`, the version), `boundary.rs` (`max_pixels`, `max_streams`, bad stream indices and buffer sizes, the refusal of a second resource (`EPERM` from swb's `io_open`), a scaler reused for other sizes, matrices and ranges, frames and packets that outlive their decoder on another thread, `the_conversion_stays_in_its_buffer`: 12 files converted into an exact-size destination followed by 256 sentinel bytes, among them odd sizes in one or both directions and 854 x 480 and 322 x 242 in 4:2:0, 4:2:2, 4:4:4 and 10-bit 4:2:0; it fails when swscale writes straight into the caller's buffer for a width that is not a multiple of 64, ADR 0047 section 4); the unit test `lint_tables_follow_the_workspace` of `media-ffi` runs in every build | no |
| Media pipeline tests   | M14 feature 5, ADR 0047 sections 6 and 7; with the feature `ffmpeg` (`just test-media`, also under `just media-asan`). `crates/media/tests/pipeline.rs`: the test media of each format play in virtual time (the driver `tests/common/driver.rs` jumps to `next_due()` only when `has_pending_work()` is false and fails when it spins) with the frames and samples of the in-order decode of `MediaFile`, `timeupdate` every 250 ms of media time, the end at the duration; seeks (inside a frame, back, past the end, several in a row, before the metadata, with a start time, a stream that cannot seek); equal results on every run with four pipelines at once and a busy thread per core; hostile files; the not-painted mode; pixmap reuse; tracks far apart in the file (virtual and real time, small and default packet bound); a video-only file past its packet bound; many seeks while the threads work; taking the first frame and ending a seek wake a video thread that waits on a full frame queue. `pipeline_threads.rs`: underrun and resume with a source that stalls, close while a thread blocks in the source, 1,000 pipelines through 16 places (at most 2 threads per place), suspend and reopen, no thread wake-ups while paused or ended; a source that stalls forever (the 10 s no-progress limit, shortened by `PipelineOptions::stall_limit`, in virtual and real time); detached threads and their bound of 16; a seek that drops the frame that waits for room; an external consumer of the sample ring (also one that reads between `update` and `has_pending_work`); a pipeline stalled on its owner survives an owner that does not look for three limits; the limit counts from when the owner needs data; a seek after the end is pending work. Unit tests in `pipeline/shared.rs`: every removal from the queues wakes the waiting thread; the watchdog wakes threads that missed a wake-up and fails the run when the state stays. The tests wait at most 10 s for the threads and pass with two busy loops per core. `tests/net.rs`: play, seek, suspend and reopen over the local server. `tests/pipeline.rs` also: a paused and an ended video that becomes painted again gets the pixels of its frame and keeps its state (`set_painted`, M14 feature 7a). Unit tests in `ring.rs`, `clock.rs`, `origin.rs`, `pipeline/`. `tests/frame_budget.rs` (M14 feature 10a): the budget bounds the decoded frames of all pipelines, a suspended waiter leaves the queue, a waiter is not failed by the no-progress limit, growing frames, 1080p keeps its queue. `tests/pipeline_bench.rs` (ignored; release; needs `fixtures/js/media/`): `cargo test --release -p swb-media --features ffmpeg --test pipeline_bench -- --ignored --nocapture --test-threads 1` prints the decode and convert throughput, the frames dropped in 5 s of real time and the CPU time while paused | no |
| Media byte source tests | M14 feature 4, ADR 0047 section 5. 47 tests in `crates/net/src/media/` (`tests.rs`, `pool.rs`, `cache.rs`; in every build; against the local HTTP server of `crates/net/src/test_server.rs` on 127.0.0.1, feature `test-server`, and the replay): ranges and chunked reads, seeks inside and outside the cache, cancel from another thread while a read blocks, `resume` after a cancel while the resource opens, the per-resource limit and the page budget (the 161 MB real file through the server and the replay when `fixtures/js/media/` is present: peak 64 MiB), the budget given back at once when the last owner drops while a job waits in the network, the 2 MiB floor past the page budget, the bytes given back by a stale job, a retry and a failed stream, a server without `Range` (a stream that cannot seek; it reads on after a pause longer than the request time limit), 404, 500 and 416, servers that lie (`test_server::Lie`: a `Content-Range` that starts at another byte, a total that changes, a 200 to a later range), redirects (later ranges go to the final URL), an early close (reopen at the incomplete block), a stalled server, an endless body (memory bounded), CORS, `file:`, `data:`, the pool (also a `release` after the job ended); `crates/net/src/range.rs` (`Range` and `Content-Range`); replay of `Range` (206 and 416 without the stored length and range headers). `crates/media/tests/net.rs` (features `ffmpeg` and `net`, so with `just test-media`): the demuxer opens, seeks and decodes over the server as from the file, a stream without `Range` cannot seek, cancel ends a stalled demuxer, the 4K file opens and seeks. `tools/tests/test_media_fixture.py` (`swbtools media-fixture`). `just media-asan` does not run `tests/net.rs`: its build has no `net` (with `swb-net` linked, the sanitizer runtime fails at start because of the link order) | no |
| Media element tests    | M14 features 6a and 6b, ADR 0047 section 10; in virtual time against a simulated case server (`crates/engine/tests/common/media_site.rs`, which serves the probe cases' pages and files with `Range` answers). With the feature (`just test-media`): `media_states.rs` (64 of the 65 cases of `tools/probes/media-states.json` with JavaScript on; Chromium's answers in `tests/data/media-states.json`; the skipped case and `DEPARTURES` are listed in the file), `media_fetch.rs` (the 45 cases of `media-fetch.json`: the requests and the states 1.2 s after the load, and the seek of the two `ignore-range` cases), `media_playback.rs` (the 30 cases of `tools/probes/media-playback.json` and the 13 of `media-playback-2.json`: play after a seek to the end, removal and `play()` again, `autoplay` cancelled by `pause()`, `pause()` during a seek, the late failures `late-failure-damage-30`/`-60`/`-80`/`-90`, and `play()` before a failed source `play-pending-src-*`; answers in `tests/data/media-playback*.json`), `media_autoplay.rs` (the 27 cases of `media-autoplay.json` with their `click`, `hover`, `key`, `wait` and `eval` steps), `media_api_edges.rs` (the case `api-edges` of `media-api-edges.json`: 99 rows of the setters of `currentTime`, `volume` and the rates, the rate range and its messages, `ratechange`, `played` without a source). The probe comparison (`tests/common/media_probe.rs`) allows 0.26 s on times only (`TIME_KEYS`); states, `volume`, counts, rates and messages are equal. `media_playback_api.rs` (JavaScript off, removal and re-insertion, late failures that follow the damage and are equal on every run under load, a failure during the start seek of a `#t=` fragment on 32 pages under load, `loop`, floods, 1,000 playing videos through 16 places, nine media in a row, 36 pages under load), `media_can_play_type.rs` (149 types of `media-can-play-type.json` and the interfaces; departures: HLS and AV1 answer `""`), `media_element.rs` (JavaScript off; `load()` and `preload`; a `source` inserted while the element waits; the selection pointer when sources come and go; the 15 s suspend; an element removed during the load goes on and reaches its states; 1,000 `<video preload=metadata>` through 16 places; the handover of places with a delay of 300 ms each (`Page::isolate_media(delay)`); a slow link (`MediaSite::slow`) in virtual time (the same events as a fast one) and in real time (`loadedmetadata` before the network settles); the `preload` default against `tests/data/media-preload-default.json` (three cases of `tools/probes/media-real-files.json`: `swbtools probe --json tools/probes/media-real-files.json --case real-preload-default-mux-highest-mp4 --case real-preload-metadata-mux-highest-mp4 --case real-preload-auto-mux-highest-mp4`; needs the local 4K file); the hostile files of `fixtures/media/`; the same events on every run with 36 pages at once and a busy thread per core). Test pages have their own 16 places: the helpers of `tests/common` call `Page::isolate_media`. In every build: `media_off.rs` (`Page::set_media(false)` loads nothing and fires no event, and `play()` does not start a load; the M13 tests of videojs.org use it); `evaluation_activation.rs` (every evaluation gives a user activation, and `Page::set_evaluation_activation(false)` gives none); `crates/automation/tests/focus_activation.rs` (the `focus` step gives none, `eval` gives it); `crates/automation/tests/videojs.rs` `without_media_source_the_player_fails_and_shows_its_error_dialog` (videojs.org with media on and an init script that deletes `MediaSource`: the events, code 4 and the player's error dialog against `data/videojs-no-mse-chromium.json`, three equal runs of `swbtools replay videojs --steps STEPS --record "$(cat data/videojs-no-mse-record.txt)" --init-script data/videojs-no-mse-init.js` with STEPS `[{"name":"first view","steps":[{"wait":3000}]}]`). Hostile cases `media-many-skipped-sources`, `media-load-flood`, `media-16000-videos`, `media-play-pause-flood`, `media-many-play-promises`, `media-seek-and-audio-flood` (`tools/swbtools/hostile_cases/media.py`, default build). Without the feature (`just test`): `media_without_feature.rs` (`loadstart`, then `error` with code 4 and no request, with JavaScript on and off; `<source type>` children skipped with `error`; `play()` rejects with `NotSupportedError`). Unit tests: `swb-media` `can_play.rs`, `tests/pipeline.rs` (`has_enough_data`, `has_unread_reports`, `a_decode_failure_has_the_same_place_on_every_run`, the end of a cut file at its duration), `src/pipeline/mod.rs` `the_end_owns_the_last_timeupdate`, `tests/net.rs` (a 200 that claims ranges seeks); `swb-net` `media/tests.rs` (the same at the byte source, the owner's notify, `idle`). Regenerating the data: `uv run --project tools swbtools probe --json tools/probes/media-states.json > crates/engine/tests/data/media-states.json` (three equal runs; `sel-first-404-then-ok` and `fetch-ignore-range-accept-ranges-long` vary in Chromium), the same for `media-fetch.json`, `media-can-play-type.json`, `media-playback.json`, `media-playback-2.json`, `media-autoplay.json` and `media-api-edges.json` (three runs each; they differ only in a `*` of merged `timeupdate` events, a `ct` within 0.04 s, `errAt` of `late-failure-damage-60` by 0.01 s, and `attr-autoplay-muted-then-unmuted-by-script`, which Chromium pauses in two of three runs: swb follows the paused case). A probe's evaluations give a user activation, and so do swb's; the media tests give it after the load, as the probe's wait for the fonts does. Chromium's late-failure rows for the 10 s file (5.64 s at 60 %, 6.64 s at 70 %) are not in a probe file: the damaged copy is 300 KB; make it with `damage()` of `tools/media/generate.py` and run the case of `late-failure-damage-*` on it | no |
| Media paint tests      | M14 feature 7a, ADR 0047 section 9; with the feature `media` (`just test-media`). `crates/engine/tests/media_frames.rs`: the `pixels`, `js` and `boxes` rows of `tools/probes/media-frames.json` (42 cases: placement with `object-fit`, `object-position`, padding and border, rounded clips, `clip-path`, transforms, scales, opacity, a filter, overlap, the first frame and the end, natural sizes of posters and of 2:1 and 1:2 sample aspect ratios, the controls' letterbox, `display: none`, dense rows of 560 points for a 320 x 240 and a 321 x 241 video) and of `media-poster.json` (24 cases), in the engine in virtual time against the simulated case server; Chromium's data in `tests/data/media-frames.json`, `media-poster.json` and `media-poster-variants.json` (two cases whose rows vary between Chromium's runs; a row passes when swb equals one recorded run); 3 levels on every point except the 2 points of `DEPARTURES`. `media_video_paint.rs`: a new frame damages only the video and keeps the layout, the screenshot at the media time of the page clock, equal screenshots of 8 pages under load, a hidden video converts no frame and shows its frame when it gets a box, the default poster, the poster until `play()` and until the first frame after it (a slow link, real time), a render in real time, a screenshot that runs no page task and ends in bounded time. Unit tests in `engine/src/resources.rs` (the images of a video). Regenerating the data: `uv run --project tools swbtools probe --json tools/probes/media-frames.json` (and `media-poster.json`) three times; the media crate's file holds the `frames-times-*` and `frames-color-*` cases, the engine's the others. Hostile cases `media-100-autoplay-videos`, `media-huge-object-fit-none-box` and `media-reload-loop-screenshot` decode only in a media build (`just build-media`, then `swbtools hostile --swb target/release/swb NAME...`). M14 feature 7b (the GUI frame loop): `media_frame_loop.rs` (13 tests in real time with `Page::set_paints_frames(true)`, the GUI's loop without a window: frames at their times, the frame decision without a poll, no wake-up while paused or ended, no spin for a stalled video, the painted rules of the viewport with its margin, `visibility`, `content-visibility`, a frame document and the hidden window, the scroll-in bound, the wrap of a loop, the wake-ups of a video below the viewport (batches, no drops), and `renders_without_a_change_walk_no_fragment_tree` with the counter `Page::media_window_walks`); `frame_oracle.rs` `a_playing_video_asks_for_frames_when_its_pixels_change`; `crates/media/tests/pipeline.rs` `frame_due_*`, `a_seek_while_playing_*`, `a_playing_pipeline_with_a_queued_frame_is_not_notified_at_each_frame`, `a_seek_while_playing_ends_for_an_owner_that_waits_for_the_notify` and `a_video_that_is_not_painted_wakes_its_owner_in_batches`; unit tests in `crates/swb/src/gui/mod.rs` (the hidden window, the wake-up floor) and `framelog.rs` (the `media` line); the Chromium row `tools/probes/media-frame-loop.json` (a muted `autoplay` video scrolled out and back); the hostile case `media-1000-playing-videos-frame-loop` (`swb --headless --js --frame-loop-ms 6000`: the pump, the frame decision, the damage render and a scroll every 100 ms in real time with painted frames; it prints `frame loop ok` when no decision takes 50 ms) | no |
| Media controls tests   | M14 feature 9, ADR 0047 "Implementation notes (M14 feature 9)"; with the feature `media` (`just test-media`). `crates/engine/tests/media_controls.rs`: the 29 recorded cases of `tools/probes/media-controls-input.json` (clicks, drags, mute, the volume slider and its unmute of a muted element, replay after the end, `preventDefault`, a capturing `stopPropagation`, audio, an error, `preload=none`, the menu, the focus and its events after a press on each control) against Chromium's `js` rows in `tests/data/media-controls-input.json` (the numbers in the log strings may differ by 0.26), and the 22 pictures of `tools/probes/media-controls-states.json` pixel by pixel (12 levels outside the listed departure rectangles; inside them a cap of pixels beyond 12 levels per rectangle and state, `PIXEL_CAPS`, printed with `SWB_PRINT_CAPS=1`) against the screenshots in `tests/data/media-controls/`; `media_controls_timers.rs`: the auto-hide (2.5 s, fade 0.7 s), the leave of the video and of the window, paused and ended controls, no layout, no wake-up when nothing changes, drags outside the video and with 10,000 moves, an element that goes or a source that changes during a drag, an error, no metadata, a stream that cannot seek, JavaScript off (the actions, the focus, the slider's unmute), a canceled click, no pointer event for a press on a control, the loading arc in the frame loop, and the real-time loop (the time text without a layout; a playing audio repaints its time and timeline; hidden controls cost no extra render); unit tests in `layout/src/media.rs` (Chromium's time strings, the mappings, the hit test, the 32 px audio hit boxes) and `engine/src/media/controls/` (fade, timers, keys, `Infinity` and `NaN`). Hostile cases `media-controls-click-flood` and `media-1000-videos-with-controls-under-a-moving-pointer` (media build) | no |
| Audio output tests     | M14 feature 8, ADR 0047 section 8; without PipeWire (the fake device of `swb_media::output::fake`). `crates/media/src/output/` (the mixer, the states and timers with an injected clock, the audio clock, the fallback); `crates/media/tests/mix_realtime.rs` (a counting global allocator with a count per thread, so tests that run in parallel do not see each other's calls: 0 allocator calls on the callback thread); `crates/media/tests/output_pipeline.rs` (a pipeline on the fake device: the media time follows the pulled frames, a busy page thread, an underrun, the end of the audio; a looping file of each audio format decodes as many samples in its second round as in its first; a seek to 0.1 s of an MP3 lands at 0.1 s); `crates/engine/tests/media_audio_output.rs` (a thread pulls the fake device in real time: the element's clock is the device, `currentTime` stands still while the device does not pull and follows the frames at half speed, the first sound after a pause and a resume at the lead's frame on a device with a delay and on one that reports 0, join and leave, gain, errors, retry, 32 mixed of 42, slots freed, a failed output or a full table not asked at every poll); `crates/swb/src/main.rs` (headless mode and the automation server never turn the output on); `tools/tests/test_pw_private.py`. Hostile cases `media-100-playing-audio-elements`, `media-play-pause-volume-toggle-loop`: both run headless, so they never reach the mixer (its churn is in `media_audio_output.rs`). The test of the C boundary against a PipeWire daemon (`crates/media-ffi/tests/pipewire.rs`) is `#[ignore]` and runs by hand with `swbtools pw-private` (see "Audio output (PipeWire)") | no (`just test-media`) |
| Responsive image tests | `crates/engine/tests/responsive_images.rs` (`srcset`, `sizes` and `<picture>` at other scales and viewports, selection again after a viewport or scale change, `object-fit` with density; by the color of the drawn image) | no |
| AVIF image tests       | M20 step 4a, ADR 0055. `crates/paint/tests/avif.rs`: the 47 files of `crates/paint/tests/data/avif/` (and 4 grid tiles) against Chromium's pixels (`avif-chromium.json`), the size limits, truncated and damaged files; unit tests in `crates/paint/src/avif/`; probes `tools/probes/avif-images.json` and `avif-selection.json`; hostile cases `avif-*` (11). See "AVIF images (M20 step 4a)" | no |
| Animated image tests   | M20 step 4b, ADR 0056. `crates/paint/tests/animated.rs` (94 GIF, WebP and APNG files of `tests/data/animated/` against Chromium's colors at the middle of each frame, `animated-chromium.json`; the YouTube preview against `animated-youtube-chromium.json`), unit tests in `crates/paint/src/image_animation/`, `crates/engine/tests/animated_images.rs` (the frame of the time in virtual time, the frame requests of a GUI page), probes `tools/probes/animated-*.json` (the new query `watch`), hostile cases `animated-*` (15). See "Animated images (M20 step 4b)" | no |
| Lazy compile unit tests | M20 step 3b, ADR 0054. `crates/js/src/compiler/lazy_tests.rs`: a script compiled with stubs, whose stubs all compile as their first calls would, gives the same code as the compile at once (`lazy_check.rs` fingerprints; scripts and modules); the plan keeps the functions that ADR 0054 section 1 names; a body that does not fit its stub is an internal error; a stub is smaller than its code | no |
| Lazy function tests    | M20 step 3b, ADR 0054. `crates/js/tests/lazy_functions.rs`: each case runs with stubs and compiled at once, each with and without the GC stress mode; the four outputs are equal (results, errors, positions, stack traces, `toString`): functions that run later from other closures and after a collection, generators, async functions and classes, modules, a first call deep in native re-entry (a departure of ADR 0054 section 5). `swb-js bench-compile --check-lazy DIR` (tool) compiles every stub of each script of DIR and compares its code with the eager compile (211,780 stubs of the JS fixtures); test262 runs with the stubs and with `--eager` | no |
| `[[IsHTMLDDA]]` tests  | M20 step 6c, ADR 0028 "`document.all` notes". `crates/js/tests/html_dda.rs`: a host object with the slot (a plain one and one with an own-property hook) in a function that ran hot with plain objects: `typeof`, `ToBoolean` and `==` see `undefined` (`===` and `??` do not see the slot), the call, the built-ins that test callability, and the dynamic scope (`with`); a plain object is unchanged once the slot exists; with and without the GC stress mode. The web side is `crates/web/tests/document_all.rs` | no |
| DOM member tests       | `crates/engine/tests/dom_members.rs` (ADR 0173): pages of `dom_members/` that write one line per case, compared with the text of Chromium 159 stored next to them; `DEPARTURES` lists the lines where swb differs on purpose. `crates/engine/tests/font_faces.rs`: fonts of scripts (`new FontFace()`, `FontFaceSet` and its events). |
| Web font tests         | `crates/text/tests/web_fonts.rs` (the face set, loading requests, composite fonts, matching, variation axes, synthesis); `crates/engine/tests/web_fonts.rs` (loading in a page: each URL once, `src` fallback, URLs relative to the style sheet, one face set per document) | no |
| Auto-size tests        | `crates/engine/tests/auto_sizes.rs` (`sizes="auto"`: selection after layout by the box width, `100vw` for eager images, the user-agent `contain: size` rule, selection again after a viewport or scale change; a recording fetcher) | no |
| Lazy loading tests     | `crates/automation/tests/lazy_loading.rs` (M9 feature 4, ADR 0032: every case of `tools/probes/web-lazy-loading.json` (44 cases) with Chromium's values in `lazy_loading/cases.rs`; regenerate the file after a change of the probe file: run `uv run --project tools swbtools probe --json tools/probes/web-lazy-loading.json > chromium.json` three times, check that the outputs are equal, then `uv run --project tools swbtools lazy-cases chromium.json` and `just fmt` (`tools/swbtools/lazy_cases.py`, tested by `tools/tests/test_lazy_cases.py`); run against a simulated probe server: the distances 3000 px above and below and 1500 px left and right, boxes and containers (`display: none`, clipping, scrollers, `details`), scrolling by script, wheel and keyboard, `src` and `loading` changes before and after the load, `img.loading`, `complete` and `currentSrc` of an image that has not started, the window `load` event, the order of an image's `load` and an `IntersectionObserver`, `sizes="auto"`, `<picture>`, and a document without scripting; `DEPARTURES` lists the six queries where swb differs, with reasons; unit tests in `crates/engine/src/document/tests.rs` (`lazy_check_*`) cover when the check lays out); `ars_technica_lazy_images_load_as_in_chromium` in `crates/automation/tests/ars_technica.rs` (local fixture: the 20 photos at the load and the 37 after the wheel to the end and back, from `data/ars-technica-lazy-chromium.json`) | no |
| Module script tests    | `crates/engine/tests/probe_net.rs`, `module_probe_cases_match_chromium` (M9 feature 7, ADR 0028 section 8: every query of `tools/probes/web-module-scripts.json` (46 cases, 53 queries: the order against classic, `defer`, `async` and inserted scripts, `DOMContentLoaded` and `load`; `this`, strict mode and local declarations; the module map; nomodule; the fetch with `crossorigin`, CORS and the MIME types; the decoding; the `load` and `error` events; the errors and positions; the forms that need other modules) with Chromium's values in `tests/probe_net/modules.rs` (generated: run `uv run --project tools swbtools probe --json tools/probes/web-module-scripts.json > chromium.json` three times, check that the outputs are equal, then `uv run --project tools swbtools module-cases chromium.json` and `just fmt`; `tools/swbtools/module_cases.py`, tested by `tools/tests/test_module_cases.py`); `MODULE_DEPARTURES` lists the 6 queries where swb differs, with reasons (the `Origin` header of a same-origin request, the cookies of the simulated server; since M10 3b-1 the module graphs, `import()` and the errors of a second element with one URL match Chromium); `module_graph_probe_cases_match_chromium` (M10 3b-1, ADR 0034 sections 8 to 11): every query of `tools/probes/web-module-graph.json` (M10 3b-1 and 3b-2), 93 cases and 114 queries, including the import maps (`importmap-*`, `msg-importmap-*`: normalization of 41 specifiers, scopes, the merge, the resolved module set, the error messages), `modulepreload*` (events, errors, links that scripts make and change, no delay of `load`, reuse by a later `import()`) and the base URL of `import()` in each kind of code (`import-call-base-*`, `import-call-document-base`; `import-call-base-frame-function`: functions of a same-origin frame's scripts called by the top page, with the frame's base URL and module map), and: the order of graphs against `defer`, `async` and `DOMContentLoaded`, shared and fragment URLs, descendant fetch, parse, link, resolution and evaluation errors, top-level `await` and its rejections, cycles, live bindings, namespaces, `import()` (its errors, the descendants' errors, the document base URL), `import.meta` (`url`, `resolve`), lone surrogates in specifiers, when `import()` settles (the 16 `import-call-timing-*` cases: a module in the map in any state, a fetch in flight that the call joins or that a script element joins, a failed fetch, `data:`, `blob:` and `javascript:` URLs; each call gets its own task, in order with the timers and messages), and the `msg-*` messages, with Chromium's values in `tests/probe_net/module_graph.rs` (generated: three equal runs of `swbtools probe --json tools/probes/web-module-graph.json`, then `uv run --project tools swbtools module-graph-cases chromium.json` and `just fmt`; run the file on an idle machine: some `import-call-timing-*` cases race with the load of the machine, and cases that compile the same `eval` or `new Function` text share V8's cached base URL, so give each case its own texts); `MODULE_GRAPH_DEPARTURES` lists 16 queries (the `msg-cycle-*` cases, roadmap backlog; four `import-call-timing-*` queries: Chromium's internal scheduling for `javascript:` and for an element that joins an `import()` fetch, and the `data:` response that swb's loader thread delivers after the timers); the expected values scrub the origin and folder of URLs in messages (`scrub_origin`); the simulated server answers with 8 loader threads (Chromium has 6 connections per host), a missing resource after 30 ms as a found one, and `__log` in any directory of the case; `crates/automation/tests/github.rs` (M10 3b-2: the local fixture `fixtures/js/github-swb`, skipped when absent: the 9 module scripts run in document order, none with an error, no console message about modules or import maps; the order is read from the `debug!` lines `module script URL: run` of `scripts/modules.rs`); unit tests in `crates/web/src/scripts/import_map.rs` (HTML's examples: bare specifiers and prefixes, URL-like keys, scopes by the longest prefix, invalid entries, backtracking, the merge, the resolved module set and its byte budget, the entry limit, a hostile specifier, the budget of exact lookups in scopes and of the merge, no empty scopes) and `preload.rs` (the `rel` tokens); `crates/js/tests/modules.rs` (modules without requests, run through the module records by `tests/common::eval_module`: `this`, strictness, local declarations, hoisting, the TDZ, errors with the position, the early errors of the Module goal, modules with `export` only, `import()` and `import.meta` refused without module hooks, requests and top-level `await` that parse, the register limit, the deadline); `crates/engine/src/document/tests.rs` (`module_scripts_*`: the request mode and credentials, the MIME type check and the decoding; `module_map_fetches_and_the_load_event`: the fetches of the module map, their options, and the fetches of `import()` that do not delay `load`); `crates/web/tests/module_scripts.rs` (M10 3b-1, with a test document whose module fetches the test answers, with and without the GC stress mode: an inline module that waits for its graph, one request for a URL with and without a fragment, the fetch options of descendants and of `import()`, graph errors at `onerror` and failed fetches as `error` events, a module of the map that is not fetched again and keeps its namespace across collections, a rejection of top-level `await` reported when it happens, a script element that joins the fetch of an `import()` makes it delay `load`, graph roots that live across collections between an arrival and the graph's job); `delay_load_for_module` in `crates/engine/src/document/tests.rs`; unit tests in `crates/web/src/scripts/module_map.rs` (the map's records live with the map and die with it) and `module_hooks.rs` (resolution, lone surrogates, messages, import attribute types); the layout test `tests/layout/flex-wrap-percent-sum.html`; hostile cases `module-*` (12) and, since 3b-2, `importmap-entries-100000-js-on`, `importmap-scopes-50000-js-on`, `importmap-inserted-20000-js-on`, `importmap-resolve-long-js-on` and `modulepreload-links-3000-js-on` | no |
| Custom element tests   | `crates/engine/tests/probe_net.rs`, `custom_element_probe_cases_match_chromium` (M10 4a, ADR 0035): the queries of `tools/probes/web-custom-elements.json` (63 cases, 145 queries; the case `defined-js-off` has no `js` query and is checked by `defined_follows_the_custom_element_state` in `crates/style/src/cascade.rs`) with Chromium's values in `tests/probe_net/custom_elements.rs` (generated: three equal runs of `swbtools probe --json tools/probes/web-custom-elements.json`, then `uv run --project tools swbtools ce-cases chromium.json` and `just fmt`; `tools/swbtools/module_cases.py`); `CE_DEPARTURES` lists 8 queries (no scoped registries and `moveBefore`; no `toolFillCallback` read; the two `style-noop*` cases: Chromium's callback for a `style` write that changes nothing; `parser-sync-adoption`: the parser pauses for reactions only between tokens), no query is deferred since sub-feature 4c (the 4a and 4b lists of later queries are gone); the 4c cases `parser-sync*` and `parser-depth-limit*` (the nesting level of the parser: 44 constructions; the place 0:0 of a thrown primitive or `DOMException`) (synchronous construction in the parser, M10 4c: the order of constructor, attributes and `connectedCallback`, `document.write`, the throw-on-dynamic-markup-insertion counter of `write`, `writeln`, `open` and `close`, failures, template contents, SVG, `foreignObject`, `annotation-xml`, foster parenting, `select`, `textarea`, constructors that define and remove elements of the parse) must match; the 4b cases `reactions-*`, `fragment-parsing`, `clone-and-import` and the new `reactions-dom-methods`, `reactions-attribute-apis` (all attribute APIs, `style`, `classList`, `dataset`, reflected attributes) and `reactions-frames` (adoption between the arenas of two documents) must match, and so must the cases of the 4b fix round: `stale-a` to `stale-e` (a constructor moves its element to another arena), `up-other`, `retired2`, `retired3` (definitions of a frame that navigated or went), `tc-plain`, `tc-def`; unit tests in `crates/dom/src/custom.rs` (the custom element name check with Chromium's names, the initial states, the `take_defined_changed` flag of a connected element, the hyphen scan of a local name, the arena's name set, the state of a copy), `crates/web/src/custom_elements/sink.rs` (insertion, removal and attribute reactions of the sink, the re-keying of the queues and the backup queue at a transplant and its cost, the work count of the walks), `crates/web/src/custom_elements/reactions.rs` (the reactions stack with marks, the backup queue and its one microtask, the grouping of an element's reactions, the nesting limit of 43, the budget of entries and bytes), `crates/web/src/bindings/ce.rs` (a fast-path scope whose body makes the first definition invokes the backup queue before it returns; a stopped runtime closes the reactions), `crates/web/src/custom_elements/upgrade.rs` (an upgrade copies only the observed attributes), `crates/dom/src/parser/tests/custom.rs` (M10 4c: the tree with pauses for custom elements, constructed or not, equals the tree without definitions for markup around raw text, script data, `plaintext`, foreign content, foster parenting, `select`, the adoption agency, templates and the test pages; the pause comes after the token; the recorded insertion after scripts moved the element or removed its parent, no cycle; written text; a pause that the mutation sink asks for; the node limit; the review fixes: a handle whose element a script adopted into another arena, and a recorded sibling that moved; engine test `an_open_element_that_a_script_adopts_into_a_frame_loses_the_rest_of_its_parse` in `frames/nodes.rs`) and `crates/webidl/src/lib.rs` (`[CEReactions]` and `[HTMLConstructor]` in the generated glue); hostile cases `ce-upgrade-100000`, `ce-define-chain`, `ce-define-100000-names`, `ce-observed-attributes-100000`, `ce-when-defined-1000000`, `ce-long-names`, `ce-connected-recursion`, `ce-reinsert-loop`, `ce-attribute-flood`, `ce-disconnect-100000`, `ce-transplant-100000`, and of 4c `ce-parser-100000`, `ce-parser-nested-100000`, `ce-write-in-constructor`, `ce-parser-define-remove`, `ce-parser-adopted-open-element` (`tools/swbtools/hostile_cases/custom_elements.py`); `crates/automation/tests/github.rs` counts the custom element callbacks of the GitHub fixture (since M10 5a the replay's 35 `connectedCallback` and 76 `attributeChangedCallback`: 12 and 7 from upgrades, 23 and 69 of the `relative-time` elements from the sink; the debug line names the origin) | no |
| Customized built-in and `ElementInternals` tests | `crates/engine/tests/dom_custom_built_ins.rs` (M26 step 5, ADR 0035 amendment: the 8 cases of `tools/probes/dom-custom-built-ins.json` against Chromium 148's `tests/data/dom-custom-built-ins.json`, three equal runs: `customized-built-ins` and `element-internals` (the fork's two pages, `dom_members/customized_built_ins.html` and `element_internals.html`; the fork's `.txt` files, Chrome 159, are not kept), `submit-log` (`FormData`, urlencoded form data, `requestSubmit()` and an invalid element), `form-callbacks` (the order of `formAssociatedCallback`, `formDisabledCallback` and `formResetCallback` for fieldsets, the `form` attribute, ids, moves, resets, clones, `innerHTML`), `state-selector` (`:state()` in style rules, `matches()`, `querySelector()`, `CSS.supports()`, shadow hosts, adoption), `define-extends` (`define()` with `extends` of 150 element names), `is-values` (`is` in `outerHTML`, clones, `innerHTML`, `importNode()`, templates, ranges, `DOMParser`, SVG) and `moved-internals` (internals, states and the submission value follow an element into a frame); `departures()` lists `fencedframe` and `geolocation`); unit tests in `crates/dom/src/internals.rs` (limits of the texts of internals, per element and per arena), `crates/dom/src/custom.rs` (the `is` value: clones, serialization, arena moves, definitions by `is`), `crates/css/src/selector/parse.rs` (`:state()`), `crates/web/src/custom_elements/forms.rs` (the work of the form callbacks does not grow with the number of elements; the `form` attribute follows ids; fieldsets) and `crates/engine/src/forms/custom.rs` (the totals of submission values; the entry list of a form with custom elements; validity); hostile cases `ce-internals-100000-form-controls-with-changes`, `ce-internals-10000-states`, `ce-internals-set-form-value-100-mib` and `ce-define-extends-every-name` (`tools/swbtools/hostile_cases/custom_internals.py`) | no |
| Control member tests   | `crates/engine/tests/dom_control_members.rs` (M26 step 5b, ADR 0013 and ADR 0037 amendments: the 10 cases of `tools/probes/dom-control-members.json` against Chromium 148's `tests/data/dom-control-members.json` (`uv run --project tools swbtools probe --json --compact tools/probes/dom-control-members.json`, three equal runs; the page generator is not kept: the JSON is the source): `value-as-number` (`valueAsNumber` and `valueAsDate` of every input type with edge values: `-0`, `1e400`, the year 275760, `0000`, week 53, `24:00`, `datetime-local` with a space), `value-as-number-set` and `value-as-date-set` (the setters: infinity, `NaN`, halves, negatives, `1e20`, other types and realms, subclasses and proxies of `Date`), `step` and `step-more` (`stepUp()` and `stepDown()` for every type: `step=any`, counts up to 2^31, values off the step, values out of the range, `min`, `max` and implicit limits, the step base of `range`, fractional steps of dates, times near the range of a double, `stepMismatch`), `command-members`, `button-type`, `command-activation`, `command-events` (the order of `command`, `beforetoggle`, `toggle`, `cancel` and `close` for every built-in command; source of the toggle events) and `command-trees` (shadow trees, other documents, `event.source`; the pages of the numbers and commands come from the fork's `dom_members/control_numbers.html` and `commands.html`, Chrome 159, whose `.txt` files are not kept); `departures()` lists the type of a button after a script removed `command` (9 rows) and `9007199254740993` (2 rows)); unit tests in `crates/engine/src/forms/numbers.rs` (extreme numbers; steps near the limits of a double) and `crates/dom/src/top_layer/tests/dialog.rs` (the `source` of the toggle of `close` and `request-close`); hostile cases `control-step-extreme-loop`, `control-value-as-date-extreme-dates`, `control-commands-100000-buttons-one-popover` and `control-commands-handler-removes-button-and-target` (`tools/swbtools/hostile_cases/control_members.py`) | no |
| Declarative root and view member tests | `crates/engine/tests/dom_view_members.rs` (M26 step 6, ADR 0036 amendment: the 8 cases of `tools/probes/dom-view-members.json` against Chromium 148's `tests/data/dom-view-members.json` (`uv run --project tools swbtools probe --json --compact tools/probes/dom-view-members.json`, three equal runs; the page generator is not kept: the JSON is the source): `declarative-roots` (41 markups for `setHTMLUnsafe()` with `shadowrootmode` and its flags, invalid modes, several templates of one host, hosts that cannot have a root, the contexts of the parser, nested and 300 deep roots, `attachShadow()` on a declarative root), `unsafe-html` (`setHTMLUnsafe()`, `getHTML()` and `Document.parseHTMLUnsafe()` for elements, roots, templates, XML documents and other documents: the options and their errors, the order of the attributes, mutation records, custom elements, scripts that do not run, the parsers that make no roots), `check-visibility` (48 elements and 8 option sets: `display`, `visibility`, `opacity`, `content-visibility`, `details`, `select`, `svg`, shadow trees and slots, the options as values), `scroll-into-view-if-needed` (windows and scroll containers, both arguments and their conversions, partly visible boxes, tall and wide boxes), `carets` (`caretRangeFromPoint()` and `caretPositionFromPoint()` at 29 points over text, controls, images, empty blocks and outside the viewport; the arguments; the rectangles; shadow trees with `shadowRoots`; overlays; frames), `image-x-y` (`x` and `y` of images in scroll containers, transformed containers, tables, floats, sticky and fixed boxes, with fractions), `document-members` (`lastModified`, `dir` and the body colors: every conversion, documents without `html` or `body`, a `frameset`, XML documents) and `last-modified-header` (frames of local `.htm` resources with and without `Last-Modified`); the pages of `declarative-roots`, `unsafe-html`, `check-visibility`, `scroll-into-view-if-needed`, `carets` and `document-members` come from the fork's `dom_members/declarative_roots.html` and `document_members.html`, Chrome 159, whose `.txt` files are not kept); `departures()` lists `lastModified` (6 rows: swb ignores the header), `setHTMLUnsafe()` in an XML document, the color of a link after `linkColor`, the depth limit of fragments (2 rows), `checkVisibility()` of an `area`, of off-screen `content-visibility: auto` content and of a frame with `display: none`); unit tests in `crates/dom/src/shadow/declarative.rs` (many and deep roots, the first template of a host, the flags, the templates that stay, the reuse by `attachShadow()`, `html_with_roots`); hostile cases `roots-100000-nested-templates`, `roots-set-html-unsafe-loop-on-large-tree`, `roots-get-html-deep-tree-with-roots` and `roots-view-members-loop-on-large-page` (`tools/swbtools/hostile_cases/declarative_roots.py`) | no |
| Shadow DOM tests       | `crates/engine/tests/probe_net.rs`, `shadow_dom_probe_cases_match_chromium` (M10 5a, ADR 0036): the queries of `tools/probes/web-shadow-dom.json` (41 cases; 25 cases, 137 queries in 5a) with Chromium's values in `tests/probe_net/shadow_dom.rs` (generated: three equal runs of `swbtools probe --json tools/probes/web-shadow-dom.json`, then `uv run --project tools swbtools shadow-cases chromium.json` and `just fmt`; `tools/swbtools/module_cases.py`); the 5a cases match (`attach-errors`, `attach-namespaces`, `root-properties`, `slot-assignment-named`, `slot-assignment-manual`, `slotchange-timing`, `slotchange-order`, `forms-in-shadow`, `walks-in-shadow`, `mutation-observers`, `custom-elements-in-shadow` and the DOM rows of `api-surface`); `SHADOW_DEPARTURES` lists 4 queries (members of `ShadowRoot` and `Element` that later sub-features or the backlog add, no `MathMLElement`), `SHADOW_LATER` the cases and queries of sub-features 5b, 5c and 5d and of the backlog (declarative roots, `getHTML`), which the test skips (the queries still run); the case `focus-shadow` (5d) gave other focus events in one of three runs; unit tests in `crates/dom/src/shadow/tests.rs` (the host checks, the node limit, connectedness through hosts, the host-including ancestor check, shadow-including order and walks, 100,000 nested trees, clones of clonable roots, adoption, a root inserted like a fragment, a transplant with roots) and `crates/dom/src/slots/tests.rs` (named slots, the first slot of a name, renames, signals without duplicates, fallback changes, empty text and comments, manual assignment, flattened lists of nested slots, closed roots and the check of `assignedSlot`, prepended slots, the walks of detached chains, the ends of assigned lists, restored signal slots, the manual entries of a transplant, the work count), and `crates/webidl/src/lib.rs` (`[SwbNullIsInvalid]`); `crates/web/tests/mutation_observer.rs` (a termination in an observer callback or a `slotchange` listener keeps the signal slots); `crates/automation/tests/github.rs` reads the 24 roots of the GitHub fixture (the texts of the 23 `relative-time` roots equal the replay's at the page clock; `tool-tip` has its `:host` style and a default slot with "Dismiss alert"); hostile cases `shadow-hosts-200000`, `shadow-slots-same-name-20000`, `shadow-slotchange-loop`, `shadow-assign-flood`, `shadow-transplant`, `shadow-slots-prepend-20000`, `shadow-detached-chain-30000`, `shadow-assigned-remove-100000`, `shadow-adopt-many-hosts` (`tools/swbtools/hostile_cases/shadow_dom.py`). M10 5b (the flat tree in rendering): `crates/engine/tests/shadow_rendering.rs` runs the cases of `tools/probes/shadow-dom.json` (boxes of light elements within 0.5 px, `js` rows: computed styles through slots and outside the flat tree, `elementFromPoint` and `elementsFromPoint` through a host, also a host that the retargeting repeats) against `tests/data/shadow-dom.json` (`just probe --json tools/probes/shadow-dom.json`, three equal runs; `WAITING` lists the 5c and declarative cases), and engine tests of a click on shadow text in a link (with scripts and with stopped scripts), the cursor of a slot, `assign()` and scroll containers; `probe_net.rs` runs `render-reads` and `nesting-depth` (one departure: `MAX_BOX_DEPTH`); `crates/automation/tests/real_input.rs` (`shadow_hover_chain_and_targets_follow_the_flat_tree`) runs the `:hover` row of `ui-events-through-shadow` with its steps; unit tests in `crates/dom/src/flat.rs`, `crates/style/src/cascade.rs` (`shadow_tests`) and `crates/layout/src/box_tree.rs`; `github.rs` checks the text fragments in the 23 `relative-time` hosts; hostile cases `shadow-nested-100000` and `shadow-slot-passthrough-10000`. M10 5c-1 (style scoping): the probe file has 35 cases and 163 queries; the ten new cases (`host-context-ancestors`, `slotted-nested-cascade`, `host-attribute-and-hints`, `layers-per-scope`, `part-depth`, `scoped-selector-syntax`, `scoped-specificity`, `host-featureless`, `scoped-pseudo-elements`, `revert-layer-contexts`; one departure in the last: `selector()` with forgiving lists and the serialization of `:lang()`), `style-scoping` (one departure: `exportparts`), row 1 of `style-specificity-and-order` and row 5 of `api-surface` match; `SHADOW_LATER` keeps the rows of 5c-2 (`adoptedStyleSheets`, `CSSStyleSheet`); `shadow_rendering.rs` runs the four cases with a shadow `<style>`, the case `tool-tip-style` (GitHub's `tool-tip` style and the popover polyfill's style, copied from the fixture, on two hosts without `popover`: boxes and computed values) and `shadow_sheet_changes_restyle`; unit tests in `crates/css/src/selector/parse.rs` (`::slotted()`, `::part()`, `:host*`: validity, `selectorText`, specificity, bucket and ancestor keys), `crates/css/tests/matching.rs` (the featureless host, `:host-context()` through the flat tree, `::slotted()` and `::part()` across one boundary), `crates/style/src/cascade/scoping_tests.rs` (context ranks, `:host` only from its own root, `::slotted()` through nested slots, `::part()` one tree down, layers and `revert-layer` per scope, `revert-layer` in two contexts, shared `:host-context()` answers, pseudo-elements, the style cache) and `crates/engine/src/document/tests.rs` (`shadow_sheets_share_scoped_stylists`, `shadow_sheets_count_in_the_style_memory`); `github.rs` checks the sheets of the 24 roots and `tool-tip`'s `:host` values; hostile cases `shadow-styles-100000`, `shadow-host-context-nested-10000` and `shadow-slotted-passthrough-10000`. M10 5c-2 (constructable style sheets, `adoptedStyleSheets`): the probe file has 39 cases and 202 queries; the four new cases (`adopted-layer-order`, `constructed-sheet-options`, `adopted-array`, `adopted-host-moves`), `constructable-sheets`, rows 2 and 3 of `style-specificity-and-order` and row 6 of `api-surface` match but the departures in `SHADOW_DEPARTURES` (Chromium's layer order that depends on the previous style update, `LAYER_HISTORY`; its stale cascade order after a reorder by index writes; the serialization of an unclosed `<general-enclosed>`; `ShadowRoot.getSelection`); `SHADOW_LATER` keeps the rows of 5d and of the backlog; unit tests in `crates/style/src/cssom/sheet/tests.rs` (constructed sheets, `replace_rules` without `@import`, the memory, `insertRule('@import')`), `crates/dom/src/shadow/tests.rs` (`moves_to_other_documents_count`), `crates/engine/src/document/adopted_sheets.rs` (each sheet once at its last place) and `crates/engine/src/document/tests.rs` (`adopted_sheets_of_the_document`, `adopted_sheets_of_shadow_roots`: order, duplicates, disabled and media, layers, shared scoped stylists, a root that moves and one that is inserted again); `crates/web/tests/adopted_sheets.rs` (with and without the GC stress mode: the host's lists follow the arrays through every trap and the setter, sheets live as long as an array holds them and none stays after, a root that moves loses its sheets, the limit of 65,536 entries); `github.rs` checked that the popover polyfill adopts one sheet in the document and the 24 roots (until M10 6a: the polyfill no longer runs since swb has `popover`); hostile cases `shadow-adopted-many` and `shadow-adopted-push-pop-loop`. M10 5d (events and focus through shadow trees): the probe rows `composed-path-open`, `composed-path-closed`, `retarget-related`, `focus-shadow` and `slotchange-timing` #6 run in `probe_net.rs` and match (`focus-shadow` no longer depends on `autofocus`: three equal runs of the whole probe file); `tab-order`, `tab-order-backward` and `ui-events-through-shadow` have input steps and run in `crates/automation/tests/real_input.rs` (`SHADOW_LATER` lists them with `STEPS`); `crates/web/tests/shadow_events.rs` (nine tests with and without the GC stress mode: paths through nested trees and slots, closed roots, `relatedTarget`, clearing of targets, 200 nested trees); unit tests in `crates/dom/src/shadow/tests.rs` (`event_parents`), `crates/engine/src/focus.rs` (the scopes of the Tab order), `crates/style/src/element.rs` (`:focus` on hosts), `crates/engine/tests/shadow_rendering.rs` (a link and a checkbox in a shadow tree with and without scripts, a delegating host); `github.rs` (a relative time in a link navigates, the Tab order has no shadow element, no new console error); hostile cases `shadow-event-path-deep` and `shadow-tab-scopes-100000` (30 presses: a focus change restyles the whole page), and `shadow-slot-passthrough-10000` and `shadow-slotted-passthrough-10000` (their `slotchange` events, which no listener sees, skip their path: 50 million structs otherwise). Review fixes of 5d: the probe file has 41 cases (`tab-delegating-tabindex-back`, which runs with its steps in `real_input.rs`, and `focus-inside-delegating`, in `probe_net.rs`); `crates/web/tests/event_fast_path.rs` (21 tests with and without the GC stress mode: a listener or handler added late from each source: `addEventListener` on a node, an ancestor, the document and the window, the IDL setters of a node and the window, and content attributes from `setAttribute`, `setAttributeNS`, `toggleAttribute` with `Attr.value`, `setAttributeNode`, the parser, a second `body` tag, `innerHTML`, `insertAdjacentHTML`, `document.write`, and nodes moved in by `adoptNode`, `importNode`, `cloneNode` and a plain move, also from another arena; a late `slotchange` listener; the result of a skipped `wheel`), `crates/dom/src/handler_attrs.rs` (the names of the `on*` attributes of an arena), `crates/web/tests/documents.rs` (an event of another realm reads the nodes of the dispatch; a node of the path that moves to another document) and `shadow_events.rs` (a slotted host is the target of the outer tree) | no |
| Targeted restyle tests | M11 feature 5 (ADR 0041): the analysis table in `crates/css/src/selector/reach.rs`; `crates/style/src/cascade/targeted_tests.rs` (each reach, `display: none` both ways, reset properties and layout parents, pseudo-elements, counters, `use` instances, query containers, the root font size, focus states, shadow trees, and three hostile documents with time bounds); the oracle `targeted_restyle_matches_a_full_restyle` and `targeted_restyle_with_container_sizes` in `crates/style/tests/fixtures.rs` (120 seeded random hover, active and focus changes per page fixture, each compared with a full restyle by `StyleMap::same_result`); `crates/engine/tests/restyle_oracle.rs` (the engine's check mode, debug builds only: `swb_engine::set_restyle_check(true)` compares every targeted restyle with a full one; the `--bench` hover grid, presses, Tab and Shift+Tab on all page fixtures and on the JS fixtures github-swb, ars-technica and wikipedia-web-browser when `fixtures/js` exists, and a script that moves the focus and reads `getComputedStyle`; `ORACLE_GRID=40x30` makes the grid finer); hostile cases `hover-deep-tree-3000`, `hover-20000-siblings-next`, `hover-5000-siblings-subsequent` and `hover-many-has-rules` (`tools/swbtools/hostile_cases/style_invalidation.py`) | no |
| DOM restyle tests      | M11 feature 6 (ADR 0042): `crates/style/src/cascade/dom_tests.rs` (one test per path of section 2, removed styles, the size and structure fallbacks, four hostile documents with time bounds; shared helpers in `crates/style/src/cascade/test_util.rs`); the oracles `dom_restyle_matches_a_full_restyle`, `dom_restyle_matches_on_every_rule_shape` and `dom_restyle_matches_on_attribute_only_compounds` in `crates/style/tests/fixtures.rs` (seeded random DOM changes, one to three per flush, compared with a full restyle by `StyleMap::first_difference`; the last one on a generated page with compounds of attribute selectors only in every position and SVG elements, with the attribute names of `EXTRA_ATTRIBUTES`, changes of them on detached elements and moves out of removed subtrees, M20 step 7b); the engine's check mode in `crates/engine/tests/restyle_oracle.rs` (`script_dom_changes_equal_full_restyles`, `script_attribute_only_compounds_equal_full_restyles`, `script_moves_after_removals_equal_full_restyles`, and `slot_changes_restyle_in_full`, which has no oracle) and `crates/automation/tests/restyle_oracle_dom.rs` (the interaction steps of the JS fixtures github-swb, ars-technica, wikipedia-web-browser, bbc and craigslist-posting; needs `fixtures/js`, else it skips; debug builds only); `damage_oracle.rs` `attribute_only_compounds` (M20 step 7b); the attribute keys of ADR 0042's amendment of M20 step 7b: `reach.rs` `attribute_keys`, `invalidation.rs` `attribute_key_sets` and `attribute_entries_of_elements`, `dom_tests.rs` `attribute_only_compounds_in_has`, `attribute_only_compounds_in_other_positions`, `attribute_keys_follow_the_case_rules`, `removed_keys_hold_changes_and_moves_after_the_removal` and `hostile_many_attribute_changes_in_one_flush` | no |
| Pseudo-element content tests | `crates/style/src/cascade/pseudo_content_tests.rs` (ADR 0007, "The `content` flag": `::before` and `::after` get a cascade only if a matched rule can set `content`; the results equal a cascade for every pseudo-element) | no |
| Frame outdated tests   | M11 feature 2 (ADR 0040 section 2): `crates/engine/tests/frame_outdated.rs` (one test per source of the table of what makes a frame outdated, with an in-memory fetcher that delays resources); the oracle `crates/engine/tests/frame_oracle.rs` (scripted input and tasks on hacker-news, the Wikipedia article and the GitHub page; whenever `frame_outdated()` is false, a render gives the pixels of the last one; JavaScript on when `fixtures/js` exists; since M13 feature 4b every step also renders with damage into a kept pixmap and compares it with a full render, `tests/common/damage.rs`) | no |
| Frame composition tests | M11 feature 3 (ADR 0040 section 5): unit tests in `crates/swb/src/gui/compose.rs` (the kept layers equal a frame that the simple path draws, for the toolbar and the status bubble, at scales with an edge row, after a size change, and for a window lower than the toolbar), `input_batch.rs` (coalesced moves, wheel remainders) and `framelog.rs` (the line formats); the Python tests `tools/tests/test_frame_log.py` (the log parser and the mapping of events to batches), `test_traces.py` (the trace format and `tools/traces/`) and `test_gui_latency.py` (`swbtools gui-latency` on a short trace of senko-net) | no |
| Page thread tests | ADR 0191, macOS: unit tests in `crates/swb/src/gui/view.rs` (a page on its own thread and one on the thread of the window reach the same state; the window does not wait for a busy page; the thread of a closed tab ends; a panic ends the page only; a page draws only when the window takes a frame), `host.rs` (orders that wait become one; a closed mailbox answers no question; the limits of a page behind another) and `crates/macos/src/threads.rs`. The window itself is driven by hand through `window.*` | no |
| Top layer tests        | `crates/engine/tests/probe_net.rs`, `top_layer_probe_cases_match_chromium` (M10 6a, ADR 0037): the queries of `tools/probes/web-top-layer.json` (226 cases; 68 cases, 266 queries in 6a) with Chromium's values in `tests/probe_net/top_layer.rs` (generated: three equal runs of `swbtools probe --json tools/probes/web-top-layer.json`, then `uv run --project tools swbtools top-layer-cases chromium.json` and `just fmt`; `tools/swbtools/module_cases.py`); the 13 cases of 6a (88 queries: the popover members of `api-surface`, `popover-reflection`, `show-hide-events`, `toggle-coalescing`, `beforetoggle-cancel`, the popover rows of `exceptions`, `beforetoggle-mutations`, `removal-and-attribute-while-open`, `auto-stack-dom`, `auto-stack-invoker-and-source`, `hint-popovers`, `invokers-types`, `invokers-shadow`) match but 2 departures in `TOP_LAYER_DEPARTURES` (no `command`, `commandForElement`, `interestForElement`; `interactivity` and anchor positioning are backlog; M26 step 5b added `command`, `commandForElement` and `CommandEvent`, so the rows name `interestForElement` and `CloseWatcher` only); the 6a fix round adds 7 cases (29 queries; the generator `gen_probes.py` of the design session appends them to the existing cases, which stay byte-identical): `popover-validity-6a` (the 6a parts of `exceptions` #3, #4 and #6: an open dialog that shows as a popover, `showPopover`, `hidePopover` and `togglePopover` in a document without a browsing context, in template contents, after a move there and after a move inside `beforetoggle`), `popover-target-arenas` (`popoverTargetElement` across arenas, with an element of another document, and the `source` option of another document; 2 departures), `invokers-in-link` and `invokers-and-labels` (an invoker in a link opens the popover and follows the link; labels around invokers), and `invokers-in-link-enter`, `-space` and `-enter-plain` (keys; they run in `crates/automation/tests/real_input.rs`, `keys_on_an_invoker_in_a_link_open_the_popover_and_follow_the_link`); a fragment navigation of a click happens when the task ends, so those cases read `location.hash` in a later task; `TOP_LAYER_LATER` lists the cases and rows of 6b to 6e (the 43 cases with input `steps` run in `crates/automation/tests/real_input.rs` or, without scripts, in engine tests from 6c on); unit tests in `crates/dom/src/top_layer/tests.rs` (a recording host and hosts that change the DOM in each `beforetoggle`: events and toggle tasks, coalescing and the order of tasks, cancel, Chromium's error texts, a removal or a type change in the event, nested shows of the same and of another popover, a show in the hide event, auto stacks by the DOM and by a source, hint lists, hide all popovers until, the removal steps (also of an ancestor, a move, an adoption, a shadow tree), the attribute change steps, list members without their attribute, `togglePopover`, the invoker actions, `hidePopover` in template contents and documents that are not fully active, an open dialog that shows as a popover, 10,000 nested popovers in linear time, a stop of the host, 40 pseudo-random re-entrant runs with the invariants of the lists, the flag bits and the size of `ElementData`, the journal entry), `crates/engine/src/document/top_layer.rs` (the host without scripts), `crates/style/src/element.rs` (`popover_open_follows_the_flag`) and `crates/web/tests/popovers.rs` (with and without the GC stress mode: `ToggleEvent` and its dictionary, events kept across collections, the options of `showPopover` and `togglePopover`, `popoverTargetElement` after a collection and after the removal of its target, the retargeted `source` of an invoker in a shadow tree, `popoverTargetElement` that follows a move to another document and elements of another document as target and `source`); `crates/automation/tests/github.rs`: the popover polyfill does not run (no adopted sheet, native `matches`, `closest`, `querySelectorAll` and `ToggleEvent`); hostile cases `popover-beforetoggle-reentry`, `popover-attribute-flip-100000`, `popover-remove-while-open-100000`, `popover-nested-auto-10000` (`tools/swbtools/hostile_cases/top_layer.py`) | no |
| Top layer rendering tests | `crates/engine/tests/top_layer.rs` (M10 6b, ADR 0037 section 8): every case of `tools/probes/top-layer.json` (35 cases) with Chromium's answers in `tests/data/top-layer.json` (three equal runs of `just probe --json`; the 22 cases of the design session, 4 of 6b and 9 of its fix round (`top-layer-not-rendered-*`: a popover in a `canvas`, `video`, `object`, closed `details`, `iframe` child or under `content-visibility: hidden` has no box; `top-layer-display-contents`; `top-layer-nested-outer-first` and `-inner-first`; `-object` and `-content-visibility` are in `LATER`: swb departs outside the top layer; generator `out/m10-f6b/gen_probes_fix.py`); the 4 of 6b: `backdrop-popover` (paint order, author styles, inheritance and `getComputedStyle` of `::backdrop`, also of a closed popover), `popover-static-position` (the origin, the scrollable area), `popover-scrolled`, `popover-in-iframe`; the generator copy `out/m10-f6b/gen_probes.py` appends them and writes only that file, the old cases stay byte-identical): boxes within 0.5 px (a "no box" row checks that the element has no client rectangles), computed values, `js` rows and colors within 2 per channel; the cases with `showModal` run since 6d (a `js` row with a `frame` runs in that `iframe`'s document); the cases without JavaScript have no scripts and run with a script runtime for the queries. `top-layer-hit-order` rows 1 to 4 of `web-top-layer.json` run in `probe_net.rs`. Unit tests: `crates/style/src/cascade/top_layer_tests.rs` (`::backdrop` rules and inheritance, the `position` fix-up, `overlay`, no style sharing through the cache, equal neighbours in the layer share their styles, `display: contents` computes to `block`, the backdrop of an element outside the top layer), `crates/layout/src/top_layer_tests.rs` (boxes as children of the initial containing block, the `display: none` ancestor rule, elements that their flat ancestors do not render (closed `details`, `video`), nested entries in both show orders and 10,000 of them shown inner first in linear time, `display: contents`, transformed, clipped, filtered and translucent ancestors, the static position, nested entries), `crates/paint/src/display_list/top_layer_tests.rs` (order, groups, clips and hit regions); `crates/automation/tests/github.rs`: a hover over the latest-commit "..." button shows the TooltipV2 popover at Chromium's box; hostile cases `popover-manual-10000-open`, `top-layer-backdrop-filter-1000` | no |
| Container query tests  | `crates/engine/tests/container_queries.rs` (M10 7a, ADR 0038): every case of `tools/probes/container-queries.json` (42 cases: size features, the range syntax, `and`/`or`/`not`, unknown features, names and the lookup rules, containers without a box, shadow trees, pseudo-elements and `::backdrop`, own styles, nested chains, container units and their fallback, containment in layout (also `contain` alone, which makes no formatting context), the units from a `style` attribute through `var()`, viewport and script changes, `CSSContainerRule`, `CSS.supports`, the computed values) and the three `container-*` cases of `tools/probes/github-css.json`, with Chromium's answers in `tests/data/container-queries.json` and `tests/data/github-css-containers.json` (three equal runs of `swbtools probe --json`); `DEPARTURES` (4 rows: no `writing-mode` (2 rows), no `at-rule()` in `CSS.supports`, no `CSSStyleRule.cssRules`) and `LATER` (4 rows: `@container` in CSS nesting, style queries (3 rows)) list the rows that differ; engine tests of the passes (one extra pass for a true query, none for a stable change, the bound and the later updates of a 12-level chain), of the forced layout of `getComputedStyle` inside containers only, and of a page without container CSS (no pass, no forced layout); unit tests in `crates/css/src/container.rs` (features, logic, serialization, axes), `crates/style/src/container.rs` and `crates/style/src/cascade/container_tests.rs` (rule selection, the lookup, units, sharing, the log, 20,000 nested containers), `crates/style/src/values/length.rs` (the units) and `crates/layout/src/containment_tests.rs` (containment); hostile cases `container-chain-1000-nested`, `container-display-toggle-1000`, `container-queries-100000-siblings`, `container-named-lookup-50000-deep` and `container-width-read-loop-10000` (`tools/swbtools/hostile_cases/container_queries.py`) | no |
| Multi-column tests | ADR 0177. `crates/layout/src/columns/tests.rs` with `cases.txt`: 406 pages with the rectangles of every element in Chrome 159 (columns, breaks, balancing, spanners, rules, tables, nested columns, absolutely positioned boxes, random pages); `DEPARTURES` lists the cases that differ, each with its reason; `hostile_columns_end` bounds the work of hostile pages, and the ignored `time_of_columns` prints times. `crates/engine/tests/multi_column.rs`: scripts, hit testing, observers, pixels, selection, find in page and the caret, with Chrome's numbers. `damage_oracle.rs` (`changes_in_columns`) and `paint_only.rs` (`boxes_in_columns`) cover frames after changes | no |
| Small CSS feature tests | `crates/engine/tests/css_small_features.rs` (M10 7b, ADR 0038 "7b"): every case of `tools/probes/css-small-features.json` (196 cases, 155 of 7b and 41 of its review fixes: `@property` (syntaxes, rule validity, the CSSOM, inheritance, `var()`, `em`, dependency cycles with `font-size` (`ap-font-size-*`), registered colors with `currentcolor`), `color-mix()` (spaces, percentages, `calc()` percentages and the departures of the forms (`cm-form-*`), the shorthands (`cm-shorthand-*`), `transparent`, `currentcolor` in 20 properties, inheritance, serialization of `getComputedStyle` and `element.style`, `CSS.supports`), `field-sizing` (inputs of all types, text areas, selects, `min-width`, `size`, scripts), `content-visibility` (`hidden` boxes and interaction, `auto` on and off the screen, computed values, `details`, `hidden=until-found`, inline boxes and `display: contents` with `hidden`), `contain: layout`, `paint`, `content`, `strict` (formatting context, containing block, stacking, clip, baseline)) and four cases of `tools/probes/github-css.json` (`at-property`, `field-sizing`, `color-mix`, `content-visibility-and-text-wrap`), with Chromium's answers in `tests/data/css-small-features.json` and `css-small-site.json` (three equal runs of `swbtools probe --json`; the `cv-auto-*` cases wait 300 ms for the relevance frame; the site case with `content-visibility: auto` in a JS-off page has two states in Chromium, its rows are from one run); `DEPARTURES` (16 rows: 8-bit `<color>` for `oklch()`, `lab()` and `color()` values, `*` values with white space and comments, `calc()` in `<angle>` and `<time>`, the enumeration order of custom properties, `at-rule()` in `CSS.supports`, the `scrollHeight` of skipped contents, `rlh`/`lh` units, `none` components, powerless hues and out-of-gamut colors in `color-mix()`, the text of `calc()` percentages) and `LATER` (41 rows: `CSS.registerProperty`, properties without computed values (`caret-color`, `box-shadow`, `text-shadow`, ...), `text-wrap`, `checkVisibility`, `::details-content` computed style, the skipping of off-screen `content-visibility: auto`, list boxes, mixes inside mixes with `currentcolor`) list the rows that differ; the comparison of serialized colors allows a relative difference of 0.2% in the numbers (Lab, Lch and Oklab conversions, 8-bit inputs); unit tests in `crates/css/src/parser.rs` (`@property`), `crates/style/src/registered.rs` (syntaxes, rule validity, the registry), `crates/style/src/values/color_mix.rs` (mixing, serialization, the table), `crates/style/src/parse/color.rs`, `crates/style/src/cascade/small_features_tests.rs` (registered properties in the cascade, mixes, the computed values, containment helpers), `crates/style/src/custom.rs` (sparse maps of registered properties), `crates/style/src/font_cycle.rs` (cycles) and `crates/layout/src/small_features_tests.rs` (containment boxes, stacking contexts, skipped contents, the sizes of fields); `top_layer.rs` runs the case `top-layer-not-rendered-content-visibility`; hostile cases `property-rules-10000`, `registered-property-10000-rules-50000-declarers`, `registered-property-100000-users`, `content-visibility-120000-boxes`, `color-mix-chain-1000-custom-properties`, `color-mix-nested-1000-deep`, `color-mix-200000-distinct-colors`, `field-sizing-20000-controls` and `contain-layout-50000-nested` (`tools/swbtools/hostile_cases/small_features.py`) | no |
| CSS properties, second set | ADR 0175. `crates/engine/tests/`: `smooth_scrolling.rs` (frames, `scrollend`, snapping, tables of wheel events and keys, gestures with phases, links and history), `transforms_3d.rs` (rectangles, hits, depth order), `border_image.rs` (pixels of the cases of `tests/data/border_image.html` against Chrome's in `border_image.txt`; the texts of the shorthands in `border_shorthands.json`), `css_painting.rs` (blend modes, caret, stroke order, last lines, quotes, values). Chrome 159's numbers are in the files; each has a hostile case. |
| Inline alignment tests | `crates/engine/tests/inline_alignment.rs` (M10 8a): every case of `tools/probes/inline-alignment.json` (115 cases, 400 boxes; 45 from the review, among them floats, absolute boxes, negative margins, `pre`, `pre-wrap`, `break-spaces`, `keep-all`, `line-break: anywhere`, CJK text and every `unicode-bidi` value): `vertical-align: top` and `bottom` (`va-*`: atomic inlines and inline boxes, the tallest box and the side where the rest of the line stays, ties, nesting inside shifted and inside line-relative boxes, margins, padding and borders, `position: relative`, other alignments on the line, boxes across lines, quirks mode, a table cell, GitHub's file name cell) and the soft wrap opportunities around atomic inlines (`wrap-*`: the parent's `white-space` at their edges, the start of a box with `unicode-bidi` after an atomic inline, GitHub's language list), with Chromium's boxes in `tests/data/inline-alignment.json` (three equal runs of `swbtools probe --json`); the layout test `vertical-align-top-bottom` is no longer a known failure; unit tests in `crates/layout/src/inline/mod.rs` (`tallest_top_or_bottom_box_decides_the_line_box`, `line_relative_boxes_in_shifted_and_aligned_boxes`, `the_parent_white_space_decides_around_atomic_inlines`); hostile cases `vertical-align-top-bottom-nested-10000`, `vertical-align-top-bottom-one-line-50000`, `vertical-align-lines-and-inline-items-20000` | no |
| GitHub first view test | `crates/automation/tests/github_swb.rs` (M10 8b; skips without `fixtures/js/github-swb`): the first view of github.com/senko/swb with JavaScript on at 1280 x 800, the page clock at the capture time. One record of the page (`data/github-swb.js`, `window.__s()`: rectangles and texts of the header, the repository header, the branch bar, the latest-commit line, the 21 file rows and the sidebar; the state of the 4 `react-partial` islands and the `react-app` by element and React fiber counts) against Chromium's record in `data/github-swb-chromium.json` (rectangles within 1 px, texts exact), 42 pixel points (`data/github-swb-pixel-points.json` and `-pixels.json`), the console (no swb error or warning that Chromium's page lacks; Chromium's network line for the 404 of `payloads.json` in `data/github-swb-console.json` is no page message) and the 8 `fetch` requests in order. The command for the Chromium data is in the header of the file (`swbtools replay github-swb --steps data/github-swb-steps.json --setup data/github-swb.js --record 'window.__s()' --pixels ... --pixels-out ... --console-out ... --out ...`, three equal runs). `github.rs` keeps the platform checks and the 23 relative times | no |
| OSM Zagreb exit test | `crates/automation/tests/osm_zagreb.rs` (M12 feature 4; skips without `fixtures/js/osm-zagreb`): two tests with their own load, the 60 step groups of the OpenStreetMap map of Zagreb and the same without the group `layer transport map` (the map then keeps its tiles), with JavaScript on at 1280 x 800, the page clock at the capture time, a pause of 300 ms after each step. Chromium without WebGL is the reference (`--chromium-arg=--disable-3d-apis`). After the load and each group: every field of the record `window.__o()` (`data/osm-zagreb-chromium.json`, `-nt-chromium.json`), including the rectangles of the visible elements of the panels, the sidebar and the controls (within 0.1 px) and the numbers of the outline paths (within 1 px); the colors at about 40 pixel points per group, chosen from Chromium's screenshots alone (`-pixel-points.json`, `-pixels.json`); the URLs that the fixture lacks per group (`-missing.json`; the Matomo query is masked); the console (`-console.json`, counts per message: a range over the three runs). `-departures.json` lists the accepted differences, each with its cause; a departure that no longer applies fails the test. The module comment and `tools/osm_zagreb_records.py` have the commands for the data. | no |
| videojs exit test | `crates/automation/tests/videojs.rs` (M13 feature 6; the JS-on tests skip without `fixtures/js/videojs`): the front page of videojs.org at 1280 x 800 with the page clock at the capture time and the page's animations and transitions on, against Chromium 148 (`replay --animations on`, three equal runs). `values_match_chromium`: one load and 83 groups (`data/videojs-values-steps.json`): the first view after the hero reveal, the reveal at -100, 0, 550 and 1050 ms of each animation's delay and at its end, the bars and the marquee at four or five times, and each hover, Tab, focus, step of the appearance menu and the spring at 0, 0.5 and 0.95 of each transition's duration (`__seekAll` in `data/videojs.js` pauses and seeks every animation); after each group the record `window.__v()` (the animations, the computed values of their properties, the rectangles of their targets; in the first view also the rectangles of the header, the hero and the player and the texts, within 0.1 px) and 1,334 pixel points chosen from Chromium's screenshots alone (`-pixel-points.json`, `-pixels.json`). `events_match_chromium`: one load and 10 groups (`-events-steps.json`) with a pause of 300 ms per step and no seeking: the `transition*` and `animation*` events in order (`-events-orders.json` gives a range for the appearance menu). Both compare the console (`-console.json`). Values use the tolerances of ADR 0044 section 12 (`tests/common/animation_values.rs`). `js_off_first_view_matches_chromium`: the committed `fixtures/pages/videojs` against its reference (at most `JS_OFF_DIFFERENT` = 30,099 pixels differ; the first-view boxes at the stored geometry score); `js_off_animations_leave_the_first_view_alone`: the reveal elements have the values of a page without animations and the bars are paused at width 0. `probe_cases_of_feature_6` (`tools/probes/css-videojs-6.json`, 19 cases, data `data/css-videojs-6.json`) and `probe_cases_of_wheel_order` (`tools/probes/wheel-order.json`, 25 cases: the order of `wheel` and the scroll with passive and non-passive listeners and with `onwheel` handlers set by the parser and by scripts, data `data/wheel-order.json`). `-departures.json` lists the accepted differences with their causes (as in the OSM test). The module comment and `tools/videojs_records.py` have the commands for the data. | no |
| Step selector tests | `crates/automation/tests/step_selectors.rs` (M12 feature 4): Playwright's `:visible`, `>> nth=N` and `nth=-1` in the pointer steps and `focus` (hidden, `display: none`, empty box, `opacity: 0`, `display: contents`, `visibility: collapse`, a closed `details`), the error for an unsupported form; unit tests of the parser in `crates/automation/src/steps.rs` | no |
| GitHub interaction tests | `crates/automation/tests/github_swb.rs` (M10 9c; skips without `fixtures/js/github-swb`): `github_interactions_match_chromium` (items 3 to 7 of the M10 list: one load and 26 step groups of `data/github-swb-interactions-steps.json`: the five header menus (open, one switch, Escape), the Code popover (open, GitHub CLI tab, HTTPS tab, Escape), the branch selector (open, type, clear, Tags tab, Escape), "Go to file" (click, type, Escape, a blank click, the key `t`, Escape) and the "..." button of the commit line; after each group the record `window.__i()` of `data/github-swb-interactions.js` (URL, scroll, the focused element with rectangle, `:focus-visible` and ring, expanded buttons, popovers and dialogs, element counts, tail of `body`, visible menu links, inputs) against `data/github-swb-interactions-chromium.json` (rectangles within 1 px); 17 pixel points inside the open overlays (`-pixel-points.json`, `-pixels.json`); the console (the page's errors equal Chromium's `-errors.json`, plus the one warning `Web workers are not available` that swb alone logs) and the URLs that the fixture lacks (`-missing.json`, without the worker chunk that only Chromium requests)); `github_tab_order_matches_chromium` (item 10: 70 Tab and 5 Shift+Tab presses, `data/github-swb-tab-steps.json`, the record `window.__t()` of `data/github-swb-tab.js`: element, rectangle, `:focus-visible`, ring and scroll, rectangles relative to the header because the header's error heading appears at a different stop in each run of both browsers; all 76 records equal `data/github-swb-tab-chromium.json`); `github_navigation_matches_chromium` (item 8: 13 loads with one click each, `data/github-swb-nav-steps.json`; the set of URLs that the fixture lacks and the URL after the click equal `data/github-swb-nav-chromium.json`). The Chromium data: `uv run --project tools python tools/github_swb_records.py steps|interactions|tab|nav` (three Chromium runs each; the data file is written only if the runs are equal). Departures: the listbox of "Go to file" is 15 px narrower in Chromium (scrollbar), `box-shadow` is not painted (the pixel points avoid the rings), anchor positioning (the overlays are `position: absolute` in swb), no `Worker` (backlog) | no |
| Pending style sheet test | `crates/engine/tests/pending_sheets.rs` (M10 9c; `tools/probes/web-pending-sheets.json`, Chromium 148 values in the test): a `link` that a script adds and that is still loading does not stop rendering (geometry, `getComputedStyle`, Tab order, `focus()`, `IntersectionObserver`) and applies when it arrives; only the parser's `link` elements block rendering (`DocumentState::stylesheets_settled`) | no |
| Popover interaction tests | `crates/automation/tests/popover_input.rs` (M10 6c, ADR 0037 sections 3 to 6): the cases of `tools/probes/web-top-layer.json` that have input `steps` and belong to popovers (light dismiss with every button, hints, invokers and their controls, Escape, close watcher groups, focus, the Tab order, `xo-popovers-no-activation` with a cross-origin frame) with Chromium's values in `tests/data/web-top-layer-steps.json` (three equal runs; the file is written with the `jq` command in the test's header; the generators `out/m10-f6c/gen_probes_6c.py` (76 cases: 68 old ones, 144 in all) and, for the review fixes, `gen_probes_6c_fix.py` (24 cases `xo-act-*`: which inputs give a user activation, in a cross-origin frame without one, and the state after a navigation, a reload and `document.open()`) append cases and leave the old ones byte-identical); `inputs_that_activate_with_scripts_off` runs the 18 input cases on a page without scripts; the page gets one user activation before the steps (`Page::note_user_activation`); the `noscript-*` cases run with JavaScript off (Chromium ran them with a CSP that blocks scripts); the logs are compared with the `toggle` events merged and moved to the end (`canon`); `DEPARTURES` lists 3 rows; unit tests in `crates/dom/src/top_layer/tests/interaction.rs` (groups, light dismiss, hints, focus steps and restoration), `crates/engine/src/focus.rs` (the Tab order with popovers, including hostile invokers: the walk ends), `crates/engine/src/document/top_layer.rs` (activation state); `github.rs`: the click on the "..." button hides the tooltip; hostile cases `popover-nested-auto-10000` (with a click outside and Escape), `invoker-chain-10000-js-off`, `close-watchers-100000-without-activation` | no |
| Dialog tests | M10 6d (ADR 0037 sections 1, 5, 6, 9 to 11, "6d implementation notes"): the dialog rows of `tools/probes/web-top-layer.json` run in `crates/engine/tests/probe_net.rs` (`dialog-basics`, `dialog-form`, `dialog-focus`, the dialog rows of `api-surface`, `popover-reflection` and `exceptions`, `top-layer-hit-order` rows 8 to 10; one departure: no `CommandEvent` and `CloseWatcher`; rows 5 to 7 run since 6e) and their step cases in `crates/automation/tests/popover_input.rs` (`escape-*`, `xo-escape-*`, `xo-groups-*`, `inert-closedby-any` (its one departure, the focus of the dialog by a click on the backdrop, went away in 6e), `noscript-dialog-form` and `-escape` with JavaScript off; the review round added 14 cases, 4 of them in `probe_net.rs`: `r-nested-requestclose`, `r-remove-in-cancel`, `r-hidden-focus`, `r-adopt`, and 10 step cases in `popover_input.rs`: `q-*` (listeners of `cancel` that close, show, reshow, remove, or show a popover) and `n-*` (Escape with nothing open, then `showModal()`); `q-close-other` waits 100 ms after each Escape); the layout cases with `showModal` of `tools/probes/top-layer.json` in `crates/engine/tests/top_layer.rs`; unit tests in `crates/dom/src/top_layer/tests/dialog.rs` (show and close with a recording host, toggle coalescing, the top layer, Chromium's error texts, a canceled `beforetoggle`, `requestClose` and the `cancel` rule, Escape over dialogs and popovers of one group, `closedby`, a canceled `cancel` that stops the group, an Escape with nothing open, a request inside the cancel action, a listener that removes, closes or reshows the dialog, the `open` removal rule, removal, the dialog focusing steps, the form method `dialog`, `closedby=any` light dismiss) and `crates/engine/tests/forms.rs` (`dialog_forms_close_their_dialog`, with and without scripts); hostile cases `dialog-showmodal-1000-stacked` and the dialog part of `close-watchers-100000-without-activation` | no |
| Modal inertness tests | M10 6e (ADR 0037 section 7, "6e implementation notes"): the cases `inert-click`, `inert-hover`, `inert-tab`, `inert-backdrop-click` and `inert-closedby-any` and the 12 step cases `e-*` (clicks on a dialog's text, padding and backdrop, also non-modal and with `tabindex`; Tab and Shift+Tab with popovers in the dialog) run in `crates/automation/tests/popover_input.rs`, `top-layer-hit-order` rows 5 to 7 and `e-script` (a script's `focus()` of an inert element) in `probe_net.rs` (the file `tools/probes/web-top-layer.json` has 226 cases, 557 queries; the 13 new cases came from three equal runs, generator `out/m10-f6e/gen_probes_6e.py`; the review round added 31 cases `x-*` (three equal runs; 29 with steps run in `popover_input.rs`, 2 in `probe_net.rs`: `selectstart` for a press on a dialog's text or backdrop, a click on a `dialog popover`, the Tab order with a popover whose invoker is inert, frames, wheel, shadow trees, delegating hosts, two modal dialogs, backdrop variants; `x-dialog-tabindex` and `x-popover-inert-invoker` are not added: they show the sequential focus starting point after `blur()`, which swb does not keep); `inert-selection` is not run: no `getSelection`, and its step is a Chromium detail that swb does not copy); `crates/engine/tests/modal_inert.rs` (hits, `elementFromPoint` and `elementsFromPoint`, clicks and their focus, the Tab order, `:hover` and `:active`, the selection, an inert iframe); unit tests in `crates/style/src/cascade/top_layer_tests/modal.rs` (the flag; sharing), `crates/paint/src/display_list/top_layer_tests.rs` (no hit regions, frames and SVG shapes), `crates/engine/src/focus.rs` (the Tab walk with popovers and shadow trees) and `crates/dom/src/top_layer/tests/dialog.rs` (`is_modal_inert`); hostile case `dialog-modal-over-100000-nodes` | no |
| Message channel tests  | `crates/web/tests/message_channel.rs` (M9 feature 9, ADR 0031 section 7: every case of `tools/probes/web-message-channel.json` (10 cases, 106 queries, among them the five queries of `message-channel` in `web-frames.json`: constructors, prototypes and errors, the queue (`onmessage`, `onmessageerror`, `start()`, `addEventListener` alone), the order of port messages against microtasks, timers, window messages and other ports, the missing timer clamp, `close()`, the transfer of ports in `port.postMessage()`, `window.postMessage()` and `structuredClone()`, the errors with Chromium's wording per caller, `MessageEvent` of a port, `MessageEvent.ports` as one frozen array, the limits) with Chromium's values in `message_channel/cases.rs` and `limit_cases.rs` (generated from `swbtools probe --json` output, three equal runs, then `just fmt`; the case `gc` of the probe file needs a collector that Chromium runs when it wants, so the Rust test checks the same rules with `ScriptRuntime::collect`); `SWB_VALUES` and `LIMIT_VALUES` list the 8 departures (no `BroadcastChannel`, no animation frames in the test runtime, no `userActivation`, a timer count that depends on the clock, the limits of 65,536 ports and messages); tests of the registry's lifetime (channels that nobody keeps, an unreferenced pair with listeners and queues, a held port with its partner's listener across collections, a port whose partner travels, ports in a dropped message, ports that travel only in the queues of travelling ports (the sweep; with and without listeners on the partners; 70,000 iterations leave the limits free), the shared budget, a ping-pong beside timers in real time; `crates/web/tests/message_channel_warn.rs`: one warning per episode at the port limit); unit tests of the registry in `crates/web/src/message_port/hub.rs`); hostile cases `message-channel-*` and `message-port-flood-*` (6; limit 10 s) | no |
| JavaScript shell tests | `crates/js/tests/shell.rs` (`swb-js`: output, exit codes, `$262`, `--dump-ast`, limits, `--module` with its file loader and error reports, the test262 runner on a tiny directory of our own, also module tests with a fixture and a negative `resolution` test); `crates/js/src/test262/` unit tests (frontmatter, skip rules, scores) | no |
| Module graph tests     | `crates/js/tests/module_graph.rs` (M10 3a-1, ADR 0034 sections 1, 2 and 6: `Runtime::parse_module`, `load_requested_modules` with an in-memory loader whose answers come now or later, `link`, `evaluate`; each graph runs with and without the GC stress mode and with both kinds of answers, which must agree: the probe values of the cases `cycle`, `live-binding`, `import-call-namespace` (its namespace parts, with `import * as`) and `link-error-external` of `tools/probes/web-module-graph.json`, cycles, live bindings, the dead zone (also through namespaces: `in` reads no binding), star exports and their ambiguity, namespace objects and their internal methods, default exports and their names, `export * as` and its cycles, link errors with their locations and one-line stacks, writes to import bindings in and after the dead zone (case `msg-assign-import`), Chromium's messages for namespace bindings in the dead zone, namespace `defineProperty` and import attribute keys (the cases `msg-*` of the probe file; the `msg-cycle-*` cases differ, see the roadmap backlog), cached evaluation errors, load errors, the order of the hook's requests, answers in any order; robustness with time limits: a chain of 10,000 modules, a chain of 10,000 re-exports, a ring cycle of 10,000, an `export *` mesh of 200 modules, a module with 100,000 export names, `export *` cycles, a mesh that ends at the deadline; the records die with their last reference); `crates/js/tests/module_graph/tla.rs` (M10 3a-2, ADR 0034 section 3 and "3a-2 implementation notes", also in the four modes: the probe orders of the cases `tla-siblings` and `tla-dependency` (engine part: the test settles the awaited promise later; a module evaluated meanwhile runs first), the stack texts of `msg-tla-stack` and `msg-tla-dependency-stack`, the body as an async function (`for await` and `await` in a computed key at the top level), a rejection after an `await` and its propagation to parents and to a second root with the order of the rejections, a synchronous error of a module that ran after an async dependency, cycles with an async module (the cycle root's promise, an importer that waits for the root, a rejecting member), the order of gathered ancestors, a parent in a cycle whose root was rejected (it does not run), an async error cached for a later Evaluate, terminations in the synchronous part of Evaluate, in a resumed body, in an ancestor run from a job and in the first run of an async body; robustness with time limits: a chain of 10,000 modules that each await, 10,000 synchronous modules above one async module, one module with 10,000 async dependencies, 10,000 async parents of a module that rejects and a chain of them, a ring of 10,000 with one async module, a body that never settles); `crates/js/tests/shell.rs` (`module_files_with_top_level_await`: the jobs after Evaluate, a later rejection as an uncaught error, a module that never settles); unit tests in `crates/js/src/module/` (records, the load table and its tokens, ResolveExport and its memo, link error locations, the prologue, cycle roots, cached errors, terminations (also the records after a termination of an async evaluation, and a gathered module that keeps an earlier error), async orders and parents, the order of namespace names); `crates/js/tests/module_graph/dynamic.rs` (M10 3a-3, ADR 0034 section 4 and "3a-3 implementation notes", in the four modes: the referrer of each kind of code (module code, a function of a module called from a script or a job, eval code direct and indirect, a function of `Function` made in a module and in a script, a classic script, code without a script from the host, from a script and from a job, an event handler with and without a Script Record); the option checks of `import()` with Chromium 148's messages (the case `msg-import-call-options`, in a classic script and in a module; the getters of all entries run before the value check); a load, parse, descendant parse, link, evaluation and top-level `await` failure as rejections with the same error object for one module; one namespace per module (also through a static `import * as`); an `import()` that waits for top-level `await`; a module that imports itself (in its body, and the deadlock of `await import(self)`); `import.meta` (case `msg-import-call-meta`: one object per module, null prototype, extensible, the hook's `url`; empty without the hook); without module hooks `import()` and `import.meta` keep the refusal at the same offset; terminations in the evaluation from a job and in the graph load of the answer; a host that keeps no module after its answer (the reaction data is the only reference, with the GC stress mode); robustness with time limits: 100,000 `import()` calls of one specifier (nothing stays after a collection), 10,000 distinct specifiers, an `import()` of the root inside the leaf of a chain of 10,000 modules); unit tests in `crates/js/src/module/dynamic.rs` (a termination at each of 300 steps of the countdown, with answers now and later: every error is a termination, the promise is pending or fulfilled, a new `import()` completes or waits; the referrer of nested code objects); `crates/js/tests/shell.rs` (`dynamic_imports_from_scripts_and_modules`: `import()` relative to a script file and to a module, the root, a missing and an existing file outside the root give the same error, the module type message, `import.meta.url`, an unhandled rejection; the mini test262 runs an `import()` script test); test262 `language/expressions/dynamic-import` and `import.meta`; `crates/js-syntax/src/parser/module_tests.rs` (the offsets of the entries) | no |
| TreeWalker tests       | `crates/web/tests/tree_walker.rs` (M10 feature 9a: every case of `tools/probes/web-tree-walker.json` (25 cases, 105 queries) with Chromium's values in `tree_walker/cases.rs` (`swbtools web-cases`; three equal runs of `swbtools probe --json`, then `just fmt`), each with and without the GC stress mode: the objects and descriptors, the arguments and conversions of `createTreeWalker` and of the `currentNode` setter, the masks over documents, fragments and templates, the seven methods from every node of a fixed tree with 11 sets of filter rules (`MATRIX`), the current node outside the root, filter values, objects and `this`, re-entry and the active flag, filters that remove, move or clone nodes, roots and nodes that move to other documents, shadow trees, and `ariaNotify` (the arguments, the options dictionary, the order of the conversions); departures: an Attr is no node in swb (two queries dropped), and an exception thrown while the filter's result is converted passes unchanged, where Chromium adds the prefix `Failed to execute 'acceptNode' on 'NodeFilter': ` (the query is dropped; the same departure as `NodeIterator`); tests of the collector (root, current node and filter kept across collections), of a chain of 100,000 levels in every direction, of a current node outside the root and of a mask that skips 300,000 nodes); `crates/engine/tests/frames/tree_walker.rs` (the 11 cases of `tools/probes/web-tree-walker-frames.json` with the values in `tests/data/web-tree-walker-frames.json`: realms of the walker, its wrappers and its errors, filters of another realm, a current node in a frame, roots and current nodes that move between documents, a frame that leaves the tree or navigates; `DEPARTURES` lists one row: the realm of the error of a filter without `acceptNode`); hostile cases `tree-walker-*` (8: a million walkers, 100,000 live walkers with filters, a chain of 100,000 levels, 200,000 siblings, filters that change the tree, a filter that makes its own walker, a current node outside the root, a filter that removes its frame; `tools/swbtools/hostile_cases/tree_walker.py`) | no |
| Range tests            | `crates/web/tests/range.rs` (M10 sub-features 9b-1 and 9b-3, ADR 0039: every case of `tools/probes/web-range.json` (67 cases, 118 queries) with Chromium's values in `range/cases.rs` (`swbtools web-cases`; three equal runs of `swbtools probe --json`, the case `range-frames` three more runs after its second query was added, the 5 cases of 9b-3 and `geometry-review` three runs of their own; then `just fmt`), each with and without the GC stress mode: the objects, descriptors and constructors of `AbstractRange`, `StaticRange` and `Range`, boundary points and Chromium's exceptions, `compareBoundaryPoints`, `comparePoint`, `isPointInRange`, `intersectsNode`, `commonAncestorContainer`, `cloneRange`, `toString`, the live updates on a fixed tree with a range before and after every boundary point for 46 kinds of change (`live-*`: removals, insertions, fragments, moves, `textContent`, `innerHTML`, `innerText`, `outerHTML`, `replaceChildren`, `insertAdjacentHTML`, the `CharacterData` methods, `splitText`, `normalize`, adoption by other documents, clones) and `live-more`; the contents operations over all 253 pairs of boundary points of a small tree (`contents-*`: the result, the tree and the range after), their errors, their live range updates (`contents-live`) and mutation records (`contents-records`: Chromium's order of the changes), `createContextualFragment` in 21 contexts with its scripts and custom elements (`contextual-fragment*`); `SWB_VALUES` lists 3 departures (an `Attr` is no node; offsets inside surrogate pairs; no `Range.expand`), `ELSEWHERE` the geometry cases and `range-frames`; tests of the collector (a range keeps a detached subtree), a million ranges made and dropped with 100,000 live ones, a range at the bottom of a chain of 100,000 levels); `crates/engine/tests/frames/range.rs` (the case `range-frames` with its values in `tests/data/web-range-frames.json`: the realm of a range, a range set to the nodes of a frame's document, a range in a detached tree adopted by a frame's document and back; and the cases `geometry`, `geometry-more`, `geometry-frames` and `geometry-review` (a rotated line, an empty preserved line, a collapsed space before a `br`) in the probe's 400x300 viewport, the numbers within 0.5 px: `getClientRects` and `getBoundingClientRect` of text on several lines, inline and block elements, a `br`, hidden content, scroll containers, a scrolled viewport, a transform, preserved white space, an inline block and ranges in a frame); unit tests in `crates/dom/src/ranges/tests.rs` (no registry without ranges, insertions, fragments, removals against the rule for every boundary point, the few and the many search, `replace_data`, `split_text` with and without a parent, `normalize`, moves between arenas, dead entries and the work count, boundary order, a removal far from the ranges in a chain of 200,000 levels) and `crates/dom/src/ranges/contents/tests.rs` (clone, extract and delete with partly contained nodes at both ends, a range in one text node, comments and processing instructions, a doctype in the range, the live range steps of the batched runs against single removals, `insertNode` and its refusals, the checks of `surroundContents`, a range in a chain of 100,000 levels and over 100,000 children, the selection's type after a contents operation, the pieces of the geometry); hostile cases `range-*` (15: a million ranges made and dropped, 100,000 live ranges and removals, 100,000 boundary points in one parent and a loop of insertions that ends at the time limit, a range in a chain of 100,000 levels, ranges among 100,000 sibling text nodes with `splitText` and `normalize`; since the review fixes, one native call with many ranges: `textContent = ''`, a fragment insertion, and `normalize` with one run, with empty text nodes and with 50,000 runs; since 9b-3, `cloneContents` and `extractContents` over 100,000 elements, the contents operations of a range at the bottom of a chain of 100,000 levels, `deleteContents` with 100,000 live ranges in the children, `createContextualFragment` of 2 MB and of 10,000 nested elements, `getClientRects` over 100,000 text nodes; `tools/swbtools/hostile_cases/range.py`) | no |
| Static CSS tests (M13 feature 2a) | `crates/automation/tests/videojs_static.rs` (every `js` query of the 69 cases of `tools/probes/css-videojs-2a.json` against Chromium's values in `tests/data/css-videojs-2a.json`: `swbtools probe --json` three times, equal, then `jq --indent 1 '.cases \| map({(.name): [.results[] \| (.value // null)]}) \| add'`; the cases cover the width of an inline SVG with `height: 100%` in a flex item (the logo), the grammar and computed values of `translate`, `rotate`, `scale`, `box-shadow`, `text-shadow`, `text-wrap` with its longhands, `-webkit-text-stroke` and `-webkit-text-fill-color`, `isolation` and `corner-shape` (each declaration is set on a `div`: `CSS.supports` and the computed value), the boxes of the individual transforms, the line breaks of `text-wrap: auto`, `balance`, `pretty` and `stable` in 213 paragraph and width pairs and of balanced paragraphs with inline boxes, an atomic inline, `text-align: center`, `text-indent`, `<br>`, a shrink-to-fit float, a flex item and a float beside them (`balance-*`, `pretty-inline`), the percentage heights in the content sizes of flex containers (`pct-height-*`), and `white-space` as the shorthand of `white-space-collapse` and `text-wrap-mode` (`ws-*`: the cascade of one element and of two rules, inheritance, all eight combinations, `element.style`, `cssText`, `CSS.supports`, `getComputedStyle`; the boxes of the cases are rounded to 0.1 px); `SWB_ENTRIES` lists the departures); `crates/engine/tests/static_css_pixels.rs` (the pixels of the cases `box-shadow-pixels`, `box-shadow-rounded`, `text-shadow`, `text-stroke`, `text-stroke-limit`, `corner-shape` and `corner-shape-shadow` of `tools/probes/css-videojs-static.json` at the points of the probe, within 3 per channel); unit tests in `crates/layout/src/inline/balance.rs`, `crates/layout/src/static_css_tests.rs`, `crates/paint/src/box_shadow.rs`, `crates/paint/src/corner_shape.rs` and `crates/style/src/properties/effects.rs`; hostile cases `box-shadow-blur-100000`, `box-shadow-10000-on-one-element`, `box-shadow-huge-spread-and-many-boxes`, `text-shadow-large-blur-on-long-text`, `text-wrap-balance-100000-words`, `text-wrap-pretty-and-wide-balance`, `text-wrap-balance-5000-paragraphs`, `corner-shape-extreme-values`, `individual-transforms-extreme-values`, `text-wrap-balance-300-long-paragraphs`, `text-stroke-huge-width-on-long-text` (`tools/swbtools/hostile_cases/static_css.py`) | no |
| Static CSS tests, part 2 (M13 feature 2b, ADR 0046) | `crates/automation/tests/videojs_static.rs`, `probe_cases_2b` (every `js` query of the 26 cases of `tools/probes/css-videojs-2b.json` against Chromium's values in `tests/data/css-videojs-2b.json`, made as for 2a: `swbtools probe --json` three times, equal, then `uv run python` as in `tmp/mkdata.py`, i.e. `{case: [value of each query]}`; the cases cover the computed and `element.style` values of `oklch()`, `oklab()`, `lab()`, `lch()` and `color()` (numbers, rounding, `none`, alpha, out-of-gamut, `currentcolor`, `color-mix()` with such colors) in 16 color properties (`c-*`; all values are compared exactly, except the `color-mix()` rows, whose digits of conversions between spaces have a tolerance of 1e-4 or 5e-4 of the number, `same_2b` and `converts_between_spaces`), the number format (`c-number-format`), the grammar, computed values, inheritance, `cssText` and enumeration of `overscroll-behavior*`, `overflow-anchor`, `-webkit-tap-highlight-color`, `text-size-adjust`, `-webkit-font-smoothing`, `line-break`, `-webkit-line-clamp`, `-webkit-box-orient`, `background-clip` and `-webkit-background-clip`, `font-variant-ligatures`, `-numeric` and `font-variant`, `grid-template-*: subgrid`, the `lh` and `rlh` units (`lh-units`) and `all` (`props-7*`, `all-values`, `all-cssom`), the widths of text with 26 `font-variant` styles in 4 fonts (`variant-widths`), the cascade of `font-variant-numeric` with `var()` (`variant-cascade`) and the line breaks of `line-break` (`line-break-*`, with the min-content widths of `line-break-min-content`); `SWB_ENTRIES` lists the departures: `display: -webkit-box` and `subgrid`); `crates/engine/tests/static_css_pixels.rs`, `colors_and_gradient_tiles_match_chromium` (the `pixels` rows of the cases `color-paint`, `bg-size-max`, `gradient-tiles` and `gradient-many-tiles` of the same file, in `tests/data/css-videojs-2b-pixels.json`, within 3 per channel: 17 color functions painted, the gradient of the player controls (`max(50%, ...)` size at the bottom), tiles from 1 px, positions, repeat and several layers); unit tests in `crates/style/src/parse/color.rs`, `crates/style/src/values/color_mix.rs`, `crates/style/src/values/font_variant.rs` and `crates/paint/src/background.rs` (`gradient_tiling`); hostile cases `lab-1-100-000-distinct-colors`, `gradient-one-pixel-tiles-in-large-boxes`, `gradient-tiles-in-60000-boxes`, `all-unset-in-20000-rules`, `font-variant-many-keywords` (`tools/swbtools/hostile_cases/static_css.py`) | no |
| Static CSS tests, part 3 (M13 feature 2c, ADR 0046) | `tools/probes/css-videojs-2c.json` (8 cases; `swbtools probe --json` three times, equal; the data files are made as for 2b, `tmp/mkdata.py` style: `{case: [value of each result]}` and `{case: [{label, area, points, pixels}]}`). `crates/engine/tests/static_css_pixels.rs`, `text_clip_and_rounded_layers_match_chromium` (the `pixels` rows of `tests/data/css-videojs-2c-pixels.json`: `text-clip` (60 boxes with `background-clip: text`: shadows, strokes, decorations, nested and positioned boxes, effects on children, layers, flex, grid and table content, an inline box), `shimmer-static` (the shimmer of the search dialog at time 0 of its animation, with the three points of the pixel row of `shimmer` in `css-animations.json`: equal; all 4,300 points within 24 of Chromium), `rounded-layers` (17 boxes: gradients, tiled gradients, an image, colors and `text` under rounded corners, with `padding-box` and `content-box` clips, `corner-shape`), `rounded-fractional` and `rounded-fractional-2x` (five rounded boxes at fractional positions; the 2x case is the same page with doubled lengths in Chromium and swb at scale 2, through `--u`); the rows of the selector `div#ID` are dense lines: 1 px scan lines through the 59 boxes of `text-clip` (within 16, wider for `stroke`, `float` and `rot`) and the points at the straight edges of `rounded-fractional` (within 3); a shift of swb's pixels by 1 px must break 50 of the scan lines and 4 of the 5 shimmer rows; in the other rows a point whose neighbors on the sample grid in Chromium's data vary by at most 14 levels is flat and equals Chromium within 2, the others (glyph edges, the curve of a corner) may differ, at most 9 % of the points of a row by more than 3). `crates/automation/tests/videojs_static.rs`, `probe_cases_2c` (the `js` rows of `svg-zero-viewport`, `svg-css-size` and `svg-percent-zero`: the box of a path in an `<svg>` with a viewport of width or height 0, with CSS sizes and `viewBox` values, and of a `rect` with percentages there; numbers within 0.02). `crates/engine/tests/text_clip.rs` (the display list: the mask holds the text of the box and of descendants that paint with it, not positioned boxes or boxes with effects, decorations and strokes in, shadows out, the work bound, the rounded clip groups); unit tests in `raster/tests/mod.rs` (`content_layers_clip_to_the_union_of_their_shapes`), `background.rs` (`clip_boxes_have_inner_radii`) and `layout/src/svg/tests.rs` (`a_viewport_of_size_zero_has_no_view_box_transform`); 6 hostile cases (`text-clip-100001-glyphs`, `text-clip-99000-visible-glyphs`, `text-clip-20000-small-boxes`, `text-clip-nested-250-deep`, `text-clip-nested-250-deep-decorations`, `rounded-boxes-with-many-gradient-tiles`) | no |
| CSS animations, the model (M13 feature 3a, ADR 0044 section 14) | `crates/automation/tests/css_animations.rs`: the `js` rows of `tools/probes/css-animations.json` that need no running animation (`easings` #0, `animation-shorthand`, `spinner-steps` #4 and #5; the list `RUNS_WITHOUT_ANIMATIONS`; the other rows run in feature 3b) against `tests/data/css-animations.json`, and every row of `tools/probes/css-animations-3a.json` (18 cases: the twelve longhands in `element.style`, `getComputedStyle` and `CSS.supports`, the shorthand and its serializations, declaration blocks with lists of different lengths, the `-webkit-` aliases, inheritance and repeated lists, the range of numbers (`number-ranges`), the CSSOM of `@-webkit-keyframes` (`keyframes-cssom`); `keyframes-resolution`, `keyframes-conditions`, `matrix-percent` and the six `registered-*` cases (registered custom properties at 250 and 500 ms: `registered-custom`, four `registered-tl-*` of transform lists, `registered-currentcolor`) read `getKeyframes()` or an animated value and run in 3b (`NEEDS_RUNNING`), `keyframes-rule-members` reads members of `CSSKeyframesRule` that swb does not have (`NOT_IMPLEMENTED`)) against `tests/data/css-animations-3a.json`, with the departures in `SWB_LINES`. The data files are made as for 2a (`swbtools probe --json` three times, then the `jq` filter); `tests/data/css-transitions.json` is stored for feature 5. A row whose expected value is `SKIP_QUERY` (`tests/common`) does not run. Unit tests in `crates/style/src/animation/`: `time.rs` (also the times and numbers of `number-ranges`), `easing/tests.rs` (the 20 easings of `easings` at 13 times, `easing-precision-duration`, `easing-progress-precision`, the before flag, the texts, the easing rows of `number-ranges`, finite outputs), `timing/tests.rs` (`fill-modes`, `iteration-direction`, `hero-reveal`, `spinner-steps`, `marquee`, extreme times), `properties/tests.rs`, `keyframes/tests.rs` (the rules of `keyframes-resolution` and `keyframes-conditions`, the `f64` offsets, the intervals of `easing-in-keyframes`, 100,000 keyframes), `interpolate/tests.rs` (a huge progress), `interpolate/custom/tests.rs` (the registered custom properties of `interp-custom-properties` and the `registered-*` cases: every syntax type, `currentcolor`, about 70 transform-list pairs), `interpolate/color.rs` (exact for the legacy rows) and `interpolate/transform.rs` (the rows of the `interp-*` cases at their seek times, the seven decomposition cases, the four pairs of `matrix-percent`, the nesting bound). Hostile cases `animation-linear-100000-points`, `animation-list-10000-entries`, `animation-100000-keyframes-names`, `animation-steps-huge-counts`, `animation-one-rule-100000-keyframes`, `animation-infinite-numbers` (`tools/swbtools/hostile_cases/animations.py`)
 | no |
| CSS animations, running (M13 feature 3b, ADR 0044 section 15) | `crates/automation/tests/css_animations.rs` since 3b: every `js` row of `tools/probes/css-animations.json` except those that waited for 3c (since 3c only `get-animations-order` waits, in `WAITS`: events, promises, `cancel()`, `finish()`, the interfaces of 3c, `animation-api` queries 0, 2, 9, 11 and 12, `script-overrides` query 2 (`cancel()`), and `get-animations-order`, which lists transitions: feature 5), with the tolerances of ADR 0044 section 12 (`close`: numbers within 1e-5 relative or 1e-4 absolute, color channels within 1, 8-bit alpha; Chromium's `oklab()` results are converted to 8-bit sRGB first, `oklab_as_rgb`); every row of `css-animations-3a.json` except `keyframes-rule-members` and `keyframes-resolution` (`WAITS_3A`: Chromium's `getKeyframes()` gives computed values and its own property order), with the lines of 3D transform functions of `registered-tl-2` and `-3` as departures (`SWB_3D_LINES`); every row of `tools/probes/css-animations-3b.json` (4 cases, Chromium 148, three equal runs: `hero-reveal-pixels-850`, `shimmer-pixels-625`, `shimmer-static-100`, `keyframe-easing-before-flag`; data `tests/data/css-animations-3b.json`); and the pixel tests `hero_reveal_pixels_at_seek_times` (Chromium's pixels at 850 and 2000 ms) and `shimmer_pixels_at_seek_times` (the animated `background-position` paints as the static one; Chromium's glyphs clipped from a gradient differ by up to 12 per channel, animated or not). `crates/engine/tests/animation_frames.rs`: a headless `--settle-ms` of 10 s with an infinite 1 s animation costs about 11 updates (with and without scripts), a layout catches up to the frame grid, a page with running animations is idle, `--animations off`. Unit tests: `style/src/animation/records/tests.rs` (play, pause, seek, relevance, the next time of each kind of record, the step period, the marks, the record limit, released ids), `style/src/cascade/animated_tests.rs` (values over time, implicit keyframes, `!important`, inheritance and `em`, `var()` of an animated registered property, identity while a name stays, `display: none`, `::before`, `--animations off`), `engine/src/document/animations.rs` (IDL names). The Rust tests that compare fixtures with Chromium's references (`replay_page` of `crates/automation/tests/common`, `load_fixture` of `crates/engine/tests/common`) set `Page::set_animations(false)`. Hostile cases `animation-running-10000-elements`, `animation-infinite-30000px-full-page`, `animation-custom-properties-1000-levels`, `animation-record-limit` (the warning of the 100,000 records), `animation-registered-syntax-many-alternatives` (255 alternatives and a value of 10,000 lengths); the review of 3b added `animation-names-50000-on-one-element`, `animation-loop-20000-animations-20000-timers`, `animation-loop-20000-paused-20000-timers` and `animation-get-animations-20000-elements` (the matching of names, the cached next time, the lazy catch-up, `getAnimations()` of one element) | no |
| CSS animations, API, events and frames (M13 feature 3c, ADR 0044 section 16) | `crates/automation/tests/css_animations.rs`: the rows of `css-animations.json` that waited for 3c (the events, `ready` and `finished`, `cancel()`, `finish()`, the script overrides, the interfaces) with the departures in `SWB_ROWS` (`pending` right after the load); `animation_probe_rows_3c`: every row of `tools/probes/css-animations-3c.json` (7 cases, Chromium 148, three equal runs: `promises-base-ui`, `ready-promise`, `finish-and-start-time`, `timeline-time`, `events-pseudo-order`, `animation-event-interface`, `promise-order` (the promise logs of one update are sorted: Chromium's order is not creation order); data `tests/data/css-animations-3c.json`), with one order of events as a departure (`SWB_ROWS_3C`). `crates/engine/tests/animation_frames.rs`: events of a style change without a read of the styles, a paused start and a restart, offscreen animations with painted frames cost only their event times, visible ones every frame, a scroll shows and hides them, an owner inside an `<svg>` paints through the svg box (`an_owner_inside_an_svg_paints_through_the_svg_box`), promises settle in the order of creation in eight runs (`promises_settle_in_the_order_of_creation`), a frame document without scripts leaves no queued events. `crates/engine/tests/frame_outdated.rs`: `running_animations_outdate_the_frames_while_visible`. `crates/engine/tests/frame_oracle.rs`, `animation_frames_are_asked_for_when_pixels_change`: animation sources in virtual time with painted frames (visible, clipped out, inner scroll, SVG, fixed, sticky, `visibility`, `display: contents`, a transform into the viewport; JavaScript off and on): at each step the clock advances, the oracle records whether a frame is outdated, renders and compares the pixels; a frame without a pixel change is counted and allowed, a changed pixel without a frame fails. Unit tests: `style/src/animation/events.rs` (the table of phase changes), `records/tests.rs` (the queue, `cancel()`, `finish()`, `startTime`, the float noise at an iteration end), `visibility.rs` (the reach of properties), `paint/src/animation_bounds.rs`. Hostile cases `animation-end-restart-loop`, `animation-iteration-10000-elements-1ms`, `animation-await-finished-99000`, `animation-cancel-play-loop`, `animation-visibility-10000-offscreen`, `animation-finished-read-10000-infinite`, `animation-svg-owners-10000` | no |
| Animations of scripts (ADR 0044 section 24) | `crates/engine/tests/script_animations.rs`: the cases of `script_animations/errors.js`, `keyframes.js`, `playback.js`, `stack.js` and `transitions.js` (each in `page.html`, in virtual time) must give the values of `chrome159.json`. To measure again: put a case file into `page.html` at `/*CASES*/`, serve it, open it in Chrome in real time (not with a virtual time budget: frames do not run there), and read `results`; the key in the JSON file is `FILE: CASE`. The other tests of the file: no updates for finished, paused and idle animations, the updates of a CSS animation, 100,010 animations, records of collected objects, animations of lost elements and those that a script can still reach, extreme times, an effect that callbacks move between animations, elements that move to another document, 100,000 keyframes. Unit tests: `crates/style/src/animation/records/script/tests.rs`, `crates/style/src/cascade/script_animation_tests.rs`, `script_keyframes.rs`; the late phase of the collector: `crates/js/tests/late_roots.rs` | no |
| Rotation reach (M20 step 7c, ADR 0044 section 22) | Unit tests in `crates/style/src/animation/visibility.rs` (the reach of rotation-only `transform` animations, of what is not one, and of an implicit keyframe over a base) and `crates/paint/src/animation_bounds.rs` (`rotation_bound`: the disc, the matrix, no bound without a similarity). `crates/engine/tests/animation_frames.rs`: my own spinner (a rotating container, absolute layers, clipping halves with a swinging circle) below the fold, in view, at the edge and scrolled; what keeps it visible (a `rotate` property, a scaled or skewed ancestor, a translate animation); the disc's edge at the center and at a corner origin; an absolute owner whose containing block is above the clip, and one whose containing block is the clip; a `display: contents` element with `overflow` and `position` that neither clips nor contains (`an_element_without_a_box_is_no_clip_and_no_containing_block`); a rotation inside a rotation that swings into view and one that cannot, with an absolute and a static outer owner (`a_rotation_inside_a_rotation_counts_with_its_whole_disc`); 3,000 rotating elements, some nested. `frame_outdated.rs`: the spinner (frames only while it can show) and a box whose corner can enter the viewport. `frame_oracle.rs` `rotation_cases` (in `animation_frames_are_asked_for_when_pixels_change`, JavaScript off and on): a box 1 px below the viewport whose corner enters while it turns, a box and a box turning about a corner that cannot reach it, the nested rotations that swing in and that cannot, the spinner in view, below the fold and scrolled. Hostile case `animation-rotation-visibility-11000-offscreen` | no |
| Paint-only frames (M13 feature 4a, ADR 0044 sections 9 and 17) | The check mode of the paint-only path (debug builds; on with `swb_engine::set_restyle_check(true)`, the switch of the restyle check): when the display list of a frame whose layout went through a paint-only refresh is built, `crates/engine/src/document/paint_check.rs` lays out again in full and builds the list from it, then `FragmentTree::first_difference` compares the two trees box by box (geometry, styles, scrollable overflow, scroll size) and the lists item by item; a difference panics with the first differing box or item. `swb_engine::paint_checks()` counts the compared frames. Tests: `crates/engine/tests/paint_only.rs` (hover, script changes, DOM changes that keep the layout and animation ticks on boxes, anonymous boxes, controls, SVG icons, tables with row and column parts and collapsed borders, the body and root backgrounds, pseudo-elements, markers, `details`, `display: contents`, transforms in scroll containers with `getBoundingClientRect` and `scrollWidth`, decorations of ancestors over nested inline, block, float, atomic and absolute boxes, script reads after paint changes (the scroll offset clamped when a transform shrinks the overflow, `elementFromPoint` after a `clip-path` change and on an element with `opacity: 0`), each case with the path it must take, and the cases that must lay out: `transform` and `filter` between `none` and a value, layout properties, animated widths); `crates/engine/tests/paint_only_fixtures.rs` (the videojs fixtures with animations on through 90 frames of 33 ms in virtual time with painted frames, scrolled; the JS one needs `fixtures/js`); `restyle_oracle.rs` (every hover, press and Tab of the page and JS fixtures, videojs among them, now also compares each paint-only frame; `ORACLE_GRID=20x16` makes the grid finer); `css_animations.rs`, `animation_probe_pages_with_the_paint_check` (the queries of the probe pages of `css-animations`, `-3b` and `-3c` at their seek times, each followed by a render); unit tests in `style/src/paint.rs`. Hostile cases `paint-only-color-animation-10000-elements`, `paint-only-inherited-color-100000-text-fragments`, `paint-only-transform-in-1000-scroll-containers`, `paint-only-opacity-toggle-10000-elements`. `--bench` reports `paint_only_changes` (hover steps that took the path), `paint_fallbacks` and `paint_ms_per_change`; the animation stage `paint_only_frames` and `layout_runs` | no |
| Damage rectangles and region raster (M13 feature 4b, ADR 0044 section 18) | The region raster oracle `crates/engine/tests/region_oracle.rs`: a full render into A, a copy B with random parts filled with garbage, `Page::render_regions` on B, B must equal A bit for bit (the first differing pixel and the parts fail the test); the page fixtures (JavaScript off) and the JS fixtures when `fixtures/js` exists, at scales 1 and 1.5 and three scroll offsets, and a generated page of effects (rounded images, shadows, tiled gradients and images, filters, backdrop filters, masks, rotations, skews, inline SVG, a blend mode, a frame, text strokes, dashed rounded borders, outlines, clip paths) at scales 1, 1.5 and 2; `REGION_ROUNDS=N` sets the rounds per configuration (default 12, 40 for the effects page). The damage oracle `crates/engine/tests/common/damage.rs` (`DamageOracle`: each frame drawn with `Page::render_update` into the pixmap of the last one must equal a full render) in `crates/engine/tests/damage_oracle.rs` (the videojs fixtures with animations in virtual time, 130 ticks, scrolled to the marquee and the bars; the hover and press grid on the page and JS fixtures; scrolls of scroll containers; a frame whose document changes; nested frames with an animation and wheel steps; an image that arrives later; the caret and the selection; a new content generation of an image; 19 elements that paint outside their boxes or under strong transforms, hidden and shown at scales 1 and 1.5) and in every step of `frame_oracle.rs`; `animation_probe_pages_with_the_damage_oracle` in `crates/automation/tests/css_animations.rs` (the probe pages of `css-animations`, `-3b`, `-3c` at their seek times). Unit tests in `crates/paint/src/damage/tests.rs` (equal lists, changed items and groups, translations, a new group, the reach of a filter, clips, backdrop boxes, the merge, groups that do not nest, a new generation of an image drawn with the damage, 100,000 items, 10,000 nested groups, groups at every item) and `crates/paint/src/damage/random_pairs.rs` (4,800 random pairs of lists with rectangles, lines, hit regions, backdrop filters, clips, opacity and blend groups, transforms and filters, changed by insertions, removals, wraps, unwraps, copies and swaps; the region raster of the damage over the old raster must equal a full raster; and an opacity group whose bounds change). Hostile cases `damage-one-change-in-100000-items`, `damage-10000-scattered-color-changes`, `damage-large-blur-over-small-change`, `damage-many-backdrop-filters`, `damage-kind-change-every-item` (`tools/swbtools/hostile_cases/damage.py`, through `--bench 1`). `--bench` reports `render` in the hover and animation stages (raster and diff times, frames by kind, pixels) | no |
| Scroll shift (ADR 0044 section 23) | `crates/engine/tests/scroll_oracle.rs`: after each scroll step the frame of `Page::render_update` must equal a full render within the tolerance of section 23, and a least number of steps must move the kept pixels (`DamageOracle::scrolled_frames`): pages of boxes (text, images, rounded borders, transforms, gradients, clips, filters), of groups with fixed and sticky boxes, backdrop filters and frames, with DOM changes in the same frame, by `scrollTo`, the wheel and keys, at scales 1, 1.25, 1.5 and 2; eight page fixtures at scales 1, 1.25 and 2. `crates/paint/src/damage/scroll/tests.rs`: 2,000 random pairs of lists with a scroll. `gui/compose.rs` `a_kept_window_buffer_gets_the_rows_that_changed` has a wheel step. `--bench` reports `scroll` (with damage) and `scroll_full` | no |
| Raster cache and composited groups (M13 feature 4c, ADR 0044 section 19) | The damage oracle (`DamageOracle`, so every session of `damage_oracle.rs` and `frame_oracle.rs`) and `animation_probe_pages_with_the_damage_oracle` also render each frame without the raster caches (`Page::set_raster_cache(false)`) and compare it bit for bit with the full render that uses them. `damage_oracle.rs`: `composited_groups_of_running_animations` (a reveal of a rounded box with an SVG image, a backdrop filter and a spinning box inside, a scale animation past 2, an animation that ends on its held step, a paused one, a hover and a wheel step, at scales 1 and 1.5) `the_frame_after_a_composited_animation_is_the_static_render`, `a_sticky_box_inside_a_composited_group` (the viewport part of the layer key, scales 1 and 1.5) and `the_delay_of_an_animation_is_the_static_render`. `css_animations.rs`: `hero_reveal_pixels_while_the_reveal_runs` (the probe page `hero-reveal-pixels-850` with the reveal running in virtual time: the box's inside equals Chromium's sample, and differences from the static frame are only on the box's edges, at most 450 pixels by at most 80 levels). Unit tests in `crates/paint/src/raster/cache.rs` (the key parts, the second miss, the LRU and the limits), `raster/tests/cache.rs` (a kept coverage and a composited layer give the pixels of a raster without the cache, also in a region raster; the budgets; a layer made after an earlier skip is not kept; the switch), `raster/coverage.rs` (coverage 255 and 0 for every premultiplied pixel in tiny-skia; the product equals `apply_mask`), `raster/composite.rs` (the gathered blend), `raster/composited.rs` (the layer scale, the own opacity group), and `gui/compose.rs` (`a_kept_window_buffer_gets_the_rows_that_changed`: a buffer given only the changed rows equals a full write). Hostile cases `cache-many-composited-groups`, `cache-one-huge-composited-group`, `cache-many-rounded-clips-over-a-changing-area`, `cache-layer-content-changes-every-frame` (`tools/swbtools/hostile_cases/raster_cache.py`, through `--bench 1`); `--bench` reports `raster_cache` | no |
| CSS transitions (M13 feature 5, ADR 0044 section 20) | `crates/automation/tests/css_transitions.rs`: every `js` row of `tools/probes/css-transitions.json` (42 cases; `outline-offset-values` added in feature 5; 17 in its fix round: the children of transitioning and animated parents (`inherit-*`), the shadow tree, shorthands and `all`, lists with negative delays, `::marker`, reads of other elements, the API after the end and after `cancel()`, a `calc()` with 0 parts; 6 in the second fix round: shared siblings and parents, pseudo-elements of an element with text children, a long animation of the parent), and `shadow_roots_list_the_animations_of_their_trees` (nested shadow trees) against `tests/data/css-transitions.json` (three equal runs of `swbtools probe --json`, then the `jq` of `css_animations.rs`), with the tolerances of section 12 (`tests/common/animation_values.rs`, shared with `css_animations.rs`); `WAITS` holds rows 1 to 3 of `interpolate-size` (the interpolation is not done), `EITHER` a pair of cancel events that Chromium gives in either order, `SWB_ROWS` the departures (`getKeyframes()` of a transition, no replay after `cancel()`). `crates/style/src/cascade/transition_tests.rs`: the start rules, reversal, cancels, discrete cases, composite order, events, the values of every transitionable longhand through `value_of`, `put_value` and the scratch styles; `kept_style_tests.rs`: the style kept for the children of an element (style sharing, cleanup, headless frames). `crates/engine/tests/damage_oracle.rs` (`transitions_of_hovers_and_class_changes`), `paint_only.rs` (`transitions_of_colors_stay_paint_only`), `videojs_transitions.rs` (the hover transitions of the JS fixture). Hostile cases: `tools/swbtools/hostile_cases/transitions.py`. | no |
| Selection tests        | `crates/web/tests/selection.rs` (M10 sub-features 9b-2 and 9b-3, ADR 0039 section 3: the cases of `tools/probes/web-selection.json` (32 cases; 24 measured for 9b-1, 7 added in 9b-2 for `containsNode`, the script's selection while a text control has the focus and the clicks into frames, 1 in 9b-3 for `deleteFromDocument` and the contents operations of the selection's range, each with three equal runs) that need no layout, frames or input, with Chromium's values in `selection/cases.rs` (`swbtools web-cases` from the merged runs, without the three pixel cases), each with and without the GC stress mode: the objects and descriptors, `addRange`, `removeRange`, `collapse`, `extend`, `setBaseAndExtent`, `selectAllChildren`, the errors, the selection kept live by DOM changes, the timing and coalescing of `selectionchange`; `SWB_VALUES` lists the departures (absent `getComposedRanges`, `modify`, `ShadowRoot.getSelection`; a selection from the document into a shadow tree collapses at the focus), `ELSEWHERE` the queries that the engine runs); `crates/automation/tests/selection.rs` (every case without pixel queries in the engine, with its input steps and the values in `tests/data/web-selection.json`: the rendered text of `toString`, the user's click, drag, double click, Shift+click, Ctrl+A and click below the content as ranges, `selectstart`, a script's change during a drag, text controls that own the selection, frames, `containsNode` over the caret positions; the event logs of the cases with input steps compare as sets, because Chromium handles input before the `selectionchange` task; `DEPARTURES` adds a double click 0.01 px inside a space and the user's selection in a shadow tree); `crates/engine/tests/selection_paint.rs` (the three paint cases against Chromium's pixels, the repaint after a script's change and after a change of the selection's range object, the copy of a script's selection, the user's drag as a live range that data changes and removals move, select all without scripts); unit tests in `crates/dom/src/ranges/tests.rs` (the selection's own entries, the steps, the reported changes, the entry kept after its object went, a script's change of the selection's range, a range that leaves the tree, text control ownership) and `crates/engine/src/selection.rs` (keys of boundary points, spaces around a control); hostile cases `selection-*` (3: a million `addRange`/`removeAllRanges` and a million `collapse` calls, a `selectionchange` listener that changes the selection at every event, a selection over 100,000 text nodes painted and copied; `tools/swbtools/hostile_cases/selection.py`) | no |
| NodeIterator tests     | `crates/web/tests/node_iterator.rs` (M9 feature 15a, ADR 0028 "Feature 15a": every case of `tools/probes/web-node-iterator.json` (41 cases, 104 queries) with Chromium's values in `node_iterator/cases.rs` (`swbtools web-cases`, `tools/swbtools/web_cases.py`; three equal runs of `swbtools probe --json`, then `just fmt`): the objects and descriptors of `NodeFilter` and `NodeIterator`, the arguments and conversions, each `SHOW_*` mask over documents, elements, fragments, detached subtrees and templates, `nextNode` and `previousNode` in many orders, the filter's results, `this`, errors and re-entry, the pre-removing steps for each way a node leaves (`remove`, `removeChild`, `replaceChild`, `replaceWith`, `innerHTML`, `outerHTML`, `textContent`, `innerText`, `replaceChildren`, `normalize`, moves with `appendChild`, `insertBefore`, `before`, `after`, `append`, `adoptNode`, a fragment's children) on a fixed tree, and on every tree of up to five nodes (every node, pointer before and after), roots that move to other documents, the parser's moves (adoption agency, foster parenting), DOMPurify's loops; `SWB_VALUES` lists the 6 departures with reasons; tests of the collector (an iterator with no other reference to its root, a moved reference across collections), 1,000,000 iterators made and dropped, 100,000 live iterators); `crates/engine/tests/frames/node_iterator.rs` (the 15 cases of `tools/probes/web-node-iterator-frames.json` with the values in `tests/data/web-node-iterator-frames.json`: realms of the iterator, its wrappers and its errors, filters of another realm, a removal in a frame, roots and nodes that move between documents, a frame that leaves the tree or navigates, a filter that removes its own frame, and (the fix round) a reference or a candidate that moves to a frame, a parser document or a `createHTMLDocument` document (3 equal runs: the reference stays the reference, `nextNode` returns it in its new document), a filter that moves the root to another document (the accepted node is the reference, the walk goes on in the new document) and a root that moves while the reference is outside its tree; `DEPARTURES` lists one row); unit tests in `crates/dom/src/iterator/tests.rs` (the rule of the steps, the index against the scan of the pointers, moves between arenas, pointers that leave for another arena and come back, a candidate in another arena, work counting, a removal far from the pointers that does not walk their ancestors, the entries of dead iterators, a chain of 200,000 levels); `crates/web/tests/node_iterator.rs` also holds Chromium's values for a filter that catches the error of its own nested call (`NESTED_CATCH_CHROMIUM`: Chromium's walk ends there; a longer form of the page crashes its renderer); hostile cases `node-iterator-*` (8) | no |
| JavaScript engine tests | `Intl` against Chromium 159: `crates/js/tests/intl_chromium.rs` with `data/intl-*.tsv` (expression, tab, result), hostile cases in `intl_hostile.rs`; `crates/js/tests/vm.rs` (scripts and their expected output, compared with Node.js 22), `vm_limits.rs` (limits, termination, the time limit), `gc.rs` (the collector, roots, weak tables, accounting), `limits.rs` (the heap limit, no-GC regions, kind payloads), `objects.rs` (shapes, elements, the internal methods), with `tests/common/`. Each case runs with and without `HeapConfig::stress` (a collection at every safepoint) and fails if a collection finds a stale root. Front end: unit tests in `crates/js-syntax/src/`, `js-text` and `js-regexp`; regular expressions: `crates/js-regexp/tests/` (see "Regular expression tests") and the `RegExp` built-in: `crates/js/tests/builtins_regexp.rs`, `regexp_hostile.rs` (see "RegExp built-in tests"); `Proxy`: `builtins_proxy.rs`, `proxy_hostile.rs` (see "Proxy tests"); the weak collections: `builtins_weak.rs`, `weak.rs`, `weak_hostile.rs` (see "Weak collection tests"); `BigInt`: `builtins_bigint.rs`, `bigint_hostile.rs` (see "BigInt tests"); `ArrayBuffer` and `DataView`: `builtins_binary.rs`, `binary_hostile.rs` (see "ArrayBuffer and DataView tests"); the typed arrays: `builtins_typed.rs`, `typed_hostile.rs` (see "Typed array tests"); `Date`: `builtins_date.rs`, `date_hostile.rs` (see "Date tests"); `Intl`: `builtins_intl.rs` (see "Intl tests"); unit tests of the Python generators in `tools/tests/test_js_unicode_tables.py`, `test_js_time_zone_names.py` and `test_js_intl_data.py` | no |
| test262 (ratchet)      | `crates/js/test262/` (`subset.txt`, `scores.json`; parse-only mode: `parse-skip.txt`, `parse-scores.json`); `just test262`, `just test262 --parse-only`, not part of `just check` | no |
| Automation API tests   | `crates/automation/tests/headless.rs`; the engine's input as DOM events against Chromium's values: `crates/automation/tests/real_input.rs` (cases of `tools/probes/web-input-real.json`), the simple dialogs, `print()` and `navigator.clipboard`: `crates/automation/tests/window_dialogs.rs` (cases of `tools/probes/web-window-dialogs.json`, M8 feature 11c2, ADR 0028 section 13), forms from scripts: `crates/automation/tests/forms_script.rs` (cases of `tools/probes/web-forms-script.json` and `web-forms-selection.json`), the small DOM gaps of M9 feature 1: `crates/automation/tests/small_gaps.rs` (cases of `tools/probes/web-small-gaps.json`), the gaps of openstreetmap.org (M12 feature 2): `crates/automation/tests/osm_gaps.rs` (cases of `tools/probes/web-osm-gaps.json`; the hostile cases in `crates/web/tests/osm_gaps_limits.rs`), and the Ars Technica features: `crates/automation/tests/ars_technica.rs` (local fixture; with M9 feature 2 also its `document.write` requests), and the BBC features: `crates/automation/tests/bbc.rs` (local fixture; M9 feature 8; the links of the side menu: `bbc_menu_*`), the nesting of links, buttons and labels: `crates/automation/tests/nested_activation.rs` (see its row), page zoom (M24 step 3, ADR 0063): `crates/automation/tests/zoom.rs` (window cases of `tools/probes/zoom-chromium.json`; see "Probe page zoom"); Python client: `tools/tests/test_automation.py` | no |
| Web API binding tests  | `crates/web/tests/bindings.rs` (the glue of the test IDL), `crates/web/tests/lazy_interfaces.rs` (the glue of the browser's IDL), unit tests in `crates/web/src/bindings/`; the generator: unit tests in `crates/webidl/src/`, the freshness test `crates/webidl/tests/freshness.rs` (see "Web API bindings") | no |
| DOM change tests       | `crates/engine/tests/dom_changes.rs` (the change API of the engine, `Page::change_dom`: inserted and removed style sheets, attribute and text changes, removed elements, changed image sources; the parse in steps with JavaScript on renders as the parse without pauses) | no |
| BBC link tests         | `crates/engine/tests/bbc_links.rs` (target 5: links that wrap blocks, the logo link with an inline SVG, chevron links, links in the open `details` menu, the `:hover` rules of the BBC style sheet) | no |
| `fetch()` page tests   | `crates/engine/tests/fetch_api.rs` (M8 feature 10a, ADR 0028 section 12: CORS, credentials, preflights, redirects, abort and the limits, with a simulated server and the values of `tools/probes/web-fetch-cors.json`) | no |
| JavaScript setting tests | `crates/engine/tests/javascript_setting.rs` (ADR 0028 section 15: the setting applies to the next document; `<noscript>`, `@media (scripting)`, video controls and `<canvas>` with and without scripting) | no |
| Cookie and storage page tests | `crates/engine/tests/script_storage.rs` (M8 feature 8b: `HttpOnly` cookies, the cookies of later requests, storage across the documents of a page, the jar of a replayed fixture; the probes `web-cookies.json` and `web-storage.json` have the values for the script side) | no |
| Deep nesting test      | `crates/layout/tests/deep_nesting.rs` (documents nested beyond the box depth limit lay out and drop on a 2 MiB stack) | no |
| Bundled fonts.conf test | `crates/text/tests/fontconfig_bundled.rs` (system mode with `fixtures/fonts/fonts.conf` picks the fonts of directory mode with the bundled map; runs itself again in a child process with `FONTCONFIG_FILE`) | no |
| Engine.IO polling tests (M16 step 2d, ADR 0028 "Implementation notes (M16 step 2d)") | `crates/engine/tests/engineio_polling.rs`: a local Engine.IO v4 server over HTTP long polling (a `Fetcher` with the open packet and its `sid`, a GET that waits for a packet or the ping interval, a POST of packets, a ping and its pong; the exchange of Chromium against the real 1.fm server, `out/m16-s2d/chromium-visit2-polling.json`) and three tests: a page that makes the XHR calls of Engine.IO's polling transport (the messages in order, a held GET answered later, the pong), the 1.fm page's own Socket.IO client with `transports: ["polling"]` (needs the local fixture `fixtures/js/onefm-chilloutlounge`; prints `skipped` without it), and the same client with the page's `["websocket", "polling"]` (no request and `connect_error` `websocket error`, as in Chromium's replay: the socket fails at once and the client does not go on to polling; M27 step 2, ADR 0072). No network | no |
| `WebSocket` tests (M27 step 2, ADR 0072) | `crates/automation/tests/websocket_probe.rs`: the 31 cases of `tools/probes/websocket.json` (a talk, binary types and `send()` values, `bufferedAmount`, large messages, the close from both sides and its codes, handshake failures, subprotocols, a server that never answers, TCP ends, 13 kinds of invalid frame, fragments, pings, the order of events, the handshake request and its cookies, `Set-Cookie` of the answer, extensions, cross-origin, the rules for URLs and subprotocols, the errors of the calls, blocked ports, a worker, `terminate()`, a removed frame, a reload) run in swb against the simulated probe server of `tests/common/probe_site.rs`; the sockets of the cases are served by `tests/common/probe_socket.rs` (a Rust version of `probe_socket.py`: the same `socket` keys, actions and `socket` object in `__log`, on `127.0.0.1`; the fetcher of the page has `SocketDialer::to_address`, so every `ws:` URL of the case goes to that port, and a case with sockets has a cookie jar), and each query is compared with Chromium 148's value (`crates/engine/tests/data/websocket.json`: `uv run --project tools swbtools probe --json tools/probes/websocket.json`, two runs equal apart from ports and the case folder). Systematic changes (`case-N` is `case`; no `permessage-deflate` offer in the log) and the rows of `DEPARTURES` (a JSON pointer into the value, swb's value, the reason: a host with a space, a server that answers with `permessage-deflate`, the close frame that `tungstenite` sends for the codes 1005 and 999 and for bad UTF-8 in a close frame). `crates/engine/tests/sockets.rs` (real network path against a server on `127.0.0.1` with `NetworkFetcher`: a talk, a worker, the end of sockets with their document, a navigation, the collector and the drop of the page, a page that does not read, a replay (the socket fails in a task, the same order of events four times), an open socket and the virtual clock, 1,000 constructors and a full queue, `ws:` from an `https:` page); unit tests in `crates/net/src/websocket/` (`tests.rs`: frames, large messages, a ping inside a message, many pings, a page that does not read, the limits, slow servers, refused handshakes, the proxy tunnel, TLS with a test certificate and both sides sending at once, cookies of the handshake and `SameSite`, a page that goes, the ends that a server can give; `head.rs`, `dial.rs` (bad ports), `shared.rs` (the inbox, the budgets, the close)) and `crates/web/src/web_socket.rs`. Hostile cases `sockets-*` (`hostile_cases/sockets.py`, 8 cases: 10,000 constructors in a page and in a worker, 1 GiB of `send()`, a flood that nobody reads and one that the page keeps, 100 handshakes that never answer, two open/close storms) | no |
| `EventSource` and `BroadcastChannel` tests (M27 step 3, ADR 0072 sections 8 to 10) | `crates/automation/tests/event_source_probe.rs`: the 18 cases of `tools/probes/event-source.json` (the stream format, reconnection with `Last-Event-ID`, the end on 18 statuses and types, CORS and cookies, the object, a worker, a removed frame) and `broadcast_probe.rs`: the 19 cases of `tools/probes/broadcast-channel.json` (names, order, the structured clone, frames, a sandbox, workers) run in swb against the simulated probe server of `tests/common/probe_site.rs`, which now has the `answers` (per request), `parts` (with delays, through `Fetcher::fetch_stream`), `hold_ms` and `cut` keys, the `origin`, `cookie` and `answer` fields of `__log` and a cookie jar for cases with `answers`; each query is compared with Chromium 148's value (`crates/engine/tests/data/event-source.json` and `broadcast-channel.json`: `uv run --project tools swbtools probe --json tools/probes/NAME.json`, two runs equal apart from ports and the case folder). `DEPARTURES`: a removed frame (Chromium fires one `error`), the geometry interfaces in the structured clone, a lone surrogate in a name. `crates/engine/tests/sockets.rs` has the real network path: reconnection with `Last-Event-ID`, failures, the collector (a listener keeps an object), documents, a worker and a terminate, the limit of streams, a replay and the virtual clock, channels between a document, a frame, a worker and a sandbox, other pages, 20,000 channels, a window without a document. Unit tests: `crates/web/src/event_source.rs` (the parser in parts of any size, ids, the shared long id, the 64 MiB limit), `crates/web/src/mime.rs`, `crates/net/src/cors.rs` (no preflight for `event_stream`), `message_port/` (the channels). Hostile cases `event-streams-*` (`hostile_cases/event_streams.py`, 6 cases: 1,000 constructors, `retry: 100` against a server that ends at once, short events after a long `id`, one endless line, 100,000 channels, a storm between a document and 8 workers; the server mode `event_streams` of `hostile.py`) | no |
| GPU process tests (M23 step 5a2, ADR 0060 section 11) | `crates/swb/tests/gpu_process_hostile.rs` (raw-socket hostile messages), `crates/swb/tests/gpu_process.rs` (the real `swb --gpu-process` on llvmpipe: contexts, draws, reads, presents, resizes, `preserveDrawingBuffer`, driver errors, a bad record, a crash, a hang, the end with the browser, the wrong binaries), `gpu_process_shaders.rs` (the driver test of ADR 0061 section 7), `gpu_process_state.rs` (the records of M23 step 5b1: clears with clear values, masks and the scissor box across a present, `clearBuffer*`, blending, the depth and stencil tests, culling, an instanced draw, a vertex array object, buffer ranges, `getBufferSubData`, an upload over 64 MiB), `gpu_process_framebuffers.rs` (the records of M23 step 5b3: a multisampled renderbuffer resolved with a blit and read back, blits from the drawing buffer with and without `antialias` and into it, a layer of a 2D array texture as a color attachment, the zeros of a new renderbuffer, query results before the `Completed` of their flush, query records against the rules lose their context), `gpu_process_compressed.rs` (ADR 0181 section 2: the extensions that `Ready` names, compressed images and storage, bad compressed commands that each lose their context only), `gpu_process_pixel_buffers.rs` (ADR 0181 section 3: a pack into a buffer and uploads from one, transfers past the buffer that each lose their context only, packed bytes as the indices of a draw), `gpu_process_transform_feedback.rs` (ADR 0181 section 4: a capture with a pause and the count of its primitives, commands that break a rule of a capture and each lose their context only, captured bytes as the indices of a draw), `gpu_process_flag.rs` (the command line, also in `just check`); the host against a fake GPU process in `crates/gpu-ipc/src/host/tests.rs` (in `just check`). See "The GPU process (M23 step 5a2)" | no |
| Measurement probes     | Probe files in `tools/probes/` whose Chromium values went into tests or code and that no test reads at run time (run them with `swbtools probe`): `aspect-ratio.json` (the `aspect-ratio` property in block, flex, grid and inline-block boxes), `details.json`, `details-2.json` and `details-marker.json` (the `details` and `summary` boxes, the marker), `flex-auto-margins.json` (auto margins of flex items), `glyph-positions.json` (letter spacing, subpixel columns), `grid-button.json` (buttons as grid containers and items), `host-sizes-auto.json` (cases `host-*`: `:host`, `:host()` and `:host-context()`; `auto-box-*`: the box of an image with `sizes=auto`; `contain-*`: flex items with `contain`), `inline-svg.json` (inline `<svg>` sizes, baselines and descendants), `svg-symbol.json` (M12 feature 3b: `use` of a `symbol` as a viewport, `var()` in presentation attributes, the pins of the OSM sprite, `z-index` of flex and grid items, `appearance: none` on selects; `--with-swb` compares), `web-cookies.json` and `web-storage.json` (the script side of cookies and Web Storage), `web-embedding.json` (interface objects and brand checks of the embedding API), `web-fetch.json` (`Headers`, `Request`, `Response`, abort), `web-fonts-2.json` (variable font settings and font descriptors), `web-scripting.json` (the scripting flag: `noscript`, `@media (scripting)`), `wikipedia-widths.json` (M24 step 4c: `multicol-refs-w*`, Wikipedia's references with `column-width: 30em` at container widths 700 to 1500 px, 2 columns in Chromium from 878.4 px; `fit-mid-item-w*`, a line that starts inside a text item and fits to 1/64 px; M24 step 4d: `lh-x*`, 66 line heights at six scales, and `mp-x*`, margins and paddings at six scales; `--with-swb` compares, with `--tolerance 0.001`. The `lh-x*` pages are 49,000 px high, where an `f32` step is 0.004 px, so only short pages compare exactly: keep new probe pages below about 10,000 px) | no |

`cargo test` needs no network, no Python and no Chromium. Python and
Chromium are needed only to capture fixtures, to regenerate the expected
files, and to compare swb with Chromium (`compare`).

The Python tools are in `tools/` (package `swbtools`).

## Setup

- Python 3.13 and [uv](https://docs.astral.sh/uv/).
- `cd tools && uv sync` installs the dependencies into `tools/.venv`.
- Playwright is pinned to 1.60.0. It uses Chromium revision 1223
  (Chromium 148.0.7778.96, the `chromium-headless-shell` build). If the
  browser is not in `~/.cache/ms-playwright/`, run
  `cd tools && uv run playwright install chromium`.

When you upgrade Playwright, the Chromium version changes. Regenerate all
references and layout test expectations in the same commit, and check the
scores. Playwright starts Chromium with `--disable-features=` and a list that
includes `ThirdPartyStoragePartitioning`; `CHROMIUM_ARGS` in
`tools/swbtools/browser.py` repeats the list without that feature (a later switch
replaces the earlier), so that a third-party frame has storage of its own as in
Chromium (M9 feature 14b). Check the list again when you upgrade Playwright.

## Commands

Run the tools with `just` from the repository root, or with
`uv run swbtools ...` in `tools/`. `uv run swbtools <command> --help` shows
all options. `-v` (before the command) prints progress, `-vv` debug output.

| just                         | swbtools                               | What it does |
|------------------------------|----------------------------------------|--------------|
| `just capture URL NAME`      | `capture URL NAME`                     | Downloads a page into `fixtures/pages/NAME/`. |
| `just capture URL NAME --js` | `capture --js URL NAME [--steps FILE [--max-responses N] [--pause-ms MS]] [--hls-all]` | Downloads a page with JavaScript on into `fixtures/js/NAME/` (local only; see "Capture with JavaScript on"); with `--steps` the live page also runs the step groups of FILE and the fixture gets their responses (see "Capture with step groups"); with `--hls-all` the capture also fetches every URI of the recorded HLS playlists (see "The videojs.org player"). |
| `just js-survey [NAME...]`   | `js-survey NAME... \| --all [--runs N] [--webgl NAME]` | Replays `fixtures/js/NAME` in Chromium with JavaScript on and measures what the scripts do (see "Survey the scripts of a page"). |
| `just capture-missing NAME`  | `capture-missing NAME`                 | Adds only the responses that the fixture does not have. |
| `just substitute NAME...`    | `substitute NAME... [--check]`         | Replaces photos with placeholders and non-free fonts with free ones in a fixture (see "Substitute copyrighted content"). |
| `just reference [NAME...]`   | `reference NAME... \| --all [--scale Z [--width-only]]` | Writes Chromium's `reference/boxes.json` and `reference/screenshot.png`. |
| `just tools reference --js NAME...` | `reference --js NAME... \| --all` | Writes Chromium's output with JavaScript on for `fixtures/js/NAME` into `out/js-reference/NAME/` (local only; see "Compare with JavaScript on"). |
| `just tools replay NAME --steps FILE --record EXPR` | `replay NAME --steps FILE --record EXPR [--setup FILE] [--out FILE] [--pause-ms MS] [--screenshots DIR] [--pixels FILE --pixels-out FILE] [--init-script FILE] [--console-out FILE] [--missing-out FILE] [--chromium-arg=ARG]... [--webgl NAME] [--animations on\|off] [--slow RULE]... [--init-eval JS]...` | Replays `fixtures/js/NAME` in Chromium as `reference --js` does, runs the step groups of FILE and writes the value of EXPR after the load and after each group as a JSON list; with `--screenshots` also a screenshot of the viewport after each, with `--pixels` the colors at named points after the named groups (see "Automation tests"); `--init-script` runs a script in every frame before the page's scripts, `--console-out` writes the console of all frames, one line per message, and `--missing-out` the URLs that the fixture lacked per record (`[{"label": "load" or the group name, "missing": [...]}, ...]`); `--chromium-arg=FLAG` (repeatable) adds a flag to Chromium's launch, for example `--chromium-arg=--disable-3d-apis` (no WebGL); `--animations on` leaves the page's animations and transitions running and takes the screenshots with `animations: "allow"` (default `off`: the kill sheet after the load); `--slow RULE` (repeatable) makes the answers to some requests late and `--init-eval JS` (repeatable) adds script text before `--init-script` (see "The videojs.org player"); an uncaught exception is a line `exception  :0  MESSAGE` in the `--console-out` file. |
| `just compare [NAME...]`     | `compare NAME... \| --all [--scale Z [--width-only]]` | Runs swb on fixtures and compares with the references. `just` builds swb first. With `--scale` at a device scale (a page zoom) against the references of that scale (see "Compare swb with Chromium"). |
| `just compare NAME --full-page`    | `compare NAME --full-page`       | Also compares the full-page screenshots and lists the differing regions (see "Compare swb with Chromium"). |
| `just compare NAME --click SEL` | `compare NAME --click SELECTOR` | Compares the page after clicking the first element of SELECTOR in both browsers (repeatable). |
| `just compare --js NAME...`  | `compare --js NAME...`                 | Runs swb with JavaScript on over `fixtures/js/NAME` and compares with `out/js-reference/NAME/` (see "Compare with JavaScript on"). |
| `just update-scores`         | `compare --all --update-scores`        | Also writes the scores to `fixtures/scores.json`. |
| `just layout-refs [NAME...]` | `layout-refs [NAME...]`                | Writes `tests/layout/NAME.boxes.json` with Chromium. |
| `just perf [NAME...]`        | `perf [NAME...] [--runs N] [--js]`     | Times swb's pipeline stages and the interaction (hover, scroll) per fixture; with `--js` the fixtures of `fixtures/js/` with JavaScript on ([performance.md](performance.md)). |
| `uv run --project tools swbtools gui-pointer-lock` | `gui-pointer-lock [--swb PATH] [--json]` | Drives pointer lock in the GUI on a private Xvfb (see "GUI pointer lock"). |
| `uv run --project tools swbtools gui-zoom` | `gui-zoom [--swb PATH] [--json] [--robust [--case NAME]...]` | Drives page zoom in the GUI on a private Xvfb (see "GUI page zoom"). |
| `uv run --project tools swbtools gui-voxel` | `gui-voxel [--swb PATH] [--renderer llvmpipe\|default] [--json]` | Plays the voxel game in the GUI of a `webgl` build on a private Xvfb (see "GUI voxel game"). |
| `just tools gui-latency NAME` | `gui-latency NAME [--js] [--trace T] [--window WxH] [--json] [--log FILE] [--urls]` | Plays an input trace into the GUI on a private Xvfb and reports the input latency (see "GUI input latency"). Also `--url URL` for a live page. |
| `just tools measure [NAME...]` | `measure [NAME...]`                  | Measures the Chromium behaviour that some of swb's data comes from (see "Measure Chromium behaviour"). `font-size-sweep` runs only when named. |
| `just probe FILE...`         | `probe FILE... [--case NAME]... [--with-swb] [--tolerance PX] [--json] [--chromium-arg=FLAG]... [--shots-dir DIR] [--webgl NAME]` | Asks Chromium (and with `--with-swb`, swb) about the cases of JSON files: boxes, line fragments, computed styles, JS values, ink and the colors at points (`pixels`); cases with `"javascript": true` run their scripts (see "Probe Chromium behaviour"). |
| `just tools media-cpu FILE...` | `media-cpu FILE... [--window WxH] [--seconds N] [--out FILE]` | Chromium's CPU and memory while a media file plays, is paused and has ended (see "Media: test files, real files and probes"). |
| `just tools media-fixture FIXTURE URL FILE` | `media-fixture FIXTURE URL FILE [--content-type TYPE]` | Records a media file as one whole response (status 200) to `GET URL` in a fixture directory; `capture` cannot record media. swb's replay answers `Range` requests from it (see "Media: test files, real files and probes"). |
| `just hostile [NAME...]`     | `hostile [NAME...] [--swb PATH] [--list] [--keep] [--media] [--webgl-build] [--zoom Z]` | Runs swb on the hostile-page set and checks time and memory limits (see "Hostile-page set"). `just` builds swb first. |
| `just wpt [SET...]` | `wpt [SET...] [--scope window\|worker] [--chromium] [--diff] [--update] [--dir DIR] [--swb PATH]` | Runs a subset of the web platform tests in swb and compares the pass counts with `tools/wpt/scores.json` (see "The APIs of M22 and the web platform tests"). `just` builds swb and fetches the tests once. |
| `just webgl-cts-record` | `webgl-cts record [--dir DIR] [--out FILE]` | Records the shader compiles and links of the 60 pages of `conformance2/glsl3` of the Khronos WebGL conformance suite in Chromium (SwiftShader and llvmpipe) into `crates/glsl/tests/data/khronos-glsl3.json` (see "Khronos GLSL ES 3.00 verdicts (M23 step 4a)"). `just` clones the suite once. |
| `just glsl-scores [--update] [--list]` |                     | Scores `swb-glsl`'s compile and link verdicts and its reflection against Chromium's on the recorded Khronos shaders (`cargo test -p swb-glsl --test khronos`); `--update` writes `crates/glsl/tests/data/khronos-glsl3-scores.json` (see "The conformance score of the shader checker"). |
| `just check-webgl`           |                                        | Every check of a WebGL commit (with `just check`): clippy with the WebGL features, cargo-deny, the WebGL tests on llvmpipe, the WebGL hostile cases (`just lint-webgl`, `just test-webgl`, `just hostile-webgl`; see "The GPU process (M23 step 5a2)"). Needs EGL and Mesa's llvmpipe; fails with the name of what is missing. |
| `just hostile-webgl [NAME...]` | `hostile --webgl-build [NAME...] --swb target/debug/swb` | Runs the WebGL hostile cases with the WebGL build of the tests; the GPU process runs on llvmpipe (see "Hostile-page set", "WebGL builds of the set"). |
| `just build-full`, `just run-full [ARGS]` |                        | The release binary with every optional feature: `--all-features` of the crate `swb` (today `media` and `webgl`), so that a new feature of `swb` is in it without a change of the recipes. FFmpeg first (`just ffmpeg`). The binary is `target/release/swb`, which the next `just build` or `just run` replaces. |
| `just lint-full`             |                                        | Clippy of the workspace with every feature of `swb` (read from `cargo metadata`), so that the optional features also build together. Part of `just check-media`. |
| `just bindings`              |                                        | Regenerates the binding glue from the IDL files with `swb-webidl` (see "Web API bindings"). |
| `just test262 [ARGS]`        |                                        | Runs the test262 subset in `swb-js` and compares the pass counts with `crates/js/test262/scores.json`; `--parse-only` runs only the front end over `test/language/`, `test/built-ins/` and `test/annexB/` against `parse-scores.json` (see "JavaScript engine tools"). |
| `just jsdiff FILE...`        | `jsdiff FILE...`                       | Runs files in `swb-js` and in Node.js and diffs stdout and the uncaught error. |
| `just jsbench [DIR]`         | `jsbench [DIR] [--runs N]`             | The engine's benchmark programs against `node --jitless`; for a directory of scripts also lexing, parse and compile ([performance.md](performance.md)). |
| `just tools list`            | `list`                                 | Lists the fixtures, their entry counts and sizes. |
| `just tools linebreaks`      | `linebreaks [--out DIR]`               | Measures Chromium's line break opportunities into `crates/text/tests/linebreak/` (see below). |
| `just tools linebreak-tables` | `linebreak-tables`                    | Writes `crates/text/src/linebreak/tables.rs` from the UCD and `latin1.txt`. |
| `just tools js-intl-data` | `js-intl-data` | Writes `crates/js/src/intl/data.rs` (the locale data of `Intl` for en-US and en-GB: the Gregorian calendar patterns and names, the short zone names, the symbols, currencies, currency fraction digits and units of numbers, the relative-time patterns, 280 zone aliases) from CLDR 48 (`common/main/en.xml`, `en_001.xml`, `en_GB.xml`, `root.xml`, `metaZones.xml`, `supplementalData.xml` (the fraction digits of currencies), `bcp47/timezone.xml`, downloaded like the zone names). The module is `#[rustfmt::skip]`. |
| `crates/js/data/gen-intl-pack.py`, `measure-intl.js` | `python3 -I gen-intl-pack.py ...` | Write `crates/js/src/intl/cldr.pack`, the data of `Intl` for the other languages, from CLDR and a measurement in Chromium (ADR 0166 section 3 has the steps). |
| `just tools js-time-zone-names` | `js-time-zone-names`             | Writes `crates/js/src/date/zone_names_data.rs` (the long English time zone names: the standard and daylight names of 191 metazones, three zone names, the metazone of each of 573 zone names with the aliases) from CLDR 48 (`common/main/en.xml`, `common/supplemental/metaZones.xml`, `common/bcp47/timezone.xml`, from `https://unicode.org/Public/cldr/48/cldr-common-48.zip`, downloaded into `out/cldr/48/`). `just fmt` formats the file. |
| `just tools khronos-registry` | `khronos-registry`                  | Writes `crates/gl-ffi/tests/data/khronos-commands.txt`, the extract of the Khronos API registry that the declaration test of `swb-gl-ffi` reads (see "The EGL and OpenGL ES boundary (M23 step 5a1)"). Downloads `egl.xml` and `gl.xml` at the pinned commits into `out/khronos/COMMIT/` once. |
| `just tools js-unicode-tables` | `js-unicode-tables`                  | Writes `crates/js-text/src/unicode/tables.rs` (ID_Start, ID_Continue, Zs), `case_tables.rs` (case mapping, case folding, Cased, Case_Ignorable), `norm_tables.rs` (combining classes, decompositions, compositions, quick check), `property_names.rs` (the names and aliases of the properties of `\p{...}`) and `property_data.rs` (their code point sets and the emoji strings, `js_property_sets.py`) from the UCD 17.0.0; downloads `UnicodeData.txt`, `SpecialCasing.txt`, `CaseFolding.txt`, `DerivedCoreProperties.txt`, `DerivedNormalizationProps.txt`, `PropertyAliases.txt`, `PropertyValueAliases.txt`, `DerivedGeneralCategory.txt`, `Scripts.txt`, `ScriptExtensions.txt`, `PropList.txt`, `DerivedBinaryProperties.txt`, `emoji-data.txt`, `emoji-sequences.txt` and `emoji-zwj-sequences.txt` (the last two from the `emoji/` directory of 17.0.0) into `out/ucd/17.0.0/`. The generator checks its case runs against the source mappings. The generated files are formatted by `just fmt` (the committed `case_tables.rs`, `norm_tables.rs` and `property_names.rs` differ from the raw output only in formatting; `property_data.rs` is stable under `rustfmt`). |
| `just tools-check`           |                                        | ruff lint, ruff format check and pytest of `tools/`. |
| `just tools-fmt`             |                                        | Formats `tools/` and applies safe lint fixes. |
| `just snapshot DIR`          |                                        | Writes swb's rendering of all fixtures and layout tests to `DIR` (`tools/snapshot.sh`; no Python packages, no Chromium). |

`reference`, `layout-refs` and `probe` wait for `document.fonts.ready`
before they read boxes or take screenshots, so that web fonts are loaded.

Options:

- `capture --force`: replace an existing fixture (deletes its manifest,
  `files/`, `fixture.json` and `reference/`).
- `capture --with-swb` / `--no-swb`: record swb's requests too, or not.
  Default: use swb if the binary exists (with `--js`: do not use it).
- `capture --js`: JavaScript on; the fixture goes to `fixtures/js/NAME/`.
- `--swb PATH` (`capture`, `capture-missing`, `compare`, `perf`, `probe`): the
  swb binary. Default: the
  `SWB` environment variable, then `target/release/swb`, then
  `target/debug/swb`.
- `--system-fonts` (`capture`, `reference`, `layout-refs`): use the
  machine's fonts instead of the bundled test fonts. Do not commit output
  made with it.
- `compare --tolerance PX` (default 2), `compare --threshold N` (default 32),
  `compare --no-run` (compare the swb output that is already in
  `out/compare/NAME/`; useful to look at a report again or to test the tool;
  with `--full-page` or `--click` it also reuses Chromium's live capture there).
- `just compare` passes its arguments to a shell without quotes. A selector
  that contains a space or one of `#>[]:*()'"` needs a second level of
  quotes: `just compare bbc --click "'details > summary'"`,
  `just compare bbc --click "'#menu'"`.
- `reference --js`, `compare --js`: the fixtures of `fixtures/js/` with
  JavaScript on (`--all` means all of them). `compare --js` writes
  `out/compare/js-NAME/`, and `--update-scores` writes `out/js-scores.json`,
  never `fixtures/scores.json`. Not allowed with `--full-page` or `--click`.
- `compare --full-page`: also take full-page screenshots in both browsers and
  compare them (score, differing regions).
- `compare --click SELECTOR` (repeatable, applied in order): compare the page
  after the clicks. The output files get a state suffix. Not allowed with
  `--update-scores`.

The environment variable `SWB_ROOT` sets the repository root for the tools.
Normally they find it themselves.

## Files

### Page fixture

```
fixtures/pages/<name>/
  manifest.json      recorded responses (format: crates/net/src/fixture/mod.rs)
  files/             response bodies, named by SHA-256
  fixture.json       capture metadata
  reference/
    boxes.json       Chromium box dump (format below)
    screenshot.png   Chromium screenshot of the first viewport
```

The manifest format is specified in the module documentation of
`swb_net::fixture` (`crates/net/src/fixture/mod.rs`). The Python writer
produces byte-identical files: the same entry order, JSON formatting, body
file names and stored headers. Tests in `tools/tests/test_manifest.py` check
this against the expected file of the Rust test `manifest_format_is_exact`.

An entry has an optional `request_body` (the first 16 hex digits of the
SHA-256 of the request body) for two requests with the same method and URL
and different bodies that need different answers (two `POST`s to one query
endpoint). Both writers add it only to such a group; an entry without it
matches any body, and a request is first matched against the entries that have
it. An empty body counts as no body. Any value other than 16 lowercase hex
digits (or `null`) makes the manifest invalid in both readers. Rules:
`crates/net/src/fixture/mod.rs`, "Matching". Chromium's replay
(`Fixture.lookup`, `Replayer`), swb's `ReplayFetcher` and both recorders use
it.

`fixture.json`:

```json
{
  "url": "https://senko.net/",
  "captured": "2026-10-02T12:44:02Z",
  "viewport": [1280, 800],
  "chromium": "148.0.7778.96"
}
```

- `url`: the captured URL as Chromium serialized it, with the fragment of
  the URL that was given to `capture` (Playwright's request URLs have none,
  and a page's scripts can read it: a map's `#map=16/45.8/15.9`). It is the
  URL of the first request of a redirect chain. `reference` and `compare`
  load this URL. The manifest's entry URLs have no fragments.
- `captured`: capture time, UTC, ISO 8601.
- `viewport`: viewport size in CSS px.
- `chromium`: the Chromium version used for the capture.
- `javascript` (optional): `true` for a fixture in `fixtures/js/`.
- `replay_patterns` (optional, a list of strings): URL patterns for requests
  that the fixture lacks. In Python replay, a request that is not in the
  manifest and matches a pattern gets the response of a recorded URL that
  matches the same pattern. `*` matches one path segment (one or more
  characters other than `/`, `?` and `#`), the rest is literal, the whole URL
  must match, and the method must be the same. Of several recorded URLs
  the one with the greatest URL gets served, with numbers compared as
  numbers. Use it for a segment that changes with time. Example: Craigslist
  requests `https://www.craigslist.org/static/d/<N>/www/manifest.js` with
  `N = floor(Date.now() / 300000)`, and the local `craigslist-posting`
  fixture has `"replay_patterns":
  ["https://www.craigslist.org/static/d/*/www/manifest.js"]`. The rule
  applies to `reference --js`, `js-survey` and the other Chromium replays
  (`Fixture.lookup`), not to `capture` (which needs exact matches to record).
  swb's Rust replay reads the key too (`ReplayFetcher`, feature 10a of M8;
  the same rule, `fixture::pattern_matches` and `natural_cmp`), so a fixture
  needs no alias entries for such a URL. Both replays also add CORS headers
  to the responses of requests with an `Origin` header and answer
  preflights (ADR 0028 section 12; see "Request interception").
- `request_body_ignore` (optional, M20 step 1a): `[{"url": REGEX, "keys": [NAME, ...]}]`. For a request whose
  URL matches REGEX (`re.search`), the request body hash leaves out the JSON members named in `keys` (any
  depth; a gzip body is decompressed first). For a body with a time stamp that changes in each visit.
  The Python tools and swb's `ReplayFetcher` apply it (M20 step 6a); `RecordingFetcher` hashes the plain
  body. One rule, two implementations (`manifest.BodyIgnore.normalize`, `crates/net/src/fixture/body_hash.rs`),
  tested with the same vectors (`crates/net/testdata/body_ignore_vectors.json`; see "The `request_body_ignore`
  rule" below).

### Box dump

Chromium (`reference`, `layout-refs`) and swb (`--dump-boxes FILE`) write
this format. `compare` and the Rust layout tests read it.

```json
{
  "url": "https://senko.net/",
  "viewport": [1280, 800],
  "elements": [
    {"tag": "html", "rect": [0.0, 0.0, 1280.0, 878.55], "parent": null},
    {"tag": "head", "rect": null, "parent": 0}
  ]
}
```

- `url`: the URL that was loaded (the requested URL, before redirects). For
  layout tests: the file path relative to the repository root.
- `viewport`: `[width, height]` in CSS px. Integers or floats.
- `elements`: every element of the document in tree order: exactly the
  order of `document.querySelectorAll('*')`. Template contents are not
  included (they are not in the document tree).
  - `tag`: the local name in lowercase. Readers lowercase it again, so
    `clipPath` and `clippath` are equal.
  - `rect`: `[x, y, width, height]` of the element's border box in CSS px,
    in document coordinates (relative to the top left of the document, not
    of the viewport), rounded to 2 decimals (halves away from zero). If the
    element has several boxes (an inline element split over lines), the
    union (bounding box) of all of them. `null` if the element has no box.
  - `parent` (optional): the index of the parent element in `elements`,
    `null` for the root. Chromium dumps have it. `compare` uses it from the
    Chromium dump for the `relative` score and for element paths. swb
    writes it too. Readers must accept dumps without it.

The elements with a box are the elements whose `getClientRects()` is not
empty. In Chromium this includes some cases that need attention:

- `<br>` has a box of width 0 (the content area of its parent's font).
  Empty inline elements have a box of width 0. An inline element around a
  block-level child has a box as wide as its containing block (Chromium's
  block-in-inline).
- `display: none` elements and their descendants, `display: contents`
  elements, `<head>` and its content, `<wbr>`, `<template>`, `<input
  type=hidden>`, `<audio>` without `controls`, `<option>` and `<optgroup>`
  of a drop-down `<select>`, SVG `<defs>` and gradients have no box.
- `visibility: hidden` elements have a box.
- `<col>` and `<colgroup>` have a box (the area of their cells).
- SVG shapes, `<g>` and `<text>` have their bounding box.
- The content of a closed `<details>` element has boxes (Chromium
  implements the closed state with `content-visibility: hidden`).
- `<area>` has an empty box at the position of its map's image (or 0, 0).
- An `<img>` that failed to load and has no `alt` text has a 0×0 box; with
  `alt` text it is an inline box with the text.
- `<noscript>` content is parsed and displayed (JavaScript is disabled).

The writer puts one element per line, so diffs stay small. Readers accept
any JSON formatting.

### Scores

`fixtures/scores.json`:

```json
{
  "senko-net": {
    "geometry": 0.8123,
    "pixels": 0.9012,
    "relative": 0.9301,
    "size": 0.8501
  }
}
```

Keys are sorted, the indent is 2 spaces, and the file ends with a newline.
Values are rounded **down** to 4 decimals, so the stored value is never
higher than the exact value. A Rust test reads this file and fails if a
fixture's geometry score is lower than the stored value.

### Layout tests

`tests/layout/<name>.html` is a small HTML document that tests one feature.
`tests/layout/<name>.boxes.json` is its box dump from Chromium (viewport
800×600). Both are committed. The Rust test
(`crates/engine/tests/layout_refs.rs`) loads the HTML in swb and compares
the boxes with a tolerance of 1 px. Every layout test must pass, except the
ones listed in `tests/layout/known-failures.txt` (one name per line, `#`
comments allowed). A listed test that passes fails the run, so that the list
stays current.

An element with a `data-scroll="X Y"` attribute is scrolled to that offset
before the boxes are read, in Chromium (`swbtools layout-refs`) and in swb
(the Rust test), in tree order. The boxes of its content then show the
offset; a large offset (`data-scroll="9999 9999"`) tests that the scroll
range (the scrollable overflow) matches Chromium's.

The fixture ratchet test is `crates/engine/tests/fixture_scores.rs`. It
loads each fixture in `fixtures/scores.json` from its manifest and fails if
the geometry score is lower than the stored value (minus 0.002, because its
tag-sequence diff can pair elements differently from the Python tool).

To check the browser user interface without a display, render the whole
window (toolbar included) to a PNG:
`swb --headless --with-chrome --screenshot out.png --size 1100x700 URL`.

## Chromium settings

All Chromium runs (`capture`, `reference`, `layout-refs`) use the same
settings (`tools/swbtools/browser.py`):

- Headless shell, viewport 1280×800 for pages and 800×600 for layout tests,
  device scale factor 1.
- JavaScript disabled for `capture`, `reference` and `layout-refs`
  (`java_script_enabled=False`), so that the page equals what swb draws
  with JavaScript off. Playwright's `evaluate` still works: the tools use it to read
  boxes and to scroll. Only `capture --js`, `js-survey`, `reference --js`
  and the probe cases with `"javascript": true` turn JavaScript on
  (`new_context(javascript=True)`). `reference --js` also fixes the start
  time of the page clock (see "Compare with JavaScript on").
- Locale `en-US`, `prefers-color-scheme: light`,
  `prefers-reduced-motion: no-preference`, service workers blocked.
  Playwright's headless defaults give `hover: hover` and `pointer: fine`,
  and `scripting: none` matches because JavaScript is disabled. These are
  the values that swb's media queries use.
- Scrollbars are hidden (Playwright's headless default), so the layout
  viewport is the full 1280 px. swb has no scrollbar in its layout either.
- Before the tool reads the boxes and takes the screenshot, it turns off CSS
  animations and transitions (`animation: none; transition: none` in a
  constructed stylesheet, so that no element is added). Every element then
  has its base style, as in swb with `--animations off`, which the tools
pass (see "Animations in the references"). The
  screenshot hides the text caret.

### Fonts

By default Chromium uses only the bundled test fonts in `fixtures/fonts/`,
the same fonts as swb's `--test-fonts` (`FontContext::for_tests()`). Results
then do not depend on the fonts of the machine.

The tools set `FONTCONFIG_FILE` for Chromium to a generated file,
`out/fontconfig/fonts.conf`. It includes `fixtures/fonts/fonts.conf` (the
fonts and the family rules) and adds rendering settings:

```xml
<match target="font">
  <edit name="antialias" mode="assign"><bool>true</bool></edit>
  <edit name="hinting" mode="assign"><bool>false</bool></edit>
  <edit name="hintstyle" mode="assign"><const>hintnone</const></edit>
  <edit name="rgba" mode="assign"><const>none</const></edit>
  <edit name="embeddedbitmap" mode="assign"><bool>false</bool></edit>
</match>
```

Reasons, from measurements with Chromium 148 (the width of the same text in
Liberation Sans 16 px):

| Setup                                                   | Width       |
|---------------------------------------------------------|-------------|
| `fonts.conf` alone (fontconfig default: full hinting)   | 260 (whole pixels) |
| `fonts.conf` + `hintslight` or `hintnone`               | 262.328125  |
| System fonts (Arial, Debian default `hintslight`)       | 262.328125  |

With full hinting, Chromium rounds each glyph advance to whole pixels, so
text widths differ from the unrounded advances that swb computes. With
slight hinting or no hinting, the advances are linear (not rounded). Slight
hinting and no hinting give the same geometry; they differ only in the
glyph pixels. swb draws unhinted outlines, so the tools choose no hinting,
which gives smaller pixel differences. Grayscale anti-aliasing (`rgba
none`) matches swb.

Chromium command-line switches (`CHROMIUM_ARGS`):

- `--font-render-hinting=none`: without it, the headless shell still
  hints the advances of fallback glyphs (for example a `★` from DejaVu
  Sans: 14 instead of 14.34375), even with the settings above.
- `--disable-lcd-text`: grayscale anti-aliasing (no subpixel colors).
- `--force-color-profile=srgb`: plain sRGB output, no color management
  differences between machines.

Note: when no family of a `font-family` list exists, Chromium uses its
standard font, which is serif ("Times New Roman", here Liberation Serif),
not sans-serif. The test `test_layout_dump_uses_the_bundled_fonts` in
`tools/tests/test_chromium.py` checks this.

### Request interception

`capture`, `capture-missing` and `reference` intercept every request with
the Chrome DevTools Protocol `Fetch` domain (`tools/swbtools/routing.py`),
not with Playwright's `page.route`. Playwright calls a route handler only
for the first URL of a redirect chain, and the browser then fetches the
redirect target from the network. With `Fetch`, every hop pauses, so the
tools record each hop and serve each hop from the fixture.

Chromium gets the same response headers in capture and in replay: the
stored headers (`content-type`, `location`) and CORS headers. The fixture
does not store CORS headers, and swb's replay is to add the same ones
(ADR 0028 section 12). Without them Chromium would block cross-origin fonts
and requests from scripts.

- A request without an `Origin` header (a request in `no-cors` mode: images,
  classic scripts, stylesheets) gets `Access-Control-Allow-Origin: *`.
- A request with an `Origin` header (a CORS-mode request: web fonts,
  `fetch`, `XMLHttpRequest`, `crossorigin` elements, module scripts) gets
  `Access-Control-Allow-Origin: <that origin>`,
  `Access-Control-Allow-Credentials: true`, `Vary: Origin` and
  `Access-Control-Expose-Headers` with the names of the stored headers.
  `*` would fail a request with the `include` credentials mode.
- A CORS preflight (`OPTIONS` with `Access-Control-Request-Method`) is
  answered by the tool with `204`, in replay and in capture: it is never
  fetched from the network and never recorded. The answer allows the
  requested origin (with credentials), method and headers.

A module script is a CORS-mode request (M9 feature 7): the manifest of
`fixtures/js/bbc` keeps only the `content-type` of
`https://gn-web-assets.api.bbc.com/ngas/latest/dotcom-bootstrap.js`, which
comes from another origin than the page, and Chromium's replay serves it
with `Access-Control-Allow-Origin: https://www.bbc.com` because the request
has an `Origin` header. swb's replay follows the same rule: the module
request of another origin carries `Origin` (Fetch's CORS tainting), and
`ReplayFetcher` answers it as above, so the module loads in both replays and
no change of the fixtures is needed. A same-origin module request has the
`Origin` header in Chromium and none in swb (Fetch's rule for a `GET`); both
replays serve it. `swbtools -v replay` logs each served request (`served GET
URL`) and `RUST_LOG=swb_net=debug` makes swb log the same, to compare the
requests of the two browsers.

**The `Fetch` domain pauses preflights.** Measured with Chromium 148 and a
page at `https://a.test/` (all `.test` names never resolve, so a request that
escaped the interception would fail) that runs
`fetch('https://b.test/data', {credentials: 'include', headers: {'X-Custom':
'1'}})`: `Fetch.requestPaused` fires for the document, then for
`OPTIONS https://b.test/data` (resource type `XHR`, with `Origin`,
`Access-Control-Request-Method: GET` and `Access-Control-Request-Headers:
x-custom`), then for the `GET`. Answering the `OPTIONS` with
`Fetch.fulfillRequest` (204) lets the `GET` proceed; the page gets the body.
So no other mechanism is needed.

In replay, a request for a URL that is not in the fixture (and that no
`replay_patterns` rule serves) fails, and the tool logs the URL.

## Workflows

### Capture a new target page

1. Add the URL to `docs/targets.md` with a fixture name.
2. Build swb (`just build`), so that the capture also records the resources
   that swb requests. Without the binary, only Chromium's requests are
   recorded.
3. `just capture https://example.com/page example-page`
4. `just substitute example-page` (see "Substitute copyrighted content"
   below). The repository is public: do not commit a fixture before this
   step.
5. `just reference example-page`
6. Check the fixture size (`just tools list`). Keep fixtures small: only
   the target page and its direct resources.
7. Look at `fixtures/pages/example-page/reference/screenshot.png`.
8. `just compare example-page`, then `just update-scores`.
9. Commit the fixture, the reference and `fixtures/scores.json`.

What `capture` does:

1. Chromium loads the URL from the network, scrolls down the whole page (so
   that lazy images load) and waits until the network is idle. The tool
   records every response, including each redirect hop, and passes it to
   the page.
2. If swb exists: `swb --headless --record fixtures/pages/<name> <url>`.
   swb's `RecordingFetcher` merges into the manifest. It replaces entries
   for URLs that it fetches again, so a dynamic page can get a newer HTML.
3. If swb ran: Chromium loads the page again. It gets known URLs from the
   fixture and fetches only missing URLs from the network. So the fixture
   has everything that Chromium needs for the final HTML.
4. Body files that no entry uses are deleted.

### Capture with JavaScript on

`just capture URL NAME --js` (`capture --js URL NAME`) captures a page as
above, with these differences:

- Chromium runs the page's scripts. `fixture.json` gets
  `"javascript": true`. Readers that do not know the field ignore it.
- The fixture goes to `fixtures/js/NAME/`, not `fixtures/pages/NAME/`. The
  directory is git-ignored and **never committed**: the fixture contains the
  sites' scripts, which are commercial code, and the repository is public.
  Exceptions (ground rules, 2026-12-04): the fixtures of the targets whose
  scripts may be committed, each named in `.gitignore` with a `!` line
  (`senko-clock` and `super-on-and-off-road`, the racing game, with its
  attribution; later the strategy game). `substitute` does not apply to it.
  `reference`, `compare` and the other commands do not see it (they list
  `fixtures/pages/`).
- `--no-writes` (M18) fails every request that is not `GET`, `HEAD` or
  `OPTIONS` and logs it: for a page that sends scores to a live server. `--allow-write REGEX` (M20; repeatable) lets the
  requests whose `METHOD URL` matches through (a query service that reads with `POST`);
  `--body-ignore 'URLREGEX=KEY,KEY'` leaves JSON members with time stamps out of the request body hash
  (`request_body_ignore` in `fixture.json`; the Python replays only). See "The YouTube watch page (M20 step 1a)".
- swb recording is off unless `--with-swb` is given (swb runs no scripts).
- Scripts can keep the network busy for ever (ads, analytics), and a page can
  grow while the tool scrolls. The scroll stops after 60 steps, the wait for
  network idle after the scroll is capped at 15 s, and the log (level
  `warning`) lists the requests that were still pending.
- The recording has the responses of one run. Scripts that request URLs with
  random or time-based parts (timestamps, session ids) get other URLs in
  replay, and replay fails them. A segment that counts up with time can be
  served by a `replay_patterns` rule of `fixture.json` (see "Page fixture").
- Cross-origin requests from scripts work in the capture and in the replay:
  the tool answers CORS preflights itself and reflects the request's
  origin (see "Request interception").

### Capture with step groups

`capture --js URL NAME --steps FILE` loads the page as above and then runs
the step groups of FILE in the live page, recording every response of the
load and of the steps. FILE has the format of `replay --steps` (a list of
groups, each a list of steps or `{"name": ..., "steps": [...]}`) and runs with
the same code (`probe.run_steps`, pause `--pause-ms` after each step, 300 ms
by default). After each group the tool pauses 500 ms and waits for network
idle (at most 10 s), so that the responses of the group are recorded before
the next group starts, and it writes the manifest (a checkpoint). Use it for a
page whose interaction calls services (search, routing, a feature query) or
loads tiles: replay then has the answers for the steps.

- Why a full capture and not "add the missing responses": a service can check
  a token of the page against the session cookie of the same visit. The
  fixture stores no cookies, so a page served from an old fixture sends
  a token that the live server rejects. `Recorder` fetches with
  `context.request`, which shares the cookies of the browser context, so
  the `Set-Cookie` of one response reaches the later requests of the capture
  (tested with a local server in `tools/tests/test_capture_steps.py`).
- Safety for the live servers: `--max-responses N` (default 1000 with
  `--steps`) caps the fetches from the network; after N, new requests fail
  and the tool warns. Run the full step file once; fix a failure and run
  again, but keep the number of live runs small. Tests never fetch from live
  servers. No retries, no loops.
- A `GET` whose URL got a 2xx response earlier in the same capture is served
  from that response and not fetched again (`Recorder(reuse_get=True)`,
  logged as "repeated GET requests served from the first response"). The
  fixture keeps one response per URL, and a page that moves over a map asks
  for the same tiles again: the served responses have no cache headers, so the
  browser cache does not help, and the first OSM capture sent 269 requests for
  138 tile URLs. Without `--steps` the capture is as before.
- A step that fails (a selector that matches nothing) ends its group and is
  logged with a warning; the next group runs, so that one wrong selector does
  not waste a live run. `replay` of the same file then fails at the same
  step: fix the file.
- The log (`-v`, level `warning`) lists the number of responses per host,
  the statuses that are not 2xx or 3xx, the requests that failed or were
  refused by the limit, and the groups that failed.
- Request bodies: two requests with the same method and URL and different
  bodies are recorded as separate entries (`request_body`, see "Page
  fixture").
- `--steps` needs `--js` and does not go with `--with-swb`.

`tools/osm_zagreb_records.py` (M12) is the example: the step groups for the
OpenStreetMap map of Zagreb (`steps` writes the steps files and the record
expression `window.__o()` into `crates/automation/tests/data`) and the data of
the exit test `crates/automation/tests/osm_zagreb.rs`. There are two
sequences (`--sequence`): `full` (the files `osm-zagreb-*`) and
`no-transport` (`osm-zagreb-nt-*`: without the group `layer transport map`,
which breaks the tile layer in Chromium without WebGL). The commands, in
order, per sequence:

1. `steps`: the steps files and `osm-zagreb.js`.
2. `records`: three Chromium replays without WebGL
   (`--chromium-arg=--disable-3d-apis`) with a screenshot after the load and
   each group; writes the records (with the rectangles of the visible
   elements of the items 3 to 12), the URLs that the fixture lacks per group
   (Matomo query masked) and the console messages and uncaught exceptions of
   the page (per message the smallest and the largest number of times in a
   run). Exits with status 1 if the runs differ in a record or in the missing
   URLs. The runs, logs and screenshots go to `--work/SEQUENCE`. A run takes
   about 5 minutes (real time: the waits of the steps).
3. `points`: the pixel points and the colors at them, from the screenshots
   of the three runs and the records, never from swb: per group the fixed
   parts of the page, points inside the rectangles of the record, flat points
   next to a color edge in the map and the sidebar, and a coarse grid; each
   point is one color in a 7 x 7 square in all three runs and lies in no
   thumbnail of the layer list (the thumbnails need WebGL). Exception: the
   "ink" points, the core pixel of a glyph (the "(i)" icons, the map
   controls, the close buttons, the corner of the share textarea; see
   `INK_RECTS`), which may lie over a thumbnail: a glyph has no flat square,
   and its core pixel does not depend on the content behind it.
4. `swb` and `pixel-diff` (below): the departures of swb. `swb` runs the
   steps in swb and compares the records; `pixel-diff` lists the pixel points
   where swb's screenshots differ from Chromium's colors. The departures file
   of the test (`osm-zagreb-departures.json`, `-nt-departures.json`) gets one
   entry per cause.

The second example is `crates/automation/tests/data/videojs-steps.json` (M13
feature 1; the front page of videojs.org, `fixtures/js/videojs`): seven groups
for the hover, focus and script transitions of the page: hovers over the
header links (`hover nav links`), four `Tab` presses (`focus links by
keyboard`), the player's controls before play (`hover player controls`), the
appearance menu (open, Dark, System, Escape), two wheel scrolls that bring
the bars into view, three that reach the end of the page, and three notches
without a gap at the end (the spring). The capture was
`just capture --js --force --steps crates/automation/tests/data/videojs-steps.json https://videojs.org/ videojs`
(275 responses; the steps add the prefetches that Astro makes on hover
and focus: `/blog`, `/docs/guides/installation/react`, `DocSearchModal.*.js`,
a style sheet). `swbtools replay videojs --steps FILE --record EXPR` runs
them in Chromium with animations off (the page's own state records are equal
in swb and Chromium, docs/videojs-diagnosis.md); `swb --steps` runs the same
groups flattened. `tools/videojs_records.py` (M13 feature 6) writes the data
of the exit test `crates/automation/tests/videojs.rs` with the same commands
as the OSM script (`steps`, `records`, `points`, `summary`, `swb`,
`pixel-diff`; shared code in `tools/swbtools/exit_records.py`) for two
sequences of its own (`values`, `events`), with `replay --animations on`.

`summary` prints a table of the records. After a change of the steps or of
the record expression, run all of `steps`, `records` and `points` again.

Feature 1b of M12 added the `swb` command (the report is
`docs/osm-diagnosis.md`). It had a second command, `stub`, that made a copy of
the fixture with a `Worker` stub to look past `new Worker`; feature 2 of M12
gave swb a `Worker` stand-in and removed `stub` (the local fixture
`osm-zagreb-stub` is no longer needed):

- `swb [--sequence S] [--fixture NAME] [--groups N] [--skip N...] [--work DIR]
  [--chromium FILE] [--binary FILE]` (default fixture `osm-zagreb`) runs the step groups
  in swb: one `swb --headless --js` run (the
  options of `compare --js`: `--now` from the capture time, `--virtual-time`,
  `--settle-ms 1500`) with the steps of all groups, a `record` step and a
  `screenshot` step after the load and after each group, and a pause of 300
  ms after each step (the pause of `replay`). The step runner takes
  Playwright's `:visible` (a non-empty bounding box and `visibility` not
  `hidden`) and `>> nth=N` (M12 feature 4), so the step file runs as it is.
  The tool compares each record with Chromium's (default
  `crates/automation/tests/data/osm-zagreb-chromium.json`, or `--chromium`) and writes `swb-records.json`,
  `swb-diff.json` (the differing fields per record, objects opened to two
  levels), `swb-times.json` (wall time per record), `swb-groups.json` (the
  log lines of each group), `swb-log.txt` and `swb-shots/` into
  `DIR/SEQUENCE` (`--work`, default `out/osm-zagreb`). A step
  that fails ends the run (swb stops at the first failing step); `--skip`
  leaves out the steps of groups (they still get a record), to look past a
  group that breaks the page. `--groups N` runs the first N groups. The whole
  run of the 60 groups takes 5 to 10 s.
- `pixel-diff [--sequence S] [--out DIR] [--work DIR]` (M12 feature 4) lists
  the pixel points of the test (`osm-zagreb-pixel-points.json`) where the
  screenshots of the `swb` run differ from Chromium's colors
  (`osm-zagreb-pixels.json`) by more than 12 in a channel (the tolerance of
  the test), per group, and writes `pixel-diff.json` into the work directory.
  It is the input for the departures file of the test.

### Survey the scripts of a page

`just js-survey NAME...` (`js-survey --all`) measures what the scripts of
`fixtures/js/NAME` do, in Chromium with the test settings and JavaScript on
(`tools/swbtools/js_survey.py`). Every request is answered from the fixture;
requests that the fixture lacks fail and the survey lists them. There are
four runs per page (`--runs N` sets the runs of the timing measurement,
default 3):

1. Traced run. An init script (`js_tracer.js`, added with
   `context.add_init_script`, so it runs before any page script) wraps the
   members of the Web API interfaces with proxies and counts calls, reads
   and writes by phase: `parse` (until `DOMContentLoaded`), `load` (until
   the `load` event) and `after` (the scroll and the wait that follow). It
   also records arguments of a few members (event types and targets, tag
   names, selectors, timer delays, hosts of requests), scripts and iframes
   that scripts insert, the timer and animation-frame callbacks that ran,
   and DOM mutations (a `MutationObserver` from document start). Outside the
   page, the tool records the scripts that Chromium compiled (CDP
   `Debugger.scriptParsed`), console errors, uncaught exceptions and the
   requests by resource type.
2. Untraced run with JIT: Chrome DevTools Protocol `Performance.getMetrics`
   (script, task, layout and style durations and counts, nodes, heap) and
   the screenshot of the first viewport.
3. The same with `--js-flags=--jitless` (a separate browser launch). swb's
   interpreter is about 2 times slower than `node --jitless`, so this run
   predicts the script time of swb.
4. JavaScript off, from the same fixture: element count and screenshot. The
   tool writes the fraction of differing pixels.

Each run stops after 300 s with an error (a page that blocks its main
thread would otherwise stop the survey); the next page continues.

The output is in `out/js-survey/NAME/`: `survey.json` (all data),
`js-on.png`, `js-off.png`, `js-diff.png` and `summary.md` (also printed). The
results of the target pages are in [js-survey.md](js-survey.md).

The global options `--no-shared-worker` and `--no-intl` (before the
command; M8 feature 11) make every Chromium run with JavaScript on
(`js-survey`, `reference --js`, `compare --js`) start without
`window.SharedWorker` and without `window.Intl`, as swb does. Craigslist
tests `SharedWorker` and, without it, loads `.es5.js` bundles and a
JavaScript `Intl` (formatjs) instead of the native one, which is the path
that swb runs. Since M9 feature 3 swb has its own `Intl` (ADR 0027 section
10); the page keeps its legacy path (the test is `SharedWorker`), and the
reference for `craigslist-posting` stays the run with both options. The outputs go to `out/js-survey-legacy`,
`out/js-reference-legacy` and `out/compare/js-legacy-NAME` (with
`--no-intl` also: `-nointl`), so the standard ones stay. Measured on
2026-10-30 (`craigslist-posting`, five runs, `--jitless` median of
`TaskDuration`): standard 0.149 s; `--no-shared-worker` 0.397 s;
`--no-shared-worker --no-intl` 1.217 s (the boxes and the screenshot are
the same in all three). The options act on documents (also frames), not on
workers that a page starts.

Limits: a wrapper counts the calls of page scripts only (not those of the
engine, and not the members that the page cannot see); non-configurable
members (`window.location`, `document`, `top`) cannot be wrapped and are
listed by name; named-property access (`localStorage.key = value`) is not
counted; only the top frame is traced; the phase of a mutation is the phase
at the time of delivery; replay misses requests with new URLs.

Scrolling: the tools scroll with `behavior: 'instant'`
(`browser.scroll_to_top`). A page with `html { scroll-behavior: smooth }`
(GitHub) animates a plain `scrollTo(0, 0)`, and the reference was taken in
the middle of the animation (the box dump of github-swb started at y = 394;
fixed in M10 step 1, `tools/tests/test_js_survey_chromium.py`).

### Substitute copyrighted content

`just substitute NAME...` (`tools/swbtools/substitute.py`) changes a
fixture so that the public repository does not publish photos or
commercial fonts:

- Every raster image (JPEG, PNG, WebP, GIF, BMP, ICO) becomes a
  placeholder of the same pixel size and format: a gradient with a 32 px
  grid, colored by a hash of the URL. Layout does not depend on the
  pixels; the grid shows scaling and position errors in the pixel score.
- Every font whose `name` table does not name a free license (SIL Open
  Font License, Apache License, Bitstream Vera license) becomes DejaVu
  Sans (Bold for weight 600 or more) in the same format. Not Liberation:
  the test fonts map the generic families and Arial, Helvetica and Times
  to Liberation, so a browser that ignored the web font would still
  match the reference.

Images are found by content type and by their first bytes. Animated
images become one frame, ICO files one image of the largest size. HTML,
CSS and SVG files do not change. The command is idempotent. Run it again
after `capture-missing`, then `just reference`. Free fonts that stay in a
fixture are listed in `THIRD_PARTY_NOTICES.md`.

A base64 `data:` URL of a raster image in a text body (CSS, HTML, SVG,
JavaScript) becomes an SVG `data:` URL of the same pixel size with one
color (M10 step 1; GitHub's CSS has two 3 x 2 px PNGs). A payload that
Pillow cannot read and a percent-encoded raster payload stay, and the check
reports them.

After the replacement the command checks every body again and fails if
something may still not be published: an image that is not a
placeholder (Pillow cannot read it, or it has more than 100 million
pixels), an image format that the tool cannot write (AVIF, TIFF, JPEG
XL), a font without a free license, or a raster `data:` URL in a text
body. Replace such content by hand. `just substitute --check NAME` only
checks. The license check trusts the font's own `name` table.

`tools/tests/test_fixture_content.py` (part of `just check`) runs the
check on every fixture, so a fixture with photos or commercial fonts
cannot be committed by mistake. senko-net, hacker-news and
wikipedia-web-browser are exempt (the owner's site, a spacer GIF,
Wikimedia media under free licenses).

### Add missing resources to a fixture

When swb starts to load resources that it did not load at capture time
(for example after support for SVG images or `@font-face`), replay fails
for them and swb logs `no entry for GET ...`. A new capture would download
the page again, and a dynamic page (Hacker News) would change.
`just capture-missing NAME` keeps all existing entries:

1. `swb --headless --record-missing fixtures/pages/NAME URL` serves known
   URLs from the fixture and fetches only the missing ones from the
   network (`swb_net::ExtendingFetcher`). They are added to the manifest.
2. Chromium loads the page from the fixture and fetches only what is
   missing (normally nothing: the reference was made from the fixture).

If entries were added, run `just substitute NAME`, check whether
Chromium uses them and run `just reference NAME` if the rendering can
change.

### Regenerate references

Regenerate after a change of the Chromium settings, a Playwright upgrade,
or a change of the fonts: `just reference` (all fixtures) and
`just layout-refs` (all layout tests). Review the diff of the box dumps. The
fixture data (`manifest.json`, `files/`) does not change.

Box dumps are byte-identical between runs. Screenshots are not always: in
the Wikipedia fixture, 75 pixels of the search icon (an SVG) alternate
between two values that differ by 1. So `reference` keeps an existing
screenshot when the new one has the same size and no channel differs by
more than 2.

### Compare swb with Chromium

`just compare` (all fixtures) or `just compare senko-net`. For each fixture,
the tool runs:

```
swb --headless --replay fixtures/pages/<name> --test-fonts --size 1280x800 \
    --animations off --dump-boxes out/compare/<name>/boxes.json \
    --screenshot out/compare/<name>/screenshot.png <url>
```

(`tools/swbtools/swb.py` builds all swb command lines.) It prints one line
per fixture:

```
senko-net: geometry 0.8621 size 0.8793 relative 0.8621 pixels 0.9767 missing 5 extra 3  out/compare/senko-net/report.html
```

`out/compare/<name>/` then contains:

- `report.html`: the scores, the screenshots side by side with a diff
  image, the tag sequence differences, the worst-matching elements (path,
  both rectangles, deltas), and the elements with a box in only one
  browser.
- `boxes.json`, `screenshot.png`, `swb.log`: swb's output. With
  `--full-page` also `fullpage.png`, `reference-fullpage.png`,
  `reference-boxes.json`, `diff-fullpage.png`.
- `reference.png`: a copy of the Chromium screenshot. `diff.png`: the
  pixel difference (red).

The element path in the report has the form
`html > body:nth-child(2) > div:nth-child(3)` (`:nth-child` only when the
parent has more than one element child). Paste it into
`document.querySelector()` in a browser to find the element.

#### Full page: `compare --full-page`

Chromium's `reference` screenshot and the pixel score cover only the first
viewport. With `--full-page`, the tool also:

- replays the fixture in Chromium as `reference` does (same viewport, fonts,
  lazy-image scroll, wait for `document.fonts.ready`, animations off) and
  saves a full-page screenshot, `reference-fullpage.png`, and the box dump
  of that run, `reference-boxes.json`. It writes into `out/compare/NAME/`,
  never into `fixtures/`;
- runs swb a second time with `--full-page --screenshot`
  (`fullpage.png`);
- compares both images over the union of their areas with the same
  threshold as the viewport score. If the sizes differ, the report and the
  summary line say so, the score covers the larger area, and the part
  outside the smaller image counts as different. `diff-fullpage.png`
  shows the difference (red) on the union area;
- lists the differing regions: connected areas of differing pixels, where
  pixels within 8 px of each other (8-connected blocks of 8 px) form one
  region. Each row has the tight bounding rectangle (x, y, w&times;h in
  px), the number of differing pixels and the path of the smallest
  Chromium box that contains the rectangle. The table shows the 50 regions
  with the most differing pixels. The box is only geometry: it can be a box that is
  not drawn, for example the closed `details` menu of the BBC fixture, whose
  hidden boxes overlap the page.

The summary line adds `fullpage SCORE regions N`. The score is not stored in
`fixtures/scores.json`.

**Does Playwright's full-page capture change Chromium's layout?** No.
Measured on the `bbc` fixture (12,697 px high, 2,745 elements) and on a
synthetic page with `height: 100vh`, `position: fixed; bottom: 0` and
`position: fixed; top: 10px` boxes: the box dump, `innerHeight` (800),
the computed `max-height: 80vh` and the positions of the fixed and sticky
boxes are identical before and after the capture. The image shows the page
from its top with the layout of the viewport: `100vh` stays 800 px and fixed
boxes are drawn at their positions in the first viewport, as in swb's
`--full-page`. `compare --full-page` reads the box dump again after the
capture and logs a warning if it differs.

#### States: `compare --click SELECTOR`

With one or more `--click`, the tool loads the page in both browsers, clicks
the first element that matches each selector in turn (Playwright in Chromium;
`dom.querySelector` and `input.click` with `nodeId` in swb, through the
automation API), waits until the page settles (Chromium: 200 ms and the fonts;
swb: `page.waitForLoad` and the load state), scrolls to the top and takes the
boxes and the screenshots. The state replaces the plain run: the scores are
those of the state. Chromium's boxes and screenshot are a live capture, not
the committed reference, because the reference has only the initial state.
`--full-page` works together with it. It fails if a selector matches nothing
or a click is not possible (Chromium waits 5 s for the element). With
JavaScript off, the clicks only change what the browser does by itself: toggle
`details`, check a checkbox, focus, follow a link.

All files of a state run end with `-click-SLUG-HASH` (SLUG from the
selectors, HASH from the whole list), so that they do not replace the plain
run's files: `boxes-click-details-summary-5799ee.json`,
`screenshot-...png`, `fullpage-...png`, `reference-...png` (Chromium's
viewport screenshot), `reference-boxes-...json`, `reference-fullpage-...png`,
`diff-...png`, `diff-fullpage-...png`, `report-...html`. The summary line
prints the report path.

#### At a scale: `compare --scale Z [--width-only]` (M24 steps 1a and 1c)

`compare --scale Z` and `reference --scale Z [--js]` compare at a device
scale factor Z, as a page zoom of Z gives it: a window of W x H device px
(the fixture's viewport, 1280 x 800), so a CSS viewport of W / Z x H / Z,
which is fractional (1163.64 x 727.27 at 1.1). Chromium runs with a real
device scale factor, as described in "Probe page zoom (M24 step 1a)" (the
same layout and pixels as a real zoom; DevTools' scale emulation is not);
swb gets `--scale Z` and the fractional `--size` (swb accepts fractions):
the `f32` value `W * (1 / Z)`, as swb's page zoom computes it, written
with as many digits as the `f32` needs (`853.3334` at 1.5). The last bit
decides the `srcset` choice where a candidate is exactly as wide as the
image needs (M24 step 4b). The box dump is in CSS px; the pixel score
compares the two device-pixel screenshots (both W x H). A page fixture
holds the `srcset` candidates of a 1280 px window only: at a scale where
swb asks for another candidate, the image is missing and the pixel score
drops (`bbc` at 1.5: 0.9347 to 0.8764 after step 4b).

`--width-only` (needs `--scale`): both browsers at scale 1 with the CSS
viewport `round(W / Z) x round(H / Z)`. It is the baseline that separates
the effect of the width from the effect of the scale: the **scale effect**
is the score at `--scale Z` minus the score at `--scale Z --width-only`;
the **width effect** is the width-only score minus the score at scale 1.

The references are in `out/reference-xZ/NAME/` (page fixtures; the scale-1
ones stay committed in the fixture) and `out/js-reference-xZ/NAME/`
(`-wZ` with `--width-only`; `-x1.25`: the scale as `{Z:g}`). `compare
--scale` makes a missing reference and never replaces one: delete the
directory to capture it again after the fixture or the capture tool
changed. Check a large loss against a fresh capture before you trust it:
in step 4e the references of step 1c gave `hacker-news` at 0.8 a geometry
loss of 0.91 that a fresh capture did not show (cause not found); all
scaled references were captured again on 2026-12-25. `compare --js
--scale` needs the scale-1 reference of `reference --js` and makes only
the scaled ones. Output: `out/compare/NAME-xZ/` and `out/compare/js-NAME-xZ/`
(`-wZ`); the summary line starts with `NAME-xZ` or `NAME-wZ`. Works with
`--all` and `--js`; not with `--click`, `--full-page` (a full-page capture
under a real scale is cut to whole CSS px) or `--update-scores`.
At scale 1 the paths and command lines are as before
(`tools/tests/test_probe_zoom.py`). `just compare --all --scale 1.25`
passes the arguments through.

The fixtures hold the `srcset` candidates that a width of 1280 CSS px at
scale 1 picks. At other widths and scales both browsers ask for other
candidates, which are missing (`not in fixture` in the log), and the two
browsers lay out a failed image differently (roadmap backlog). The scale
effect cancels most of this, the plain scores at a scale do not.

To see which images swb requests (for example to check image source
selection), run swb with `RUST_LOG=swb_engine=debug` and look for the
`image request:` lines.

When a change improves the scores, run `just update-scores` and commit
`fixtures/scores.json` with the change. The tool logs every score that goes
down. Scores only go up unless the commit message explains why.

### Compare with JavaScript on

`reference --js NAME...` and `compare --js NAME...` do for the fixtures of
`fixtures/js/` (local only, see "Capture with JavaScript on") what
`reference` and `compare` do for `fixtures/pages/`: Chromium with JavaScript
on renders the replay, swb renders the same replay, and the tool scores swb
against Chromium. The references are not committed. They are in
`out/js-reference/NAME/` (`boxes.json`, `screenshot.png`), and the scores are
in `out/js-scores.json` (`compare --js --update-scores`; never
`fixtures/scores.json`). `compare --js` writes `out/compare/js-NAME/`; the
report and the scoring are the same as for the other fixtures (tolerance,
threshold, first viewport; the alignment leaves out the `script`, `style`,
`link`, `meta`, `noscript` and `iframe` elements without a box, see "Scores"),
and the summary line starts with `js-NAME`.
`--full-page` and `--click` do not work with `--js` yet.

**Chromium side** (`reference --js`; `tools/swbtools/reference.py`). Test
settings (fonts, viewport from `fixture.json`, no animations, caret hidden),
JavaScript on, every request answered from the fixture (CORS answers,
`replay_patterns`; see "Request interception" and "Page fixture"). The tool
logs the requests that the fixture lacks and the console errors and uncaught
exceptions of the page. The page is done when:

1. the `load` event has fired;
2. the network has been idle for 500 ms, waiting at most 15 s (a warning
   says if the cap was reached);
3. 1 s has passed (`JS_SETTLE_MS`), for timers and layout that scripts start
   late;
4. the web fonts have loaded and CSS animations and transitions are off.

The page is not scrolled: scripts react to scrolling (sticky headers, lazy
content), and swb does not scroll either. Then the tool writes the box dump
and the first-viewport screenshot. Measured on 2026-10-22 with the four M8
fixtures (senko-net, hacker-news, wikipedia-web-browser, craigslist-posting),
three runs each, the last from empty output: the box dumps are
byte-identical (65, 821, 4169 and 283 elements) and the screenshots are
identical (pixel score 1.0000).

**Start time.** Both browsers must see the same `Date`, or the pages differ
by the date (Craigslist shows the posting age, and requests `manifest.js`
with a number from the clock). The page clock of `reference --js` starts at
the `captured` time of `fixture.json` and then runs at real speed:
`Date.now()` is the real time plus a constant offset
(`browser.fix_start_time`, an init script that wraps `Date` in a `Proxy`).
Playwright's `page.clock` is not used. Measured with Chromium 148
(`clock.install`, `clock.set_fixed_time` and a plain page, checking the
timer functions, `Date`, `performance.now` and `requestAnimationFrame` over
300 ms): `install` replaces `setTimeout` and the other timer functions,
`requestAnimationFrame`, `Date` and `Date.prototype.constructor` with
JavaScript implementations (`setTimeout.toString()` shows the wrapper) that
run the timers on Playwright's fake clock; `set_fixed_time` replaces `Date` the
same way and freezes it (`Date.now()` does not advance in 300 ms, so
elapsed-time code sees 0). The order of the timer callbacks stayed the same
in the test, but the page cannot tell that for all its timers, so the tool
changes only `Date`. The wrapper keeps the statics, the prototype,
`instanceof`, subclassing and `Date.prototype.constructor === Date`
(`tools/tests/test_js_tools.py`). Not covered: `Intl.DateTimeFormat().format()`
without an argument, `Temporal`, and `performance.timeOrigin`. `compare --js`
passes the same `captured` time to swb: `--js --now MS --virtual-time
--settle-ms 1500`. swb then starts its page clock at the capture time and runs its
event loop for 1.5 s of virtual time after the load (Chromium: 500 ms of
network idle and `JS_SETTLE_MS`), so the timers that fire in Chromium's
wait fire in swb too, without the wait, and in the same order on every
run.

**swb side** (`compare --js`). The tool passes `--js --now MS --virtual-time
--settle-ms 1500` to swb, so the scripts of the page run in swb as they did
in Chromium's capture.

### Add a layout test

1. Write `tests/layout/<name>.html`: one feature, a `<!DOCTYPE html>`, a
   comment that says what it tests, fixed sizes where possible, and the
   generic families `serif`, `sans-serif` or `monospace` (or Arial, Times
   New Roman, Courier New, which map to the bundled fonts). A quirks-mode
   test has no doctype; make its content taller than the viewport,
   because swb does not implement the body and html fill-viewport quirks.
2. `just layout-refs <name>`
3. Check `tests/layout/<name>.boxes.json` (for example, open the HTML in a
   browser and compare a few rectangles).
4. Commit both files.

### Measure line break opportunities

swb's line breaking (`crates/text/src/linebreak.rs`) follows UAX #14 with
the tailorings that Chromium has. The rules come from measurements:

1. `uv run --project tools swbtools linebreaks` (about one minute) renders
   strings in Chromium, each as the text of a `<div>` with `width: 0`,
   `white-space: pre-wrap`, 10 px font and 100 px line height. The line
   breaks at every opportunity. The line of each code point is the
   vertical center of its last rectangle (`Range.getClientRects()`), so the
   tool finds the positions where a new line starts. The same text with
   `width: 100000px` gives the forced breaks and the width of each code
   point: positions inside text of zero width are unknown, because
   Chromium does not need to break there. A text whose number of lines
   does not match is unknown too.
2. It writes the matrices of character pairs and the list of strings to
   `crates/text/tests/linebreak/` (format: `README.md` there). The case
   sets are in `tools/swbtools/linebreaks.py`; add strings there.
3. `uv run --project tools swbtools linebreak-tables` writes
   `crates/text/src/linebreak/tables.rs`: Unicode 17.0 data (downloaded
   into `out/ucd/`) and the Latin-1 pair tables from `latin1.txt`.
4. `cargo test -p swb-text --test linebreak` compares swb with every
   measured position. A difference must be listed with its reason in
   `known-differences.txt`.

After a Chromium upgrade, measure again, generate the tables, and check the
differences.

### GUI input latency

`swbtools gui-latency` measures how fast the GUI reacts to input, with real
X events. It starts its own `Xvfb` (a free display number, 5120 x 1440; it
refuses the desktop display and removes the Wayland variables), runs the
release GUI binary there, sets the window size with `XMoveResizeWindow`
(Xvfb has no window manager), waits for the load (the automation server's
`page.waitForLoad`), waits `--settle` seconds (default 1) and plays a trace
with XTEST. The input goes through `ctypes` on `libX11.so.6` and
`libXtst.so.6` (`swbtools/xinput.py`); no Python package is needed
(python-xlib is LGPL, ADR 0003). The tool stops Xvfb and swb by their
PIDs at the end, also after an error. Without `Xvfb` or the libraries it
stops with a message.

```
just build
uv run --project tools swbtools gui-latency github-swb --js --trace github-owner
uv run --project tools swbtools gui-latency ars-technica --js --trace idle-10s --json
uv run --project tools swbtools gui-latency --url https://example.org/ --trace wheel-burst
```

`NAME` is a fixture: `fixtures/js/NAME` with `--js` (JavaScript on, with the
fixture's clock: `--now` from `fixture.json`; the GUI has no virtual time),
else `fixtures/pages/NAME`; `--fixtures js` picks `fixtures/js` without
JavaScript. The GUI runs with `--replay`, `--test-fonts` and the URL of
`fixture.json`. `--window WxH` is the window size (default 1280x900),
`--idle S` the idle time measured after the trace (default 3 s). `--log FILE`
writes the GUI's stderr (the frame log and the pipeline log) to FILE.
`--rust-log-extra DIRECTIVES` (M20 step 7) adds directives to the GUI's
`RUST_LOG`, for example `task-time=debug` (each task of 1 ms or more, with the
script URL or the kind of task: a long `mouseenter` or `click` task is a handler
plus the style and layout runs that it forces); the extra log costs time, so
report the latencies of runs without it. The report ends with the seconds from
the start of the process to the first frame that rasterized the whole page area
and to the load (`page.waitForLoad`), and the process RSS (and its peak) at the end.

The GUI runs with `RUST_LOG=warn,swb::gui=debug,swb_engine::document::pipeline=debug`
and prints its frame log (format: performance.md, "The frame log of the
GUI"; since M14 feature 7b also a `media` line with the counters of the
video pipelines, so `--url file://... --trace idle-10s --idle 10 --log
FILE` shows how a playing video draws). The report also counts the restyles after state changes and after
DOM changes in the trace by path (ADR 0041 and ADR 0042: targeted, with the
elements restyled, and the full restyles by reason; the paths after DOM
changes start with `DOM`), from the pipeline log's lines `targeted restyle
after a state change: N elements restyled`, `style: full restyle after a
state change (REASON)` and the same with `DOM changes`. The tool reads it
and maps each injected event to its batch of window events by order within
its kind (`move`, `wheel`, `press`,
`release`): the k-th event of a kind is in the batch where the running
count of that kind first reaches k. It checks that the GUI counted as many
events as it sent and prints a line when it did not (X11 gives a wheel
notch as two window events, the press and the release of the button; the
tool expects that). The tool takes the time of an event just before it
sends it, on `CLOCK_MONOTONIC` as the log does. Moves to the place where
the pointer already is give no X event and are skipped (counted); moves
outside the window are clamped into it (counted).

Report (a Markdown table, or `--json`): per kind of input, the events, the
time from the input to the end of its batch (all events) and to the first
frame after that batch (median, p90, max in ms; only the events whose batch
requested a frame, the field `frame=1` of the batch line, without a
cut-off), the events whose batch requested no frame ("no frame needed":
an input that changes nothing that a frame shows draws nothing, so it has
no "to frame"), and the events whose batch requested a frame that was not
presented afterwards ("no frame"). A log without the `frame` field (from
before M11 feature 7a) counts every event for "to frame" and cuts off at
2 s after the batch, as before. The frames per second during the trace
and the render, composition and present times of the frames; the CPU of
the swb process during the trace and during the idle period after the
input drained (from `/proc/PID/stat`, all threads, as a share of one core);
the style and layout runs and their total time during the trace and after
it (from the pipeline log); the time that the GUI needed after the trace
to count all events (`drain`, at most 60 s, or until it stalls for 10 s).
Since M24 step 6a a trace with key events also gets a table of the key
presses by key name (`key NAME`, JSON `key_events`): the same numbers per
key. The tool maps every key event (presses and releases) to its batch by
order, so the rows hold only when the GUI counts as many key events as the
tool sent; a held key that the X server repeats, or a key event that the
GUI makes itself, shifts them, and the report says so only when the totals
differ. A modifier press and a release request no frame ("no frame
needed"). Reports of older runs have no such table.

`--urls` (M12 feature 5) also reads the page URL through the automation
server (`page.info`) before the trace, 0.4 s after a release (before the
events that come later; a release within that time after another moves the
read to after itself) and after the trace, and adds a table of the reads
to the report (`urls` in the JSON). A read without an answer in 10 s ends
the run with an error (the tool stops Xvfb and swb). For a map whose URL fragment
holds the view (OpenStreetMap's `#map=Z/LAT/LON`), it shows whether each
drag moved the map, and by how much. The reads go through the GUI's event
loop, so a run with `--urls` checks behaviour; measure the latency in a
separate run without it. Tests: `tools/tests/test_gui_latency.py` (on
senko-net) and `test_gui_latency_play.py` (the order of the reads, with a
fake display).

Traces are JSON files in `tools/traces/` (`--trace NAME`, or a path):

```json
{
  "description": "text",
  "window": [1280, 935],
  "duration": 12.5,
  "events": [
    {"t": 0.016, "kind": "move", "x": 640, "y": 300},
    {"t": 0.5, "kind": "press", "button": 1},
    {"t": 0.58, "kind": "release", "button": 1},
    {"t": 1.0, "kind": "wheel", "notches": 1}
  ]
}
```

Times are seconds from the start of the trace, in order. The trace starts
when the page has loaded and settled (it has had its first frame).
`kind` is `move`, `press`, `release` or `wheel` (one notch: 1 down, -1
up). Coordinates are window pixels, the toolbar included. `duration` is at
least the last event's time; an idle trace has no events. The traces:

| Trace | What |
|---|---|
| `github-owner` | The owner's input of the GitHub session (52 s, window 1280 x 935): 1,073 moves (8 of them to the place where the pointer already is, which give no X event), 89 wheel notches, 6 clicks. |
| `github-clicks` | Twelve clicks on GitHub (22 s, window 1280 x 900), 1.8 s apart, twice each: the Code button opens its popover and a click on a blank area closes it, the branch selector opens its menu and a blank click closes it, the "..." button of the latest commit shows its details and a second click hides them (M11 feature 6; each click checked with screenshots in the GUI; the header menus are not used because they also open on hover). `tools/make_traces.py` does not make it; it was written by hand. |
| `ars-owner` | The owner's Ars Technica session up to 7.7 s (the click at 7.8 s opened an article that the fixture does not have): 234 moves, 27 notches, 1 click. |
| `idle-10s` | No input for 10 s: the CPU and the frames of a page at rest. |
| `pointer-sweep` | A diagonal pointer sweep, 125 moves per second for 3 s. |
| `wheel-burst` | The pointer to the page's middle, 10 notches down and 10 up, 30 ms apart. |
| `zoom-steps` | Page zoom (M24 works item 7; 11 s, window 1280 x 840, so a page area of 1280 x 800): Control_L held, Ctrl+= three times, Ctrl+- twice and Ctrl+0 (every key changes the zoom: 110, 125, 150, 125, 110, 100 %), each key released 80 ms later, 1.5 s apart. The report's rows per key (`key equal`, `key minus`, `key 0`) give the time from each zoom key to its first frame. Run after the page has settled: `swbtools gui-latency youtube-watch --js --trace zoom-steps --settle 20` (with the default settle of 1 s YouTube is still starting). |
| `rts-play` | The strategy game (M19 step 5; 21 s, window 1280 x 900): the three buttons and the keys of `race-drive` (`Control_L`, `F10`, `period`, `space`): Begin expedition, a box over the map view (the workers), a move order with the right button, `b` `f` and a click (a farm), `b` `b` and a click (a barracks; the game may refuse the sites on a random map), Ctrl+1, `1` twice, a drag with the middle button, the pointer at the screen's left edge, `Right` held, `.`, Space, `p` twice, F10 and Escape. Run with `--settle 40` (the terrain: 36 chunks of 0.65 s, then the title waits for the start button): `swbtools gui-latency senko-rts --js --trace rts-play --settle 40`. The map is random, so the positions that the trace uses are those of the settlement's surroundings only roughly. The tests of the engine side are in `crates/engine/tests/gui_input.rs` (right and middle button over a page that prevents `contextmenu` and `auxclick`, F5, Ctrl or Alt with a digit, the cursor that a script changes under a still pointer). `make_traces.py synthetic` makes it (`rts_play_trace`). |
| `race-drive` | The racing game (M18 step 6; 26 s, window 1280 x 840): `keydown` and `keyup` events (`key` is an X key symbol name: `Return`, `Up`, `Left`, `a`, `Escape`): Enter on the title screen, `Up` held for 16 s with `Left`, `Right`, `a`, `d` and `Down` pressed during it, `Escape` twice. The X server repeats a held key (650 ms delay, about 24 a second), so the GUI sees more key events than the trace has; the report counts them, and its rows per key are off (it says so). Run with `--settle 10` (the boot): `swbtools gui-latency super-on-and-off-road --js --trace race-drive --settle 10 --window 1280x840`. The trace does not need `?demo` (Enter starts a race). `--query` (here and in `animation-cpu`) adds a query to the fixture's URL, for example `--query ?demo` for the demo race without keys; it must start with `?` and have no `#`. The fixture's manifest has an entry for `?demo` (the same body as the main URL; `fixtures/js/super-on-and-off-road/ATTRIBUTION.md`), and no other query is served. The report adds the frame interval, the full rasters and the damage per frame. `animation-cpu NAME --js --query ?demo` measures Chromium on the same page. The test `crates/engine/tests/race_frames.rs` (5 tests, about 30 s) checks the frames, the damage, the held keys, the lost window focus and the nearest-sampling scale of the canvas without a window; `script_input.rs` has the generic tests of `KeyboardEvent.repeat` and of `set_window_focus`. `tools/make_traces.py synthetic` makes the trace (`race_drive_trace`). |
| `voxel-play` | The voxel game (M23 step 8b; 30 s, window 1280 x 760 = toolbar and a 1280 x 720 viewport, the size of the budgets): a click on the middle of the canvas starts the game and locks the pointer, then only keys (`w` held 12 s, `a`, `d`, `space`, `w` held 10 s again with `d`); no pointer moves after the click (a locked pointer has no position). Run with a `webgl` build and `--settle 8` (the world's build, then the title screen waits for the click): `swbtools gui-latency sunvale --js --trace voxel-play --swb target/release/swb --settle 8`. Without the llvmpipe environment of `just test-webgl` the GPU process takes the machine's GPU (a GPU run: only with the owner's agreement). `make_traces.py synthetic` makes it (`voxel_play_trace`). |
| `videojs-page` | The front page of videojs.org (M13 feature 1; 19.24 s, window 1280 x 840 = toolbar and a 1280 x 800 viewport): the pointer glides at 60 Hz (24 moves) to eight elements and rests 0.7 s on each (the links Blog, Docs, GitHub and Discord of the header, the play button, the settings button and the timeline of the player, then the video), a click on the appearance button and one on a blank area (the menu opens and closes), 12 wheel notches 100 ms apart (the bars come into view), 25 notches 50 ms apart (the end of the page) and a gesture of 3 notches 30 ms apart there (the page's spring), then 1.5 s of rest. 195 moves, 40 notches, 2 clicks. `tools/make_traces.py synthetic` makes it (`videojs_page_trace` in `swbtools/traces.py`; the centers of the elements are from the Chromium reference of `fixtures/js/videojs`). |
| `youtube-session` | The YouTube watch page (M20 step 7; 25.06 s, window 1280 x 840 = toolbar and a 1280 x 800 viewport, the size of the capture: the page puts its viewport size in the body of the `next` request, so another size finds no entry in the fixture and the comments never load): the pointer glides at 60 Hz to "Reject all" of the consent dialog (click), 3 s of rest, 14 wheel notches 100 ms apart (to the comments), 3.5 s of rest, 14 notches back, a glide to the description's "...more" (click), 2 s of rest, 19 notches 60 ms apart (down the expanded description to "Show less"), a click on it, 2 s of rest, 8 notches up, a glide to a related thumbnail and 2.5 s of rest on it (the moving preview). 169 moves, 55 notches, 3 clicks. On the X server a notch is two window events of 48 px (96 px); the Chromium steps use `wheel 96`. Run with `--settle 20` (the load of the page's scripts): `swbtools gui-latency youtube-watch --js --trace youtube-session --window 1280x840 --settle 20`. `make_traces.py synthetic` makes it (`youtube_session_trace`; the centers are from `replay youtube-watch` boxes at a viewport of 1280 x 800, plus the toolbar's 40 px). |
| `osm-map` | The map of openstreetmap.org (M12 feature 1b; 13.07 s, window 1280 x 900, the pointer in the part of the window that the map covers: x 360 to 1200, y 150 to 840, toolbar included): five drags of 200 to 364 px in different directions (press, 36 moves at 60 Hz over 0.6 s, a rest of 0.1 s, release, 0.8 s between drags), then wheel notches over the map: three in and three out one at a time 400 ms apart, and a burst of five in 30 ms apart. 186 moves (the tool counted 182: moves to the place where the pointer already is give no X event), 11 notches, 5 clicks. |

`tools/make_traces.py` makes them: `synthetic` writes `idle-10s`, `pointer-sweep`, `wheel-burst`, `videojs-page`, `youtube-session` and `osm-map`;
`wayland LOG NAME --description TEXT [--until S] [--window WxH]` extracts the
pointer input over the window from a `WAYLAND_DEBUG=1` log (each line
prefixed with `CLOCK_MONOTONIC` seconds, as `out/perf/record.sh` made them
in the M11 diagnosis): the events of `wl_pointer` on the window's main
surface (`enter`, `motion`, the vertical `axis`, the left button) with the
compositor's time stamp, relative to the first commit of that surface;
the pointer over the window decorations gives nothing. The logs are not in
the repository.

The test (`tools/tests/test_gui_latency.py`) runs the tool on senko-net
with a short trace; it is skipped without `Xvfb` or the release binary.

### GUI pointer lock (M23 step 7b)

`swbtools gui-pointer-lock [--swb PATH] [--json]` (`tools/swbtools/gui_pointer_lock.py`) starts a private Xvfb and the
GUI on a small page with a canvas (no WebGL build needed) and drives it with XTEST. Its 28 checks: a click locks
(`pointerLockElement`, no rejection); motion reaches `movementX`; `clientX` stays at the point of the lock; motion
goes on with the pointer at the window's edge; a click over the toolbar rows and a wheel notch reach the page;
Escape ends the lock, the page gets `pointerlockchange` and no Escape `keydown` or `keyup`; a second click locks
again; a lost focus ends the lock; Shift+Escape ends the lock; after Escape, a request from a timer and one from
the `pointerlockchange` handler fail without a user activation, and a click then locks; with fullscreen and a lock,
the first Escape ends the lock and keeps fullscreen, the second leaves fullscreen, and the page gets no Escape key;
the GUI log (`swb::gui::lock=debug`) shows a release after each grab. It reads the page with `page.evaluate`, which
gives the page a user activation: the checks without an activation read the state from the page's title
(`page.info`) and wait 5.6 s for the click's activation to run out. Xvfb has no window manager, so the fullscreen
checks read the page's `fullscreenElement`, not the window's state. Limits: Xvfb's XTEST pointer is an absolute
device, so XInput2 raw values are positions, not distances: the sizes of `movementX` are not pixels and the sign of a
move is not reliable; the tool checks that motion arrives, not its size. It cannot see that the cursor is hidden or
that the notice shows (a unit test of the composer draws the notice; unit tests of `gui/mod.rs` and `gui/lock.rs`
check when the notices show). X11 has no `Locked` grab in winit, so Xvfb tests `Confined`; the Wayland path
(`Locked`, the relative pointer) is tried by the owner. Test: `tools/tests/test_gui_pointer_lock.py` (skipped
without `Xvfb` or the release binary; `just tools-check` builds the release binary first).

### GUI voxel game (M23 step 8a)

`swbtools gui-voxel [--swb PATH] [--renderer llvmpipe|default] [--json]` (`tools/swbtools/gui_voxel.py`) starts a
private Xvfb and the GUI of a `webgl` build (default `target/release/swb`) with `fixtures/js/sunvale` (`--replay`,
`--js`) at a 1280 x 720 page area. Its 16 checks: the title screen comes (up to 60 s) without the page's WebGL
message; a click starts the game and locks the canvas, and the GUI log shows the grab; XTEST motion turns the camera;
W held for 1 s moves the player; Escape ends the lock, releases the grab and shows the pause menu, and the page gets
no Escape key; a click on Resume locks again; a lost focus pauses the game and releases the grab; the page area of
the X window (`XDisplay.image()`, XGetImage) equals the GUI's screenshot (mean difference at most 2, at most 2 % of
the values more than 16 away) and is a picture (not one colour). The frame check runs in the pause menu, where the
world stands still. `--renderer llvmpipe` (the default) gives swb, and so its GPU process, the environment of `just
test-webgl`; `--renderer default` leaves the environment as it is, so the GPU process takes the machine's GPU (only
with the owner's agreement). Limits as for `gui-pointer-lock` (Xvfb's motion is absolute, so the size and the sign
of the mouse look are not tested; no cursor image; the `Confined` grab). It records no times. Test:
`tools/tests/test_gui_voxel.py` (unit tests; the real run only when `SWB_WEBGL_BINARY` names a `webgl` binary, so
`just check` does not run it).

### GUI page zoom (M24 step 5)

`swbtools gui-zoom [--swb PATH] [--json]` (`tools/swbtools/gui_zoom.py`) starts a private Xvfb, two local HTTP
servers (127.0.0.1 and 127.0.0.2, so two hosts) and the GUI on a page with a button, three words and listeners for
keys and the wheel, and drives it with XTEST. Its 54 checks: the zoom keys (main row, keypad with Num Lock on and
off, a held key gives one step), Ctrl + wheel, the plain wheel and the scroll offset after a step, a page that
cancels the key and one that cancels the wheel, the percent button (its pixels, a click resets), the zoom per host
with Back, Forward and reload, a click, a double click and a drag at 67 % and 150 % (`clientX`/`clientY` and the
selection), the zoom keys with the address field focused and `-` and `0` typed into it without Ctrl, and a click
in fullscreen at 150 %. Limits: Xvfb has desktop scale 1 only (other scales: unit tests of `window_to_page`, the
thin lines and the composer); a wheel notch is two window events through XTEST, so the tool alternates press and
release; the button's text is checked by its pixels and a unit test. Test: `tools/tests/test_gui_zoom.py` (skipped
without `Xvfb` or the release binary). The keypad keys' default actions and events (scrolling with Num Lock off,
typing, Enter in forms, the caret keys; Chromium's `key`, `code`, `keyCode` and `location`) are engine tests:
`crates/engine/tests/keypad.rs` and `crates/engine/tests/scrolling.rs`.

`swbtools gui-zoom --robust [--case NAME] [--swb PATH] [--json]` (M24 step 6a,
`tools/swbtools/gui_zoom_robust.py`; works items 5 and 8) is a second set, apart from the 54 checks, of 7 cases:
fast presses (12 x Ctrl+=, 20 x Ctrl+-, Ctrl+0, 20 ms apart, on the Wikipedia fixture with JavaScript, then Page Down
and the wheel at 500 % and 25 %), the extremes on the GitHub fixture with JavaScript (a click at 500 % and 25 %), a
zoom while the page loads (a local server pauses 3 s in the body; three Ctrl+= then give 150 % on the new host), element
fullscreen (Ctrl+= to 500 %, Ctrl+- to 25 %, a click at each, Escape), pointer lock (zoom steps and moves while
locked, Escape), and with the features of the build a WebGL canvas and a muted video. Every case fails on a panic in
the GUI log, on a GUI that does not answer `page.evaluate` in 10 s and on a wrong zoom (`page.info` and
`devicePixelRatio`, read again 0.5 s after it shows: the two reads must agree). The click checks compare the target
element as well as the position. The WebGL case reads the GPU process's debug line (`swb_gpu=debug`) and fails
unless the renderer is llvmpipe; the video case uses a file without an audio track (checked with `ffprobe`; without
`ffprobe` the case is skipped), `--no-audio-output`, an empty `PIPEWIRE_RUNTIME_DIR` and no PipeWire or Pulse server
variables. A case that the build or the checkout cannot run is reported as skipped with its reason (no webgl, no
media, no ffprobe, no fixture), not as passed. Features come from `swb --version`. It takes about a minute and needs
the fixtures and other builds, so pytest runs only the parts without a display (`tools/tests/test_gui_zoom_robust.py`).
Run it on the default build and on `just build-full` (step 6a: 57 and 92 checks, all passing).

`gui-voxel`, `gui-pointer-lock`, `gui-zoom` and `gui-zoom --robust` share `tools/swbtools/gui_checks.py`: the result type,
the reader of the GUI log, the clicks and moves, and the start and stop of Xvfb and the GUI. Its tests are `tools/tests/test_gui_checks.py`.

### Check that a refactoring does not change rendering

`just snapshot DIR` writes the layout dump (`--dump-layout`), the DOM dump
and full-page screenshots (1280×800, 700×900, and 1280×800 at scale 2) of
every page fixture, and the layout dump and a screenshot of every layout
test. The output is deterministic.

1. Before the change: `just snapshot out/snapshot-before`.
2. After the change: `just snapshot out/snapshot-after`.
3. `diff -rq out/snapshot-before out/snapshot-after` must print nothing.

The layout dump rounds to 2 decimals; the screenshots catch smaller
differences that reach the pixels. Interaction, forms and history are not
covered: their tests must pass.

### Measure Chromium behaviour

`measure` regenerates data that is checked into the repository. To answer
a question during development, use `probe` (next section), not a new
script.

Some data in swb comes from black-box measurements of Chromium, not from
its source code (agents do not read Chromium's source: ADR 0021; data from
its LGPL files is not allowed: ADR 0003).
`swbtools measure` (`tools/swbtools/measure.py`) repeats these
measurements. Each one loads generated pages in Chromium with the
settings above (bundled fonts, JavaScript disabled) and prints the
result. The swb code next to the data names the measurement.

| Measurement           | What it measures | Data in swb |
|-----------------------|------------------|-------------|
| `text-field-families` | For about 450 `font-family` values (the generic families, common Windows, macOS and Linux family names, names that start with `#` or `.`, other spellings): the content width of `<input size=20>` at 16px, compared with the same field with an unknown family first (the average character width rule) and with 20 times the width of `0`. Prints the families whose fields use the width of `0`. | `ZERO_WIDTH_FAMILIES` in `crates/layout/src/control.rs` |
| `font-size-keywords`  | The computed `font-size` of `xx-small` to `xxx-large` with `serif` (medium: 16px) and `monospace` (medium: 13px), in standards mode and in quirks mode. | `KEYWORD_SIZES_*` in `crates/style/src/values/keywords.rs` |
| `ua-styles`           | The computed styles of form controls, `option`, `label`, `fieldset`, `marquee`, `meter`, `progress`, `output`, `ruby`, `rt` and `map` (the properties whose values differ from a `<span>` next to the element, in a parent with unusual inherited values), their `::placeholder`, the `frameset` and `frame` of a frameset document, and the system colors. | The rules of `crates/style/src/ua.css` that say "measured" (form controls, widgets, ruby, framesets) |
| `picture-sources`     | The image that a `<picture>` shows when its `<source>` has a `media` that does not match, an unsupported `type`, or both. | `source_candidate` in `crates/engine/src/image_source.rs` |
| `font-size-sweep`     | The sizes that Chromium shapes text with, for every CSS font size from 9.000 to 24.000 px in steps of 0.001 px (15,001 sizes, about 2 minutes): each size alone on a new page in a new browser context, with 20 times `0` in three families and 100 times `AV` in Liberation Sans. From the widths it derives the kerning size and the advance size. Then one page with all sizes shows the shared font cache (see ADR 0006). Writes the two data files, and prints how many sizes differ from swb's rule. Runs only when named. | `chromium_sizes` and `font_scale` in `crates/text/src/shape.rs`; the files `crates/text/tests/chromium-font-sizes.txt` (ranges of CSS sizes with the same sizes) and `chromium-font-widths.txt` (the widths of every 13th size) |

The pages are files in a temporary directory, loaded by navigation: a
quirks mode page from Playwright's `set_content` after a standards mode
page in the same tab can keep the standards mode font size table. `tools/tests/test_measure.py` runs the measurements and compares
the family list and the keyword tables with swb's source code, so `just
tools-check` fails when they no longer match Chromium (for example after a
Playwright upgrade). It also measures samples of the font sizes and
compares them with the two data files, which the Rust tests
(`font_size_rule_matches_chromium`, `font_widths.rs`) compare with swb.

### Probe Chromium behaviour

`swbtools probe` (`tools/swbtools/probe.py`; the case file parser is in
`probe_cases.py`, the result output in `probe_format.py`, the local server of
the cases in `probe_server.py`) loads small HTML documents in
Chromium and prints what you ask for. Do not write one-off Playwright
scripts: add a case to a JSON file. Chromium has the settings above (bundled
fonts, JavaScript disabled, device scale factor 1). Each page is a file in a
temporary directory, loaded by navigation.

```json
{"viewport": [800, 600],
 "cases": [
   {"name": "bfc-next-to-float",
    "html": "<!DOCTYPE html><style>...</style><div id=a>...</div>",
    "viewport": [800, 600],
    "measure": [
      {"boxes": "#a, #a > p"},
      {"rects": "span.x"},
      {"style": "#a", "props": ["width", "line-height"]},
      {"js": "document.scrollingElement.scrollHeight"}
    ]}]}
```

- `viewport` (file and case, optional): default 800x600.
- `html`: the whole document, used verbatim. Without a doctype the page is
  in quirks mode, on purpose.
- `boxes`: the border box of each element that the CSS selector matches, in
  document coordinates, as in the box dump (union of the client rects,
  rounded to 2 decimals).
- `rects`: each `getClientRects()` rectangle of each match (the line
  fragments of an inline element).
- `style`: the `getComputedStyle` values of `props`.
- `js`: the JSON value of an expression.
- `ink`: what Chromium paints in each matching element's border box (a
  screenshot of the area): `ink`, the sum of the darkness of its pixels
  (by luminance, 1 for black), and `bbox`, the box of the pixels that are
  not white, relative to the element. It shows synthetic bold (more ink)
  and slanted glyphs where the geometry does not change.
- `pixels`: the colors of a screenshot of the page at points: `{"pixels": "#a", "points": [[0, 0], [5, -3]]}` gives, for each element that matches, the RGB values at the points, in px from the top left of its border box (a point can lie outside the box, for a blur; one outside the screenshot is white). Output `pixels  #a[1]  10,20,30 255,255,255`. With `--with-swb`, swb's values follow, with `!` if a channel differs by more than 2. Set the page background (the screenshot has no alpha). All `pixels` queries of a case compare with swb's screenshot at the end of the case, so a case with scripts must not change what an earlier query saw. M8 feature 12c, for `filter` and gradients (`tools/probes/filter.json`, `gradients.json`; `crates/engine/tests/filter.rs` has their values). M9 feature 5, for `backdrop-filter` (`tools/probes/backdrop-filter.json`; `crates/engine/tests/backdrop_filter.rs` runs the file): a case can use `pixels` on `body` with points in document coordinates, and on a `position: fixed` element of size 0 at the top left for the viewport coordinates of fixed boxes (the screenshot is of the whole page, with fixed boxes where they are at the scroll offset).
- `files` (case, optional): files to copy next to the page, as
  `{"published name": "source path"}`; a relative source path is relative
  to the repository root (for example the fonts of `@font-face` rules:
  `tools/probes/web-fonts.json`).
- `html_file` and `html_replace` (file and case, optional; M19 step 1b): the
  document of the cases that have no `html`: the text of the file (a path
  relative to the repository root) with the edits applied, each `[old, new]`
  of `html_replace` with `old` occurring exactly once (else an error). A case's
  `html_file` replaces the file's, and its edits follow the file's; `html` and
  `html_file` in one case are an error. For a page of hundreds of KB that many
  cases share: `tools/probes/rts-game.json` loads the strategy game's fixture
  page, replaces its web font links by `@font-face` rules of the fixture's local
  files and inserts the init script after `<body>`; the case file does not hold
  the page 34 times.
- `time_zone` (file and case, optional): the IANA name of the time zone of
  the page (`"Europe/Berlin"`), for the results of `Date`. Without it the
  page has the machine's zone, so a case that shows `Date` results must
  set it. Chromium gets it as the `timezone_id` of the browser context;
  the cases of a zone share one context (`tools/probes/js-date.json`
  runs in seven zones).
- `now` and `now_frozen` (file and case, optional; M17 step 1): `"now":
  "2026-06-21T12:00:00Z"` starts the page clock at that time (an ISO 8601 time
  with an offset or `Z`). `Date` then runs on from there at real speed, as in
  `reference --js` (`browser.fix_start_time`); with `--with-swb`, swb gets
  `--now MS`. `"now_frozen": true` keeps `Date.now()` at that time (swb gets
  `--virtual-time` too: its clock moves only when a timer is due), so that a
  page that reads the clock once, as the clock page does, gets the same
  milliseconds in every run; the load takes 10 to 30 ms, which would
  otherwise move `secElapsed` by that much. Timers, `performance.now()` and
  the SMIL timeline keep the real clock. Limit: in Chromium a frozen
  `Date` stays at `now` after a wait, but swb's virtual clock moves to the
  timer's time, so a frozen case must not read `Date` after a
  `setTimeout` wait (the two browsers would give different values; swb runs
  the cases that are not frozen in virtual time too, as frozen ones). A case
  with its own `now` runs in a context of its own.
- `query` (case, optional; M18 step 1): `"query": "?demo&t=10"` is added to
  the page's URL in Chromium and in swb (a page that reads `location.search`;
  a string that starts with `?` and has no `#`). It works with `html` and
  `files` cases (a `file:` URL) and with `resources` and `http` cases.
- `--compact` (a flag of `probe --json`, not a key of the file) writes the
  answers on one line without spaces (the data files of M17 are compact:
  about a quarter of the size).
- `javascript` (file and case, optional): `true` runs the scripts of the
  page (default `false`). The case runs in a Chromium context with JavaScript
  on; the contexts are keyed by time zone and this flag. The queries run
  after the `load` event and the web fonts; a script that works later needs
  a `js` query that waits (a returned promise is awaited). `@media
  (scripting)` matches. The clock is not fixed: a case must not depend on
  the date. Without the flag, scripts do not run and `js` queries only read
  the DOM that the HTML made.
- `animations` (file and case, optional; M13 feature 1): `true` leaves CSS
  animations and transitions on. Without it the tool injects `animation:
  none !important; transition: none !important` after the load (as
  `reference` does, `browser.stop_animations`) and takes screenshots with
  Playwright's `animations: "disabled"`, so a case cannot see an animation.
  With it, `js` queries can pause and seek animations and a later `pixels` or
  `ink` query sees that time (screenshots use `animations: "allow"`). See
  "Probe animations and transitions" below.
- `resources` (case, optional): text files that a local HTTP server
  serves next to the page, each after its delay:
  `{"a.js": {"text": "log('a')", "delay_ms": 200, "content_type":
  "text/plain"}}` (`delay_ms` default 0, at most 10,000; the type comes
  from the extension unless `content_type` gives it). Resource names
  cannot contain `/` (no subdirectories). A case with
  resources loads from `http://127.0.0.1:PORT/case-N/case-N.html` in
  Chromium and in swb (`--with-swb`), so a case can order the arrival of
  scripts and style sheets (`tools/probes/web-scripts.json`). A case that
  posts messages to a frame and then navigates it needs a delay on the
  new document (100 ms in the `msg-*` cases of `web-frames.json`): the
  test servers of the Rust tests answer at once from another thread, and
  without the delay swb can commit the navigation before the message
  tasks run, which Chromium never does (a race that fails on a loaded
  machine). Responses
  have `Cache-Control: no-store`. Chromium's HTTP/1 connection limit and
  its resource scheduler can delay low-priority requests (async scripts,
  images) behind others, and its preload scanner fetches later scripts
  early; space the delays (100 ms or more) and do not compare the order of
  async scripts that a waiting parser could see early.
  A resource can also give (feature 10a of M8, for `fetch()` and CORS;
  `tools/probes/web-fetch-cors.json`): `status` (default 200); `headers`
  (an object of name to a string or a list of strings: the CORS headers,
  `Set-Cookie`, `Location`; a list repeats the header); `options`, the
  answer to `OPTIONS`: `"none"` (default: 404 without headers), `"deny"`
  (200 without CORS headers), `"permissive"` (204 that allows the request's
  origin with credentials, and its method and headers) or an object
  `{"status": 204, "headers": {...}, "max_age": 600}` (`max_age` adds
  `Access-Control-Max-Age`; without `status` and `headers` the object is a
  permissive answer with that max age). The server answers every method
  with the resource and listens on two ports, so a case has two origins:
  `$ORIGIN` (the page's) and `$OTHER` (`http://127.0.0.1:PORT2`) are
  replaced in the page, the resource texts and the header values, and
  `$FOLDER` by `case-N` (for an absolute `Location`). `__log` (relative to
  the page) answers a JSON array of the requests since the page was loaded
  (the page and `__log` are not listed): `method`, `path` (without the
  query), `server` (`main` or `other`), `origin`, `cookie`, `headers` (the
  `accept`, `authorization`, `content-type`, `range`, `referer`,
  `sec-fetch-dest`, `sec-fetch-mode`, `sec-fetch-site`, `sec-fetch-user`,
  `upgrade-insecure-requests`, `last-event-id` (M27 step 1),
  `access-control-request-*` and `x-*` request headers, sorted; M25 step
  1) and `body` (the first 200 bytes). Resources can also have `answers`,
  `hold_ms` and `socket` (M27 step 1, "Probe sockets and event streams").
  A GET of a `.html` path resets the log and is not logged (the case page);
  a document resource of a case that the log must list is named `.htm`
  (`tools/probes/referrer.json`). A case can then tell whether a preflight ran
  and whether cookies went; sort the list when the requests run in
  parallel. Cookies of the resources should have `Path=/$FOLDER/`: the
  Chromium context shares the jar of `127.0.0.1` between the cases. The log
  and `Set-Cookie` give the two browsers the same server; they do not run at
  the same time. The probes of feature 10b (`web-xhr.json`,
  `web-image-events.json`, `web-blob-formdata.json`) use the same keys. Their
  cases run in Rust with Chromium's values: `crates/engine/tests/probe_net.rs`
  runs every case against `Sim`, a simulation of this server in a fake
  `Fetcher` (the `resources`, `Cache-Control: no-store`, `OPTIONS` answers, the
  delays, both origins, `__log`), and `crates/web/tests/file_api.rs` runs the
  queries of the Blob and FormData file that need no network. The departures
  are rows in the two files. `crates/web/tests/xhr_limits.rs` checks the
  memory bounds of XHR, `FileReader`, `Blob` and Blob URLs with a test
  document that accepts the requests of scripts (`TestDocument::
  accepting_fetches` in `tests/common/mod.rs`) and gets the responses from
  the test (`ScriptRuntime::api_fetch_completed`).
- `scale` and `window` (file and case, optional; M24 step 1a): a device
  scale factor, and a case that runs in Chromium with a window for the
  browser's own zoom; see "Probe page zoom (M24 step 1a)".
- `steps` (case, optional; needs `"javascript": true`): input to send
  before the queries, in order, for the events of the user's input (M8
  feature 6d2). Chromium gets it through Playwright's mouse and keyboard
  (the case runs in a page of its own, so the pointer starts outside the
  document); swb through the `input.*` methods of the automation API
  (`swb --headless --js --steps=JSON`; a swb without `--steps` prints `not
  supported`). Each step is an object with one key:
  `{"click": "#a"}`, `dblclick`, `tripleclick`, `rightclick`, `middleclick` and `hover`
  take a CSS selector (the center of the first match; the Playwright forms
  `:visible` and `>> nth=N` are below) or `[x, y]` in
  viewport coordinates, and may have `"modifiers": ["Shift", "Control",
  "Alt", "Meta"]`; `mousedown` and `mouseup` take `"left"`, `"middle"` or
  `"right"` at the pointer position; `{"type": "abc"}` types text (a
  character that is not on the US layout is inserted without key events,
  as Playwright does); `{"key": "Shift+Tab"}` presses a key (`Enter`,
  `Tab`, `Space`, `ArrowDown`, `a`, ...); `{"keydown": "ArrowUp"}` and
  `{"keyup": "ArrowUp"}` press and release a key apart (M18 step 5: a
  held key, Playwright's `keyboard.down` and `keyboard.up`); `{"wheel": [dx, dy]}` turns the
  wheel at the pointer position; `{"wait": 100}` runs the event loop for
  100 ms; `{"focus": "#a"}` calls `focus()` on the element that the selector names
  (the forms below; a selector without a match is an error); `{"eval":
  "expression"}` runs a script; `{"record": "expression"}` evaluates the
  expression as `--eval` does and prints its answer line (`{"value": V}` or
  `{"error": "..."}`, the form of "The `--eval` contract" below) to standard
  output at that point of the steps, so that a tool can read the state of
  the page between steps (M9 feature 1; `swb_automation::run_steps` prints it
  too, for a Rust caller; the Chromium side of the probe tool only evaluates
  the expression, and `swbtools replay --record` is the Chromium way to read
  state between steps); `{"screenshot": "FILE"}` (swb only, M12 feature 1b;
  `swb --steps` and `swb_automation::run_steps`) writes a PNG of the
  viewport to FILE and logs `screenshot FILE` at level `info` (target
  `swb_automation::steps`), so that a log shows which messages came before
  it (`tools/osm_zagreb_records.py swb` splits the log at these lines; the
  probe tool and `replay` do not know the step);
  `{"viewport": [500, 600]}` resizes the
  viewport (Playwright's `set_viewport_size`; swb's `page.setViewport`);
  `{"colorScheme": "dark"}` sets `prefers-color-scheme` (Playwright's
  `emulate_media`; swb's `Page::set_color_scheme`; feature 7b2);
  `{"back": true}` and `{"forward": true}` go back and forward in the
  history of the tab (Playwright's `go_back()` and `go_forward()`; swb's
  `page.back` and `page.forward`; M8 feature 12a; a navigation to
  another document needs a `wait` step after it). A point step with a
  selector may have `"frame": "SEL >> SEL"` (M9 feature 11): CSS selectors of
  `iframe` elements from the top-level document (Playwright's
  `frame_locator`); the selector is looked up in that frame, and the click
  goes to the point in the page's viewport (Playwright's `bounding_box` of an
  element in a frame is in the main frame's viewport). A click by
  coordinates reaches a frame without it. Selector forms (M12 feature 4;
  `click`, `dblclick`, `tripleclick`, `rightclick`, `middleclick`, `hover` and `focus`;
  Playwright's, so that one steps file runs in both browsers): a CSS selector
  may end with `:visible` (keeps the matches that have a non-empty bounding
  box and `visibility` other than `hidden`; `opacity: 0` and a `display:
  contents` parent do not hide, and the content of a closed `details` has
  its open layout box, as in Chromium's `getBoundingClientRect`), then with
  `>> nth=N` (the N-th match, counted from 0, of what comes before; `nth=-1`
  is the last match; after `:visible` it counts the visible matches). The
  selector is `S`, `S:visible`, `S >> nth=N` or `S:visible >> nth=N`. Any other
  use of `>>` (a chain `a >> b`, other `nth` values) or of `:visible` (before
  the end of the selector) is an error that says the form is not supported;
  `>>` and `:visible` inside a quoted attribute value are CSS. A click moves the pointer first (also
  when it is there), as Playwright does. swb runs the tasks that are due
  after each step (a `javascript:` link, a `setTimeout(0)`), as Chromium runs
  them while Playwright waits for its next call. A failed step ends the
  steps; swb prints its message after the `--eval` lines. Playwright sends the events of
  modifier keys (`keydown` of `Shift`), and since M23 step 7a swb does too:
  `{"keydown": "Shift"}`, `{"key": "Control+Shift+a"}` and a point step with
  `modifiers` send `keydown` and `keyup` for each modifier (`key` `Shift`,
  `code` `ShiftLeft` or `ShiftRight`, `location` 1 or 2, no `keypress`), a held
  modifier gives its flag to the later input, and a second `keydown` of a held
  modifier has `repeat` (`tools/probes/modifier-keys.json`).
  `{"lockmove": [dx, dy]}` is the relative motion of the mouse while a pointer
  lock holds (M23 step 7a; swb's `input.pointerMotion`; Playwright's
  `mouse.move(dx, dy)`: headless Chromium measures the motion of a locked
  pointer from (0, 0), and sends a motion back to (0, 0) that a case must
  filter out by counting positive motion only; `tools/probes/pointer-lock.json`).
  Example: `tools/probes/web-input-real.json`
  (`"steps": [{"click": "#t"}, {"type": "ab"}, {"key": "Enter"},
  {"wheel": [0, 100]}]`). The Rust test `crates/automation/tests/
  real_input.rs` runs the cases of that file with the steps and compares
  the queries with the Chromium values in `tests/data/web-input-real.json`
  (made from `just probe --json`; `tools/swbtools` has no script for it:
  the file maps each case to the values of its `js` queries). The cases
  `history-back-forward` and `history-back-scroll` of that file cover the
  `back` and `forward` steps (the order of `popstate` and `hashchange`, the
  scroll after back and forward). `swbtools replay` runs the same steps
  with the same Python function (`probe.run_steps`), so that the step
  format has one implementation in Python.

Output, one line per value: `CASE  KIND  LABEL  VALUES`. A label is the
selector and the 1-based index among its matches (`#a > p[2]`; a selector
list is in parentheses: `(#a, #b)[2]`). `rects` adds `#N` for the fragment.

```
bfc-next-to-float  boxes  (#f, #b, #b > p)[2]  x=108 y=8 w=684 h=52
bfc-next-to-float  swb    (#f, #b, #b > p)[2]  x=108 y=8 w=684 h=52  dx=0 dy=0 dw=0 dh=0
```

`--json` prints the same data as JSON. `--case NAME` (repeatable) runs only
the named cases. A bad selector or expression gives an `error:` value, the
other queries still run, and the exit status is 1.

`--with-swb` also renders each case in swb (`--headless --test-fonts
--size WxH --dump-boxes`; binary: `--swb PATH`, `$SWB`,
`target/release/swb`, `target/debug/swb`; the last two are relative to
the current directory, so a run for another tree, such as the review
tree, needs `--swb` with that tree's binary; the first that exists is
used even when it is older than the sources, so rebuild the release
binary or pass `--swb` after a change). For each `boxes` element it
reads the same index of `document.querySelectorAll('*')` from swb's dump
and prints swb's box and the deltas below the Chromium line, with `!` if a delta is above
`--tolerance` (default 1 px). If the tag at that index differs, or only one
side has a box, it says so. For `ink` queries swb also writes a
full-page screenshot, and the probe computes swb's ink and bounding box
in Chromium's border box of the element: a line `swb ink=.. bbox=..
dink=..` follows, with `!` if the ink differs by more than 5 % (at
least 2) or an edge of the bounding box by more than the tolerance.
`rects` and `style` are Chromium only, and so is `js` in a case without
`"javascript": true`.
Exit status 1 if a compared box is outside the tolerance, a tag differs, or
swb fails; so `just probe --with-swb FILE` works as a quick check.

**JavaScript cases with `--with-swb`.** swb runs the case with `--js`. The `js` queries of the case
also go to swb, as `--eval=EXPR` (one argument per query, in the order of the
queries; the `=` form keeps an expression that starts with `-`, such as `-0`,
from being read as an option), and the probe prints swb's value under the Chromium line, with `!` and exit
status 1 if the printed values differ.

```
case  js     document.title  "done"
case  swb    document.title  "done"
case  js     1 + 1  2
case  swb    1 + 1  3  !
```

**The `--eval` contract** (implemented by M8 feature 4c2; promises that
timers settle since feature 5b; ADR 0028 section 17). `swb --headless
--js [--eval=EXPR]... URL`. swb must accept the
`--eval=EXPR` form with any EXPR, also one that starts with `-`. Directly
after the page's `load` event (Chromium's probe evaluates when navigation
returns at `load`, with no settle time; tasks that are due later, such as
timers, may not have run, so a case that needs them waits in the expression
with a promise), swb evaluates each EXPR in order as a classic script in the
global scope of the page (the value is that of the last expression
statement, as for Chromium's `Runtime.evaluate`; the evaluation is not in a
function), and, if the result is a promise, waits for it (as `await`: a
settled promise gives its value, a rejected one gives an error; swb runs
its event loop meanwhile, at most `--timeout` seconds, then the answer is
`{"error": "Error: the promise did not settle in time"}`). Between two
EXPRs swb runs the tasks that are due at that moment (feature 7b2), as
Chromium does between two calls of the probe: the notification of a
promise that one expression rejected fires before the next. It prints
exactly one line to stdout per EXPR, in order, and nothing else to stdout
(logs go to stderr):

- `{"value": V}` for a value, or
- `{"error": "NAME: message"}` for a thrown value (or a rejected promise).
  The probe compares the text after removing Playwright's `Page.evaluate: `
  prefix from Chromium's message, so `TypeError: x is not a function` must
  be the same in both; other thrown values (not an `Error`) are not
  specified.

`--eval-frame=PATH` (M9 feature 11, ADR 0031 section 10) sets the frame for
the `--eval` arguments after it: PATH is CSS selectors of `iframe`
elements from the top-level document, joined by ` >> ` (`#a >> #b`; the
first match of each selector must be an `iframe` with a frame); an empty
PATH goes back to the top-level document. The probe tool gives each `js`
query with `"frame"` this way (a `--eval-frame` before it when its frame
differs from the query before). A path that finds no frame gives the line
`{"error": "FrameError: no iframe matches ..."}`, and so does a frame without a
script runtime (past a budget of the page, or its runtime reached the heap limit):
`{"error": "FrameError: the frame has no script runtime"}`.

An `error` answer does not change swb's exit status. If the navigation
fails (a network error), swb prints no lines and exits with a status other
than 0. A response with an error status is a page, as in Chromium; swb
also gives a missing `file:` page a 404 response with a short body, so it
evaluates there, where Chromium's navigation fails. The probe
reads stdout after swb exits, so buffering does not matter.

V is JSON text for the same domain that the probe prints for Chromium:
`undefined` and `null` are `null`; `true`, `false`; a string with JSON
escapes (non-ASCII characters may be literal); an array (a hole or an
`undefined` element is `null`); a plain object (keys in the order of
`Object.keys`: integer keys ascending, then insertion order). Numbers are
the shortest round-trip decimal as `Number.prototype.toString` prints them
(`1`, `1.5`, `1e+21`), with these forms outside JSON: `NaN`, `Infinity`,
`-Infinity`, and `-0.0` for negative zero. The probe reads the line with
Python's JSON reader, which accepts these tokens, and prints the value in
its own form, so spacing and key quoting do not matter. The Chromium side
prints (Playwright's serialization): `undefined` as `null`, `NaN`,
`Infinity`, `-Infinity`, `-0` as `-0.0`, `1e21` as `1e+21`, a BigInt as an
integer, a function as `1` (measured), a symbol as `null`, a `Map` as `{}`;
a `Date` or an `Error` object gives an `error: the value is not JSON` row.
Queries must therefore return primitives, arrays and plain objects of these (convert other values in the expression: `String(x)`,
`JSON.stringify(x)`, `[...map]`); values outside this domain are not
compared. A line that does not follow the contract is printed as `invalid
answer: LINE` and counts as a difference, and so does a wrong number of
lines (`swb printed N answers for M --eval expressions`).

Case files that other people should reuse go in `tools/probes/`
(`example.json` shows the format). Scratch case files can live anywhere.
`tools/tests/test_probe.py` runs the example file.

The probe files of the M12 diagnosis (feature 1b; each ran three times in
Chromium 148 with equal output; the swb implementation did not exist then, so
every case differed under `--with-swb` except one of `web-osm-gaps.json`;
`web-workers.json` and `web-xml.json` are for features that left M12):
`web-workers.json` (16 cases: dedicated workers from a same-origin file and
a `blob:` URL, structured clone both ways, a transferred `ArrayBuffer`,
`importScripts`, `fetch` and `XMLHttpRequest` in the worker, timers,
`terminate`, the `error` event, the global scope, the message order, and
the message protocol of MapLibre's worker), `web-xml.json` (10 cases:
`DOMParser` with the XML types, the elements and attributes of the OSM
API's XML, namespaces, the `parsererror` document, `responseXML`,
`XMLSerializer`, `createDocument`, entities and limits) and
`web-osm-gaps.json` (10 cases: `ImageData`, Canvas 2D, `OffscreenCanvas`
and `createImageBitmap`, `Attr` as a node, Bootstrap's `sanitizeHtml`, a GIF
without a color table, WebGL detection, `structuredClone`, and the mouse
events after the content under a stationary pointer changes). Feature 2 of
M12 added to it: the sizes and errors of `ImageData`; more members of `Attr`
as a node (the `Node` members, `isEqualNode`, namespace lookups,
`compareDocumentPosition`, an `Attr` as the argument of `Node` methods); the
case `worker-stand-in` (`Worker`: the prototype, the checks of the
constructor, `postMessage` with a transfer list; it has `resources`, so the
page has an `http:` origin); `gif-without-color-table-pixels` (what Chromium
draws: opaque black, and a transparent frame without pixel data) and the cases
`input-scroll-after-script-value` and `input-scroll-typed-then-set` (the
`scrollLeft` and the pixels of a text field after a script sets its value).
`crates/automation/tests/osm_gaps.rs` runs the `js` queries of the 14 cases
against Chromium's values (`data/web-osm-gaps.json`, from `swbtools probe
--json`; the two `events-after-*` cases got a `hover` and a `wait` step
in M12 feature 3a, which made Chromium's events stable (three equal
runs). The
departures (Canvas 2D, WebGL, `OffscreenCanvas`, `SharedWorker`,
`scrollLeft` of a text field) are
rows of `SWB_VALUES` with their reasons. `crates/web/tests/osm_gaps_limits.rs`
holds the hostile cases (huge `ImageData`, 10,000 workers that get messages, an
element with 20,000 attributes) and the event of a failed WebGL context.
M12 feature 3a (hover state and boundary events after the content under a
still pointer changes): `tools/probes/events-after-layout.json` (13 cases, three
equal Chromium runs: a replacement by a timer and by a click handler, a
removed element, a class that moves the hovered element, an overlay that
appears and one that is hidden, a script scroll and a wheel scroll, a held
button, a change in an animation frame, and no change) runs in
`crates/automation/tests/events_after_layout.rs` against
`tests/data/events-after-layout.json` (the event order and targets, `:hover`
and `:active`); `crates/engine/tests/hover_refresh.rs` checks the counts and
bounds (no event without a change, no `pointermove` or `mousemove`, a pointer
outside the page, a held button, a frame document, one update per rendering
update for a ping-pong page and for a replacement in every frame). Hostile
cases `hover-update-ping-pong` and `hover-update-replace-every-frame`
(`tools/swbtools/hostile_cases/osm_gaps.py`).
M12 feature 3c (network completions in virtual time, ADR 0028 section 7
"Clocks"): `tools/probes/network-frames.json` (16 cases: `fetch()`,
`XMLHttpRequest`, an inserted image and an inserted script, each started in
a click handler, a timer, the parser or the `load` event, and in chains of 8;
each counts the animation frames between the start of a request and its
completion; three Chromium runs in
`crates/automation/tests/data/network-frames.json`, one list per run) runs in
`crates/automation/tests/network_frames.rs` with a virtual clock: swb's count
must be one that Chromium gave at that position in some run (a click request
has 1 frame in every run; the other requests have 0 or 1, depending on the
phase of the 60 Hz frames). `crates/engine/tests/held_completions.rs` checks
the order (the hover events of the new element under the pointer come before
the response of a click request, not before that of a timer request), the
order of 6 completions (the most that one host runs at once), a chain of 200 requests from a click (one frame),
no extra frame for a page with nothing pending, real time (no hold) and the
idle wait. Hostile cases `fetch-chain-10000-from-click`,
`fetch-10000-at-once-from-click` and `fetch-in-every-frame`, run in virtual
time with a replayed fixture (`tools/swbtools/hostile_cases/osm_gaps.py`).
M12 feature 4c (the bugs that the exit test found; every probe file ran in
Chromium and then with `--with-swb`):
`tools/probes/float-negative-margin.json` (65 cases: the min-content and
max-content contributions of floats with negative margins, before and after
the text, in flex items, grid items, inline blocks, floats, table cells and
nested; all equal under `--with-swb`) and the unit tests in
`crates/layout/src/intrinsic.rs`; `tools/probes/border-radius-sides.json` (26
cases of pixel grids: borders with unequal colors, widths and a transparent
side on circles, ellipses and rounded rectangles, and rounded boxes at
fractional positions; swb differs by anti-aliasing at the curve (up to 25
levels, flagged by `--with-swb`) but not in the join lines),
`tools/probes/border-radius-styles.json` (5 cases that stay different: `dashed`
and `dotted` sides do not follow rounded corners and `double` is solid on a
border with unequal sides) and `tools/probes/border-radius-pagination.json`
(the join of two links of a pagination: the square corner pixel is covered
0.79 in Chromium and 0.75 in swb, the background stays inside the border) with
`crates/paint/src/raster/tests/mod.rs` and
`crates/engine/tests/rounded_border.rs`; `tools/probes/mix-blend-mode.json` (46
cases: the 17 modes over three backdrops, groups with children, opacity,
isolation by stacking contexts (also a parent with `backdrop-filter`, and
frame documents), nested blends, rounded overflow clips, rotated and scaled
boxes, a blend with a `backdrop-filter` on the same box, SVG elements, an
inline box, the "(i)" icon, the computed value; 3 differ under `--with-swb`:
`box-hue` by 5 levels, the glyph edges of `inline-element` and `info-icon`)
with `blend_modes_match_chromium` and
`a_blend_group_in_a_clip_layer_blends_with_the_pixels_below_the_clip` in the
raster tests, `a_blend_mode_makes_a_group...` in `crates/engine/tests/page.rs`
and `crates/engine/tests/blend_mode.rs` (the cases of part 4d: transforms,
`backdrop-filter`, frames and SVG, with Chromium's pixels; hostile cases
`blend-in-4000-rounded-clips` and `blend-in-500-nested-rounded-clips`).
The two fast paths of M12 feature 5a have unit tests:
`crates/paint/src/raster/tests/blend.rs` (a blend group of one image
drawn directly against the layer path, pixel by pixel within the rounding
of ADR 0043: the 17 modes with opaque and translucent images, fractional
positions at scales 1 and 1.5, opacity, a clip through the image,
translation and scale, an isolating group, and Chromium's `box-*` values
with an image as the box) and `crates/paint/src/raster/composite.rs` (a
layer of opacity 1 composited by rows gives the same bytes as a full draw;
layers with many runs or mostly translucent pixels and layers outside the
surface fall back to the full draw). The image fast paths of M23 step 8c
(`raster/image_fast.rs`) have differential tests in
`crates/paint/src/raster/tests/image_fast.rs`: each compares the raster
with the fast paths and with the general path only (the test-only switch
`GENERAL_ONLY`) byte for byte: every source channel, source alpha and
backdrop channel at 1:1; 900 random draws (sizes, places, per-axis scales,
clips, opacity layers, scales and scroll offsets, partial rasters); large
targets (up to 12,000 px, where the bilinear path leaves surfaces above
8192 px to the general path); extreme scales; the voxel frame reduced; and
an image whose snapped area reaches a pixel beyond its tile;
`tools/probes/textarea-resizer.json` (36 cases:
the 18 x 18 corner of a text area and of scroll containers with `resize`, in
`both`, `vertical`, `horizontal`, `block`, `inline` and `none`, disabled,
read-only, `overflow` values, right-to-left, small and tiny boxes, other form
controls) with `crates/engine/tests/resize_handle.rs`. The "+" of the
zoom-in button (departure G of the OSM test) is the rasterization of an icon
font glyph: the probe cases that measured it (the glyph of `bi-plus-lg` at
every subpixel offset of its box, 23 pixels over 8 levels at each offset)
needed the local fonts of `fixtures/js/osm-zagreb` and are not in the
repository.

### IndexedDB

`crates/engine/tests/indexed_db/cases.js` has the cases of `IndexedDB` (ADR 0169): `cases` maps
a name to an async function that notes lines, and `runCase(name)` gives the lines.
`cases.json` has the lines of Chrome 159. The tests run the same file in a window, in a worker
and under GC stress. After a change of a case, measure it again:

1. Serve the folder from a server on `127.0.0.1` (a `file:` page has an opaque origin and no
   `indexedDB`), with a page `run.html` that loads `cases.js` and posts
   `{ name: await runCase(name), ... }` for all cases as JSON with an indent of 1 to the
   server.
2. Open the page in Chrome with `--headless` and a new `--user-data-dir`. The
   lines were measured without `--virtual-time-budget`.
3. Put the JSON in `cases.json`. A row in which swb follows the standard and not Chrome is
   listed in ADR 0169 section 7 and is not in the cases.
### Probe sockets and event streams (M27 step 1)

The case server (`tools/swbtools/probe_server.py`, with `probe_socket.py`; a change of the `socket` object of the log needs the same change in its Rust version, `crates/automation/tests/common/probe_socket.rs`) answers WebSocket handshakes
and gives a resource a different answer to each request, so that a case can measure `WebSocket`,
`EventSource` and `BroadcastChannel` in Chromium. The keys are resource keys (see "Probe Chromium behaviour"
for the others); `tools/swbtools/probe.py` documents each in detail.

- **`socket`** (RFC 6455, standard library only, one thread per connection; no TLS, so a case cannot
  measure `ws:` from an `https:` page: step 2 tests it with swb's own fake secure site). A request with
  `Upgrade: websocket` to the resource gets a `Session`: the handshake (`protocol`: `none`, `first` or
  `last` of the client's list; `fixed_protocol`; `refuse`: a status, also a redirect with `Location`;
  `never`; `bad_accept`; `headers`: `Set-Cookie`, `Sec-WebSocket-Extensions`), then `actions` in
  order, each after its `delay_ms`: `send`, `binary` (base64), `fragments` (also with pings between),
  `ping`, `pong`, `echo` (a mode: every complete data message comes back), `wait` (until the client has
  sent N messages; a time limit), `close` (code and reason; waits for the client's close frame, then ends
  TCP), `drop` (TCP end, or a RST with `"reset"`), `hold`, `invalid` (13 kinds of frame that a server must not
  send) and `raw` (bytes). The server answers pings, answers a client close frame with the same payload
  (`reply_close: false` keeps it silent and open), fails an unmasked client frame with 1002 and a client
  frame above 16 MiB with 1009. The connection lives until the client or the case ends (60 s at most);
  `CaseServer.close()` ends every connection and joins its thread.
- **The log** (`fetch('__log')`): the entry of the handshake has `query` and `socket` (`status`, `chosen`,
  `version`, `key_length`, `upgrade`, `connection`, `protocols`, `extensions`, `user_agent`, `header_names`,
  `frames` (what the server received: `op`, `fin`, `masked`, `len`, `text`, `hex`, `code`, `reason`;
  the first 1,000, then `frames_dropped` counts the rest) and `end`). A message is at most 16 MiB in all
  its frames (close 1009); a continuation without a message, or a data frame inside one, closes with 1002.
  Chromium splits a long message into frames of varying sizes, so a query that reads the frames of a large
  message joins the continuation frames. The log also keeps the `Last-Event-ID` request header.
- **`answers`** (a list in a resource): the first request gets the first answer, later requests the next,
  the last repeats; an answer has `text`, `delay_ms`, `content_type`, `status`, `headers`, `parts` and `cut`
  (and takes the type and headers of its resource unless it has its own); the log entry has `answer`.
  **`hold_ms`** keeps a body open after its last part, without `Content-Length`, until the client closes
  or the time passes: an event stream that stays open.
- Page scripts build URLs from `location` (`new WebSocket('echo')` or `'ws://' + location.host + dir +
  'echo'`; `$OTHER` is the second origin), wait with a loop on a condition (not on the clock), and
  read the log at the end. Cases with several queries or tasks whose order depends on timing (two
  workers that register at the same time, a timer against a network task) are left out or reduced to
  what is stable: each file ran three times with equal output.

| File | What it is |
|---|---|
| `tools/probes/websocket.json` (31 cases, one `js` query each, about 12 s) | Chromium 148's `WebSocket`: a talk (`ws-talk-text`, `ws-event-objects`: states, `url`, `protocol`, `extensions`, event classes and flags, the server log); `ws-binary-types` and `ws-send-values` (each `binaryType`, the send types and their coercions), `ws-buffered-amount`, `ws-large-messages`; closes (`ws-client-close`: codes and reasons with the frames the server saw; `ws-server-close`: code, reason, empty payload, 1005 on the wire, no reply; `ws-close-race`, `ws-close-without-reply`); failures (`ws-handshake-failures`: 403, 302, 200, wrong accept, 426, 500, 101 without upgrade; `ws-subprotocols`: first, last, none, one that was not offered; `ws-no-answer`; `ws-tcp-end`: FIN and RST with and without a message; `ws-invalid-frames`: 13 kinds, with the close codes and reasons that Chromium sends; `ws-blocked-ports`); messages from the server (`ws-server-messages`: text, binary, empty, fragmented, interleaved pings, unsolicited pong; `ws-split-utf8-in-frames`, `ws-ping-pong`, `ws-order-of-events`: events against microtasks); the handshake as sent (`ws-handshake-request`: `Origin`, cookies, protocols, `Sec-WebSocket-Extensions`, header names, the masked frames, both origins; `ws-set-cookie`, `ws-extensions`, `ws-cross-origin`); the calls (`ws-constructor-urls`: 39 URLs, `ws-constructor-protocols`: 26 values, `ws-call-errors`: `send()` before open, 23 close codes, 10 reasons, closed and closing states); a worker (`ws-in-a-worker`, `ws-worker-terminate`) and frames that go (`ws-socket-in-a-removed-frame`, `ws-reload-keeps-no-socket`). |
| `tools/probes/event-source.json` (18 cases, about 15 s) | Chromium 148's `EventSource`: the stream format (`es-parsing`: 18 streams with CR, LF and CRLF, a BOM, fields without a space or a colon, multi-line `data`, event names, `id` rules (NUL, empty, repeated, a leading space), an unterminated last event, 300 events, 100 KB lines; `es-stream-in-parts`: lines, blank lines, CRLF and the BOM split between chunks; `es-held-stream`); reconnection (`es-reconnect`: `Last-Event-ID` and the log, `es-reconnect-ids`, `es-retry-values`, `es-default-retry` (about 3 s), `es-network-error`: a cut body, `es-failed-reconnect`); the end (`es-failures`: 18 statuses and types: 204, 205, 404, 500, 502, 503, redirects, `text/plain`, charset and case of the type, `nosniff`); requests (`es-cors-and-cookies`: `withCredentials` against ten CORS answers, the cookies and `Origin` in the log; `es-cross-origin-reconnect`: no preflight; `es-request-headers`); the object (`es-close`, `es-constructor`: 14 URLs and 12 init values, `es-event-objects`); a worker and a removed frame (`es-in-a-worker`, `es-in-a-removed-frame`). |
| `tools/probes/broadcast-channel.json` (19 cases, about 7 s) | Chromium 148's `BroadcastChannel`: `bc-basic` (the sender does not hear itself, the event), `bc-names` (11 names, case, empty, `null`), `bc-delivery-order`, `bc-message-is-a-task`, `bc-many-receivers`, `bc-close` and `bc-late-joiner`; the structured clone (`bc-clone`: 43 values and the identities, `bc-clone-at-post-time`, `bc-transfer-and-errors`: the transfer list is ignored, 20 uncloneable values and their messages, `bc-large`); `bc-event-handlers`; documents and workers (`bc-same-origin-frame`, `bc-same-origin-sandboxed-frame`, `bc-cross-origin-frame` and `bc-sandboxed-frame` (not reached), `bc-removed-frame`, `bc-worker`, `bc-two-workers`). `onmessageerror` cannot be provoked (it needs a message that fails to deserialize; `SharedArrayBuffer` is undefined without cross-origin isolation). Tabs of one browser cannot be measured with the probe tool. |

Rerun: `uv run --project tools swbtools probe --json tools/probes/websocket.json` (also `event-source.json`,
`broadcast-channel.json`; `--case NAME`). Tests of the tool: `tools/tests/test_probe_socket.py` (the RFC
examples of the accept key and a masked frame, frames of every size in pieces, the cap, the handshake
checks, every action, the invalid frames, the log, `answers`, `hold_ms`, the shutdown of all threads, and
one case with a socket and an event stream in Chromium).

### Probe animations and transitions

M13 feature 1 (the diagnosis of videojs.org, docs/videojs-diagnosis.md)
decided how a test compares an animation or a transition with Chromium at a
fixed time: **a `js` query pauses every animation of the document and seeks
it, then reads computed styles**; a `pixels` or `ink` query of the same case
then sees the same time. The case has `"javascript": true` and `"animations":
true`. The pieces, as the three files below use them:

```js
function seek(t) { for (const a of document.getAnimations()) { a.pause(); a.currentTime = t; } }
// at('#a', ['opacity','transform'], [0, 500, 1000]): one line per time
function at(sel, props, times) { return times.map((t) => { seek(t); return t + ' ' + val(sel, props); }).join('\n'); }
```

`currentTime` is the time of the animation, with the delay included (an
animation with `animation-delay: .9s` starts to change at 900). It works for
`CSSAnimation` and `CSSTransition`; the sample does not depend on real time,
so three Chromium runs give equal output, and swb runs the same expressions
with `--eval` (`--with-swb`). Why this and not CDP's `Animation` domain
(`Animation.setPlaybackRate`, `seekAnimations`) or Chromium's virtual time
(`Emulation.setVirtualTimePolicy`): the expressions exercise the API that
swb must have (`document.getAnimations()`, `Animation.pause()`,
`currentTime`, `effect.getComputedTiming()`, `finished`) and the page's own
libraries use it (Base UI waits for `getAnimations().map((a) => a.finished)`
before it closes a popup); no Chromium-specific protocol is needed; and the
rows are plain text that the Rust tests of the features can compare, with a
tolerance for numbers.

Rules that the cases follow, found in Chromium 148:

- A transition or animation that has finished and has no fill is not in
  `getAnimations()`; seek inside the duration (`seek(t)` with `t` past the end
  of a transition that has no `forwards` fill leaves the list empty).
- Cases that start a transition with the pointer (`steps`: `hover`, `key`)
  use durations of 20 s, because the step takes some milliseconds and a
  transition of 200 ms would be over before the query; the timing function
  is the one under test, the sampled times are fractions of the duration.
  Transitions that a script starts (`classList.add`) use the page's own
  durations.
- A transition needs a style flush between the two states: read
  `getComputedStyle(el).prop` before the class change. An element inserted
  and changed in one task has no before-change style and gets no transition
  (`no-transition-on-insert`); an element that goes from `display: none` to
  `block` starts none either.
- Events (`animationstart`, `transitionrun`, ...) run in real time with
  durations of 40 to 400 ms and a `wait()`. The `elapsedTime` of `*cancel`
  events and of the end of a reversed transition depends on real time, so
  those rows print `~`. Event order is the order of the log.
- A real-time value must not enter a row (`currentTime` of a running
  animation, `pending`): the three runs would differ.

The probe files (Chromium 148, three runs each with equal output):

| File | Cases |
|---|---|
| `tools/probes/css-animations.json` (34) | The page's animations: `hero-reveal` (paused animations started by an attribute and `--hero-delay` that a script sets: `data-hero-ready`, delay 300 ms; `color`, `-webkit-text-stroke-color` with `var()` in the keyframes, `transform` from `translateY() scale()` to `none`, and the pixels), `hero-reveal-default-delay` (the 900 ms of `var(--hero-delay, .9s)`), `marquee` (`translate(-50%)` to `translate(0)`, 30 s, infinite), `spin-implicit-from` (only a `to` keyframe), `spinner-steps` (`steps(8, end)`, eight delays from a custom property, `--media-spinner-animation: none`), `bars-grow` (paused until `[data-animate]`, `forwards`, `var()` in a keyframe, `width` and `height` in percent), `shimmer` (`background-position`, `-webkit-background-clip: text`); and the general cases: 20 timing functions (the keywords, the page's `cubic-bezier()` values, `steps()` forms, `linear()` with points and with overshoot), a timing function inside a keyframe, fill modes with a delay, iteration count and direction, the `animation` shorthand and its longhands (also `var()` that is `none`), events (single, two elements and two animations, cancel by `display: none`, `animation-name: none`, `cancel()` and `finish()`, paused start), and `animation-api` (`CSSAnimation` members, `getKeyframes()`, `getComputedTiming()`, `getAnimations({subtree})`, `finished` and `ready`, `cancel()` rejecting with `AbortError`, `pause()` and `currentTime`). ADR 0044 added 17 cases: the interpolation of each value type (`interp-colors`, `interp-color-current`, `interp-transforms`, `interp-transform-decomposition`, `interp-individual-transforms`, `interp-filters`, `interp-box-shadows`, `interp-text-shadows`, `interp-background-position`, `interp-background-size`, `interp-lengths-numbers`, `interp-custom-properties`), the precision of the easing functions (`easing-precision-duration`, `easing-progress-precision`), the script overrides of CSS Animations 2 (`script-overrides`), the composite order of `getAnimations()` (`get-animations-order`) and Chromium's limits (`hostile-limits`). |
| `tools/probes/css-transitions.json` (42) | Hover and keyboard focus (`hover-colors-after`, `hover-scale-translate-opacity`, `focus-visible-colors`: `background-color`, `color`, `opacity`, `scale`, `translate`, with pixels and the box), `values-by-class` (16 properties at once: `width`, `height`, colors, `outline-offset`, `opacity`, `filter`, `backdrop-filter`, `left`, `top`, `box-shadow` with a list of another length, `background-size`), `individual-transform-properties` (`transform`, `translate`, `scale`, `rotate` together), `inline-style-spring` (the page's script: `transition: none` and an inline `transform`, then `transform 600ms var(--ease-soft)`) and the case without a flush, `attribute-popup` (an attribute; `transition-property` and `transition-duration` lists of different length, a delay list), `reverse-running-transition` (reversal, with a delay, and a change to another value), events (run, start, end; cancel, reverse, `finish()`), `transition-behavior-discrete` (`display` and `content-visibility` with `allow-discrete`, `normal`, lists), `interpolate-size` (`height` and `width` to `auto` and `max-content`, with and without `allow-keywords`; `CSS.supports` of the new names), `custom-properties` (registered `<percentage>` transitions, unregistered ones do not), `linear-overshoot` (the slider's `linear(0, -24 20%, ...)`), and `transition-api-finished` (`finished` of a popup's transitions, `transitionProperty`, `getAnimations({subtree})`); ADR 0044 added `events-order-many-properties` (the order of the events and of `getAnimations()` for six properties of two elements and an animation). The first row of `events-cancel-and-reverse` (three cancels from one change) gave the cancels of `e1` and `e3` in the other order in one of three runs on 2026-11-20. Feature 5 added `outline-offset-values`; its fix round 17 cases (`inherit-parent-child-start`, `inherit-parent-child-seek`, `inherit-child-restyled`, `inherit-grandchild`, `inherit-animated-parent`, `inherit-parent-reverse`, `shorthands-and-all`, `list-lengths-negative-delay`, `pseudo-elements-marker`, `shadow-tree`, `read-other-element`, `read-other-element-2`, `read-then-change`, `first-style-no-read`, `api-after-end-and-cancel`, `api-promises-after-end`, `calc-zero-percentage`; three equal runs on 2026-11-24); its second fix round 6 cases (`inherit-shared-siblings`, `inherit-shared-parent-stale`, `inherit-pseudo-text-only`, `inherit-pseudo-marker`, `inherit-long-animation-parent`, `inherit-long-animation-parent-no-read`; three equal runs on 2026-11-24). |
| `tools/probes/css-videojs-static.json` (8) | Pixels and computed values for what the videojs.org page needs and swb did not have before M13 feature 2: `box-shadow` (the Tailwind shadows, a ring, `inset`, a blur, rounded and clipped), `text-shadow` (`ink` and pixels), `-webkit-text-stroke` (the outlined title with `clamp()` and a transparent fill), `corner-shape` (`squircle`, `bevel`, `scoop`, `superellipse()`; with border and clip), `translate`, `rotate` and `scale` (the order with `transform`, percentages, three-value forms). |
| `tools/probes/css-videojs-support.json` (1) | The 689 declarations of the page's style sheets (180 properties, without `var()` values) that Chromium accepts: the rows list what `CSS.supports` rejects, so Chromium's rows are empty and swb's rows list its gaps (55 declarations of 29 properties on 2026-11-20). |

`tools/probes/css-animations-3a.json` (M13 feature 3a, 18 cases, three
equal runs) measures the properties: the values of the twelve longhands,
the shorthand and its serializations, blocks with lists of different
lengths, the aliases, inheritance, the resolution of `@keyframes`
(duplicates, `!important`, layers, `@media`, easings per keyframe) through
`getKeyframes()`, and (the review round) huge, infinite and NaN times,
counts and easing arguments (`number-ranges`), `@supports`, `@container`,
`@-webkit-keyframes` and `f64` offsets (`keyframes-conditions`), the
CSSOM of `@-webkit-keyframes` (`keyframes-cssom`,
`keyframes-rule-members`) and animated matrix pairs with percentages
(`matrix-percent`), and (the second review round) registered custom
properties animated and read at 250 and 500 ms (`registered-custom`: one
row per syntax type; `registered-tl-1` to `-4`: about 70 pairs of
`<transform-list>`; `registered-currentcolor`).
 Of `css-animations.json`, the row `timing(A()) + ' ' +
JSON.stringify(A().effect.getComputedTiming())` of `animation-api` (query
4) is not stable: `localTime` was 16.68 in one of three runs on 2026-11-21
(a running animation; the stored data has the two equal runs, 0).

Run one file: `just probe tools/probes/css-transitions.json`; with swb:
`just probe --with-swb --swb target/release/swb FILE` (every case differs
until the features of M13 exist; the baseline of 2026-11-20 is in
docs/videojs-diagnosis.md).

### Animations in the references

`reference`, `reference --js`, `replay`, `compare` and `js-survey` turn
animations off by one mechanism: after the load (and for fixtures with
JavaScript after the network is idle, the settle time and the fonts) they add
a style sheet with `animation: none !important; transition: none !important`
for every element (`browser.stop_animations`). Chromium's own
`animations: "disabled"` of `page.screenshot` then has nothing to act on. So the reference is the
base style of every element at the end of the load: the end state of a
reveal animation is the base style only when the page's CSS makes it so (the
hero of videojs.org does), and a transition that was running at that moment
is at its end value. Steps that run afterwards (`replay`, `compare --click`)
run with animations off as well. The Playwright flag is not the convention.

swb follows with `--animations off` (ADR 0044 section 10; on by default,
also in the GUI): the `animation-*` and `transition-*` longhands of every
element compute to their initial values from the start of each document.
`swb.py` passes it in `replay_options` (so `compare`, `compare --js`, `perf`
and `bench_command`) and in `probe_command` for a case without
`"animations": true` (Chromium's probe stops the animations of such a case);
`tools/snapshot.sh` passes it too. `serve_command` and `Browser.start` take an
`animations` flag (default on); `compare --click` passes false, as the
reference of the state runs without animations. `hostile_command`, the
GUI and the tests of M13 keep animations on. The automation method is
`page.setAnimations {enabled}` (docs/automation.md); the Rust helpers that
load fixtures for comparisons with Chromium's references call
`Page::set_animations(false)`. Chromium adds its sheet after the load, so a
script during the load sees animations there; none of the targets reads them.

`swbtools animation-survey [--js] [NAME...]` (M13 feature 1;
`tools/swbtools/animation_survey.py`) loads fixtures the same way without
turning animations off and counts: the animations that `document.getAnimations()`
lists after the settle time (by class, how many in the first viewport, how
many infinite, how many are gone 2 s later), the elements whose computed style
declares an animation or a transition (and the properties of the
transitions), and, with JavaScript on, the animation and transition events
since the start of the document (`started`: names of the animations and
properties). It writes `out/animations/NAME.json` (`--out` changes the
directory). `swbtools animation-cpu TARGET... [--js] [--scroll Y] [--seconds
N]` measures the CPU time of the Chromium processes (CDP
`SystemInfo.getProcessInfo`, by process type, as a share of one core) over
`N` seconds (default 10) after a 2 s wait, for the synthetic pages
`idle`, `spinner` (the player's buffering spinner) and `marquee` (the
page's) or for a fixture scrolled to `Y`. `--steps FILE` (M19 step 1b) runs
a JSON list of probe steps after the load (a game that must be started:
`tools/probes/rts-cpu-steps.json`), and `--chromium-arg=ARG` (repeatable) adds a
flag to Chromium's command line (`--chromium-arg=--js-flags=--jitless`); the
result lists the flags and, with `--webgl NAME`, the renderer string.

### Probe SVG text, dashes and SMIL (M17 step 1)

Target 11, the clock (senko.net/clock/), needs SVG `<text>`, `stroke-dasharray`
with an odd count and SMIL (`<animate>`, `<animateTransform>`). Five case
files (Chromium 148; three runs each, equal output except as noted) and
their answers as test data for steps 2 and 3. The committed JSON files are
the source of the cases (scratch scripts wrote them once and are not kept);
edit them by hand.

| File (cases) | What it measures |
|---|---|
| `tools/probes/svg-text.json` (55) | Inline SVG `<text>`: `x`, `y` (also lists, `dx`, `dy`, `rotate`), `text-anchor`, `dominant-baseline` (all values, with five sizes and eight font families), `alignment-baseline` and `baseline-shift`, fonts by attribute and by CSS (and which wins), `font` as an attribute, `system-ui`, fill, stroke, opacity, `paint-order`, gradient fill, `transform` on the text, on ancestors and by CSS, `rotate(a cx cy)`, the clock's label form (`<text x y fill font-family="system-ui,sans-serif" font-size="13" text-anchor="middle" dominant-baseline="middle">` in a counter-rotated `<g>`), `viewBox` scaling, whitespace, `tspan`, `use`, hit testing, and the text API (`getBBox()`, `getComputedTextLength()`, `getStartPositionOfChar()`, `getExtentOfChar()`). Each case gives `ink`, `getBBox()` and a few pixels. |
| `tools/probes/svg-dash.json` (96) | `stroke-dasharray` and `stroke-dashoffset` on `line`, `circle`, `ellipse`, `rect`, `path`, `polyline` and `polygon`: a list of 1, 2, 3 and 5 values, commas, units, percentages, `calc()`, zero, negative and invalid lists, offsets (positive, negative, larger than the pattern, units, percentages), the three caps, transforms, `vector-effect`, `pathLength`, the start point and the direction of each shape (pixels along the shape), and 18 cases of the clock's form (`stroke-dasharray = stroke-dashoffset = circumference`, `transform="rotate(-90,cx,cy)"`, at fractions of 0 to 1). `getTotalLength()` of circles. |
| `tools/probes/smil.json` (311) | SMIL on its own (`"javascript": true`, `"animations": true`; see the method below): the time origin of parsed, `innerHTML`, replaced, detached and shadow-root `<svg>`s; the script API; `animate`, `set` and `animateTransform` with `from`, `to`, `by` and `values`; `keyTimes`; `calcMode`; `dur`, `begin` (offsets, negative, lists, syncbase), `end`, `min`, `max`, `repeatCount`, `repeatDur`, `restart`, `fill`, `additive`, `accumulate`; the value types (numbers, lengths, colors, discrete strings, dash lists, `d`, `points`, transform lists); the animated value against author CSS, `!important`, the `style` attribute and the attribute; what `getAttribute`, `getComputedStyle`, `animVal`, `getBBox`, `getBoundingClientRect` and hit testing show; mutation during a run; structure (`href`, `defs`, `use`, `clipPath`, `pattern`, `foreignObject`). |
| `tools/probes/smil-3b.json` (96; step 3b, hand-edited like the others, answers in `tests/data/smil-3b.json`) | What step 3b needed beyond `smil.json`: `visibility`, `display`, `fill-rule` and `pointer-events` between two values and in lists (the switch at half and at equal parts), colors (`rgb()` with percentages and the modern syntax with alpha, `hsl()`, `lab()`, system colors, `currentColor` at either end, `inherit`, `none`, `url()`, `by`, `keyTimes`, discrete, `color`, `flood-color`), the value under a `to` and a `by` animation (author rule, `style` attribute, inherited, default), dash lists (different lengths, units, percentages, commas), `points`, `d` (relative to absolute, curves, arcs, lists), `additive` and `accumulate` for numbers, colors, lists, transforms and `set`, the order of the sandwich by begin, `set` without `to`, `systemLanguage`, `requiredFeatures` and `requiredExtensions`, percentages and mixed units of `width`, `r` and `y` (also in a `viewBox`), `cursor`, `font-size` in `em`, `stroke-width` in `mm`, a negative width. |
| `tools/probes/smil-clock.json` (44) | The clock page itself (`index.html` of the fixture and `tools/probes/earth-clock.js`, copied next to it by `files`), with a fixed clock (`now`, `now_frozen`) and `time_zone`: 12 first views at fixed times of day and of the year, 16 + 8 page times after the load (0 to 7200.25 s), seek order, the theme button, `update()`, the narrow window (400 x 800), midnight, and the mapping between `Date` and the SMIL time. |

Answers: `crates/engine/tests/data/svg-text.json`, `svg-dash.json`,
`smil.json`, `smil-3b.json` and `smil-clock.json` (compact, 0.69 MB together). Regenerate with

```
uv run --project tools swbtools probe --json --compact tools/probes/NAME.json > crates/engine/tests/data/NAME.json
```

and run it three times to compare the files. They are not byte-identical
between runs: in `smil-clock`, `ink` values vary by up to about 0.01 %
(the rasterizer; for example `motion-t61`, `first-view-month-end` and
`theme-dark-first-view`), and so do a few `pixels` rows of
`theme-dark-first-view`. The stored run is the first. Tests compare `ink`
with a tolerance (about 1 % of the ink), not for equality. Step 2 of M17
reads `svg-text.json` and `svg-dash.json` in `crates/engine/tests/svg_text_dash.rs`
(see the table of tests); step 3a reads `smil.json` and `smil-clock.json`
in `crates/engine/tests/smil.rs`.

**The time method** (Chromium 148). Chromium's SMIL runs on one timeline
for each outermost `<svg>`, in real time, so a test cannot wait for 3,600 s
and cannot read at a fixed time while it runs. The method is the one of
"Probe animations and transitions" with the SVG API:

```js
const s = clk();                // the clock's <svg> (a helper that the case adds to the page)
s.pauseAnimations();
s.setCurrentTime(59.5);         // SMIL time in seconds; any number, also backwards
// getComputedStyle(), getBBox(), getBoundingClientRect() now read that time;
// a later `pixels` or `ink` query of the case sees it too.
```

`at(t)` and `state()` of `smil-clock.json` do this and return the dash
offsets, the marker transform and the boxes of the markers and labels.
Facts (cases `origin-*`, `time-mapping-date-and-smil`, `api-*`):

- The timeline of an `<svg>` starts at 0 when the element is made (the
  parser, `innerHTML`, `createElementNS` and an insert) and runs in real time
  from the first rendering update after that: `getCurrentTime()` reads 0 in
  the same task and 0.0 to 0.02 a frame later; 0.5 s of `setTimeout` later it
  reads 0.5 (within 100 ms). A script that replaces the SVG (`update()` of the
  clock) gets a new timeline at 0; the old, removed SVG keeps counting (0.4,
  then 0.8 after 0.4 s more). A detached SVG stays at 0
  until it is inserted. A `display: none` or `visibility: hidden` ancestor
  does not stop the clock. A nested `<svg>` has its own timeline: the
  `setCurrentTime()` of the outer one does not move it.
- `Date` and the SMIL time are independent. The clock's `begin="-X s"`
  (X from `Date` at `update()`) makes the animation X seconds into its cycle
  when the timeline is at 0; at SMIL time t the phase is `(X + t) mod dur`.
  So "page time T after the load" is SMIL time T (within one frame and the
  time of the load, 10 to 30 ms): with the date running on from `now`, 1.5 s
  of real time after the load `Date` is 1.5 s later and `getCurrentTime()` is
  1.5. The load itself moves `X` by 10 to 30 ms, which is why the clock cases
  use `now_frozen` (swb: `--now MS --virtual-time`).
- `pauseAnimations()` freezes the time (the read stays at the set value),
  `setCurrentTime(t)` sets it (it throws `TypeError` for a missing argument,
  `NaN` and `Infinity`; a negative value is 0; `null` is 0), `unpauseAnimations()`
  continues from the set time. The time is a 32-bit float (`getCurrentTime()`
  after `setCurrentTime(0.001)` is 0.0010000000474974513; 123456.789 reads
  123456.7890625): compare numbers with a tolerance of 1e-4 s.
  After a seek back, an animation that has not begun at that time shows its
  base value again.
- Right after an `innerHTML` the computed style still has the base value;
  the animated value is there after the next rendering update (or a seek).

**Which values win** (Chromium; cases `css-*`, `observe-*`, `transform-*`):

- An animated attribute replaces the value of the attribute, of an author
  rule and of the `style` attribute (all three without `!important`), also
  `:hover` rules; an author `!important` and an inline `!important` beat the
  animation. When the animation ends without `fill="freeze"` the value
  returns to the cascaded one; with `freeze` the last value stays.
- `animateTransform` on `transform` is below an author `transform` rule
  (`rect { transform: translate(0,30px) }`): the animation has no effect,
  also with `additive="sum"`. Without such a rule it replaces the
  `transform` attribute, or with `additive="sum"` follows it (base, then
  animation).
- `getAttribute()` and the `style` attribute and `style.cssText` stay at the
  base value; `getComputedStyle()` has the animated value for every
  presentation attribute and CSS property (`width`, `r`, `cx`, `x`, `fill`,
  `stroke-dashoffset`, `stroke-dasharray`, `d`, `opacity`, `transform`);
  `r.animVal`, `getBBox()`, `getBoundingClientRect()`, `getScreenCTM()` and
  hit testing follow it. Attributes that are not CSS properties (`x2` of a
  `line`, `points`, `href`) show the animated value in the geometry only.
- The computed `transform` of an element with a running `animateTransform`
  is a `matrix(...)` also at the identity (`matrix(1, 0, 0, 1, 0, 0)`); when
  the animation has ended it is `none` (or the base).

**Compare swb with Chromium at the same time** (works items 1 and 2 of M17):

```
just probe --with-swb tools/probes/smil-clock.json
just probe --with-swb --case first-view-capture-time --case motion-t59_5 tools/probes/smil-clock.json
```

Each case runs in both browsers with the same page, the same fixed `Date`
and the same `js` queries (`at(T)`, `state()`), then `ink` and `pixels` of
`earth-clock`: Chromium from its screenshot, swb from its full-page
screenshot at the end of the case. This needs `pauseAnimations()`,
`unpauseAnimations()`, `animationsPaused()`, `getCurrentTime()` and
`setCurrentTime()` on `SVGSVGElement` in swb: the cases (and the
`smil.json` ones) use no other way to choose the time. Before M17 step 3
(80868e5) swb had none of them, so every `at(T)` row differed. The
alternative, to wait in swb's virtual time, would need one expression for
swb and one for Chromium, and Chromium cannot reach 3,600 s. The current
numbers (`just compare --js senko-clock`: geometry 1.0000, pixels 0.9996) are
in `crates/engine/tests/m17_exit.rs`, item 1.

**What each part costs** (from the answers; what step 3 needed, done in steps
3a and 3b except the items of the last bullet):

- Cheap: `animate`, `set`, `animateTransform`; `from`/`to`/`by`/`values`;
  `calcMode` `linear` and `discrete` (discrete: the value changes at the
  `keyTimes`, with no `keyTimes` at equal parts; from/to discrete flips at
  half the duration); `keyTimes` (checked: the count must equal the number of
  values, the first must be 0 and for `linear` the last 1, no decrease;
  otherwise the animation has no effect); `dur` with units and clock values;
  `begin` and `end` as offsets and lists; `repeatCount` and `repeatDur`;
  `fill`; `additive` and `accumulate` (both exact: `accumulate="sum"` adds the
  end value of each cycle); `restart`; numbers, lengths, colors and transform
  lists; the discrete strings (`visibility`, `display`: flip at half).
- Costs more: percentages and `em` in lengths; `d` and `points`
  (interpolate only when both lists have the same commands: otherwise a flip
  at about half); `stroke-dasharray` (the same length interpolates, other lengths flip at
  half); `href`; `attributeType`; two animations on one attribute (the one with
  the later begin wins, then the later in the document; `additive="sum"` adds
  in that order).
- Not needed for the clock and expensive or odd: `calcMode="paced"` and
  `"spline"` (`keySplines` can reuse the CSS Bézier), syncbase
  (`begin="a.end"`, `a.begin+1s`: Chromium supports it), `animateMotion`
  (Chromium supports it; `animateColor` and `discard` it does not), `min`
  and `max` (Chromium's answers for a `min` longer than `dur` are odd: the
  value at the end of the minimum is neither `to` nor the base), `wallclock`
  (ignored), `begin="click"` (never fires without input).

The details that step 3 reproduced are in `docs/milestone-records.md` (M17,
"Step 1 results").

### Probe Canvas 2D and the racing game (M18 step 1)

Target 12, the racing game (iso3200.net/super-on-and-off-road/), draws its one
480 x 300 canvas with Canvas 2D from 17 scripts. M18 step 1 recorded what
Chromium 148 does; the tests of steps 2 to 7 compare swb with these files.
The JSON files are the source of the cases
(scratch scripts wrote them once and are not kept); edit them by hand.

Fixtures (the game's author allowed their commit with attribution, ground
rules 2026-12-07; `ATTRIBUTION.md` in both directories, an entry in
`THIRD_PARTY_NOTICES.md`):

- `fixtures/pages/super-on-and-off-road` (JavaScript off; the page, the
  style sheet and the font; reference and a row in `fixtures/scores.json`: all
  four scores 1.0000, a black canvas as in Chromium).
- `fixtures/js/super-on-and-off-road` (JavaScript on, named in `.gitignore`):
  22 responses: the page, the style sheet, the 17 scripts, the font, and the
  GET answers `api/status.php` and `api/records.php` (the game asks for both on
  the title screen, after the boot, so a plain capture misses them). Captured with
  `just capture --js --force --no-writes --steps tools/probes/race-capture-steps.json
  https://iso3200.net/super-on-and-off-road/ super-on-and-off-road`: the steps wait 12 s on the title
  screen and press Enter (a race on Dust Bowl starts). `--no-writes` (new,
  `Recorder(block_writes=True)`) fails every request that is not `GET`, `HEAD`
  or `OPTIONS` and logs it, so that no record or ghost lap reaches the game's
  server (the game sends `api/records.php` `POST`s when a race ends or is
  left after 1 s; none was blocked in the capture). Neither browser asks for the
  icons in headless mode, so the fixture has none. `_clear` of a recapture
  keeps `ATTRIBUTION.md` and `OFL.txt`.

| File (cases) | What it measures |
|---|---|
| `tools/probes/canvas-2d.json` (108) | The Canvas 2D that the game uses, with its argument forms and the neighbours. The `js` value `R` of a case is an object of named results; a canvas is read with `getImageData` (`P` one pixel, `D` a rectangle as run-length coded `rrggbbaa` words: `ff0000ff*3`, `H` a hash). `fillRect` and `clearRect` (whole, fractional, negative, degenerate, outside); `fillStyle` (89 strings: hex of 3, 4, 6 and 8 digits, `rgb()`, `rgba()`, `hsl()`, `hwb()`, `color()`, `lab()`, `oklch()`, `color-mix()`, names, system colors, 30 invalid ones, and non-strings) with the pixel and the serialization; `globalAlpha`; `globalCompositeOperation` (29 cases: the 26 operations of the spec, one case each, over 8 destinations x 8 sources by a fill, by a `drawImage`, by a `drawImage` at alpha 0.5 and onto a `putImageData` destination; the names and invalid names; the game's layers; the area outside the source shape); `drawImage` (3, 5, 9 arguments; smoothing off and on at scales 0.25 to 4; the quality; fractional destinations; the alpha and the operations; the destination canvas as source; an `<img>` source from a data URL; errors; transforms and clips; the origin-clean flag: a `file:` image taints the canvas, a new size and `reset()`, a broken image; M18 step 2b added the case `drawimage-taint`); `getImageData`, `putImageData` (3 and 7 arguments), `createImageData`, `new ImageData` (the premultiplied round trip for every alpha 0 to 255; forms and errors); paths (`rect`, `moveTo`, `lineTo`, `closePath`, `arc`, `ellipse`, fill rules, `clip`, `save` and `restore`); transforms (`translate`, `rotate`, `scale`, `setTransform`, `transform`, `resetTransform`, `getTransform`) on fills, `drawImage`, text and clips; linear and radial gradients (the game's forms, stops, errors, degenerate cases, transforms, `globalAlpha`); text (`document.fonts` `load`, `check`, `ready`, `status`; `font` strings; the Press Start 2P pixel rows at 8, 16, 24 and 32 px; `textAlign`, `textBaseline`, fractional positions; the fallback fonts); the canvas element (`width` and `height`, `getContext`, the CSS scaling with `image-rendering: pixelated; image-rendering: crisp-edges` at the `fit()` steps of the game for nine window sizes, with `boxes` and `pixels` rows of the element). |
| `tools/probes/race-game.json` (54) | The case `init-script-contract` (the init script alone: swb already gives Chromium's values for its five queries) and 53 cases of the game itself, from the fixture's files (`files`: the 17 scripts, the font and `tools/probes/race-init.js`, in a flat directory, over `file:`), driven by the method below: the loading screen at 3 frame lengths, the title at 3 to 1,140 frames, 10 menu cases (arrow keys, WASD, the kinds of race, the tracks, the driver name, the high scores, the presentation view, `M`, `N`, `L`), a race from the menu (countdown, GO, 400 frames, pause, restart, quit), `?demo` at frames 1 to 1,418 and `?demo&t=N` for N = 1 to 75 (the finish and the results), the other tracks, `?records`, `?fps`, 11 driving cases (arrow keys and WASD, steering both ways, braking, reversing, coasting, a false start, a lap of 1,000 frames), and 5 cases with real keys through swb's own input path (`real-keys-*`, M18 step 5: the menu letters, the up arrow, steering, WASD with braking, pause and quit). Each query records the game's state, the FNV-1a hash of the 480 x 300 canvas and (first, last and every third query) 540 sample points. |
| `tools/probes/race-init.js` | The init script of the method. |
| `tools/probes/race-capture-steps.json` | The step groups of the capture. |

Answers: `crates/engine/tests/data/canvas-2d.json` and `race-game.json`
(compact). Regenerate with

```
uv run --project tools swbtools probe --json --compact tools/probes/NAME.json > crates/engine/tests/data/NAME.json
```

Run-to-run variation: none was seen. Three runs of each file, started at the same
time, gave byte-identical output (the `pixels` rows too).

**The game's states** (`race-game.json`, `race-init.js`). The game advances by
`requestAnimationFrame` (a step of 1/60 s per accumulated interval), builds
cars while `performance.now()` is within 3 ms of a frame's start, and boots
after `document.fonts.load` or 2.5 s. `race-init.js` (a `<script>` before the
game's, the same file in Chromium and in swb, in the case's `files`) makes the canvas
a function of the frame count:

- `requestAnimationFrame` only queues; `await __go(n)` runs n frames at the
  times 1,000 + k * (1000 / 60) ms (`now` of each callback), then lets the
  microtasks run (12 times `await 0`, so the boot's `await` and the
  promises of the game run between frames). The real frame loop never runs.
- `performance.now()` is virtual: the frame's time plus 0.25 ms for each call
  (`window.__PERF_STEP`, set before the file, changes it: the loading cases use
  1 and 5 ms), so the game's slices of 3 ms and 20 ms are 12 and 80 calls on
  any machine.
- `Math.random` is a seeded generator (the AI drivers, particles and sparks
  use it), `crypto.randomUUID` gives a fixed value (the driver name of the title
  comes from it: K. LOPRAIZ), `localStorage` is cleared, `indexedDB` and
  the Web Audio constructors are `undefined` (no sprite cache and no sound, as in
  swb; with audio the `Math.random` sequence would differ), and `fetch`
  rejects at once (the game's calls fail; the page is a `file:` page, so
  `Status.check` returns at once anyway).
- `await __run([[frames, ['ArrowUp', 'ArrowLeft']], ...])` presses keys
  (synthetic `keydown` and `keyup` on the window, which the game listens to)
  and runs the frames; `__tap(code)` presses for 2 frames and waits 3;
  `__state()` reads the screen's class name, `sel`, the fade, the track, the
  race's time and every car's `[human, name, x, y, heading, speed, lap,
  progress, finished]`, and the number of particles; `__hash()` and `__grid()`
  read the canvas; `__look()` and `__lookg()` give the state and hash (and the
  grid).
- The case has `now` and `now_frozen` (2026-12-07T12:00:00Z; the game reads
  the date for the winter dress and the sun), the zone Europe/Zagreb, and the new
  key `query` (`"query": "?demo&t=10"`, the query string of the page in both
  browsers).
- A step `{"eval": "__go(60)"}` and a `js` query that returns the promise
  work in swb too, because everything that waits is a microtask. One case
  (`menu-real-keys-to-race`) uses real key events (`{"key": "Enter"}`) between
  `__go` steps, to compare the browsers' own input path.
- Limit: the case measures what the game draws and does, not the page's network
  (the fixture's `api/*.php` answers are not used by the probe; the `compare --js`
  of the fixture uses them). The synthetic key events do not go through
  swb's input code. A race cannot be driven round a lap by a fixed key
  sequence that is also meaningful: the drive cases are 100 to 1,000 frames
  of straight driving, steering and braking, and they end at walls; the state
  after them is exact (the same in three runs).

**The test of the game's cases** (M18 step 5, ADR 0051 section 14):
`crates/automation/tests/race_game.rs` runs the cases of `race-game.json` in swb
with Chromium's answers in `crates/engine/tests/data/race-game.json`. It lives in
`swb-automation` because the key steps (`key`, `keydown`, `keyup`: swb's own input
path) are run by `run_steps`. The `state` of every row is compared exactly (the
screen, the selection, every car's position, speed and lap), the FNV hash of the
canvas, the grid of 540 points and the 24 x 15 block means (`__lookg`) per
channel, the `pixels` rows (the screenshot under the canvas) and the `boxes`
rows. The state is exact in all 54 cases; the pixels are not (the hash differs in
all but a few rows): `DEPARTURES` has one rule per case with the largest
difference of the grid and of the block means that the run measured (up to 4 and 1
levels; the cause is the anti-aliased edges of curves), and the test fails if a row differs more or if the maxima
are no longer reached (`SWB_RACE_REPORT=1` prints every row and does not fail;
`SWB_RACE_CASES=a,b` runs some cases; `SWB_RACE_WORKERS=n` the number of cases at
once, 3 by default). The limits of a script are real time, and the game's boot is
one task of 3 to 4 s, near the 5 s that the browser gives a task. The test compares
values, so it gives a task 60 s and a case 300 s (`ScriptLimits::Long`, M22 step
3.5): with the browser's limits its result depended on the load of the machine. Two
cases have a task of 3.9 s or more (`demo-t75-finish`, `demo-track-4`): `EXCLUDED`,
run by the ignored test in the release build with the browser's own limits, where
they pass (`cargo test --release -p swb-automation --test race_game -- --ignored`).
`menu-track-row-switch` has two of its switches of track (a switch is one task of
1 to 5 s; the third and fourth of the first version passed the limit).

**Which Chromium rules the cases show** are in `docs/milestone-records.md` (M18,
"Step 1 results"). Where a case shows noise that an implementation can not copy
exactly: Chromium dithers gradients (the sample row `game_fx_stops` of
`gradient-linear-rows` has +-2 noise in each channel; swb dithers the same way since
step 5 and is exact, the cases `gradient-dither-*` of `canvas-2d.json`), and the edge pixels of
paths and rotated draws come from its rasterizer (a tolerance of a few
levels).

**Capture options** (M18): `capture --no-writes` as above. The probe key
`query`, with a test in `tools/tests/test_probe.py`.

**The test of the Canvas 2D cases** (M18 step 2a, ADR 0051):
`crates/engine/tests/canvas_2d.rs` runs the 108 cases of `canvas-2d.json` in swb
and compares the result object `R` of each case key by key with Chromium's
answers (numbers within 1e-6; the pixel lists of `D()` exactly, or, for the
keys of fills under a rotation, per premultiplied channel within the
tolerance of `LIST_TOLERANCES`), the
`boxes` rows within 0.5 px and the `pixels` rows within 2 levels. The probe
tool rounds the corner of a `pixels` area half to even (Python's `round`),
and so does the test. What swb does not do as Chromium does is a departure by key
or by case with its reason (`DEPARTURES`), and points of
`pixels` rows can depart too (`PIXEL_DEPARTURES`). A departure that is equal
to Chromium now fails the test: remove it when swb implements the member.
`SWB_TOL0=1` (below) sets every tolerance to 0 to measure them. The composite tables also run without JavaScript in the unit tests
of `swb-canvas` (`composite/tests.rs`, reading the same answers file).

**`drawImage`** (ADR 0051 section 9): the case page serves `data:` URLs (the
`<img>` of `drawimage-image-element`) and its `files` over `file:` (the tainting image of
the new case `drawimage-taint`: a `file:` image is another origin from the `file:` page). The
keys of `drawimage-*` and the `image` and `image_alpha50` tables of the composite cases
are equal except the departures in `DEPARTURES`: `globalAlpha` on an image
(`ALPHA_IMAGE`, one level off in some cells), `medium` (5 pixels of 370 one level off) and the
rotated edges (the tolerances of `LIST_TOLERANCES`). The unit tests of `drawImage` are in
`crates/canvas/src/image/tests.rs`.

**Paths, `clip`, gradients, `isPointInPath`** (ADR 0051 section 10): the
cases `path-*`, `gradient-*`, `composite-clip-and-restrict-to-source-area`,
`composite-fillrect-translucent-on-gradient-bg` and the path and clip keys of
`clearrect-state`, `state-save-restore`, `canvas-element-width-height` and
`drawimage-transforms` are compared in the same way, with tolerances per case and key
(`LIST_TOLERANCES`: one value per key, the measured maximum per premultiplied channel; a key that is not
listed is exact; key `*` for a whole case): curves per key up to 81 (a circle of radius 3.5; most
below 55), the stars of `path-lines-and-close` 15 and 8, `triangle_frac` 6 (the other keys of that case are
exact), a gradient on a circle of radius 6 60 (the circle's
polygon, not the gradient), a gradient on a rotated rectangle 21 (gradients are dithered as
Chromium does since step 5, and exact). `SWB_TOL0=1 cargo test -p swb-engine
--test canvas_2d` sets every tolerance to 0, so that the failures list every key that differs (the
measurement of the table). `createPattern` (`gradient-radial-errors`
`pattern_canvas`) is a departure. The unit tests of paths, clips and gradients are in
`crates/canvas/src/paths/tests.rs`, `path.rs`, `raster.rs` and `gradient.rs`. Hostile
cases `canvas-path-*`, `canvas-clip-*` and `canvas-gradients-*` in
`tools/swbtools/hostile_cases/canvas.py`.

**Text, `document.fonts`, `toDataURL`** (ADR 0051 section 13): the 8 cases `font-*` and `text-*`
and the text keys of `state-save-restore` and `canvas-element-width-height`. Equal to Chromium:
`font-loading-states` (but the fallback text before the load), `font-api-load-check-forms`,
`font-property-values`, `text-pixel-font-sizes`, `text-pixel-font-exact-rows` (the pixel font byte for
byte) and the alignment and baseline keys. Departures: `text-fallback-fonts` and the fallback text of
`font-loading-states` (`SYSTEM_FONT_TEXT`: the system fonts are hinted in Chromium, and its `top` baseline
of the sans and serif families is 1 or 2 px higher), the hashes of a text at a fractional x
(`TEXT_COVERAGE`: one level off in some pixels), `measureText`; the text keys with a gradient, a `maxWidth`
or a fractional translation are compared within 1 or 2 levels (`LIST_TOLERANCES`). A text probe needs
a `file:` page with the font in `files` (the case page serves them). More tests: `crates/engine/tests/canvas_text.rs`
(`common::open_site` serves a font, a 404 and a picture of another origin), unit tests in
`crates/canvas/src/text/tests.rs`, `png.rs` and `crates/style/src/cssom/canvas_font.rs`, and the hostile cases
`canvas-text-*`, `canvas-fonts-load-in-a-loop` and `canvas-to-data-url-huge`. The AWS WAF script of Ars Technica
runs without a console error (`CANVAS_GAP_ERRORS` in `ars_technica.rs` is empty; it needs `strokeText` and
`stroke`, which draw nothing).

### Probe strokes and the strategy game's interface (M19 step 1a)

Target 13, the strategy game "Fogbound Frontier"
(senko.net/vibecode-bench/2026/rts-opus-5.5.html), is one HTML file with one
inline script, an HTML interface and two canvases. M19 step 1a implemented
nothing: it made the fixtures and recorded what Chromium 148 does for the
three things that steps 2 and 3 build (Canvas 2D strokes, CSS
`radial-gradient()`, the `ch` unit). The JSON files are the source of the
cases (scratch scripts wrote them once and are not kept); edit them by hand.

Fixtures (the page is the owner's own, ground rules 2026-12-04; both are
committed, `.gitignore` names `fixtures/js/senko-rts`; fonts in
`THIRD_PARTY_NOTICES.md`):

- `fixtures/pages/senko-rts` (JavaScript off; 6 responses, 0.63 MB with the
  reference): the page, the Google Fonts style sheet and four WOFF2 files
  (Alegreya Sans 400, 700 and 800, IM Fell English SC). A row in
  `fixtures/scores.json`: geometry 0.9827, pixels 0.9655 (the overlay's
  `radial-gradient()` and the `ch` boxes, see below).
- `fixtures/js/senko-rts` (JavaScript on; 7 responses, 0.34 MB): the same plus
  Alegreya Sans 500. Captured with `just capture --js --force --no-writes
  --steps tools/probes/rts-capture-steps.json
  https://senko.net/vibecode-bench/2026/rts-opus-5.5.html senko-rts`: the
  steps wait on the title screen, open and close the help screen, start the
  game, wait 6 s, and load the five faces with `document.fonts.load` (the
  weight 500 is not used by the page; the capture loads it on request, so
  that the fixture holds every weight that the style sheet offers).
  `reference --js senko-rts` writes `out/js-reference/senko-rts/`.

| File (cases) | What it measures |
|---|---|
| `tools/probes/canvas-strokes.json` (30) | Canvas 2D strokes, 1,457 keys, each a whole small canvas (16 x 16 to 80 x 72) read with `getImageData` as the run-length coded `rrggbbaa` words of `canvas-2d.json` (`D`, `A`, `H`), made by `S(w, h, fn, bg, color)` (a new canvas, an optional opaque background, a stroke colour, the drawing). Cases: `stroke-state-defaults` (the getters' defaults, 23 `lineWidth`, 14 `miterLimit`, 13 `lineDashOffset`, 13 `lineCap` and 10 `lineJoin` values with the value that stays, 32 `setLineDash` arguments, `save`/`restore`, the reset by `width`, `height` and `reset()`), `stroke-style-getter`, `stroke-line-horizontal`, `-vertical`, `-diagonal`, `-shallow` (widths 0.5 to 16 at whole and half coordinates, reversed, fractional ends), `stroke-caps` (3 caps x widths 1, 3, 9, 16 x 5 placements), `stroke-joins-miter`, `-round`, `-bevel` (angles 170, 90, 45, 15, 5 degrees, widths 2, 6, 10, miter limits 10, 1, 2, a rotated wedge, half-pixel vertex), `stroke-miter-cutoff` (limits 1 to 100 with the angle in steps of 0.25 degrees around `2 asin(1 / limit)`: the x of the tip and the pixel count), `stroke-subpaths` (open and closed, `closePath`, several subpaths, self-crossing and overlapping paths with a translucent colour, the path after `stroke()`), `stroke-zero-length` (16 kinds of empty subpaths x 3 caps x widths 1, 4, 9 x whole and half position), `stroke-rect` (17 rectangles x 5 widths, negative and zero sizes, joins and caps, the path after `strokeRect`, dashes, non-finite arguments), `stroke-arcs` (radii 9 to 30, widths 0.6 to 9), `stroke-ellipses` (the selection ellipse `ry = 0.48 rx`), `stroke-curves` (the game's `rrect` by `arcTo`, quadratic and cubic curves), `stroke-dash-patterns`, `-offset`, `-shapes`, `-degenerate`, `stroke-transforms` (`scale(2, 2)`, `(2, 1)`, `(1, 0.48)`, `(-1, 1)`, `rotate`, skew, singular matrices, the transform at path time against stroke time), `stroke-hairlines` (widths 0.01 to 1.5 on lines, circles and polygons, the threshold at a device width of 1 for lines under `scale(2, 1)` and others), `stroke-styles` (alpha, `globalAlpha`, linear and radial gradients), `stroke-opaque` (strokes on white, brown and green), `stroke-vs-fill` (a stroke and the fill of its outline, with a `same` flag), `stroke-clip-composite` (clips, 15 composite operations, shadows) and `stroke-extremes` (huge and tiny widths, dashes, miter limits and coordinates, paths of 100,000 segments: the number of covered pixels and the hash), `stroke-canvas-element`; step 2b added `stroke-close-degenerate` (86 keys: `rect()`, `closePath()` once and twice after a polygon, `moveTo` and an arc, closed triangles, with the three caps at widths 1 and 4; `getLineDash().length` after lists of 2 to 1,000,000 entries and the hash of a stroke with them). |
| `tools/probes/css-radial-gradient.json` (28) | `pixels` rows (about 140 points per box) of `radial-gradient()` and `repeating-radial-gradient()`: the shapes and the default size; the four size keywords for a circle and an ellipse, with `at 30% 40%`, with the keyword in either order, at a corner and outside the box; explicit sizes (lengths, `em`, percentages, zero, negative: invalid ones paint nothing); 19 positions; 19 stop lists (hints, equal positions, decreasing positions, stops past 100 %, a single stop, premature stops); 14 translucent pairs over white, brown and dark pages (the page's `rgba(8,10,14,0.35)` to `rgba(8,10,14,0.86)`); 15 repeating forms; 20 `background-size`, `-repeat`, `-position`, `-origin` and `-clip` forms and layers; text over a gradient, gradient over gradient, `opacity`, `border-radius`, a transform; boxes from 1 x 1 to 600 x 30; the overlay form on a `position: fixed; inset: 0` box over six pages at 1280 x 800 and one at 375 x 667; a dither case; 22 syntax and invalid forms (`in oklab`, `in hsl longer hue`, trailing commas, two hints in a row). |
| `tools/probes/css-ch-unit.json` (5) | `ch` and `ex` boxes in the page's fonts (`files`: the fixture's WOFF2 files): the five faces, fallback stacks, `ch` in `calc()`, `max-width`, padding and margin, with `letter-spacing`, `font-size-adjust`, `zoom`; the lede and the selection paragraph in their real form (`boxes`, `rects`, `style`); `text-wrap: balance` (`rects` of the lines, `ink`). |
| `tools/probes/rts-interface.json` (6) | The other CSS of the interface, with `pixels` rows: `filter: grayscale(0.85) brightness(0.55)` on an icon and `brightness(1.07)`; the inset shadow of `#view::after`; the card's three-layer `box-shadow`; `box-shadow` blur 10 to 100; the same shadow on nine variants of a box (`rts-card-shadow-bisect`); the text shadow of the hotkeys and the wood background. |
| `tools/probes/rts-capture-steps.json` | The step groups of the JS-on capture. |

Answers (compact): `crates/engine/tests/data/canvas-strokes.json` (1.0 MB),
`css-radial-gradient.json` (0.75 MB), `css-ch-unit.json` and
`rts-interface.json`. Regenerate with

```
uv run --project tools swbtools probe --json --compact tools/probes/NAME.json > crates/engine/tests/data/NAME.json
```

Run-to-run variation: none. Three runs of each of the four files, started at
the same time, gave byte-identical output. No timing is in the answers (the
cases of `stroke-extremes` report pixel counts and a hash); Chromium's
times for those cases were measured once: the longest was 250 ms (100,000
arcs).

**The conventions of the stroke cases.** A case returns an object `R` of keys,
each a canvas. Keys that name a `*_h`, `*_v` or `*_d` placement draw at whole
coordinates; `y0.5`, `half` and `frac` keys at half or fractional ones. A
canvas is transparent (the bytes are the alpha coverage of the stroke colour)
unless `bg` is given (`stroke-opaque`, `stroke-hairlines` and `stroke-vs-fill`
keys named `opaque_`). `stroke-extremes` keys are `{r, n, h}`: `r` is `ok` or
`ERR name`, `n` is `[pixels with alpha above 0, pixels with alpha 255]`, `h`
the FNV-1a hash of the canvas. `stroke-state-defaults` keys are lists of
`type:value->what the getter returns` strings.

**Baseline in swb a1eb351e** (this tree, release build): the 29 cases of
`canvas-strokes.json` parse and run with `--with-swb`; 17 throw (`strokeRect`,
`getLineDash` or a line property that does not exist: `R is not defined`), 12
return canvases with no stroke (`stroke()` warns and draws nothing).
`css-radial-gradient.json`: 34,750 of 37,010 points differ from Chromium's
(more than 2 levels in a channel; swb paints no gradient; the rest are
points of a clamp or an invalid value that paint nothing in both).
`css-ch-unit.json`: 25 of 32 boxes differ by more than 1 px (every `ch` and
`ex` is half an `em` in swb). `compare senko-rts` (JS off): geometry 0.9827,
pixels 0.9655; `compare --js senko-rts`: geometry 0.7067, pixels 0.8424, 17
elements missing (the script stops at `c.strokeRect is not a function`; the
panels and the canvases are not built). `rts-interface.json`: the filter, the
inset shadow and the wood background equal Chromium (within 2 levels); a
`box-shadow` on a box with a translucent background loses its blur beyond about
10 px (`rts-card-box-shadow`, `#d` and `#f` of `rts-card-shadow-bisect`: the
page's card); the blur of 10 and 20 px is up to 5 levels off, and the text
shadow of the hotkey is 3 levels off with 7 % more ink.

**After M19 step 3b** (ADR 0053): `crates/engine/tests/css_ch_unit.rs` runs
every case of `css-ch-unit.json` (boxes, `rects`, `style` and `ink` rows; boxes
within 0.5 px; the two departures are `font-size-adjust` and `zoom`) and of
`rts-interface.json` (pixels within 3 levels; `#b10` within 5; the ink of the
hotkey's text shadow within 8 %), and a test with a font file that the fetcher
withholds, which checks that the width in `ch` is the fallback's until the face
arrives and the face's after it. `uv run --project tools swbtools probe
--with-swb --tolerance 0.5 tools/probes/css-ch-unit.json`: all boxes within
0.02 px except the two departures. `compare senko-rts` (JS off): geometry
1.0000, pixels 0.9997. The hostile cases `font-ch-ex-without-glyphs` and
`font-ch-ex-many-faces` (`tools/swbtools/hostile_cases/fonts.py`) run `ch` and
`ex` in a font without a "0" glyph and x-height, at sizes up to 1e30 px, and
with 1,500 web font families that load one after the other.

### Probe the strategy game (M19 step 1b)

Step 1b implemented nothing in swb. It recorded what Chromium 148 does in the
strategy game of target 13 ("Fogbound Frontier", the fixtures of step 1a), so that
steps 4 and 6 test against it, and it measured what the game costs in swb today. The
JSON files are the source of the cases (a scratch script wrote them once and is not
kept); edit them by hand.

| File | What it is |
|---|---|
| `tools/probes/rts-init.js` | The init script of the method (below). The same file in both browsers. |
| `tools/probes/rts-game.json` (35 cases) | The cases. The page of every case but one is the fixture's page (`html_file` and `html_replace` of the file: the web font links replaced by `@font-face` rules of the fixture's WOFF2 files, so that no case reaches the network, and the init script inserted after `<body>`; the five font files and the init script are the `files` of each case). |
| `crates/engine/tests/data/rts-game.json` | Chromium's answers (compact, 0.71 MB, 223 snapshots). |
| `tools/probes/rts-frames.json` | Two cases that measure Chromium's real frame times (no init script, the page in real time): the title screen of the default map until every chunk is ready, and 30 s of play. Their numbers change from run to run and are not answers. |
| `tools/probes/rts-cpu-steps.json` | The steps for `animation-cpu` (start the game, send the workers to the mine). |

Regenerate the answers with

```
uv run --project tools swbtools probe --json --compact tools/probes/rts-game.json > crates/engine/tests/data/rts-game.json
```

Run-to-run variation: none, with the method below. Three runs started together gave byte-identical
output (the `pixels` rows too). Without the hover step after "Begin expedition" (below) the camera
differed between runs: Chromium sends the page a mouse move at the old pointer position some time after
the overlay under the pointer hides, and when that position is near the edge of the map view, the
game scrolls.

**The init script** (`rts-init.js`). The game advances by `requestAnimationFrame`, in fixed steps of
1/60 s; it renders its terrain (16 x 16 tile chunks of 512 x 512 pixels, painted pixel by pixel)
while `performance.now()` is less than 6 ms past the start of its loop, and the chunks that the screen
shows at once; the title's seed comes from `Math.random()`, which units, particles and damage use too;
`performance.now()` times the water glints, the double click (380 ms) and the double digit of a
control group (400 ms); the messages fade by `setTimeout` (3.8 s, 4.5 s). The init script makes the
state a function of the input and the frame count:

- `requestAnimationFrame` callbacks run only inside `await __go(n)`, at times that are exact multiples
  of 1/60 s, each frame a task of its own (a native `setTimeout(0)` between the frames);
- `performance.now()` is the time of the frame plus 3.5 ms for each call (the counter restarts at each
  frame). The chunk loop calls it once to start and once per test, so it renders **one chunk per frame**
  (the tests read 3.5 and 7 ms against 6); 3.5 does not divide 6, so no frame is a rounding case, and the
  first frame's `dt` leaves the game's accumulator at 0.013 s, far from the step;
- the page's `setTimeout` runs at virtual times: due at the frame time of its creation plus the delay,
  run at the first frame at or after that, before the frame's callbacks (the messages fade after 228
  frames and go after 270); `clearTimeout` works; the native `setTimeout` stays the init's own;
- `Math.random` is a seeded generator (mulberry32), `localStorage` is empty, `fetch` rejects at once,
  `indexedDB` and the audio contexts are `undefined`;
- `__state(full)` is the game's state as one object: the frame, the cursor, the canvas sizes, the
  overlays' `hidden` flags, the title's seed and buttons, the top bar's texts, the hint, the tooltip, the
  selection panel (the class of its first child and its text), the command card (for each slot `[index,
  icon, hotkey, 'off', 'on']`), the messages (text and class), the focused element; and, from `__fogbound.G`,
  the map size, seed and wildlife, the game time, the speed, `[started, paused, menuPaused, won, lost]`, gold
  and wood, food used and provided, the explored count, the number of ready and queued chunks, the
  selection, the control groups, the camera, the mode and command menu, the statistics and the entities
  (units: id, kind, type, owner, x, y, hp, order and stage, cargo, hidden, facing; buildings: tile,
  hp, built, progress, the training queue, the rally point). Positions are rounded to 0.1 px. Without
  `full` only the player's entities are listed and `others` is the count and the FNV-1a of the text of
  the others (creeps, mines, chests);
- `__hash(id)`, `__grid(id, step)` and `__blocks(id, step)` read the canvas `game` or `minimap` (the
  FNV-1a of its bytes; the RGB of the point at the middle of each square of 32 px, 8 for the minimap; the
  mean RGB of each square of twice that), as `race-init.js`;
- `__snap(label, level)` pushes one entry to `window.__snaps`: level 0 the state, 1 also the two hashes,
  2 the full state, the hashes, the grids and the block means. A step is `{"eval": "__snap('a', 1)"}`; a
  case ends with the query `__snaps` (the probe tool's steps cannot record values between them);
- `__ff(s)`: the fast mode (below); `__frame()` the frame counter; `__frameMs` the real time of each frame in
  ms (not in any answer; for the cost measurements).

**Fast forward** (`__ff(seconds)`). The same frames as `__go`, but the draw calls of the two canvases are
empty functions (`fill`, `stroke`, `fillRect`, `strokeRect`, `fillText`, `drawImage` on the context objects)
and the chunk loop renders nothing (the step of `performance.now()` is 100 ms), for all but the last 7 frames
(the game redraws the minimap every 0.1 s: 6 or 7 frames). The game's own `frame` runs, so the accumulator,
the effects, the timers and the interface are those of `__go`. The cases `ff-frames` and `ff-fast` prove it: after a
gather order and 20 s, 1,201 frames by `__go` and `__ff(20)` plus one frame give the same state in every field
(the entities, the resources, the messages, the panel, the card) and the same hash of both canvases. The long waits
of the cases use it (the farm, the barracks, the training). In swb a fast frame takes 1 ms against 14 ms.

**The cases** (all at 800 x 640, a canvas of 800 x 368 at (0, 74), the console at y 442 to 640; 800 is above
the page's mobile layout (760 px). With seed 5 on the small map (64 x 64) the hall is at the bottom left, the
camera at (0, 1536), so that the screen shows one row of chunks (2 chunks, not 4: the first frame of a case
renders them at once, and a chunk costs swb 0.7 s); the home mine is 7 tiles to the right of the hall and 14
trees are in view; the title cases and `start-first-frames` begin at the title screen):

| Group (cases) | What the cases show |
|---|---|
| contract (1) | `init-script-contract`: the init script alone, on a page without the game (`Math.random`, `performance.now`, the frame times, `cancelAnimationFrame`, the timers at 6, 228 and 270 frames, `__ff` and `fetch`). swb gives Chromium's value for all six queries. |
| title (4) | `title-default-96` (the default map of 96 x 96 with the init's seed 896794: frame 1 with the 4 chunks of the screen and frame 9 with the full state, grids and block means; pixel rows of the top bar under the overlay), `title-seed-field` (the seed 5 and 13 typed with Enter, 1234567 with Tab; 0 and `abc` leave the old seed), `title-size-wildlife` (Small, Large, Peaceful, Medium, Hostile, New seed: the map size, the seed, the camera and the hashes after each), `title-help-back` (Controls, Back, Controls and Escape; pixel rows of the help card). |
| start (1) | `start-first-frames`: Begin expedition, frames 1 to 278: the message, the top bar, the clock, the survey, the message's fade at frame 230 and its removal at 278; pixel rows of the top bar, the selection panel and the card. |
| selection (5) | `select-click-unit-building` (a worker, the Town Hall, the mine, open ground), `select-shift-add-remove`, `select-box-drag` (a box over four workers, two, a tiny drag, a reversed box; a frame in the middle of the drag), `select-double-click` (all workers on the screen; two slow clicks select one), `select-escape-clears` (the build menu, then the selection). After each: the selection, the panel and the command card (`on`, `off`). |
| gather (3) | `gather-gold` (four workers to the mine, 851 frames: walking, mining, the gold arrives at frame 371 and every 240 frames), `gather-wood` (two workers to a tree, 1,151 frames), `gather-target-command` (`G` then a click on open ground: the message; then on the mine). |
| build (4) | `build-place-cancel` (Build, `F`, the ghost over free ground and over a tree, Escape and right-click cancel, a click on a tree: "Can't build there."), `build-requirements` (the Build button by click, tower and workshop need a Lumber Mill, place modes), `build-farm` (the Farm is built after 25 s and the food limit goes from 6 to 12), `build-barracks` (built after 39 s). |
| train (2) | `train-worker-queue-rally` (`W` twice, the third refused for food, a right-click sets the rally point, `X` cancels the last, the workers appear after 12 s and 24 s), `train-footman-barracks` (the Barracks, then a Footman after 17 s). |
| camera (5) | `camera-arrow-keys` (an arrow held for 30 frames moves 450 px, the diagonal, the clamps), `camera-middle-drag`, `camera-minimap` (clicks and a drag on the minimap, the corners), `camera-minimap-rightclick` (four workers ordered across the map; the Town Hall selected: a rally point), `camera-edge-scroll` (the pointer in the 8 px at the four edges). |
| keys (6) | `keys-control-groups` (`Control+1`, `Alt+2`, a building group, an empty group, the double press within 400 ms that jumps and the one after 40 frames that does not), `keys-idle-and-center` (`.`, the Idle button, Space), `keys-pause` (`P` twice, the pause tag, the clock stops), `keys-menu` (F10, the speed buttons, Resume, the Menu button, Escape, Controls in the menu), `keys-help` (F1, `?`, Escape, Back; pixel rows of the card), `keys-command-hotkeys` (`M` then a click, `S`, `R` off without cargo, `E`, no hold and no attack hotkey effects). |
| hover (2) | `hover-cursor` (`default`, `pointer` over a worker, the hall, the mine, a tree with a worker selected; `crosshair` in placement mode), `hover-tooltip` (the tooltip of a command button on hover: Build, Move, Guard Tower with "Requires a Lumber Mill.", Barracks, Train Worker with its cost, Set Rally Point; hidden when the pointer leaves; pixel rows of the tooltip and the card). |
| fast forward (2) | `ff-frames` and `ff-fast`: 20 s of gathering by 1,201 frames and by `__ff(20)` plus one frame. |

**What a case does not do.** Chromium's `key` steps send modifiers (`Control+1`, `Alt+2`, shift for `click`);
swb does not send the events of the modifier keys themselves. The input steps are real (`click`, `dblclick`,
`tripleclick`, `rightclick`, `hover`, `mousedown`, `mouseup`, `key`, `keydown`, `keyup`, `type`, `ime`); the synthetic ones are the
`eval` of the seed field's `select()` (the field's text is selected by script; a double click on it would
select the number in Chromium but swb's selection by double click is not what the cases test) and the
frames. After a click on a button that hides its overlay (Begin expedition, Resume, Back) the pointer is
moved over open ground (`hover`) before any frame, so that the post-layout mouse move that Chromium sends
at the old position (see "Run-to-run variation") is harmless. The camera and placement cases need the
chunks of the screen's neighbourhood to be ready; they wait for the 16 chunks of the small map first.

**What swb costs** (a1eb351e with the stub of the baseline; 800 x 640; times are release / test profile; the
test profile is the dev profile, 1.25 times slower here):

- The page loads and boots in 0.36 s / 0.41 s.
- The first frame after a map change renders every chunk that the screen shows at once, 0.65 s each: 1.3 s /
  1.6 s for 2 chunks (seed 5), 2.7 s / 3.2 s for 4 (`title-default-96`), 3.8 s / 4.65 s for 6 (the first version
  of the title case at 1280 x 800; it was dropped because the limit of a task is 5 s).
- A frame in which the loop renders one queued chunk: 0.69 s / 0.82 s. Every other frame: 14 ms / 24 to 32 ms. A
  fast frame of `__ff`: 1 ms. `__snap`: 131 ms (level 1), 229 ms (level 2).
- A whole case takes 10 to 30 s in the release build (`gather-gold`: 851 frames, 28.6 s; `camera-minimap`
  12.3 s).
- The cost is the chunk's pixel loop (262,144 pixels, about ten noise lookups each) in the interpreter.
  Chromium takes 25 ms for a chunk, and Chromium with `--jitless` 330 ms, half of swb's time.

Two more limits decide the case design:

- **The tasks of 50 ms or more of one document add up to 30 s, and then its scripts stop** (ADR 0028, the
  budget of long tasks). The 96 map's 36 chunks (24 s) and the first frame come to 28 s in the release build and
  stop the scripts in the test profile (30.1 s). So no case waits for the 36 chunks of the default map (the small
  map's 16 chunks cost 11 s).
- An `eval` step waits at most 30 s of real time for its promise. So the long waits are split into steps of
  150 frames (`__ff`: 2 s).

**Chromium's frame times and CPU** (headless, the machine not quiet: load 4 to 13; `rts-frames.json`, three runs
of each, and `animation-cpu`, one run each):

- The title screen of the default 96 map at 1280 x 800 until the 36 chunks are ready: with the JIT 22 to 23
  frames and 0.54 to 0.59 s after the query starts (1.0 s after the navigation), frames of 16.7 or 33.3 ms, no
  task over 50 ms; with `--js-flags=--jitless` 26 frames and 8.4 to 8.6 s (12 s after the navigation), each
  frame about 330 ms (25 long tasks of 250 to 350 ms).
- Thirty seconds of play (four workers gathering): 1,801 frames of 16.7 ms (the largest 16.8 ms), no long
  task, with the JIT and without.
- The CPU of a core over 30 s (`swbtools animation-cpu senko-rts --js --seconds 30 [--steps
  tools/probes/rts-cpu-steps.json] [--chromium-arg=--js-flags=--jitless]`): the title screen with all chunks
  74 % (renderer 67 %, GPU 7 %), jitless 66 %; play 54 % (renderer 47 %), jitless 61 %.

**Baseline** (swb a1eb351e, release build, `probe --with-swb`):

- Without the stub (`rts-game.json` as it is): 4 of the 35 cases stop at a failed step (the command card has
  no buttons) and the others run. No state equals Chromium's: the game's script stops at `c.strokeRect is not a
  function` while it draws its sprites. `init-script-contract` equals Chromium in all six queries.
- With a scratch copy that adds the stub of the planning session (empty `strokeRect`, `setLineDash`,
  `getLineDash`, ..., inserted after the init script): in the 32 game cases that run, every state of every
  snapshot equals Chromium's (entities, resources, messages, panels, cards, cursors, the camera, the clock)
  except the field `focus` (after the Begin button hides, Chromium focuses `BODY`, swb keeps `startBtn`).
- `keys-menu` and `keys-help` stop at the first key: swb's `key` step does not know `F10` and `F1`.
- 1 of 110 canvas hashes equals Chromium's (no strokes yet, and the dither and text edges), and 33 of the 34
  `pixels` rows are outside 2 levels.
- The fast mode runs in swb and gives the states of `__go` (`ff-fast`, 17.8 s).

The scratch generator is not kept. To run the stub, add `<script src="stub.js">` after the init script in
`html_replace`, and the stub's three methods as a file.

**Left out.** The victory and defeat screens (a case cannot chart the map or lose every unit), the `Pause` key (swb has
no key step for it), touch input, combat and the large map. Chromium's run-to-run variation is none; before the `hover`
step after Begin expedition one run scrolled the camera by 5 frames.

### The strategy game test, the focus fixup and the function keys (M19 step 4a)

`crates/automation/tests/rts_game.rs` runs the 35 cases of `rts-game.json` in swb (the page is the fixture's
with the edits of the probe file, served over `file:` with the fonts and the `data:` URLs of the icons, in virtual
time, through `swb_automation::run_steps`) against `crates/engine/tests/data/rts-game.json`. It compares the `__snaps`
row snapshot by snapshot: the state of every snapshot **exactly** (all 223 snapshots of all 35 cases, `focus`
included), the two canvas hashes, the grids and block means of the level 2 snapshots, and the `pixels` rows
(`#topbar`, `#selPanel`, `#cmdCard`, `#messages`, `#hint`, `#tooltip`, the cards). The test gives a frame's time
(`{"wait": 17}`) after each input step: Playwright's input calls return after a round trip in which Chromium runs a
rendering update (the focus fixup after a click that hides the focused button; the hover state), and in virtual time
nothing passes between two steps. The state does not depend on it: the game's frames are the init script's.

The rules of `DEPARTURES` name for each case the largest difference of a channel at the canvas grid points (`grid`),
in the block means (`blocks`) and at the points of its `pixels` rows (`page`), and whether the hash differs. They
are the measured maxima: the test fails when a row differs more, and when no row of the rule still reaches its
numbers (the rule is out of date). Results: the hash of the canvases differs in all cases (swb's coverage of strokes
and arcs: ADR 0052 "Departures"); `grid` 0 to 11 (4 in most cases; 11 in `keys-control-groups`, the selection
ellipses; 7 in `build-farm`); `blocks` 1 (all but `init-script-contract`); `page` 0 to 49 (glyph edges of the
messages 49; the panels 17 to 38; the top bar, the title card and the cards 8 or less: dither and icon edges).
`SWB_RTS_REPORT=1` prints every row (and for a `pixels` row the number of points that differ, by more than 2 and by
more than 16, and the five largest); `SWB_RTS_CASES=a,b` runs some cases; `SWB_RTS_WORKERS=n` sets the number of
cases that run at once (4). The code that this test and `race_game.rs` share (the site and the page of a case, the
comparison of states and colours, the rules of the pixel departures and their check, the long script limits, the
console row) is in `crates/automation/tests/common/game_probe.rs`; each test keeps its
rules, the measure of its rows and its variables.

Time (test profile, 4 threads, nothing else running): all 35 cases about 3 minutes (the ignored test
`every_case_of_the_strategy_game_matches_chromium_but_the_departures`: `cargo test -p swb-automation --test rts_game
-- --ignored`); `just check` runs the ten cases of `SUBSET` (the contract, the title, the start, a selection box, the
gold, the farm, the training queue, the minimap, the menu and the command hotkeys: one for each works item) in 48 s. The slowest cases: `ff-frames` 38 s (1,201 frames), `gather-wood` 38 s, `gather-gold` 32 s, `build-barracks`
23 s, `title-size-wildlife` 23 s (the others 9 to 22 s). What limits them: the terrain. The first frame after a map
change renders the chunks of the screen at once (2 to 4 chunks of 0.65 s each) and each later frame one queued chunk
(0.65 s; the 64 x 64 map has 16 chunks, 11 s), and a frame of play takes 14 to 30 ms. Step 4b measures the chunk.

`crates/automation/tests/focus_fixup.rs` runs the cases of `tools/probes/focus-fixup.json` (the focused element
hidden by `display: none` on it or on its parent, by `hidden`, `inert`, `visibility`, `content-visibility`, removed,
disabled, with `tabindex` or `opacity` changed: when `document.activeElement` changes after the change, in the same task,
after a layout read, after a style read, after a frame, in a later task; which events fire; `:focus`; a click that
hides the overlay of the focused button; a key that hides the focused input; 100 changes in a loop) and of
`tools/probes/function-keys.json` (`key`, `code`, `keyCode`, `which`, `location` and the events of F1 to F12, Pause,
Insert, CapsLock, NumLock, ScrollLock and PrintScreen; with Shift and Control; a held F10) against Chromium's answers
(`crates/engine/tests/data/focus-fixup.json` and `function-keys.json`, three equal runs). Two cases do not run:
`ContextMenu` is not a key of swb (Chromium fires `contextmenu`), and the held F10 (swb's second `keydown` of a held key
has no `repeat`: the roadmap backlog, "Automation API and virtual time"). What Chromium does (measured): the rule runs after a layout, as a task of its
own: after the layout of a rendering update (after the animation frame callbacks of that update: the callbacks and
their microtasks see the old element) and after a layout that a script read (`offsetWidth`, `getBoundingClientRect()`;
a style read such as `getComputedStyle()` does not do it), so that the next task sees it; `blur` and `focusout` fire at
the element with no `relatedTarget` and `focus` is not moved to another element; a removed or a disabled element loses
the focus in the task that changes it, with the same events (swb did already); `tabindex` and `opacity` changes keep
it. After a layout read the fixup is a task of its own that goes before a timer that the same task made later, but
after an input event that is already on its way (`fullscreen-frames.json`, `dialog-in-fullscreen`: the second Escape
still targets the hidden button). swb: `Page::run_focus_fixup` in the rendering update (`page/rendering_update.rs`),
and `ScriptRuntime::fix_up_focus` at the end of a task that read the layout (`EngineHost::focus_fixup_due`), which
queues `Task::FocusFixup` in the place that the task reserved at its start. The `fullscreen_api.rs` departure for
`dialog-in-fullscreen` (swb kept the focus on the closed dialog's button) is gone. Departures: only the top-level
document's focus; a page without scripts has no rendering update, so its focus stays on a hidden element; `inert` is
checked here only (swb has no `inert` attribute: `focus()` and Tab still reach inert elements); `innerText` does not
count as a layout read in swb (its flush is a style flush); right after a page has been idle, Chromium's first
animation frame can run before the fixup task of a layout read (seen once in the first query of a case, with no
frame in the page before it: the probe warms up before it); swb's fixup task goes first.

Virtual time inside a task (ADR 0028 section 7, "Virtual time inside a task"): the unit tests are in
`crates/web/src/clock.rs` (`virtual_time_moves_with_the_work_of_the_scripts`); `compare --js` of the games and the
hostile cases `virtual-time-endless-wait`, `virtual-time-many-reads` and `focus-fixup-100000-changes`
(`hostile_cases/virtual_time.py`).

### Probe page zoom (M24 step 1a)

**At a scale.** `scale` (file and case, default 1; above 0 and at most 8,
as swb's `--scale`): the device scale factor, as of a browser zoom. The
case's `viewport` is then the window in device px, and the CSS viewport is
`viewport / scale`, fractional (110 % of 1280 x 800: 1163.64 x 727.27).
Chromium runs the case in a headless browser of its own, launched with
`--force-device-scale-factor=Z` and `--window-size=floor(W / Z),floor(H /
Z)` (Chromium rounds the device size of the window up, so the layout
viewport is W / Z exactly), and a context without a viewport
(`no_viewport`). This is a real device scale factor, not DevTools'
emulation (`device_scale_factor` of a context, which the tools used in
step 1a): under a real scale, as under a browser zoom, Chromium rounds
border widths down to whole device px, rounds the heights of text lines to
whole device px and shapes text at the device size; the emulation does
none of this. Measured against the zoom of the window cases (`z9-*`, 67 to
150 %): the boxes are equal (0.00 px), the pixels and the `ink` of borders
and images are equal, and text is equal except 1 px in the vertical `bbox`
of two `ink` rows at 110 %. Playwright's screenshot under a scale is cut to
whole CSS px (1280 x 799 at 0.9), so the tools take it through DevTools
(`Page.captureScreenshot` with a clip of `(W + 0.4) / Z x (H + 0.4) / Z`
CSS px) and repeat the last row or column (right and bottom edges) when
the image is 1 or 2 px short (at 1.75, for example); a screenshot of any other
size is an error. Some scales cannot give a window of W x H device px: at
3 (300 %), 2.25 and 6, `floor(1280 / Z) * Z` is 1278, so Chromium would lay
out a whole CSS width where a zoomed window has a fractional one; the tools
refuse them with the nearest window size. A `viewport` step (Playwright's
viewport override) is an error in a case with a scale. swb gets `--scale Z`
and the fractional `--size`. `boxes`
are in CSS px; `pixels` reads the device pixel under each point
(`round(left * Z)` plus `floor((x + 0.5) * Z)`, so that at scale 1 it is
`left + x`); `ink` cuts the device pixels `round(edge * Z)` of the box out
of a full-page screenshot (the same function for both browsers) and gives
its `bbox` in device px. There is one browser per scale and window, started
by the first case that needs it. At scale 1 nothing changes.

**Window cases.** Playwright's keyboard and wheel go to the page through
DevTools and never reach the browser's own shortcuts (zoom). A case (or
file) with `"window": true` (needs `"javascript": true`) runs in Playwright's
full Chromium (`headless=False`) on a private `Xvfb` that the tool starts and
stops by its PID (`gui_latency.start_xvfb`, 5120 x 1440; it refuses the
desktop's display), with input through XTEST (`xinput.XDisplay`); the code is
`tools/swbtools/probe_window.py`.

- One Chromium per case: Chromium keeps the zoom per host for the life of
  a profile, so a case must not see the zoom of the case before it. The
  profile directory has a short path (`~/.cache/swb-window-*` when the
  temporary directory's path is long; removed after the case) and is also
  Chromium's `TMPDIR`: a headed Chromium stops at its start with SIGTRAP
  when that path is longer than about 100 characters (Unix socket paths),
  as in a worktree. Flags: the test settings of `browser.py`,
  `--ozone-platform=x11`, `--mute-audio`, `--hide-scrollbars` (a headed
  Chromium has 15 px scrollbars that the headless shell and swb do not
  have), no GPU flag. The environment has no `WAYLAND_*`, and `DISPLAY` is
  the private display (`probe_window.chromium_environment`).
- No viewport emulation. The tool resizes the X window (`move_resize`; Xvfb
  has no window manager) until `innerWidth x innerHeight` is the case's
  `viewport` at 100 %, and fails with a message if it cannot (a window
  larger than the screen: at scale 2 use 800 x 500). `outerHeight` is then
  the viewport plus about 87 px of browser interface.
- `scale` of a window case is the desktop's scale factor:
  `--force-device-scale-factor=Z`, and the window is `viewport * Z` X
  pixels. The zoom multiplies it (`devicePixelRatio` is Z times the zoom).
- Before the steps, the tool gives the X window the focus and waits until
  the page has the keyboard focus (`document.hasFocus()`) and 300 ms more:
  a key that comes earlier does not reach the page (the browser still
  zooms). Each case starts with Num Lock off.
- Steps (window cases only; an error elsewhere):
  - `{"xkey": "ctrl+equal"}`: X key symbol names joined by `+`, pressed in
    order and released in reverse; `ctrl`, `shift`, `alt` and `meta` stand
    for `Control_L`, `Shift_L`, `Alt_L` and `Super_L`. A name stands for a
    key code; no Shift is added: `plus` is the key `=` (the same code as
    `equal`), so `ctrl+plus` is `ctrl+equal`, and the shifted form is
    `ctrl+shift+equal`. `KP_0` and `KP_Insert` are one key code; Num Lock
    decides which one the page sees. `"settle": MS` (default 200) waits
    after the key.
  - `{"xkeydown": "..."}` and `{"xkeyup": "..."}`: press and release
    apart. The X server repeats a held key: the first repeat 660 ms after
    the press, then every 40 ms (about 25 a second); the page sees
    `keydown` with `repeat: true`.
  - `{"xwheel": N, "at": [x, y], "modifiers": ["ctrl"]}`: moves the
    pointer to the point (x, y) of the page area in CSS px at 100 % (screen
    position = origin + point x scale), holds the modifiers, turns the
    wheel N notches (button 4 for N < 0, up; 5 for N > 0, down; one press
    and release per notch) and releases the modifiers. `"interval_ms"`
    (default 30) between the notches, `"settle"` (default 200). XTEST has
    only the wheel buttons: the pixel deltas of a touchpad cannot be sent.
  - `{"xnumlock": true}` or `false`: Num Lock on or off (a press of the
    `Num_Lock` key when the state differs; the page sees that key too).
  - `{"goto": URL}` (Playwright's `goto`: any URL, also `about:blank` and
    `file:`) and `{"reload": true}`; `back` and `forward` as before (add a
    `wait`).
  - `{"record": "EXPR"}`: evaluates EXPR in the current page and keeps
    the value as a row `record  #N EXPR  VALUE`, also across navigations
    (for the cases of the zoom per host). In other cases `record` is as
    before.
  - `eval`, `wait`, `click`, `hover` and `shot` run through Playwright as
    before. A click under a browser zoom uses DevTools coordinates: do not
    trust it.
- The page's state between steps: a page script appends to an array
  (`resize` listeners, `eval` steps), and a final `js` query returns it.
- `pixels` and `ink` read the X screen (`XGetImage` of the page area), not
  Playwright's screenshot, which under a browser zoom is cut to the
  viewport's size in CSS px (853 x 533 at 150 %). They see the viewport
  only (elements below it are white); the scale is the page's
  `devicePixelRatio` at the time of the query.
- Placeholders in the page, the resources, the steps and the `js` queries
  of a window case: `$ORIGIN` (`http://127.0.0.1:PORT`), `$OTHER` (the
  second port), `$LOCALHOST` (`http://localhost:PORT`, the same server under
  another host name), `$LOCALHOST_OTHER` (`localhost` on the second port),
  `$FOLDER` (`case-N`), `$FILEDIR` (the `file:` URL of the directory of the
  case's files and resources, with a trailing `/`; window cases only).
  `$LOCALHOST` and `$LOCALHOST_OTHER` also work in the cases with
  `resources` or `http` that are not window cases.
- `fixture` and `fixture_js` (window cases): the page is a fixture
  (`fixtures/pages/NAME` or `fixtures/js/NAME`) with every request answered
  from it (`Replayer`), Chromium offline, the page clock at the capture
  time, and the waits of `reference --js`. The timing cases use it.
- With `--with-swb` (M24 step 3) a window case runs in swb headless with
  `--steps`: `xkey`, `xkeydown` and `xkeyup` go through
  `input.browserKey` (the X names map to DOM keys and numpad codes;
  `xnumlock` sets the Num Lock state of the numpad keys), `xwheel`
  through `input.zoomWheel` (the point divided by the zoom, as the pointer
  stays at its place on the screen), `goto` and `reload` through
  `page.navigate` and `page.reload`; `settle` (at most 50 ms of page time)
  and `interval_ms` are accepted; an `xwheel` step has at most 100 notches. `record` rows come from both browsers
  (`attach_swb_values`). A window case with a `fixture` is still skipped:
  the output has `CASE  swb    skipped: ...` (`swb_skipped` in JSON), and
  the last line is `swb: N window case(s) skipped`. The exit status does
  not change.

Tests: `tools/tests/test_probe_zoom.py` (the keys and steps and their
errors, the key order on a fake display, the wheel, the command lines and
paths at scale 1 and at other scales, the placeholders, and window runs
when Xvfb and Chromium are there).

**The Rust test** (M24 step 3): `crates/automation/tests/zoom.rs` runs 52
window cases of `zoom-chromium.json` (all but `timing-*`, `load-*` and
`z9-*`, whose boxes and pixels `compare --scale` covers; step 4a added the
three `scroller-*` cases) in swb with their steps
(`swb_automation::run_steps_recording`) against a simulated server on
`127.0.0.1` and `localhost`, two ports, and compares the `js` and `record`
answers with Chromium's in `crates/automation/tests/data/zoom-chromium.json`
(the rows of `out/m24/chromium-zoom-run1.json` plus `scroll-wrapped`;
regenerate with `uv run --project tools swbtools probe --json
tools/probes/zoom-chromium.json`, about 3 minutes, and keep the same
cases). `ZOOM_CASE=NAME` runs one case, `ZOOM_DUMP=1` prints swb's
answers; 26 s. The pages call `visualViewport`, which swb lacks: the test
gives each page a stand-in and leaves out `vw`, `vh`, `vs` and the `vv-*`
events on both sides. The module comment lists the other departures, each
compared by a rule: `outerHeight` (Chromium's window has 87 px of
interface) and `screen.*` (the X screen); the place of the first visible
line far down a page at a fractional zoom within 0.25 px, and in
`scroll-wrapped` that place, the scroll height and its maximum within 4 px
(swb does not truncate margins to layout units; ADR 0063 section 5; `bw`,
the `ResizeObserver` widths and the other values of the scroll cases are
equal since step 4a); `innerWidth` and `clientWidth` within 1 px (Chromium's rule is
not known); the `deltaY` of a `wheel` event by its sign (Chromium shows
the zoom from before or after the notch); the repeats of a held key; the
order of the frames' messages; timestamps, ports and paths. The second
test, `srcset_candidates_follow_the_zoom`, checks that a zoom step chooses
the `srcset` candidate again. Unit tests of the steps, the keys, the hosts
and the view are in `crates/engine/src/page/zoom.rs`.

**A zoom during a load** (M24 step 6): the window cases `load-parts` (the
server sends the head and half of the body, the rest after 3 s) and
`load-late-headers` (nothing for 3 s), each with three Ctrl+= during the
wait, from a page of one host to a page of another. `zoom.rs` skips them;
`crates/automation/tests/zoom_loading.rs` runs them with a fetcher that
holds the response, against Chromium's answers in
`crates/automation/tests/data/zoom-loading.json` (three equal runs): the
zoom goes to the new host once its head is in, else to the shown page
(ADR 0063 section 3). `swb_net::HeadSeen` has a unit test in
`crates/net/src/head_seen.rs`.

**The scale test** (M24 step 4a): `crates/automation/tests/zoom_scale.rs`
runs the 86 `z4-*` cases of `zoom-scale.json` in swb headless, each at
its `scale`, and compares the `js` answers with Chromium's in
`crates/automation/tests/data/zoom-scale.json` (one of three equal runs;
only the `js` rows, without `label`; regenerate with `uv run --project
tools swbtools probe --json --compact --case z4-...
tools/probes/zoom-scale.json`, and keep the same cases). Numbers match
within 1/64 device px (one layout unit) and a relative 1e-5. Each larger
difference is a row of `DEPARTURES` with its largest accepted difference
in device px and the reason (9 rows: `super` at 0.9, line-height drift
at scale 1, where swb does not round line heights (step 4e), flex
positions, form controls, the computed `outline-width: medium`, the
document's `scrollHeight` at 0.8). A row that accepts
nothing fails the test: remove it. `ZOOM_SCALE_CASE=NAME` runs one case,
`ZOOM_SCALE_DUMP=1` prints swb's answers; 11.5 s in debug.

**The case files.** `tools/probes/zoom-chromium.json` (70 window cases,
JavaScript on, 1280 x 800 unless a case says otherwise; the browser's own
zoom), `tools/probes/zoom-scale.json` (the 15 `z9-*` pages as headless
cases with `scale`, which give the same answers as the window cases, and
9 `z9-textwidth-*` cases: the widths and heights of one sentence at six font
sizes and nine scales; and since M24 step 4a the 80 `z4-*` cases, ten
kinds at 0.666667, 0.8, 0.9, 1, 1.1, 1.25, 1.5 and 2: `z4-lengths` (`width`
and `height` px lengths), `z4-lines` (`normal` line heights, `sub` and
`super`), `z4-text` (span widths: three families, five sizes, letter and
word spacing), `z4-borders` (border and outline widths, `outline-offset`),
`z4-flex` (line breaking), `z4-resolved` (`getComputedStyle` and element
geometry), `z4-controls` (text fields, text areas, selects, small
capitals), `z4-metrics` (ascent and descent of Liberation Sans, Serif and
Mono at 16 sizes), `z4-webfont` (Roboto, the latin face of the YouTube
fixture, and Liberation Sans as `@font-face` data URLs, subset to the
glyphs `Xg` with fontTools: Chromium's answers are the same as with the
whole fonts) and `z4-leading` (half-leading: sans and serif, 13 to 16 px,
line heights 1.2 to 1.6, 20 and 23 px); each has a `js` query of the
values and a `boxes` query, so that `--with-swb` prints swb's values next
to Chromium's; and the 6 `z4-scroll-*` cases (fix round of step 4a) at
0.666667, 0.8, 1, 1.1, 1.5 and 2: `scrollTop`, `scrollLeft` and
`scrollHeight` of an `overflow: auto` box (3,333.7 px of content in
200.7 px) and `scrollY` of a page of 5,001.3 px after `scrollTop =
1235.3`, `1e9`, 0.5 and 0.25 and `scrollTo(0, 1235.3)`; 86 `z4-*` cases
in all) and `tools/probes/zoom-images.json` (`missing-*`:
failed images with and without `alt`, `width` and `height`, `srcset`,
`picture`, `loading=lazy`; `srcset-*`: `currentSrc` for five `sizes`
values at eight scales; `srcsetb-*` (104, M24 step 4b): candidates
exactly as wide as the image needs: `px` source sizes near the boundary,
`25vw`, `50vw` and `100vw` at 16 scales, `10vw`, `calc()`, a media query
form, `<picture>` with `<source sizes>`, `x` descriptors; 152 cases in
all). The 138 cases with `w` descriptors are the rows of the Rust test
`srcset_choice_under_a_page_scale_follows_chromium`
(`crates/engine/src/image_source/tests.rs`).

| Cases | Question |
|---|---|
| `steps` | 12 x `ctrl+equal`, 20 x `ctrl+minus`, `ctrl+0`: the state after each key (`dpr`, `iw`, `ih`, `ow`, `sw`, `vw`, `vs`, `cw`, `bw` = the width of a `width: 100%` block, `mmExact`, `mmRound`, `mmDpi`: `matchMedia('(resolution: ...)')`) |
| `form-*` (14) | each key form, Num Lock on and off for the keypad: the zoom after it, `keydown`, `keypress`, `keyup` |
| `cancel-keydown`, `-keypress`, `-keyup` | a page that cancels the key |
| `cancel-wheel-*` (5) | `wheel` listeners on the window and an element: default, active, passive |
| `held-key`, `held-key-minus` | `xkeydown`, 1500 ms, `xkeyup` |
| `wheel-top-*`, `wheel-scrolled-*` (8), `wheel-steps`, `wheel-plain` | Ctrl + wheel: 1 and 3 notches, up and down, at the top and scrolled; the `wheel` events and the scroll |
| `events` | `resize`, `visualViewport` `resize` and `scroll`, `matchMedia` `change`, `ResizeObserver`, `scroll` per step, in order |
| `scroll-*` (6) | a page of 24,000 px of numbered lines: `scrollY` and the first visible line after each step, at 5,000 px, at the top, at the end, a short page, `overflow-anchor: none`, 13 px into a line |
| `scroller-fractional`, `scroller-5000`, `scroller-end` | an `overflow: auto` box of 300 lines (7,200 px in 300 px) with `scrollTop` set to 1234.56, 5,000 and its end, then 12 zoom steps: `scrollTop` and the range after each (whole device px under a zoom; M24 step 4a) |
| `scroll-wrapped` | 150 paragraphs whose text wraps differently at each zoom, scrolled to 3,000 px: `scrollY` and the first visible paragraph and its offset after each step (scroll anchoring; M24 step 3) |
| `host-*` (5) | the zoom per host: navigations (the same host, the other port, `localhost` on both ports), independence, Back, Forward, Reload, `about:blank` and `file:`, frames of other hosts |
| `z9-*` (15) | text, borders and a rounded box, an image and a gradient at 67, 90, 110, 125 and 150 % by keys: `boxes`, `pixels`, `ink` |
| `desktop-scale-2` | `scale: 2`: `ctrl+equal`, `ctrl+minus` twice |
| `timing-*` (3) | the Wikipedia, YouTube and GitHub fixtures: the time from an `eval` to `resize` and to the first and second `requestAnimationFrame` after a `ctrl+equal` (a timing run: only with the owner's agreement) |

Time: `zoom-chromium.json` 2 min 39 s (about 1 s to start each Chromium;
the timing cases 15 to 25 s each for the fixture's load);
`zoom-scale.json` 5 s; `compare --scale 1.25 senko-net` 1.3 s with the
reference capture; all 14 page fixtures and 15 JavaScript fixtures at 8 and
4 scales, each with `--scale`, `--width-only` and scale 1, 7.5 minutes (three
runs at a time).

### Probe the voxel game (M23 step 1)

Target 16, the voxel game "Sunvale" (`senko.net/vibecode-bench/2026/voxel-gpt-6.3-astra.html`), draws its 3D world
with WebGL 2 on one canvas, with a Canvas 2D canvas (the held tool, the mobs' life bars) and DOM elements over it.
M23 step 1a recorded what Chromium 148 does, so that the later steps test swb against it. The tool and its
JSON files are the same as for the strategy game; edit the case file by hand.

Fixtures (the owner's page; both committed, `.gitignore` names `fixtures/js/sunvale`; a line in
`THIRD_PARTY_NOTICES.md`): `fixtures/pages/sunvale` (JavaScript off: the page, 1 response, 0.07 MB; reference;
a row in `fixtures/scores.json`: geometry 1.0000, pixels 0.9996 at the start; without scripts the page is the
static HUD with an empty canvas) and `fixtures/js/sunvale` (JavaScript on, the same one response). Captured with `just
capture URL sunvale` and `just capture URL sunvale --js`. The page is one HTML file (67 KB) with an inline script and
a WOFF2 font "Vale" in a `data:` URL; no request leaves the page. The files hold no address of a visitor and no
cookie; the only response header is `content-type`.

| File | What it is |
|---|---|
| `tools/probes/voxel-init.js` | The init script (below). The same file in both browsers. |
| `tools/probes/voxel-game.json` (11 cases) | The cases. The page of every case but one is the fixture's page (`html_file`; `html_replace` inserts the init script after `<body>`); 1280 x 720, scale 1. |
| `crates/engine/tests/data/voxel-game.json` | Chromium's answers (compact, 0.44 MB, 67 snapshots), SwiftShader. No test reads it. |
| `crates/engine/tests/data/voxel-game-llvmpipe.json` | Chromium's answers on llvmpipe (`--webgl llvmpipe`; M23 step 5a4b), which `crates/automation/tests/voxel_game.rs` compares with swb ("The voxel game against Chromium on llvmpipe (M23 step 5a4b)"). The same bytes as the three llvmpipe runs of step 1b. |
| `tools/probes/voxel-lock.json` (7 cases; M23 step 8a) | The cases with the browsers' own pointer lock (below, "Real pointer lock"): the lock on a click, `lockmove` turns the camera, `exitPointerLock` shows the pause menu, Resume locks again, Escape while locked, a request in the pause menu without a user activation, a menu key (`e`) that ends the lock. |
| `crates/engine/tests/data/voxel-lock-llvmpipe.json` | Chromium's answers to `voxel-lock.json` on llvmpipe (three identical runs; `swbtools probe --json --compact --webgl llvmpipe tools/probes/voxel-lock.json`), which `voxel_game.rs` compares with swb. |

Regenerate the answers with

```
uv run --project tools swbtools probe --json --compact tools/probes/voxel-game.json > crates/engine/tests/data/voxel-game.json
uv run --project tools swbtools probe --json --compact --shots-dir out/m23-s1a/views tools/probes/voxel-game.json > /dev/null   # the PNGs
```

Run-to-run variation: none. Three runs started together gave byte-identical output (the hashes, grids and
block means of the WebGL canvas too: Chromium's software WebGL, SwiftShader, is deterministic on one machine).
The answers come from software WebGL (`ANGLE (... SwiftShader ...)`, `WebGL 2.0 (OpenGL ES 3.0 Chromium)`);
another GPU would round differently, so the later tests compare pixels with a tolerance and the state exactly.

**The init script** (`voxel-init.js`). The game advances by `requestAnimationFrame`; its state is in top-level `let`
variables of a classic script (`player`, `gameTime`, `playing`, `menu`, `quality`, `chunks`, ...), which a script of
the same document reads and sets by name. The script makes the state a function of the input and the frame count:

- `requestAnimationFrame` callbacks run only inside `await __go(n)`, 1/60 s apart, each frame a task of its own;
  `__step(ms)` changes the step (the adaptive resolution needs frames over 42 ms).
- `performance.now()` is the time of the last frame, the same for every call within a frame (1000 ms at the start).
  The game reads it once at the start of its script and takes `now` from the frame callback, so its `dt` is the step.
  Its adaptive resolution (`adapt`, `quality` down to 0.56 after 10 frames over 42 ms, up after 90 under 21 ms) then
  never changes `quality`, whatever the speed of the machine. The page's `setTimeout` is virtual too (the page has none).
- `Math.random` is seeded (the page has its own seeded `rand`), `localStorage` is empty, `fetch` rejects, `indexedDB`
  and the audio contexts are `undefined` (no sound; the page catches the missing `AudioContext`).
- **Pointer lock**: `Element.prototype.requestPointerLock` resolves and locks nothing, `document.exitPointerLock` does
  nothing, `document.pointerLockElement` stays `null` (swb answers `undefined` without the getter that the script adds),
  and no `pointerlockchange` fires. Both browsers take the same path (the stub predates swb's pointer lock of M23
  step 7). The page's own Escape key opens the pause menu, so the menu is tested; mouse look is a synthetic
  `mousemove` with `movementX` and `movementY`. **Real pointer lock** (M23 step 8a): a page that sets
  `window.__realLock = true` before the init script keeps the browser's own lock (no stubs; `voxel-lock.json`). The
  script then drops every `mousemove` with a negative `movementX` or `movementY` in both browsers: headless Chromium
  sends a motion of minus the pointer's position when a lock starts and a motion back to (0, 0) after each
  `lockmove`, so the cases use positive `lockmove` values only. The filter is a capture listener on `document` (the
  page listens there). What it hides: a motion with a negative part that swb sends and Chromium does not (both drop
  it), and a `lockmove` with one negative part loses its positive part too; the sign of a mouse look is tested
  neither here nor in the GUI (Xvfb). That the lock hides and captures the pointer is tested in the GUI (`swbtools
  gui-voxel`, "GUI voxel game (M23 step 8a)").
- **`getContext('webgl2', attrs)` keeps the page's attributes and adds `preserveDrawingBuffer: true`** (a difference
  from the page: it does not preserve the buffer), so that `__hash`, `__grid` and `__blocks` can read the last frame
  with `readPixels` (rows flipped to top first; the hash is FNV-1a over the 32-bit words of the RGBA bytes).
- Every method of `WebGL2RenderingContext.prototype` is wrapped to count the calls. `__calls(reset)` gives the calls
  since the last reset: `frames`, `total`, `methods` (count per method), `draws` (`pP/mM/PRIMITIVE:COUNT` with its
  count: P the program by first `useProgram` (1 the main pass, 2 the shadow pass), M the page's `mode` uniform at
  the draw, the count of indices or vertices), `drawCount`, `bytes` (per method: `bufferData`, `bufferSubData`,
  `texImage*`, `texSubImage*`, `texStorage*`, textures at 4 bytes a texel) and `bytesTotal`. `__trace(true)` adds the
  ordered calls (`seq`, at most 600). `__shaders()` the sources as passed to `shaderSource`, with the page's prefix.
  `__perframe(n)` runs n frames and gives `[frame, calls, draws, bytes, bufferData]` for each (`__peak` is the full
  `__calls()` of the frame with the most bytes, `__peakAt` its frame).
- `__state()` is one object: the frame, the canvas sizes (`world`, `fx`), the pointer lock, the HUD (the hint, toast,
  clock, hearts, the nine slots with counts and selection, the meter, the reticle colour, the body class, the focus),
  the veil (hidden, class, heading, text) and `game` from the page's variables (the player: x, y, z, yaw, pitch,
  speed, ground, health; `gameTime`, `tick`, `daylight`, `playing`, `started`, `menu`, `quality`, `submerged`, the
  hotbar and the counts, the chunks (total, built, dirty), the vertex counts, the aim, the mining progress, the eye,
  the critters). `game` is `null` when the page did not start (swb today).
- `__view(x, y, z, yaw, pitch, gameTime, play)` puts the camera at a place and time and keeps the player still (zero
  speed, on the ground, no bob or stride, invulnerable). With `play` false it also stops the game's clock
  (`playing` false; the game redraws every 70 ms while not playing, so `__view` makes the next frame draw at once and
  sets the shader clock `tick` to 0: the view is then independent of the frames before it). With `play` true it calls
  the game's `begin()` (the clock runs 1/60 s a frame, the aim, the outline and mining work). `__at(u, v, dy, fluid)`
  gives a place by the game's view coordinates (u across, v ahead of the spawn) on top of the land (leaves count as
  land: the views stand on the grass, or 12 blocks above).
- `__snap(label, level)` pushes one entry to `window.__snaps`: level 0 the state, 1 also the hashes of both canvases and
  the WebGL calls since the last snapshot (then reset), 2 also the grids (RGB at the middle of each square of 32 px)
  and the block means (64 px) of both canvases. A step is `{"eval": "__snap('a', 1)"}`; a case ends with the query
  `__snaps`.

**The cases**:

| Case | What it records |
|---|---|
| `init-script-contract` | The init script alone on a page without the game: `Math.random`, `performance.now`, the frame times, `cancelAnimationFrame`, the virtual timers, `__step`, `fetch`, the pointer-lock stubs, the WebGL context attributes and the call counter (swb gives Chromium's value for 7 of the 8 queries; `getContext('webgl2')` is `null` in swb). |
| `title-frames` | The page before the start: the state at frame 0 (before any draw: all 49 chunks dirty), frame 1 (the world is built), 2 and 6; level 2 at frames 1 and 6; the boxes of the HUD; 144 `pixels` of the page. |
| `start-pause-resume` | A click on the canvas starts the game; frames 1, 2, 10, 160; Escape opens the pause menu (a redraw every 20 frames); the Controls button; Escape closes. |
| `pause-menu-boxes` | The pause menu's boxes and 110 `pixels` (the veil's `backdrop-filter` over the canvas). |
| `views` | Ten views (below), one snapshot of level 2 each, in one page load. |
| `mine-place` | Start, aim at a grass block (`__view` with play), 10 steady frames, `mousedown` left for 30 frames (the block breaks in frame 29: `__pfMine`, `__peakMine`), `q` places a stone (`__pfPlace`, `__peakPlace`); snapshots with the calls. |
| `calls-steady` | 10 frames with the game running and no input at four views (ground, sky, far, under water): the calls per frame. |
| `calls-first-frame` | The calls at load, in frame 1 (the world's build) and in later frames. |
| `keys-move-look-menus` | `w` held 30 frames, sprint (a synthetic `ShiftLeft`), strafe, jump, the arrows, a mouse look, digits, the wheel, `h`, `e` (the inventory: a click on a stash item and a recipe). |
| `save-load` | Mine one block, Escape, Save world (`localStorage` has `sunvale.world.1` with 9 members), Load saved world. |
| `adaptive-resolution` | Frames of 50 ms lower the WebGL canvas to 998 x 562 and 717 x 403; frames of 10 ms raise it back after 90 and 180 frames; the HUD canvas stays 1280 x 720. |

The ten views (`views`, `__view`; PNGs from the Chromium run in `out/m23-s1a/views/`, via `--shots-dir`): the spawn at
noon, the river's water, trees, a far view over the canopy to the fogged mountains, the sun and its glare, dusk
(daylight 0.37), night with stars (daylight 0.07), under water (the eye at y 7.8; `submerged`), a tree shadow on grass
(the depth texture and `sampler2DShadow`) and a block 3 away with the outline and the hand (playing).

**What the game does per frame** (Chromium, `calls-steady`, `calls-first-frame`, `mine-place`):

- A drawn frame in the steady state: about 454 to 517 calls, 48 to 55 `drawElements` (32-bit indices; 1 `drawArrays` for
  the outline lines), 2 to 3 `bufferData` of 150 to 245 KB in all (the mobs, their shadows and the outline are
  `DYNAMIC_DRAW` meshes of 9 floats a vertex); each draw sets `mode`, binds the buffer and sets the 3 attribute pointers
  again. A game that is not playing draws a frame every 70 ms (every 330 ms with a menu).
- Frame 1 builds the world: all 49 chunks at once (108 `bufferData`, 12 MB, 1,496 calls), including a depth pass of
  98 draws into the 2048 x 2048 shadow map; later only the dirty chunks are rebuilt, but the shadow pass always draws
  all 49 chunks again (a mined block: 1,296 calls, 151 draws, 396 KB in that frame).
- At load: 250 calls and no draw: two programs, the texture array (`texStorage3D` of 5 levels of 16 x 16 x 23, 23
  `texSubImage3D` from canvases, `generateMipmap`), the 2048 x 2048 `DEPTH_COMPONENT24` texture (16.8 MB), 154 buffers.

The shaders, the numbers per view and the other APIs of the page are in the notes of the step (the roadmap's "Step 1
results" of M23).

**What swb answers today** (`probe --with-swb`, 2c206756): no crash and no tool error. `getContext('webgl2')` is
`null`, the page prints its message and stops at its `throw` (`__state().game` is `null`), the WebGL canvas stays
300 x 150 and its hashes are those of an empty buffer. Cases that click an element that the page would build
(`#guide`, `#save`, `#reserve button`) stop at that step with `swb failed (exit 1)`; the rest run to the end. The case
keys use the DOM key values that both browsers take (`w`, `q`, `Space`, `Escape`; not `KeyW`).

### Renderers and times of the voxel game (M23 step 1b)

Step 1b measured what the voxel game (target 16, step 1a's fixtures and answers) does on the
four WebGL renderers of headless Chromium, how long Chromium takes for the start and for a
frame, and what swb's interpreter costs with a stub that does no WebGL work. No change to swb.
Dates and numbers: 2026-12-21, Chromium 148.0.7778.96, swb release build of 2c206756 (no WebGL
code in swb), the development machine (20 cores, NVIDIA RTX 3060, Mesa 25.0.7).

**The option `--webgl NAME`** (global, and after any command): sets the flags and the environment of
one renderer for every Chromium that the tools start (`browser.launch`); `tools/swbtools/webgl.py`.
The result lists the renderer string that the page saw (`WEBGL_debug_renderer_info`, read once per
launch): a `renderer` member of each case of `probe --json`, a `renderer` member in the
`animation-cpu` result, a warning line on stderr for every command. The launch fails when the string
is not what the name asks for: Chromium falls back to SwiftShader without an error when a driver is
missing (`webgl.check_renderer`; also a missing file in `SWB_EGL_VENDOR_FILE` is an error). Without
the option Chromium's own default is used (`swiftshader`).

| Name | Chromium flags and environment | Renderer string (this machine) |
|---|---|---|
| `swiftshader` | none (the default) | ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver) |
| `gpu-vulkan` | `--use-angle=vulkan --enable-features=Vulkan --ignore-gpu-blocklist` | ANGLE (NVIDIA, Vulkan 1.4.357 (NVIDIA NVIDIA GeForce RTX 3060 (0x00002504)), NVIDIA) |
| `gpu-egl` | `--use-gl=angle --use-angle=gl-egl --ignore-gpu-blocklist` and the environment `__EGL_VENDOR_LIBRARY_FILENAMES` set to the EGL vendor file in `/usr/share/glvnd/egl_vendor.d/` that is not Mesa's (the environment variable `SWB_EGL_VENDOR_FILE` names another one) | ANGLE (NVIDIA Corporation, NVIDIA GeForce RTX 3060/PCIe/SSE2, OpenGL ES 3.2) |
| `llvmpipe` | the `gpu-egl` flags, no vendor file (glvnd takes Mesa's) | ANGLE (Mesa, llvmpipe (LLVM 19.1.7 256 bits), OpenGL ES 3.2) |

`gpu-egl` and `llvmpipe` use the same path as swb's planned one (EGL and OpenGL ES through glvnd), so
Chromium on them separates swb's errors from the differences between drivers. The tools name no GPU
vendor. `tools/probes/webgl-renderer.json` is the probe case that reads the renderer, the version and
the limits (`uv run --project tools swbtools probe --webgl NAME tools/probes/webgl-renderer.json`).
Tests: `tools/tests/test_webgl.py`.

| File | What it is |
|---|---|
| `tools/probes/voxel-frames.json` (6 cases) | The timing cases, in real time (no time control): `start`, `play-idle-30s`, `play-walk-30s`, and the same three with the stub (`-stub`). 1280 x 720, `js_timeout_s` 120. |
| `tools/probes/voxel-measure.js` | The init script of the timing cases. It only measures (below). |
| `tools/probes/voxel-stub.js` | The stub of `WebGL2RenderingContext` (below). |
| `tools/probes/voxel-cpu-steps.json` | The steps for `animation-cpu sunvale` (start the game, keep the player alive). |

**Rerun** (a quiet machine; see "Load" below):

```
uv run --project tools swbtools probe --json --webgl gpu-egl tools/probes/voxel-frames.json --case start --case play-idle-30s --case play-walk-30s
uv run --project tools swbtools probe --json --webgl gpu-egl --chromium-arg=--js-flags=--jitless tools/probes/voxel-frames.json --case start
uv run --project tools swbtools probe --json --with-swb --swb target/release/swb --case start-stub --case play-idle-30s-stub --case play-walk-30s-stub tools/probes/voxel-frames.json
uv run --project tools swbtools animation-cpu sunvale --js --seconds 30 --steps tools/probes/voxel-cpu-steps.json --webgl gpu-egl
uv run --project tools swbtools probe --json --compact --webgl llvmpipe --shots-dir DIR tools/probes/voxel-game.json   # step 1a's cases on one renderer
```

**The init script** (`voxel-measure.js`, after `<body>`; a second script, `__m.scriptEnd()`, follows the game's
script). `requestAnimationFrame` is wrapped: for each callback it records the browser's time stamp, the start and the
duration of the page's own callback, the page's `quality` (the adaptive resolution) and the WebGL canvas's width. The
long tasks come from `PerformanceObserver` where the browser has them (swb has none: its `longTasks` stay empty).
`scriptEnd` also wraps the page's top-level functions `update`, `camera`, `scene`, `rebuild`, `drawHand`, `hitBar`,
`sunClock` and `adapt` to time them. `AudioContext` and `webkitAudioContext` are `undefined`. `__m.start()` gives the
start; `__m.run(seconds, mode)` gives the statistics of `seconds` of play, `idle` (no input) or `walk` (W held, a
mouse turn of 4 px a frame that changes direction every 3 s, a jump every 1.5 s, all as events to `document`). The
player's health is set to 20 after every frame: **an idle player is killed by a slime after 22 s** (the first
version of the case measured a dead game). The cases wait for the first drawn frame, click the canvas (`begin()`) and
wait 1.5 s before the window. The first callback of a page runs with a time stamp from before the long script, and the
page skips it (`now - lastDraw < 70`): "the world frame" is the first callback that takes more than 5 ms.

**The stub** (`voxel-stub.js`): `canvas.getContext('webgl2')` returns an object with the 559 constants of
`WebGL2RenderingContext` (the values of the WebGL 1.0 and 2.0 IDL of the Khronos specifications; the table was read
from Chromium 148, which follows them) and all 227 methods of its prototype with their `length`s. A method does
nothing and returns what the page needs: an object for `create*` and `getUniformLocation`, `true` for the compile
and link status, `0` for `getError` and the attribute locations, `null` for `getExtension`, numbers for `getParameter`
(a table), `true` for `is*`, the complete status for `checkFramebufferStatus`. Other context types are real. It
loads after the init script (`voxel-init.js` or `voxel-measure.js`). To run step 1a's cases with it, add
`<script src="voxel-stub.js"></script>` after the init script in `html_replace` and the file to each case's `files` (a
derived case file; this one was made by a scratch script from `voxel-game.json` and is not kept).

**Frames on the four renderers** (`voxel-game.json`, one run per renderer, `--shots-dir` for the PNGs):

- The game states are the same on all four renderers: every field of all 11 cases except the canvas `hash`, `grid`
  and `blocks` (the states, the HUD, the calls per frame, the boxes). Three runs on each renderer are byte-identical
  to one another (the hashes, grids and block means too: each renderer, the GPU's included, is deterministic on
  this machine). So the tolerance must cover only the differences between renderers.
- The differences, per view, for the six pairs of renderers (the worst pair; points are the grid's 880 points at 3
  channels; blocks are the 240 means of 64 px; frame is the whole PNG, 921,600 pixels, the largest of the three
  channels' differences for the shares):

| view | grid mean | grid > 2 / 8 / 16 | blocks max / mean | frame mean | frame > 2 / 8 / 16 |
|---|---|---|---|---|---|
| spawn-noon | 0.24 | 1.3 / 0.7 / 0.4 % | 2 / 0.07 | 0.33 | 2.0 / 1.1 / 0.7 % |
| trees | 0.18 | 0.7 / 0.4 / 0.2 % | 2 / 0.09 | 0.23 | 1.5 / 0.8 / 0.5 % |
| far | 0.29 | 1.6 / 0.4 / 0.2 % | 2 / 0.07 | 0.26 | 1.9 / 0.9 / 0.5 % |
| sun | 0.10 | 0.3 / 0.2 / 0.1 % | 2 / 0.08 | 0.23 | 1.4 / 0.8 / 0.5 % |
| sunset | 0.20 | 1.0 / 0.5 / 0.2 % | 1 / 0.08 | 0.26 | 1.7 / 0.9 / 0.5 % |
| night-stars | 0.35 | 0.3 / 0.2 / 0.1 % | 2 / 0.12 | 0.33 | 1.1 / 0.5 / 0.2 % |
| shadows | 0.14 | 0.7 / 0.3 / 0.3 % | 2 / 0.07 | 0.20 | 1.4 / 0.7 / 0.4 % |
| block-close | 0.33 | 1.2 / 0.8 / 0.5 % | 4 / 0.09 | 0.32 | 2.0 / 1.1 / 0.7 % |
| water | 2.14 | 7.1 / 4.8 / 4.6 % | 27 / 0.59 | 1.89 | 8.9 / 4.6 / 4.2 % |
| under-water | 2.39 | 8.5 / 7.5 / 5.4 % | 29 / 0.96 | 2.28 | 10.4 / 7.0 / 6.7 % |

  The largest single difference is 240 (an edge pixel, a star: the page has no antialiasing, so the pixel on one
  side of a triangle edge differs between rasterizers), so a maximum is no criterion. The water views differ most:
  the surface's sparkle takes `sin(rand2(cell) * 102 + time * 2)` of a large argument, which the renderers round
  differently. The two renderers on the same GPU (`gpu-vulkan`, `gpu-egl`) differ by 0.00 to 0.10 (grid mean) in
  the normal views and by 0.31 and 0.66 in the water views. llvmpipe and SwiftShader differ from the GPU and from
  each other by the numbers above.
- **Proposed tolerance** (about 1.25 times the table, rounded; compare the views as step 1a's `views` case gives them):
  works item 1 (swb through EGL on the GPU against Chromium `gpu-egl`) and item 3 (swb on llvmpipe against Chromium
  `llvmpipe`), the eight views without water: grid mean at most 0.5, at most 3 % of the grid values more than 2 away,
  1.5 % more than 8, 1 % more than 16; block means at most 5 away, mean at most 0.2; the whole frame: mean at most
  0.6, at most 3 % of the pixels more than 2 away, 1.5 % more than 16. The views `water` and `under-water`: grid
  mean at most 3, at most 7 % of the values more than 16 away; block means at most 35 away, mean at most 1.2;
  frame mean at most 3, at most 9 % of the pixels more than 16 away (1.25 times the table, rounded up). These are the spread between renderers. Item 1
  and item 3 compare swb with the same driver as the reference (EGL on the same GPU; llvmpipe on llvmpipe), so swb
  should fall well inside them (the two renderers of one GPU differ by a tenth of the proposal in the normal views);
  tighten them to the measured values of swb's first runs if they do. No view needs the exact hash.

**Chromium's times** (real time, 1280 x 720, `fixtures/js/sunvale`; three runs of each case, the median of the
three; the machine was quiet: the cores in use before each run 0.03 to 0.19, from `/proc/stat`; the
1-minute load average at the start of a run was 1.35 to 13.3, high after the software-renderer runs of the
series itself, see "Load"):

| renderer | JS | script (ms) | the world frame (ms) | first frame ends (ms after the navigation) |
|---|---|---|---|---|
| gpu-egl | JIT | 281 | 90 | 377 |
| gpu-egl | jitless | 520 | 787 | 1,313 |
| gpu-vulkan | JIT | 80 | 92 | 180 |
| gpu-vulkan | jitless | 316 | 789 | 1,115 |
| llvmpipe | JIT | 188 | 100 | 294 |
| llvmpipe | jitless | 435 | 831 | 1,274 |
| swiftshader | JIT | 80 | 94 | 179 |
| swiftshader | jitless | 320 | 790 | 1,117 |
| stub (no GL work) | JIT | 65 | 88 | 167 |
| stub (no GL work) | jitless | 305 | 787 | 1,098 |

The script is the page's top level (the 59 canvases, the generated world; the world's meshing is not in it: the
first drawn frame does it, `rebuild()` takes 79 ms of its 88). With the JIT the script costs 65 ms without
GL; the real contexts add 15 ms (SwiftShader, Vulkan on the GPU), 120 ms (llvmpipe) and 215 ms (EGL on the GPU: the
program link waits for the driver's compile). Without the JIT the script is 4.7 times and the world frame 9 times
slower.

Thirty seconds of play at 1280 x 720 (the median of three runs; "largest" is the largest of the three):

| renderer | JS | frames | frame interval: median / p95 / largest (ms) | page callback: median / p95 / largest (ms) | long tasks |
|---|---|---|---|---|---|
| gpu-egl | JIT | 1,797 | 16.7 / 16.8 / 67 | 0.50 / 0.80 / 2.0 | 0 |
| gpu-egl | jitless | 1,794 | 16.7 / 16.8 / 67 | 2.60 / 3.00 / 7.3 | 0 |
| gpu-vulkan | JIT | 1,792 | 16.7 / 16.8 / 50 | 0.50 / 0.70 / 2.0 | 1 |
| gpu-vulkan | jitless | 1,799 | 16.7 / 16.7 / 100 | 2.60 / 3.50 / 5.7 | 0 |
| llvmpipe | JIT | 1,121 | 16.7 / 50.0 / 283 | 0.70 / 1.10 / 3.4 | 48 |
| llvmpipe | jitless | 1,109 | 16.7 / 50.0 / 300 | 3.50 / 5.50 / 9.2 | 68 |
| swiftshader | JIT | 418 | 66.7 / 133.3 / 367 | 1.00 / 2.20 / 36.2 | 328 |
| swiftshader | jitless | 387 | 66.7 / 150.0 / 350 | 5.40 / 7.40 / 39.5 | 331 |
| stub | JIT | 1,796 | 16.7 / 16.7 / 83 | 0.50 / 0.60 / 1.6 | 0 |
| stub | jitless | 1,795 | 16.7 / 16.7 / 83 | 2.50 / 2.80 / 5.7 | 0 |

That is the idle case. The walk case (the player moves through new views) is the same on the GPU renderers (frame 16.7
ms; callback 0.30 / 0.60 ms with the JIT and 1.30 / 2.50 ms without) and the same on the software renderers (llvmpipe
1,362 and 1,329 frames, SwiftShader 423 and 393). `quality` stays 1.00 and the canvas 1,280 wide on the GPU, the stub and llvmpipe;
SwiftShader's frames are over 42 ms, so the page lowers `quality` to 0.56 (717 x 403) in the first second
(`qualityMin`). On the GPU the page's callback takes 0.3 to 0.5 ms with the JIT and 1.3 to 2.6 ms without: the draw
calls are queued, the GPU works on its own; the frame is the browser's 60 Hz (a frame over 34 ms is rare: 0 to 2 in 30 s).
The idle player ends at y 10 and the walking one at y 17 to 19; the idle view costs more in `scene` (swb 7.6 ms against
2.2 ms; Chromium 0.37 against 0.20 ms with the JIT; the cause was not looked at).

CPU over 30 s of idle play at 1280 x 800 (`animation-cpu sunvale --js --seconds 30 --steps
tools/probes/voxel-cpu-steps.json --webgl gpu-egl`; one run each, the machine quiet): with the JIT 268 % of one core
(browser 127, renderer 128, GPU 12), without it 280 % (browser 127, renderer 142, GPU 11). The browser process takes
127 % in both: the headless compositor of a full-window canvas at 60 frames per second.

**swb's cost with the stub** (release build, `probe --with-swb` on the three `-stub` cases, three runs, the machine quiet:
1.5 to 1.9 load, 99 % idle before each run; real time, the page's own `requestAnimationFrame`; the Chromium columns are
the stub rows of the tables above):

| | Chromium JIT | Chromium jitless | swb |
|---|---|---|---|
| the page's script (ms) | 65 | 305 | 717 to 722 |
| the world frame (ms), `rebuild()` of 49 chunks | 88 | 787 | 1,730 to 1,756 |
| first frame ends (ms after the navigation) | 167 | 1,098 | 2,449 to 2,477 |
| frame callback, walk: median / p95 (ms) | 0.3 / 0.5 | 1.3 / 2.5 | 36.5 / 41.5 |
| frame callback, idle: median / p95 (ms) | 0.5 / 0.6 | 2.5 / 2.8 | 43.3 / 96.3 |

swb takes 11 times the script of Chromium with the JIT and 2.4 times the script without it, 20 and 2.2 times the world
frame. The frames in 30 s: 784 to 791 (walk) and 621 to 624 (idle); the frames are 33.4 or 50 ms apart (a multiple of
the 60 Hz tick). The page's own functions, per frame (the three runs of swb agree within 0.05 ms; Chromium without the JIT,
with the stub, in brackets):

| function | walk (ms per frame) | idle (ms per frame) |
|---|---|---|
| `update` (physics and input, 1 to 2 steps) | 0.86 (0.22) | 1.33 (0.26) |
| `scene` (the camera, the sort of the chunks, about 450 stub calls) | 2.2 (1.12) | 7.6 (2.25) |
| `drawHand` (Canvas 2D: `clearRect` of 1280 x 720, the tool by up to 24 `drawImage`) | 34.4 (0.05) | 38.7 (0.05), p95 86 |
| the rest of the callback (`hitBar`, `sunClock`, `adapt`, the DOM) | 0.02 | 0.02 |

**The script of the 3D world is not the cost; the held tool is.** `update` and `scene` take 3 to 9 ms in swb
(2.3 times Chromium without the JIT in the walk case, 3.6 times in the idle case); `drawHand`, Canvas 2D work of swb's raster, takes 34 to 39
ms a frame by itself (Chromium: 0.05 ms, the GPU does it). The stub removes the GL driver's work, not the call
count: the 450 calls of `scene` stay (as `js` calls into a closure here; real calls into a binding cost a native call each).

The rest of the frame, the style, layout and raster of the page at 1280 x 720 during play (`swb --headless --js --bench 5`
after the click: `stages` median, whole page, nothing cached): style 0.23 ms, layout 0.26, display list 0.07, raster 6.4 ms
(the two full-window canvases composited with the page); the 42 style runs and 40 layout runs of the load, the start
and 1.5 s of play add up to 2.2 and 11.4 ms. So about 7 ms a frame, as one full redraw.

The whole pipeline, in the frame loop with painted frames (`--init-script` that clicks the canvas after 4.5 s and keeps
the health, `--frame-loop-ms 16000`, `--eval` over the page's own record of the frames after the first second of play): idle
19.3 frames a second (214 frames in 11.1 s, interval 50 ms, callback median 42.7 ms), walk 21.8 frames a second (244
frames in 11.2 s, callback median 38.8 ms). The adaptive resolution went to 0.56 in both (frames over 42 ms).

**What the stub's numbers leave out**: the real WebGL work in swb: about 450 calls per frame through the binding, the
uploads of the moving meshes (150 to 250 KB a frame), the shadow pass after an edit (98 more draws), the context
creation and the shader compile at the start (Chromium on the GPU: +215 ms in the script), the 12 MB of meshes
and the 16.8 MB depth texture at the first frame, and the read-back or the swap of the frame into the page. No GUI
measurement (window, compositor) was made.

**Budgets proposed for works item 2** (1280 x 720 on the GPU; goal: at least 30 frames per second):

- *Start*: navigation to the first frame of the world, 4 s (swb's script and world frame with the stub take 2.5 s
  and Chromium without the JIT 1.1 to 1.3 s; the real GL work adds an unmeasured 0.2 to 1 s). Each part is a task of
  its own under the 5 s limit of a task (the script 0.72 s, the world frame 1.74 s release, about 2.2 s in a test
  build); the world frame is an animation-frame callback and does not count to the 30 s budget of long tasks (ADR
  0028, amendment of 2026-12-09), the script does.
- *Frame rate in play*: 30 frames a second (a frame of at most 33 ms: the callback including its GL calls and the
  rest of the pipeline at most 25 ms, so that the frame comes at the 33 ms tick); 60 is not a goal (16.7 ms).
- *Share of a frame that swb's script takes*, with `drawHand` as it is: the page's JavaScript is 3 to 9 ms of 46 to
  52 ms (6 to 19 %), `drawHand` 34 to 39 ms (70 to 80 %), the rest of the pipeline 7 ms (14 %). With the Canvas 2D hand
  at Chromium's cost the JavaScript would be 3 to 9 ms of 10 to 16 ms.
- *Risk, in numbers*: 30 frames a second **is in reach for swb's interpreter** (the page's JavaScript takes 3 to 9 ms
  of the 33 ms, with room for the 450 real GL calls: even at 20 microseconds each they come to 9 ms), **and is not in
  reach with `drawHand` as it is** (19 to 22 frames a second now, with the stub). It needs `drawHand` at about 10 ms or
  less (33 ms minus 3 to 9 ms of script, 7 ms of pipeline and a guess of 9 ms for the GL calls), a quarter to a third of its cost. The first thing to look at is the Canvas 2D `clearRect` and `drawImage` of the 1280 x 720
  canvas (step 6 of the M23 plan, added after this survey). A frame that goes over 42 ms makes the page lower its resolution
  (to 0.56: 717 x 403), which helps the GPU's work, not the script.

**After M23 step 6** (the same three-run method, 2026-12-22): `drawHand` takes 8.6 ms a frame (walk) and 10.4 ms
(idle; the hand alone 8.8 ms a call, the hit-flash frames 27 ms at p95); the frame interval mean is 16.8 ms (walk) and
19.3 ms (idle). The reduced cases are ignored tests of `swb-canvas` (`cargo test --release -p swb-canvas --lib
hand_timing -- --ignored --nocapture`, and `hit_flash_timing`): 6.6 and 17.4 ms on a performance core.

**After M23 step 8c** (the GUI on the NVIDIA GPU, `gui-latency sunvale --js --trace voxel-play`, 3 runs at `--window
1280x760`, 1 run with `WINIT_X11_SCALE_FACTOR=2 --window 2560x1520`): 49.7 frames a second at scale 1 (render 7.1 ms),
20.9 at scale 2 (render 19.4 ms). The render of the frame has a reproduction without WebGL for callgrind: the ignored
test `voxel_frame_reproduction` in `crates/engine/tests/canvas_2d.rs` (its doc comment has the command;
`SWB_VOXEL_SCALE`, `SWB_VOXEL_FRAMES` and `SWB_VOXEL_PNG` set the scale, the frames and a file for the last frame).

**Hybrid processor**: the development machine (i5-13500) has 6 performance cores and 8 efficiency cores. The same
test binary takes 6.55 ms on a performance core and 11.7 ms on an efficiency core (`taskset -c 2` against `taskset
-c 15`). Page timings mix both, so compare builds only within one series of runs, and pin unit-test timings with
`taskset`.

**Load.** The timing series ran on a machine with 98 to 99 % idle CPU before each run (the whole machine used 0.03 to
0.19 cores). The 1-minute load average is no gate: each software-renderer run (llvmpipe with 20 threads, SwiftShader)
raises it above 3 for the next 3 to 5 minutes, so the driver gated on the cores in use (a sample of 1 s from `/proc/stat`
before the run, at most 1 core). The first four series ran under the first gate (the load average at most 3) and the
others under this one; every run was done, none skipped. The three runs of each series agree: the medians above vary by
at most 3 % (the largest frame and the long tasks vary more: a task of the browser that lands in the 30 s).

### WebGL design probe (M23 step 3)

`tools/probes/webgl-design.json` (38 cases, JavaScript on) records what Chromium 148 does for the rules of ADRs 0060
and 0061: `limits` (the `getParameter` limits and strings), `contexts` (attributes, `getContext` on the same canvas),
six `drawing-buffer-*` sizes, `context-count`, `context-loss` (`WEBGL_lose_context`), `errors`, `compile`, `link`,
`reflection`, `sync-and-queries`, `preserve-drawing-buffer`, `buffers-and-ranges`, `version-position`,
`macro-underscores`, `detached-canvas`, `front-end` (84 shaders for the preprocessor, the tokens and the parser, M23
step 4b), `semantics` (105 shaders for the semantic rules, M23 step 4c and its fix rounds) and `link-rules` (75
programs for the link, its counting and the reflection, M23 step 4d: each with its `bindAttribLocation` calls and the
names that it asks `getUniformLocation`, `getAttribLocation` and `getFragDataLocation` for), and from M23 step 5a3a
`prototype` (the members and their `length`), `state-calls`, `buffer-calls`, `parameters` (every name of the WebGL 2
`getParameter` table and names that WebGL 2 does not have) and `not-done-calls` ("The WebGL validation (M23 step
5a3a)"), the six cases of step 5a3b, from M23 step 5a4a `present-reads`, `present-resize` and `present-screenshot`
("WebGL in the engine (M23 step 5a4a)"), and from M23 step 5a4b `read-pixels`. Run it on the software renderers only
(`--case NAME` runs one case):

```
uv run --project tools swbtools probe --json --webgl swiftshader tools/probes/webgl-design.json
__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json \
  uv run --project tools swbtools probe --json --webgl llvmpipe tools/probes/webgl-design.json
```

Each case is its own page. `drawing-buffer-8192x8192` makes Chromium refuse WebGL for the rest of its page, so keep
it a case of its own. The two renderers agree except in the limits (ADR 0060 section 6 has the table), a texel offset
of 8 (an error on SwiftShader, accepted on llvmpipe) and the location of an unused array element (`arr[2]`). The facts
are in the Context sections of ADRs 0060 and 0061; `front-end` adds that Chromium counts LF CR as two newlines;
`semantics` (105 shaders, M23 step 4c and its fix rounds) measures the semantic rules that the specification leaves open or that ADR 0061
had guessed (the renderers differ only in `invariant-after-use`, which Mesa rejects behind llvmpipe); `link-rules`
differs between the renderers in the limits (uniform vectors, varyings), in pairs of declarations that differ and that
the fragment shader does not use (Mesa fails them behind llvmpipe; the log then has the driver's text) and in the
locations of array elements and of a uniform in a `while (false)` body (the driver's pruning).

The answers of the shader cases (`compile`, `link`, `reflection`, `version-position`, `macro-underscores`,
`front-end`, `semantics`, `link-rules`; both renderers, kept once where they agree) are in
`crates/glsl/tests/data/chromium-webgl-design.json`: each case's source and stage, and Chromium's compile status and
log (the link cases also the link status and log, the reflection and link-rules cases the reflection). The test
`crates/glsl/tests/chromium.rs` (in `just check`) compiles each shader with `swb-glsl` and checks the status, the
place of the first `ERROR:` line, and the log up to that error against Chromium's, for every compile (427 of 435 after
M23 step 4d; 432 of 435 with uniform blocks and GLSL ES 1.00, ADR 0180); it lists the departures of ADR 0061 with swb's own log (the nesting limit,
`invariant` after a use). It links the 92 programs of `link`, `reflection` and `link-rules` and checks the link status
and log and, for a linked program, the active attributes and uniforms (names, sizes, types, in any order) and the
answers to the names that the probe asked; where the renderers differ, the list `RENDERER` names the answer that swb's
limits and rules follow (llvmpipe for the uniform vectors and for unused declarations that differ, else SwiftShader),
and `LINK_LOGS` swb's log where Chromium's is the driver's. After a new probe run, write the data file again with `uv run --project tools swbtools webgl-design-data
SWIFTSHADER.json LLVMPIPE.json [...]` (`tools/swbtools/webgl_design.py`, no browser; the answer files are the
`probe --json` outputs, in pairs, later pairs override earlier cases; `--out` and `--probe` change the files). The same
answers give the committed file byte for byte.

### Khronos GLSL ES 3.00 verdicts (M23 step 4a)

`just webgl-cts-record` (`swbtools webgl-cts record`, `tools/swbtools/webgl_cts.py`) records what headless Chromium
does with the shaders of the Khronos WebGL conformance suite (ADR 0061 section 7). The recipe names the commit
(39443210f7f81db4773eb104facadfb85d05dfa4) and clones the repository once into `out/webgl-cts/WebGL` (sparse: `LICENSE.txt`
and `sdk/tests/`; `WEBGL_CTS_DIR` overrides; a checkout at another commit gives a warning and the data file names the
commit that it saw). The tool serves `sdk/tests/` with the local server of `tools/swbtools/wpt.py` and runs each page of
`conformance2/glsl3/00_test_list.txt` (60) in a page of its own, 4 at a time, first with `--webgl swiftshader`, then with
`--webgl llvmpipe` (the command sets both renderers itself; the global option is ignored). A page ends when the
harness has called `notifyFinishedToHarness` (`window._didNotifyFinishedToHarness`), at most 60 s later; a page
that does not end is listed (`timed_out`) and kept with what it recorded; a page that does not answer the read of its results within 5 s (an endless script) is kept with an error and the run goes on. A run takes about 25 s.

**The recorder** (`tools/swbtools/webgl_cts_wrapper.js`, an init script) wraps `shaderSource`, `compileShader`,
`bindAttribLocation`, `attachShader`, `detachShader` and `linkProgram` of `WebGLRenderingContext.prototype` and
`WebGL2RenderingContext.prototype`. After each `compileShader` it reads the stage, the status and the info log with the
prototype's own methods (so every compile is recorded whether the page asks or not); after each `linkProgram` the link
status and log, the attached compiles (`getAttachedShaders`), the `bindAttribLocation` bindings that GL accepts (index below `MAX_VERTEX_ATTRIBS`, no `gl_`, `webgl_` or `_webgl_` prefix, at most 1024 characters; no `getError` call), and for a successful link the reflection:
`getActiveAttrib` (name, type, size) with `getAttribLocation`; `getActiveUniform` with whether `getUniformLocation` is
non-null, for an array (`name[0]`) also `name[1]` and `name[size]`; `getFragDataLocation` of the names of the `out`
declarations of the fragment source (found by a pattern on the source, not by a parser). It asks only valid objects
and makes no GL error, with one exception that it avoids: a name over 256 characters is not asked (`"long": true`,
`location: null`), because the page `uniform-location-length-limits` checks the errors of such names (the first
version failed that page by 1 of 8). With the recorder all 60 pages report no failed check (`RESULTS.fail` is 0).

**The data file** `crates/glsl/tests/data/khronos-glsl3.json` (about 0.7 MB, compact JSON; the first line is the header
with the suite commit, the Chromium version, the renderer strings, the notice, the counts and the pages that did not
end; then `"compiles":[` and `"links":[` with one case per line): a compile has `id`, `stage`, `language` (`300 es`
or `100` by the `#version` rule of ADR 0061 section 2: a directive at the start of line 1, after only spaces, tabs and block comments that end on
line 1; else `100`: Chromium compiles any other shader as ES 1.00; `misplaced_version` marks one with a `#version` directive elsewhere, which fails for that reason), `source`, `pages` and for each renderer `{status, log}` (`null` when
that renderer did not make the compile); a link has `id`, `shaders` (the compile ids, vertex first), `bindings`, `pages`
and for each renderer `{status, log, reflection}`. Marks: `differs` (a list; compiles: `status`, `first_error` (the first
`ERROR:` line of the log); links: `status`, `log`), `reflection_differs`, `missing_in` (the renderers that did not make the case) and
`unstable` (one renderer gave two verdicts, or two reflections, to one case). The cases have no duplicates: a compile is the pair
(stage, source), a link the pair of its compiles and its bindings. Two runs give the same file byte for byte.
The license text is `KHRONOS-WEBGL-LICENSE.txt` in the same directory.

**Counts** (Chromium 148.0.7778.96, 2026-12-21; SwiftShader (Vulkan 1.3.0) and llvmpipe (LLVM 19.1.7)): 60 pages run,
0 timed out, 0 failed. 795 compiles: 769 in GLSL ES 3.00 and 26 in ES 1.00 (the default shaders of the harness, the four shaders of `misplaced-version-directive` whose directive is not at the start of line 1 (`misplaced_version`: Chromium compiles them as ES 1.00 after an error) and the
few ES 1.00 pages: expected to fail in M23, counted apart by step 4c), 447 links. Failed compiles: 301 on each renderer
(293 in ES 3.00; most are the pages' expected errors), failed links: 3 on each. Between the renderers: no compile or
link differs in status or in the first `ERROR:` line, and the logs of the 787 shared compiles are identical. The
differences are 8 compiles and 4 links that only one renderer made (all of `texture-offset-out-of-range`, whose
shaders use `MIN_PROGRAM_TEXEL_OFFSET` and `MAX_PROGRAM_TEXEL_OFFSET`, which differ: ADR 0060 section 6), and 3 links
whose reflection differs: an active uniform (`u` in `array-assign-constructor`, `u_zero` in
`matrix-row-major-dynamic-indexing` and `switch-case`) has a location on SwiftShader and none on llvmpipe.

Re-record: `just webgl-cts-record` (needs Chromium through Playwright, Mesa's llvmpipe and the network for the first
clone only). Tests: `tools/tests/test_webgl_cts.py` (the classification, the merge, the marks, the file format; no
browser, no network). The file is data for the tests of `swb-glsl`; changing it changes those tests' expectations.

### The conformance score of the shader checker (M23 steps 4c and 4d)

The test `crates/glsl/tests/khronos.rs` (in `just check`, no browser) compiles every recorded compile of
`khronos-glsl3.json` with `swb-glsl` on a thread with a 2 MiB stack and counts (ADR 0061 sections 6 and 7): the GLSL ES
3.00 compiles whose status equals the expected one (`compile_status`), of those that both reject the ones whose first
`ERROR:` line has the same line number (`first_error_line`; token and message are not scored), and the GLSL ES 1.00
compiles (`language: "100"`, `misplaced_version` included; `es100`) whose status equals Chromium's (`es100_status`; ADR
0180 section 5: until then they were all rejected and counted as `es100_rejected`).
The expected verdict is Chromium's; the 8 compiles that one renderer made (texel offsets) get the verdict of swb's
limits (-8 to 7, as SwiftShader): the swiftshader-only answers stand, and the two llvmpipe-only accepted offsets (-32,
31) are expected to fail at the line of the call. The counts are in `crates/glsl/tests/data/khronos-glsl3-scores.json`;
the test fails when a count drops and prints when one rises. `just glsl-scores` runs it alone, `--update` writes the
new counts (`SWB_GLSL_SCORES_UPDATE=1`), `--list` prints each case that differs (`SWB_GLSL_SCORES_LIST=1`).

The link score (M23 step 4d, same test and file): each recorded link is linked with its bindings. `link_status`
counts the links whose status equals Chromium's (the 13 links with a GLSL ES 1.00 shader are counted apart, in
`links_es100` and `links_es100_status`; a link of a shader whose texel offset is outside swb's limits is expected to
fail). Of the links that both Chromium and swb make (`both_link`), the counts of those whose reflection equals
Chromium's: `reflection_attributes` and `reflection_uniforms` (the active names, types and sizes, in any order),
`attribute_locations` (`getAttribLocation` of each active attribute), `uniform_locations` (whether
`getUniformLocation` finds the entry, its element 1 and the element past its size; the 3 links where llvmpipe's driver
prunes take SwiftShader's answer, which is swb's rule), `frag_data_locations` (`getFragDataLocation` of the outputs).
The ratchet covers all of them.

Score at M23 step 4d: compiles 762 of 769 statuses (the 7 others are uniform blocks, rejected on purpose), 297 of 297
first error lines, 26 of 26 GLSL ES 1.00 compiles rejected; links 430 of 434 statuses (the 4 others need uniform
blocks), 13 of 13 GLSL ES 1.00 links rejected; of 427 links: attributes 427, attribute locations 427, uniforms 420
(the 7 others: Chromium drops a statement without effect, such as `texture(s, p);` or an empty `switch`, before it
decides static use), uniform locations 427, fragment outputs 427. With ADR 0180: 769 of 769 and 434 of 434 statuses,
26 of 26 GLSL ES 1.00 compile statuses and 13 of 13 link statuses equal to Chromium's; of 431 links: attributes 431,
attribute locations 431, uniforms 424, uniform locations 431, fragment outputs 431.

### The emitted text in Chromium (M23 step 4d)

A one-off check, not in `just check` (ADR 0061 section 7; the check against the driver in the GPU process comes with
step 5a): the emitted text of every recorded compile that swb accepts, of every recorded link that swb links, and of
the shaders and programs of `chromium-webgl-design.json` that swb accepts, compiled and linked in Chromium.

```
cargo test -p swb-glsl --test khronos -- --ignored emitted_text_probe
__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json \
  uv run --project tools swbtools probe --json --webgl llvmpipe out/glsl-emitted-probe.json > out/emitted-llvmpipe.json
```

The ignored test writes the probe file (`SWB_GLSL_EMIT_PROBE` changes the path): cases of at most 300 shaders, each
page compiling its shaders and linking its programs and returning the counts and the logs of the failures (`bad`).
Every emitted shader must compile and every emitted program must link. Result at M23 step 4d: 1,487 of 1,487 shaders
compile and 467 of 467 programs link, on llvmpipe and on SwiftShader.

### The EGL and OpenGL ES boundary (M23 step 5a1)

`swb-gl-ffi` (ADR 0060 section 8) has three kinds of tests.

- **Without a driver** (in `just check`): the lint tables (`lint_tables.rs`), the declaration test
  (`declarations.rs`), the pixel transfer sizes (`pixels.rs`), the shadow of the vertex state (`vertex.rs`), the
  uniform counts, the handles, and `SharedMemory` on sealed and unsealed memfd files (`shm.rs`).
- **The declaration test** compares every declared EGL and OpenGL ES function (the macro of `loader.rs` that
  declares a table also lists its signatures as Rust type names) with `crates/gl-ffi/tests/data/khronos-commands.txt`:
  each C type of the registry is mapped to its Rust type (`GLenum` to `u32`, `GLsizeiptr` to `isize`, `const T *` to
  `*const T`, ...), and the test fails on any difference, on a declared function that the extract lacks and on a
  function of the extract that is no longer declared. After a change of the declarations, rewrite the extract with
  `uv run --project tools swbtools khronos-registry` (it reads the names from `loader.rs`; the registry commits are
  pinned in `tools/swbtools/khronos_registry.py`; tests never use the network). The constants of `consts.rs` and the
  enums of `swb-gpu-ipc` were checked against the same `gl.xml` and `egl.xml` once, by hand (all equal).
- **With the driver** (`tests/driver.rs`, Cargo feature `driver-tests`; not in `just check`; in `just check-webgl`): contexts on llvmpipe, draws read back into memory and into shared memory, a multisample
  resolve and a flipped blit, texture uploads with an unpack layout, the refusals of the safe layer, a failed compile,
  two contexts on one thread. M23 step 5b2: `uploads_read_exactly_the_computed_bytes` uploads every format and type of
  OpenGL ES 3.0.6 Tables 3.2 and 3.3 with `texImage2D`, `texSubImage2D`, `texImage3D` and `texSubImage3D` and an
  unusual unpack layout (alignment 8, a longer row and image, every skip) from memory that ends where an unreadable
  area (`mprotect` without access) starts, so a read past the computed size faults; one byte less is refused before
  the driver; `samplers_and_copies` (samplers of another context are refused). M23 step 5b3:
  `sample_counts_of_the_renderbuffer_formats` (`glGetInternalformativ` writes at most the count that the layer
  passes; llvmpipe gives `[4]` for RGBA8 and also counts for integer formats, which the browser drops),
  `a_layer_of_an_array_texture_is_drawn`, `occlusion_queries_are_read_after_a_fence` (results without a wait after
  the fence; a query or texture of another context is refused). They run on Mesa's software renderer only:

```
__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json LIBGL_ALWAYS_SOFTWARE=1 \
  LP_NUM_THREADS=2 cargo test -p swb-gl-ffi --features driver-tests
```

Each test first checks that `__EGL_VENDOR_LIBRARY_FILENAMES` names a file of Mesa's library (else it panics before it
opens EGL) and that the renderer is llvmpipe. `LIBGL_ALWAYS_SOFTWARE=1` goes with the vendor file (step 5a2 fix
round: Mesa never picks a hardware device, also on a machine whose GPU has a Mesa driver; step 2 had seen a crash in
`eglInitialize` of a device candidate with the variable and without the vendor file, and the tests pass with both
on the development machine, whose other vendor file is NVIDIA's). Result at step 5a1: 7 of 7 pass (0.3 s).

`swb-gpu-ipc` (in `just check`): every command and message round-trips; the hostile tables of `tests/codec_hostile.rs` (the round trips are in `tests/codec.rs`)
(records: lengths past the end, unknown operations, ids that do not exist or are in use, enums outside the sets,
inline data over 64 KiB, transfer ranges past the area, uniform counts without their bytes; messages: unknown and
wrong-direction kinds, sizes, area sizes, limits and logs) and of `tests/framing.rs` (over a socket pair in the test
process: a header over 64 KiB, a message or header cut short, too few, too many and extra descriptors, a payload that
does not decode, received files without seals or of another size) each give their error.

### The GPU process (M23 step 5a2)

The GPU process (`swb --gpu-process`, the crate `swb-gpu`) and the browser's side of it (`GpuHost` and `Channel` in
`swb-gpu-ipc`, ADR 0060 sections 1 to 5) have three kinds of tests.

- **Without a driver** (in `just check`): the host against a fake GPU process (`crates/gpu-ipc/src/host/tests.rs`: a
  thread that speaks the protocol over the socket pairs and answers, hangs at a flush, crashes at a flush, ends before
  `Ready`, reports another build id, sends a reply that was not asked for or stops reading its channel; a deadline of
  300 ms): flushes with their back pressure, deadlines in waits and in `poll`, a reply that came in time but was read
  late, kills, restarts, a send to a process that does not read (it ends at the deadline), the blame (the page with the
  oldest outstanding request, not the page that notices first, A; a page that was dropped while its request hung, B; a
  crash with two flushes pending blames the older one only, C), 3 blames end WebGL for the page, 5 ends or a process
  that is not `Ready` end it for the session, the transfer area, drops; a bounded reap of a child that outlives its
  kill (`host/process.rs`). The unit tests of `swb-gpu`
  (the command line, the ids of a context, the page state, the driver's limits from `Ready`). `crates/swb/tests/gpu_process_flag.rs`:
  a default build answers `--gpu-process` with "swb: this build has no WebGL (no GPU process)" and status 2, and a
  `GpuHost` on it names the path, the status and the feature; a `webgl` build refuses other command lines.
- **The GPU process tests** (`crates/swb/tests/gpu_process.rs`, `required-features = ["webgl"]`): the real
  `swb --gpu-process` of the test build (`CARGO_BIN_EXE_swb`; Cargo builds it with the tests' features, among them the
  test-only commands of the dev-dependencies) started by `GpuHost::for_tests`, which sets Mesa's EGL vendor file and
  `LIBGL_ALWAYS_SOFTWARE=1` and `LP_NUM_THREADS=2` for the child and panics unless the renderer is llvmpipe. Cases: the frame image equals the drawn
  pixels top row first, with and without `antialias`; `readPixels` of framebuffer 0 (bottom row first) and a read of
  the drawing buffer; `preserveDrawingBuffer` `false` and `true`; a resize (cleared; the page's scissor test is still
  on after a present); data through the transfer area and a `bufferData` of 3 MiB of zeros; a driver error
  (`Errors`) and a program that the driver rejects (`ProgramFailed`, then its draws are dropped); a bad record that
  loses its context only; a crash (`TestCrash`: the contexts are lost, a new process draws); a hang (the one endless
  shader of the tests, llvmpipe, 64 x 64, a deadline of 1.5 s: the process is killed, the page is blamed, a new
  process draws); the end of the GPU process when its browser is killed (the test binary runs itself as the browser);
  the wrong binaries (a missing file, a file that is not a program, a program that is not swb, a script that answers as
  a default build does, a stale build id).
- **The hostile tests of the process** (`crates/swb/tests/gpu_process_hostile.rs`, `required-features = ["webgl"]`): a
  raw socket speaks the protocol to the real process like a hostile page. A file that is not a memfd, an unsealed
  memfd, a file of another size than the message says, a flush without a command buffer, a context id that does not
  exist, the id of another channel's context, context id 0 and `TestCrash` without `--gpu-test-commands` each end
  their channel only; the process and a good channel go on. The 65th context fails without ending its channel; a
  second `Open` of an id ends the duplicate and not the original; the 65th channel ends alone, and closed channels
  free their places; a channel that does not read its answers while the process presents in a loop ends alone (the GL
  thread's send times out after 5 ms) and the other channel keeps working.
- **The driver test** (`crates/swb/tests/gpu_process_shaders.rs`, ADR 0061 section 7): every program that the checker
  links and every shader that it accepts in `crates/glsl/tests/data/khronos-glsl3.json` and
  `chromium-webgl-design.json` is emitted and sent through the protocol (`CompileShader`, `AttachShader`,
  `LinkProgram` with the checker's uniform list) to the GPU process on llvmpipe. A program must link; a shader that no
  recorded link uses is linked alone, so the driver's link fails for the missing stage, and `ProgramFailed` must name
  no failed compile. Result at step 5a2: 1,020 cases (467 programs, 553 single shaders, 1,487 shaders), 0 failures,
  under a second.

`just check-webgl` (clippy with `--features
swb/webgl,swb-automation/webgl,swb-gl-ffi/driver-tests,swb-gpu/gpu-test-commands`, cargo-deny, `just test-webgl`,
`just hostile-webgl`) runs them all. `just test-webgl` first checks that `libEGL.so.1` and `libEGL_mesa.so.0`
are installed and finds Mesa's vendor file (else it fails with the name of what is missing), builds `swb` with
`--features webgl` in the test profile (`target/debug/swb`, the binary that the tests start; `GpuHost::for_tests`
looks for `SWB_GPU_BINARY`, then `swb` next to the test binary's directory, then `CARGO_BIN_EXE_swb`), then runs the
driver tests of `swb-gl-ffi`, the tests of `swb-gpu` and `swb-gpu-ipc` with the test-only commands, and the four
GPU process test files, all with `__EGL_VENDOR_LIBRARY_FILENAMES` set to Mesa's vendor file, `LIBGL_ALWAYS_SOFTWARE=1`
and `LP_NUM_THREADS=2`, then the tests of `swb-web` with `--features webgl` (no driver; "The WebGL validation (M23
step 5a3a)"), the engine's WebGL tests (`crates/engine/tests/webgl.rs`, "WebGL in the engine (M23 step
5a4a)") and last the voxel game (`crates/automation/tests/voxel_game.rs`, "The voxel game against Chromium on
llvmpipe (M23 step 5a4b)").
`just check` stays without EGL: its `cargo test --workspace` builds `swb` without `webgl`, and the test files that
need the GPU process have `required-features = ["webgl"]`. The WebGL hostile cases of ADR 0060 section 11 are in
"Hostile-page set", "WebGL builds of the set".

### The WebGL validation (M23 steps 5a3a, 5a3b, 5b1, 5b2 and 5b3)

The browser's side of WebGL 2 (`crates/web/src/webgl/`, ADR 0060 section 3) is tested without a GPU process: a
`Recorder` (`swb_web::Recorder`, a `GpuSink` that keeps the records as `Debug` texts, the transfers, the contexts and
their sizes) stands in for the page's channel. The tests need the feature `webgl` of `swb-web` and no driver; `just
test-webgl` runs them (`cargo test -p swb-web --features webgl`); `just check` runs the default build.

- **Unit tests** (`crates/web/src/webgl/tests.rs` and the tests of `limits.rs`, `drawing.rs`, `errors.rs`): each
  rule of the calls of step 5a3a with its error code (the error flags, `enable` and `isEnabled`, `blendFunc`,
  `viewport`, `clear`, `bindBuffer` with the WebGL buffer types and the targets that are not done, `bufferData` in
  Chromium's order of checks, `deleteBuffer`, `vertexAttribPointer` with its alignment and stride rules,
  `getVertexAttrib`, `getParameter`), the records of a short sequence, the transfer of data over 64 KiB, the memory
  limits of the page and the host, the 16 contexts of a page and the 32 of a host, a lost context's answers, the
  limits lowered by a `Ready`, the sizes of the drawing buffer. Step 5a3b (`tests_objects.rs` and the tests of
  `uniforms.rs`, `textures.rs`, `draws.rs`, `list_bindings.rs`): the records of a link (the emitted text, not the
  page's), deletes that wait for their users, the element places of `Uniform` records, a program that the driver
  rejected, texture memory, tightly packed image uploads, the index checks after a new `bufferData`, a depth-only
  framebuffer, the byte cap of shader sources, a lost context's answers. Step 5b1 (the tests of `state.rs`,
  `vertex.rs`, `buffers.rs`): the fixed-function state calls with their codes and `getParameter` answers,
  `clearBuffer*`, the current values, `vertexAttribIPointer`, the divisors, the vertex array objects with their own
  state, `bufferSubData`, `copyBufferSubData` and `getBufferSubData` in Chromium's order of checks, the element array
  copy after each write, the upload of data over 64 MiB in parts. Step 5b2 (`tests_textures.rs` and the tests of
  `formats.rs`, `uploads.rs`, `textures.rs`, `texture_bindings.rs`): the format table against OpenGL ES 3.0.6
  Tables 3.2 and 3.3 and the image source table (every pair converts, the zero fill pair of each format is an upload
  pair), the conversions of image pixels, the copy rules, images without data, uploads over 64 MiB in parts, flipped
  views, copies cut to the read framebuffer, samplers, the memory of images and mipmaps. Step 5b3
  (`tests_framebuffers.rs`, the tests of `blits.rs`): renderbuffer storage records (samples rounded up,
  `DEPTH_STENCIL` as `DEPTH24_STENCIL8`) and their memory, a renderbuffer deleted while attached, blit and layer
  records, query results that apply only for their last end, a sync that signals after its task and flush.
- **Through scripts** (`crates/web/tests/webgl.rs`, `#![cfg(feature = "webgl")]`): the probe cases `prototype`,
  `contexts`, `errors`, `state-calls`, `buffer-calls` and `parameters` of `tools/probes/webgl-design.json` run in swb
  (the case's page, a recorder as the sink) and are compared key by key with Chromium's answers on SwiftShader
  (`crates/web/tests/webgl/chromium-swiftshader.json`); the keys where swb departs are listed with their reason, and
  a departure that agrees with Chromium fails the test. `prototype` compares the members of
  `WebGL2RenderingContext` (227 functions with their `length`, the attributes, 559 constants) and the WebGL
  interfaces. Also: the indexed buffer binding points of both kinds (`UNIFORM_BUFFER`, `TRANSFORM_FEEDBACK_BUFFER`; no member is left that is not done), the sizes and the other context types of a canvas, one
  flush per task, no WebGL names in a worker. `crates/web/tests/webgl_off.rs` (`#![cfg(not(feature = "webgl"))]`, in
  `just check`): a default build has no WebGL names and `getContext('webgl2')` is `null`. Step 5a3b adds the cases
  `program-calls`, `link`, `reflection`, `uniform-calls`, `texture-calls`, `framebuffer-calls`, `draw-calls` and
  `buffers-and-ranges` (departures: the reflection's order, the first compile error only, GLSL ES 1.00, an index
  above `MAX_ELEMENT_INDEX`, `READ_BUFFER` after a failed `readBuffer`). Step 5b1 adds `state-calls-5b`,
  `stencil-consistency`, `clear-buffer-calls`, `buffer-sub-calls`, `vertex-attrib-calls`, `attrib-types`,
  `instanced-calls` and `vertex-array-calls` (departures: a NaN component of the clear color; the pixels and the
  buffer bytes, which the recorder does not have). Step 5b2 adds `tex-image-calls`, `tex-image-3d-calls`,
  `copy-tex-calls`, `compressed-calls`, `sampler-calls` and `sampler-draws` (departures: level 14 of a 2D texture
  exists with swb's `MAX_TEXTURE_SIZE` of 16384). Step 5b3 adds `renderbuffer-calls`,
  `framebuffer-renderbuffer-calls`, `framebuffer-texture-params`, `framebuffer-layer-calls`, `blit-calls`,
  `invalidate-calls`, `internalformat-calls`, `query-calls`, `sync-calls`, `output-types` and `uniform-indices`
  (departure: level 14 of a 2D array texture, as above). The comparison goes into arrays element by element (so -0 and 0
  are equal).
- **The voxel page** (`crates/web/tests/webgl_voxel.rs`, feature `webgl`): the fixture `fixtures/js/sunvale` loaded
  with a recorder records Chromium's counts of its load (154 buffers, two programs through the checker, 23 layers
  of the texture array from 16 x 16 canvases, the 2048 x 2048 depth texture and its framebuffer) without an error,
  and its first animation frame the 98 draws of the shadow pass and the main pass without an error (the main pass
  culls by the canvas size, which the test document without layout makes 0 x 0).
- **Through a GPU process** (`crates/web/tests/webgl_gpu.rs`, feature `webgl`, needs EGL and llvmpipe; `just
  test-webgl` runs it after it builds `swb` with `webgl`): a page's program with float, unsigned and matrix
  uniforms, a texture array from a 2D canvas with `UNPACK_FLIP_Y_WEBGL`, a depth texture in a framebuffer and an
  indexed draw run in `swb --gpu-process` (`GpuHost::for_tests`, the page's `Channel` as the sink); the presented
  pixels are compared with the expected colors.
- **The IDL gating** (`crates/webidl/src/lib.rs`, in `just check`): the output of `[SwbFeature]` on an interface and
  on members, its errors, and the buffer types in overloads and unions.

The answers of the probe cases `prototype`, `state-calls`, `buffer-calls`, `parameters` and `not-done-calls` (M23
step 5a3a) come from one run on SwiftShader (`uv run --project tools swbtools probe --json --webgl swiftshader
tools/probes/webgl-design.json --case prototype --case state-calls --case buffer-calls --case parameters --case
not-done-calls`); `not-done-calls` records what Chromium does for members that swb does not do yet (for steps 5a3b
and 5b). Step 5a3b added `program-calls`, `uniform-calls`, `texture-calls`, `framebuffer-calls`, `draw-calls` and
`canvas-upload` (the texel values of a 2D canvas upload: straight by default, premultiplied and flipped by the unpack
parameters; it needs `framebufferTextureLayer` and `readPixels`, which step 5a3b does not do, so no swb test reads
it) and ran them with `buffers-and-ranges`, `errors`, `link` and `reflection`, each case in its own run (`--case
NAME`; with all ten in one run Chromium's page load timed out at the sixth). Step 5b3 ran its eleven validation
cases in one run on SwiftShader (`uniform-indices` again after its uniforms were declared in the order of Chromium's
reflection, which lists struct members first and samplers last) and `blit-pixels` and `query-sync-results` on
llvmpipe (`--webgl llvmpipe`, answers in `crates/engine/tests/data/webgl-llvmpipe.json`).

### WebGL in the engine (M23 step 5a4a)

Pages with a GPU process (ADR 0060 sections 4, 5 and 11): `crates/engine/tests/webgl.rs` (`required-features =
["webgl"]`; `just test-webgl` runs it with the EGL environment of llvmpipe after it builds `swb` with `webgl`). Each
test gives its pages a `WebGlHost` of its own (`GpuHost::for_tests`) and compares with Chromium 148's answers on
llvmpipe in `crates/engine/tests/data/webgl-llvmpipe.json` (the `probe --json` outputs of the cases below without
their labels; the scripts are in `tools/probes/webgl-design.json`):

- the sizes of the drawing buffer (`drawing-buffer-0x0`, `-8193x100`, `-20000x20`, `-70000x10`, `-5000x5000`; the
  last departs by the memory rule of ADR 0060 section 4);
- `present-reads`: a canvas drawn with a shader and read with `drawImage` into a 2D canvas in the same task and after
  two animation frames: outside the document (kept), in the document (cleared), with `preserveDrawingBuffer` (kept);
  `premultipliedAlpha: false`, a premultiplied color, `alpha: false`, `antialias: false`; `toDataURL` against a 2D
  canvas of the same pixels;
- `present-resize`: a new size clears the buffer and keeps the viewport; the same width again does not clear;
- `present-screenshot`: the screenshot of five drawn canvases (a viewport draw, `alpha: false`, straight and
  premultiplied half alpha over white, a canvas scaled by CSS with its top half drawn), each channel within 2;
- `read-pixels` (M23 step 5a4b, `readPixels` into a view): the drawing buffer with its attributes, a rectangle partly
  and wholly outside it (those bytes stay as they were), `PACK_ALIGNMENT`, `PACK_ROW_LENGTH`, `PACK_SKIP_PIXELS` and
  `PACK_SKIP_ROWS`, `dstOffset`, an RGBA8 and an RGBA8UI texture of a framebuffer, and the errors and their order
  (`null` first, then the enums, then the sizes; an incomplete framebuffer, a read buffer `NONE`, a format and type
  that the read buffer does not take, a view of another type, a destination too small, the `PIXEL_PACK_BUFFER`
  form); one listed departure: after `readBuffer(NONE)` Chromium still reads the drawing buffer, swb gives
  `INVALID_OPERATION` (OpenGL ES 3.0.6 §4.3.2);
- `texture-pixels` (M23 step 5b2): uploads of every kind of format and type from views with an unusual unpack
  layout and from a 2D canvas, flipped and premultiplied views, a texture array with image parameters, copies from
  the drawing buffer (zeros and untouched pixels outside it), a sampler that changes the filter, a shadow sampler,
  uploads over 64 MiB; each read back through a draw into a framebuffer and `readPixels` (departures: the
  conversions of a 2D canvas into `RGBA8UI`, `R11F_G11F_B10F` and `RGB10_A2`, where Chromium converts on the GPU or
  from a float); `image-sources` (an asynchronous script, data URLs): image elements without `src`, loading, broken
  (`INVALID_VALUE`) and loaded, with the unpack parameters, by format, as sub uploads, a WebGL canvas, an
  `ImageData`, a texture array from an image;
- `blit-pixels` (M23 step 5b3): a multisampled renderbuffer resolved, blits from and into the drawing buffer with
  and without `antialias`, a source rectangle partly outside the read framebuffer (those destination pixels stay; the
  driver clips), `LINEAR`, the scissor, a stencil blit, layers of 2D array and 3D textures, renderbuffer formats and
  the zeros of a new renderbuffer; `query-sync-results` (an asynchronous script): occlusion queries, the transform
  feedback query and sync objects unavailable in their task and available in the next, a query that begins again
  (departures: two animation frames after a timer task swb's sync is signaled, Chromium's not yet);
- `context-loss` with `Page::lose_webgl_contexts` in the place of `WEBGL_lose_context`: the answers of a lost
  context, `webglcontextlost`, `preventDefault`, `webglcontextrestored` (no error, the old buffer is no buffer);
- the one endless shader of the engine tests (64 x 64, a deadline of 1.5 s): the render that waits for its frame
  kills the GPU process, the context is lost and restored on a new process, and the page draws again.

The probe answers come from one run per case (`__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
uv run --project tools swbtools probe --json --webgl llvmpipe tools/probes/webgl-design.json --case NAME`); the
`drawing-buffer-*` and `context-loss` answers are those of M23 step 3. Without a GPU process, `crates/web/src/webgl/tests_present.rs`
(what makes a present, the premultiplied frame, the reports of the GPU process, which losses are restored) and
`crates/web/tests/webgl.rs` (a loss and its restore through scripts, a canceled restore, reports between tasks,
`drawImage` of a WebGL canvas) use a `Recorder`.

### The voxel game against Chromium on llvmpipe (M23 step 5a4b)

`crates/automation/tests/voxel_game.rs` (`required-features = ["webgl"]`; `just test-webgl` runs it) loads the voxel
game (target 16) with real WebGL and compares it with Chromium 148 on the same driver: the 11 cases of
`tools/probes/voxel-game.json` against `crates/engine/tests/data/voxel-game-llvmpipe.json`, and (a second test, M23
step 8a) the 7 cases of `tools/probes/voxel-lock.json` against `voxel-lock-llvmpipe.json` with the same rules (no
departure). Each case page is the game's HTML with `tools/probes/voxel-init.js` (the init script contract of "Probe
the voxel game (M23 step 1)"), served from memory, in virtual time, headless, with one GPU process on llvmpipe for all pages of the test
(`GpuHost::for_tests`). The steps go through `swb_automation::run_steps_within` (the test lives in `swb-automation`
for the step runner, as `rts_game.rs`); the probe tool's `shot` steps are left out, and a frame of 17 ms follows each
input step. Up to 4 cases run at once (`SWB_VOXEL_WORKERS`); `SWB_VOXEL_CASES=a,b` runs some, `SWB_VOXEL_REPORT=1`
prints the measure of each view and row and does not fail.

What it compares: every snapshot's `state` (the HUD, the veil and its menus, the player, the clock, the hotbar and
counts, the chunks, the vertex and mesh counts, the aim and the mining) and `calls` (the WebGL calls since the last
snapshot per method, per draw and in bytes) exactly; the other `js` rows exactly (the init script's contract, the
calls of a mined and a placed block, the saved world); `boxes` rows within 1 px (a `null` rect: no box); `pixels`
rows (the page's screenshot over the WebGL canvas) with no value more than 8 away; and the `grid` of the WebGL canvas
`world` and of the HUD canvas `fx` in every snapshot of level 2 (the ten views and the two title frames) with the
tolerance of step 1b (mean at most 0.5 and at most 1 % of the values more than 16 away; `water` and `under-water`
at most 3 and 7 %). The block means and the hashes are reported.

Result (M23 step 5a4b): all 11 cases equal Chromium's answers. The ten views and the title frames of the WebGL
canvas are bit for bit Chromium's (the same FNV-1a hash, grid and block means); the HUD canvas `fx` (Canvas 2D, the
hand) differs at most at one grid point by up to 75 (0.11 % of the values, mean 0.061) and in its hash; the
screenshot points differ by at most 6 (the title) and 3 (the pause menu's `backdrop-filter`). Every game state and
WebGL call count of the 67 snapshots equals Chromium's, and the page logs no console error. The test takes about 45 s
(debug build, 4 cases at once). The init script reads the WebGL canvas with `readPixels`, which step 5a4b added for
this test.

### WebGL on macOS (ADR 0179)

On macOS the GPU process draws with the system's OpenGL 4.1 (ADR 0179), and every WebGL test runs on Apple's software
renderer, as the tests of Linux run on llvmpipe. `just check-webgl` and its recipes do not run there (they look for EGL
and Mesa and use the Python tools). The check of a WebGL change on macOS:

```sh
just check-macos webgl        # tools/macos/check.sh webgl: gl-ffi glsl gpu gpu-ipc swb web engine automation
```

`tools/macos/check.sh` builds everything with the WebGL features (`swb/webgl`, `swb-automation/webgl`; for clippy
and the tests also `swb-gl-ffi/driver-tests` and `gpu-test-commands`; `WEBGL=0` turns them off; the tests of
`swb-automation` other than the voxel game are built without WebGL, as in `just check`, because the probe case
`webgl-detection` of `osm_gaps.rs` has the answer of a default build), builds the binary
first (the tests start it as their GPU process, and a GPU process of other sources is refused by its build id), and
sets `SWB_WEBGL_RENDERER=software`. By hand, one crate at a time:

```sh
cargo build -p swb --features webgl --target aarch64-apple-darwin
SWB_WEBGL_RENDERER=software cargo test -p swb-gl-ffi --features driver-tests --target aarch64-apple-darwin
cargo test -p swb-gpu -p swb-gpu-ipc --all-features --target aarch64-apple-darwin
cargo test -p swb --features webgl --target aarch64-apple-darwin --test gpu_process --test gpu_process_hostile \
    --test gpu_process_shaders --test gpu_process_shader_effects --test gpu_process_state \
    --test gpu_process_framebuffers --test gpu_process_flag \
    --test gpu_process_uniform_blocks --test gpu_process_webgl1 \
    --test gpu_process_compressed --test gpu_process_pixel_buffers --test gpu_process_transform_feedback
cargo test -p swb-web --features webgl --target aarch64-apple-darwin
cargo test -p swb-engine --features webgl --target aarch64-apple-darwin --test webgl
cargo test -p swb-automation --features webgl --target aarch64-apple-darwin --test voxel_game
```

- **The renderer.** `GpuHost::for_tests` gives its GPU process `SWB_WEBGL_RENDERER=software` and panics unless the
  renderer string names "Apple Software Renderer". The driver tests of `swb-gl-ffi` (`tests/driver.rs`, with the
  macOS cases of `tests/macos/bounds.rs`) do the same; `SWB_WEBGL_RENDERER=accelerated SWB_DRIVER_TESTS_ON_GPU=1`
  runs them on the machine's GPU. `tools/macos/check.sh gl-ffi` does both runs: the accelerated renderer has faults
  that the software one does not have (ADR 0181 section 6).
- **Values of macOS.** The answers of the tests are Chromium's on llvmpipe. Where Apple's software renderer gives
  another value, the test keeps the Linux value and has a macOS value with the reason: `MAC_DEPARTURES` in
  `crates/engine/tests/webgl.rs` (11 values: the bits of the 16-bit renderbuffer formats and `RGB10_A2`, `RGBA8UI`
  above 255, five pixels on an edge in a multisampled buffer, two sRGB values; the rule of `DEPARTURES` holds: a
  departure that equals Chromium fails), and `limits()` in `crates/swb/tests/gpu_process_shaders.rs` (16 texture units
  a stage, so the two recorded programs with 32 samplers are checked by the checker only). That test also compiles 86
  shaders with constant expressions that exist only on macOS (`constant_cases`).
- **The voxel game** (`voxel_game.rs`) compares with Chromium on llvmpipe with the tolerances of Linux; no value was
  changed. Apple's software renderer draws about one frame of the game a second, so on macOS the pages get one hour
  for their long tasks (300 s elsewhere), an `eval` step waits for its promise as long as the test's patience (600 s),
  and the test takes about 10 minutes on a quiet machine (the three longest cases 6 to 8.5 minutes each, side by side).
- **What does not run on macOS.** `just check-webgl`, `just test-webgl`, `just hostile-webgl`, `just probe` and
  `swbtools gui-voxel`: they need EGL and Mesa, Python 3.13 with `uv` and Playwright's Chromium, `/proc` (the memory of
  the child processes) or Xvfb. `just tools khronos-registry` does not write
  `crates/gl-ffi/tests/data/macos-commands.txt` (hand-written from the SDK headers). No test was removed or
  weakened for macOS; the Linux values are unchanged. `just test-webgl` ran on Linux with the port's changes on
  2026-12-25 (aarch64, llvmpipe of Mesa 25.2.8). There two cases of `engine/tests/webgl.rs` (`blit-pixels` and
  `texture-pixels`) differ by one level from the recorded answers, in the original's code too.

Results, 2026-12-24, macOS 26.4, Apple M1 Max, debug build, software renderer:

| Tests | Result |
|---|---|
| `swb-gl-ffi`: unit tests, driver tests | 41 and 27 pass (the driver tests also on the accelerated renderer) |
| `swb-gpu`, `swb-gpu-ipc` (all features) | 8, and 29 + 8 + 5 pass |
| `swb-glsl` | 118 + 3 + 19 + 2 + 2 pass |
| `swb`: the six GPU process test programs | 30 pass; the driver test of the checker: 1,104 cases (465 programs, 639 single shaders), 0 failures |
| `swb-web --features webgl`, the tests with `webgl` in their name | 97 pass |
| `swb-engine --test webgl` | 11 pass (with the 11 macOS values) |
| `swb-automation --test voxel_game` | 2 pass: 11 cases and the 7 cases with the pointer lock, no difference |
| `tools/macos/check.sh gl-ffi gpu gpu-ipc glsl web engine swb automation macos` (media and WebGL, six test programs at once) | gl-ffi 68, gpu 8, gpu-ipc 42, glsl 144, web 714, swb 121, automation 205, macos 2: all pass; engine 1,967 of 1,968: `workers.rs` `synchronous_requests_of_128_workers_do_not_stop_the_page` failed under the load and passed alone 3 of 3 times (roadmap, "Flaky tests") |

**The hostile WebGL cases on macOS.** The runner does not run there, so a scratch runner with the rules of
`hostile.classify` ran the 10 cases of `hostile_cases/webgl.py` (the memory is the resident memory of swb and its child
processes, sampled every 50 ms). Debug build, software renderer: 10 of 10 ok (the slowest: `webgl-resizes-in-a-loop`
16.2 s of 40 and 1,281 MiB of 3,072; `webgl-lost-and-restored-in-a-loop` 12.2 s of 40). Release build, accelerated
renderer: 8 of 10; `webgl-endless-shader` and `webgl-lost-and-restored-in-a-loop` expect the loss of the context at the
deadline, and on the accelerated renderer the system ended the GPU's work after about a second ("Caused GPU Hang
Error"), so the draw returned and the context lived on. Since 2026-12-25 the page loses its context there too (ADR 0179
section 11; the two cases did not run again on that renderer).

**Comparison with Chrome on the same Mac.** The pages of the cases of `tools/probes/webgl-design.json` (and one
page with the 86 constant shaders) ran in Chrome 159 (headless, `--dump-dom`) and in swb on both renderers; the
values of each page were compared as JSON. Of 68 pages, 31 are equal as a
whole on the accelerated renderer; the others differ in what swb limits or does not have by design (the limits,
the extension lists, `WEBGL_lose_context`), in the texts of info logs and in rounding. For the 13 pages whose
answers from Chromium on llvmpipe are recorded (`crates/engine/tests/data/webgl-llvmpipe.json`: the drawing buffer
sizes, `present-*`, `read-pixels`, `texture-pixels`, `blit-pixels`, `image-sources`, `context-loss`), 2,228 values
were compared three ways: 2,184 are the same in swb, in Chrome on this Mac and in Chromium on Linux; 12 are the
same in swb and Chrome on this Mac only (the driver's values); 2 in swb and on Linux only; 30 differ in swb only: 19
of `context-loss` (swb has no `WEBGL_lose_context`), 4 of `drawing-buffer-5000x5000` (swb's memory rule), 1 of
`read-pixels` (`readBuffer(NONE)`, a known difference of the original) and 6 values that differ by rounding in the
driver (1 to 8 of 255). Software and accelerated renderer in swb: 63 of 70 pages equal. The scripts of this
comparison were scratch files; the probe tool is the tracked way, once it runs on macOS.

**Speed.** A page that draws 500 rotating triangles with a depth test into a canvas of 2560 x 1600 (1280 x 800
at scale 2, antialias on), release build, accelerated renderer (Apple M1 Max):

| Mode | Frames a second | CPU time |
|---|---|---|
| headless, real time | 60 (also with 20,000 and 200,000 triangles) | browser about 1 % of a core, GPU process 20 % |
| the window (`open -g`, 2560 x 1800) | 58 to 60 | browser 2.2 cores, GPU process 19 % |
| headless, software renderer | 12 | GPU process 1 core |

60 frames a second is the frame clock: the GPU is not the limit. 28 % of the GPU process's main thread is the
read-back of the frame into shared memory (`glReadPixels`, 16 MB a frame; a canvas of 640 x 400 takes 5 % of a core
in all), the rest waits. In the window the cost is the browser's CPU compositor, which draws the canvas bitmap into
the frame of the window: 2.2 cores. The bounds check of the draws does not show in the samples (2 of 3,487 on the
voxel game).

### Uniform blocks, GLSL ES 1.00 and WebGL 1 (ADR 0180)

**The probe cases** are in `tools/probes/webgl-shaders.json`, in the form of `webgl-design.json`. Chrome's answers were
taken on macOS (Chrome 159, headless, `--dump-dom` of the page of each case), because the probe tool does not run
there; on Linux `just probe tools/probes/webgl-shaders.json` runs them. The cases of step 1 (uniform blocks):
`uniform-block-compile` and `uniform-block-lines` (212 compiles: the status and the log), `uniform-block-link` and
`uniform-block-link-order` (117 links: the status, the log and the whole reflection), `uniform-block-limits`,
`uniform-buffer-calls` (75 steps of `bindBufferBase`, `bindBufferRange`, `getIndexedParameter` and the buffer
calls), `uniform-block-program-calls` (75 steps of the block queries and `uniformBlockBinding`) and
`uniform-block-draws` (45 draws with and without the bytes of a block, with the pixel). The cases of step 2 (GLSL ES
1.00), each in a WebGL 1 context, in a WebGL 1 context with the four shader extensions enabled and in a WebGL 2
context: `essl1-compile-1` to `-4`, `essl1-compile-order`, `essl1-compile-order2`, `essl1-extra-compile`,
`essl1-extra-compile2`, `essl1-uniform-index` (71 shaders that index a uniform, a part of one or another value with
an attribute, a varying, a loop index or a constant, in both stages) and `essl1-color-index` (28 fragment shaders
that index `gl_FragColor`, `gl_FragData`, their parts and the outputs of GLSL ES 3.00) (1,077 compiles: the status
and the log), `essl1-link-1`, `essl1-link-2` and `essl1-extra-link` (129 links: the statuses, the
logs, the active attributes with their locations, the active uniforms), `essl1-frag-outputs` (14 draws into two color
buffers: which buffer gets the color of `gl_FragColor` and of `gl_FragData`, and which draw is an error) and
`essl1-canvas-outputs` (14 draws to the canvas with shaders that write a color or none). The cases of step 3 (WebGL
1): `webgl1-context` (the three context ids on one canvas and on new ones, the interface with its members and
constants), `webgl1-parameters` (146 answers of `getParameter`, with and without the extensions), `webgl1-enums`
(218 calls: each value of each enumeration of the two versions, with the error), `webgl1-teximage` (40 `texImage2D`
calls with formats, internal formats and types), `webgl1-textures` (64 calls: sides that are no powers of two,
levels, `texSubImage2D`, `copyTexImage2D`, `generateMipmap`), `webgl1-framebuffers` (157 steps: the three depth and
stencil points, the statuses and their order), `webgl1-npot` (24 steps and draws: which textures sample as opaque
black), `webgl1-extensions` (220 steps of the 11 extensions: before and after `getExtension`, the members, the
constants, the shader directives), `webgl1-draws` (529 steps: indices of each type with and without the largest
value, arrays that are too small, instances, shaders of the wrong version, uploads from views and from a canvas)
and `webgl1-late-extensions` (35 shaders with an `#extension` directive after the first token, in both versions).

**The tests.**

| Test | What |
|---|---|
| `crates/glsl/tests/blocks.rs` with `tests/data/chrome159-uniform-blocks.json` | Every recorded compile has Chrome's status and first error line (`SAME_VERDICT`: the 24 cases where both reject with other words); every recorded link has Chrome's status and log, and a linked program Chrome's reflection (blocks, data sizes, uniforms with offsets and strides, the indices). The limits are Chrome's of the recording |
| `crates/glsl/src/link/std140.rs`, `link/facts.rs`, `emit/blocks.rs` (unit tests) | The layout rules; the facts of a struct type (layout, cells of the uniform grid, samplers) for a struct of structs, for a table with a cycle and for sizes that saturate; the emitted block text in both dialects, and that it links again with the same layout |
| `crates/glsl/tests/khronos.rs` | The recorded Khronos shaders: 769 of 769 compile statuses and 434 of 434 link statuses (the uniform block cases were departures before) |
| `crates/glsl/tests/essl1.rs` with `tests/data/chrome159-essl1.json` | GLSL ES 1.00: every recorded compile has Chrome's status and Chrome's log up to its first error, in the three contexts (`SAME_VERDICT`: 7 cases where both reject with other words; `REJECTED`: 1 case that swb rejects on purpose). Every recorded link has Chrome's status and log, and a linked program Chrome's active attributes with their locations and its active uniforms, in both dialects of the emitted text (`ES300_LINKS`: the 6 links that fail where the driver takes GLSL ES 3.00). `emitted_text_compiles_again`: the GLSL ES 3.00 text of every recorded shader that compiles is a shader that the checker accepts (it has the rules of GLSL ES 3.00 on constant indices of fragment outputs and of sampler arrays), but for 2 shaders without such a text (`NO_ES300_TEXT`) and 3 with a form that a GLSL ES 3.00 compiler need not take (`OPTIONAL_IN_ES300`) |
| `crates/glsl/src/emit/essl1.rs` (unit tests) | The emitted text of GLSL ES 1.00 shaders in both dialects: attributes and varyings, the names of the texture functions, `gl_FragData` and `gl_FragDepthEXT`, a color for every draw buffer, a fragment color at a variable index (`gl_FragData[i]` and `gl_FragColor[i]` through the global `_ov` for GLSL ES 3.00, with a `return` in `main`, with `discard`, with the index in another function; a shader with constant indices keeps its text), late global initializers, attributes without a location, the helper for sampler arrays; the GLSL ES 3.00 text compiles again |
| `crates/glsl/tests/hostile.rs` (`essl1_*`) | Every prefix of a GLSL ES 1.00 shader and the shader without each of its bytes give a verdict in three sets of limits, and what compiles is emitted; 120 nested loops, an index expression of 100,000 names, 20,000 texture calls with a loop index, 4,000 late initializers, the token length of WebGL 1 |
| `crates/glsl/tests/hostile.rs` (`nested_structs_at_link`, `many_declarations_in_both_stages_at_link`) | The link of a struct of structs, 4 levels of 200 members (1.6e9 values from 7 KB of source): in a block of one stage and of both, with a member that differs in type or precision, as a default uniform (used, unused, with another type or precision, with samplers), each with its verdict, in less than 60 s together (0.02 s measured; the walk over the values would take hours); 16,000 blocks and 20,000 uniforms and varyings in both stages (0.5 s measured) |
| `crates/gl-ffi/tests/driver.rs` (`uniform_blocks_read_the_buffers_of_their_binding_points`), `tests/macos/uniform_blocks.rs` | The driver calls; on macOS the check of every draw: no buffer, too few bytes, ranges at and after the end of a buffer, a program whose link failed, the generic binding after a draw |
| `crates/gpu-ipc/tests/codec.rs`, `tests/codec_hostile.rs` | The two records and the target `Uniform` in the round trip; hostile records |
| `crates/swb/tests/gpu_process_uniform_blocks.rs` | The real GPU process: blocks read their buffers (whole, a range, after `bufferSubData`, another binding point); a channel that draws without the bytes of a block (no buffer, a small one, a deleted one, a smaller one after the bind, ranges outside) keeps its context, and on macOS the pixel shows that the draw was not done or read zeros; bad records end the context and not the process |
| `crates/swb/tests/gpu_process_shaders.rs` | The driver compiles and links the emitted text of every uniform block case that the checker accepts (112 cases more), and of every GLSL ES 1.00 case, with the limits of a WebGL 1 context with the four extensions and with those of a WebGL 2 context (about 800 cases more) |
| `crates/web/src/webgl/tests_uniform_buffers.rs` | The rules of the context against a recorder, with Chrome's answers of the three call cases: the bindings, the buffer types, the queries, `uniformBlockBinding`, the draw rule, the records |
| `crates/web/tests/webgl1.rs` with `tests/webgl/chrome159-webgl1.json` | WebGL 1: the pages of the ten `webgl1-*` cases run in a script runtime against a recorder, and every answer is Chrome's but for the departures that the test names with their reasons (the limits, the class strings of the extension objects, the logs after their first error, `texSubImage2D` from a canvas, the state after a refused `vertexAttribPointer`). Three tests read the records: `PrimitiveRestart { on: false }` is the first record of a WebGL 1 context and a WebGL 2 context has none; a texture that WebGL 1 does not sample leaves its unit for the draw and comes back; the three depth and stencil points reach the driver as its two |
| `crates/web/src/webgl/webgl1.rs`, `webgl1_textures.rs`, `array_bounds.rs` (unit tests) | The tables of WebGL 1: the names of `getParameter` are sorted, a value of WebGL 2 is no value, an extension adds its values; the formats of `texImage2D` with and without the extensions; sides that are no powers of two; an enabled array that the program reads must hold the last vertex or the last instance |
| `crates/swb/tests/gpu_process_webgl1.rs` | The real GPU process: without primitive restart the largest index of a type is a vertex (bytes and shorts; on macOS a buffer that is one vertex short stops the draw); a unit without a texture samples opaque black, which the texture rule of WebGL 1 relies on; a renderbuffer is attached before its storage |
| `crates/gl-ffi/src/mac/bounds.rs` (unit tests), `crates/gpu-ipc/tests/codec.rs` | macOS: the index maxima of the two modes (with and without primitive restart) are kept apart; the record `PrimitiveRestart` in the round trip |
| `crates/glsl/src/pp/tests.rs`, `crates/webidl` (unit tests) | A late `#extension` directive that disables is an error in a WebGL 1 shader, for a known name, for `all` and for an unknown name; `[LegacyNoInterfaceObject]` gives an interface without a name on the global object; an overloaded operation with one argument count |

**The hostile cases.** `hostile_cases/webgl1.py` has the case `webgl1-hostile-draws` (the table of "WebGL builds of
the set"). `webgl-draw-of-2-31-vertices` got the answer of macOS for its `drawArrays` call. With the scratch runner
of "WebGL on macOS" the 11 WebGL cases are ok on the software renderer (debug build), and the new case also on the
accelerated renderer. The Python tools of the set were not linted or tested here (no `uv`, Python 3.9): run `just
tools-check` and `just hostile-webgl webgl1-hostile-draws` on Linux.

**The Khronos conformance pages** (<https://registry.khronos.org/webgl/sdk/tests/>) were opened as web pages in
Chrome and in swb, one at a time, and the `PASS` and `FAIL` lines of each page were counted; a page passes when it says
`TEST COMPLETE` and has no `FAIL` line. The suite is not in the repository and was not downloaded; the runner was a
scratch script. The counts are in ADR 0180, "Measurements". Before the WebGL 1 interface existed (step 3 of the ADR),
swb needed the name `WebGLRenderingContext` for the pages' utility script; the runs of steps 1 and 2 gave it with
`--init-script` (the constants of `WebGL2RenderingContext` on an empty function). The runs of step 3 need no such
script. Two things to know for a new run:

- Many pages write `TEST COMPLETE` when their script was read and do their checks after it, in timers and animation
  frames. Count a page only when it is settled (`--virtual-time --settle-ms 20000`), not at the first `TEST COMPLETE`:
  a run that polled for the line gave counts that were too good.
- swb has no synchronous `XMLHttpRequest`. 13 pages of the directories of ADR 0180 read a shader or a script with one
  and fail for that alone. The second column of swb in the ADR is a run with an init script that answered such a
  request from the storage of the page after a first load had fetched the files (measurement only, not in the
  repository).

### WebGL against Chrome on macOS (ADR 0181)

The WebGL cases of ADR 0181 (texture sources, extensions, pixel buffers, transform feedback) have no answers of
Chromium on llvmpipe: the probe tool does not run on macOS, and nobody has run it on Linux for them. Their answers are
those of Chrome 159 on the port's Mac, in `crates/engine/tests/data/webgl-chrome-mac.json` (the same shape as
`webgl-llvmpipe.json`; `source` says how they were recorded). `crates/engine/tests/webgl_chrome_mac.rs` runs the cases
in swb with a GPU process and compares, with a list of departures (`DEPARTURES`, the rule of `webgl.rs`: a departure
that equals Chrome fails). The pages are served from `http://main.test/` by the media test site
(`common/media_site.rs`, which fetches `data:` URLs for these cases), because a video of a `file:` page is
cross-origin. Run it with the other WebGL tests:

```sh
cargo test -p swb-engine --features webgl,media --target aarch64-apple-darwin --test webgl_chrome_mac
```

- **The cases read back what they upload or draw**, so their answers do not depend on the renderer. The cases
  of the extensions (`extension-list`, `ext-float`, `ext-misc`, `ext-compressed`, `ext-compressed-2`) run on macOS
  only, because the extensions follow the driver; both Apple renderers give the same answers. For each extension
  that Chrome has and swb does not, the test makes the departures of `extension-list` from one table
  (`NOT_IN_SWB`, with the reason). The cases of the pixel buffers (`pbo`, `pbo-2`, `read-formats`) run on macOS only too:
  they use S3TC and the float formats. The cases of transform feedback (`tf`, `tf-2`, `tf-3`) run on macOS only: they
  read the limits of the driver. So does the case of the drawing buffer's storage (`storage`: `drawingBufferStorage`,
  `drawingBufferFormat`, the two color space attributes; ADR 0181 section 5), which uses a float color buffer.
  Two cases cover the points where ADR 0181 meets ADR 0180: `tf-uniform-buffers` (macOS only: a capture that reads
  a uniform block, a buffer at binding points of both kinds, the indexed binding calls with both targets) and
  `webgl1-newer` (a WebGL 1 context: no member, name or target of transform feedback and of the pixel buffers,
  `drawingBufferStorage` with the formats of WebGL 1, an `ImageBitmap` and an `OffscreenCanvas` as sources).
- **Video frames** are compared with a tolerance of 4 of 255 for each channel (the decoder's conversion to RGB), at
  points that lie inside the color fields of the first frame of `fixtures/media/webm-vp8-vorbis.webm`.
- **Without the feature `media`** the video case does not run; one test checks that a video uploads nothing then.
- **Videos with ranges of two origins** (ADR 0181 section 1): the media test site can send the later ranges of a
  file to another URL (`Detour` of `common/media_site.rs`: the first body ends early, the next request gets a 302).
  `webgl_chrome_mac.rs` checks the uploads of such a video, `media_origin.rs` (feature `media` only) the ways of
  Canvas 2D to its pixels. A detour can hold its redirects (`Detour::held`, `release`): the demuxer needs the bytes
  after the cut before it gives the first frame, waits for them for the limit of the pipeline (10 s) and then decodes
  what it has. So these tests read the video while the later range waits at the server (the video is readable with
  the page's own first range), and let the range through after that. Without the hold, the failure of the later range
  and the first decode race, and the video that lost has no frame at all (the tests then failed under load). Each
  of these tests takes 10 s. The byte source's own tests use the local test server (`Route::redirecting_after`).
- **A script read of a video whose download stalls** (`media_script_reads.rs`, feature `media` only): two videos
  without a box, every byte after the first block held at the server (`Detour::held`), a seek into the held part.
  The first read of a video waits for its frame at most once, and all waits share one budget (`ScriptWaits`): the
  test measures the real time of the reads (under 800 ms for the first reads of both, under 500 ms for six more).
  It takes about 20 s (each pipeline waits 10 s for the held bytes before it opens).
- **The driver tests of `swb-gl-ffi` on macOS** use the driver one after the other (`one_test_at_a_time` in
  `tests/driver.rs`): Apple's software renderer hung twice when several test threads drew at once.
- **Recording.** Each case is one page: the case's `html` and a script that evaluates the `js` rows and writes the
  values as JSON into `<pre id=__out>`. Chrome ran it headless (`--headless=new --virtual-time-budget=20000
  --dump-dom`, its own profile folder) from a local HTTP server, and the JSON went into the answers file. The scripts
  for this were scratch files, as those of "Comparison with Chrome on the same Mac" above; `just probe` is the
  tracked way once it runs on macOS.

**The Khronos conformance pages.** The pages of `https://registry.khronos.org/webgl/sdk/tests/conformance2/` ran
as web pages in headless Chrome 159 and in headless swb (accelerated renderer), a few at a time; nothing of the suite
is in the repository. A page passes when its own line says `TEST COMPLETE: n PASS, 0 FAIL`. The counts are in the
devlog entry of ADR 0181 and in the ADR. Two things limit what the counts say: headless Chrome with a virtual time
budget does not finish the pages that wait for a video, and swb ran the pages with a script that gives the name
`WebGLRenderingContext` (the pages' utility script reads it) until the WebGL 1 interface is there.

### WebGL against Chrome on macOS (ADR 0183)

The cases of ADR 0183 are in `tools/probes/webgl-complete.json`, and Chrome 159's answers on the port's Mac in
`crates/engine/tests/data/webgl-complete-chrome-mac.json`. `crates/engine/tests/webgl_complete.rs` (macOS only) runs
them as `webgl_chrome_mac.rs` runs its cases; the two files share the helpers of `tests/common/webgl_cases.rs`
(the page host with a GPU process, the comparison, the departures). Its departures are one table (`DEPARTURES`:
case, row, path, swb's value, reason); a departure that equals Chrome fails.

```sh
cargo test -p swb-engine --features webgl,media --target aarch64-apple-darwin --test webgl_complete
```

- A case has several rows (`js` entries): one page for each, so a case can run in a WebGL 1 and in a WebGL 2
  context.
- The extension list of a context follows the driver: `one_list_of_extensions_in_chromes_order` checks that swb's
  list is Chrome's list without the names that swb does not have (`NOT_IN_WEBGL1`, and `NOT_IN_SWB` of
  `webgl_chrome_mac.rs`), in the same order.
- The case `mip-level-ranges` has two rows with `generateMipmap` and a base level above 0: Apple's driver leaves the
  texture incomplete there, and the layer derives the levels itself (ADR 0181 section 6).
- `crates/swb/tests/gpu_process_levels.rs` (in `just test-webgl`) sends records with `TEXTURE_BASE_LEVEL` and
  `TEXTURE_MAX_LEVEL` outside a texture's storage to a GPU process, as a page process that does not clamp would,
  and reads the result of `generateMipmap` and of a draw.
- The cases `offscreen-webgl-*` (ADR 0183 section 2) are rows of steps: each step is an expression that can be a
  promise, and the row gives `[step, value]` pairs. A step that does not settle in 1.5 s gives `"never"`. Headless
  Chrome with a virtual time budget runs one animation frame for a page, so the steps wait with timers, not with
  `requestAnimationFrame`.
- `crates/web/tests/webgl_offscreen.rs` runs the same subject with a recorder as the GPU process (no driver, both
  systems): it can count the contexts of the sink, so it has the test of a dropped canvas
  (`a_dropped_offscreen_canvas_frees_its_context`). A collection frees the context for the page at once; the sink
  ends it at the end of the next task, so the test runs one script before it counts.
- The case `bitmap-messages` (ADR 0183 section 3) has an `ImageBitmap` in `structuredClone()` and in the messages of
  a window, a `MessagePort` and a worker. The worker of a case comes from a Blob URL: a `file:` page of Chrome cannot
  start one from a file. A bitmap that is not origin-clean is not in the case (it needs a second origin); Chrome's
  answer for it was measured by hand with a `file:` image (`DataCloneError`). `crates/web/tests/structured_clone.rs`
  has the same rules without an engine.
- The cases `offscreen-transfer` and `offscreen-worker-2d` (ADR 0183 section 3) have a canvas that transferred its
  control, in the window and in a worker. Their steps wait for animation frames (`frame()`), and the page asks the
  worker for each step and waits for a tagged reply. Chrome's answers for them, and for `bitmap-messages`, come from
  a run in real time, with the pages from a local HTTP server that holds the load event until the script is done:
  with a virtual time budget, headless Chrome runs one frame and gives the replies of a worker to the wrong steps.
  A step never reads the placeholder one frame after a draw: Chrome brings the frame through its compositor, one
  frame later or more. `crates/engine/tests/canvas_api.rs` and `canvas_taint.rs` have the render of a placeholder
  and its origin-clean flag.
- The hostile cases `offscreen-*` (`tools/swbtools/hostile_cases/offscreen.py`, 7 cases) are canvases in workers
  and in transfers: floods of frames, frames past the limit of those that wait (the case expects the warning of
  `swb_canvas::placeholder`), transfers in loops, and animation frame callbacks without end; and, with a WebGL
  build (`just hostile-webgl`), WebGL in workers: more workers and contexts than the limits
  (`offscreen-worker-webgl-channels`), workers that are terminated while they draw (`-short-lives`), and frames
  of new sizes (`-frame-floods`). On the port's Mac `swbtools hostile` does not run (no `uv`, Python 3.9); the
  pages ran there by hand with the options of the cases, in a debug build, on Apple's software renderer.
- `crates/engine/tests/webgl_workers.rs` (ADR 0183 section 3) has WebGL in workers with a GPU process, on every
  system (`just test-webgl` runs it): the end of a worker, a page and a worker that both wait for the GPU
  process (real and virtual time), the limits, the blame of a hang by a worker. The probe case
  `offscreen-worker-webgl` (`webgl_complete.rs`, macOS) has Chrome's answers; it was measured in real time.
- The probe cases `webgl1-lost-extensions` (the members of the extension objects of WebGL 1 on a lost and on a
  restored context) and `read-format-parameters` (`IMPLEMENTATION_COLOR_READ_FORMAT` and `_TYPE` by the state of
  the read framebuffer, the component type of an attachment; both versions) came from failed checks of Khronos
  pages (`conformance/offscreencanvas/context-lost`, `conformance/extensions/oes-texture-float`).

### Real pages with WebGL on macOS

By hand, with the release application (accelerated renderer, Apple M1 Max), one page at a time; a page counts when
its picture shows the scene and the log has no panic. The pages are not in the repository, and their contents change.

- They show their scene (2026-12-24 and 25): the three.js examples `geometry_cube`, `loader_gltf`,
  `worker_offscreencanvas`, `shaders_ocean`, `postprocessing_unreal_bloom`, `materials_physical_transmission`,
  `gpgpu_water`, `gpgpu_birds`, `animation_keyframes`, `instancing_dynamic`, `geometry_text`,
  `multiple_rendertargets`, `shadowmap_csm`, `marchingcubes`, `materials_car`, `materials_video`, `volume_cloud`,
  `points_waves` and `shaders_sky`; webgl-water, the aquarium and the dynamic cube map of webglsamples.org; Google
  Maps, OpenStreetMap (its vector layer), MapLibre, deck.gl, Cesium Sandcastle, the Babylon.js playground, PixiJS,
  PlayCanvas.
- In part: `loader_texture_dds` and `loader_texture_ktx2` lack the textures in BPTC, ETC and ASTC, which Apple's
  OpenGL does not have.
- In the window at scale 2 (2560 x 1636 pixels), one page alone: cube, keyframes, ocean and bloom 60 or 61 frames a
  second, the aquarium (1024 x 1024) 61. While the tests ran: Google Maps 61, `materials_video` 43, `volume_cloud`
  20. Two windows at once during a backup gave 8 and 10.
- `volume_cloud` needs the window: its script passes the time limit of a script in a headless run.

### Effects in shader expressions (ADR 0185)

Apple's GLSL compiler evaluates some expressions with an effect wrongly; the emitter writes them as statements for the
GLSL 4.10 dialect. The tests:

| Test | What it checks |
|---|---|
| `crates/glsl/src/emit/lower/tests.rs` (unit tests) | The text of each form: `&&`, `||` and `?:` as a value, as a statement and in chains; `.length()`; operands before one with statements (temporaries, stable operands, places with their indices); assignments and compound assignments; `out` and `inout` arguments; declarations by declarator; `return`, `if`, `else if`, `switch`; `while`, `do` and `for` with a condition, a third expression, an initializer, a declaration in the condition and a `continue`; a `?:` without a result (WebGL 1). The GLSL ES 3.00 text of the same shaders has none of it; a shader without such an expression has the old text; the temporaries cannot meet a name of the page; the text grows linearly. Of the recorded shaders few have such an expression |
| `crates/glsl/tests/hostile.rs` (`expressions_with_effects_in_the_emitter`) | Chains of 2,000 and 20,000 terms of nine forms: the text of the long chain is less than 12 times that of the short one. Nests as deep as the parser allows, of operands, branches, indices, arguments and each kind of loop: no panic, and the text is bounded by the source |
| `crates/swb/tests/gpu_process_shader_effects.rs` | The real GPU process: 138 programs of our own, each a shader that writes four small integers as a color. The checker emits the text, the driver compiles it and draws, and the pixel has the values that the specification gives (GLSL ES 3.00 §5.8, §5.9, §6.1.1; left to right where it gives no order). Chrome 159 on macOS gives the same values but for the 11 shaders of `CHROME` (the test names Chrome's values) and 4 with a `?:` without a result, which Chrome cannot link there. With the statements turned off the test failed for 49 of the first 123 shaders (41 on the GPU). On macOS the test runs on Apple's software renderer; the ignored test `expressions_with_effects_on_the_accelerated_renderer` runs the same on the GPU by hand. On Linux nobody ran it: there it prints the shaders whose values differ and checks only that the programs link |

The same shaders are a page for a run by hand in Chrome and in the headless browser (`SWB_WEBGL_RENDERER=software` or
`accelerated`); the page is not in the repository. The Khronos pages that test these expressions
(`conformance/glsl/bugs/sequence-operator-evaluation-order`, `conformance/glsl/misc/shader-with-short-circuiting-operators`,
and `array-in-complex-expression`, `array-length-side-effects`, `loops-with-side-effects`,
`short-circuiting-in-loop-condition`, `tricky-loop-conditions`, `vector-dynamic-indexing` of `conformance2/glsl3`) pass
on both renderers.

### WebGL copies, mipmap levels, blits and framebuffers against Chrome on macOS (ADR 0181 section 6)

The cases are in `tools/probes/webgl-framebuffers.json` (the form of `webgl-design.json`), Chrome's answers in
`crates/engine/tests/data/webgl-framebuffers-chrome-mac.json` (Chrome 159 on the port's Mac, recorded as in the
section above). `crates/engine/tests/webgl_framebuffers_mac.rs` runs them in swb with a GPU process and compares,
with a list of departures (7) by the rule of `webgl.rs`:

```sh
cargo test -p swb-engine --features webgl,media --target aarch64-apple-darwin --test webgl_framebuffers_mac
```

- `copy-formats`, `copy-float-pixels`: `copyTexImage2D` and `copyTexSubImage2D` with the float formats.
- `blit-outside`: the pixels that `blitFramebuffer` writes when the source rectangle leaves the read buffer. The
  answers are equal on both Apple renderers. `NEAREST` has no case whose source point lies exactly between two
  pixels: there the driver chooses (ADR 0181 section 6, known differences).
- `blit-srgb`: blits between sRGB buffers and other buffers. The test allows a difference of 1 for the numbers of
  this case (`TOLERANT`): the values are filtered and converted pixels, and Chrome's GPU rounds in its own way.
- `depth-stencil-points`: the queries of `DEPTH_STENCIL_ATTACHMENT` with one image, two images of one texture and
  two objects.
- `renderbuffer-depth-stencil`: `renderbufferStorageMultisample` with `DEPTH_STENCIL` and with too many samples.
  The case reports a sample count as `enough` or `max`, not as a number: Apple's software renderer gives 4 samples
  where the accelerated one gives 1. Two departures (the format after a call that failed).
- `shader-limits`: each built-in constant of a shader against `getParameter`.
- `tf-deleted-buffer`: a buffer that is deleted while transform feedback objects have it. The case gives a promise
  (it waits for a query result). Five departures: swb begins no capture with such a buffer.
- `deleted-attachments`: images that are deleted while a framebuffer that is not bound has them.

`drawingBufferStorage` with the largest size has no case: Chrome's answer follows the free memory of the machine
(it gave the whole size in one context and `INVALID_OPERATION` in the next one). Unit tests of
`crates/web/src/webgl/drawing_storage.rs` hold swb's rule.

**Driver tests** of what the layer does in place of Apple's driver, on both renderers
(`SWB_DRIVER_TESTS_ON_GPU=1` for the accelerated one): `crates/gl-ffi/tests/macos/levels.rs` (mipmap generation
from a base level above 0, images below the base level) and `tests/macos/blits.rs` (blits that leave the read
buffer, the scissor box, blits between encodings with one and several draw buffers, a blit of many bands, every
kind of attached image). The expected values of `blits.rs` are Chrome's. Each of these tests fails with the
driver's own call. The arithmetic of the blits has unit tests (`src/mac/blit_math.rs`, `src/mac/blits.rs`).
`tests/macos/deletes.rs` draws into images that were deleted while a framebuffer had them, and checks the state of
the page after a delete; `a_framebuffer_draws_into_its_deleted_image` fails on the accelerated renderer without
the layer's clear (`src/mac/deletes.rs`), and passes on the software renderer either way.

### Media: test files, real files and probes (M14)

**Test media** (`fixtures/media/`, committed, about 5.0 MB, 78 files; the
three live streams, `live-mp3.mp3` and `live-aac.aac` of M16 step 1b and
`live-webm-vp8-vorbis.webm`, are in "Live streams in Chromium" below).
`tools/media/generate.py` makes them with the static `ffmpeg` CLI of the
development machine (`python3 tools/media/generate.py [--out DIR]
[NAME...]`; the exact command of each file is printed; the files are made
bit-exact without metadata tags, so a second run with the same `ffmpeg`
build on the same machine gives the same bytes; the encoders' own
identification strings, such as x264's settings, stay in the files, and
x264's settings include its thread count, which follows the CPU count). Builds and tests never run
it. Content: `testsrc2` (320 x 240, 25 fps, 2 s; the time and the frame number
in the top left corner, moving color bars) and a stereo pair of sines (440 Hz
left, 660 Hz right). Files: MP4 (H.264 High with B-frames + AAC-LC; Baseline;
index at the end; video only), M4A, WebM (VP8 + Vorbis, VP9 + Opus, video
only), Ogg (Vorbis, Opus, FLAC), MP3, FLAC, WAV (PCM s16), ADTS AAC; sizes
321 x 241 (VP8, VP9); color: BT.709 and BT.601 tagged, untagged with BT.709
content (at 320 x 240, 640 x 480, 720 x 576, 1280 x 720, and since M14
feature 7a 15 frames each at 960 x 540, 1024 x 576, 1280 x 480, 1280 x 544,
1280 x 600, 1024 x 640, 1280 x 704, 1280 x 718, 720 x 720, 960 x 720 and
1920 x 1080), full range; sample aspect ratios 2:1 and 1:2
(`mp4-h264-sar-2x1.mp4`, `-1x2`, feature 7a); widths that are not a
multiple of 16 (fix round 2 of feature 7a, 0.4 s each): VP8 at 321 x 240
and 320 x 241, H.264 at 854 x 480 and 322 x 242 (smooth color gradients of
the `gradients` source with a fixed seed: `testsrc2` is flat at the right
edge) and at 322 x 242 in 4:4:4, 4:2:2 and 10-bit 4:2:0; a
start time of 1.5 s (WebM, MP4); 10 s files with a key frame every second
(MP4, MP3); two posters (`poster-320x240.png`, `poster-200x100.png`, flat
#336699, which decodes to 49,100,151); hostile files derived by byte changes
(truncated, no index, corrupt middle, 4096 random bytes `garbage.mp4`);
files over the limits of ADR 0047 section 11 (M14 feature 3: one black VP9
frame of 16400 x 16 and one of 8192 x 4416, 1 and 3 KB; `mka-pcm-17-streams.mka`,
17 PCM streams of 20 ms); tracks far apart in the file (M14 feature 5:
`mp4-h264-aac-late-audio.mp4`, 2 s of video from 0 s and 2 s of AAC from
3 s, every video packet before the first audio packet; with a small packet
bound, `PipelineOptions::packet_bytes`, the pipeline stalls on its owner at
the start and at the end of the video); the timeline rows (M14 feature 6a:
`mp4-h264-aac-fragmented.mp4`, `mp4-h264-aac-bframes-no-edit-list.mp4`,
`mp4-opus.mp4`); late failures (M14 feature 6b:
`mp4-h264-high-aac-damaged-30.mp4`, `-60`, `-80`, `-90`, 600 bytes of a
fixed generator at that percentage of `mp4-h264-high-aac.mp4`, made by
`damage()`); since M14 feature 10a a gray VP9 video at the frame size
limit (`webm-vp9-8192x4352.webm`, 1 s at 10 fps, 5.7 KB), three files with
100 streams (`mp4-h264-aac-100-streams.mp4`: one H.264 video and 99 AAC
streams; `webm-vp8-opus-100-streams.webm`: one VP8 video and 99 Opus
streams; `ogg-opus-100-streams.ogg`: 100 Opus streams; 0.4 s each, 470 KB
together) and two VP8 files whose frame size changes in the stream
(`webm-vp8-16x16-to-8192x4352.webm`, gray, 0.2 s at 16 x 16 then 1 s at
8192 x 4352, 86 KB; `webm-vp8-640x360-to-1280x720.webm`, 0.4 s at each
size, 75 KB; the generator makes the parts and joins them with the concat
demuxer and stream copy, so the container declares the first size).

**Real files** (local only, never committed): `fixtures/js/media/`
(git-ignored with `fixtures/js/`): `mux-highest.mp4` (Mux's `highest.mp4`
of videojs.org: H.264 High level 5.2, 3840 x 2160, about 24 fps, BT.709,
36 Mbit/s, 36 s, 161.6 MB, AAC 48 kHz stereo), `mux-audio.m4a` (AAC-LC 48
kHz, 36 s, 0.87 MB), `wikimedia-web-browser-demo.webm` (the Wikipedia target's
first source: VP8 2558 x 1626, 25 fps, BT.709 tags, 23.2 s, 4.4 MB, no audio;
CC BY-SA 4.0, author DecafPotato, Wikimedia Commons "File:Web browser
demo.webm"), and the `.headers` of the three downloads.

**Media in fixtures** (M14 feature 4). `swbtools capture` cannot record a
media file: the page's requests for it are `Range` requests with partial
answers. `just tools media-fixture FIXTURE URL FILE` stores the whole file as
one response (status 200) to `GET URL`. swb's replay answers `Range`
requests from that body (206 with `Content-Range` and `Accept-Ranges:
bytes`, 416 outside the file) and reads a body file over 8 MiB from the
fixture at an offset, never whole. Replay answers `Range` for every GET entry
with status 200, not only media.

**Probe files** (`tools/probes/media-*.json`; Chromium 148 ran each three
times with equal output): `media-can-play-type`, `media-states`,
`media-playback`, `media-playback-2` (M14 feature 6b: the cases that no
row of `media-playback` decided), `media-api-edges` (6b), `media-autoplay`,
`media-fetch`, `media-frames` (68 cases since M14 feature 7a: 14 untagged
sizes, natural sizes, dense rows, the last columns of 854 x 480 and
322 x 242), `media-poster` (24 cases),
`media-controls`, `media-hostile` (M14 feature 10a: the frame size
limits, a frame size that changes in the stream, 100 streams, an endless
body, endless skipped bytes, a stalled open, a stalled video in a frame and
its `load` event, `Content-Range` lies; 18 cases, helpers in
`tools/probes/media-hostile.js` and `media-hostile-frame.html`; equal
except the request counts of `hostile-endless-skip` and
`hostile-range-lie-total`; its cases `hostile-limit-local-*` need local
files in `out/media-local/`, made by `ffmpeg -f lavfi -i
color=c=black:size=WxH:rate=25:duration=0.04 -frames:v 1 -c:v libvpx-vp9
-b:v 0 -crf 36 -pix_fmt yuv420p -an webm-vp9-WxH.webm` for 16384x16,
8192x8192 and 16384x8192, and `hostile-range-lie-*` need
`fixtures/js/media/mux-1080p30-20s.mp4`), `media-exit` (M14 feature 10c)
and (local files) `media-real-files` and `media-exit-real`. They
use `javascript: true` and these probe features, added in M14 step 1:

- `http: true` (case): the page loads over HTTP from the case server even
  without `resources`, and the `files` are served by it as media files:
  `Range` requests get 206 with `Content-Range` (`bytes=A-B`, `A-`, `-N`;
  416 when unsatisfiable), `Accept-Ranges: bytes`. `ranges: false` makes the
  server ignore `Range` (200, no `Accept-Ranges`); `ranges: "ignore"` (M14
  feature 6a) makes it ignore `Range` but claim `Accept-Ranges: bytes` with
  `Content-Length`. `__log` entries of these
  files also have `status`, `sent` (body bytes written; absent while the
  request runs) and `content_range`. A case file above 8 MiB is linked into
  the case folder, not copied.
- `serve` (case, with `http: true`; M14 feature 10a): a hostile way to
  serve the case's media files (`.mp4`, `.webm`, `.ogg`, `.m4a`, `.mp3`,
  `.opus`; other files as usual): `stall` (no answer; the connection is
  held for 60 s), `endless` (200 without a length, the file, then the
  connection is held), `endless-skip` (the file, then 64 KiB MP4 `free`
  boxes until the client closes), `lie-range` (from the second answer on, a
  `Content-Range` that starts one byte after the requested start),
  `lie-total` (from the second answer on, a total that grows by one at each
  answer). A video that stalls delays the page's `load` event, which the
  tool waits for: such a case makes the element in its first query.
- step `{"shot": "name"}` (Chromium only; `--with-swb` leaves it out):
  saves a PNG of the viewport (scale 1, animations on) as
  `SHOTS/CASE-name.png`; `--shots-dir DIR` (default `out/probe-shots/`).
- `--chromium-arg=FLAG` (repeatable): flags for Chromium's launch, for
  example `--autoplay-policy=no-user-gesture-required`.
- A `js` query that does not finish in 90 s is an error row, not a hang;
  a case's `js_timeout_s` (M16 step 1b) changes the 90 s.
- `live` (case, with `http: true`; M16 step 1b): plain audio files that the
  server serves as live streams (`HTTP/1.0 200` without a length, a burst,
  then the bit rate; "Live streams in Chromium" below). With `--with-swb`
  a live case runs on swb in real time with the case's `js_timeout_s` as
  swb's `--timeout`, and swb's value is compared with Chromium's run of the
  case by `live_compare` (events, times, states; "Live streams in swb"
  below), not as text.

A `js` query waits for media events with a promise. The queries run
through Playwright's `evaluate`, which carries **user activation**
(`navigator.userActivation.hasBeenActive` is true after the first query and
after the font wait that precedes the steps), so a `play()` in a query
resolves; to see the autoplay rules the case runs its script at load, before
any query (`media-autoplay.json`). Times that depend on the speed of the
machine (`currentTime` while playing) are rounded to 0.25 s.

`swbtools media-cpu FILE... [--window WxH] [--seconds N] [--out FILE]`
measures Chromium's CPU time (by process type, share of one core, CDP
`SystemInfo.getProcessInfo`), resident memory (`VmRSS` of the processes),
media time against wall time and the frames decoded and dropped
(`getVideoPlaybackQuality()`) while the file plays muted in a window, while
it is paused and after it ended. Report: docs/media-diagnosis.md.

The default controls' data (M14 feature 9): `uv run --project tools
swbtools probe --json tools/probes/media-controls-input.json --case
NAME...` with the 29 case names that the data file lists, three runs,
equal (they differ only in a `ct` within 0.04 s; the five
`in-slider-muted-*` cases were recorded with two equal runs); merge the output into
`crates/engine/tests/data/media-controls-input.json` with the same indent
of 2. The probe file has 31 cases: `in-nodur` needs the local file
`out/media-local/nodur.webm` (made by `ffmpeg ... -f webm -`, a stream
without a duration), and `in-click-fullscreen-and-menu` changes the page in
Chromium; neither is in the data. The pictures: `uv run --project tools
swbtools probe --shots-dir crates/engine/tests/data/media-controls
tools/probes/media-controls-states.json` (the files are `CASE-p.png`; run
it three times and compare: only `st-paused-initial` (the loading arc) and
the end of the played part of the playing states differ); after new
pictures, print the new caps with `SWB_PRINT_CAPS=1` and check each change.
Other probe files of the feature: `media-controls-fade.json` (the fade,
with `performance.now()` stamps in `eval` steps), `media-controls-hit.json`
(the hover areas of the video buttons as screenshots to compare with a
script; the `hit-audio-*` cases log `muted`, `paused` and `currentTime`
after clicks on the audio buttons, and take hover screenshots),
`media-controls-sizes.json` (time labels at 250, 280 and 380 px; a 1 h
2 min file at `out/media-local/hour.mp4`, made with `ffmpeg -f lavfi -i
testsrc2=s=320x240:r=1 -t 3725 -c:v libx264 -g 30`). The fixture
`fixtures/media/mp4-h264-aac-flat-long.mp4` (a flat #336699 picture, 10 s
with AAC) is made by `tools/media/generate.py`.

**M14 exit test** (feature 10c). `crates/engine/tests/media_exit.rs` has one
module per works item of M14; each starts with the map (the tests and probe
files that already check the item) and holds the tests for what the map
found missing. Run it with `cargo test -p swb-engine --features media
--test media_exit` (also part of `just test-media`); the module of item 7
runs in the build without the feature (`just test`). Its probe files are
`tools/probes/media-exit.json` (every format of the build played from the
default controls, in `<video>` or `<audio>`, with the events and 11 sampled
states; the audio panel and the hit areas of the audio timeline) and
`media-exit-real.json` (the Wikipedia video markup, `highest.mp4`,
`audio.m4a`; local files), with their data in
`crates/engine/tests/data/media-exit.json` and `media-exit-real.json`
(`uv run --project tools swbtools probe --json tools/probes/FILE`, three
runs, equal). The sampled times are floors to 0.5 s, so that the runs of
Chromium agree (a time error below 0.5 s can pass). A departure from
Chromium (`DEPARTURES`) names its backlog item and hides only its own
difference. The tests of the real files (`item8_real_files`) print
`skipped: ...` and pass when `fixtures/js/media/*`, `fixtures/js/videojs`
or `fixtures/pages/wikipedia-web-browser` is missing.
`tools/tests/test_media_gui.py` checks that `BUDGETS` has an entry for
each budget of the works items 4 and 5 and of `docs/media-diagnosis.md`
section 6, within the diagnosis' number.

### Media Source Extensions, workers, text tracks, fullscreen (M15 step 1b)

The diagnosis of the APIs behind the videojs.org player. It changes no
engine behaviour: test streams, probe files and two small tool changes. The
results are in `docs/player-diagnosis.md`, section "APIs (step 1b)".

**Test streams** (`fixtures/media/mse/`, committed, 660 KB, 41 files).
`python3 tools/media/generate.py [--out DIR] [--ffmpeg PATH] mse/NAME...`
makes them (all of them without names) with `tools/media/mse_streams.py`: one
run of the `ffmpeg` CLI per source (a fragmented MP4: `-movflags
+frag_keyframe+empty_moov+default_base_moof`, bit-exact, a key frame at every
whole second) and then Python cuts the file into an init segment (`ftyp` +
`moov`) and media segments (`moof` + `mdat`, no `styp`, as Mux's segments),
and makes the variants by byte changes. Content as in the M14 files:
`testsrc2` at 25 fps (time and frame number in the picture) and the stereo
sines (440 Hz left, 660 Hz right; AAC-LC 48 kHz). Video is H.264 High with
B-frames (`avc1.64001e`), time scale 90000; the first frame is at 0.08 s
(the display delay of two frames, no edit list in a fragmented file), as in
Mux's streams (0.043 s). A second run on the same machine and `ffmpeg` gives
the same bytes (x264's thread count follows the CPU count, as for the other
files). Segment N of stream NAME is `NAME-N.m4s`, N from 0; the init segment
is `NAME-init.mp4`:

| Stream | Content | Segments (time range of each track, packets) |
|---|---|---|
| `v` | video only, 320 x 240, 4 s | 0.080-1.080, 1.080-2.080, 2.080-3.080, 3.080-4.080 (25 each; 19 to 24 KB) |
| `a` | audio only, 4 s | 0.000-1.003, 1.003-2.005, 2.005-3.008, 3.008-4.011 (47 each; 8 KB) |
| `av` | both in one stream, 4 s | video as `v`; audio 0.000-1.019 (45), 1.019-2.000 (46), 2.000-3.003 (47), 3.003-4.091 (51); both tracks in each `moof` |
| `vb` | video only, 480 x 360, 4 s (the second rendition: another init segment) | as `v` |
| `start10` | both, 2 s | video 10.080-11.080, 11.080-12.080; audio 10.000-11.019, 11.019-12.085 |
| `v-gap-2.m4s`, `v-gap-3.m4s` | segments 2 and 3 of `v` with `tfdt` 0.48 s later (12 frames); init `v-init.mp4` | 2.560-3.560, 3.560-4.560: a gap of 0.48 s after `v-1` |
| `v-1-noise.m4s` | `v-1` with 1500 random bytes (seed 21) in the middle of the `mdat` | the boxes parse, the decode fails |
| `v-1-truncated.m4s` | `v-1` with the `mdat` cut in half | 11 of 25 frames |
| `v-1-badsize.m4s` | `v-1` whose `moof` claims 16 MB | never completes |
| `hls-video-*`, `hls-audio-*` | `v` and `a` in the layout of Mux's HLS streams: `ftyp` brands `iso6 mp42 avc1 dash hlsf`, two `uuid` boxes (792 and 76 bytes) at the start of each `moof` | as `v` and `a` |
| `hls-master.m3u8`, `hls-video.m3u8`, `hls-audio.m3u8` | a master playlist with an audio group (`CODECS="mp4a.40.2,avc1.64001e"`) and the two rendition playlists (4 x 1 s, `#EXT-X-MAP`, relative URIs) | |

Boxes (each file): the init segments are `ftyp moov` (`moov` has `mvex` with
a `trex`, `mvhd` time scale 1000 and `mdhd` 90000 or 48000); a media segment is
`moof mdat` with `mfhd`, one `traf` per track (`tfhd` with
`default_base_is_moof`, `tfdt` version 1, `trun` with a data offset, the first
sample flags and per-sample composition offsets for video). No stream has
`styp`, `sidx` or `emsg`. `python3 tools/media/mp4info.py [--summary |
--packets] [--init INIT] FILE...` prints the box tree (or one line per file:
size, boxes, the time range and packet count of each track) and the packets
from `ffprobe -show_packets`; `tools/tests/test_mse_streams.py` checks the
structure of every committed file and of the transforms.

A large stream for the quota probes is made only when named and is not
committed: `python3 tools/media/generate.py local/mse-noise-v-init.mp4
local/mse-noise-v-0.m4s ... local/mse-noise-a-3.m4s` writes
`out/media-local/mse-noise-v-*` (640 x 360 noise, a key frame per second, 3 MB a
second, 4 segments) and `mse-noise-a-*` (noise, AAC at 256 kbit/s, 32 KB a
second). `--local DIR` changes the directory.

**Real segments** (local only): `fixtures/js/videojs/files/` has the init
segments and the first segments of Mux's stream of videojs.org
(`mse-real.json` names the files: `164016c218d57ce6.bin` is the 960 x 540
video init segment, `d35218e199777c16.bin` the audio init segment). Mux's
`moof` has two `uuid` boxes before `mfhd`, the video time scale is 90000 with
irregular sample durations (3754, 850, ...) and the first `tfdt` is 3840.

**Probe files** (`tools/probes/`; Chromium 148, three runs each; the cases
set `javascript: true` and use `files` with `http: true`, so the segments are
fetched from the case server). One `js` query is one `evaluate` call, which
carries one user activation: a probe that calls `requestFullscreen()` more
than once makes one call per query.

| File | Cases | What it measures |
|---|---|---|
| `mse-support.json` | 6 | `MediaSource.isTypeSupported` for 132 type strings (Mux's codec strings, H.264 profiles, AAC variants, HEVC, AV1, VP9 in MP4 and WebM, Opus, case, white space, quoting, garbage), the API surface (`ManagedMediaSource`, `canConstructInDedicatedWorker`, `MediaSourceHandle`), the initial state and errors of a closed source, a `MediaSource` made in a dedicated worker and attached through its handle (`srcObject`) |
| `mse-lifecycle.json` | 10 | `sourceopen`, `sourceclose`, the object URL (revoked early, two elements, reuse), `addSourceBuffer` errors and limits, `removeSourceBuffer`, the events of an append in order with `updating`, `appendBuffer` with other argument types, a busy buffer, `abort()`, `endOfStream()` with and without an error, `duration` and `setLiveSeekableRange` |
| `mse-buffers.json` | 20 | `buffered` of the buffer and of the element after appends in order, out of order, with a gap, with overlaps, with audio and video apart and muxed; a non-zero start; `timestampOffset`; `mode`; append windows; `remove`; the errors of corrupt, truncated, wrong-type and out-of-order segments; `changeType`; (step 3a) an edit list and `mehd` and `base-data-offset` (the page changes the test streams with a small box editor), `appendBuffer` of a view, audio frames across `appendWindowStart` and inside another frame, the gaps that join ranges, `avc1` in `audio/mp4`, offsets that put the first frame just below 0 |
| `mse-playback.json` | 13 | the element's `readyState`, `networkState` and events while data arrives, playback to the end, over a gap and the size of a gap that it crosses, `readyState` near the end of the buffer (step 3b1: targets 2.01 to 2.04 s), a seek into an unbuffered range then an append, a stall and its end, a frame size change (`resize`, `videoWidth`) with and without `changeType`, audio only, the pixels of the frame at four paused times; (step 2) the gap at the start that playback crosses; (step 3b1) a seek to a position before a buffered range |
| `mse-quota.json` | 5 | (local: `out/media-local/mse-noise-*`) the bytes that a buffer takes before `QuotaExceededError`, what an append evicts after `currentTime` moved, a quota after `remove` |
| `mse-real.json` | 4 | (local: `fixtures/js/videojs/files`, `fixtures/js/videojs-player`) Mux's real segments in a `MediaSource`; the real `storyboard.vtt` as a `<track>`; (step 3a) the gap that joins ranges with Mux's mixed frame durations (540p segment 1 shifted), the events of Mux's appends in order |
| `workers-modules.json` | 5 | module workers (static and dynamic `import`, top-level `await`, errors), the kinds of worker URL (relative, `data:`, `blob:`, other origin, revoked) |
| `workers-graphs.json` | 12 | (M22 step 3.6) module graphs (order, cycles, redirects, `import.meta`), the kinds of URL of module workers (Blob, `data:`, other origins with and without CORS), their credentials and the requests that they make, the order of the first messages, errors of each kind of module, `import()` in classic and module workers (base URLs, muted scripts), nested workers (lifetime, errors, messages, kinds, depth) |
| `workers-hls.json` | 15 | the Blob worker of hls.js (`(fn.toString())(true)` in a `Blob`) and of Sentry's replay (`new Blob([source])`), the members of the worker global, transferred buffers over 16 MB, typed arrays, `DataView`, the errors of the transfer list, message order between two workers and the page, the timing of the first message, an exception in a handler, `messageerror`, `close()`, `terminate()` in a loop, nested workers, Blob URLs across threads, 120 workers, timers |
| `vtt-tracks.json` | 13 | the WebVTT parser (98 inputs: headers, timings, settings, ids, `NOTE`, `STYLE`, `REGION`, bad lines, BOM, CR LF, tags, entities, 2000 cues), `getCueAsHTML()`, `<track>` loading (`readyState`, `load` and `error`, `default`, `kind`, a CORS case, the thumbnails markup of videojs.org), `textTracks` and its events, `addTextTrack`, `VTTCue`, `activeCues` at paused times, `cuechange` after a seek and during playback, `pauseOnExit` |
| `vtt-cues.json` | 5 | (step 4b) cue times on the media clock: edits of cues while they are current, seeks across two tracks, cues with equal starts, cues at position 0 before the first play or seek, short cues (10 ms, 1 ms, zero length, end before start) and `pauseOnExit` |
| `fullscreen-api.json` | 17 | `requestFullscreen()` and `exitFullscreen()` (the promise, the events and their order, `fullscreenElement`, the `webkit` names), the user activation, requests that fail, `:fullscreen` and `::backdrop` (computed values and pixels), the viewport, removal of the element, a frame, a real click and the keys Escape and F11 |

| `fullscreen-focus.json` | 4 | the focus while an element is fullscreen: Chromium blurs the focused element outside it, `focus()` outside does nothing, Tab stays in the element |
| `fullscreen-frames.json` | 9 | one activation for a frame tree, a navigation or the removal of the fullscreen frame, a modal `dialog` and two fullscreen levels, the `webkit` event names and the removal events |
| `fullscreen-controls.json` | 4 | the fullscreen button of `<video controls>`: the request, the exit, a click before the metadata, and the pixels of the controls |
| `player-focus.json` | 5 | `focus()` in the animation frame after the content became rendered (the player's controls) |
| `pointer-capture.json` | 7 | `setPointerCapture()`, `releasePointerCapture()`, `hasPointerCapture()` and the events around `gotpointercapture` and `lostpointercapture` |

The 14 probe files of M15 (the rows above except `workers-*.json`) have 122
cases; the exit test (`m15_exit.rs`, item 11) checks that each has an answer and a
test.

`--with-swb` of these files counts the rows that differ: see the report.
Run a file three times and compare: `uv run --project tools swbtools probe
--json tools/probes/mse-playback.json > out/run1.json` (and 2, 3). Rows that
depend on the speed of the machine are rounded (a time to 0.25 s, a pixel
position to a step) or are lists of events in order.

**Tool changes of step 1b.** A case that ends in fullscreen leaves the
Chromium window fullscreen after the next navigation, and the next
`set_viewport_size` fails ("To resize minimized/maximized/fullscreen window,
restore it to normal state first"). `probe.set_viewport` catches that error,
puts the window back (`probe.restore_window`: CDP `Browser.setWindowBounds`
with `windowState: "normal"`) and sets the size again;
`test_probe_runs_a_case_after_one_that_ends_in_fullscreen` covers it. Headless
Chromium keeps `screen.width` and `screen.height` at the viewport size and
does not resize the viewport in fullscreen; Escape and F11 do not leave
fullscreen (the key events reach the page).

**Tests of Media Source Extensions (M15 step 3a).**
`crates/engine/tests/media_source.rs` runs the cases of `mse-support`,
`mse-lifecycle`, `mse-buffers`, `mse-quota` (needs
`out/media-local/mse-noise-*`, else skipped) and `mse-real` (needs the local
videojs fixtures, else skipped) in swb and compares the rows with Chromium's
answers in `crates/engine/tests/data/mse-*.json` (Chromium 148, three equal
runs). The departures are listed in the test (types without a parser, the
absent worker members, the Mux gap, the evaluation's serialization time) and
so were, until step 3b1, the values that need playback (`readyState` 4,
`loadeddata`, `canplay`). After a change of a case, run `swbtools probe --json` on
its file three times, check that the runs are equal, and replace the data
file. Two tests run in the default build (`isTypeSupported` false, an empty
`textTracks`). The unit tests of `swb_media::mse` compare the reader's frame
tables with `crates/media/tests/data/mse-frames.txt` (decode and
presentation times in µs, sizes, key flags of every test segment, from
`mp4info.py --packets`).

**Tests of WebVTT and text tracks (M15 step 4a).**
`crates/engine/tests/vtt_tracks.rs` (no media build: the cases use no decoder) runs the
cases `parser-structure`, `parser-timings`, `parser-settings`, `parser-text`,
`parser-cue-html`, `parser-many-cues`, `track-loading`, `track-attributes-and-order` and
`add-text-track-and-vttcue` of `vtt-tracks.json` in swb and compares every row with
`crates/engine/tests/data/vtt-tracks.json` (Chromium 148, three equal runs, kept in
`out/m15-f4a/`). The page's `$OTHER`, `$ORIGIN` and `$FOLDER` become `other.test`,
`main.test` and `case-N` (`common/media_probe.rs`, `site_of`), so the CORS cases of
`track-loading` run against the simulated server's second origin. The four cases of cue
times on the media clock (`active-cues-paused`, `cuechange-after-seek`,
`cuechange-during-playback`, `cue-modes-and-events`) play an MP4 and run in a media build
only (step 4b, below). The
departures are listed in the test (the serialization of the processing instruction that
a cue's timestamp makes). The same file has the tests that the probe has no case for: a
`default` track in the markup that loads without a script, a `track` that moves to another
media element (Chromium's answers from a probe of the review, kept in
`out/m15-f4a/move-probe*.json`), the limits (256 tracks, 100,000 cues, the file size), and
the identity of cue and track objects across garbage collections with a hostile cue text
and track churn. The unit tests of the parser are in `crates/web/src/webvtt/tests.rs` (the
cases of the probe by name, the limits, a file of only `-->` lines, a huge timestamp, a
file without line ends, nesting 10,000 levels deep, and the cost of the largest file:
`cargo test --release -p swb-web --lib webvtt -- --nocapture` prints it; the `dev`
profile builds the workspace's crates at `opt-level = 1` and takes about 1.5 times as
long). After a change of the probe file: run it three times, check that the runs are
equal, and replace the data file.

**Tests of cue times on the media clock (M15 step 4b; media build, `just test-media`).**
`vtt_tracks.rs` also runs the four cases of cue times of `vtt-tracks.json` and the five
cases of `tools/probes/vtt-cues.json` (`cue-edits-while-current`: `addCue`, `removeCue`,
`startTime`, `endTime` and the mode while a cue is current, with the events and the
synchronous reads of `activeCues` and `cues`; `cue-seek-order`: seeks across two tracks;
`cue-at-position-zero`: the cues of a media element that has not played or seeked, with no
media, and the first play; `cue-order-ties`: equal starts; `cue-short-and-pause-on-exit`: cues
of 10 ms, 1 ms, zero length and an end before the start, `pauseOnExit` and a seek over its
end). The answers are `crates/engine/tests/data/vtt-cues.json` (Chromium 148, three runs
equal; the 1 ms cues of the first version differed between runs and are not in the file;
kept in `out/m15-f4b/`). `crates/engine/tests/vtt_cues.rs` has the hostile shapes (100,000
cues with one start, 100,000 cues of 1 ms, a `startTime` change in a `cuechange` handler,
`addCue` and `removeCue` in a loop while playing, cues past the end, and the review's case:
1,000 `addCue` calls at the position of 10,000 cues that end before they start, which fire
nothing until playback counts them once). The unit tests of the structure are in
`crates/web/src/cue_timeline/tests.rs` (the active cues of the probe, the boundaries, missed
cues and that each fires once, seeks, a random walk against a scan of all cues, 100,000 cues);
`cargo test --release -p swb-web --lib cue_timeline::tests::costs -- --ignored --nocapture`
prints the costs. The engine's side has unit tests in `crates/engine/src/media/cues.rs`. The
hero's storyboard thumbnails (the scenario `hover-timeline`) are in the player test, below.

**Tests of playback from the track buffers (M15 steps 3b1 and 3b2).** In
the media build `mse_playback_matches_chromium` runs the cases of
`mse-playback.json` the same way, except `frames-at-paused-times`, which
needs `requestVideoFrameCallback`:
`frames_at_paused_times` checks the same frames without it (pixels within
3 levels). The rows of `readyState` 4, `loadeddata`, `canplay` and
`canplaythrough` of the other files now compare as they are. The feed's
own tests are in `crates/media/tests/feed.rs`: frames and samples equal to
the demuxer path, waits at the end of the data and before gaps, the GOP
rule (also a GOP that grows in later appends, and a removal between two
parts of a large GOP), reopening, a close while the feed waits, a stall of
30 s in virtual and in real time, and the charge of the feed's copy on the
media budget. Configuration changes (step 3b2) are in
`crates/media/tests/feed_switch.rs`: A, B, A with `v` and `vb` (every frame
equal to a feed of each stream alone, the sizes, `Report::Resize`), an init
segment appended again (no switch; video and audio), the hostile
alternation of two configurations at every frame (time per frame printed),
a configuration that FFmpeg cannot decode (a decode error), and, with the
local fixture `fixtures/js/videojs-player` (skipped without it), the
rendition switch of diagnosis 3.9 with Mux's segments. The helpers of both
files are in `tests/common/feed.rs`.
`decode::tests::the_time_of_a_configuration_change` prints the time to the
first frame after a switch at 720p and 2160p (local fixture). `decode::tests::decoders_from_configuration_give_the_frames_of_the_demuxer`
compares the decoders made from configuration bytes with the demuxer path,
and `crates/media-ffi/tests/boundary.rs` checks the arguments of the two C
functions (also under `just media-asan`).

### Media builds (M14 feature 3, ADR 0047)

The Cargo feature `media` (`swb/media` → `swb-engine/media` →
`swb-media/ffmpeg` and `swb-media/pipewire` → `swb-media-ffi/ffmpeg` and
`swb-media-ffi/pipewire`) links the static FFmpeg build of `just ffmpeg`
and the system's `libpipewire-0.3` (dynamic; `libpipewire-0.3-dev`, at
least 0.3.50).
The default recipes (`check`, `lint`, `test`, `build`, `run`) build without
it and need no C library.

| Recipe | What it does |
|---|---|
| `just ffmpeg` | `tools/ffmpeg/build.sh`: download `ffmpeg-VERSION.tar.xz` and its `.asc` into `out/ffmpeg/` when missing, check the size, the SHA-256 and (with `gpg`; a signature by a subkey of the pinned key counts) the signature against `tools/ffmpeg/release-key.asc`, configure with `tools/ffmpeg/configure.txt`, `make -j` (at most 8), install into `out/ffmpeg/VERSION/` with `swb-build.txt`. A no-op when that file matches the pins. 30 s here (8 jobs, 2 min 44 s of CPU); 25 MB in `out/ffmpeg/` with the tarball. `SWB_FFMPEG_DIR` points the build at another install prefix. |
| `just build-media`, `just run-media ARGS` | The release binary with media. |
| `just test-media` | `cargo test --no-fail-fast --features swb/media` of the crates that the feature builds again (`swb-media-ffi`, `swb-media`, `swb-engine`, `swb-automation`, `swb`). The other crates build without a change, so their test binaries are the ones that `just test` runs (measured: a workspace build after this one compiles nothing). A new crate that depends on `swb-media` goes on the list. |
| `just lint-media` | clippy of the workspace with media. |
| `just media-asan` | The tests of `swb-media-ffi` and `swb-media` with `-fsanitize=address,undefined` on the C boundary (FFmpeg itself is not instrumented), in `target/media-asan/`; leaks are checked. |
| `just check-media` | `ffmpeg`, `lint-media`, `lint-full` (clippy with every optional feature, media and WebGL together), `deny`, `media-asan`, `test-media` (the tests last, so a failing test does not skip the other steps). A commit that changes media code passes it as well as `just check`. The maintenance of each milestone runs it too: `just check` does not build the media tests of the engine, and a media test that a change of the virtual clock broke in M19 went unseen until M22. |
| `just check-media-no-asan` | `check-media` without `media-asan`: enough for a media commit that changes neither `crates/media` nor `crates/media-ffi` (a change in `swb-media` alone still needs the sanitizers: new Rust code can pass new inputs to the C code). CI always runs `check-media`. |

CI runs `just check` in the job `check` and `just check-media` in the job
`check-media`, which caches `out/ffmpeg/` under a key of the runner image,
the pinned version, size, SHA-256, URL and key fingerprint of
`tools/ffmpeg/ffmpeg.env` (not the date of the signature check), and the
hash of `configure.txt`, `build.sh` and `release-key.asc`. The cache is
restored before the build and saved right after it (also when a later step
fails), so a failing check does not rebuild FFmpeg on every run.

### Audio output (PipeWire, M14 feature 8)

Tests and measurements never connect to the owner's PipeWire daemon: it
drives a sound card. Every run that may open the PipeWire output (the GUI
with sound, the ignored test of the C boundary) uses the private daemon of
`swbtools pw-private`: its own runtime directory (`tmp/pw-private/`), a
configuration file of its own, no session manager, no device, one null
sink. `start` proves the isolation first and prints the proof: (a) with the
daemon not running, `pw-cli info 0` under the private environment fails
(`Host is down`); (b) `pw-dump` shows no `api.alsa`, `api.bluez5` or
`api.v4l2` property and exactly one `Audio/Sink`. If (a) does not fail,
nothing starts.

| Command | Use |
|---|---|
| `just tools pw-private start` | Proof (a), start, proof (b); prints the pid and the node names. |
| `just tools pw-private env` | The three variables for a client (`PIPEWIRE_RUNTIME_DIR`, `XDG_RUNTIME_DIR`, `PIPEWIRE_CONFIG_NAME`). |
| `just tools pw-private watch --seconds N` | Links swb's `output_FL` and `output_FR` to the null sink (and the monitor to the recorder) when they appear. Without it a stream stays `Paused` (no session manager), which shows the 2 s fallback. |
| `just tools pw-private record --out FILE --seconds N` | Records the null sink's monitor to a WAV file (32-bit float, stereo, 48 kHz): the output checked by numbers. |
| `just tools pw-private status`, `stop` | What runs; stops the daemon by its pid (after it checked the command line). |

A GUI run with sound: `swbtools media-gui --audio pw-private` (see "Media
in the GUI" below: the private Xvfb, the daemon and the variables). The
frame log (`sync` lines) and the output's log (`device opened in`,
`streaming N ms after the connect`, `ran N ms, N frames (N a second), delay
N frames`) come with
`RUST_LOG=warn,swb::gui=debug,swb_media::output=debug`. The test of the
boundary (`cargo test -p swb-media-ffi --features pipewire --test pipewire
-- --ignored`) refuses to run outside a `pw-private` directory.
`--remote-port` keeps the GUI silent; a measurement page starts playback on
a click (the user activation) or is `muted autoplay`.

The sync trace: the frame log's `sync at=T video=S media=S audio=A` after
each presented frame of a playing painted video (`media - video` is at most
a frame period plus the time to draw). `just media-asan` builds the
PipeWire C file with the sanitizers too.

### Media in the GUI (M14 feature 10b)

`swbtools media-gui` measures media playback in the GUI on a private
`Xvfb` (a free display; it never uses the desktop's) with the release
binary with media (`just build-media`). One fresh swb per case, in a
`systemd-run --scope` with `MemoryMax=4G` (without a working systemd user
manager the tool warns and runs swb without the cap). It replaces the
scripts of M14 features 7b, 8 and 9.

```
just build-media
just tools media-gui --suite budgets --runs 3 --check --json out/media-gui.json
just tools media-gui 1080p:playing:full:20 wiki:paused:full --runs 3
just tools media-gui --suite audio --audio pw-private --runs 3 --check
just tools media-gui --suite sync --audio pw-private --check
```

A case is `FILE:STATE:LAYOUT[:SECONDS]`. Files: `idle` (no media, the
baseline of the memory budgets: `idle:idle:full:5`), `1080p`, `wiki`, `4k`,
`m4a` (the real files of `fixtures/js/media/`) and `small`
(`fixtures/media/mp4-h264-aac-long.mp4`). Layouts: `full` (the video fills
the window) and `box` (640 x 360 at 100, 100 on a gray page). States:
`playing`; `paused` (paused 0.5 s after it plays); `ended` (seeks to 0.5 s
before the end); `out` (scrolled out of view); `display-none` (paused);
`hidden` (playing, the window covered by an opaque window, which winit
reports as `Occluded`) and `hidden-paused`; `unmapped` (the window
unmapped: swb sees nothing); `seek` (paused) and `seek-playing` (ten seeks,
1 s apart); `moving` and `still` (the pointer moves in the box every 0.3 s,
or moves in once; no controls) and `controls-moving`, `controls-still`,
`controls-paused` (the default controls); `sync` (with sound, 180 s then ten
seeks 3 s apart). `--suite budgets` runs the 21 cases of the budgets (about
8 minutes a run), `audio` the idle page, the M4A and the 1080p file for
`--audio pw-private`, `sync` the 215 s case. `--seconds S` sets the measured
seconds of the cases without their own (for `sync` also its seek schedule).
`--log-dir DIR` keeps the frame log of each run.

A case reports (a table with a row per run, JSON with `--json`): `cpu_pct`
(all threads of the process, `/proc`, % of one core, over the measured
window after the settle time), `thread_cpu_pct` (by thread name, above
0.5 %), `rss_peak_mib` (`VmHWM`), `rss_settled_mib`, `rss_above_idle_mib`
(against the median of the `idle` runs of the same invocation),
`shown_per_s` and `dropped` (the `media` lines of the frame log, which come
at most twice a second: the resolution is 0.5 s, `counters_step_s`),
`presented_per_s`, `wakeups_per_s` (the `wakeups` counter of the `media`
lines), `loadedmetadata_ms` and `first_frame_ms` (from the `src`
assignment, where a local file's bytes are there, to the event and to the
first frame presented after `loadeddata`), `seek_to_seeked_ms` and
`seek_to_frame_ms` (the largest of the series), and with `--audio
pw-private` `sync_long` and `sync_seeks` / `sync_all`: the `media - video`
of the `sync` lines (count, minimum, mean, maximum in ms, the time of the
maximum, the lines over a frame period, the `jumps` of seeks and loops, the
share of lines on the audio clock; the table shows them only for runs with
sound). The page is a script that records `Date.now()` at the events; a
silent run reads these marks and the element's state through the
automation server after the window, and fails a case that did not reach
its state (a media error, not paused, not ended, a script error): a state
with 0.0 % CPU is only a result when the page was in it.

Silent runs (the default) use `--no-audio-output` and an empty directory
for `PIPEWIRE_RUNTIME_DIR` and `XDG_RUNTIME_DIR`, and unset every variable
that names another PipeWire or Pulse server (`pw_private.OTHER_SERVER_NAMES`):
nothing can reach the owner's PipeWire daemon. `--audio pw-private` starts
the private daemon of `pw-private` (its isolation proof first: when it
fails the tool stops with exit 3 and runs nothing), runs swb with the
client variables (the same names unset), links swb's stream to the null
sink, and stops the daemon by its PID at the end. The sound cases (`m4a`,
`sync`, and every case with `--audio pw-private` that has no controls) are
unmuted and start on a click; a run with sound has no automation server (it
would keep swb silent), so it has no marks: no start or seek times, and no
check of the state besides the output's `streaming` line. SIGTERM ends the
tool like Ctrl+C: Xvfb, swb, the link watcher and the private daemon stop
by their PIDs.

`--check` compares the worst of the runs (the median for the ratio of the
controls to no controls) with `BUDGETS` in `tools/swbtools/media_gui.py`
(the one place for the limits), prints how many budgets it checked and how
many it skipped (their case did not run), and exits 1 on a failed budget
or on a case that did not reach its state. A memory budget without an
`idle` run in the same invocation fails as "missing (needs an idle run)".
Exit 2: a bad argument or a run that could not start; 3: the isolation
proof. The limits are 26 to 31 % above the worst of three quiet runs: a
regression of about 30 % fails; another process at 10 % of a core adds 8 to
17 %. Run it on an idle machine and say what else ran. Tests (no GUI;
swb's environment is checked on a fake binary): `tools/tests/test_media_gui.py`.

### The hero in the GUI (M15 step 7a)

This is the tool for every GUI run of the hero. It depends on the scenarios and the player log of "The
videojs.org player (M15 step 1a)" below; the first GUI runs of steps 6a and 6b (a script of XTEST events on
Xvfb `:77`, before the tool existed) are the paragraphs "The GUI (M15 step 6a)" and "The GUI (M15 step 6b)"
in that section.

`swbtools media-gui hero:STATE:full` runs the videojs.org hero (`swb --js --replay
fixtures/js/videojs-player https://videojs.org/`, the replay: no network) on the private Xvfb in a window
whose viewport is 1280 x 720 (window 1280 x 760: the toolbar is 40 px; the viewport of `player_budget.py`).
Code: `tools/swbtools/media_gui_hero.py`; the init script `tools/player/gui-marks.js`; tests
`tools/tests/test_media_gui_hero.py`. `--suite hero` (`session`, `quality`) is silent, `--suite hero-audio`
(`sync`, `stall`) is for `--audio pw-private` (`--record-dir DIR` records the null sink's monitor to a WAV
file per run and checks it for gaps).

Input is real: XTEST pointer and key events and the window's `XSetInputFocus`. A click on the play button
is the user activation, a click on the time slider is a seek, three clicks (settings, Quality, the item)
choose a quality, then Escape twice (since step 7a the window gives Escape to the page first and stops the
load only when the page did not handle it; before, it never reached the page and the menus did not close).
The list of the quality menu is longer than the menu at this viewport, so the tool turns the mouse wheel
over the menu until the 2160p item lies in it (Chromium's click scrolls it in).

Marks: `swb --init-script` now works in the window. `gui-marks.js` writes `swbmark NAME EPOCH_MS PERF_MS JSON`
(the events of the `video` with `currentTime`, `readyState` and size, `click`, `pointerdown`, `keydown`),
`swbrect NAME X Y W H` (the controls that the tool clicks, polled every 250 ms and written on a change) and
`swbstate popovers N` to the console, which the log prints at the warn level, so the runs with sound (no
automation server) have them too. A document's first 1000 console lines go to the log at their level, so the
poll is quiet. The tool maps `Date.now()` to the clock of the frame log by the median offset of the run.
A console line is a mark only with swb's console prefix (`[... WARN  console] swbmark ...`); a malformed
mark line is counted in the run's problems. The rectangle poll (`querySelectorAll` and
`getBoundingClientRect` every 250 ms, a forced layout) costs CPU in every phase: it cancels in the
`*_above_page` numbers and is part of the absolute CPU numbers. Step 7c1 measured it (docs/performance.md
"The hero's main thread"): 0.55 to 0.7 points of a core with the page idle, none while the hero plays.
`--poll tool` (for silent runs only: with `--audio pw-private` there is no automation server, and the tool
exits with 2 before any run) stops the page's timer after `canplay` and polls through the automation server
(`window.__swbPoll()`) only while the tool waits for a control; the default is `--poll page`. Diagnosis
options: `--marks-script FILE` (another init script instead of `gui-marks.js`) and `--rust-log-extra
DIRECTIVES` (added to the tool's `RUST_LOG`, for example `task-time=debug,swb_engine::document::pipeline=debug,
swb_engine::document::frame_damage=debug`; the log costs time, so the budgets do not apply). A scenario that fails (a control that does not appear, an X error) fails its run with a
problem, and the suite goes on with the other runs; a recording that does not finish is a problem and its
WAV file is not read.

Cases: `session` runs the phases of `player_budget.py` in one run: `loaded` (the page before play, after
`canplay` and 1.5 s), play and 3 s of warm-up, `playing`, a seek by a click at 30 % of the time slider, a
pause, `paused`, a seek at 60 %, a seek to the end and play, `ended`; each phase is `--seconds` (20). `quality`
plays, then chooses 360p, 2160p and Auto 6 s apart. `sync` (sound) plays the whole stream, replays, seeks six
times (50, 15, 75, 30, 60, 5 % of the slider, 3 s apart) and chooses the three qualities 6 s apart.
`stall` runs `--replay-slow 'count=2,delay=6000,match=/1\.m4s'` and clicks play about 1 s into the page.

Numbers of a phase (`playing.cpu_pct`, ...): `cpu_pct` of all threads and `thread_cpu_pct`, `rss_settled_mib`,
`rss_above_idle_mib` and `rss_peak_above_idle_mib` (the peak, `VmHWM`; works item 10's 600 MiB counts it
too) against the settled `loaded` phase of the run, `cpu_above_page_pct`, `dropped` and `shown` (the
`media` lines, 0.5 s resolution). `start`: `canplay_ms` (`performance.now()` at the first `canplay`),
`first_frame_ms` (from the page's `click` on play to the first `sync` line: swb has no
`requestVideoFrameCallback`; the `sync` line is written when the pipeline presents the frame to the page, and
the page's draw that puts it on the screen comes about one page frame later, so the number is optimistic
against Chromium's). `seek_playing`, `seek_paused`: `click_to_seeked_ms` and `click_to_frame_ms` (the
first `sync` line after `seeked`; paused: the first frame with pixels after `seeked`). `timeline`: the actions,
the `resize` sizes and where frames dropped, in seconds from the play click. `sync` adds `sync_long`,
`sync_replay`, `sync_seeks`, `sync_switches` (`media - video`, the jumps, the audio-clock share, and
`excess_max_ms`: a diagnostic, not the works measure, which is the raw `media - video` within one frame
period of the file, 41.7 ms at 24 fps; the excess is `media - video` minus the period minus the render,
composition and present time of the first `frame` line after the `sync` line, the draw that puts the frame
on the screen) and a window
per seek and per choice; `--record-dir` adds `recording` (the runs of digital silence between the first and the
last sound, and those within 0.5 s of an action; the recording's time 0 is placed by the first sound at the
first `playing`, to about 100 ms). `stall`: the playhead at `waiting` and at the `playing` after it, and
`resize_minus_playing_ms`.

Budgets (`--check`; `HERO_LIMITS` in `media_gui.py`, numbers in ADR 0048 "Implementation notes (M15 step
7a)"): each limit is the worst of the case's three runs plus 25 %, rounded up (CPU % and ms to 5, MiB to 10,
frames to 5), never looser than the works limit of M15 works items 9 and 10 unless it is a known miss. The
works limits and the known misses are one table, `HERO_WORKS`: the known misses are `quality.dropped` (works
0), `quality.rss_peak_above_idle_mib` (600 MiB) and the three raw sync maxima (one frame period of the file,
41.7 ms); their budgets stay at swb's level as regression guards (there is no second part of step 7c: the
known misses stay listed in `HERO_WORKS` and in the backlog, and the causes are in docs/performance.md "The
hero's main thread"). The tests check the rule, that
no other budget is above its works limit, and that each miss has a budget above its limit. Run the two
suites on an idle machine and say what else ran: `--suite hero --runs 3 --check`, and `--suite hero-audio
--audio pw-private --runs 3 --check --record-dir DIR`.

### Live streams (M16 step 1a)

Report: docs/live-audio-diagnosis.md. The tools make a live audio stream a test
input: a recording of a real station, a local server that serves it as the station
did, a page that does what the 1.fm page does, and a check of the sound that came
out. Code: `tools/swbtools/live_stream.py` (recorder, plan, server), `cli_live.py` (the commands
and the plan options), `live_audio.py` (the page, the headless run, the analysis of the marks), `live_gui.py`
(the GUI case), `audio_gaps.py` (the gap finder); tests `tools/tests/test_live_stream.py`,
`test_live_audio.py`, `test_audio_gaps.py` (localhost only, no network).

| Command | Use |
|---|---|
| `swbtools live-record URL --seconds 600 --out DIR` | Records a live HTTP(S) stream: `head.json` (status line and headers as received: `HTTP/1.0 200 OK`, no `Content-Length`), `body.bin`, `timeline.json` (seconds since the head and bytes received, per read). The request is `GET` with `Range: bytes=0-` as swb's. Prints the facts: the head, bytes received by 0.5, 1, 1.5, 2, 3, 5 and 10 s, the burst (bytes and seconds of audio), the steady rate, the pauses over 1 s, and `ffprobe` (codec, rate, channels, bit rate, packet count). The default `DIR` is `fixtures/js/onefm-live/` (git-ignored; never commit a recording). |
| `swbtools live-describe DIR` | The same facts of an existing recording. |
| `swbtools live-serve DIR [plan options]` | A local HTTP server on `127.0.0.1` (a free port; the URL is printed) that serves the recording as the station did: the recorded head, the recorded burst and timeline, then the end by close; the same answer to a `Range` request. Plan options: `--no-burst` (the bit rate from the start, with `--initial-s` seconds at time 0, else one 16 KiB chunk), `--rate F` (every time divided by F: a slow link), `--pause AT:SECONDS` (repeatable; from time AT nothing is sent for SECONDS and every later time moves by it: a source that stalls), `--catch-up` (the delayed data is sent at the end of the pause at once, later data keeps its time: a network that stalls), `--loop` (the body again from its first MP3 frame, at the steady rate). |
| `swbtools live-headless DIR --seconds 120 [plan options]` | The release media binary `--headless --js` in real time (headless waits on the real clock; the `wait` step runs the page's timers) against the local server, on the page of `live_audio.page_html` (`new Audio(url)`, `volume`, `play()` after a click; every media event; a sample of the element every 250 ms). Prints the events with times, the media time against the wall clock (`ct_rate`, the stalls, `max_lag_s`), `readyState` and `networkState` values, the buffered end ahead of the media time, `duration`, `seekable`, and the server's view (bytes sent, sends that were late because the client did not read). The output is silent. Files in `--out-dir`: page, swb log (`RUST_LOG=warn,swb_media=debug,swb_net=debug`), marks JSON. |
| `swbtools media-gui live:playing:full:SECONDS --audio pw-private --live-dir DIR [plan options] [--quantum N]` | The same page in the GUI with sound on the private PipeWire daemon (its isolation proof first): a click starts it; the null sink's monitor is recorded (`--record-dir`); the marks come through the console into the log (no automation server in a run with sound); the gap finder compares the record with the recording decoded by `ffmpeg`. `--live-url URL` plays another stream (the real station: network) and `--live-page URL --live-click X,Y` runs a real page and clicks at a point of its viewport; both have no reference, so the result lists the silent runs only. `--quantum N` starts the daemon with a fixed cycle of N frames (512 default; Bluetooth sinks run 1024 to 8192). `--rust-log-extra swb_media=debug,swb_net::media=debug` adds the levels (below). `--lean` and `--bare` (below) make the tool's page lighter for the runs of 30 minutes. |
| `swbtools live-chromium RECORDING --seconds 300 [plan options] [--idle-s 20]` | M16 step 1b: Chromium (muted) plays the stream on the same page; the time to `playing`, the events, the media time, and the CPU and the resident memory of the Chromium process tree (idle page, then every 5 s). `RECORDING` is a recording directory or a plain audio file ("Live streams in Chromium" below). |
| `swbtools live-analyze PROBE_JSON [--case NAME] [--events]` | The analysis of the cases of `swbtools probe tools/probes/live-audio.json --json` output, with the same numbers as `live-headless`. |
| `swbtools live-answers RUN.json...` / `swbtools live-cases [--case NAME] [--jobs N]` | M16 step 3a: the committed answers of Chromium to the probe cases (`tools/probes/live-audio-chromium.json`) and swb's run of the cases against them, in real time ("Live streams in swb" below); step 3b2 adds the cases of the stream forms (`live-forms.json`, `live-forms-chromium.json`; "Live stream forms" below), which `live-cases` runs too, and `live-answers --merge` (adds cases to an answers file). |
| `swbtools audio-gaps RECORD REFERENCE [--repeat N] [--json]` | The gap finder: `RECORD` is the WAV of `pw-private record` (32-bit float), `REFERENCE` the stream's bytes (or any file `ffmpeg` reads), decoded to 48 kHz stereo. Exit 1 when the record is not clean. |

**`--lean` and `--bare`** (M16 step 4a2) of the `live:` cases of `media-gui`. `--lean`: the tool's page keeps no history (`window.__m.s` holds the last sample only, `ev` leaves out `progress`, `suspend` and `timeupdate`, which `n` only counts) and writes one sample per minute and no quiet event to the console, so that a 30-minute run measures the browser and not the page. The analysis then has one sample per minute: the stalls shorter than a minute and the buffered end between samples are not seen (the gap finder on the record still finds every gap; `waiting` events are kept). `--bare` goes further: the page has no listener and no sampler (`new Audio`, `play()` only; no media analysis, the record's gap check stays). A page that reads `buffered` every second and handles `timeupdate` makes engine garbage that grows the resident memory by 0.3 to 0.5 MiB a minute in steps (a headless page with only the audio element grew 0.9 MiB in 14 minutes, the same page with the sampler 7 MiB: step 4a2 notes), so a memory budget of a stream is measured with `--bare`. The result has `before_click` (RSS and PSS of swb after the page loaded, before the click: the sampler starts at the click) and `cache`: the byte source's cache size per minute from the `media cache N B (...)` line (`crates/net/src/media/job.rs`, `debug!`, once per minute per running fetch job; needs `--rust-log-extra swb_net::media=debug`).

**The gap finder** cuts the record into segments of sound at its runs of digital
silence (every channel below 1e-4 for at least 2 ms) and aligns each segment with the
reference by the normalized cross-correlation of its first second (the first segment
searches the whole reference and takes the earliest of equal peaks; later ones start
where the content should continue and widen the search 0.25, 4, 30 s and the whole
reference; music repeats its loops exactly, so among peaks within 0.05 of the best the
nearest to the prediction wins). The rest of a segment is checked in blocks of 0.5 s at
the same alignment. It reports (a) **silent runs** that the stream does not have, with
`content_ms`: 0 means that the content goes on where it stopped (the clock stood still: an
underrun), negative that the run replaced that much of the stream (a dropped buffer),
positive that it repeats; (b) **jumps** inside a segment (`skip`: samples of the stream are
missing, `repeat`); (c) the segments and blocks that match nothing. The stream's own silence
is not a gap. A synthetic record with an underrun of 300 ms, a dropout of 12 ms, a skip of
200 ms and a repeat of 100 ms gives them with errors below 1 ms (the unit tests); a 45 s record of
swb on the live stream takes 4 s (the reference decodes in 0.6 s).

**The levels** (debug lines, `RUST_LOG=...swb_media=debug,swb_net::media=debug`; they
change no behaviour): `swb_media::pipeline::demux` prints `media levels: ring N ms,
backlog N packets N B, decoded to T us` once a second while an audio track plays, and
`the demuxer waited N ms for data (ring ..., backlog ...)` when a read of the byte source
waited 100 ms or more (while the thread waits nothing refills the ring);
`swb_net::media` prints `media read waited N ms for the bytes at P (cache N B)` for the
same wait seen from the byte source (before M16 step 2c: `for the block at P`); `swb_media::pipeline::update` prints `underrun at T us
(ring starved ..., ring N frames, decoded to T us)` and `resumed at ...`; the output prints
`ran N ms, N frames (N a second), delay N frames, cycle N frames` when a stream stops.

The live server serves one connection per request, with the recorded `Set-Cookie` of the
station (swb rejects it: another domain; one `warn!` line a run).

**A live stream in the engine tests (M16 step 2b).** `crates/engine/tests/common/live_site.rs`
(`LiveSite`) is a `Fetcher` that serves a committed test stream (`fixtures/media/live-mp3.mp3`
or `live-aac.aac`, repeated if wanted) as a station does: `200`, no length, no ranges, in the
steps of a script: `Send(n)` bytes, `Gate(name)` (a wait until the page runs
`fetch('__open/NAME')`: a pause, or no byte at all), `Close`. `fetch('__wait')` holds virtual
time for 25 ms of real time while the page's request is in flight, so that data that a gate
released reaches the pipeline before the page's timers go on. `Page::set_media_stall_limit`
(a test hook) sets the pipeline's no-progress limit; with a source that waits it is also the
real time after which virtual time goes on (default 10 s). `crates/engine/tests/media_live.rs`
uses them; at the pipeline level `crates/media/tests/pipeline_threads.rs` has a source with a
gate, and `crates/media/tests/live_end.rs` plays the streams to their end.

### Live streams in Chromium (M16 step 1b)

Report: docs/live-audio-diagnosis.md, "Chromium (step 1b)". The same tools, with a stream from a
plain file instead of a recording, a route in the probe server, the Chromium side of the budgets and
the live route of the replay. Code: `tools/swbtools/live_stream.py` (`file_recording`, `Plan`),
`probe_cases.py`, `probe_server.py`, `live_audio.py`, `live_cpu.py`, `procsample.py`; tests
`tools/tests/test_live_stream.py`, `test_probe_live.py`, `test_live_audio.py`, `test_live_cpu.py`,
`test_procsample.py`, `test_live_route.py` (localhost only, no network).

**Test streams** (committed, `fixtures/media/`, made by `tools/media/generate.py live-mp3.mp3
live-aac.aac live-webm-vp8-vorbis.webm` with the machine's `ffmpeg`, bit-exact;
`live-webm-vp8-vorbis.webm` is 4 s of VP8 and Vorbis in WebM live mode, 151,122 bytes, with no
duration: the stream of the `audio` element that seeks in a live stream with a video track,
`media_live.rs`): `live-mp3.mp3` (MPEG-1 Layer III, 44.1 kHz,
stereo, CBR 96 kbit/s, 60.03 s, 720,353 bytes: no ID3 tag, no Xing frame, whole frames to the end) and
`live-aac.aac` (AAC-LC in ADTS, 44.1 kHz, stereo, 64 kbit/s, 60.02 s, 514,698 bytes). The content is a
stereo sweep with a pulse of 1 Hz (left 300 Hz up by 20 Hz a second, right 500 Hz up by 10 Hz a second),
so that every second sounds different and a gap or a repeat shows against the decoded file.

**A file as a live stream** (`live_stream.file_recording(path, burst_s, bit_rate, content_type, chunk)`):
`HTTP/1.0 200 OK`, `Content-Type` (`audio/mpeg` or `audio/aac` by the extension), `Cache-Control:
no-cache`, `Accept-Ranges: none`, `Connection: close`, no `Content-Length`; a burst of `burst_s`
seconds of audio at 1.4 MB/s (as the 1.fm server), then the bit rate in sends of half a second of audio.
The bit rate is the file's size over its audio seconds (`ffprobe` packet durations). The timeline is
computed, so every `Plan` option works on it (a link speed, pauses that shift or catch up, a loop, no
burst). Plan options added in this step: `close_at` (stop sending at that time and close the
connection: the end of a stream), `reset` (the close at `close_at` is a TCP reset: a lost connection),
`silent` (the head and then no byte). `swbtools live-serve`, `live-headless`, `live-chromium` and
`media-gui live:...` take a recording directory or a plain file as the stream (`--burst-s N` for a
file), and `--close-at`, `--reset` and `--silent`. The server notices a client that goes away while
it waits (`closed_by` `client`).

**The probe route.** A case of `tools/probes/*.json` can have `"live": {"live.mp3": {"file":
"fixtures/media/live-mp3.mp3", "burst_s": 20, "bit_rate": null, "content_type": null, "plan": {...}}}`
(needs `"http": true`): the case server serves the file at `/case-N/live.mp3` through
`LiveServer.respond` (any `GET`, any `Range` header: the same stream from its start), and the page
uses `live.mp3` as a relative URL. `plan` has `burst`, `initial_s`, `rate`, `pauses` (`[[at,
seconds], ...]`), `catch_up`, `loop`, `close_at`, `reset`, `silent`. The `__log` entry of the request has
`sent` (body bytes sent so far, also while the stream runs), `sends`, `late` (sends that the client
did not take on time: the socket's buffer was full; the entry comes when the send ends), `blocked_s` (how long
the send in progress has waited: a client that does not read; 0 between sends), `closed_by` (empty while it
runs, then `end`, `reset`, `client` or `stop`), `seconds` (the length of the connection, to now while it runs)
and `at_ms` (the wall clock time of the request, ms since 1970: `liveLog` of the page script gives it as `at`, ms
after the click). `js_timeout_s` (case, optional) sets how long a `js` query may run (default 90 s).

**The cases** (`tools/probes/live-audio.json`, the page script `tools/probes/live-audio.js`): every case
is the 1.fm page's sequence, `new Audio(url)`, `volume = 0.8`, `play()` after a click (a `click` step), with
every media event and a sample of the element every 250 ms in `window.__m` in the form of
`live_audio.page_html`, so that `live_audio.analyze` reads both. `liveRun(ms)` waits until `ms` after the
click and returns `{m: marks, log: the server's view, end}`. The cases: `burst`, `burst-aac`, `no-burst`,
`no-burst-aac`, `no-burst-lead-2s`, `pause-5-shift`, `pause-5-catchup`, `pause-40-shift`,
`pause-40-catchup`, `slow-link` (rate 0.5), `end-by-close` (rate 4: the file ends early),
`close-early` (an orderly close at 12 s), `lost-connection` (a reset at 12 s), `silent-after-head`,
`read-ahead` (a loop at 8 times the speed), `read-ahead-fast` (50 times: the server's send blocks when
the client stops reading), `loadedmetadata-threshold` (five streams that send N bytes and then nothing; at most
five, because Chromium opens six connections to a host and the log needs one), `seek`, `stop-and-play-again`,
`volume-muted`, `preload-none`, `preload-metadata`, `preload-auto-before-click`. The whole file takes about 17 minutes
(`swbtools probe tools/probes/live-audio.json --json > run1.json`; three runs in parallel are fine:
the numbers do not depend on the load). `swbtools live-analyze run1.json [--case NAME] [--events]`
prints the analysis of each case (first time of each event, `ct_rate`, stalls, buffered ahead,
`readyState`, `networkState`, `duration`, `seekable`, the server's view) and the events with their
states. The test `test_probe_live.py` runs a 4 s case in Chromium.

**Budgets** (`swbtools live-chromium RECORDING [plan options] --seconds 300`): Chromium (muted: the
headless shell runs with `--mute-audio`) plays the page of `live_audio.page_html` against the live
server; the tool samples the CPU time and the resident memory of all Chromium processes by type
(`SystemInfo.getProcessInfo`, `/proc/PID/status`) for `--idle-s` seconds before the click and every 5 s
during the run, and prints the analysis of the marks (the time from the click to the first
`playing`) and `idle` and `playing` summaries: `cpu_pct` (a share of one core, from 15 s after the
click to the end), `rss_start_mib`, `rss_end_mib`, `rss_peak_mib`, the series. swb's side:
`live-headless` and `media-gui live:playing:full:N` add `process` (`procsample.ProcessSampler`: the
swb process every 5 s: `cpu_pct`, `rss_*`, the busiest threads).

**The page in Chromium**: `swbtools replay onefm-chilloutlounge --live-route 'strm\d+\.1\.fm/=URL'`
sends the requests of the stream (that the fixture lacks) to `URL`, the address that `swbtools
live-serve DIR` prints. Chromium refuses a public page's request to the loopback address (local
network access), so the replay turns `LocalNetworkAccessChecks` off then (`browser.disable_features`).
With `--init-script tools/player/player-log.js` the log has every call and event of the element.

- **The process sampler** (`tools/swbtools/procsample.py`, works item 5 of M16 for step 4): every sample has
  the proportional set size `Pss` (`/proc/PID/smaps_rollup`; `procfs.pss_kib`) beside the resident memory.
  `summarize` (swb) and `summarize_tree` (Chromium's processes, from `live_cpu.process_table`: one CDP call
  gives the type, the CPU time, `VmRSS` and `Pss` of each process by id) add `pss_start_mib`, `pss_end_mib`,
  `pss_peak_mib`, `pss_series_mib`, the CPU of each interval between two samples as a share of one core
  (`cpu_series_pct`), and `at`: the memory at 600 and 1,800 s after the first sample (`procsample.AT_S`; a time
  that the run did not reach is `null` in `at`: a run shorter than a mark is visible in the report). A sample
  whose PSS cannot be read (`pss_kib` is `None`: no `smaps_rollup`, permission, the process has gone; in a
  tree, one process without it) is left out of `pss_series_mib` and `pss_peak_mib`, and its `pss_mib` in
  `at` is `null`. The tree has the CPU of each process as the sum of the deltas of that
  process (`cpu_pct_by_process`: `{id: [type, pct]}`, a process that starts or ends counts for the time it lived;
  `cpu_pct_procs` is their sum). `live-chromium`, `live-headless` and `media-gui live:...` print them.

### Replay offline (M16 step 3c)

**The replay is offline also for WebSockets.** `swbtools replay` answers every HTTP request from the
fixture, but the Fetch domain does not see a `WebSocket`: a page's `new WebSocket(url)` reached the real
host (four runs of the 1.fm page reached its Socket.IO server in step 1b). `browser.OFFLINE_ARGS` is now
in Chromium's arguments through one parameter, `browser.session(..., offline=True)` (`browser.chromium_args`
builds the list). Every `swbtools` path that runs Chromium on a replay (a `Replayer`) or a local server
passes it: `replay`, `reference` and `reference --js` (with and without `--js-route`), `js-survey` (all four
runs), `animation-survey` (both functions), `live` (`capture_live`), `media_cpu`, `live_cpu`
(`chromium_run`; not with `--url`, the real network) and `tools/player/player_budget.py`. A test
(`test_every_chromium_run_on_a_replay_is_offline`) fails when a `browser.session` call in a module with a
`Replayer` lacks `offline=`. The paths that load the real network on purpose do not have the switches:
`capture` and `capture-missing` (they download the page). The probe tool, the layout references and the
measure commands load local files or the probe's loopback server only and keep Chromium's default network.
The switches are `--host-resolver-rules="MAP * ~NOTFOUND , EXCLUDE 127.0.0.1 ,
EXCLUDE localhost"` (host names do not resolve), `--proxy-server=http://127.0.0.1:9` with
`--proxy-bypass-list=127.0.0.1;localhost;[::1]` (an address that needs no name, `ws://192.0.2.1`, goes to
a proxy that refuses; any other loopback address, `127.0.0.2`, too). The loopback (the live server, a
test's server) works. The WebSocket of the 1.fm page now fails with `ERR_PROXY_CONNECTION_FAILED` and
Socket.IO logs `websocket error` (twelve console errors in a run; they are not compared).
`tools/tests/test_replay_offline.py` opens sockets to a `.test` name, to `192.0.2.1`, to `127.0.0.2` (the
server listens on all addresses: it shows that the rules act) and to `127.0.0.1` in a replay: the first
three fail within 2 s with code 1006 and the server sees only the loopback request; without the switches
`127.0.0.2` connects.

### Live streams in swb (M16 step 3a)

Chromium's answers to the live probe cases are committed, and swb runs the same cases and
compares with them. Code: `tools/swbtools/live_compare.py` (the answers and the comparison),
`live_cases.py` (the swb run), `probe.py` (`probe --with-swb` for a live case); tests
`tools/tests/test_live_compare.py` (no swb, no Chromium).

- **The answers** (`tools/probes/live-audio-chromium.json`, 65 KB): for each of the 23 cases of
  `tools/probes/live-audio.json` the events in order, each with the time in ms after the click
  (the median of three Chromium runs, `t_min` and `t_max`), `readyState`, `networkState`,
  `duration`, `seekable`, `buffered` and `currentTime` at the event; `progress` and `suspend`
  once with their count; the end state, the least and the greatest `buffered` ahead of the media
  time while playing (from 1 s after the first `playing`), the rate of the media time and the
  stalls, the values that the case measures itself (a seek is its offset from the target and the
  distance moved in 3 s, so that it does not depend on the length of `buffered`), and the
  server's view. `swbtools live-answers RUN.json...` makes the file from runs of `swbtools probe
  tools/probes/live-audio.json --json` (it was made from `out/m16-s1b/chromium-b1..b3.json`,
  the runs of step 1b). Chromium's runs have the same events in the same order; the times differ
  by 1 to 32 ms.
- **`swbtools live-cases [--case NAME]... [--jobs N] [--verbose] [--swb BIN] [--out DIR]`**: runs
  the cases on the swb binary (the release build with media; `--headless --js` with the steps and
  the `--eval` of the case, **in real time**: the cases wait with timers against the live
  server's clock, so the swb run is not in virtual time (`--virtual-time` is never passed), and
  its `--timeout` is the case's `js_timeout_s`, as the eval of a case waits up to 30 to 80 s) and
  compares each with the answers; Chromium is not started. The cases run `--jobs` at a time (the
  numbers do not depend on the load; the whole file takes 17 minutes in one job, 6 minutes
  with 6). It prints, for each case, the checks that differ (all with `--verbose`) and exits 1
  when a difference is not in `DEPARTURES`. `swbtools probe tools/probes/live-audio.json
  --with-swb` does the same inside the probe run (swb's value compared with that run of
  Chromium, not the committed file; it also starts Chromium).
- **The checks** (`live_compare.compare_case`): `events` (the events without `progress` and
  `suspend`, in the same order; the differences listed), `event-times` (every matched event
  within 50 ms; 200 ms for an event before the click, the cases that make the element 6 s
  before it, because Playwright adds 50 to 140 ms to the wait), `states` (`readyState`, `networkState`, `duration`, `seekable`, `error` equal
  and `currentTime` within 0.15 s at every matched event), `buffered` (the structure: empty where
  Chromium's is, the same number of ranges, the same starts within 0.05 s; strict in every case),
  `buffered-lead` (where Chromium has 1.5 s or more ahead, swb's lead at most 0.85 s more
  (`LEAD_MORE_S`) and 0.05 s less (`LEAD_LESS_S`), and 1.4 s less at `canplaythrough`
  (`LEAD_LESS_AT`): the bounded departure of the demuxer's backlog of 2 s and the ring of 1 s,
  which count as buffered in swb; the measured extremes are in the constants), `quiet` (`progress`
  and `suspend` present as in Chromium, the first at the same time), `end` (the state after the
  run: `readyState`, `networkState`, `duration`, `seekable`, `paused`, `ended`), `buffered-ahead`
  (the range ahead of the position while playing: swb's least at most 0.05 s below Chromium's
  least, its greatest at most 0.85 s above Chromium's greatest), `stats` (the rate of the media
  time within 0.02, the number of stalls), `server` (the number of requests, each `Range` header,
  who closed the connection) and `extra` (the case's own values).
- **`DEPARTURES`** (`live_compare.py`): `(case, check)` to the reason that swb differs; there
  is no wildcard. `STATE_DEPARTURES` does the same for one field of `states` (`(case, field)`:
  `rs`, `ns`, `d`, `sk`, `er`, `ct`), so that the other fields of the case still fail on a
  difference; `END_DEPARTURES` does it for one field of the end state (`slow-link`: the end
  `readyState` is 2 or 3 as the run ends in or out of a stall). `TRUNCATE_AFTER` compares a case only up to its first event of a name (`slow-link`:
  up to the first `playing`; what follows is the stalls of a link that is slower than the media,
  compared as a count in `stats`). A listed difference is printed as `~` with its reason and does
  not fail the run; a difference that is not listed fails (`!`). The list is in the notes of ADR
  0047, "Implementation notes (M16 step 3a)". All committed answers, those of the forms too,
  are the median of three runs of Chromium (`live-answers` of three `probe --json` outputs).

### Live stream forms (M16 step 3b2)

The forms of the response that Icecast and Shoutcast servers and the CDNs in front of them send, as test
input for Chromium and swb. Report: docs/live-audio-diagnosis.md 9.12. Code: `tools/swbtools/live_stream.py`
(`file_recording`, `form_head`, `FORMS`, `chunk_frame`), `probe_cases.py` and `probe_server.py` (the route's
options), `live_cases.py` and `live_compare.py` (two files of cases and of answers); tests
`tools/tests/test_live_stream.py`, `test_probe_live.py`, `test_live_compare.py`, and in `swb-net`
`network/icy.rs`.

- **The route's options** (`live` in a case, next to `file`, `burst_s`, `bit_rate`, `plan`): `form` is the
  shape of the head, one of `http10` (the default: `HTTP/1.0 200 OK`, `Cache-Control: no-cache`,
  `Accept-Ranges: none`, `Connection: close`), `icy` (Shoutcast v1: `ICY 200 OK`, `icy-notice1`, `icy-notice2`,
  `icy-name`, `icy-genre`, `icy-url`, `icy-pub`, `icy-br` and a lower-case `content-type`, names and values
  separated by `:` without a space, no `Connection`, no `Accept-Ranges`), `icy-lf` (the same with lines that end
  in `\n` only: a test of the reader's tolerance; no source says that a server sends it), `icecast2` (Icecast
  2.4: `HTTP/1.0 200 OK`, `icy-*`, `Server: Icecast 2.4.4`, `Cache-Control: no-cache, no-store`, `Pragma:
  no-cache`, `Expires` in 1997, `Access-Control-Allow-Origin: *`), `chunked` (`HTTP/1.1 200 OK`,
  `Transfer-Encoding: chunked`: one chunk per send, the chunk of size 0 when the server ends the stream, none after
  a reset) and `close11` (`HTTP/1.1 200 OK`, `Connection: close`, no length). `content_type` `""` sends no
  `Content-Type`. `length` is a `Content-Length` to send: a number (a lie when it is larger than what the server
  sends before it closes) or `"real"` (the file's size). `accept_ranges` (`bytes`) claims ranges that the server
  does not honour: every `Range` request still gets a 200 from byte 0.
- **The cases** (`tools/probes/live-forms.json`, 38 cases, the page script of `live-audio.js`, 20 to 30 s each):
  the forms on both test streams (`icy-*`, `icecast2-*`, `chunked-*`, `close11-*`, with no burst, an end, a
  reset), the content types (`type-*`: `audio/mp3`, `application/octet-stream`, none, `text/html`, `audio/aacp`,
  `audio/x-aac`, and each codec under the other's type), the redirects (`redirect-301-*`, `redirect-302-*`, to
  the same origin and to the other port of `127.0.0.1`; a `resources` entry answers with the status and
  `Location`), the lies about the length (`length-*`: 2147483647 and 54,000,000, with an end by close and with
  `Accept-Ranges: bytes`) and the claims of ranges (`ranges-claimed-*`, one with a seek). In swb the two cases
  with a length and claimed ranges (`ranges-claimed-length-mp3`, `length-54m-ranges-mp3`) open 2.0 s after the click:
  the byte source fails the demuxer's seek to the last 128 bytes after a sample of the server's rate (ADR 0047 notes of
  step 3b2); `RUST_LOG=swb_net=debug` shows the seek and its failure in the case's `.swb.log`.
- **Runs and answers.** `swbtools live-cases` runs the cases of both case files
  (`live_cases.CASES_FILES`) and compares each with the answers of both answers files
  (`live_compare.ANSWERS_FILES`: `tools/probes/live-audio-chromium.json` and
  `tools/probes/live-forms-chromium.json`, made by `swbtools live-answers --out
  tools/probes/live-forms-chromium.json RUN1.json RUN2.json RUN3.json`; `--merge` adds the cases of later runs to
  a file). The forms file takes about 14 minutes in Chromium in one process; three processes in parallel give
  the same events.

### The station page, the routes and the offline replay (M16 step 3c)

Works item 1 of M16: the 1.fm page (`fixtures/js/onefm-chilloutlounge`, target 10) with the recorded
stream served as a live stream, in Chromium and in swb. Code: `tools/probes/onefm-states.js` (the init
script), `tools/probes/onefm-steps.json`, `tools/onefm_records.py`, `crates/net/src/route.rs`,
`crates/automation/tests/onefm.rs`; tests `tools/tests/test_onefm_records.py`,
`test_replay_offline.py`, `test_procsample.py`, `test_live_route.py`.

- **Routes in swb: `swb --replay DIR --replay-route REGEX=http://127.0.0.1:PORT/PATH`** (repeatable; needs
  `--replay`). The requests whose URL matches (the first rule decides) go to the local server, with the
  method, headers and destination of the page's request; the answer keeps the page's URL, as if the
  station had sent it. A routed request uses a fetcher of its own (own cookie jar: no page cookies are sent,
  none are stored for the page; enough for a stream); a 302 of the local server reaches the page's loader,
  which follows it through the replay, so a redirect to another host does not reach the network. Only `http:` URLs of the loopback are accepted (`127.0.0.1`, `localhost`, `[::1]`),
  so a replay cannot reach the network. It is the form of `swbtools replay --live-route` in Chromium,
  with the same text (`strm\d+\.1\.fm/=URL`; the URL starts at the first `=http`). `swbtools live-serve
  fixtures/js/onefm-live` prints the URL of the recording.
- **First view with a route: `swbtools --js-route REGEX=URL reference --js NAME` and `... compare --js
  NAME`** (a global option, before the command, repeatable). Chromium (offline, the loopback open) and
  swb (`--replay-route`) both send the stream's requests to the local server; the output goes to
  `out/js-reference-routed/` and `out/compare/js-routed-NAME/`, so that the plain references stay. The page
  makes no `Audio` before the click, so the first view equals the one without a route: 1.fm after the fix
  of step 3c below, geometry 0.9978, pixels 0.9993 (before: 0.9911 and 0.9993).
- **The test `crates/automation/tests/onefm.rs`** (`cargo test -p swb-automation --features swb-engine/media
  --test onefm`; skips without the fixture and without media; about 14 s). A server on 127.0.0.1 in the test
  serves the committed `fixtures/media/live-mp3.mp3` as a station does (the whole file at once, no length, a
  close); the page's fetcher is the replay of the fixture with `onefm-states.js` inserted and a
  `RouteFetcher` to that server. `the_first_view_equals_chromiums` (virtual time, as `compare --js`): the
  title, the hero's state, 18 landmark rectangles within 0.5 px, 95 pixel points of Chromium's screenshot,
  no console error, no request for the stream before the click. `play_stop_and_play_again_go_as_in_chromium`
  (real time: the page's clock runs at the speed of the wall clock): the groups of `onefm-steps.json` (play,
  stop, play again, stop again, each step followed by 300 ms as `replay` does it); each phase has Chromium's
  events in order (the hero's state as a string of its `aria-label`, class list and spinner, `new Audio`,
  `play()`, `play() resolved`, `pause()`, `src ""`, the media events `waiting`, `playing`, `abort`, `emptied`,
  `error`), the times in order after the click of the phase, none later than 1.5 s after the greatest time
  of Chromium's three runs (an upper bound only: a window around Chromium's times of a few tens of ms failed
  under 20 busy loops, as `just check` runs other binaries at once; the precise times are in
  `tools/onefm_records.py`'s output and the step's notes), and 15
  pixel points after the click (the hero's stop icon, the player bar); no console error; the page made four
  elements.
- **Chromium's data: `uv --directory tools run python onefm_records.py records --work DIR`** writes
  `crates/automation/tests/data/onefm-chromium.json`: three runs of `swbtools replay onefm-chilloutlounge
  --init-script tools/probes/onefm-states.js --steps tools/probes/onefm-steps.json --live-route ...` against
  a live server on the committed stream with a burst of 60 s (the file at once), reduced (the first views and
  the sequences of events must be equal in all runs; the least and the greatest time per event), and the pixel
  points of the first run's screenshots (grid points whose 7 x 7 square is one color).
- **What the page does** (Chromium and swb, the recording `fixtures/js/onefm-live` with its burst, the
  times in ms after the click): the hero button is `playStation` with the label `Play Chillout Lounge`; the click
  makes an `Audio`, calls `play()` and, in the same task, the hero becomes `pauseStation show` with the label
  `Stop Chillout Lounge`; 10 to 14 ms later the spinner (`loadingStation`, `role=progressbar`) shows and the
  element reports `waiting`; `playing` and the resolution of `play()` come at 274 ms (Chromium, 273 to 277 in
  three runs; swb 260 in one run) and the spinner goes 2 ms later; stop calls `pause()`, sets `src` to `""`
  (the old element reports `abort`, `emptied`, `error` 8 ms later), makes a new `Audio` (the page's effect makes
  one whenever the station is set; it loads as `auto` without playing) and shows `playStation` in the same
  task; play again is the same as the first click (`playing` at 252 to 257 ms; swb 260). On the committed
  stream (the test): Chromium `playing` at 59 to 68 ms and 42 to 45 ms, swb 34 to 42 ms (three runs).
### The videojs.org player (M15 step 1a)

Report: docs/player-diagnosis.md. The tools are in `tools/player/` (own
directory) and in `swbtools` (`capture --hls-all`, `replay --slow` and
`--init-eval`).

**Fixture with the whole stream** (local only, never committed):
`fixtures/js/videojs-player/` (370 entries, 337 MB; `fixtures/js/videojs`, the
fixture of the M13 and M14 tests, is unchanged). Command:

```
uv run --project tools swbtools -v capture --js --force \
  --steps tools/player/capture-steps.json --hls-all https://videojs.org/ videojs-player
```

The steps hover the timeline, click play and wait 45 s (the stream is 36 s;
the page itself fetches only part of the stream), and hover the timeline at
the end. `--hls-all` (any JavaScript capture; `tools/swbtools/hls.py`) then
fetches, in the same browser context and visit, every URI that a recorded
playlist lists and the fixture lacks: the lines that are URIs and the `URI`
attributes of `EXT-X-MAP`, `-MEDIA`, `-I-FRAME-STREAM-INF`, `-KEY`,
`-SESSION-KEY`, `-PART`, `-PRELOAD-HINT`, `-RENDITION-REPORT` and
`-SESSION-DATA` (RFC 8216 and its second edition), in playlists that these
fetches bring in too, at most 5000 URIs, with `Referer` and `Origin` of the
page. These fetches count against `--max-responses` (1000 by default with
`--steps`); a fetch that the limit refuses is reported as failed. Mux signs the URLs of each visit (`signature`, `expires` seven days ahead),
and the CDN host changes between visits (`...edgemv.mux.com`, `...fastly.mux.com`),
so the playlists and segments must come from one visit. Tests:
`tools/tests/test_hls.py` (the URIs of a playlist; a local site whose playlists
and segments only the latest visit's signature opens).

Replay: both replays match a request by method, URL with query and body hash.
Chromium's `Replayer` and swb's replay serve the whole fixture the same way (the
stored `content-type` is `video/mp4` or `audio/mp4` for a segment and
`application/vnd.apple.mpegurl` for a playlist; swb's replay answers `Range`
requests from a body, Chromium's replay does not need it: hls.js asks without
`Range`). A replay of the capture's own visit finds every request in
Chromium (0 URLs missing in all runs of the diagnosis); in swb two requests
are missing, `POST /ph/i/v0/e/` and its retry `?retry_count=1`: PostHog sends
no events in Chromium (its bot filter drops them for the headless browser; a
changed user agent and `navigator.webdriver` false did not turn it off), and
swb is not taken for a bot. A visit later than the capture asks for the same URLs: the
signatures are in the playlists, not computed by the page.

**Slow replay** (`replay --slow RULE`, repeatable;
`routing.SlowRule`, `routing.parse_slow_rule`; Chromium only):
`after=N,count=N,delay=MS,rate=BYTES,stall,match=REGEX`. Of the requests whose
URL matches REGEX the first `after` are served at once, the next `count` (all
the rest without it) get their answer `delay` ms plus body size / `rate`
seconds late, or never with `stall`; the first matching rule applies. An
answer is one piece (`Fetch.fulfillRequest` cannot stream), so hls.js sees the
whole time as the time to the first byte and measures a bandwidth from it.
`-v` logs a `slow` line per late answer; `Replayer.served` has the times.
The tool counts only the requests that are in the fixture (not the hops of a
redirect), where swb counts every request that the page starts, at its
start. A number is ASCII digits and at most a `u64`, and no answer is later
than one hour (as in swb's parser).
Test: `tools/tests/test_slow_replay.py`. For the spinner of the player:
`--slow 'count=2,delay=6000,match=/1\.m4s'` (the two segments 1, video and
audio, come 6 s late: playback stops at 3.9 s, the spinner shows 0.5 s later
and goes when the data comes; swb's side is `--replay-slow`, M15 step 6b, below). A rate rule, `--slow 'rate=600000,match=\.m4s'`,
makes hls.js change the rendition by its own choice. Do not delay by number
when a player aborts and asks again (`after=4,delay=7000` on every later `.m4s`
left hls.js in a loop of aborted init segment requests).

**Player log** (`tools/player/player-log.js`, an init script): wraps
`MediaSource`, `SourceBuffer`, `SourceBufferList`, `Worker`, `URL.createObjectURL`,
the media element, text tracks, `VTTCue`, `HTMLTrackElement`, the Fullscreen
API (also the `webkit` names) and `MediaCapabilities`, listens to the events of
the source, the buffers, the element, the tracks, the fullscreen change, the
input and the `data-*` attributes of the player, and logs every call and event
with `performance.now()` (kinds in the file's comment). Reads of the members
of the `ABSENT` list of `crates/engine/tests/media_exit.rs` that Chromium has
go through an accessor that logs the read with the calling script and returns
the real value, so `in` and `typeof` do not change. Options (a script before it,
`--init-eval 'window.__PLAYER_OPTS = {...}'`): `delete` (names to delete before
the page runs: a browser without them), `nocodecs`, `frames` (the next
presented frame after `loadeddata`, `seeked`, `playing`; a paused video
presents none in the headless shell), `traceAbsent`.
`window.__pstate()` is the state of the player (video, `data-*` of the skin,
controls, spinner, timeline preview, menu items, dialogs), `window.__plogDump()`
the log. Run a scenario of `tools/player/steps/` (idle, play-end, seek,
hover-timeline, fullscreen, keys, autohide, menus, quality, slow, short):

```
uv run --project tools swbtools replay videojs-player --animations on \
  --steps tools/player/steps/seek.json --init-script tools/player/player-log.js \
  --record "JSON.stringify({state: JSON.parse(window.__pstate()), len: window.__plog.length, dump: window.__finalDump ? JSON.parse(window.__plogDump()) : null})" \
  --out out/player/seek-1.json --console-out out/player/seek-1.console
```

The steps use the geometry of the hero at 1280 x 800 (the time slider from x
186 to 1052 at y 680, the play button at 84, 680); each scenario ends with
`{"eval": "window.__finalDump = true"}`. `python3 tools/player/plog.py show|states|same`
reads the records (`same` compares runs without times). Chromium runs with
`--mute-audio` (Playwright's default): nothing plays aloud.

**Budgets** (`tools/player/player_budget.py`, `uv run --project tools python
tools/player/player_budget.py --runs 3`): as `swbtools media-cpu` for the hero at
1280 x 720 in four phases (loaded, playing, paused, ended), with the times from
the navigation to `canplay`, from the click on play to the first presented
frame, and of two seeks (see the module comment). Run it on an idle machine.

**The same log in swb (M15 step 3c).** `swb --headless --init-script FILE` inserts the file
as an inline script at the start of the `head` of the document that the command line names
(the replay tool's `--init-script`; `crates/swb/src/init_script.rs`; the insertion is
`swb_automation::insert_init_script`, which works on the document's bytes, matches `<head`
in any case outside comments and escapes `</script` and `<!--`; the automation tests use the
same `InitScriptFetcher`). `python3
tools/player/swb_run.py run SCENARIO --out RUN.json [--real] [--extras A,B,...]` runs a
scenario of `tools/player/steps/` in a media build (`target/release/swb`, `--replay
fixtures/js/videojs-player`, JavaScript on, the capture's time as the page clock) with
`player-log.js`, and writes the records that `plog.py` reads (`show`, `states`, `same`; the
steps, `:has-text()` clicks and the waits of the groups are explained in the module comment of
`swb_run.py`; `--rust-log SPEC --err-out FILE` keeps the log of swb). It uses the virtual page
clock unless `--real` is given: the media pipelines decode in real time either way, but only
`--real` shows the races between the page and the pipelines (the first real-time runs of the
quality scenario stalled at the 2160p choice in 2 of 3 runs; step 3c). Playwright's calls take
real time between two steps, swb's take none, so the quality menu's clicks need `--extras
0,2.56,3.96,3.8,11.6` to come at the playheads of Chromium's first run (7.1, 15.6 and 24.0 s);
the clicks of Chromium's three runs themselves differ by up to 4 s at the third choice. The
Chromium runs of step 3c (`idle`, `play-end` and `quality`, three each) are in
`out/m15-f3c/` (local). To compare two runs: `python3 tools/player/plog.py same A B` (the
first difference), `expect RUN...` (the reduction that the test compares, below). To look at
hls.js's own log in both browsers, copy the fixture to another directory of `fixtures/js/`
(symbolic links to the files, a real copy of `adapter.*.js`) and change `De(t.debug||!1,` in the
copy of the adapter script to `De(!0,`: hls.js then logs through `console` (swb:
`RUST_LOG=console=debug`; Chromium: `--console-out`). The two logs, with the numbers and the
URLs taken out, show where hls.js's state differs (step 3c found the order of an audio
playlist and a `remove()` that way).

The page thread's costs: `RUST_LOG=warn,task-time=debug` logs each task of the page's
scripts that takes 1 ms or more (`trace`: all), named by its kind, the URL of a module's fetch
(its parse and compile are in that task), the garbage collections that it ran (the pause and
the live bytes), and the append tasks of the source buffers (`append of buffer N: ms, frames`).
The ignored test `crates/automation/tests/videojs_player.rs`
`the_costs_of_the_hero_on_the_page_thread` prints the numbers of the cost table of ADR 0048
(M15 step 3c): `cargo test --release --features swb/media -p swb-automation -p swb --test
videojs_player -- --ignored --nocapture` (the cost of one read of `currentTime`, `paused`,
`readyState` and `buffered`, the times to `canplay`, the first frame and the frames of 20 s,
the time of each `appendBuffer` call and the reads that the page makes).

The tests of the hero share their helpers in `crates/automation/tests/common/player.rs` (`hero`, the
reductions of the log that `plog.py` has in Python: `group_records`, `moments`, `fullscreen_events`, and the
data constants); `videojs_player.rs` has the comparisons with Chromium and their tolerances,
`m15_exit.rs` the exit test.
The pass/fail test `crates/automation/tests/videojs_player.rs` (needs `fixtures/js/videojs-player`
and the feature `media`; `just test-media`; about 40 s): the scenarios `idle`, `play-end` and
`quality` in virtual time against `data/videojs-player-chromium.json`, which is `plog.py expect`
of the first Chromium run of each: the events of the page's `video` with `readyState` and size, the
`resize` playheads (within 0.1 s), the appends and removals of each buffer and the source's
events. The steps are `data/videojs-player-steps.json` (`python3 tools/player/swb_run.py
steps-data --out FILE`; `tools/tests/test_swb_run.py` tests the converter). New Chromium data:
run each scenario three times with the command above (`--out out/m15-f3c/chromium-SCENARIO-N.json`),
check them with `plog.py same` and `expect`, then `python3 tools/player/plog.py data
out/m15-f3c --also out/m15-f4b --out crates/automation/tests/data/videojs-player-chromium.json` (the
first run of each scenario; `--also` names the directories of scenarios that the first lacks).

**The storyboard thumbnails (M15 step 4b).** The test `the_time_slider_shows_the_storyboard_thumbnails`
runs the groups of `tools/player/steps/hover-timeline.json` (the pointer into the player, at 25, 50
and 95 % of the time slider, at 0 %, and out) and compares, after each group, the popup
`div.media-slider-thumbnail` (rectangle within 1 px, opacity), the `transform` of
`img.media-slider-thumbnail-image`, the label of the slider and the preview's `data-*` with
`data/videojs-player-thumbnails.json` (`python3 tools/player/plog.py thumbs RUN.json`), and the
events of the video with the scenario's entry of the Chromium data. The reference run is Chromium
with picture-in-picture deleted (`--init-eval 'window.__PLAYER_OPTS = {delete:
["requestPictureInPicture", "pictureInPictureEnabled"]}'`,
`out/m15-f4b/chromium-hover-timeline-nopip-N.json`, three runs that agree; M15 step 5 regenerated
the data from them): swb reports picture-in-picture unavailable and, since step 5, has the
Fullscreen API, so the skin renders the fullscreen button and no picture-in-picture button. The
time slider was 936.6 px wide before step 5 (neither button; the pointer at 25 % gave 0:16 and
0:31); with the fullscreen button the same pointer gives 0:17 and 0:32, and with both buttons
(Chromium's own run, `chromium-hover-timeline-N.json`) the slider is 866 px and the pointer gives
0:17 and 0:34. `plog.py data` takes the events of the scenario from the first plain run.

**Fullscreen (M15 step 5).** Tests, in the order of the scope of ADR 0048 section 10:

- `crates/engine/tests/fullscreen_api.rs` (default build) runs the 17 cases of
  `tools/probes/fullscreen-api.json` (answers in `tests/data/fullscreen-api.json`: three equal
  runs) and the four cases of `tools/probes/fullscreen-focus.json` (Chromium blurs the focused
  element that is outside the fullscreen element, `focus()` outside does nothing and Tab stays in
  the element; `tests/data/fullscreen-focus.json`), in virtual time. One `evaluate` is one user
  activation (`set_evaluation_activation`), as in the probe tool; the `real-*` cases click and
  press keys. Departures, each with its reason in the test: `pictureInPictureEnabled` and the
  other picture-in-picture names (swb reports it unavailable), `screen.orientation.lock` (not in
  swb), `outerWidth` and `outerHeight` during fullscreen (headless Chromium makes them 800 x 600),
  and `visualViewport` (swb has none: a stand-in with the viewport's size). A `pixels` row compares
  a screenshot of the viewport within 2 per channel.
- The same file runs the nine cases of `tools/probes/fullscreen-frames.json` (review round;
  `tests/data/fullscreen-frames.json`, three equal runs, through the simulated case server because
  `frame-navigates-src` has `resources`): one activation for the whole frame tree (a request in a
  frame and one in its parent in one task, in both orders: the second rejects, its
  `fullscreenerror` comes before the other's `fullscreenchange` and sees the old state, and
  `navigator.userActivation.isActive` is false in both windows at once), a frame that navigates
  (`srcdoc`, `src`) or is removed while fullscreen (the parent leaves fullscreen with a
  `fullscreenchange` at the `iframe`, or at the document for a removal; the new document gets none;
  `exitFullscreen()` then rejects), a modal `dialog` and two fullscreen levels (clicks, focus,
  Tab, `exitFullscreen()` pops one level, Escape), and the event names of an element that
  `webkitRequestFullscreen()` made fullscreen (the `webkit` names only, also at its removal).
  `DEPARTURES` of that file: the focus fixup after a dialog closes (see the ADR notes).
- The same file with the feature `media` runs the four cases of `tools/probes/fullscreen-controls.json`
  (`tests/data/fullscreen-controls.json`, three equal runs): a click on the fullscreen button of
  `<video controls>` in a 400 x 300 viewport requests fullscreen for the video (the controls then
  fill the viewport: nine pixels of a flat video, the gradient and two icons within 2 per
  channel), a second click leaves, a click before the metadata does nothing, and the exit icon's
  pixels (`exit-icon-pixels`, as a lit or unlit mask).
- `crates/engine/tests/fullscreen_hostile.rs`: requests in a loop with an activation each, a stack of
  300 levels (capped at 256) and the removal of its root, a request from a `fullscreenchange`
  handler, an exit while a request waits, Escape (`exit_fullscreen_fully`) while 256 requests wait
  (all 257 promises reject), a fullscreen frame that navigates or is removed (`Page::is_fullscreen`
  turns false), and `requestFullscreen()` on nodes of a document without a
  browsing context. The unit tests are in `swb_dom` (`top_layer/fullscreen.rs`), `swb_engine`
  (`document/fullscreen.rs`, `page/fullscreen.rs`, `frames/tests.rs`: the transient activation in
  page time and its consumption) and `swb_style` (`cascade/fullscreen_tests.rs`).
- `crates/automation/tests/videojs_player.rs` `the_fullscreen_scenario_gives_chromiums_states`
  (the feature `media` and the fixture) runs `tools/player/steps/fullscreen.json` and compares after each
  group the fullscreen element, the skin's `data-*` and the Fullscreen API's calls and events with the
  label changes of the button (`python3 tools/player/plog.py fullscreen RUN.json`) with
  `data/videojs-player-fullscreen.json`. Chromium runs, three plain and three with the
  picture-in-picture names deleted (`out/m15-f5/chromium-fullscreen[-nopip]-N.json`, the replay
  command of "Player log" with `--steps tools/player/steps/fullscreen.json`), agree; the data is the
  `nopip` run, as swb reports no picture-in-picture. `python3 tools/player/swb_run.py run
  fullscreen --out RUN.json` gives the groups of swb, which equal Chromium's.
- The GUI (the window in fullscreen with Escape) is not in a test: it needs a display. The check is a
  run on Xvfb `:77` with the release binary and a page whose button requests fullscreen (real X
  events through XTEST): the click shows the page over the whole window (no toolbar, the viewport
  1280 x 900 instead of 1280 x 860, `resize` and `fullscreenchange` in the page), the notice "Press
  Esc to exit full screen" is a dark pill at the top center for 4 s (a screenshot,
  `out/m15-f5/gui-notice.png`; the pixel at (540, 32) is dark at 1 s and not at 5 s), Ctrl+L and a
  letter reach the page as `keydown` (no address field in fullscreen), Escape leaves (viewport
  1280 x 860, the toolbar back, the page sees neither the key press, nor its repeats when the key is
  held, nor its release), a second entry shows the notice again, and a second Escape outside
  fullscreen stops the load as before. Unit tests: `gui/compose.rs`
  `the_fullscreen_notice_shows_and_goes_away` (drawn in a fullscreen frame, centered at the top, gone
  after `set_notice(false)` with the page's pixels back). Xvfb has no window manager, so the
  window keeps its size and the desktop's own exit from fullscreen cannot be tried there.

**Keys, auto-hide, seek and menus (M15 step 6a).** The scenarios `keys`, `autohide`, `seek` and
`menus` of `tools/player/steps/` (the groups of the works items 2, 5 and 6 of M15, `docs/milestone-records.md`) run in
Chromium three times with the picture-in-picture names deleted (`nopip`, as in step 5) and three
times plain (`out/m15-f6a/chromium-SCENARIO[-nopip]-N.json`, the replay command of "Player log"
with `--init-script tools/player/player-log.js` and, for `nopip`, `--init-eval 'window.__PLAYER_OPTS =
{delete: ["requestPictureInPicture", "pictureInPictureEnabled"]}'`). `python3 tools/player/plog.py
same [--loose] RUN...` checks the runs equal; `--loose` also ignores the `cuechange` events and the
targets of `currentTime` writes, which follow the real time of a run. The three plain and the three
`nopip` runs of `autohide`, `seek` and `menus` are equal without it. The three plain runs of `keys`
are equal with it, and the three `nopip` runs are equal with it except that the `resize` of the
key `0` has `readyState` 1 in the first run and 4 in the others (the event comes in the same place;
the state changes at the same moment as it, in Chromium's race). `python3 tools/player/plog.py groups
RUN.json [--out FILE]` reduces a run to what each step group did (`player_groups`): the video's
state, its events (`resize` only in a group with a seek: elsewhere it follows the playhead's passing
3.96 s, and the group of that follows the real time of the run), the attribute changes of the player
as `ELEMENT NAME=VALUE` (the labels that follow the time, the generated ids and the tools' own mark
`data-swbpick` left out), the changes of `data-user-active` with the delay after the last input, the
places that the page seeked to, the skin, the open popovers, `aria-expanded`, the menu items, the
focus. The files `crates/automation/tests/data/videojs-player-{keys,autohide,seek,menus}.json` are
`plog.py groups` of the first `nopip` run of each. `__pstate()` has `active`, `popovers`, `expanded`
and `pressed` for this.

Playwright's calls take real time that swb's steps do not (0.3 to 0.7 s per step in these runs, 3 s
for a drag). The steps for swb (`crates/automation/tests/data/videojs-player-groups-steps.json`,
`python3 tools/player/swb_run.py group-steps-data --out FILE`) therefore end each group with that
time as a wait (`GROUP_EXTRAS` in `swb_run.py`, from `python3 tools/player/swb_run.py extras SCENARIO
RUN.json`, which takes the time between two records minus the waits of the group; `--extras-after`
puts them at the group's end; the first group of `keys` is set by hand, because the real time of the
click comes before the video plays). The scenario `autohide` waits 3 s and 4 s (not 1.5 s and 7 s):
the hide must fall inside the group in both browsers, and the video must not reach its end.

Four tests of `crates/automation/tests/videojs_player.rs` (the feature `media` and the fixture),
each with the departures in its comment:

- `the_keyboard_shortcuts_give_chromiums_states`: 28 groups (Space and `k`, `m`, the arrows, `l` and
  `j`, the digits, Home and End, `>` and `<`, `c`, `i`, `f`, Escape, `k` with the focus on the body,
  Space and Enter on the play button). The playhead is compared as a jump (10 s) or a place (digits,
  Home, End), not as time: Chromium's seek takes 24 to 400 ms of decode time that swb's virtual clock
  does not count.
- `the_controls_hide_two_seconds_after_the_last_input`: 12 groups; each hide 2000 ms after the last
  input (Chromium 2001 to 2025), each show within 50 ms. The page runs 1.5 s before the first step
  (Chromium's scripts run 0.3 s into the load, so its controls hide at 2.3 s; swb's at 2.0 s).
- `the_time_slider_and_the_play_button_give_chromiums_states`: a click and a drag on the time slider,
  pause and play by the button and by a click on the video; compares the places that the page seeks
  to (17.2 s, 16.2 and 25.1 s, 3.6 s) and the slider's `data-*`.
- `the_settings_menu_and_the_mute_button_give_chromiums_states`: the mute button and its volume
  slider, the Settings popover, its Quality and Speed submenus, Escape. Departure: the
  `data-highlighted="pointer"` that the page sets when content comes under the still pointer.

Engine tests: `crates/engine/tests/pointer_capture.rs` (the seven cases of
`tools/probes/pointer-capture.json`, answers in `tests/data/pointer-capture.json`, three equal
Chromium runs: a capture on the pressed element and on its ancestor, the events around
`gotpointercapture` and `lostpointercapture`, the click target, the errors and messages of the three
methods, a removed capture target, a request in a `pointerup` listener (no effect), a capture with a
drag and a release over an `iframe` (the events stay at the capture target); a capture in a frame
document's own press is not measured against Chromium),
`crates/engine/tests/pointer_capture_hostile.rs` (100,000 calls
in one handler, a new target with a removal at each of 300 presses, a target that leaves while the
button is held, handlers that ask for the capture again, the release of a press on a default control
and a release that finds no element, which end a pending capture), `crates/engine/tests/player_input.rs` (the
five cases of `tools/probes/player-focus.json`: `focus()` in the animation frame after the content
became rendered), `crates/media/tests/feed_switch.rs`
`a_seek_to_a_frame_of_another_size_reports_the_resize_before_the_end_of_the_seek`.

The probe tool runs Chromium with animations off, so the probe cases cannot test what a transition
does to `:hover` or to the events under a still pointer: the replay tool (`--animations on`) can,
on the hero only (backlog).

**The GUI (M15 step 6a).** Not in a test (it needs a display): a run on Xvfb `:77` with the release
media binary (`swb --remote-port 0 --js --replay fixtures/js/videojs-player https://videojs.org/`,
real X events through XTEST; the script of the step is in the notes of the step) clicks the play
button, then presses `k`, `m`, ArrowRight, `f` and Escape, and rests the pointer: the video plays,
`k` pauses and plays, `m` mutes, ArrowRight seeks 10 s (6.8 to 17.5 s), `f` makes the window fullscreen
(the viewport 1280 x 900) and Escape leaves it (860), the controls hide (opacity 0) about 2 s after the
last move and come back (opacity 1) on a move (screenshots `out/m15-f6a/gui-player-*.png`). Xvfb has no
window manager, so the window gets no keyboard focus: the script gives it the focus with
`XSetInputFocus`, as a window manager does; without it no key reaches the page.

**The slow replay, the spinner and the quality menu (M15 step 6b).** swb's slow replay is
`swb --replay DIR --replay-slow RULE` (repeatable; the text of the Chromium tool's `--slow`, see "Slow
replay" above; `swb_net::slow`, ADR 0048 "Implementation notes (M15 step 6b)"): the answers to the
matching requests are late in page time, with the virtual clock (`--virtual-time`, the automation tests,
`swb_run.py`) as well as in real time (the window). The delay is 6 s of the page's clock and no real time in
virtual time; the page thread never sleeps. Media files (`<video src>`, `Loader::open_media`) and CORS
preflights are not delayed. The rule parsers of the two tools read the same examples
(`crates/net/tests/data/slow-rules.json`: the rule text and, for each example, what its pattern finds in
some URLs, and the edge cases: non-ASCII digits, a number above `u64`, the clamp of `delay` to one hour,
`count=0`, `stall=1`, a repeated key; `tools/tests/test_slow_replay.py` and `swb_net::slow`'s test read it).
One difference stays: the Python tool counts only the requests that are in the fixture (not redirect hops),
swb counts every request that the page starts, at its start. Tests:
`crates/net/src/slow.rs` and `loader.rs` (the rules, the loader's mark and count, the count of cancel calls),
`crates/net/src/fixture/tests.rs` (the recording wrappers pass the rules on),
`crates/engine/tests/slow_replay.rs` (the delay in page time, in virtual and in real time, by `after`,
`count`, `rate`, `stall`, with a timer between, with a late script that delays `load`, a late frame
document and a late script of a frame; the late completion of a request that `xhr.abort()`, an
`AbortController`, a navigation or `Page::stop` cancelled does not move the clock, and aborted stalled
requests do not keep their responses: 12 waves of 6 x 4 MiB would exhaust the 256 MiB budget of the
document's fetches). `window.stop()` is not implemented in swb's script runtime (backlog).

The scenarios `slow` (the rule `count=2,delay=6000,match=/1\.m4s`: the two requests for segment 1 are 6 s
late) and `quality` (the four choices of the Settings menu) of `tools/player/steps/` ran in Chromium three
times without picture-in-picture and three times plain (`out/m15-f6b/chromium-SCENARIO[-nopip]-N.json`; the
replay command of "Player log" with `--slow 'count=2,delay=6000,match=/1\.m4s'` for `slow`). The first
page load of a `slow` run waits for the late request of the load (record 0 at 7.9 s of page time, not 1.9 s),
so swb's test runs 7.8 s before its first step. `python3 tools/player/plog.py same --loose` compares runs
(the order of an audio and a video call that fall in the same ms differs between Chromium's runs: use `expect`
or `moments`), `groups --media RUN.json` adds to the group record of step 6a the calls on the source and its
buffers in the group (`media`: `video`, `audio` and `source` lists), the spinner's `data-visible`,
opacity and visibility (`buffering`) and the frame size (`size`), and `moments RUN.json` gives the timeline
since the first click on play: the playback events with their times, playheads, `readyState` and sizes, the
changes of the spinner, the appends and removals with their times, the source's calls, the `resize`
playheads and the media requests of the resource timing (`requests`: the delays of the replay show here;
swb has no resource timing for `XMLHttpRequest`). `swb_run.py --slow RULE` passes a rule to swb;
`--extras` takes `B/A` for a group (seconds to wait before and after it: the quality menu's
clicks wait 2 s before the click on an item for Playwright's calls in Chromium, and the end of a group
waits for the calls after it). The extras come from `python3 tools/player/swb_run.py extras SCENARIO
RUN.json` and the click times (`GROUP_EXTRAS`).

Data (`crates/automation/tests/data/`), each from the first run without picture-in-picture:
`videojs-player-slow.json` and `videojs-player-quality.json` are `plog.py groups --media` of
`chromium-slow-nopip-1.json` and `chromium-quality-nopip-1.json`, `videojs-player-slow-moments.json` is
`plog.py moments` of the first, `videojs-player-groups-steps.json` is `swb_run.py group-steps-data` (the
steps of all six group scenarios), `mse-lifecycle.json` (the new case `reopen-ended`) is `swbtools probe
--json tools/probes/mse-lifecycle.json`, three equal runs. Tests in `videojs_player.rs`:

- `a_slow_replay_stalls_the_hero_and_shows_the_spinner`: the 17 groups of `slow` (the video, its events and
  size, the attribute changes, the spinner, the calls on the source and its buffers) and the timeline
  against `videojs-player-slow-moments.json`: `waiting` at the playhead 3.9 s with `readyState` 2, the spinner
  0.5 s after it and off in the ms of `playing`, hls.js's own levels (720p, 360p over the same range, 540p,
  720p) and the `resize` playheads (3.97, 7.95, 11.95, 15.95 s). Departures, each in the test with its
  reason: the times of the events that depend on the media clock (Chromium's starts 70 to 90 ms after
  `playing`) and on the answer (Chromium's comes 48 to 59 ms after the delay): swb's are 130 ms earlier to 20
  ms later; the playhead and the place of `resize` after the stall; `endOfStream()` 4 s earlier in swb (hls.js's
  audio track switch and the 100 ms ticks, see the ADR); the Replay button's tooltip 0.8 s later (in five
  of Chromium's six runs; one has it at 1.5 s, as swb).
- `without_a_slow_rule_the_same_scenario_does_not_stall`: the same steps without the rule: no `waiting`, no
  spinner, 720p from segment 1.
- `the_quality_menu_gives_chromiums_states_after_each_choice`: the 6 groups of `quality` with the clicks at
  Chromium's playheads: the `remove()` calls, the reopening, `duration`, the init segments and segments,
  `endOfStream()` and the frame size after each choice (1080p, 360p, 2160p, Auto), no `waiting`, no spinner.
  Departures: the audio segment that Chromium appends after 360p; the auto-hide state at the end of the
  groups of 1080p, 360p and 2160p, where only the skin's `data-controls-visible` and the controls'
  opacity are left out (the rest of `skin` and the controls' `visibility` are compared: `Compare::
  controls_faded_in`); the playhead 0.08 s ahead.

Each of the first and the third fails when its feature goes: the slow test with late completions that are due
at once (the first stall never comes), the quality test with `reopen` of the ended source disabled (no
`sourceopen`, no `duration`, no `endOfStream()` after a choice).

hls.js's own log of a scenario in both browsers (step 3c's method) with the end-of-stream checks: copy the
fixture to `fixtures/js/videojs-player-dbg/` (links to the files, a real copy of the adapter script with `De(t.debug||!1,`
changed to `De(!0,` and, for the debug of step 6b, two `console.log` lines in `_streamEnded` and
`checkFragmentChanged`), run `swbtools replay videojs-player-dbg ... --console-out FILE` and `swb_run.py run
SCENARIO --fixture videojs-player-dbg --rust-log 'warn,console=debug' --err-out FILE`. The audio
controller's `switchingTrack` showed why Chromium's `endOfStream()` comes 4 s later (ADR 0048).

**The GUI (M15 step 6b).** Xvfb `:77`, the release media binary with `--remote-port 0 --no-audio-output
--js --replay fixtures/js/videojs-player --replay-slow 'count=2,delay=6000,match=/1\.m4s'` (the window with the
automation port plays no sound), real X events through XTEST (the script is in the notes of the step): after the
load and 8 s (the late request of the load) a click on play, the stall at 3.89 s (`readyState` 2), the
spinner's `data-visible` and a ring at the middle of the video 0.5 s later (screenshot
`out/m15-f6b/gui-slow-2-stalled-spinner.png`), the end of the stall at 6.0 s, then Settings, Quality and 360p
by clicks at the playhead 12.2 s: 960 x 540 until 15.96 s, then 640 x 360.

### The YouTube watch page (M20 step 1a)

Target 14, `https://www.youtube.com/watch?v=9RKrSF9d2SE` (logged out). Captured on
2026-12-09 from Croatia (the page shows `HR` and the consent dialog of the EU).

**Fixtures.**

- `fixtures/pages/youtube-watch` (JavaScript off; committed; 22 entries, 14 MB: the HTML of 1.7 MB, the
  two style sheets of the app and the player, and the hidden sign-in iframe's pages of
  `accounts.google.com`, 3.5 MB of HTML). Command: `capture`, `substitute`, `reference`, `compare`
  (geometry 1.0000, pixels 0.995). The watch page's HTML holds the machine's public IP address more
  than 100 times (`remoteHost`, `ip=` in the stream URLs). Replace it by `0.0.0.0` before a commit, and
  run the replacement again after every new capture or `capture-missing`:

  ```
  uv run --project tools python -I -c '
  import sys; from pathlib import Path; from swbtools.manifest import Fixture
  fx = Fixture(Path(sys.argv[1])); old = sys.argv[2].encode()
  for e in list(fx.entries.values()):
      b = fx.read_body(e)
      if old in b:
          fx.record(e.method, e.url, e.status, list(e.headers), b.replace(old, b"0.0.0.0"), None)
  fx.save()
  for u in fx.unused_files(): u.unlink()
  ' fixtures/pages/youtube-watch PUBLIC_IP
  ```

  Then check the fixture: `rg -a -o '\b([0-9]{1,3}\.){3}[0-9]{1,3}\b' fixtures/pages/youtube-watch` may
  find only `0.0.0.0` and the browser version `148.0.0.0`. Do the same check for IPv6 addresses.
- `fixtures/js/youtube-watch` (JavaScript on; local, never committed; 273 entries, 26 MB, 266 body files; it
  holds the IP address too). The command (five live visits in all, three of them for the selectors and the
  POST handling below):

  ```
  uv run --project tools swbtools -v capture --js --force --no-writes \
    --allow-write '^POST https://www\.youtube\.com/(youtubei/v1/(next|browse|guide|search|share/get_share_panel|get_transcript)\b|upgrade_visitor_cookie)' \
    --body-ignore 'youtube\.com/youtubei/v1/=adSignalsInfo' \
    --steps tools/probes/youtube-capture-steps.json \
    https://www.youtube.com/watch?v=9RKrSF9d2SE youtube-watch
  ```

  The steps (`tools/probes/youtube-capture-steps.json`, ten groups): "Reject all" in the consent dialog, the
  description open and closed, three wheel notches that load the comments and more of the related
  list, back to the top, the "More actions" menu, the share dialog, the search box with `web browser`
  typed (suggestions), the guide menu, a hover over a related thumbnail (the moving preview). Each group
  ends with the state closed again. The capture holds no video: the `videoplayback` requests are `POST`
  requests (not in the allow list: blocked), so `rr*.googlevideo.com` has no entry (the fixture has no
  `.mp4`/`.webm` body; M21 needs a capture of its own).
  `replay youtube-watch --steps tools/probes/youtube-capture-steps.json` runs the same groups in Chromium
  (all of them work; 0 URLs of the page's data are missing).

**POST requests.** The page's reads are `POST` requests to `youtubei/v1/*` with a JSON body (gzip-compressed
by `CompressionStream` in Chromium: the body starts with the gzip magic bytes). `--no-writes` blocks every
`POST`, so the capture needs `--allow-write REGEX` (M20 step 1a; repeatable; matched against `METHOD URL`
with `re.search`): the allowed requests are fetched and recorded as usual. The allow list above admits
the queries that return data (`next`: comments and the related list, `guide`, `share/get_share_panel`) and
the cookie `POST` of "Reject all" (`upgrade_visitor_cookie?eom=1`, which sets the visitor's consent cookie
and closes the dialog). Blocked: `log_event`, `api/stats/*`, `att/log`, `api/jnn/v1/GenerateIT`,
`consent.youtube.com/save` (the dialog works without it) and `videoplayback`. Two tool errors showed up:

- `Recorder` sent the body of a `POST` to the server as a string; Playwright encodes a string again as
  JSON when the `Content-Type` is `application/json`, and the server answered 400 ("Root element must
  be a message"). The body goes as bytes now (`tools/tests/test_capture_steps.py`).
- The body of a `next` request holds `context.adSignalsInfo.params` with a time stamp (`dt`, the
  page's start time), so the request body hash of each visit differs, and `next` has several bodies (four
  entries): the replay found none. `fixture.json` can carry `request_body_ignore`
  (`[{"url": REGEX, "keys": [NAME, ...]}]`; `capture --body-ignore 'REGEX=NAME,NAME'`): for a request whose
  URL matches, the hash is the hash of the body without the JSON members `NAME` (any depth; a
  gzip body is decompressed first; a body that is not JSON keeps its plain hash). Chromium's replay and the
  recorders (`manifest.Fixture.body_hash`) apply it. swb's `ReplayFetcher` applies it since M20 step 6a (before,
  the `next` requests of the comments and of the related list found no entry in swb); `RecordingFetcher`
  and `ExtendingFetcher` still record the plain hash. A `POST` URL with one
  entry (`guide`, `share/get_share_panel`, `upgrade_visitor_cookie`) matches any body in both replays.
  A rule that matches a URL hashes the canonical JSON text (sorted keys) also when the body has none of
  the named members, so a new rule in the `fixture.json` of an old fixture changes the hashes of the
  requests that it matches: capture those entries again. Tests: `tools/tests/test_body_ignore.py`.

**The `request_body_ignore` rule** (M20 step 6a). Defined once, here; two implementations, one test file.
For a request whose URL (without the fragment) matches the rule's pattern, the request body hash is the
first 16 hex digits of the SHA-256 of:

1. the body, decompressed if it starts with the gzip bytes `1f 8b` (all members; zero bytes after a member
   are skipped, as Python's `gzip` module does; a decompressed size over 16 MiB, or any gzip error, ends
   the rule); a plain body of more than 16 MiB ends the rule too;
2. read as UTF-8 (a leading byte order mark is skipped) and as JSON in Python's `json.loads` sense (`NaN`,
   `Infinity` and `-Infinity` are numbers, the last of equal member names wins, a lone surrogate escape
   stays; an integer of more than 4300 digits and containers nested more than 512 deep are errors; the
   4300-digit limit is that of Python 3.11 and later, and the tools require Python 3.13);
3. without the members named in `keys`, at any depth;
4. written as Python's `json.dumps(value, sort_keys=True)` (`", "` and `": "`, members in code point order,
   non-ASCII as lowercase `\uXXXX` escapes with surrogate pairs, floats as `repr`).

A body that is not read (not UTF-8, not JSON, damaged or too large gzip, too deep) keeps its plain hash, and
so does a body whose URL matches no rule; with several matching rules the first that reads the body
decides. The pattern is a Python regular expression in the tool (`re.search`) and an ECMAScript one in swb
(the engine's `swb-js-regexp`, as the routes' patterns); a rule uses only the syntax that both read the
same way. Python reference: `manifest.BodyIgnore.normalize`; swb: `crates/net/src/fixture/body_hash.rs`.
Shared vectors: `crates/net/testdata/body_ignore_vectors.json` (the rule, and cases with a body as text,
hex, `nest` (arrays nested N deep) or `digits` (an integer of N digits), `gzip` (the test compresses
the body), the expected `hash` and whether the rule reads it); `tools/tests/test_body_ignore.py` and
`fixture::body_hash::tests` both read it. A new case goes in the file with the hash that the Python side
gives; the Rust test must then agree. Not shared: the 16 MiB bound (a test of each side: a gzip bomb and a
plain body over the bound have the plain hash), UTF-16 and UTF-32 bodies (Python's `json.loads` of bytes
would read them; both sides read UTF-8 only).

**The replays.** `reference --js youtube-watch` shows the consent dialog in the first viewport (the dialog
appears at the load, before any script wait). `compare --js youtube-watch` at the start: geometry 0.0000,
pixels 0.323, 3326 elements missing (swb's app does not start). With the stand-in `CDATASection`
for swb before M20 step 2 (`--init-script tools/probes/youtube-cdata-stub.js`):
`swb --headless --js --replay fixtures/js/youtube-watch --test-fonts --now MS --virtual-time --settle-ms 1500
--init-script ...`. A script evaluation (`--eval`) fails after the runtime is dropped
("the scripts of the document were stopped"); `--dump-dom` and `--screenshot` still work.

**Chromium's facts** (headless, the replay; details in the notes of the step):

- Consent: a lightbox (`ytd-consent-bump-v2-lightbox`) shows at the load (700 px wide, centered, over a dimmed
  page) with "Reject all", "Accept all" and "More options". "Reject all" sends `POST
  /upgrade_visitor_cookie?eom=1` and the dialog goes within 2.5 s. Without the click it stays (observed for
  the 64 s of the heap run) and covers the page (the first `compare --js` view). The click also starts
  a `POST consent.youtube.com/save`, which the capture blocks. The selectors: `ytd-consent-bump-v2-lightbox button[aria-label^="Reject the use"]`.
- Frames: three `iframe` elements: `passive_signin` (hidden, `display: none`; loads
  `accounts.google.com/ServiceLogin?...passive=true`, which redirects to the 860 KB sign-in page with its
  `_/bscframe`: **yes, Chromium loads the sign-in page**), `#chatframe` (empty, 0 x 0) and an `about:blank`
  (hidden).
- Images: 40 thumbnails of the related list are AVIF although the URLs end in
  `.jpg` (`i.ytimg.com/vi/ID/hqdefault.jpg?sqp=...`, `image/avif`, `ftypavif`); a plain `curl` with swb's
  image `Accept` header (`image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8`, no AVIF) also got
  `image/avif` for two of them (11550 and 13328 bytes): swb gets AVIF from the live server whatever it
  sends. Other images: the poster `vi_webp/ID/maxresdefault.webp` (WebP, 92 KB), four WebP storyboard
  files, one animated WebP (the hover preview `an_webp/ID/mqdefault_6s.webp`), 34 JPEG avatars
  (`yt3.ggpht.com/...=s48|s88-c-k-c0x00ffffff-no-rj`), one JPEG (`hqdefault.jpg`), 120 SVG icons
  (`fonts.gstatic.com/s/i/youtube_*_experimental/...`, `www.gstatic.com/youtube/img/icons/...`), a PNG logo
  and four PNG emoji. The first view shows: the poster, about 6 related thumbnails, the avatars.
- Lottie (`lottie-light.js`): the SVG renderer (`loadAnimation` without `renderer`, `autoplay: false`,
  `loop: false`), two `lottie-component` hosts behind the Subscribe button (94 x 50 px, one `svg` of 180 x 96
  each, 26 and 55 elements: `defs`, `clipPath`, `rect`, `g`, `path`, `linearGradient`, `stop`, `mask`,
  `use`). Nothing plays at the load or after a click on Subscribe (logged out). No canvas is in the DOM.
  `getContext` calls: two feature tests (`2d`, by `lottie-light.js` at 1 x 1 and by `kevlar_base` at 300 x
  150) and one `webgl` (the attestation script `www.google.com/js/th/*.js`).
- Script heap (`replay --animations on --chromium-arg=--enable-precise-memory-info`; the records have the
  page time): `usedJSHeapSize` 109 MB at 4.8 s, 119 MB at 9.3 s, 105 MB at 19.3 s, 101 MB at 64.3 s (total
  171 to 175 MB, then 110 MB; the limit 4 GB). Without the flag the value is rounded to about 21.7 and 44.7 MB
  (the "20 MB" of the survey): the real heap of the page is 100 to 120 MB.
- The player area before playback: the poster, a play button and the control bar (play, volume,
  `0:00 / 19:38`, the chapter title, autoplay switch, subtitles, settings, miniplayer, full screen); no error.
  The replay has no video, and the autoplay does not start.
- The page's own `qoe` request in swb reports `error=...html5.missingapi::nocodecs.1;a6s.0`.

**The page's states in Chromium on the replay.** All work: the description (`#expand`, `#collapse` of
`ytd-watch-metadata #description-inline-expander`; `is-expanded`), the comments after three notches (20 to
32 comments, the related list from 20 to 40; the 39 comments title), the "More actions" menu (one item,
"Report"; `tp-yt-iron-dropdown`), the share dialog (`tp-yt-paper-dialog`, 470 px; the `get_share_panel`
POST), the search suggestions (14 for `web browser`; the GET `www.youtube.com/complete/search?...&q=TEXT`
is in the fixture for the prefixes of that text only; the three thumbnails of the suggestions, `encrypted-tbn*.gstatic.com`,
are missing), the guide menu (`tp-yt-app-drawer` `opened`; the `guide` POST), the hover preview over a related
thumbnail. There are **no chips of the related list** in this logged-out page (0 `yt-chip-cloud-chip-renderer`;
the two `chip-shape` elements, "Chapters" and "Transcript", are in the closed engagement panel). These
need the live network: the search suggestions for a text other than `web browser`, the replies of the
comments and the sort menu (the fixture does not have them).

### The XML parser of `DOMParser` (ADR 0182)

`tools/probes/dom-xml-parser.json` (four cases, 160 `js` rows; answers
`crates/engine/tests/data/dom-xml-parser.json`, Chrome 159 on macOS, compact; test
`crates/engine/tests/dom_xml_parser.rs`). Each case has a prelude with the helpers `D` (the tree of a node as
one string: elements with their namespaces and attributes, `T` text, `C` CDATA section, `#` comment, `PI`,
`DT`), `X` (the tree of a text, or `ERROR`) and `R` (the line and the column of the `parsererror` report and
the tree with the report replaced by the comment `PE`; empty text nodes are left out, because Chrome keeps one
where it lost the text before an error).

- `trees` (49 rows): well-formed documents (white space, attribute value normalization, line ends, CDATA
  sections, comments, processing instructions, the XML declaration, the document type with and without an
  internal subset, the entities of HTML with the public identifiers of XHTML), the document (`XMLDocument`,
  `contentType`, `URL`, `xmlVersion`, `readyState`), the element interfaces by namespace, XHTML documents
  (`title`, `body`, `getElementById`, names keep their case), templates, and the XMP metadata that the
  `UltraHDRLoader` of three.js reads (`getElementsByTagName('rdf:Description')`,
  `getAttribute('hdrgm:Version')`).
- `namespaces` (30 rows): default and prefixed namespaces with their scope, `xml:` and `xmlns:` attributes,
  and the errors of Namespaces in XML.
- `errors` (75 rows): the two forms of the error document, and the line, the column and the kept nodes for
  about 70 texts that are not well-formed.
- `limits` (6 rows): entities of another resource (nothing is loaded), 6,000 and 600 nested elements, and a
  `script` element, which never runs, also after `adoptNode`.

`departures()` of the test has the 16 values of 12 rows where swb differs, each with its reason (ADR 0182,
"Differences from Chrome"). To record again: the pages of the cases run in headless Chrome and the values of
the `js` rows go to the answers file in the order of the probe file (`swbtools probe --json --compact` on a
machine with the tools).

Unit tests: `crates/dom/src/xml/parse_tests.rs` (the events, the errors with their positions, the bounds, and
a loop over every prefix and over single-character changes of three sample documents: no panic) and the tests
of `crates/dom/src/xml/build.rs` (the nodes, the error document, scripts, templates, the limits of the arena).
Hostile pages: `dom-parser-xml-huge-js-on`, `dom-parser-xml-node-limit-js-on` and
`dom-parser-xml-bounds-js-on` (`tools/swbtools/hostile_cases/dom.py`).

The older probe file `tools/probes/web-xml.json` (M12, no answers file) was run by hand on 2026-12-24 in Chrome
159 and in swb: of the 157 values of its 8 cases without a server, 145 are equal; the others are the
differences of ADR 0182 (the messages of the reports, the element of a cut start tag, `xmlEncoding`, an entity
of the internal subset, the node type of a CDATA section, 2,000 nested elements). Its cases `xhr-response-xml`
and `fetch-and-parse-xml` need the server of the probe tool and were not run.

### `CDATASection` and the YouTube page's script errors (M20 step 2)

`tools/probes/dom-cdata.json` (three cases, 34 `js` rows; answers `crates/engine/tests/data/dom-cdata.json`,
compact, two equal runs; test `crates/engine/tests/dom_cdata.rs`):

- `interface`: `CDATASection` as an interface object (`Text` as its parent, no own members, `new` and call
  throw "Illegal constructor"), `Node.CDATA_SECTION_NODE` (4), `document.createCDATASection()` (it throws
  `NotSupportedError` "This operation is not supported for HTML documents." in every swb document, also in
  `createHTMLDocument` ones).
- `html-parser`: the HTML parser never makes a `CDATASection`. A CDATA section in SVG or MathML content gives
  text; in HTML content a bogus comment `[CDATA[x]]`. Chromium also makes the comment inside `foreignObject`;
  swb follows the HTML Standard there and makes text (one departure in the test, three rows).
- `xml-documents`: what Chromium does with `DOMParser` (`application/xml`, `image/svg+xml`),
  `createDocument` and `XMLSerializer` (nodes of type 4 with the name `#cdata-section`, cloning, `splitText`,
  `]]>` in the data, serialization as `<![CDATA[...]]>`). swb has no `CDATASection` nodes, so the rows are
  departures: since ADR 0182 `DOMParser` parses the XML types and makes a text node of a CDATA section (node
  type 3, the name `#text`, serialized as escaped text), and `createCDATASection` throws (since ADR 0173 there
  are `createDocument` and `XMLSerializer`). The rows are there for the day swb gets `CDATASection` nodes.

The fixture test `crates/automation/tests/youtube_watch.rs` (local fixture; skips when it is missing) loads
`fixtures/js/youtube-watch` and checks that the app starts (the DOM has the markers of its templates) and
that the console has no error or warning and the runtime is alive (until M20 step 3a it accepted the
messages of the heap limit). The stand-in `tools/probes/youtube-cdata-stub.js` is no longer needed.

**The player's fullscreen (M21 step 1).** The test
`the_player_goes_fullscreen_with_the_root_and_the_page_is_not_empty` clicks "Reject all" and then
`.ytp-fullscreen-button`: `YouTube` requests fullscreen for the root element. It checks Chromium's
values (`swbtools replay youtube-watch` with the same steps: `fullscreenElement` is `HTML`, the root
is `position: static` with `overflow: visible`, `#movie_player`, `ytd-app` and its container are
1280 x 800 at the origin) and that the screenshot shows the dark player, not the white canvas. The
case `root-fullscreen` of `tools/probes/fullscreen-api.json` is the same in a small page (computed
styles of the root, its backdrop, the chain, and eight colors of the canvas, the app and the player;
test `the_root_as_the_fullscreen_element_keeps_its_box_as_in_chromium` in `fullscreen_api.rs`).

**The comments (M20 step 6a).** The second test of that file,
`the_comments_load_and_match_chromium_through_the_scroll`, replays the steps of
`tools/probes/youtube-capture-steps.json` (consent, the description open and closed, the wheel to the
comments, back to the top) and compares the record `RECORD` (the scroll, the page height, the counts of
comments, threads, sort menus and related lockups, and the boxes of `ytd-comments`, its header and the first
three threads with their avatar, header, text, expander and actions) with Chromium's, which
`swbtools replay youtube-watch --steps STEPS --record "$(cat RECORD.js)"` wrote (numbers only:
`crates/automation/tests/data/youtube-watch-comments.json`; `STEPS` holds the same groups; the state after
"description close" leaves out the page height and the related count: swb has the related list's continuation
(20 more lockups) there, Chromium's replay only at the wheel; the final states agree. The cause is not
studied: the timing of the answers in the tool's interception, or of the observer). The test also checks that no `next` request
lacks its entry, and the heap (see `docs/milestone-records.md`, M20 "Step 6a results": the counted heap with the comments is 390 MiB at the
level and 417 MiB at the end of the steps, against the limit of 512 MiB). The probe
`tools/probes/web-navigator-connection.json` (Chromium 148) is run by `crates/web/tests/navigator_connection.rs`.
The comments of the reference load without any scroll: the `next` request for them is sent at the load.

**The interactions (M20 step 6b).** `the_interactions_match_chromium_and_the_heap_stays_below_its_mark` in the
same file runs the groups of `crates/automation/tests/data/youtube-watch-interactions-steps.json` (the groups of
`tools/probes/youtube-capture-steps.json`, with the five that open and close a state split in two: "more actions
open/close", "share open/close", "search open/close", "guide open/close", "hover open/close") and compares the
record `data/youtube-watch-interactions.js` after the load and after each group with Chromium's
(`data/youtube-watch-interactions.json`; numbers, booleans and tag names only).

The record has the focus, the boxes of the masthead, the search box, the watch page's columns, the description
and the second related lockup, and for each state:

- the "More actions" popup (the dropdown, the popup, the items and their boxes);
- the share dialog (the dialog, its first 14 custom elements with their boxes and tag names, the share targets,
  the backdrop);
- the search suggestions (the container, the count, the first three and the last box, the input's focus and
  text length, the count of `/complete/search` requests);
- the guide drawer (`opened`, the drawer, the renderer, the entries and their boxes, the scrim);
- the hover preview (the `animated-thumbnail-overlay-view-model` elements, the preview image's box, its natural
  size and whether it loaded, the lockup's menu button state, `:hover`).

Chromium's data: `uv run --project tools swbtools replay youtube-watch --steps
crates/automation/tests/data/youtube-watch-interactions-steps.json --record "$(cat
crates/automation/tests/data/youtube-watch-interactions.js)" --out
crates/automation/tests/data/youtube-watch-interactions.json` (three equal runs; the `--missing-out` lists are
the same in all three except the page's telemetry). Boxes within 0.05 px. swb counts the suggestion requests in
its fetcher (it has no resource timing entries for `fetch` and `XMLHttpRequest`).

`DEPARTURES` in the test lists the parts that differ and why ("description close": the click on `#collapse`
scrolls the page to 1504 px in Chromium and centers the button (2044 px) in swb, which puts the related list's
continuation in view and loads it). Until step 6c it also listed "share open" (no `document.all`).

The test also checks that no request for the `guide`, the share panel, the suggestions or `next` lacks its
entry, the console, and the heap through the groups and one minute without input (peak under the 90 % mark,
460 MiB). A second test, `the_heap_stays_below_its_mark_in_ten_minutes_without_input`, runs 10 minutes of page
time after the load (about 35 s of wall time).

The probe `tools/probes/inline-block-baseline-scroll-child.json` (16 rows, Chromium 148 equals swb) measures
the baseline of an inline-level `button` and of an inline-block with a child that is a scroll container;
`control.rs` has the unit test `a_button_has_the_baseline_of_an_inline_block`.

The `RangeError: Array buffer allocation failed` of the page was `new Uint8Array(4096)` (two scripts of the
page, `kevlar_base` at `recomputeReduxSelector` and the player's `base.js`), refused because the heap was at
90 % of the limit (the rule of `Heap::reserve_buffer`, ADR 0028 section 16). With one key index per key list
and the limit of 512 MiB (M20 step 3a) the messages do not appear. Method: an init script that wraps the
typed array constructors with a `Proxy` and logs the arguments and the stack of each one that throws.

### AVIF images (M20 step 4a)

ADR 0055. The decoder is the crate `re_rav1d` (the AV1 pictures) behind swb's own container parser
(`crates/paint/src/avif/`). Tests and tools:

- `crates/paint/tests/avif.rs`: each of the 47 files of `crates/paint/tests/data/avif/` (the four
  `grid-tile-N.avif` are parts of grids) decodes to Chromium's
  pixels (`crates/paint/tests/data/avif-chromium.json`: the size and the run-length coded RGBA pixels that
  Chromium's canvas gave for the file, or `"error"`) within 3 levels of 255 in each channel (premultiplied,
  as swb stores them). 8-bit files agree within 1, 10 and 12 bits within 3. `DEPARTURES` lists the six
  files where the browsers differ (`variant-brand-avis`, `variant-grid-too-large`, `variant-grid-tile-outside`, `variant-identity-420`, `variant-identity-420-full`, `variant-ispe-mismatch`:
  ADR 0055 section 6) and `the_departures_are_still_departures` fails when one stops differing. Also: every
  file has an answer; the size from the container (`raster_size`); detection by content; every prefix of
  three files; 300 single-byte mutations of four files (`SWB_AVIF_DAMAGE=30000` for a one-off stress run:
  120,000 decodes took 32 s and ended cleanly). Unit tests in `crates/paint/src/avif/` (the boxes and their
  malformed forms, the transformations, the matrices and ranges).
- The files. Encoders made the bases: `8bit-*`, `10bit-*`, `blocks-*` and `grid-tile-*` with FFmpeg 7
  (`ffmpeg`, libaom 3.x, BSD-2-Clause; the result of an encoder is data), `12bit-*` with ImageMagick 7.1
  (`magick`, libheif 1.23 and libaom). `8bit-420-limited-709.avif` is
  `ffmpeg -i crates/paint/tests/data/base.png -vf 'scale=out_color_matrix=bt709:out_range=tv,format=yuv420p'
  -c:v libaom-av1 -crf 10 -cpu-used 8 -still-picture 1 -colorspace bt709 -color_range tv FILE`; the others
  change `format` (`yuv422p`, `yuv444p`, `yuv420p10le`, `gbrp` for the identity matrix, `gray`), the matrix
  and the range (`bt601`/`smpte170m`, `bt2020`/`bt2020nc`, `pc`). The `blocks-*` files encode
  `crates/paint/tests/data/blocks.png` (64 x 64: 64 blocks of the corners and thirds of the RGB cube; the
  corner of pure blue shows the gain cap of the limited range); `8bit-420-odd-edges.avif` encodes `edges.png`
  (47 x 33 with a different color in the last column and row; it shows the edge rule of the chroma upsampling).
  `grid-tile-N.avif` are four 64 x 64 crops of `blocks.png` scaled to 128 x 128
  (`scale=128:128:flags=neighbor,crop=64:64:X:Y,...,format=yuv444p`); Chromium decodes no grid of smaller
  tiles. `12bit-*` came from `magick base.png -quality 90 [-define heic:chroma=422|444] FILE.avif` (it writes
  12 bits whatever the name says); `12bit-420-alpha.avif` from `base.png` with a gradient alpha.
- `python tools/make_avif_cases.py` (`uv run --project tools python tools/make_avif_cases.py`) writes the
  `variant-*` files (`irot`, `imir`, their orders, `clap`, a 2 x 2 grid and its variants, the brand `avis`,
  `prem`, a wrong `ispe`, no `pitm`, a `colr` whose range or matrix differs from the sequence header, the identity matrix with a 4:2:0 picture, a grid tile outside the output) around the AV1 data of the bases with `tools/swbtools/avif_files.py` (a
  small writer of the boxes; transformations are marked essential, as Chromium needs), and
  `tools/probes/avif-images.json` (one case per file: the file as a `data:` URL, drawn on a canvas, read with
  `getImageData`; a `file:` image would taint the canvas) and `tools/probes/avif-selection.json`. For
  Chromium's answers: `uv run swbtools probe --json --compact tools/probes/avif-images.json >
  out/avif-chromium.json`, then `python tools/make_avif_cases.py answers out/avif-chromium.json
  crates/paint/tests/data/avif-chromium.json`.
- `tools/probes/avif-selection.json` (4 cases, with `--with-swb`): the `Accept` header of an image request
  (`image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8`, now swb's `ACCEPT_IMAGE`), a
  `<picture><source type="image/avif">` and `image-set(... type("image/avif"))`: Chromium selects the AVIF,
  and swb too. The case `image-set-type-unsupported-first` (`image-set(url(png) type('image/jxl') 1x,
  url(avif) 1x)`) differs: Chromium skips the candidate of the unsupported type, swb's style parser reads
  `type()` and ignores it (it takes the first 1x candidate; backlog).
  `crates/engine/src/image_source/tests.rs` and `crates/net/src/network/tests.rs` have the answers.
- Hostile cases `avif-*` (11; `tools/swbtools/hostile_cases/avif.py`; release build: 0.05 s each, 0.1 s for the
  grids and all under 0.3 s and 100 MiB since the cap of 16 Mi pixels; `avif-grid-tile-outside` and `avif-two-frames` are refused before the decoder): truncated files, `ispe` of 65,535 x
  65,535, 16,385 x 1 and 0 x 0, `ispe` of 1 x 1 around an 8,192 x 8,192 AV1 frame
  (`crates/paint/tests/data/avif-hostile/flat-8192x8192.avif`, 758 bytes, `-f lavfi -i color=c=0x808080:
  s=8192x8192 ... -tile-columns 1`) and the frame itself (refused: over 16 Mi pixels), bad box sizes (larger than the file, smaller than
  the header, a 64-bit size of 2^64 - 1), grids of 32 x 32 and 255 x 255 tiles, boxes nested 100,000
  deep, an alpha image of another size, an alpha image that is the primary item or its own alpha, `iloc`
  extents past the end, and 100 files with 20 damaged bytes of AV1 data.
- Measurements on the YouTube page: `swbtools reference --js youtube-watch` and `compare --js youtube-watch`
  (the page needs `fixtures/js/youtube-watch`; the 7 related thumbnails that the replay requests decode in 2.6 to
  3.5 ms each in the release binary, `RUST_LOG=swb_engine::resources=debug` prints "decoded image ..." lines).

### Animated images (M20 step 4b)

ADR 0056. GIF, WebP and APNG files that move; the decoders are those of the `image` crate behind
`crates/paint/src/image_animation.rs`. Tests and tools:

- `swbtools probe` has a new query kind `watch` (`{"watch": "#a", "points": [[0, 0]], "ms": 2500}`):
  screenshots of the box of the first match one after another for `ms` ms, and the colors at the
  points each time they change, with the time of the screenshot (20 to 40 ms resolution, so delays below
  33 ms cannot be told apart; the animation starts a few ms before the first screenshot). Chromium
  shows an image on screen only: `drawImage` of an image that was not painted gives its first frame.
- `uv run --project tools python tools/make_animated_cases.py [timing|loops|frames|behavior|youtube]`
  writes the 94 test files to `crates/paint/tests/data/animated/` (all 4 x 2 px or 8 x 8 px, the frames
  one color each; `tools/swbtools/animated_files.py` writes GIF 89a (disposal methods 0 to 7,
  transparency, local color tables, interlacing, frames outside the screen, truncated files), APNG
  (`dispose_op`, `blend_op`, a default image that is not part of the animation) and WebP (`ANMF` with dispose
  and blend, lossy frames) by hand; encoders hide these options) and one probe file per group:
  `tools/probes/animated-timing.json` (28 cases: the delays 0 to 20 and 5 ms to 30 ms of each
  format), `animated-loops.json` (16: loop counts 0 to 3 and 65,535), `animated-frames.json` (51: the
  frames of each file), `animated-behavior.json` (26: images of one URL in step, a second `<img>`, a clone, a
  background, `new Image()`, `src` set again, removed and inserted, `display: none`, `visibility`,
  `opacity`, scrolled out, the first paint, `drawImage`, an SVG `<image>`) and `animated-youtube.json`
  (the preview of the YouTube page: it reads `fixtures/js/youtube-watch` of the main checkout).
  Run: `uv run --project tools swbtools probe --json --compact tools/probes/animated-timing.json`.
  The cases that the Rust tests use: `uv run --project tools python tools/make_animated_cases.py
  answers timing.json nogce.json loops.json frames.json crates/paint/tests/data/animated-chromium.json`
  (the output files of the probe runs first), and the same with `youtube.json` and
  `animated-youtube-chromium.json` (25 points of each of the 18 frames; the image itself is never
  committed).
- `crates/paint/tests/animated.rs`: 236 frames of the 94 files at the middle of each frame of 200 ms or
  more against Chromium's colors (3 levels); `DEPARTURES` lists the 8 files where swb differs (ADR 0056
  section 6); the YouTube preview (skipped when `fixtures/js/youtube-watch` is missing; `SWB_YOUTUBE_FIXTURE`
  names another directory): 25 points of 18 frames within 3 levels (1 measured); `time_the_frames` is
  an ignored measurement (`SWB_ANIMATION_FILE=FILE cargo test -p swb-paint --test animated --release
  time_the_frames -- --ignored --nocapture`). Unit tests in `crates/paint/src/image_animation/tests.rs`: the
  timing and the loops (a finite animation ends on its last frame; times up to `u64::MAX`), the delays
  that are raised to 100 ms, the scan of a GIF (loop counts, a file without a trailer, cut frames, every
  prefix), the decode in order, again and with a budget, a damaged frame, the memory and the work of a frame,
  the bound of one play (256 frames of 2048 x 2048 animate, 257 do not), a WebP chunk that is too short.
- `crates/engine/tests/animated_images.rs`: in virtual time, each format shows the frame of the time
  (also 60 s ahead); a background and an image of one URL show one frame; a GUI-like page (painted frames)
  draws about 10 frames a second; an image out of view asks for no frame and shows the frame of the time
  when it comes into view; a finite animation stops; a page that only animates images is idle.
  A headless paint shows the exact frame of a catch-up of 150 frames of 1024 x 1024 (frames 140 and 141 at
  14,050 and 14,150 ms: blue, red; `dots_gif` makes the file); an animation over the bound of one play
  (3,000 frames of 2048 x 2048) shows its first frame at 290,050 ms. Unit tests in `engine/src/image_animations.rs`
  (the order of the due animations, the work limit) and `engine/src/resources.rs` (the budget of frame
  documents: an animated image costs its animation; one that does not fit fails and stops).
- Hostile cases `animated-*` (15; `tools/swbtools/hostile_cases/animated.py`; release build: 5.1 s and
  265 MiB at most, see ADR 0056 section 8; most 0.05 s): a GIF of 65,535 frames of 1 x 1 px with delay 0 and a loop count of 65,535, one
  of 100,000 frames, 200 frames of 2048 x 2048 (the last frame of the third play: 199 frames in one flush), 300 frames of
  2048 x 2048 (over the bound of one play: the first frame), three GIFs of 256 frames of 2048 x 2048 (over the
  2 Gi of one flush) and a canvas of 2049 x 2048 (over the limit of an animation), 60 frames
  that each change all 262,144 pixels, a frame of 8 x 8 whose LZW data holds 100 Mi pixels (`lzw_constant`
  writes it without a compressor), 1,000 distinct GIFs, one GIF shown 20,000 times and as 20,000 backgrounds,
  frames outside the logical screen, WebP and APNG files with frames outside the canvas, a canvas of 16,384
  x 16,384 and 3,000 frames, APNG files with wrong frame counts, files cut at 19 places and a GIF of 16,384 x
  16,384. They run on the virtual clock (`--virtual-time --settle-ms`) and the runner's screenshot brings
  the animations to the last time.
- GUI (release, Xvfb :77; remove `WAYLAND_DISPLAY` from the environment first, or the window opens on the
  desktop): a page with an animated image uses 0.4 % of a core for a GIF of 128 x 128, 1.2 % for the
  YouTube preview, 4.4 % for 20 GIFs; a static page 0 %.

### White space in flex containers and `-webkit-line-clamp` (M20 step 5)

ADR 0046 (last two sections). Chromium 148 answers and tests:

- `tools/probes/flex-whitespace.json` (77 cases: text nodes of only white space in `flex`, `grid`,
  `inline-flex`, `inline-grid` with the five `white-space` values, newlines, tabs, `display: contents`
  children, `nbsp`, `U+200B`, floats, absolute boxes, comments). `uv run --project tools swbtools probe
  tools/probes/flex-whitespace.json --with-swb`: every box equal.
- `tools/probes/webkit-line-clamp.json` (158 cases: counts, padding and borders, `height`, `max-height`, `overflow`
  values, nested blocks, floats, inline boxes and links, `text-align`, `direction: rtl`, `br`, `pre`, flex
  items, inline boxes, the computed `display`, the two YouTube forms; `ink` of each box too; the 73 cases of the
  fix round: `ell-*`, `bg-span-*`, `ib-*`, `img-first`, `float-in-cut` (the ellipsis keeps boxes), `st-*` (blocks
  after line N stack), `m-*` and `f-*` (margins and floats after line N)). With `--with-swb`
  the boxes and the `ink` of each case equal Chromium's except `br` (the ellipsis in the `<br>` box:
  16 px), `horizontal-text-and-el` (legacy horizontal `-webkit-box`: 4 to 9 px) and the cases of
  `direction: rtl` (`rtl`, `rtl-ellipsis`: no right-to-left lines in swb; the `ink` differs).
  Both files are generated by a script that writes the cases from a list; edit the JSON files.
- Layout tests `tests/layout/flex-whitespace-text.html` (27 containers) and `tests/layout/webkit-line-clamp.html`
  (126 boxes); unit tests in `crates/layout/src/line_clamp_tests.rs`; `crates/style/src/cascade/tests.rs` `legacy_box_display` (the computed `display` of
  every `-webkit-box` form); `crates/engine/tests/computed_style.rs` has `-webkit-box => -webkit-box` now.
- Hostile cases `tools/swbtools/hostile_cases/line_clamp.py`: a clamp of 100,000 on 100,000 lines and a clamp of 3
  on them, 10,000 nested clamp boxes (the box depth limit of 256 stops them), one clamp box with 250 nested
  blocks, 10,000 sibling clamp boxes of 5 lines, a `text-overflow: ellipsis` line with 20,000 pieces after the
  cut, 1,000 lines and 1,000 boxes of a 300-character word, 20,000 paragraphs after the clamped line, and
  100,000 white-space-only nodes in a flex and a grid container.

### `document.all` (M20 step 6c)

ADR 0028 "`document.all` notes". Chromium 148 answers and tests:

- `tools/probes/document-all.json` (297 queries in six cases: `types-01`, `index-01`, `names-01`,
  `call-01`, `live-01`, `other-documents-01`) and `tools/probes/document-all-frames.json` (20 queries,
  one case with an iframe). Three runs each, all equal. The values for the Rust tests:
  `uv run --project tools swbtools probe --json tools/probes/document-all.json > chromium.json`,
  then `uv run --project tools swbtools web-cases tools/probes/document-all.json chromium.json
  crates/web/tests/document_all/cases.rs` and `just fmt`; for the frames file
  `uv run --project tools swbtools probe --json --compact tools/probes/document-all-frames.json >
  crates/engine/tests/data/document-all-frames.json`.
- `crates/web/tests/document_all.rs`: every query with and without the GC stress mode, with the
  departures in `SWB_VALUES` (the duplicate key of a name that is an index; the identity of the
  collection that `namedItem` returns), and three checks of cost and identity.
  `crates/engine/tests/frames/document_all.rs`: the frames file against the data file.
- `crates/js/tests/html_dda.rs` (the operators and fast paths of the engine for objects with
  `[[IsHTMLDDA]]`); `just test262` (the feature `IsHTMLDDA` and 23 directories in
  `crates/js/test262/subset.txt`).
- Hostile cases `tools/swbtools/hostile_cases/document_all.py` (six): loops over 100,000 elements
  by index and by name, calls with strings of 10,000,000 characters, 1,000 elements that share an
  id and 100,000 lookups, 100,000 elements that share an id, and a change-and-read loop that ends
  at the time limit.
- `crates/automation/tests/youtube_watch.rs` has no "share open" departure.

### The YouTube watch page in the GUI (M20 step 7)

The same session in swb's window and in Chromium; results: docs/performance.md, "The YouTube watch page in the GUI".

- swb: `swbtools gui-latency youtube-watch --js --trace youtube-session --window 1280x840 --settle 20 --idle 10`
  (three runs; add `--log FILE` for the frame and pipeline log, `--rust-log-extra task-time=debug` for the task
  log, which costs time). The window must give a viewport of 1280 x 800, the size of the capture: the page's `next`
  request holds the viewport size, so another height finds no entry in the fixture, the comments do not load and
  their spinner animates for ever. A run does not need `--query` or an init script.
- Chromium: `uv run --project tools swbtools replay youtube-watch --animations on --pause-ms 0 --steps
  tools/probes/youtube-gui.json --init-script tools/probes/youtube-gui-init.js --record 'window.__ytGuiTake()'
  --out FILE`. The steps (11 groups: setup with the viewport, the consent click, 14 wheel notches of 96 px 100 ms
  apart, a rest, 14 back, the description open, 19 notches 60 ms apart, close, 8 up, the hover on a thumbnail) mirror
  the trace with real input (Playwright's mouse). The init script records, per group (the `record` after each of
  them): the `requestAnimationFrame` intervals (count, median, p90, p99, max, the number over 50 and 100 ms), the
  long tasks (`PerformanceObserver`, `longtask`), the time from a `wheel` or `click` event to the next frame callback,
  the scroll position, the number of comment threads and whether the description is expanded. These are frame
  callbacks of a headless page that always asks for a frame, not presented frames of a window. Three runs equal
  to 0.3 ms. The element centers of the trace are from `replay` boxes of the same fixture at a viewport of 1280 x 800
  (`#expand` at 840, 737; "Reject all" 619, 706, 89 x 40; `#collapse` of the open description 28, 2434, 64 x 20;
  the second related thumbnail 912, 200, 352 x 124).
- CPU of Chromium: `swbtools animation-cpu youtube-watch --js --seconds 10 [--scroll 1344]`: 1.1 % at the top and
  1.3 % scrolled to the comments (renderer 0.9 to 1.2, GPU 0 to 0.1).
- One notch on the X server of `gui-latency` is two window events of 48 px (96 px); the Chromium steps scroll 96 px
  per notch.

### The APIs of M22 and the web platform tests (M22 step 1)

**The fixtures of git.kernel.org** (local: they hold the site's scripts and images). The site's
challenge (Anubis) and the list of repositories have the same URL, and a fixture holds one answer per
URL, so there are two:

- `fixtures/js/git-kernel-org-challenge`: the challenge page, its scripts (`main.mjs`, the worker
  `sha256.mjs`), the texts and the images, recorded with `swb --headless --js --record DIR
  --settle-ms 3000 https://git.kernel.org/`. The page has the visitor's IP address in its challenge data;
  the recording has 192.0.2.1 in its place (the proof of work does not use it). In Chromium's replay the
  page solves the challenge after about 1.5 s (nonce 205,090) and then requests `pass-challenge`, which the
  fixture does not have. To look at the page before that, replace the worker: `replay ... --init-eval
  'window.Worker = class { postMessage() {} terminate() {} };'`.
- `fixtures/js/git-kernel-org`: the list, its files, and the page of one repository
  (`/pub/scm/bluetooth/bluez.git/`), from plain `curl` requests: the site gives no challenge to a client
  that does not claim to be a browser.

`swbtools capture` does not work here: the site answers headless Chromium with status 403 because of its
user agent. Do not change Chromium's user agent to pass; use swb or the fixtures.

**The trace of the APIs**: `tools/probes/api-trace.js` is an init script for `swbtools replay` that
reports which APIs of M22 a page reads and calls (workers, `crypto.subtle`, streams, `body`,
`isSecureContext`, `OffscreenCanvas`), with the arguments (kinds and sizes) and the calling script:

```
just tools replay ars-technica --steps crates/automation/tests/data/ars-technica-steps.json \
    --init-script tools/probes/api-trace.js --record '__apis()' --console-out out/ars-apis.txt
```

Each different call is one console line that starts with `[api]` (all frames); `__apis()` gives the
counts of the top frame. `read NAME` is a read of the global, for example a feature test. The calls inside
workers are not traced. A page can see the trace: the wrapped globals are accessors of `window`,
`new Response().constructor` is not `Response`, and the calls are slower. 1.fm needs its live stream (`--live-route`) and `onefm-states.js` after the trace
script in one file. Results: `docs/milestone-records.md`, "M22 step 1: the survey".

**Streams and bodies in Chromium**: `tools/probes/streams-bodies.json` (M22 step 2, 7 cases, three equal
runs): the chunks of a `Response` and of a Blob, which bodies are `null`, `bodyUsed` and `locked`, the messages
of the errors, requests with a stream as their body, the members of the classes, the order of some promises.
The chunk sizes of a Blob over 64 KiB change from run to run in Chromium, so the case records the total. ADR
0058 uses the answers; the test in swb is `crates/engine/tests/streams.rs` (step 5.3, below).

**The web platform tests**: `just wpt [SET...]` (`tools/swbtools/wpt.py`). It is not a part of `just
check`. The tests are in `out/wpt` (ignored by the repository): the first run fetches the directories that
the subset needs (62 MB) at the commit named in the `justfile` (`wpt_commit`, the only place). `WPT_DIR` uses
another directory, `WPT_URL` another repository.

- `tools/wpt/subset.json` has the sets `crypto`, `streams`, `bodies` and `workers`: file patterns, a
  `!` in front removes files. An argument of `just wpt` is a set or a pattern. Only `.any.js` files run: each has
  a page form and a dedicated worker form (`--scope window` or `worker` runs one of them), as its line
  `// META: global=` says. Not in the subset: byte streams, transferable streams, `ReadableStream.from`,
  the streams of type `owning` (Chromium 148 has none of the last two).
- The tool serves the checkout on 127.0.0.1 (a secure context) and makes the two pages of a file as
  the server of the web platform tests does, with a `testharnessreport.js` that keeps the results in the
  page. The Python handlers of the tests do not run, so the tests that ask the server for something fail in
  both browsers.
- swb runs each page in its own process with the virtual clock (60 s of page time, the harness's limit for a
  file with `META: timeout=long`; it is 10 s for the others).
- `tools/wpt/scores.json` has the number of tests that pass per file and scope. A run that has fewer
  ends with status 1 and prints `FEWER:` lines; `just wpt --update` writes the file (without an argument it
  also removes the files that left the subset). Commit it with the change that moves the numbers.
- `just wpt --chromium` runs the same pages in Chromium (about 10 s). Both runs write `out/wpt-results/swb.json` and
  `chromium.json`; the report then shows Chromium's number per file, and `--diff` lists the tests that only
  Chromium passes, with swb's message.

### The worker global (M22 step 3.1)

`crates/engine/tests/worker_global.rs` compares the global object of a dedicated worker (ADR 0057 section 3) with
Chromium 148: the cases of `tools/probes/worker-global.json` (all 6), `workers-hls.json` (`worker-global-members`,
`worker-own-property-names`, `worker-timers-and-microtasks`) and `web-workers.json` (`worker-global-scope`,
`worker-properties-and-events`, `timers-in-worker`). Chromium's values are in `tests/data/worker-global.json`; three
runs gave the same bytes:

```
uv run --project tools swbtools probe --json --compact tools/probes/worker-global.json \
    tools/probes/workers-hls.json tools/probes/web-workers.json --case NAME [--case NAME ...] \
    > crates/engine/tests/data/worker-global.json
```

The test starts no thread: it has two runtimes on its own thread with one virtual clock. The page's runtime runs the
script of the case with a host that takes each `new Worker` as the engine does (`EngineHost::start_worker`); the test
makes the worker's runtime (`ScriptRuntime::for_worker_of_page` with a `WorkerHost`) and carries the port mails, so each case gives
the value that Chromium's page gives. Four lists in the test hold the differences: `MISSING` (the own property names
of Chromium's global that swb lacks), `MISSING_MEMBERS` (the members of the four worker prototypes), `DEPARTURES` and
`ABSENT` (other values, with the reason). A name that swb has and Chromium's worker does not fails the test, also a
member of any other interface. An API that arrives in workers must leave the lists.

For a new API: the `[Exposed]` and `[SecureContext]` of the standard go into the IDL file as they are, on the
interface, the partial interface, the mixin or the member; `swb-webidl` gives the interface object or the member to the
realms that may have it. The names and the order of the page's global are checked by
`crates/web/tests/lazy_interfaces.rs` (`lazy_interfaces/globals.txt`).

The cost of a new runtime (time, heap, resident memory): `cargo run --release -p swb-web --example runtime_cost
page`, and the same with `worker`. M22 step 3.1 (release, 2026-12-16): a page 0.76 ms,
499 KiB of heap, 714 KiB resident (0.75 ms, 499 KiB, 713 KiB before the step); a worker 0.58 ms, 347 KiB, 568 KiB.

**State that threads share (M22 step 3.2).** Unit tests with several threads: `crates/web/src/message_port/thread_tests.rs`
(the port hub; also two runtimes on two threads that talk through a port, and the list of the types that must be `Send` and
`Sync`), `page_budget.rs`, `file_api/urls.rs`, `runtime/console.rs`, `clock.rs`, and the handles in
`crates/net/src/loader.rs`. They take less than 1 s together. A race can pass a single run, so repeat them after a change of
the shared state:

    cargo test -p swb-web --lib --no-run    # prints the path of the test binary
    for i in $(seq 200); do BINARY thread_tests page_budget urls:: console:: > tmp/race.log || break; done

`Registry::check` (tests only) is the rule of ADR 0057 for the ports: each has one place, a home, a queue or the flight.
A new path that moves ports needs a test that runs it while another thread sweeps and checks.

### Workers on their threads (M22 steps 3.3 to 3.5)

`crates/engine/tests/workers.rs` runs dedicated workers with their threads, in real time and in virtual time (ADR 0057).

- `the_probe_cases_match_chromium` runs the cases of `tools/probes/web-workers.json`, `workers-modules.json`,
  `workers-hls.json`, `workers-thread.json` (the ends, the order of errors and messages, the responses and
  encodings of scripts, Blobs in messages, opaque origins) and `workers-network.json` (`importScripts`: order, responses,
  errors, redirects, cookies; the requests of workers from a file, a Blob and a `data:` URL; synchronous
  `XMLHttpRequest`; what waits during a synchronous call; aborts and timeouts) and compares each value with Chromium's
  (`tests/data/workers.json`). `OF_THE_GLOBAL` lists the cases that
  `worker_global.rs` compares, `DEPARTURES` the other values. The cases sleep in their page; one that differs runs again
  with longer sleeps and a page clock that is as much slower, because a machine under load can be too slow for them, and
  the run prints the differences.
  `SWB_WORKER_CASES=a,b` runs some cases. The answers (three runs were equal):

```
uv run --project tools swbtools probe --json --compact tools/probes/web-workers.json \
    tools/probes/workers-modules.json tools/probes/workers-hls.json tools/probes/workers-thread.json \
    tools/probes/workers-network.json tools/probes/workers-graphs.json > crates/engine/tests/data/workers.json
```

- `tests/workers/threads.rs`: the life of the threads (the ends by `terminate()`, `close()`, the end of a document, of a
  runtime and of the page), the collection of `Worker` objects, the loop of the page (the wake-up by a worker, the idle
  state), ports that travel between workers while the page sweeps the hub, and the challenge page of git.kernel.org
  (local fixture). `tests/workers/limits.rs`: the limits of ADR 0057 section 9.
- `tests/workers/network.rs` (step 3.5), most tests in real and in virtual time: `terminate()`, the end of the document and of the
  page in eight states of a request (it runs, it waits for a place, its answer is there, a synchronous call waits), with the
  counts of places and bytes of `Page::worker_threads().requests()`; aborts; 128 workers in synchronous requests beside
  the page's `fetch()`; 17,000 calls of one worker beside another one; answers of 300 MiB; 40 runs of five workers with
  all kinds of requests to a server with other delays in each run, half of them beside busy threads, with equal logs; late
  answers (`SlowRules`). The delays of the probe cases (`delay_ms`) are slow replay rules too, so they count in page time. The unit tests of
  `crates/engine/src/workers/network.rs` use the queue from several threads and check that no lock is held at a time check;
  those of `request_queue.rs` check the order.
- These tests wait for conditions with a limit of 120 s, never for a fixed time. `Page::worker_threads` gives the number
  of threads, also after the end of the page. Repeat them after a change of the threads, also with a busy machine (eight
  copies of the binary at once):

```
cargo test -p swb-engine --test workers --no-run    # prints the path of the test binary
cd crates/engine; for i in $(seq 100); do BINARY --skip the_probe_cases > ../../tmp/w.log 2>&1 || break; done
```

- **Virtual time** (ADR 0057 section 10). `the_probe_cases_match_chromium_in_virtual_time` runs the same cases twice in
  virtual time: both runs must be equal and match Chromium, except `VIRTUAL_DEPARTURES`. It leaves out `BUSY_WAITS`, five
  cases that wait in a loop that reads the clock (a minute in all; `SWB_WORKER_CASES=first-message-timing` runs one).
  `tests/workers/turns.rs`: 50 runs of four workers with equal logs, also with twice as many busy threads as cores; the
  order at equal times and from the queue; `terminate()`, the end of the document and of the page in each state; answers of
  a server that take a different time in each run; a silent server; endless workers; the timeout of a run. The unit tests of
  `crates/engine/src/workers/turns.rs` drive the table with plain threads (also one that panics). `no_lock_is_held_at_a_time_check`
  (`crates/web/src/message_port/thread_tests.rs`) tries the locks of the hub, the Blob URLs and the console at each time
  check: a native that charges steps under a lock fails it. A new shared lock belongs in that test.
- A page with a worker takes real time in virtual time: an endless worker needs 0.7 s for one second of page time in the
  fastest loop, 4.6 s in a loop of calls, and 85 s in the hash of the challenge page (docs/performance.md). When the time of a run is over first, swb
  logs one warning, "the time of the run is over before the workers of the page reached ...", and the result then
  depends on the machine.

- `tests/workers/modules.rs` (step 3.6), in real and in virtual time: 30 runs of three module graphs with children and
  grandchildren against a server with other delays in each run, with equal logs (half beside busy threads);
  `terminate()` of the root of a tree in eight states of its loads (a module of the graph, an `import()`, the module of a
  child, a child and a grandchild in synchronous requests, a closed parent), the end of the document and of the page with
  all trees at once, a child in the queue, the depth limit of 16, a tree past the 128 threads, a worker that makes 2,000
  workers of itself, the places of 12 workers with silent modules, and the requests of modules (mode, credentials,
  origin). One silent server keeps the answers of all workers in virtual time, so the test of a worker beside it runs in
  real time. A wait for the end of the threads must run the page's loop (`no_thread`): in virtual time the threads end in
  their turns.
- Hostile cases: `hostile_cases/workers.py` (128 endless workers, 2,000 workers in a loop with and without
  `terminate()`, message floods, 8 MiB messages of 128 workers at once, full heaps, 128 workers of one script of
  60 MiB, ports in a circle, timer floods, scripts that resist `terminate()`) in real time, five cases of the network
  (step 3.5: workers that wait for a silent server when their frame goes and when the process ends, 128 synchronous
  requests beside the page's `fetch()`, 100,000 calls of one worker, scripts that import themselves, answers of 300 MiB),
  and seven cases `workers-virtual-*` in virtual time. Step 3.6 added `workers-module-chain-10000`,
  `workers-module-fan-out-10000`, `workers-module-imports-itself`, `workers-redirect-chains`,
  `workers-tree-past-the-limits` and `workers-start-themselves-without-end`.

`RUST_LOG=swb_engine::workers=debug` logs the start and the end of each worker.

### Web Crypto and secure contexts (M22 step 4)

`crypto.subtle` and `isSecureContext` (ADR 0059) have these tests and tools.

- `tools/probes/web-crypto-subtle.json` (8 cases, 232 queries, three equal runs of `swbtools probe --json`): the shape of
  `SubtleCrypto` and `CryptoKey`, `digest`, `importKey`, HMAC `sign` and `verify`, `encrypt` and `decrypt` of AES-CTR, AES-CBC
  and AES-GCM with all their errors and messages, the order of the checks, the copies of the buffers, the order of the settlements
  (Chromium settles each promise when the call returns), big inputs, and what swb does not have (case `departures`). Its values are
  in `crates/web/tests/crypto_subtle/cases.rs` (`uv run --project tools swbtools web-cases tools/probes/web-crypto-subtle.json
  chromium.json crates/web/tests/crypto_subtle/cases.rs`, then `just fmt`), and `crates/web/tests/crypto_subtle.rs` runs them with
  and without the GC stress mode; `SWB_VALUES` lists the 13 departures. `swbtools probe --with-swb` compares the release binary.
- `crates/web/src/subtle/primitives.rs` (unit tests): the examples of FIPS 180-4, the test cases of RFC 4231, SP 800-38A (CBC and CTR),
  the GCM specification (test cases 1 to 5, 14 and 16), and 176 answers of Chromium (`subtle/vectors.rs`: block edges of the hashes,
  HMAC keys of each length, GCM with IV lengths 1 to 60 bytes and the tag lengths 32 to 128, CTR counters that wrap in 1 to 128
  bits, CBC of 0 to 1000 bytes); the slices (4 MiB) and the stop by a failing `tick`.
- `tools/probes/web-secure-context.json` (one case on `http://127.0.0.1`, three equal runs; `swbtools probe --with-swb` agrees):
  `isSecureContext` and the `[SecureContext]` names in the page, `about:blank`, `srcdoc`, sandboxed, `data:` and same-origin frames,
  and in workers from a Blob, a `data:` URL and a file, and a worker of a worker. The probe server is a secure context, so the
  insecure cases are in the test below.
- `crates/engine/tests/secure_context.rs`: an insecure, a secure and a local site (`data/secure-context-sites.json`); the page makes
  frames (`https:` and `http:`, a grandchild, `about:blank`, `data:`, `srcdoc`, sandboxed) and workers (Blob, `data:`, a file, a worker
  of a worker) and each reports `isSecureContext` and the `[SecureContext]` names; Chromium's values are in
  `data/secure-context.json` (`swbtools replay` of the sites as fixtures; the header of the test says how to make them). Chromium 148:
  secure if the URL and those of all ancestors are potentially trustworthy (sandbox does not matter; `about:blank`, `srcdoc` and
  `blob:` follow the creator; a `data:` frame is not secure; a worker is secure if its owner is).
- `crates/engine/tests/anubis_flow.rs` (local fixtures `git-kernel-org-challenge` and `git-kernel-org`; `SWB_FIXTURES_JS` names their
  directory, as in a worktree): a site in memory that checks the proof of work and the cookie of the challenge of git.kernel.org; the
  test runs the whole flow at difficulty 3 in virtual time (challenge, answer, redirect with the cookie, list, reload without a
  challenge) in 0.4 s. `cargo test --release -p swb-engine --test anubis_flow -- --ignored --nocapture` runs the real challenge
  (difficulty 5, two workers, real time) and prints the time and the hash rate.
- `crates/web/tests/crypto_subtle_limits.rs`: the time limit inside a call of a big buffer, a result that cannot fit the heap, calls
  that nobody keeps.
- Hostile cases `crypto-subtle-*` (8; `tools/swbtools/hostile_cases/crypto_subtle.py`).
- `just wpt crypto`: the digest, HMAC and AES files of WebCryptoAPI (scores in `tools/wpt/scores.json`).

### Readable streams (M22 step 5.1)

`ReadableStream` with its reader and controller, `tee`, async iteration and the queuing strategies (ADR 0058) have
these tests.

- `tools/probes/streams-readable.json` (10 cases, three equal runs of `swbtools probe --json --compact`): the shape of
  the interfaces and of the async iterator, the errors and their messages, the order of the settlements of reads,
  `cancel`, `tee` and async iteration against microtasks, timers and messages, `tee` of an errored and of a canceled
  stream, the reads of `then` (a getter on `Object.prototype`, a patched `Promise.prototype.then`), thenables from
  `start`, `pull` and as chunks, the strategies and reentrant `size` functions, and a reader in a dedicated worker.
  Chromium's values are in `crates/engine/tests/data/streams-readable.json`:

```
uv run --project tools swbtools probe --json --compact tools/probes/streams-readable.json \
    > crates/engine/tests/data/streams-readable.json
```

- `crates/engine/tests/streams.rs` runs each case twice in virtual time and compares with Chromium; the runs must be
  equal. `DEPARTURES` lists the differences with the reason (no `pipeTo` and `pipeThrough` yet, `return.length` 1 as
  Web IDL says, `type` as an enumeration, one read of `then` fewer).
  `SWB_STREAM_CASES=a,b` runs some cases.
- `crates/web/tests/streams.rs`: the probe cases give the same answers with and without the GC stress mode; streams,
  tees, readers and iterators that a page drops leave the heap; a pending read keeps its reader, stream and controller
  alive when the page holds only the controller or only the promise; 10,000 nested tees (pull, close, and a cancel
  that goes up through all levels) on a thread with a stack of 4 MiB in a debug build; a queue counts in the heap
  as it grows (1,000,000 `enqueue(1)` without a collection); a `next()` or `return()` after a `close()`, while a
  second `next()` waits, ends the iteration (from the review).
- `crates/webidl/src/lib.rs`: the generated code of `async_iterable`, of callbacks that return a promise, and of
  `[SwbLateMembers]` with attributes.
- `just wpt streams`: the files `streams/readable-streams/*.any.js` and `streams/queuing-strategies.any.js` have
  Chromium's number or one more, except three tests that need `pipeTo` or `WritableStream` (step 5.2).
- Hostile cases `streams-*` (`tools/swbtools/hostile_cases/streams.py`): enqueue without end, an endless `pull`, a
  `pull` that never returns, 10,000 nested tees read and canceled, synchronous enqueues in `pull` and in `size`, an
  endless iteration stopped with `break`, 100,000 dropped streams.

### Writable streams, transforms, pipes and text streams (M22 step 5.2)

`WritableStream`, `TransformStream`, `pipeTo` and `pipeThrough`, and `TextDecoderStream` and `TextEncoderStream`
(ADR 0058) have these tests.

- `tools/probes/streams-writable.json` (19 cases, three equal runs of `swbtools probe --json --compact`): when a
  readable stream, a writable stream and a transform start for a `start` that returns `undefined`, a promise, a
  thenable or a rejected promise, the shape of the interfaces, the errors and their messages, the order in which the members of the dictionaries are read, the
  order of the settlements of writes, closes and aborts of a writer, of transforms (start, back pressure,
  `terminate`, a flush that rejects, a cancel and an abort of the sides) and of pipes against microtasks, timers and
  messages, the shutdown of a pipe on each side's error and close (also when it begins in that state, and with
  `preventAbort`, `preventCancel` and `preventClose`), a pipe with a `signal` that aborts in each state, a subclass
  of `TransformStream` (with `extends` and with Babel's `wrapNativeSuper` pattern of the search dialog of
  videojs.org) in a chain of `pipeThrough`, the text streams with split UTF-8, BOM, `fatal`, UTF-16 and legacy
  encodings and split surrogate pairs, and a pipe in a dedicated worker. The timing cases record a tick counter of
  a chain of microtasks (`ticks`) and the `locked` states of both streams. The generator of the file is not in the
  repository: the JSON file is the source. Chromium's values are in `crates/engine/tests/data/streams-writable.json`:

```
uv run --project tools swbtools probe --json --compact tools/probes/streams-writable.json \
    > crates/engine/tests/data/streams-writable.json
```

- `crates/engine/tests/streams.rs` runs the cases of both probe files twice in virtual time and compares with
  Chromium. `DEPARTURES` lists the differences with the reason (for this file: the order of the reads of the
  dictionaries' members). `SWB_STREAM_CASES=a,b` runs some cases; `SWB_STREAM_DUMP=dir` writes swb's answers of each
  case to `dir/FILE-CASE.json`, for a comparison by hand.
- `crates/web/tests/streams.rs`: the cases of both files give the same answers with and without the GC stress mode;
  writers, transforms, text streams and pipes that a page drops leave the heap (also pipes that wait for a read, a
  write, `ready` or a signal); a pipe in progress keeps both streams alive when the page holds only the source's
  controller, the resolve function of a pending write, or the controller of the signal; the readable queue of a
  transform counts in the heap as it grows; a pipe whose shutdown begins while a chunk waits for its write, with a
  destination that is no longer writable, settles only after its action (a source `cancel` of 20 ms; review of
  step 5.2); 10,000 chained `pipeThrough` (a chunk through all, a cancel back to the source) and 10,000 pipes whose
  signals are the signals of the previous destinations' controllers on a thread with a stack of 4 MiB in a debug
  build.
- `crates/web/src/streams/text_streams.rs`: unit tests of the surrogate pairs that two chunks split.
- `crates/automation/tests/videojs.rs`, `the_search_dialog_opens_as_in_chromium`: the click on the search button of
  the fixture `fixtures/js/videojs` opens the dialog whose module extends `TransformStream`; the record is
  Chromium's (`data/videojs-search-dialog.json`).
- `just wpt streams` and `just wpt bodies`: the files `streams/piping/*.any.js`, `streams/writable-streams/*.any.js`,
  `streams/transform-streams/*.any.js` and `encoding/streams/*.any.js` have Chromium's number, except the test of a
  byte stream in `piping/abort.any.js` (no byte streams) and `encoding/streams/decode-utf8.any.js`, which stops at
  its `SharedArrayBuffer` tests (swb has none) before the two tests of transferred buffers. Chromium crashes on
  `piping/error-propagation-backward.any.js`; swb passes its 36 tests. `transform-streams/cancel.any.js` fails in
  both but one test: Chromium 148 has no `cancel` of a transformer, and swb follows it.
- Hostile cases `streams-*` (`tools/swbtools/hostile_cases/streams.py`), new in this step: a pipe of an endless
  stream into a sink that never resolves, writes without end into such a sink, a transform that enqueues numbers
  without end, a transform piped into itself, 10,000 chained `pipeThrough`, a `TextDecoderStream` fed without end
  and one that a pipe feeds without end, and 10,000 pipes chained through their signals.

### Bodies as streams (M22 step 5.3)

`Request.body` and `Response.body` as `ReadableStream`s, `new Response(stream)`, the methods of the Body mixin on a body with a
stream, `clone()` with a tee, and `Blob.stream()` (ADR 0058 section 4), on bodies that are complete when they are made.

- `tools/probes/streams-bodies.json` (18 cases; the 7 of step 1 and 11 new ones, three equal runs of `swbtools probe --json
  --compact`) with Chromium's values in `crates/engine/tests/data/streams-bodies.json`:

```
uv run --project tools swbtools probe --json --compact tools/probes/streams-bodies.json \
    > crates/engine/tests/data/streams-bodies.json
```

  New cases: `order-late` and `order-early` (the order of the settlement of 17 reads of bodies against 4 microtasks, a message
  and two timers, queued after the call or before it: a read of bytes settles in the next task, a Blob, a clone or a page's
  stream in the second, an error in the first microtask), `order-clone` (also the original after a `clone()`, a body whose
  stream a page made, a Request), `order-microtasks`, `body-states` (`bodyUsed` and `locked` after each
  kind of read, the messages of a used or locked body, `new Request(request)`), `clone-bodies`, `consume-callbacks` (a `pull`
  that reads or clones the response, a reader that is taken first, chunks of every kind of view, a queue of 20,000 chunks),
  `blob-streams` (chunks of a Blob), `request-stream-messages`, `worker-bodies` and `fetch-bodies` (a `HEAD` response, an empty body, an abort).
  The generator is not in the repository: the JSON file is the source.
- `crates/engine/tests/streams.rs` compares the three probe files with Chromium (`SWB_STREAM_CASES`, `SWB_STREAM_DUMP`; the
  resources of a case are served as text files). `DEPARTURES` lists for this file: no byte streams, no compression streams, a
  request with a stream as its body (the messages for `keepalive`, `no-cors` and `fetch()`), and `type: 'x'`.
- `crates/web/tests/streams.rs`: the probe cases of the file that need no network give the same answers in the GC stress
  mode; a `text()` whose response the page dropped settles across collections (bytes, a stream that a timer fills, a clone);
  responses, clones, reads that wait for nothing and Blob streams that a page drops leave the heap; callbacks that change the
  state during a read; a chunk whose buffer the page detached fails the read (review of step 5.3).
- `crates/web/tests/fetch.rs` and `file_api.rs`: the departures of "`body` is `null`" and "no `Blob.stream()`" are gone.
- Hostile cases `streams-text-of-endless-stream`, `streams-text-of-a-long-queue`, `streams-bodies-nobody-reads`,
  `streams-body-cloned-in-a-loop` and `streams-blob-stream-large` (`tools/swbtools/hostile_cases/streams.py`).
- `just wpt bodies` and `just wpt streams` (window and worker): the files of the bodies, `Blob-stream`, `textstream` and the
  response streams have Chromium's number except the tests that the notes of the step list.

### Bodies from the network in parts (M22 step 6)

The body of a `fetch()` response that arrives in parts (ADR 0058 section 5): the head first, collect and stream mode, an
abort and a `cancel()` in each state, a lost connection, the limits, virtual time.

- `tools/probes/fetch-bodies.json` (6 cases, three equal runs in Chromium 148): `network-steps`, `broken-body`,
  `abort-states`, `null-body-statuses`, `text-without-response` and `empty-coded-body` (a 200 with `Content-Encoding`
  `gzip` or `br` and no bytes: an empty body, no error). They need a body that the server sends in steps, so the
  case server of the probe tool has two keys of a resource: `parts` (a list of `[delay_ms, text]`: more of the body after
  `text`, each part after its delay) and `cut` (`true`: the `Content-Length` promises 100 bytes more than the body has, and the
  connection closes after the last part: a connection that breaks in the body). `probe_cases.py` parses them,
  `probe_server.py` (`_send_parts`) sends them. Chromium's answers are in `crates/engine/tests/data/fetch-bodies.json`;
  `probe --with-swb` gives the same 21 values for swb, and the tests below check them; the virtual-time runner of
  `crates/engine/tests/streams.rs` cannot send a body in steps, so the file is not in it.
- `crates/engine/tests/fetch_network.rs`: real time against `swb_net::test_server` (the engine's tests have the feature
  `test-server`; a route now also answers its path with a query). The first part is read before the end (a server that
  stalls after 64 KiB; also in a dedicated worker); `cancel()`, an abort of an unread body, an abort during a read and the
  collection of a dropped response close the connection (the server's count of live connections); a lost connection errors
  the stream with `TypeError: network error` and rejects `text()` with `TypeError: Failed to fetch`; back pressure (the bytes
  that the server could send while the page does not read settle near 6 MB on this machine, the test allows 32 MiB; reads let
  it go on); 40 endless bodies in stream mode do not keep a small `fetch()` from its answer; `text()` of an endless body stops
  at the budget; 30 unreachable bodies of 10 MiB do not fill the budget (the collection that a full budget asks for:
  for a request that does not fit, and for a part that does not fit, each test fails without its collection). Added in
  the review of the step: 8 bodies that trickle (16 bytes, then the server waits) do not keep a 9th `fetch()` from its
  answer (stream mode leaves the pool at the first read of `body`), and neither do 8 more after 32 such streams were
  cancelled (a cancel gives back the place among the 32 streaming bodies); one `AbortController` for 3,000 `fetch()`
  calls (bodies read, or dropped unread) keeps the heap near its start; an abort still errors an unread body, a stream and
  a stream whose response was collected. The tests wait for states (the server's counters, the page's answers), never for
  a fixed time, except the two pool tests, which give the 9th `fetch()` 10 s.
- `crates/net/src/incoming.rs` (unit tests): readers with their own positions, the budget, one wake-up until the runtime
  looks, the wait for room in stream mode, a cancel during the wait, a staged body, the stream hook.
- `crates/net/src/loader.rs` (unit tests, a fetcher whose body blocks in its read): stream mode moves the worker out of
  the pool while it blocks, a cancel gives back its place among the streaming bodies, past 32 a body stays in collect
  mode, a panic of the body's reader fails the body and leaves no job behind. `crates/net/src/network/decode.rs`: an empty
  body with a content coding is a clean end; a body that arrives one byte at a time is decoded.
- `crates/web/tests/documents.rs` (`a_retired_document_drops_the_bodies_that_it_shows`): a body that a document shows in
  parts leaves the runtime's table when the document leaves its frame.
- Hostile cases (`tools/swbtools/hostile_cases/fetch_bodies.py`, server mode `mixed` with the new path `/endless...`):
  `fetch-endless-unread`, `fetch-endless-slow-readers`, `fetch-many-unread-bodies`, `fetch-clone-loop-arriving`,
  `fetch-text-of-endless`.

### The outline and `border-radius` (M22 step 7.1)

`tools/probes/outline-radius.json` (87 cases: 78 outline cases and 9 border baselines, 300 x 300): an element of 100 x 100 px with an
outline of each style, radii of 0, smaller and larger than offset + width, elliptical and percentage radii, offsets
from -60 to 20 px, `corner-shape`, and the CSS of the progress bar of git.kernel.org's challenge. Each case takes a
screenshot step (`{"shot": "s"}`); `uv run --project tools swbtools probe tools/probes/outline-radius.json
--shots-dir DIR` writes Chromium's `CASE-s.png`. There is no `--with-swb` comparison of shots: render the same HTML
with `swb --headless --screenshot` and count the pixels that differ. The rule that the shots gave (outer radius =
radius + offset + width, inner = radius + offset, for corners whose radii are above 0) is tested by
`outline_radii_grow_by_the_spread` (`crates/paint`) and `the_outline_follows_the_border_radius`
(`crates/engine/tests/page.rs`, the display list). Hostile cases: `outline-radius-huge-values`,
`outline-radius-negative-offsets`, `outline-radius-10000-dashed-dotted`.

### Exit tests (M15 to M27)

**M15 exit test (step 7b2).** `crates/automation/tests/m15_exit.rs` has one module per works item of M15 (the
map of the tests, probe files, budgets and hostile cases that check the item, in the module docs) and the tests
for what the map found missing. Run it with `just test-media` (or `cargo test -p swb-automation --features
swb/media -p swb --test m15_exit`); the hero tests need `fixtures/js/videojs-player` and the feature `media` and
print `skipped: ...` otherwise; the test of item 12 for the build without media runs only there (`just test`);
the probe-file check of item 11 and the key list of item 5 read files and run in every build. Gap tests, each
against Chromium runs of a scenario of `tools/player/steps/` (`digits`, `time`, `volume`, `fullscreen-exit`; the
first view is the first group of `menus`), three runs without picture-in-picture: `the_first_view_has_chromiums_state`
(`data/m15-exit-first-view.json`), `the_volume_slider_gives_chromiums_states`
(`data/videojs-player-volume.json`, `plog.py groups`), `the_time_display_follows_the_playhead_by_chromiums_rule` (the
rule of `display_fits`, checked on Chromium's rows in `data/m15-exit-time.json` by
`the_rule_of_the_time_display_holds_in_chromiums_rows`), `every_digit_seeks_to_its_tenth_as_in_chromium`
(`data/videojs-player-digits.json`), `the_fullscreen_button_leaves_fullscreen_as_in_chromium`
(`data/videojs-player-fullscreen-exit.json`, `plog.py fullscreen`). `every_case_of_the_probe_files_has_an_answer_and_a_test`
reads the case lists of the 14 probe files of M15 (122 cases): each case needs an answer in
`crates/engine/tests/data/`, and a test that names it or runs the whole file; a case that the test of its file skips
is listed in the exit test with the reason and the covering test or backlog line. The new scenarios' steps are in
`data/videojs-player-groups-steps.json` (`swb_run.py group-steps-data`; `GROUP_EXTRAS` has their waits). The
scores of the other targets with JavaScript on and off are measured with `just compare` and `swbtools compare
--js --all` (the numbers are in the ADR notes of step 7b2).

**M16 exit test (step 4b).** `crates/automation/tests/m16_exit.rs` has one module per works item of M16 (the
map of the tests, probe cases, answer files, tool runs with their numbers and hostile cases that check the item,
in the module docs). It lives in `swb-automation` next to `onefm.rs` and reads files only, so it runs in every
build: `cargo test -p swb-automation --test m16_exit` (with media: `cargo test -p swb-automation --features
swb/media -p swb --test m16_exit`; `just test` and `just test-media` run it). Items 2, 3 and 5 are
real-time runs with sound on the private daemon (`media-gui`, `live-headless`, `live-chromium`: "Live
streams (M16 step 1a)"), so their modules name the runs and the
numbers. Three guards (their rules are in the module docs of the file): `every_test_of_the_maps_exists`,
`every_probe_case_of_m16_has_an_answer_and_an_item` (the cases of `live-audio.json` and `live-forms.json`:
the counts are in "Live streams in swb" and "Live stream forms"; the comparison is `swbtools live-cases`)
and `the_hostile_live_cases_are_in_the_set`. A new case in a probe file needs its
answer (`swbtools live-answers`) and an entry in a module's `CASES`. The scores of the other targets with
JavaScript on and off and the hostile sets are run by `just compare`, `swbtools compare --js --all` (and `--js
--swb TARGET/release/swb videojs videojs-player` for target 9 with media) and `just hostile` and `just
hostile-media` (the numbers are in the ADR notes of step 4b).

**M17 exit test (step 4b).** `crates/engine/tests/m17_exit.rs` has one module per works item of M17 (the map of
the tests, probe cases, answer files, tool runs with their numbers and hostile cases that check the item, in the
module docs). It lives in `swb-engine` next to `smil.rs`, `svg_text_dash.rs` and `clock_frames.rs` and reads files
only: `cargo test -p swb-engine --test m17_exit` (`just test` runs it). The JS fixture of the clock is committed, so
nothing skips. Items 5 (GUI CPU, frames per second, damage) and 8 (the other targets, the hostile set) have tool runs
(`swbtools gui-latency senko-clock --js`, `animation-cpu senko-clock --js` for Chromium, `just compare`, `swbtools
compare --js --all`, `just hostile`); the module docs name them and the numbers. Guards: `every_test_of_the_maps_exists`,
`every_probe_case_of_the_clock_has_an_answer_and_an_item` (the 44 cases of `smil-clock.json`, by item: `first-view-*` 1,
`motion-*` and the cases of the clock's redraws 2, `theme-*` 3, `narrow-*` 4), `the_hostile_smil_cases_are_in_the_set`
(the 19 cases of `hostile_cases/smil.py`) and `every_entry_of_the_step_1_hostile_list_is_mapped` (the table
`HOSTILE_LIST`: each entry of the step 1 list names its cases or says why it has none). A new case in `smil-clock.json`
needs its answer (the probe tool) and an entry in a module's `CASES`; a new hostile SMIL case needs an entry in
`HOSTILE`. `clock_frames.rs` holds the deterministic tests of item 5 (virtual time, painted frames): region frames equal
full renders, paths are skipped, each tick asks for a frame, a frame lays nothing out, the damage lies in the clock's
box, and the console has no error.

**M18 exit test (step 7b).** `crates/engine/tests/m18_exit.rs` has one module per works item of M18 (the racing game,
target 12): the map of the tests, probe cases, answer files, tool runs with their numbers and hostile cases that check
the item, what each compares with Chromium and what no test checks. It lives in `swb-engine` next to `canvas_2d.rs`,
`canvas_text.rs`, `race_frames.rs` and `fixture_scores.rs`, and reads files only (the game's fixtures are committed;
`race_game.rs` of `swb-automation` is read as source): `cargo test -p swb-engine --test m18_exit` (`just test` runs it).
Items 5 (the GUI: frames per second, CPU, damage; step 6's runs) and 9 (the other targets, the hostile set; step 7a's
runs) have tool runs: `swbtools gui-latency super-on-and-off-road --js --trace race-drive --settle 10`, `animation-cpu
super-on-and-off-road --js --query ?demo` for Chromium, `just compare`, `swbtools compare --js --all`, `just hostile`.
Item 3 also has the ignored release test (`cargo test --release -p swb-automation --test race_game -- --ignored`: the two
cases whose tasks pass 3.9 s; `just check` does not run it, the exit test checks that it is ignored and that its cases
are the `EXCLUDED` ones). Guards: `every_test_of_the_maps_exists`, `every_game_case_has_an_answer_and_an_item` (the 54
cases of `race-game.json`, by item: loading and title 1, menus 2, race 3, driving 4, text 6),
`every_canvas_case_has_an_answer_and_an_item` (the 108 cases of `canvas-2d.json`: item 8, and item 6 for the font and
text cases), `the_hostile_canvas_cases_are_in_the_set` (the 28 canvas cases of `hostile_cases/canvas.py` that M18
had, six kinds; the file has 35 now, with M19's 7 `canvas-stroke-*` cases, which `m19_exit.rs` guards),
`the_waf_script_of_ars_technica_has_no_canvas_gap_error` (`CANVAS_GAP_ERRORS` is empty) and
`the_game_fixture_is_ratcheted_at_one`. A new case in `race-game.json` or `canvas-2d.json` needs its answer (the probe
tool) and an entry in a module's list; a new hostile canvas case needs an entry in `HOSTILE` and in a kind.
`fixture_scores.rs` `the_racing_game_without_javascript_is_chromiums_screenshot` is the deterministic test of item 7
(every pixel of the JS-off page within 2 levels of Chromium's screenshot).

**M19 exit test (step 6b).** `crates/engine/tests/m19_exit.rs` has one module per works item of M19 (the strategy game,
target 13: 1 the interface, 2 boot and title, 3 strokes, 4 start and the mouse, 5 the minimap and the panels, 6 the
keyboard, 7 the GUI, 8 hostile pages and the other targets), in the form of the M18 exit test: the map of the tests, probe
cases, answer files, tool runs with their numbers (step 6a's `compare --all`, `compare --js --all`, `just hostile`, and
steps 5 and 5b's GUI runs), the departures and what no test checks. It reads files only (`rts_game.rs` and `focus_fixup.rs`
of `swb-automation` are read as source; the game's fixtures are committed): `cargo test -p swb-engine --test m19_exit`
(`just test` runs it). Guards: `every_test_of_the_maps_exists` (also the other hostile cases of M19), the ignored
test of all 35 game cases and the subset that `just check` runs (`the_ignored_test_of_all_cases_is_ignored_and_the_subset_covers_each_item`:
a case of each of the items 2, 4, 5 and 6), `every_game_case_has_an_answer_and_an_item`,
`every_stroke_case_has_an_answer_and_belongs_to_item_3`, `every_interface_case_has_an_answer_and_belongs_to_item_1`,
`the_hostile_stroke_cases_are_in_the_set` (the seven `canvas-stroke-*` cases, five kinds),
`the_game_test_counts_a_console_error_as_a_difference` and `the_game_fixture_is_ratcheted_at_its_score_after_step_3`.
A new case in one of the probe files needs its answer (the probe tool) and an entry in a module's list; a new hostile
stroke case needs an entry in `HOSTILE` and in a kind. The helper `check_probe_cases` of `common/exit_guards.rs` serves
this file and `m18_exit.rs`. Item 7 has the GUI runs of steps 5 and 5b; the owner's own play in the GUI comes after the
maintenance of M19.

**M20 exit test (step 8b).** `crates/automation/tests/m20_exit.rs` has one module per works item of M20 (the YouTube
watch page without playback, target 14: 1 the first view with JavaScript on, 2 the script heap, 3 images, 4 the
interactions, 5 JavaScript off, 6 the GUI, 7 hostile pages and the other targets) and the verdict of each in its docs
and in the table at the top of the file. It lives in `swb-automation` next to `youtube_watch.rs` and reads files only
(`cargo test -p swb-automation --test m20_exit`; `just test` runs it): the sources, the probe files, the answers, the
committed JS-off fixture and `fixtures/scores.json`. It needs no local fixture, so it runs in every build; the YouTube
tests themselves (`youtube_watch.rs`, the YouTube preview of `animated.rs`) skip without `fixtures/js/youtube-watch`.
Items 2, 4 and 6 have the heap numbers, the interaction records and the GUI runs of steps 6b, 7a to 7c and 8a; the module
docs name them. Guards: `every_test_of_the_maps_exists` (also the ignored `time_the_frames` and every hostile case that item
7 names), `every_probe_case_has_its_answer_and_an_item` (the cases of `dom-cdata.json`, `web-navigator-connection.json`,
`flex-whitespace.json`, `webkit-line-clamp.json`, `inline-block-baseline-scroll-child.json`, `avif-images.json`,
`avif-selection.json`, `animated-timing.json`, `-loops.json`, `-frames.json`, `animated-youtube.json`, `document-all.json`
and `document-all-frames.json`: Chromium's answers as rows, keys or the test's source; a file that the tool compares only
says so), `every_animation_behavior_case_has_a_covering_test_or_a_backlog_line` (the 26 cases of `animated-behavior.json`
have no stored answer), `the_capture_steps_of_the_page_are_each_run_by_a_test`, `the_hostile_cases_are_in_the_set_and_each_has_a_kind`
(the 11 `avif-*`, 15 `animated-*`, 6 `document-all-*` and 9 line clamp cases, and every case whose description says "M20"),
`the_javascript_off_row_of_the_page_is_at_least_its_score_of_the_works_list` and `the_youtube_tests_assert_the_heap_bound_of_item_2`
(`youtube_watch.rs` keeps its bound of 460 MiB, under 90 % of the 512 MiB limit, and its three heap tests call it). A new
case in a probe file of M20 needs an entry in a module's `PROBES` (and its answer); a new hostile case of M20 needs a kind in
`item7_hostile::KINDS`. The gap tests of the step: `fixture_scores.rs`
`the_youtube_watch_page_without_javascript_is_close_to_chromiums_screenshot` (at least 0.995 of the pixels within 32 levels of
Chromium's screenshot: 0.9951) and `animated_images.rs` `draw_image_draws_the_current_frame`; the review added the record
`CONSENT` to `youtube_watch.rs` `the_comments_load_and_match_chromium_through_the_scroll` (the consent dialog shows at the load
and "Reject all" hides it, against Chromium's records in `CONSENT_CHROMIUM`). Item 6 is met since the owner's try of the live
page in the GUI after the maintenance of M20 (2026-12-16); no test opens the live page.

**M21 exit test (step 2).** `crates/automation/tests/m21_exit.rs` (`cargo test -p swb-automation --test m21_exit`; `just test` runs it) holds the verdicts of the 4 works items of M21 (the fix of fullscreen during playback on the YouTube watch page; no playback fixture and no playback test, by the owner's decision): 1 and 4 by the owner's try of the live page, 2 by the tests of `TESTS`, 3 by the snapshot and the run of the whole hostile set (the numbers are in the file). Guards: `every_test_of_the_map_exists` (the tests of `TESTS` and the cases of `HOSTILE`) and `the_probe_case_of_the_root_has_chromiums_answer`. It reads files only.

**M22 exit test (step 7.3).** `crates/automation/tests/m22_exit.rs` (`cargo test -p swb-automation --test m22_exit`; `just test` runs it) holds the verdicts of the 9 works items of M22 (dedicated workers, `crypto.subtle`, streams and bodies, `fetch()` bodies in parts; target 15, git.kernel.org behind its Anubis challenge): items 1 to 8 are met (with listed departures for 2, 4, 5 and 6; item 8 is the run of the whole hostile set, a timing run: 845 cases, 811 ok, 1 known failure, 33 media cases skipped), and item 9 (the owner's try, 2026-12-20: target 15 accepted). Each module of an item maps its tests, probe files and cases, answer files, tool runs, hostile cases and departures. The works list names the probe files `web-workers.json`, `workers-modules.json` and `workers-hls.json` (36 cases); steps 3.1 to 3.6 added `worker-global.json`, `workers-thread.json`, `workers-network.json` and `workers-graphs.json` (40 cases), and the exit test maps all of them. Guards: `every_test_of_the_map_exists`, `every_probe_case_has_its_answer_and_a_test` (the 14 probe files of M22 and the one case of `web-module-graph.json`; a case without a test needs a reason that starts with `backlog:` or `tool:`), `the_departure_tables_have_the_sizes_of_the_maps`, `the_hostile_cases_are_exactly_the_named_ones` (67 cases, 68 with the one of `osm_gaps.py`: a new case needs an entry), `the_wpt_ratchet_is_at_least_the_numbers_of_96fe4c66` (`tools/wpt/scores.json`: streams 1,712, bodies' directories, crypto 1,572, workers 103, total 4,634) and `the_scores_of_the_fixtures_are_at_least_the_ones_of_the_end_of_m21`. Item 7's numbers come from `just compare` and `swbtools compare --js --all` in the release builds of 96fe4c66 and of 00fe611c (a second tree with its own target directory; Chromium's JS references from `out/js-reference`). The file reads files only, so it runs in every build and without the local fixtures.

**M23 exit test (step 9b).** `crates/automation/tests/m23_exit.rs` (`cargo test -p swb-automation --test m23_exit`; `just test` runs it) holds the verdicts of the 9 works items of M23 (WebGL2 through swb's own GPU process and shader checker, pointer lock, the voxel game "Sunvale"; target 16): items 1, 3, 5, 6, 7, 8 and 9 are met, 2 and 4 are met with listed departures; item 9 is the owner's try (target 16 accepted on 2026-12-24) with the owner's decision to keep `webgl` off by default. Each module maps its tests, probe files and cases, answer files, tool runs, hostile cases and departures. `webgl-design.json` (67 cases) is mapped case by case to its answer (SwiftShader in `crates/web/tests/webgl/chromium-swiftshader.json`, llvmpipe in `crates/engine/tests/data/webgl-llvmpipe.json`, the shader data in `crates/glsl/tests/data/chromium-webgl-design.json`) and its test. Guards: `every_test_of_the_map_exists`, `every_probe_case_has_its_answer_and_a_test` (a case without a test needs a reason that starts with `backlog:` or `tool:`), `the_departure_tables_have_the_sizes_of_the_maps`, `the_hostile_cases_are_exactly_the_named_ones` (14 cases), `the_khronos_score_is_at_least_the_numbers_of_item_4`, `the_scores_of_the_fixtures_are_at_least_the_ones_of_a7e2ced6` and `webgl_is_not_a_default_feature` (in every `Cargo.toml`, a line that names `webgl` is a comment, a one-line definition of the feature, `required-features = ["webgl"]` or the name of the test target). Items 1, 2, 7 and 8 rest on tool runs (steps 7b, 8a, 8b, 8c, 9a and 9c) as well as tests: the GUI scenario tests of `gui-voxel` and `gui-pointer-lock` skip unless `SWB_WEBGL_BINARY` names a `webgl` binary, which no recipe sets. Item 7's numbers come from `swbtools compare --all` and `compare --js --all` in the release builds of 2c206756, a7e2ced6 and its `webgl` build (step 9a); step 9c showed that the empty map of `js-osm-zagreb` under load is older than M23. The file reads files only, so it runs in every build, also without the feature `webgl` and without a GPU. The guard helpers that it shares with `m22_exit.rs` (`test_problem`, `table_entries`, `check_hostile_files`) are in `crates/engine/tests/common/exit_guards.rs`.

**M24 exit test (step 6d).** `crates/automation/tests/m24_exit.rs` (`cargo test -p swb-automation --test m24_exit`; `just test` runs it) holds the verdicts of the 9 works items of M24 (page zoom): items 1, 3, 4 and 9 are met; 2, 5 and 8 are met with listed departures; item 6 is met with the owner's decision not to build rule B (2026-12-26); item 7 is partly met (YouTube's zoom step takes 570 ms, owner: backlog). Each module maps its tests, probe files and cases, answer files, tool runs (with their step and numbers), hostile cases, departures with their backlog lines and what no test checks. The 361 cases of the four probe files of M24 (`zoom-chromium.json`, `zoom-scale.json`, `zoom-images.json`, `wikipedia-widths.json`) are claimed by prefix in the maps. Guards: `every_test_of_the_map_exists` (Rust tests in their source, also behind features, and the Python tests of `tools/tests/`), `every_probe_case_has_its_answer_and_a_test` (a case without a test needs a reason that starts with `backlog:` or `tool:`; a new `zoom-*` probe file without a map fails), `the_departure_tables_have_the_sizes_of_the_maps`, `the_backlog_lines_of_the_maps_exist`, `the_zoom_constants_are_chromiums`, `the_trace_presses_the_six_keys_of_item_7` and `the_scores_of_the_fixtures_are_at_least_the_ones_of_item_6`. Items 6, 7 and 8 rest on the tool runs of steps 6b and 6c (`compare --scale`, `gui-latency`, `hostile --zoom`), item 5 also on `gui-zoom` and `gui-zoom --robust`, which need a display; the file reads files only.

**M25 exit test (step 6).** `crates/automation/tests/m25_exit.rs` (`cargo test -p swb-automation --test m25_exit`; `just test` runs it) holds the verdicts of the 8 works items of M25 (small features from the fork): items 4, 6, 7 and 8 are met; items 1, 2, 3 and 5 are met with listed departures (the rows of `referrer_probe.rs`, `blob_sync_probe.rs`, `script_interfaces.rs`, `resource_timing_probe.rs` and the tables of the Exif, conic gradient and static position tests, each with its backlog line). Each module maps its tests, probe files and cases, answer files, tool runs (with their step and numbers), hostile cases, departures and what no test checks. The 356 cases of the 12 probe files of M25 are claimed by prefix in the maps. Guards: `every_test_of_the_map_exists`, `every_probe_case_has_its_answer_and_a_test` (a case without a test needs a reason that starts with `backlog:` or `tool:`; a case that a `family!` test runs needs a prefix of one of its calls), `the_departure_tables_have_the_sizes_of_the_maps`, `the_backlog_lines_of_the_maps_exist`, `the_hostile_cases_are_exactly_the_named_ones` (29 cases in `referrer.py`, `blob_sync.py`, `compression.py`, `resource_timing.py`, `rules_exif_conic.py` and `raster_threads.py`), `the_benchmark_rows_of_item_4_exist` and `the_scores_of_the_fixtures_are_at_least_the_ones_of_item_8`. Items 4 to 8 rest on tool runs (`vm_bench`, `just snapshot`, the raster timings, `just compare`, `compare --js --all`, `just hostile` in the default, media and WebGL builds); the file reads files only.

**M26 exit test (step 9).** `crates/automation/tests/m26_exit.rs` (`cargo test -p swb-automation --test m26_exit`; `just test` runs it) holds the verdicts of the 10 works items of M26 (DOM members, XML, the 2D canvas): items 2 and 10 are met; items 1 and 3 to 9 are met with listed departures (the rows of `computed_set_keywords.rs`, the tables and tolerance files of the three canvas tests, and the `departures()` of the XML, XPath, font, custom element, control and view tests, each with its backlog line or ADR section). Each module maps its tests, probe files and cases, answer files, tool runs (with their step and numbers), hostile cases, departures and what no test checks. The 128 cases of the 15 probe files of M26 are claimed by case name in the maps; the 10 cases of `web-xml.json` (M12) run in tests since step 2 and are checked the same way. Guards: `every_test_of_the_map_exists`, `every_probe_case_has_its_answer_and_a_test` (a probe without an answer file has an empty `answers` field and its test holds Chromium's values), `the_departure_tables_have_the_sizes_of_the_maps` (rows of tables and tolerance files; calls of `line` and `add` for the tests whose departures are code, so a loop counts once), `the_backlog_lines_of_the_maps_exist`, `the_hostile_cases_are_exactly_the_named_ones` (57 cases in `set_keywords.py`, `xml_documents.py`, `xpath.py`, `font_faces.py`, `custom_internals.py`, `control_members.py`, `declarative_roots.py`, `canvas_paths.py`, `canvas_effects.py` and `canvas_bitmaps.py`), `the_answers_have_the_counts_of_the_verdicts` and `the_scores_of_the_fixtures_are_at_least_the_ones_of_item_10`. Item 10 rests on tool runs at `76f0820a` (`just compare`, `compare --js --all`, `just hostile` in the default, media and WebGL builds); the file reads files only.

**M27 exit test (step 7).** `crates/automation/tests/m27_exit.rs` (`cargo test -p swb-automation --test m27_exit`; `just test` runs it) holds the verdicts of the 7 works items of M27 (the probe tool's sockets, `WebSocket`, `EventSource` and `BroadcastChannel`, editable content, `execCommand`, motion, the clipboard and compositions, the exit): items 1 and 7 are met; items 2 to 6 are met with listed departures (the `DEPARTURES` of the three socket probe tests, and the rows of `departures.json` (69 of the typing cases, 67 of the commands), `html_departures.json`, `query_departures.json` and `editing-input-departures.json`, each with its reason and its backlog line or ADR section). Each module maps its tests, probe files and cases, answer files, tool runs (with their step and numbers), hostile cases, departures and what no test checks. The 1,950 cases of the 15 probe files of M27 are claimed in the maps: the socket files by the `family!` tests of their probe tests, the editing files by one test each (the answers are lists with a row for each case (`editing/*.json`), objects keyed by the case name (`design.json`, the three files of `crates/automation/tests/data/editing-*.json`) or the table of the test (`editing-focus.json`)). Guards: `every_test_of_the_map_exists`, `every_probe_case_has_its_answer_and_a_test`, `the_departure_tables_have_the_sizes_of_the_maps`, `the_backlog_lines_of_the_maps_exist`, `the_hostile_cases_are_exactly_the_named_ones` (34 cases in `sockets.py`, `event_streams.py`, `editing.py`, `editing_commands.py` and `editing_clipboard.py`) and `the_scores_of_the_fixtures_are_at_least_the_ones_of_item_7`. Item 7 rests on tool runs at `f8377da9` (`just compare`, `compare --js --all`, `just hostile` in the default, media and WebGL builds); the JavaScript rows are a verdict, with the backlog item "`compare --js senko-rts` is bimodal". The file reads files only.

**The shared helpers of the exit tests (M27 step 7).** `crates/engine/tests/common/exit_guards.rs` holds the helpers of the guards of `m24_exit.rs` to `m27_exit.rs`: the types of the maps (`Named`, `Answer`, `How`, `Part`, `Probe`), `check_probe` (the count of the cases, the claim of every case by one part, the counts of the parts, the answer of each case and the cover by a test or a reason that starts with `backlog:` or `tool:`, and that each answer file holds exactly the cases that the parts give it), `cover_problems`, `claims` (a name, a prefix that ends with `-`, or `*`), `Files` (the parsed answer files), `backlog_items`, `test_problem` (a `#[test]`, a `family!` test or a Python `def`), `families`, `table_entries`, `table_rows` and `check_hostile_files`. An answer is one of: the probe's answer file (`Answer::Probe`; none when `answers` is empty), a file of `cases` (`Cases`), an object keyed by case name whose test names the case (`Object`) or the file (`Keyed`), a list with a row for each case (`List`), a row of the test (`InTest`), or a tool run (`Tool`). A new exit test uses these; it does not copy them.

## Hostile-page set

swb must never panic, hang or exhaust memory on content from the network.
The set in `tools/swbtools/hostile_cases/` (one module for each topic, `core.py` for the shared types and helpers; a case name is its function name, and since M25 no case name carries a milestone prefix such as `m25-`) has one page for each limit
that an ADR documents (floats, tables, grid, masks, transforms, scroll
containers, SVG images, inline SVG, counters, custom properties, box depth, web
fonts), each sized
just past the limit so that the limit acts, and some generic pages (deep
nesting, very long words, `1e30px` lengths, thousands of `:has()` rules, long
`var()` chains, huge lists; cascade layers (M10 feature 1, ADR 0007):
`@layer` blocks nested 3,000 deep, a layer name of 200,000 segments and
1,000 names of 1,000 segments, 100,000 layer names and 100,000 anonymous
layers past the limit of 65,536 layers, and 3,000 layers of `!important` and
`revert-layer` rules over 5,000 elements; `layers-*`), lines with
`vertical-align: top` and `bottom` (M10 sub-feature 8a: 10,000 nested
line-relative boxes, 50,000 on one line, 20,000 lines with them and 20,000
inline `li` items; `vertical-align-*`), pages that make the
parse in steps with
JavaScript on pause many times (`parse-steps-*-js-on`), the `WindowProxy` (M9
feature 12a: 1,000,000 different names read through it, a chain of 1,000
proxies over it, a loop of objects with it as their prototype;
`window-proxy-*-js-on`), the cross-origin objects (M9 feature 13a,
`cross-origin-*-js-on`: every property of 1,000 frames, 1,000,000 caught
`SecurityError`s and a same-origin control, writes to a `Location` in loops, a
cross-origin window in prototype chains and as the target of `Proxy` objects, the
functions of 256 realms), the runtimes per origin (M9 feature 13b, `agents-*-js-on`,
replayed origins: 40 frames of 40 origins, a frame at its heap limit, two frames at the
page's heap cap, an endless loop in each task, a removal during a timer loop, an `unload`
that never ends, a chain A > B > A > B to the depth limit, 1,000 frames of one origin, a
sandboxed frame that makes 900 frames, a top-level navigation in a loop), scripts in frames (M9 feature 12b1: `about:blank`
frames made and removed in a loop, `location.reload()` in `load`, `load`
listeners that append frames without end, 1,000 frames with `contentWindow`
read, 300 navigations of one frame, a frame that removes its own `iframe`, a
retired window used in a loop, viewport reads after style changes, index and
name keys of 1,000 frames, a frame at the heap limit; `scripted-*-js-on`),
nodes across documents (M9 feature 12b2: a subtree moved back and forth to the
node limit, a deep subtree, many wrappers on a moved subtree, the only node of a
frame that the move removes, live lists of a retired document, an `error`
listener that throws across windows; `nodes-*-js-on`),
`backdrop-filter`
(M9 feature 5, ADR 0033: `blur(100px)` on 1,000 nested boxes, viewport-size
boxes with huge lengths and 64 blurs, 3,000 overlapping boxes in a
30,000 px page in a full-page screenshot; `backdrop-filter-*`), lazy images (M9
feature 4, ADR 0032: 100,000 lazy images and a script that scrolls
down in 100 steps, 30,000 lazy images whose `loading` a script toggles 20
times, and 200 nested scroll containers that a script scrolls
(`lazy-*-js-on`)), frames (M9 feature 10a, ADR 0031 section 11: 1,100
`iframe` elements in markup with JavaScript off and on and made by a script,
a frame nested 100 deep through `srcdoc`, a frame that reloads itself with
`meta refresh 0`, a page that embeds its own URL, and 200,000 frames made and
removed by a script with `src` and `srcdoc` changes; and, from the review of
feature 10a, the budgets for frame documents: 1,000 frames with a `srcdoc` of
1 MiB (small elements, and 350,000 elements of 3 bytes), 1,000 frames that
load a file of 10 MiB, 100 frames with 20 big images each, 200 frames with a
style sheet of 5 MB, and a loop that replaces the `srcdoc` of frames and makes
and removes frames, which must not reach the budget; and, from feature 10b,
what frames paint: 1,000 frames over the viewport with big display lists, a
frame past the item budget, frames nested 40 deep with a blur and a rotation,
with an opacity, and with 250 nested translated boxes in each document, frames
with big SVG images and 1,000 frames with one SVG rendering each, viewport
changes with 1,000 visible frames, and 1,000 frames with 40 web fonts each;
input in frames (feature 11): pointer moves, a click and a wheel turn over
1,000 frames over each other (JavaScript off and on), over frames nested to
the limit with a rotation, a rounded clip and a clip path each, 1,010 Tab keys
through 1,000 frames with and without a focusable element, a script that
clicks a link with the `target` of a frame 5,000 times, and 300 clicks on a
link in a frame to its own document;
`frame-*`, `frames-*`), editable content (ADR 0168: eleven commands on everything in a
host with 20,000 spans, lines, paragraphs or list items, and every command on odd
content while an `input` listener changes the document; `editing-*-js-on`), the activation of nested links and buttons (the fix
after M9 feature 15, ADR 0028: 10,000 levels of `a > button > a > ...`, once
without a form and once below a submit button that acts, with a listener on each
level and the click of a script (`click()`, `dispatchEvent`) at the innermost
`span`, in about 1 s; `nested-links-and-buttons-10000-levels-click-js-on`), and
pages with scripts: endless loops in inline scripts (the time limit and the stop
after three), the wrappers and child lists of many nodes, named lookups
on the window after DOM changes, and the event loop (feature 5b):
endless loops in timers, an endless microtask chain, `setInterval(f, 0)`
with a chain of `setTimeout(f, 0)`, the timer limit, 400,000 timers, and
inline scripts that run just under the time limit until the budget of
the document stops them; and scripts that insert scripts (feature 5c): an
endless chain of inline scripts (each runs inside the insertion of the
next, so the recursion budget ends it), a chain of 3,000 external scripts,
and external scripts that each insert two more until 20,000 ran (at most
64 fetches at once). Cases for module graphs (M10 3b-1, ADR 0034 sections 6
and 11): a chain of 10,000 modules, a ring cycle of 10,000, a mesh of 200
modules with 40,000 `export *` edges, a module with 100,000 export names,
`import()` of 100,000 URLs past the module map's 65,536 entries, a
top-level `await` that never settles, and 10,000 inline modules that import
one module (`module-*-js-on`). Cases for the DOM changes of feature 6a: growth
by `appendChild` past the node limit, a chain of 100,000 nested divs
built by `appendChild` top-down and bottom-up (style, layout and paint
run on it; once on a page with a parsed form), 100,000
`getElementById` calls with 100,000 elements of one id, `cloneNode(true)`
of a large tree in a loop, `classList.add` of 100,000 tokens and an indexed loop over them, and lists
that cache children while the DOM changes. Cases for the queries and markup of
feature 6b: `innerHTML` of 50 MB of text and of 30 MB of elements with
long attributes, 2,000,000 elements (the node limit), `querySelectorAll`
on 500,000 elements, selectors with 40 descendant combinators on a chain
of 100,000 divs (the work of a query stops at 100,000,000 steps with a
warning), a loop over a live `getElementsByTagName('*')` list that
changes at each step, `innerHTML` and `outerHTML` of a chain of 100,000
divs, 50,000 `outerHTML` sets, 40,000 `DOMParser` and
`createHTMLDocument` calls, `closest` with failing descendant selectors on
a chain of 100,000 divs, a selector list of 200,000 entries on 5,000
elements, and a drain loop over `children` and `childNodes` of
100,000 children. Cases for the form controls of feature 6c: 100,000
reflected attribute accesses, a form of 100,000 controls with 100,000 named
lookups, a select of 100,000 options with `add` and `remove`, a value of
24 MB, 400 writes of 5 MB to the values of controls (the budget of 32 MiB
ends the task), 6,000 appended radio buttons that a script checks, and
30,000 `option.selected` writes. Cases for the input of feature 6d1: a
`click()` from inside its own handler and a chain of 20,000 elements that
click the next one (the click-in-progress flag and the recursion budget),
100,000 writes of `on*` attributes and properties with 200,000 calls of the
handlers, `focus()` on 100,000 inputs in a loop with a `:focus` rule (the
restyle waits for the flush), and a `submit` handler that calls
`requestSubmit()` and `submit()` and a `reset` handler that calls
`reset()`, with a loop of 100,000 `requestSubmit()` calls. Cases for the
style from scripts of feature 7a: 4,000 times "append an input to a page
of 20,000 elements and `focus()` it" (one element's style per check),
20,000 `element.style` writes each followed by a read and `focus()` on a
page of 50,000 elements, huge values (`cssText` of 800,000 declarations,
a 10 MB custom property, a `font-family` of 1,000,000 names, a 10 MB
invalid width), 100,000 `setAttribute('style')` writes with reads and
100,000 elements with an inline style, and 200,000 custom properties in
one `cssText` with 10,000 `setProperty` calls. Cases for
`getComputedStyle` (feature 7a2): a loop of `element.style` writes and
reads of a value that layout resolves on a page of 50,000 elements (the
task ends at its time limit), `getComputedStyle` of every element of a page
of 100,000 elements in one task, and layout queries in a task and in a
timer while 300 web fonts load. Cases for the geometry of scripts
(feature 7b): a loop of `element.style` writes and `offsetWidth` reads on
a page of 50,000 elements, the rectangles and offsets of every element of a
page of 100,000 elements, 1,000,000 script scrolls with reads between
them, `elementFromPoint` at every second px of the viewport, and huge and
non-finite scroll offsets on a page 1e9 px high. Cases for the
rendering update of feature 7b2: a `requestAnimationFrame` loop that
changes and reads layout in each of 120 frames of virtual time, a
callback that never returns (three time limits stop the scripts),
`innerText` of a page of 260,000 elements, and 1,000,000 `matchMedia`
calls with 100,000 lists that have listeners. Cases for the lazy
interfaces: every global name read in 1,000 rounds (as an identifier, as
`window[name]`, with `getOwnPropertyDescriptor`), and every interface
name deleted, overwritten or redefined before its first use, then 32,000
elements of 16 kinds created, checked against their constructors and
appended. Cases for feature 8a1: 100,000 `pushState` and `replaceState`
calls with objects as state followed by 100,000 `location.hash` changes
with `popstate` and `hashchange` listeners (the history keeps 50 entries,
all 100,000 events run), a `hashchange` handler that sets the hash
again, and `structuredClone` of a chain 200,000 levels deep (a
`RangeError` at 4,096), an array of 150,000 objects, a map of 100,000
entries, four buffers of 16 MB and a string of 8 MB. Cases for feature 8a2:
endless `requestIdleCallback` loops (one with idle time, one with a timeout
of 1 ms), 1,100,000 idle callbacks requested in one task (the limit of
1,048,576 ends it), 400,000 `performance.mark` calls with details and
measures while two observers wait (the buffer and the queues keep 131,072
entries), `TextDecoder` on a 60 MiB buffer, a 100 MiB buffer (a `RangeError`)
and 64 chunks in stream mode, and `getRandomValues` over its limit 100,000
times with 200,000 `randomUUID` calls. Cases for feature 8b: `setItem` in
loops past the quota of both storages (errors caught, the loop goes on; the
limit of 100,000 keys), and 100,000 distinct cookies through
`document.cookie` and a read loop with a full jar, and 400 cookies of
4,000 bytes (these open an `http:` page from a replayed fixture; see `url`
below). Cases for feature 10b (`*-js-on`): 5,000 `XMLHttpRequest` calls to a
server that never answers, and 100,000 that are aborted at once; 40
doublings of a `Blob` and 100,000 slices of slices; 100,000
`URL.createObjectURL` calls without `revokeObjectURL`; a `FormData` of
300,000 entries sent 20 times; `FileReader.readAsDataURL` of a blob of 48 MiB
20 times; 100,000 `navigator.sendBeacon` calls (the quota of 64 KiB); and a
chain of 100,000 images, each made in the `load` handler of the one before.
Cases for M9 feature 1: a flood of `window.postMessage` to the own window
(100 messages of 4 MiB and 200,000 small ones in one task, and a listener
that posts a message for each message that it gets: the queue keeps 65,536
messages and 256 MiB, ADR 0031 section 11). Cases for M9 feature 2
(`document-write-*`, ADR 0028 sections 8 and 16): a script that writes
itself (nesting stops at level 22), one that writes two copies of itself
(the bound of 100,000 written scripts ends the doubling), 3,000,000 small
writes and five of 16 MiB behind a pending script (the waiting text is
bounded at 64 MiB), and 600,000 `writeln` calls (the node limit stops the
parser). Cases for M9 feature 6 (`cssom-*`, ADR 0028 section 10): 100,000
`insertRule` calls with a style query after each (the task time limit ends
the loop), `deleteRule(0)` over 60,000 rules and `insertRule(…, 0)` of
60,000, a selector list of 200,000 classes and 100,000 declarations in one
rule, `@media` text nested 100,000 deep (the parser's limit of 64), grouping
rules nested by `insertRule` in a loop (refused at 64 levels), and the
`cssRules` of 10,000 sheets read through `document.styleSheets` in five
rounds; review fixes: one rule of 1.8 MB inserted 300 times, 300 `style`
elements of that size and 300 `rule.style.cssText` of 100,000 declarations
(the limit of 128 MiB of estimated style data that scripts make, ADR 0028
section 16; the first one took 29 GB before), and 20,000 `appendMedium`
calls; second fix round (the bound follows the parsed form and every
`rule.style` write): 200,000 `insertRule('.aN{all:initial}')` and the same with
six shorthands (a rule takes 13 KB and 8 KB parsed for 20 and 80 bytes of
text; 1.6 GB before for the first), 1,000,000 `setProperty` calls of 1 KB
values on one rule, and 100,000 rules set to `cssText = 'all: initial'`;
then 300 rules set to a `selectorText` of 20,000 classes. The cases with
timers pass `--settle-ms`, so that the timers run after the load.

```
just hostile                    # all cases; builds the release binary first
just hostile floats-many        # named cases
uv run swbtools hostile --list  # cases, limits and descriptions
uv run swbtools hostile --keep  # keep the pages of passing cases
uv run swbtools hostile --zoom 5  # each case in a 1280 x 800 window at 500 %
```

`--zoom Z` (M24 step 6a; 0.25 to 5) runs each case as a 1280 x 800 window
at page zoom Z: `--size` is the CSS viewport `scaled_viewport(VIEWPORT, Z)`
(as `compare --scale`) and `--scale Z`, so the device raster stays 1280 x
800 and the cases keep their limits. At Z = 1 the command line is the one
without the option. The results go to `out/hostile-zoom-Z/`. A case with
its own `--size` or `--scale` is skipped (two today). The known failures are
those of 100 %: one that passes at a zoom is printed as `passes (known
failure at 100 %)` and does not fail the run. It works with
`--media`, `--webgl-build` and `just hostile --zoom 0.25 [NAMES]`. At
500 % a long page becomes much taller in CSS px: a full-page case can
reach the screenshot cap (`backdrop-filter-many-in-long-page`, 1.12 GiB,
backlog), and some limits do not act at 25 % and 500 % (inactive, the
case passes).

For each case the runner writes the page to `out/hostile/NAME/` (`index.html`,
extra files, `swb.log`, the box dump and the screenshot), runs
`swb --headless --test-fonts --size 1280x800 --dump-boxes ... --screenshot ...`
on it, one case at a time, and prints one line: name, wall time, peak
resident memory, result. The directories of passing cases are deleted unless
`--keep` is given.

| Result          | Meaning |
|-----------------|---------|
| `ok`            | Exit status 0, within the time and memory limits. |
| `slow`          | Over the time limit (default 5 s), or killed at twice the limit. |
| `memory`        | Over the memory limit (default 1 GiB), or killed at the cap. |
| `panic`         | Exit status 101 or "panicked" in swb's log (also panics that swb catches). |
| `error`         | Another failure (a crash by a signal, a non-zero exit status, or the case sets `forbid_log` and swb logged that warning: a limit acted too early). |
| `inactive`      | The case sets `expect_log` and swb did not log that warning: the limit did not act (the limit changed, or the case does not reach it). |
| `known failure` | The case is marked as a known failure and fails. This is a pass. |
| `unexpected pass` | A known failure that now passes. This is a failure: remove the mark. |

The exit status is 1 if a case fails that is not a known failure, or a known
failure passes (like `tests/layout/known-failures.txt`). A watchdog polls
`/proc/PID/status` every 50 ms and kills swb (the whole process group) after
twice the time limit, or when its memory exceeds twice the memory limit (at
most 4 GiB), so that a bug cannot take the machine down. Times have the
resolution of the poll interval. The peak memory is the kernel's high-water
mark of the resident set; for runs shorter than a few polls it is the
`ru_maxrss` of the child, which includes the runner's own memory (about
50 to 90 MiB too high). The set has 845 cases (M22) and 853 with the 8 WebGL cases of M23 step 5a4b, which a build without the feature
skips. A run of the whole
set takes about 22 minutes on a release build without media (M22
maintenance: 811 ok, 33 media cases skipped, 1 known failure). The known
failure is `nest-div-100000` (`hostile_cases/generic.py`): html5ever's tree
builder is quadratic in the nesting depth (50,000 divs 3 s, 100,000 divs
13 s).

M12 feature 2 added three cases (`hostile_cases/osm_gaps.py`):
`image-data-huge-sizes` (sizes past the limit of `ImageData` and 500 failed
allocations of 1 GB), `workers-10000-with-large-messages` (10,000 `Worker`
objects that each get 300 objects and a transferred buffer) and
`gif-without-color-table-large-screen` (GIFs of 65,535 x 65,535 and 16,000 x
16,000 pixels without a color table and without pixel data: refused from the
header; one of 4,000 x 4,000: decoded).

M12 feature 3b added four cases to `hostile_cases/inline_svg.py`:
`inline-svg-many-symbol-uses` (100,000 `use` of a symbol of 5 shapes, past the
limit of the instance elements), `inline-svg-symbol-chains` (a chain of 200
symbols that use the next, a symbol that uses itself, a cycle of two),
`inline-svg-rotated-symbol-clips` (20,000 rotated `use` of a symbol, past
the limit of clip paths that need a layer) and `inline-svg-huge-symbols`
(sizes, view boxes and percentages of 1e38 and 1e-38 in nested viewports).

M17 step 2 added seven cases (`hostile_cases/svg_text.py`):
`svg-text-many-elements` (100,000 `<text>`, past the limit of 50,000 shapes),
`svg-text-very-long` (one text of 400,000 characters, past the limit of 50,000
characters of text), `svg-text-huge-font-sizes` (1e9, 1e30, 1e-30, 3e38 px,
filled, stroked and dashed, in a rotated and scaled `<svg>`),
`svg-text-position-lists` (lists of 10,000 entries, 3,000 `<tspan>`s with their
own lists), `svg-text-deep-tspans` (400 nested `<tspan>`, past the limit of
32), `svg-text-tiny-dashes` (stroked text, a line of 1e6 px and a circle of r
= 1e5 with dashes of 0.0001 px: drawn solid with one warning) and
`svg-text-outline-budget` (10,000 wide glyphs at 200 px in 5 texts, past the
limit of 1,000,000 outline segments).

M17 step 3a added eight cases (`hostile_cases/smil.py`, ADR 0049):
`smil-10000-animations-on-one-attribute` and `smil-10000-svgs` (2 s of the
frame loop each), `smil-100500-animations-by-innerhtml` (past the limit of
100,000 animation elements), `smil-tiny-durations-repeating` (1 ns, 1 µs and
1e-300 s durations, repeat counts of 1e308), `smil-hostile-times` (begins of
minus and plus 10^308 s, `NaN`, `INF`, `setCurrentTime()` with 1e300 and 3e38),
`smil-svg-replaced-every-frame` (an animated SVG replaced by `innerHTML` in
25,000 frames: the timelines of removed `svg` elements stay at about 10,000),
`smil-nested-groups-animated` (2,000 nested animated groups, past the depth
limit of 64) and `smil-odd-structures` (animations on the `svg` itself, in
`defs`, `clipPath` and `foreignObject`, `animate` inside `animate`, `href` to
itself).

M17 step 3b added 11 cases to `hostile_cases/smil.py` (ADR 0049 section 9):
`smil-values-of-a-million-entries` (`values` and `keyTimes` of 1,000,000
entries; lists of colors, dash lists and paths of 150,000 entries, past the
limit of 100,000; 10,000 additive and accumulating animations on one
attribute), `smil-begin-list-of-100000` (a `begin` and an `end` list of
100,000 entries, and 1,000 animations with 1,000 entries each),
`smil-paths-of-100000-segments` (`d` and `points` of 99,000 segments animated,
and path data with garbage), `smil-nested-groups-10000` (10,000 nested groups
with two additive `animateTransform` each), `smil-nested-svgs-5000` (5,000
nested `svg` elements with timelines, `width` and a `viewBox` animated to 0 and
negative sizes), `smil-set-attribute-loop` (100,000 `setAttribute` calls of
`dur`, `begin` and `values` on one animation among 10,000 others),
`smil-set-attribute-with-reads` (the same with a style read at each of 20,000
steps), `smil-set-attribute-with-seeks` (with `setCurrentTime()` at each of 5,000
steps), `smil-resource-structures` (animations in `symbol`, `marker`, `mask`,
`pattern`, `clipPath` and `defs`, 1,000 uses of an animated symbol, `href` to
nothing, to a `symbol` and empty), `smil-geometry-extremes` (the size and
`viewBox` of the root, `r`, `cx` and `x` with 0, negative, 1e300, `NaN` and
garbage; singular and huge matrices of `scale`, `skewX`, `skewY`, `rotate` and
`translate` on a group, a shape and a `use`) and
`smil-clock-theme-button-1000` (the clock's theme button clicked 1,000
times: `update()` makes a new SVG with its animations each time).

**Media builds of the set** (M14 feature 10a). The set builds without the
feature `media` by default (`just hostile`): media loads fail at once
there. `just hostile-media [NAME...]` builds the media release binary
(`just build-media`) and runs the cases that play media (`Case.media`;
default: all 41 of them, 18 of M14, 8 of M16 step 3b1 and 15 of M15 step
7b1) with `swbtools hostile --media --swb target/release/swb`. The 33
cases with `media_only` are skipped by a binary without media. The release binary is then a media build until the
next `just build`. Cases with `media_only` (their log needs decoded media)
are skipped by a binary whose `--version` does not name FFmpeg, with a
line `skipped (needs a media build: just hostile-media)`. `swbtools
hostile --list --media` lists them. The cases of feature 10a:
`media-16-videos-at-the-frame-size-limit` (the frame budget: 3 of 16 runs
at 8192 x 4352 hold frames, the others wait; limit 3,072 MiB, 2.4 to 2.6
GiB measured, 3.2 to 3.7 GiB without the 2-thread rule, over 16 GB before
10a), `media-16-videos-that-switch-to-the-frame-size-limit` (a WebM that
declares 16 x 16 and switches to 8192 x 4352: three runs grow their
reservation, 13 fail with code 3; limit 3,072 MiB, 2.0 to 2.2 GiB
measured), `media-frame-size-above-the-limit` (16400 x 16 and 8192 x 4416:
code 4), `media-endless-body` (the file in a 200 without a length, then an
open connection: no error at 12 s since M16 step 2b, `readyState` 0; before it code 3 after 10 s; real time),
`media-endless-skip-body` (the file, then endless MP4 `free` boxes: within
the byte budget), `media-range-lie-start` and `media-range-lie-total`
(`Content-Range` lies from the second answer on; the cases check the
final state), `media-1000-videos-that-decode` (1,000 paused 1280 x 720
videos through the 16 places in 1,000 s of virtual time: both budgets
hold; 1.6 GiB), `media-100-streams` (MP4 and Ogg fail, WebM keeps 16
streams), `media-stalled-open` (a server that never sends a byte: since M16 step 2b no
error, one `stalled` at 3.24 s of page time; before it code 3 after 10 s).

**WebGL builds of the set** (M23 steps 5a4b, 5b2 and 5b3, ADR 0060 section 11; `hostile_cases/webgl.py`, and
`hostile_cases/webgl1.py` with the case of ADR 0180). The 11 cases with
`Case.webgl` need a build with the feature `webgl`: a binary whose `--version` does not say `webgl: in this build`
skips them with a line `skipped (needs a WebGL build: just hostile-webgl)`. `just hostile-webgl [NAME...]` (and `just
check-webgl`) runs them with the test build (`target/debug/swb`, as `just test-webgl` builds it): `swbtools hostile
--webgl-build --swb target/debug/swb` (not `--webgl`, which names Chromium's renderer). With a WebGL build the
runner gives every case the environment of llvmpipe (Mesa's EGL vendor file, `SWB_TEST_EGL_VENDOR_FILE` overrides
it; `LIBGL_ALWAYS_SOFTWARE=1`; `LP_NUM_THREADS=2`; `webgl.swb_llvmpipe_environment`), which the GPU process inherits,
so no case runs on a GPU; `Case.env` adds the case's own variables. The memory of a case is swb's high-water mark plus
the resident memory of its child processes (the GPU process) in each sample. The pages run in real time (the
deadline is real time), log `mse-ok NAME` at their end and `mse-fail` when a count is not what ADR 0060 says. Debug
build, 2026-12-22:

| Case | What | Time, memory (limit) |
|---|---|---|
| `webgl-buffers-past-the-memory-limit` | 24 buffers of 64 MiB: 15 fit, 9 `OUT_OF_MEMORY` (one warning); 40 uploads of 16 MiB; the same 15 fit again; the context draws | 1.9 s, 1,208 MiB (2,048) |
| `webgl-textures-past-the-memory-limit` | 8192 x 8192 RGBA8 textures until the page's 1 GiB is full; 16384 x 16384 RGBA32F and a 2048^3 array: `OUT_OF_MEMORY` | 1.2 s, 977 MiB (2,048) |
| `webgl-1000-contexts` | 1,000 contexts in one task: 16 live, 984 lost (one warning), their events in later tasks, no restore | 7.4 s, 668 MiB (1,536) |
| `webgl-draw-of-2-31-vertices` | `drawArrays(POINTS, 0, 2^31-1)` on 16 x 16, deadline 1.5 s: llvmpipe's memory grows at about 2.4 GB/s up to the GPU process's data limit (3 GiB, about 2.4 GiB resident); the deadline ends the process; lost and restored; `drawElements` of 2^31-1 indices: `INVALID_OPERATION`. On macOS the context refuses the `drawArrays` call too (`INVALID_OPERATION`, ADR 0180 section 6), and the page expects that there (`navigator.platform`) | 6.1 s, 2,506 MiB (3,584) |
| `webgl-endless-shader` | the endless fragment shader on 16 x 16, deadline 1.5 s: lost at the deadline, restored on a new process, draws there | 6.1 s, 205 MiB (1,024) |
| `webgl-lost-and-restored-in-a-loop` | each restore draws the endless shader again: 3 losses, 2 restores, then no WebGL for the page (blamed 3 times) | 12.1 s, 203 MiB (1,024) |
| `webgl-many-programs` | 1,100 programs (1,024 linked, 76 `OUT_OF_MEMORY`), 4,200 shaders (4,096 live, 106 `OUT_OF_MEMORY`) | 1.1 s, 343 MiB (1,536) |
| `webgl-resizes-in-a-loop` | 300 resizes in one task (one resize reaches the GPU process), then 20 tasks between 20000 x 20000 (4939 x 4939 by the memory rule) and 64 x 32, each with a draw and a present | 15.5 s, 1,879 MiB (3,072) |
| `webgl-framebuffers-and-queries` | M23 step 5b3: renderbuffers of 4 GiB and 1 GiB (`OUT_OF_MEMORY`), 2^31-1 samples, a 256 MiB multisampled renderbuffer that the GPU process clears, blits with rectangles of 2^31-1 and -2^31 (also from the multisampled drawing buffer), 70,000 queries (65,536 made), one query ended 2,000 times in a task, a query left active, an active query deleted, 100,000 syncs, a renderbuffer deleted while attached to a framebuffer that is not bound; the results come in a later task, the context draws | 5.2 s, 595 MiB (3,072) |
| `webgl1-hostile-draws` | ADR 0180 section 6, a WebGL 1 context with its 11 extensions: indices with the largest value of each type past arrays of 3 vertices, counts and offsets near 2^31 and 2^32, instances with an array of one element, a texture that WebGL 1 does not sample on every unit with 300 draws, more attachments and draw buffers than the limit, one depth texture at the three depth and stencil points (`FRAMEBUFFER_UNSUPPORTED`), 3,000 vertex array objects, five shaders that WebGL 1 refuses; the context stays and draws. **Never run on Linux** | macOS, software renderer: 1.9 s, 72 MiB (2,048) |
| `webgl-texture-uploads` | M23 step 5b2: sizes of 2^31-1, a 4 GiB RGBA32F image (`OUT_OF_MEMORY`), unpack parameters near 2^31 with small views and `null`, offsets near 2^31 in sub uploads and copies, image sources in every state, an upload of 64 MiB and 16 KiB in parts that reads back; the context draws | 1.1 s, 478 MiB (3,072) |

`SWB_GPU_DEADLINE_MS` (100 to 5,000; `crates/swb/src/webgl.rs`) shortens the deadline of the GPU process's replies
of a WebGL build; only the hostile cases use it. The limits of a WebGL case may go up to the runner's cap (4,096 MiB),
as for `media_only`: its GPU process counts too.

**The live cases of M16 step 3b1** (works item 8; ADR 0047 notes of step 3b1; the module
`hostile_cases/media.py`, the stations in `tools/swbtools/hostile_live.py`, which `hostile.StallServer`
runs in the modes `live-*`; tests `tools/tests/test_hostile_live.py`). Eight `media_only` cases on stations
that misbehave in one way, with the committed streams `live-mp3.mp3` and `live-aac.aac`. The runner has no
other memory probe than the peak resident memory of the process (`rss_limit_mib`, the high-water mark of the
kernel); the page and the pipeline of one element take 93 to 99 MiB, so a limit of 130 MiB leaves 30 MiB
and fails a byte source that reads on into its cache of 64 MiB. Real time: the pages start the audio with
one click (`play()` of an `audio` element needs user activation; swb's `muted autoplay` is for `video`) and
wait (`steps_args`); the timers of the page run, so a page that did not stay responsive logs `no-timer`.
`media-live-stream-faster-than-real-time` (a station that sends as fast as the client reads, for ever: the
byte source reads a window of 2.25 s of media, the rest stays in the socket; `readyState` 4, the media time
moves; 95 MiB against 130 MiB; a rate of 50 times the bit rate would add only 5 MB in the 10 s of the case),
`media-live-stream-stops-after-the-head` (6 KiB and no more, the connection open: `stalled` once, no `error`,
no `ended`, the page's timer runs), `media-live-mp3-with-garbage-between-frames` and
`media-live-aac-with-garbage-between-frames` (1 to 400 seeded random bytes between every 12th frame at 4
times the bit rate: the audio decoder reports the damage and the element fails with code 3, as ADR 0047
section 11 says; no hang; Chromium's answer to such a stream is not measured), `media-40-live-streams-at-once`
(28 stations with a burst and then the bit rate, 12 silent ones that send only their head: 16 elements play,
the 12 silent ones fail with code 2 at 10 s under the contention of the places, 12 wait for a place; the
page's timer runs; 277 MiB against 400 MiB), `media-live-aac-at-a-huge-bit-rate` (valid silent AAC frames
of 7.7 KB at 96 kHz, 5.8 Mbit/s, padded with data stream elements: the element plays, 105 MiB against 200
MiB; the window follows the measured rate to 1.6 MB and is capped at 15 MiB, which only the unit test of
`swb-net` reaches), `media-live-ogg-with-a-jump-of-the-timestamps` (the granule positions of the Opus pages
jump by 3e9 after the first page with audio, CRCs made again: plays the 2 s, 94 MiB) and
`media-live-stream-that-ends-with-a-reset` (12 s of audio and a TCP reset (`SO_LINGER` 0): `waiting` and
`stalled` once, no `ended`, no `error`, `paused` false).

**The cases of M15 step 7b1** (ADR 0048 sections 4, 5, 8, 9 and 10; modules `hostile_cases/mse.py`, `text_tracks.py`
and `fullscreen.py`). The pages of `mse.py` write their segments in the script (`LIB`: a fragmented-MP4 writer for
an H.264 track, and `app`/`rm` that await `updateend`) or embed the test segments of `fixtures/media/mse/` as
base64, and make the page check what its limit does: a failed check calls `console.warn('mse-fail ...')`
(`forbid_log`), the end of the script `console.warn('mse-ok NAME ...')` (`expect_log`), so a hang or a stop ends
with `inactive`. Cases with `media_only` need a media build and a decoder or `SourceBuffer`s (a default build
skips them); the others run in both. All of them run with `--js --virtual-time --settle-ms 60000` (appends and
events take no virtual time). Peak memory is from three runs of the media build (equal within 3 %), time from the
same. The step also marked the M14 case `media-controls-click-flood` `media_only`: a default build logs
`control clicks ok none 2` and the case failed with `inactive` in a full default run.
- Appends (`media_only`). `mse-broken-test-segments` (`v-1-badsize`, `v-1-noise`, `v-1-truncated` between good
  segments while the muted element plays, three rounds each, and a control: `badsize` is a `moof` that claims
  16 MiB and holds the later bytes, no error; `noise` ends with `error` at its own append, the next append
  throws `InvalidStateError`, `video.error` 3; `truncated` fails at the next append; 0.15 s, 107 MiB).
  `mse-hostile-boxes` (a `moof` of 16 MiB + 1 and one of 4 GiB with 1 MiB after the header, a `trun` that counts
  1,000,000 and 4,294,967,295 frames in a box of 10, 100,001 frames in a `moof`, a frame of 16 MiB + 1, an `avcC`
  of 64 KiB + 1, a `moov` with a box nested 100,000 levels, 66 init segments with different `avcC`: the page
  checks `error` for each, except the nested `moov`, whose unknown boxes the parser skips whole without
  recursion (the reader has a fixed depth, section 8; the page accepts `update` or `error` there and checks
  only that the append ends); the 65th configuration fails; 0.25 s, 180 MiB).
  `mse-boxes-that-claim-more` (an `mdat` and a `free` box that claim 4 GiB, then 16 appends of 8 MiB each: all
  succeed, `buffered` keeps the 10 frames of the `mdat`; 0.10 s, 119 MiB). `mse-segment-that-never-ends` (a
  `moof` that claims 16 MiB and gets 1 MiB, then 5,000 appends of one byte, each of which must end `update`
  (5 KB cannot reach the quota of a video buffer; only the audio part reaches a quota); in an audio buffer 1 MiB
  appends throw `QuotaExceededError` after 11 MiB (the page checks 10 to 12 MiB accepted); 20 buffers that each
  hold 16 MiB - 8 bytes, bounded by the RSS limit; 0.25 s, 340 MiB).
  `mse-appends-past-the-quota` (4 MiB frames: 37 appends fit in 150 MiB and later ones throw; with a `remove()`
  of the oldest 20 s at each error, 400 appends succeed; audio: 118 x 100 KB; 0.45 s, 460 MiB).
  `mse-many-source-buffers` (the 33rd buffer of a source and the 4,097th of a document throw; 100 rounds of 32
  removed and added; 129 sources; 0.05 s, 101 MiB). `mse-many-attached-sources` (66,000 sources attached in turn
  with revoked URLs: all open, records are freed; 0.80 s, 203 MiB). `mse-tiny-frames` (two `moof` of 100,000
  frames in one append, five of those appends fit, the sixth throws `QuotaExceededError` or ends with `error`
  at 1,000,000 frames; the page checks that `buffered` counts exactly 1,000,000 frames; 1.1 s, 250 MiB). `mse-worst-overlap` (200,000 one-frame GOPs, then 100,000 key frames that each replace one:
  the work limit of 1,000,000,000 steps fails the append after 5.6 to 6.0 s in total, `time_limit_s` 20; 210
  MiB). `mse-time-extremes` (`timestampOffset` of NaN and +-Infinity throws `TypeError`; offsets of +-1e300 and
  +-9007199255 s and a `tfdt` of 2^60 and 1e15 ticks fail the append; +-9007199254 s and a `tfdt` of 8e14 go in;
  the append window at 0, NaN, negative, Infinity, 5e-324 and 1.8e308; `remove()` with bad arguments; 0.05 s, 128
  MiB). `mse-remove-splits-ranges` (15,000 key frames, 5,000 awaited `remove()` of two frames in three: 5,000
  ranges, no refusal; the next append that adds a range fails; 0.5 s, 117 MiB). `mse-lifecycle-loop` (350
  rounds of seven kinds of calls while an append is in flight: `endOfStream()`, `abort()`,
  `removeSourceBuffer()`, `removeAttribute('src')` with `load()`, a replaced `src`, `remove()` of the element, a
  reopening append; only `InvalidStateError` comes; 0.7 s, 300 MiB). `mse-element-removed-while-playing` (the
  element leaves the document in its `updateend`, `timeupdate` and `playing` listeners during 80 appends; 0.05
  s, 100 MiB).
- API objects (both builds). `mse-many-object-urls` (`createObjectURL` of `MediaSource` objects throws at 16,384
  URLs and a revoked URL frees its place (the page checks both); 100,000 loose and 70,000 kept sources pass
  the 65,536 records (the warning in the log proves the bound, the page checks no state: an unattached
  source is `closed` anyway; the memory limit watches the rest); 0.85 s, 140 MiB).
- Text tracks (`text_tracks.py`; both builds except the last). `vtt-file-limit` (a file of 4 MiB + 1 gives
  `error` ("TooLarge"), one of exactly 4 MiB loads and keeps 100,000 of its 155,000 cues; the limit is 4 MiB since
  step 4a, not the 16 MiB of section 9). `vtt-100001-cues` (one cue dropped with a warning; a cue text of 64 KiB
  + 1 is cut; `getCueAsHTML()` of 100,000 nested tags gives 64 levels; 0.25 s, 165 MiB). `vtt-add-cue-limits`
  (the 100,001st `addCue` and the 257th text track throw `QuotaExceededError`, 300 `track` elements list 256, a
  cue that moves 10,000 times; 0.15 s, 160 MiB). `vtt-times-and-modes` (cue times of +-1e300, a negative
  duration, NaN; 300,000 flips of `mode`: before step 7b1 each flip kept a `change` event, 8 million flips in 3 s
  took 760 MiB, now at most 65,536 wait and the others are dropped with a warning; the engine test
  `a_flood_of_mode_changes_queues_a_bounded_number_of_change_events` in `crates/engine/tests/vtt_tracks.rs`
  has the count; 0.2 s, 100 MiB).
  `vtt-list-events-flood` (review fix: 40,000 rounds of a `track` element that is appended, read and removed,
  with `addtrack` and `removetrack` listeners; one event for each add and each remove, at most 65,536 of both
  wait and the others are dropped with a warning; 1,191 MiB for 1 million rounds before the bound; the engine
  test `a_flood_of_track_elements_queues_a_bounded_number_of_list_events` counts exactly 65,536).
  `vtt-cue-retime-flood` (`media_only`, review fix: 70,000 moves of the start of an active cue over a playing
  video in one task; one `enter` for each move, at most 65,536 plus two per cue (65,538) wait and the others
  are dropped with a warning, `cuechange` still fires and the cue stays active; 1,408 MiB for 12 million moves
  before the bound; the engine test `a_flood_of_cue_retimes_queues_a_bounded_number_of_enter_events`, media
  build, counts exactly 65,538).
  `vtt-1ms-cues-playing` (`media_only`: 2,000 back-to-back cues of 1 ms and a hidden track of 100,000 cues over a
  looping video, 6 s of virtual time: 7,400 `cuechange` events, 6,000 `enter`; 2.0 s, 316 MiB).
- Pointer lock (`pointer_lock.py`; both builds; M23 step 7a). `pointer-lock-loop` (5,000 rounds of a request and
  an exit in one task, 5,000 more from `pointerlockchange`, with motions between), `pointer-lock-many` (20,000
  elements, the lock moves on from `pointerlockchange`, a second request of a task rejects with
  `InUseAttributeError`), `pointer-lock-remove` (3,000 elements, each removed in its own `pointerlockchange`
  handler) and `pointer-lock-motion` (2,500 motions and 100 clicks while locked, exits and requests from the
  `mousemove` handler); each page checks its counts and that its timer fires.
- Fullscreen (`fullscreen.py`; both builds; each lasts as long as its `--steps`, so `time_limit_s` 20).
  `fullscreen-request-loop` (the handlers of `fullscreenchange` and `fullscreenerror` request again without end
  after one click: about 240 rounds in 2.5 s, one for each rendering update; the page checks one successful
  request, two `fullscreenchange` events and that its timer fires; the queue bounds (256 calls, 1,024 events) are
  tested in `crates/engine/tests/fullscreen_hostile.rs`; 2.6 s, 80 MiB). `fullscreen-nested-frames` (30
  `allowfullscreen` frames, requests from the innermost, a removal of the outermost `iframe` in a
  `fullscreenchange` handler; the page checks only that the five clicks arrived and the timer fired, the state is
  printed; 2.6 s, 110 MiB). `fullscreen-removed-in-handler` (200 clicks, each makes an element, requests
  fullscreen and removes it in its `fullscreenchange` handler: 400 events; the page checks no element left, 20
  clicks at least and at most two requests that never settled; 5.1 s, 80 MiB).

**Virtual time inside a task and the focus fixup (M19 step 4a; module `hostile_cases/virtual_time.py`, 3 cases, `--js
--virtual-time`; ADR 0028 section 7).** `virtual-time-endless-wait` (`while (performance.now() < 1e12) {}`: the work
of the loop moves the page time, 1e12 ms are out of reach, the task ends at the 5 s limit, the next script reports a
finite, positive time; expects `time limit`; 5.1 s, 79 MiB), `virtual-time-many-reads` (3 million calls of
`performance.now()`, `Date.now()` and `new Date()`: no step back, finite; 0.6 s, 130 MiB) and
`focus-fixup-100000-changes` (100,000 rounds of a new button, `focus()`, `display: none` and every 1,000th a layout
read: the loop ends in 2.1 s, 190 MiB, and the focus is on the body after two frames).

**Canvas 2D (M18; module `hostile_cases/canvas.py`, 28 cases, all with `--js`; `canvas-huge-sizes-js-on` of
`inline_svg.py` is the 29th canvas case; each page reports its end with `console.warn('canvas done ...')`).**
Core cases (ADR 0051 section 7): `canvas-huge` (canvases of 100,000 x 100,000, 32,768 x 1
and 20,000 x 20,000 px get no bitmap; expects the warning `larger than swb allows`), `canvas-many` (2,000 canvases
of 1,024 x 1,024 px against the document's 512 MiB; expects `hold too much memory`; 0.1 s, 333 MiB),
`canvas-huge-get-image-data` (`RangeError` before any allocation for 50,000 x 50,000 and 2^31 - 1 x 2),
`canvas-million-fill-rects` (a million `fillStyle` sets and `fillRect` calls; 0.3 s), `canvas-deep-save-stack`
(1,000,000 `save()` calls past the stack of 262,144), `canvas-nan-and-infinite-arguments` (NaN, infinities and
1e308 in every call), `canvas-width-in-a-loop` (100,000 size resets with fills; 1.1 s) and `canvas-big-redrawn` (a
4,096 x 4,096 canvas scaled pixelated to the window, 20 rotated fills with composite operations in animation
frames, `--frame-loop-ms 5000`; 5.1 s, 240 MiB).

`drawImage` cases (ADR 0051 sections 7 and 9; release build):
`canvas-draw-image-one-pixel-scaled` (a 1 x 1 canvas drawn to an 8,192 x 8,192 canvas and to a 2e9 x 2e9 px
destination, 60 times with the three qualities, the first a `high` draw of 805 M units that now falls back to
`low`; the later draws do not fit and are skipped, so no `did more than`; 1.6 s, 340 MiB),
`canvas-draw-image-into-itself` (100,000 draws of a canvas into itself with five operations; 0.8 s),
`canvas-draw-image-big-into-itself` (the same on a 4,096 x 4,096 canvas: a copy of 64 MiB each time, counted in
the work budget; expects `did more than`; 0.25 s, 197 MiB), `canvas-draw-image-bad-rectangles` (200,000 calls
with NaN, infinities, 1e308 and 1e-320 in all forms; 0.25 s) and `canvas-draw-image-tainting-image` (a `file:`
image drawn into 1,000 canvases, each read with `getImageData`: tainted, then readable after a new size; the
page reports `canvas done 1000 1000`; 0.05 s).
Paths, clips and gradients (ADR 0051 section 10): `canvas-path-million-segments` (0.6 s),
`canvas-path-huge-arcs` (0.5 s), `canvas-clip-nested-deep` (10,000 nested mask clips; 1.0 s, 260 MiB),
`canvas-clip-in-a-loop` (1.1 s), `canvas-gradients-many-stops` (1.2 s) and `canvas-gradients-bad-numbers`
(0.9 s). Text, fonts and `toDataURL` (section 13): `canvas-text-megabyte` (0.65 s), `canvas-text-huge-font`
(0.3 s), `canvas-text-many-fonts` (0.5 s), `canvas-fonts-load-in-a-loop` (100,000 `load` and `check` calls;
2.5 s) and `canvas-to-data-url-huge` (huge canvases with and without a context in loops).

The limits depend on the machine, so the set is not part of `just check`.
Implementers run `just hostile` after a change to layout, style, paint or
the DOM, and reviewers run it as part of the review checklist. A failing case
is either a regression or a limit that the change should keep.

To add a case, write a function in the module of its topic in `hostile_cases/` that returns a
`Page(html, files)` and decorate it with `@case(description, ...)`. The
description names the limit and the ADR. Size the page just past the limit
(at most 20 MB; `tools/tests/test_hostile.py` checks this and that names are
unique). Options: `time_limit_s` and `rss_limit_mib` where an ADR documents
a higher cost, `expect_log` (a part of the warning that swb logs when the
limit acts, or a tuple of several; a page that must show that its script
reached its end calls `console.warn`, because the page's `console.log` output is
not in the log), `forbid_log` (a part of a warning that swb must not log; a case
that must show that events keep working uses it), `swb_args` (for example `--full-page`, `--scale 8`, `--js`;
`{dir}` stands for the directory of the case, so that a case can write a
fixture and pass `--replay {dir}`), `url` (the URL to open instead of
`index.html`, for a page that needs an `http:` origin, with a replayed
fixture whose `manifest.json` the case writes; `replay_page` in
`hostile_cases/dom.py` makes one), `server` (the runner starts a local
server and the page reaches it at `http://127.0.0.1:__PORT__/`: `never`
holds each request without an answer, `slow` answers after 2 s, `big` with
60 MiB, `mixed` holds `/never...`, answers `/huge...` with 300 MiB and all other
paths with a short script at once; the media
modes of M14 feature 10a serve the case's files: `endless` (200 without a
length, the file, then the connection stays open for 120 s),
`endless-skip` (the file, then 64 KiB MP4 `free` boxes for 120 s),
`lie-range` and `lie-total` (206 answers to `Range` requests; from the
second answer on the `Content-Range` starts one byte late, or its total
grows by one at each answer; every answer closes after 64 KiB of its body,
so that a client asks again)), `media` and `media_only` (the case plays
media; with `media_only` its log needs a media build) and
`known_failure="reason"` for an open bug. Put the bug in the backlog in
`docs/roadmap.md`; when it is fixed, `just hostile` reports `unexpected pass`
and the mark goes.

## Score metrics

`compare` computes the scores in `tools/swbtools/scoring.py`.

1. **Alignment.** If the tag sequences of both dumps are equal, element *i*
   of Chromium pairs with element *i* of swb. Otherwise the tool aligns the
   sequences: the common prefix and suffix pair directly; the rest is
   aligned with Myers' difference algorithm (the fewest insertions and
   deletions; on ties, deletions from the Chromium sequence come first).
   Only elements with equal tags pair. If the rest needs more than 2000
   edits, `difflib.SequenceMatcher` aligns it instead (faster, but it can
   pair the wrong copies of repeated structures such as table rows). The
   report lists the blocks that differ. With `compare --js`, the elements
   `script`, `style`, `link`, `meta`, `noscript` and `iframe` that have no
   box in their browser do not take part (M9 feature 1): scripts insert and
   remove them at moments that differ from run to run (Chromium put a
   hidden frame at an index that changed between runs), they get no
   partner, count neither as missing nor as extra, and the report's
   differences leave them out. The summary says "tag sequences differ" only
   for the other elements. The scores of `compare` without `--js` do not
   change.
2. **Element scores.** Each Chromium element that has a box counts once.
   It passes if its swb partner has a box and the values differ by at most
   the tolerance (default 2 px):
   - `geometry`: x, y, width and height.
   - `size`: width and height.
   - `relative`: x and y relative to the nearest ancestor (in the Chromium
     tree) that has a box in both browsers, and width and height. One early
     vertical shift then fails only the element that moved, not every
     element below it. Without such an ancestor, absolute positions are
     compared.

   Each score is the fraction of passing elements. With no boxes, the
   scores are 1.
3. **missing**: Chromium elements with a box whose partner has no box, or
   that have no partner. **extra**: swb elements with a box whose partner
   has no box, or that have no partner.
4. **pixels**: the fraction of pixels of the first viewport (Chromium's
   screenshot size) where no color channel differs by more than 32 (0 to
   255). Pixels that are outside swb's screenshot count as different.

Fonts and anti-aliasing differ between the browsers, so `pixels` does not
reach 1. `geometry` is the main metric.

## Known limitations

- Dynamic pages (Hacker News) change between requests. A capture is one
  snapshot. swb's recording pass can replace the HTML that Chromium
  recorded; the third capture step makes the fixture complete again.
- The fixture stores only `content-type` and `location`. Responses that
  depend on other headers (for example `Content-Security-Policy`) behave
  differently from the live site, in both browsers. A replay sends no
  `Cookie` header and has no `Set-Cookie`; with JavaScript on, scripts can
  store and read cookies in an in-memory jar (`document.cookie`, feature
  8b), which a page without scripts leaves empty.
- Record fixtures logged out: a fixture stores the page as the recording
  session saw it, and a page recorded after a login contains session data
  (on Hacker News, the `auth=` tokens of the `logout` and `vote` links).
- The `--full-page` score of `ars-technica` is not reproducible: the
  placeholder images of the article cards differ between Chromium runs
  (0.9558 to 0.9966 on the same swb output; swb's screenshots are
  identical). Compare its text and layout regions, not the score.
- Glyph pixels differ slightly from Chromium's (FreeType): about 1–3 % of
  the ink of a glyph, in both directions, and edges up to about 0.03 px
  away. Glyph positions (advances, kerning, letter-spacing, the quarter
  pixel steps) match; see the `glyph-positions` probe cases.
- Alignment works on tags only. When swb builds a different DOM (for
  example template contents in the tree, or different parser recovery),
  elements in the differing blocks count as missing or extra.

## Automation tests

`crates/automation/tests/headless.rs` starts a `HeadlessBrowser` on a free
port in a thread of the test process and drives it with
`swb_automation::Client` over WebSocket: the senko.net fixture (navigation,
hover, focus, selection, scrolling, screenshots, the box dump), typing
into a form in a local file and submitting it, `cookies.get` and
`cookies.clear`, `page.waitForLoad` timeouts, the error cases of the
protocol, the `Origin` check and the server limits (connections, request
size). `crates/engine/tests/interaction.rs` tests the same interactions
on the engine API directly, with small pages.

`crates/automation/tests/hacker_news.rs`, `craigslist_posting.rs` and
`wikipedia_web_browser.rs` are the exit tests of the M8 targets with
JavaScript on. They load the local fixtures `fixtures/js/hacker-news`,
`fixtures/js/craigslist-posting` and `fixtures/js/wikipedia-web-browser`
(ignored by the repository, see "Capture with JavaScript on"). Without the
fixture the test prints `skipped: ...` and passes; `SWB_JS_FIXTURES=DIR`
names the directory `fixtures/js` of another checkout (an empty directory
shows the skip).
`craigslist_posting.rs` (M8 feature 11d, about 5 s) loads the posting once, on
the legacy path (Chromium without `SharedWorker` and `Intl`, ADR 0028) with the
page clock at the `captured` time of the fixture, and runs the steps of the
page in order: thumbnail 2, zoom in and out, drag, double click, context menu
and wheel on the map, and the toolbar (reply, print, share, "copy URL"). After
the load and after each group it reads one record of the page
(`data/craigslist-posting.js`: relative date, jQuery and Leaflet versions,
`screen.orientation`, `matchMedia`, slide styles, map panes and tile
containers, tile counts, the circle's SVG, mouse events, reply panel, share
menu, print events, errors and unhandled rejections) and compares every key
with Chromium's record of the same steps
(`data/craigslist-posting-chromium.json`, Chromium 148.0.7778.96). The test
also needs no console error at load and, after the steps, only the errors
that Chromium has. The module comment of the test lists the keys that it
skips and why.

`wikipedia_web_browser.rs` (M8 feature 12, about 8 s, mostly the style and
layout runs of the 55 clicks) does the same for the Wikipedia article with
the default settings of the tools: 55 step groups (the Appearance radios with
the root classes and the cookie; pin and unpin of the four menus, also from
their dropdowns; the table of contents toggle by click, `Enter` and `Space`;
a collapsible table and a navbox the same way; the scroll to 2,000 px and a
wheel turn with the sticky containers; the hover on the link `Web_page`, which
shows the link preview with the recorded REST summary and image; the search
box (Codex typeahead, Vue 3): focus, typing "web", `ArrowDown` twice,
`ArrowUp` three times, `Escape`, a click into the box and a click outside,
with the recorded search responses; clicks on table-of-contents links with
the anchor scroll, then `back` and `forward` with `hashchange` and
`popstate`) and the records of `data/wikipedia-web-browser.js`. Rectangles
compare within 3 px, everything else exactly. Since feature 12b the records
have the VisualEditor and Popups keys: the `ve-*` root classes
(`ve-available`), the accesskey link that VisualEditor adds to the body, the
total length of the CSS text in the `style` elements of `head` (the number of
those elements depends on the frames that fall between the module loads, see
ADR 0028), the absence of Popups' SVG fallback (`#mwe-popups-svg`), and the
computed `clip-path` of the popup container. Since feature 12d they have the
preview's rectangles and texts (`pvr`, `pvt`) and the typeahead's rectangles
and state (`tar`, `tat`: the `aria-*` attributes of the input, the menu, each
item with its highlight, title, label, description, thumbnail kind and link).
The sticky header (logged-in users only) and reference previews (off for
logged-out users) cannot be tested on this fixture, in Chromium either. The
fixture has the search responses for the text "web" only. The module comment
lists what the records leave out (the rectangles that the missing
multi-column layout moves) and the differences that they do not show
(`box-shadow` and `text-overflow: ellipsis`, not implemented).

`ars_technica.rs` (M9 feature 1, about 10 s) does the same for the Ars
Technica front page (the fixture `fixtures/js/ars-technica`): 26 step groups
for the features 1 to 6 of the target (the consent dialog with its tabs, the
failed vendor request, "I accept" and the `fides_consent` cookie; the sections
menu by click, `Escape` and a click outside; the theme switch with each item,
the `html` class, the `theme` cookie and the colors; the grid settings and
sign-in dialogs; the view switcher's navigation, whose URL the test checks;
the sticky header on the wheel). The record of `data/ars-technica.js` has
rectangles (within 3 px), the classes, cookies, menu and dialog states, the
scroll position, the focused element and its `:focus-visible`; the pixel
points of `data/ars-technica-pixel-points.json` check the colors of the
dimmed page and the dialog and of the four themes (tolerance 12). Nothing in
the record depends on the A/B headline variant (`Math.random` in both
browsers), the ads or the third-party scripts. The test also needs no error
on the console (since M9 feature 2 the two headline scripts' `document.write`
works) and checks the scripts of the site's own hosts that swb requests
(a recording fetcher): `jquery`, the two `ars-ajax-handler.php` scripts that
the headline scripts write (with `group`, `uid` and `ts` masked), the five
scripts at the end of the page, and the tracking script, in the order of
the document. Chromium's replay requests the five scripts at the end
earlier (its preload scanner) and in an order that varies between runs;
the A/B requests come after `jquery` and before the tracking script in all
three of its runs (`performance.getEntriesByType('resource')` in `swbtools
replay --record`). The record has the story times (`times`, `Intl`,
feature 3); the blurred backdrop of the grid settings dialog
(`backdrop-filter`, feature 5, ADR 0033) is in the pixel points of the group
"grid settings" (the points whose names start with `blur`, 21 points around
the dialog: the logo, the header bar, the thumbnails, the photo, the corners
and edges of the viewport; swb is within 3 levels of Chromium there). The
command for the records and colors (three runs,
equal; the view switcher's click navigates away, so the record expression
tolerates a page without the setup):

```
uv run --project tools swbtools replay ars-technica \
  --steps crates/automation/tests/data/ars-technica-steps.json \
  --setup crates/automation/tests/data/ars-technica.js \
  --record 'window.__s ? window.__s() : JSON.stringify({navigated: true})' \
  --pixels crates/automation/tests/data/ars-technica-pixel-points.json \
  --pixels-out crates/automation/tests/data/ars-technica-pixels.json \
  --out crates/automation/tests/data/ars-technica-chromium.json
```

`bbc.rs` (M9 feature 8, about 7 s for both tests in the dev profile) does the same for the
BBC home page (the fixture `fixtures/js/bbc`) with the items 2 to 8 of the
target's list: 26 step groups in one load (the cookie banner's "Yes, I agree"
and its cookies `ckns_explicit` and `ckns_policy`; the menu button, the
navigation panel with its search field, the section News with its 23 links,
`Escape` and the button; both carousels with Next and Previous, the arrows'
states and `scrollLeft`; the Save popover and `Escape`; eight wheel steps down
the page with the counts of images, grey placeholders and loaded photos and
the requested image URLs; the language dropdown open and closed; Register,
whose click a listener records, and Sign In, whose URL the test checks as for
Ars Technica's view switcher), and a second, short load for the banner's
settings link (`data/bbc-settings-steps.json`; the click navigates away, and
the test checks the requested URL). The record of `data/bbc.js` has the
rectangles of the hydrated header (menu button, Register, Sign In), the
banner, the navigation panel, the first six cards and the language list
(within 3 px), the carousels' scroll offsets, arrows and visible cards, the
popover's text and box, the focused element and the scroll position; the pixel
points of `data/bbc-pixel-points.json` check the open menu with its dimmed
page, the popover and the language list (tolerance 12). Chromium's record
adds the key `res` (the `ichef` image URLs of the resource timing entries); the
test adds the same list from a recording fetcher (`common::Recording`).

The consent frame (item 1, M9 feature 15): Chromium's replay shows the
Sourcepoint dialog in a cross-origin frame over the page, and so does swb since
feature 15a. The first group, `consent`, clicks "I agree" in the frame (the frame
sends `sp.hideMessage` and the page removes it), and swb runs it; its console
then has the two errors of Chromium's replay (`CONSENT_CLICK_ERRORS`). The pixel
groups of `data/bbc-pixel-points.json` include `load` (the points `dialog *`,
sampled right after the record at the load: the white dialog, the logo, the two
black buttons, the inside of "Manage options", the dimmed page) and `consent` (the
points `clear *`, the page without the dimming). Two more loads, with
`bbc_consent_reject_closes_the_dialog` and
`bbc_consent_manage_options_starts_the_privacy_manager`, click "I do not agree"
(514, 584) and "Manage options" (640, 677) in the dialog
(`data/bbc-consent-reject-steps.json`, `data/bbc-consent-manage-steps.json`) and
compare the record `data/bbc-consent-record.txt` (`window.__s()` with the key
`frames`: the frames that have an `id`, with their size and the path of their URL;
the frames without an `id` are left out because Chromium adds them in a varying
order) at the load and after the click with Chromium's (`data/bbc-consent-reject-chromium.json`,
`data/bbc-consent-manage-chromium.json`). "I do not agree" removes the frame and
logs the same two errors as "I agree". "Manage options" makes the dialog's frame
0 by 0 and adds the frame `sp_message_iframe_779247` (the privacy manager,
`https://cdn.privacy-mgmt.com/privacy-manager/index.html?...`), also 0 by 0, and
sets `overflow: hidden` on the body; the console stays empty. The document of that
second frame, the settings view itself, is not in the fixture, so it shows in
neither browser: the test checks that the dialog closes and that the privacy
manager's frame starts, as in Chromium. The container of the dialog gets
`display: none` while the frame has the focus, and Chromium moves the focus to the
body (the focus fixup rule); swb keeps it, so the test skips `active` there, as
after "banner agree". The group `anchoring off` sets
`overflow-anchor: none` in both browsers: swb has no scroll anchoring, and
Chromium's first wheel step scrolls 16 px less than the wheel with it
(`tools/probes/web-bbc-gaps.json`, 21 cases, no Rust test runs it: `just probe
--with-swb tools/probes/web-bbc-gaps.json` shows the departures, `!` in the
swb rows). The cases of scroll anchoring (12; in Chromium 148 the scroll
offset follows a change of the content above the viewport, and
`overflow-anchor: none`, the top of the page and changes below or inside
the viewport do not move it) differ in 7; the cases of the focus fixup
rule (9: after the next frame Chromium moves the focus to the body, with
`blur` and `focusout`, when the focused element or an ancestor gets
`display: none`, `hidden` or `visibility: hidden`; `opacity: 0` keeps it)
differ in 8, because swb keeps the focus (the test skips the focused
element after "banner agree"). The command for the records, colors and
requested images (three runs, equal; the record expression is in
`data/bbc-record.txt`; the view of the page after the click that navigates
away is `{"navigated": true}`):

```
uv run --project tools swbtools replay bbc \
  --steps crates/automation/tests/data/bbc-steps.json \
  --setup crates/automation/tests/data/bbc.js \
  --record "$(cat crates/automation/tests/data/bbc-record.txt)" \
  --pixels crates/automation/tests/data/bbc-pixel-points.json \
  --pixels-out crates/automation/tests/data/bbc-pixels.json \
  --out crates/automation/tests/data/bbc-chromium.json
uv run --project tools swbtools replay bbc \
  --steps crates/automation/tests/data/bbc-settings-steps.json \
  --setup crates/automation/tests/data/bbc.js \
  --record "$(cat crates/automation/tests/data/bbc-record.txt)" \
  --out crates/automation/tests/data/bbc-settings-chromium.json
uv run --project tools swbtools replay bbc \
  --steps crates/automation/tests/data/bbc-consent-reject-steps.json \
  --setup crates/automation/tests/data/bbc.js \
  --record "$(cat crates/automation/tests/data/bbc-consent-record.txt)" \
  --out crates/automation/tests/data/bbc-consent-reject-chromium.json
uv run --project tools swbtools replay bbc \
  --steps crates/automation/tests/data/bbc-consent-manage-steps.json \
  --setup crates/automation/tests/data/bbc.js \
  --record "$(cat crates/automation/tests/data/bbc-consent-record.txt)" \
  --out crates/automation/tests/data/bbc-consent-manage-chromium.json
uv run --project tools swbtools replay bbc \
  --steps crates/automation/tests/data/bbc-menu-sport-steps.json \
  --record "$(cat crates/automation/tests/data/bbc-menu-record.txt)" \
  --out crates/automation/tests/data/bbc-menu-sport-chromium.json
uv run --project tools swbtools replay bbc \
  --steps crates/automation/tests/data/bbc-menu-technology-steps.json \
  --record "$(cat crates/automation/tests/data/bbc-menu-record.txt)" \
  --out crates/automation/tests/data/bbc-menu-technology-chromium.json
```

The side menu's links (the fix after M9 feature 15, ADR 0028 "Nested activation"):
each item of the menu is `A[href] > BUTTON > SPAN` with a button that has no type
and no form owner. `bbc_menu_sport_link_navigates` loads the page, clicks "I agree" in
the consent frame, opens the menu with its button and clicks the item "Sport" at
(60, 256); the page requests `https://www.bbc.com/sport`, as Chromium's replay does
(the last record is `{"navigated": true}`).
`bbc_menu_sub_link_navigates` clicks "Technology" (60, 346), which has no link and
expands its four sub-links, and then the sub-link "Artificial Intelligence" (60, 428):
`https://www.bbc.com/technology/artificial-intelligence`. The record
(`data/bbc-menu-record.txt`) has the rectangles of the drawer, the item "Sport", the
button "Technology" and the sub-link (within 3 px), the number of sub-links, and the
element that the hit test finds at the three points. Both tests compare it with
Chromium's after each group (three equal runs).

Chromium's replay logs two errors after the click on "I agree" or "I do not
agree" in the consent frame (the consent choice requests are not in the fixture):
`ERROR in messagingWithoutDetection: RequestError: Server request error: 0`
(`wrapperMessagingWithoutDetection.js`) and the exception `Failed to fetch`. swb
logs the same two, in the same order, and has no error on its console at the load
or after any other step.

`small_gaps.rs` (M9 feature 1) runs the 80 cases of
`tools/probes/web-small-gaps.json` against Chromium's values
(`data/web-small-gaps.json`, made from `just probe --json`, three equal
runs): `ShadowRoot`, the qualified names of parsed `xmlns` attributes,
`document.domain` and `originAgentCluster` (on a `file:` URL and on an
`http:` URL, which a fake fetcher serves as `http://127.0.0.1:8000/`),
`navigator.plugins` and `mimeTypes`, `window.postMessage` to the own window
(the origin checks, the order of the message task, the errors, the
structured clone and the transfer), and `:focus-visible` after clicks, keys
and `focus()` (the input steps of `run_steps`; the types of element, the
handlers). The departures are rows in the test with their reasons.

**Chromium records of the steps** (`swbtools replay`;
`tools/swbtools/replay.py`). The command replays `fixtures/js/NAME` in
Chromium with the setup of `reference --js` (every request answered from the
fixture, JavaScript on, the page clock at the `captured` time, the settle
of `load_settled_js`; the global options `--no-shared-worker` and
`--no-intl` apply), evaluates the `--setup` script, then evaluates the
`--record` expression after the load and after each step group of the
`--steps` file, and writes the values as a JSON list (indent 1; a string
value is parsed as JSON first). A step that navigates the page away (a click
that sets `location.href`) leaves the later records without the setup's
functions; use an expression such as `window.__s ? window.__s() :
JSON.stringify({navigated: true})` and put the step last. The steps file is
a JSON list of groups, each a list of steps or
`{"name": ..., "steps": [...]}`; the tests read the same
file (`include_str!`), so Chromium and swb run the same steps. The steps are
those of `swb --steps` (see "Probe Chromium behaviour"), sent with the probe
tool's runner with a pause of `--pause-ms` (default 300) after each step; the
group's own `wait` steps follow. Console errors and exceptions of the page
and the URLs that the fixture lacks are logged as warnings. `--init-script FILE`
(M9 feature 15a) is a script that Playwright runs in every frame before its own
scripts (`add_init_script`): a wrapper of an API that the page calls during the
load, a listener for `message` events, or a summary of a cross-origin frame's DOM
after its load, which no query of the top level can read. `--console-out FILE`
writes the console of all frames (every type), one line per message (`type`,
`url:line`, text), so that the output of the init script is readable; the file
also has the messages up to a step that fails or a replay that times out, and is
empty for an empty console. A missing `--init-script` file is an error message with
exit status 2. The BBC
measurement of feature 15a used a script that logs the calls of
`Document.prototype.open`, `write`, `writeln` and `close` with their callers, the
messages of every window, and the markup size of the Sourcepoint frame; Chromium
calls none of the four on any document of the page. The commands for
the two tests (make the records three times and use them when the three runs
are equal):

```
uv run --project tools swbtools --no-shared-worker --no-intl replay \
  craigslist-posting \
  --steps crates/automation/tests/data/craigslist-posting-steps.json \
  --setup crates/automation/tests/data/craigslist-posting.js \
  --record 'window.__s()' \
  --out crates/automation/tests/data/craigslist-posting-chromium.json
uv run --project tools swbtools replay wikipedia-web-browser \
  --steps crates/automation/tests/data/wikipedia-web-browser-steps.json \
  --setup crates/automation/tests/data/wikipedia-web-browser.js \
  --record 'window.__s()' \
  --out crates/automation/tests/data/wikipedia-web-browser-chromium.json
```

The Craigslist command reproduces the committed records (made with a helper
that is not in the repository) except the click point of one selector step in
the `ev` key (`#sharebutton-container a`: the link wraps onto two lines;
Playwright's `page.click` clicks the center of its first non-empty rectangle and the
runner of the probe tool the center of the bounding box, as swb does), which
the test skips for that group.

**Pixels of the steps** (M8 features 12c and 12d). `--screenshots DIR` saves a
screenshot of the viewport after the load and after each group
(`NNN-NAME.png`, for looking at the page). `--pixels FILE` reads
`{"groups": ["theme night", "theme day"], "points": {"wordmark 1": [87,
15]}}` (a group name of the steps file, or `load`; x and y in the viewport)
and `--pixels-out FILE` writes `{"theme night": {"wordmark 1": [255, 255,
255]}}`, the colors of the viewport screenshot at the points after those
groups (every point after every group). The Wikipedia test compares swb's
colors at the points of `data/wikipedia-web-browser-pixel-points.json` with
the file `data/wikipedia-web-browser-pixels.json` (tolerance 12 per channel),
so no image is committed. The points file has one more key for the test,
which the tool ignores: `group_points` maps a group to name prefixes; that
group checks only the points whose name starts with one of them (the preview
and menu groups of feature 12d), and every other group checks the points that
no prefix claims (the theme groups). The command that makes both records and
colors (three runs, equal):

```
uv run --project tools swbtools replay wikipedia-web-browser \
  --steps crates/automation/tests/data/wikipedia-web-browser-steps.json \
  --setup crates/automation/tests/data/wikipedia-web-browser.js \
  --record 'window.__s()' \
  --pixels crates/automation/tests/data/wikipedia-web-browser-pixel-points.json \
  --pixels-out crates/automation/tests/data/wikipedia-web-browser-pixels.json \
  --out crates/automation/tests/data/wikipedia-web-browser-chromium.json
```

Choose the points where a screenshot of swb and one of Chromium (replay
`--screenshots` and `swb --steps ... --screenshot`) agree within 3 per
channel in a flat 3 x 3 neighborhood (6 in photos), and not where swb and
Chromium differ in a known way (see the departures of the test).

`tools/tests/test_automation.py` tests the Python client against the swb
binary (skipped if it does not exist). `just tools-check` (part of
`just check`) builds the release binary first, so the test uses the
current source. The protocol is documented in
[automation.md](automation.md).

## JavaScript engine tools

The shell `swb-js` is a binary of the `js` crate (ADR 0026 section 13).
`cargo run --release -p swb-js -- [OPTIONS] FILE...` or `-e CODE` runs
scripts in one global scope. `print` and `console.log` write to stdout.
`$262` has `evalScript`, `gc`, `detachArrayBuffer` and `global`;
`createRealm` and `agent` are not available. Options:
`--heap-limit MIB`, `--stress` (GC at every safepoint, fewer after the
first 65,536; ADR 0026 section 8), `--eager` (every function compiles
with its script; by default the functions that can wait compile at their
first call, ADR 0054), `--time-limit MS`,
`--disassemble` (bytecode listing), `--compile-only`,
`--time-zone ZONE` (the local zone of `Date`: `UTC`, an IANA name or a
POSIX rule; default the system zone), `--now MS` (a fixed clock for
`Date.now()`; default the system clock), `--module FILE` (runs FILE as a
module, ADR 0034 section 7: its imports are files relative to the
importing module, and a request that leaves FILE's directory fails with a
`TypeError`; a link error, a dependency that does not parse and an
evaluation error are reported with their file, line and column; scripts
and modules of one command line share the global scope). The subcommands are `test262`,
`bench-compile DIR` (parse and compile time of the scripts in DIR;
`bench-compile --check-lazy DIR` compiles each script (a file that does
not compile as a script: as a module) at once and with stubs, compiles
every stub as its first call would, and reports the
functions whose code differs, with the code sizes: exit code 1 if any
differs; ADR 0054) and
`--dump-ast FILE` (the syntax tree, scopes and references). The promise jobs
run after each script, under the same time limit. A promise that was
rejected without a handler and still has none after the jobs is
reported on stderr as Chromium's console shows it, `Uncaught (in
promise) TypeError: message` and the lines of the error's stack (`Uncaught
(in promise) 42` for other values), and ends the run with exit code 1,
after all of them are reported (Node.js 22 also exits with 1). Exit
codes: 0 success; 1 uncaught error (`Uncaught TypeError: message` and
`    at FILE:LINE:COLUMN` on stderr) or unhandled rejection; 2 compile
error; 3 termination (time or heap limit); 64 bad command line.

### test262

`just test262 [PATH...]` runs the tests with the runner `swb-js test262`.
test262 lives in `out/test262` (ignored by the repository); if the
directory is missing, the recipe clones it and checks out the commit named
in the `justfile` (`test262_commit`, the only place). `TEST262_DIR` uses
another directory and `TEST262_URL` another repository.

- `crates/js/test262/subset.txt`: the features in scope and the groups
  (`dir` lines) that run. A group is the first four components of a test's
  directory, for example `test/language/expressions/addition`. A `dir`
  line can also name a directory or a file below a group
  (`test/built-ins/TypedArray/prototype/set`): then only the tests at or
  below it run, and they count for their group in `scores.json` (M7 11b
  and 11c: the group `test/built-ins/TypedArray` runs in parts, one `dir`
  line for each method of `%TypedArray%.prototype`).
- Every test gets `sta.js` and `assert.js`, then the files of its
  `includes` in the test's order (each file once; the runner reads each
  file once per run). The accepted files are `propertyHelper.js`,
  `compareArray.js`, `isConstructor.js`, `fnGlobalObject.js`, `nans.js`,
  `decimalToHexString.js`, `nativeErrors.js`, `asyncHelpers.js`,
  `promiseHelper.js`, `regExpUtils.js`, `compareIterator.js`,
  `proxyTrapsHelper.js`, `detachArrayBuffer.js`,
  `byteConversionValues.js`, `testTypedArray.js`,
  `resizableArrayBufferUtils.js`, `testAtomics.js`, `assertRelativeDateMs.js`
  and `dateConstants.js` (`HARNESS_INCLUDES` in `run.rs`; the
  test262 commit has no `testBigIntTypedArray.js`, its functions are in
  `testTypedArray.js`). A test with the
  flag `async` gets `doneprintHandle.js` before its includes; the runner
  runs the jobs after the test (as the shell does) and passes it only when
  it printed `Test262:AsyncTestComplete` and no
  `Test262:AsyncTestFailure:` line. A promise rejected without a handler
  does not fail a test. A test is
  skipped if it needs another harness file, has the flag
  `CanBlockIsTrue`, has a
  feature outside the list, uses `$262.createRealm`, `$262.agent` or
  `new SharedArrayBuffer` (Chromium 148 has none on a normal page; the
  tests of `Atomics` that make one without the feature tag), or expects an
  error in the `resolution` phase without the flag `module`.
  A test with the flag `module` (since M10 3a-1, ADR 0034) runs once
  (mode `module`): the harness as a classic script, then the test file as
  the root of a module graph whose imports are files relative to the
  importing module inside the test262 directory (`shell/loader.rs`, as
  `swb-js --module`). A negative module test passes when the step of its
  phase fails with its type: `parse` the root's compile, `resolution` a
  load (also a fixture that does not parse) or the link, `runtime` the
  evaluation. Since M10 3a-2 (top-level `await`) the runner runs the jobs
  after Evaluate; a rejection of the module's promise, now or in a job,
  is the runtime error of the test. A module test without the flag
  `async` whose promise is still pending after the jobs fails (with the
  flag, `$DONE` decides; `swb-js --module` itself ends such a run with
  exit code 0).
  Every run has the local time zone `EST5EDT,M3.2.0,M11.1.0` (`TEST_ZONE`
  in `run.rs`: the US Eastern rule for every year, no database needed,
  so the scores do not depend on the machine; ADR 0027) and the system
  clock.
  The others run in sloppy and strict mode as the flags say (`onlyStrict`,
  `noStrict`, `raw`); a test passes if all of its modes pass. A negative
  test checks the phase (`parse`/`early`: a compile error; `runtime`: an
  uncaught error) and the name of the thrown value's constructor.
- Results per group: pass, fail, unsupported (the engine said "not
  supported yet") and skipped. The runner starts `--jobs` worker threads (default: the number of
  CPUs), each with an 8 MiB stack. A worker takes the next test, runs it
  in each mode with a fresh runtime, and reuses its thread for the next
  test; a panic is caught, counts as a failure named "panic" and there must
  be none. A test file that cannot be read is a failure with the I/O
  message. Options: `--all` (all of `test/language/`, to choose the subset),
  `--report FILE` (one TSV line per test and mode), `--stress`, `--eager`
  (no stubs, ADR 0054), `--jobs`,
  `--time-limit MS` (default 10000; with `--stress` 300000, because the
  collections make a loop of a million calls slow),
  `--heap-limit MIB` (default 256),
  `--top N`.
- The groups of `test/built-ins/` have three components
  (`test/built-ins/Array`); all others four.
- Scope rule (M7): each area passes at least 95 % of its tests in scope;
  the rest are known failures with a reason (the roadmap backlog, "JavaScript
  engine"). The runner skips these tests because the shell lacks the
  feature (counts of 2026-10-22): 174 `cross-realm` tests (no
  `$262.createRealm`), 68 that include `nativeFunctionMatcher.js`, 240 with
  `SharedArrayBuffer` and 112 that include `atomicsHelper.js`.
- `crates/js/test262/scores.json` has the pass count per group. The run
  prints the change and exits with 1 if a count went down (or a test
  panicked, or no test was found, or the file is corrupt; a missing file
  starts empty with a warning). Only the groups that the run covers
  completely are compared, so a run of one file never reports a
  regression. `just test262 --update` writes the counts of the groups of
  the subset and refuses a partial run (a path to a file or below a
  group). The file may only go up; commit it with the change that raised it.

Parse-only mode: `just test262 --parse-only [PATH...]` (`swb-js test262
--parse-only`) runs only the parser, the early errors and the scope
analysis of `js-syntax`, without the harness files. Without PATH it runs
all of `test/language/`, `test/built-ins/` and `test/annexB/`.

- A negative test of phase `parse` passes if the parse fails with a
  `SyntaxError`; every other test passes if it parses, also a negative
  test of phase `resolution` (a link error, which the parse does not
  see). A test runs in sloppy and strict mode as its flags say (strict:
  `"use strict";` before the source, except with `raw`); a test with the
  flag `module` runs once, with the Module goal (`parse_module`).
- Skipped: tests with a feature of `crates/js/test262/parse-skip.txt`
  (the proposals of test262's `features.txt` and the features
  standardized after ECMA-262 2025).
- "not supported yet" (the constructs of later M7 features) counts as
  unsupported, apart from failures.
- Scores: `crates/js/test262/parse-scores.json`, with the same ratchet:
  the run fails if the pass count of a group that it covers completely
  went down. `--update` writes the counts of all groups of the run (and
  refuses a partial run). A whole run takes about a second in a release
  build.

### jsdiff and jsbench

`just jsdiff FILE...` runs each file in `swb-js` and in Node.js (a classic
script; `print` joins the `String` of its arguments with spaces, like
the `print` of `swb-js`) and prints a unified diff of stdout and
of the first line of the uncaught-error report (a compile error is
`SyntaxError: ...` on both sides). The stack-trace lines of Node's own frames
below the script (`node:` and `[eval]`) are removed from Node's output, so
that printed `stack` texts compare; both engines get the file name as given.
Exit status 1 if any file differs. It
needs `node` and a built `swb-js`. A run that exceeds 60 s is reported
as `timeout: FILE (ENGINE)` and counts as a difference.

`just jsbench [DIR]` is described in [performance.md](performance.md).

### Number format table

`crates/js-text/tests/data/number_formats.tsv` holds 4,724 outputs of
`toFixed`, `toExponential` and `toPrecision` from Node.js 22, of
`toString(radix)` (radixes other than 10) from
`crates/js-text/tests/data/radix-reference.js`, and of `toLocaleString`
from Chromium 148; `crates/js-text/tests/number_formats.rs` compares
`js-text`'s formats with it. The radix reference is swb's definition
(ADR 0026 section 15: the fewest significant digits that read back, the
closest of them, on a tie the one whose digits form an even integer),
written with `BigInt`
as a search over the digit count, independent of the algorithm in
`js-text`; it differs from Node.js in about a third of the cases. To
write the table again:

```
just probe --json --case locale tools/probes/js-numbers.json > locale.json
node crates/js-text/tests/data/gen-number-table.js locale.json crates/js-text/tests/data/number_formats.tsv
```

`crates/js-text/tests/data/parse_int_radix.tsv` holds 1,209 cases of
`parseInt` in the radixes that are not 10 and not powers of two, with
the exact value from the same reference (`Number` of a `BigInt`):
random strings of 1 to 800 digits, leading zeros, signs, the ties at
2^53 and the boundary to infinity. `crates/js-text/tests/parse_int_radix.rs`
compares with it; `node crates/js-text/tests/data/gen-parse-int-table.js
crates/js-text/tests/data/parse_int_radix.tsv` writes it again.

`crates/js-text/tests/data/bigint_reference.tsv` holds 6,636 cases of
the `BigInt` arithmetic of `js-text` (M7 10a) with the results of
Python's `int`, an arbitrary-precision implementation outside swb used
as a black box: addition, subtraction, multiplication, comparison,
division and remainder (with 40 cases where Algorithm D needs its
add-back step, found by a simulation of the quotient estimate in the
script; a unit test in `bigint/div.rs` checks that each of them takes
the step), exponentiation, the shifts, the bitwise operators, `asIntN`
and `asUintN`, the conversions to and from doubles (ties to even, the
boundary to infinity), the exact comparison with doubles, `toString` in
all radixes, `StringToBigInt` (all white space, signs, prefixes,
separators, leading zeros) and the literals, and results at and just
above the size limit. Operands have 0 to 40 limbs, a few 100 to 300,
with runs of zero and all-one limbs and edge values (±2^63, ±2^64 ± 1,
powers of two). `crates/js-text/tests/bigint_reference.rs` compares with
it and checks the texts and operations at the limit, which are too long
for the table. To write it again (it does not need Node.js):

```
python3 crates/js-text/tests/data/gen-bigint-table.py crates/js-text/tests/data/bigint_reference.tsv
```

`tools/probes/js-bigint.json` measures Chromium's size limit (1,073,741,760
bits, by bisection), its messages, and the times of `toString`, `*` and
`/` on a value of a million bits; the snippet cases of the language are in
"BigInt tests".

The scripts take their random values from a fixed seed, so the same
Node.js and Chromium versions give the same tables. The other cases of
`js-numbers.json` show Chromium's `Math.sumPrecise`, `Math.f16round`,
`toLocaleString` and the property order of `Math` and `Number`.

### Unicode string tests

`tools/probes/js-unicode.json` has four cases for Chromium 148: `snippets`
(134 expressions with their results and error messages, in the format of
`js-strings.json`), `case-all` (`toLowerCase` and `toUpperCase` of every
code point; one entry for each code point where one differs), `normalize-all`
(the four forms of every code point) and the word lists of `localeCompare`
(`collation-sorted`: 225 words in Chromium's order; `collation-words`: 600
random pairs with the result). `crates/js/tests/data/gen-unicode-cases.js`
turns the probe output into the data of `crates/js/tests/builtins_unicode.rs`:

```
just probe --json tools/probes/js-unicode.json > probe.json
node crates/js/tests/data/gen-unicode-cases.js probe.json crates/js/tests/data
```

The case results (3,037 lines) are kept; the normalization results (567 KB)
are a count and an FNV-1a hash. A difference shows with the probe output:
run the `js` expression of the case in `swb-js` and compare the lines. The
order of `localeCompare` is not Chromium's (ICU): the test counts the pairs
of the sorted list that swb orders the other way (16 of 25,200).
`NormalizationTest.txt` runs in `crates/js-text/tests/normalization.rs`: a
committed sample always; the whole file with `cargo test -p swb-js-text
--test normalization -- --ignored` (it reads `out/ucd/17.0.0/`, which
`just tools js-unicode-tables` fills).

### Regular expression tests

`tools/probes/js-regexp.json` has the cases of
`crates/js-regexp/tests/data/regexp-cases.js` for Chromium 148 in three
lists: `exec` (660 matches: `new RegExp(pattern, flags + "d").exec(input)`
from a `lastIndex`, with the index, the capture indices and the group
names), `syntax` (503 patterns for `new RegExp`: "ok" or the message)
and `literals` (46 literal source texts parsed with `new Function`).
`crates/js-regexp/tests/data/gen-regexp-cases.js` makes the probe file
and, from its output, `regexp_cases.json` (strings with lone surrogates
are arrays of code units):

```
node crates/js-regexp/tests/data/gen-regexp-cases.js probe \
  crates/js-regexp/tests/data/regexp-cases.js tools/probes/js-regexp.json
just probe --json tools/probes/js-regexp.json > probe.json
node crates/js-regexp/tests/data/gen-regexp-cases.js cases probe.json \
  crates/js-regexp/tests/data/regexp_cases.json
```

`crates/js-regexp/tests/cases.rs` runs the parser and the matcher
directly on each case: each match also in slices of one step (the
resumed matcher) and, for Latin-1 inputs, on the one-byte width; each
pattern through both `check_literal` (no tree) and `Regex::new`. 299 of
the cases have `\p{...}` or `\P{...}` (186 matches, 110 patterns, 3
literals: General_Category, Script, Script_Extensions, binary properties
and properties of strings, with `u`, `v`, `i`, negation, `&&` and `--`;
`\p{Lu}` with `iv` against Chromium; 33 of the matches test the trie of
the strings of a property: the longest string first and shorter ones after
a failing tail, flags, keycaps, `iv`, lookbehind, classes with `\q{...}`
of more than 8 strings). `crates/js-regexp/tests/hostile.rs` has the limits:
nesting 100,000 deep, `a{0,4294967295}`, `(?:a?){1000000}`, a million
alternatives, inputs of 10,000,000 units, catastrophic patterns that run
in slices of 100,000 steps (each call does at most its steps and returns
within 0.5 s, the popping of choice points included), a backtrack stack
at the memory limit, slots and undo log inside the limit, and the cases
that were quadratic or large (classes of 100,000 characters with `v`,
`\q{...}` with 100,000 alternatives, 20,000 duplicate group names with
references, `\W` 50,000 times with `iu`, 100,000 classes with `i`, 10,000 times
`\p{L}`, `\P{L}`, `\p{Any}`, `[\p{L}--\p{Lu}]` with `u`, `v`, `iu` and `iv`,
60 different properties three times each, `\p{RGI_Emoji}` 20 and 100,000
times, `\p{RGI_Emoji}` with `v` and `iv` over a million units of `a` and
200,000 emoji (a trie, not one attempt per string), `\p{RGI_Emoji}+x` over
200,000 emoji in slices, `[\p{RGI_Emoji}--\q{...}]` and lookbehinds with
many strings, 20,000 different classes with `\p{L}`, a literal check of 100,000
property escapes) with generous time and `heap_bytes()` bounds. `cases.rs` has a list `KNOWN`
of cases where swb differs from Chromium on purpose (the case folding of
single characters in `\q{...}` with `iv`, the script value `Hrkt`, and
six cases of `\p{ASCII}` with `iv` and U+017F or U+212A). `bench.rs` has
two rows with `\p{RGI_Emoji}`.
`crates/js-syntax/tests/target_regexps.rs` (ignored) compiles and runs
every regular expression literal of the target scripts:
`SWB_TARGET_SCRIPTS=out/bbc-js:out/ars-js cargo test -p swb-js-syntax
--test target_regexps -- --ignored --nocapture`.
The directories `out/bbc-js/` (60 BBC scripts) and `out/ars-js/` (24 Ars
Technica scripts, external and inline) are git-ignored and not in the
repository. `URLS.txt` in each lists the sources of its scripts. To make
them again, fetch the URLs of `URLS.txt` into files `sNN.js`, in the order
of the file, and copy the inline scripts of the page into `inlineNN.js` (the
Ars Technica directory has them). The live scripts may have changed since
2026-10, so counts can differ.

### RegExp built-in tests

`tools/probes/js-regexp-builtin.json` has 490 snippets for Chromium 148
in the format of `js-collections.json` (its `show` also prints a regular
expression as `re(source,flags,lastIndex)`, the named properties of an
array after its elements and an object without prototype with `N`).
The snippets are in `crates/js/tests/data/regexp-builtin-snippets.txt`,
one per line in groups (`## name`); a group whose name ends in `-heavy`
has large inputs. The groups: the legacy static properties (attributes,
names, values after each kind of match, the setters), the messages of
receivers and arguments, the shape of `RegExp`, `RegExp.prototype` and
`%RegExpStringIteratorPrototype%` (keys, attributes, names, lengths), the
constructor (`RegExp(re)` returning its argument, `IsRegExp` objects,
the order of the reads and conversions, subclasses, `new.target`),
`source` and `toString` with the escapes, `flags` and its reads, `exec`
(result keys, `d` indices, duplicate named groups, `lastIndex` in every
form, surrogate pairs, a `valueOf` that calls `compile`), `test`,
`match`, `search`, `replace` (templates, named references, replacer
functions, a script's `exec` with odd results and getters), `split`
(limits, captures, species constructors, sticky and empty matches),
`matchAll`, `RegExp.escape`, `compile`, literals, property escapes
(`\p{...}` with `u`, `v` and `i`, properties of strings, errors), and
the heavy group
(the backtrack stack bound, global loops over a million units).
`crates/js/tests/data/gen-regexp-builtin-cases.js` makes the probe file
from the snippets and, from its output, `regexp_builtin_cases.js` and
`.expected` (and `regexp_builtin_cases_heavy.*`) for
`crates/js/tests/builtins_regexp.rs`:

```
node crates/js/tests/data/gen-regexp-builtin-cases.js probe \
  crates/js/tests/data/regexp-builtin-snippets.txt tools/probes/js-regexp-builtin.json
just probe --json tools/probes/js-regexp-builtin.json > probe.json
node crates/js/tests/data/gen-regexp-builtin-cases.js cases probe.json crates/js/tests/data
```

Chromium runs each probe case in its own page; swb-js runs all snippets
in one realm, so a snippet must not depend on the matches of an earlier
group (the legacy static properties) or change shared built-ins. The
script leaves out the snippets with `Proxy` or `BigInt` and
two where swb follows the specification (V8 reads `sticky` before
`unicodeSets` in `flags`, and a RegExp String Iterator goes on after its
`exec` threw); 487 remain. `regexp_gc.js` has
regular expressions, results, collected results of a script's `exec` and
iterators with collections in callbacks, getters, `exec` and `valueOf`
(the expected output is that of Node.js 22). The hostile tests in
`regexp_hostile.rs` cover global `replace`, `split` and `match` on ten
million units, a million empty matches in `matchAll` and `replace`,
catastrophic backtracking at the deadline (also inside the symbol
methods) and at a termination request, backtrack stacks beyond V8's
bound and at a small heap limit (a `RangeError`), the collected matches
of a replacer function at the heap limit, collections between the
slices of a match in the stress mode, a `valueOf` of `lastIndex` that
calls `compile`, and 5,000 literals in one script.

### Array tests

`tools/probes/js-arrays.json` has 615 snippets for Chromium 148 in the
format of `js-strings.json` (`SNIPPET => ok VALUE` or `=> err NAME:
MESSAGE`; its `show` prints holes as `_`): the receiver and callback
messages of every method, the length limits, frozen and sealed arrays,
species, `Array.from` and `Array.of`, `sort`, mapped arguments, the key
order, and the limits group (one snippet per case: `flat` depth, the
`length` messages, array-likes of length 2^53 − 1).
`crates/js/tests/data/gen-array-cases.js` turns the probe output into
`arrays_cases.js` and `.expected` (and `arrays_cases_heavy.*`, the deep
nesting cases, which run without the stress mode) for
`crates/js/tests/builtins_array.rs`:

```
just probe --json tools/probes/js-arrays.json > probe.json
node crates/js/tests/data/gen-array-cases.js probe.json crates/js/tests/data
```

The script leaves out the snippets that need `Proxy`, `BigInt` or
`Array.fromAsync`, and three known differences (see the script).
Chromium loops over the length of a sparse array in the moving methods
(minutes for a length of 2^32 − 1), so these cases are in
`arrays_gc.js` and `language_hostile.rs` with results checked against
the specification's steps.

### Collection tests

`tools/probes/js-collections.json` has 1,499 snippets for Chromium 148 in
the format of `js-arrays.json`; its `show` prints a `Map` as
`Map{k=>v,...}` and a `Set` as `Set{v,...}`. The groups: the receiver
messages of every `Map` and `Set` method with 14 kinds of receivers
(including `Map.prototype`, `Set.prototype` and iterators of the other
kind), the shape (key order, `length`, `name`, attributes, the shared
function objects of `keys`, `values`, `entries` and `@@iterator`), the
constructors (iterables, adders, subclasses, `Reflect.construct`), the
keys (`-0`, `NaN`, integers and doubles, strings by content, objects,
symbols), iteration while the table changes (`for`-`of`, `forEach`,
`clear`, deletes that compact), `getOrInsert` and `getOrInsertComputed`,
`Map.groupBy`, `GetSetRecord` with 55 bad arguments for each of the seven
set methods, the set methods with logging arguments (the order of the
reads, the branch that iterates the smaller set, a `has` or `keys` that
changes the receiver) and small GC-heavy cases.
`crates/js/tests/data/gen-collection-cases.js` turns the probe output
into `collections_cases.js` and `.expected` (and `collections_cases_heavy.*`)
for `crates/js/tests/builtins_collections.rs`:

```
just probe --json tools/probes/js-collections.json > probe.json
node crates/js/tests/data/gen-collection-cases.js probe.json crates/js/tests/data
```

The script leaves out the snippets that need `Proxy`, `WeakMap` or
`BigInt`, and two that run until Chromium's limit of 2^24 entries
(`RangeError: Set maximum size exceeded`; the table unit test checks the
limit with a smaller constant). `collections_gc.js` holds the cases with
collections inside callbacks, adders, `has`, `keys` and `next`; its
expected output is that of Node.js 22 (`just jsdiff` compares it).
`collections_fuzz.js` runs random operations (inserts, deletes, `clear`,
iterators advanced by a few steps, `forEach` and `for`-`of` that change
the table, the set methods) and prints the length and a checksum of its
trace, which are those of Node.js 22 (the seed is fixed).
The hostile tests (`language_hostile.rs`) cover insert and delete churn
under a heap limit of 24 MiB, millions of abandoned iterators, 100,000
live iterators during a million table changes, tables that grow to the
heap limit, keys that a weak hash would put in few buckets, and loops that
add entries as they go. The table has unit tests in `object/table.rs`
(order, `SameValueZero`, compaction with live iterators, `clear`, the
pruning of the cursor list, memory after churn).

### Iterator helper tests

`tools/probes/js-iterators.json` has 499 snippets for Chromium 148 in the
format of `js-collections.json`: the shape of `Iterator`, `Iterator.prototype`
and the helper prototypes (key order, attributes, names, lengths), the
constructor and subclasses, the accessors `constructor` and `@@toStringTag`,
the receiver and argument messages of every method, the order of reads and
closes on bad arguments, `return` in every state, re-entrant `next` and
`return`, `flatMap` closing, `Iterator.from` and its wrapper,
`Iterator.concat`, the consuming methods and chains of 1,000 and 100,000
helpers. `crates/js/tests/data/gen-iterator-cases.js` turns the output into
`iterators_cases.js` and `.expected` (and `iterators_cases_heavy.*`) for
`crates/js/tests/builtins_iterators.rs`:

```
just probe --json tools/probes/js-iterators.json > probe.json
node crates/js/tests/data/gen-iterator-cases.js probe.json crates/js/tests/data
```

The probe file leaves out what swb does differently (see ADR 0026 section
15): `Symbol.dispose`, chains of 5,000 to 50,000 helpers, finite `take` and
`drop` limits above 2^53 - 1, BigInt. `iterators_gc.js` (callbacks, user
iterators and inner iterables that allocate and collect) and
`iterators_misc.js` (patched `next`, subclasses, deep chains) have the
output of Node.js 22 as expected output (`just jsdiff` compares; Node.js
22 lacks `Iterator.concat`, so `iterators_gc.js` polyfills it). The hostile
tests (`language_hostile.rs`) cover chains of 100,000 helpers, deeply
nested `flatMap`, wide `Iterator.concat`, endless iterators with every
consumer, re-entrant `next` and `return` and loops of throwing callbacks.

### Generator tests

`tools/probes/js-generators.json` has 251 snippets for Chromium 148 in the
format of `js-iterators.json`, in five cases: the shape of
`GeneratorFunction`, `%GeneratorFunction.prototype%`,
`%GeneratorPrototype%` and of generator functions and methods (key order,
attributes, `prototype` and its replacement, `new`), the `GeneratorFunction`
constructor (source text, early errors, `new.target`, subclasses), the
`next`, `return` and `throw` protocol of generators, `yield*` (the order of
the `Get`s and calls on a logging delegate, the result object that passes
through, the messages for each form of the operand, `throw` and `return`
with and without the delegate's methods, re-entrant calls) and deep chains.
`crates/js/tests/data/gen-generator-cases.js` turns the output into
`generators_cases.js` and `.expected` (and `generators_cases_heavy.*`, the
chains and recursions of thousands of generators, which run without the
stress mode) for `crates/js/tests/generators.rs`:

```
just probe --json tools/probes/js-generators.json > probe.json
node crates/js/tests/data/gen-generator-cases.js probe.json crates/js/tests/data
```

The script leaves out V8's third message form for some call operands
("yield* (intermediate value)(intermediate value) is not iterable") and the
recursion of 5,000 generators, which Chromium 148 ends with a `RangeError`
and swb runs (see ADR 0026 section 15). `generators_gc.js` (delegates whose
methods and result getters allocate and collect, delegates and received
values that only a suspended generator holds, chains with collections at
every level) has the output of Node.js 22 as expected output (`just
jsdiff` compares). The hostile tests (`language_hostile.rs`) cover chains
and recursions of 100,000 generators with `next`, `return`, `throw`,
spread and `for`-`of`, delegates that throw or return non-objects in hot
loops, re-entrant `next`, `throw` and `return` through a delegate, and
endless delegates under the time and heap limits.

### Promise tests

`tools/probes/js-promises.json` has 257 snippets for Chromium 148 in four
cases: the shape of `Promise`, `Promise.prototype` and of the functions
that the engine makes (resolving functions, the executor of
`NewPromiseCapability`, the element functions of the combinators, the
closures of `finally`), the messages (the constructor, the receiver
checks, `NewPromiseCapability`, `GetPromiseResolve`, `SpeciesConstructor`,
the self-resolution, `AggregateError`), the order of the jobs (chains,
`then` on settled promises, resolution with promises and thenables,
getters of `then`, `finally`, the combinators, subclasses, the `Get`s of
`constructor`, `Promise.try`) and chains of thousands of promises. The
probe's pages have JavaScript disabled, so no timer runs; only the jobs of
promises do. The runner of the file therefore uses promises alone: it
evaluates each snippet with an indirect eval, attaches handlers to a
promise result, lets a chain of `ticks` jobs run (50 by default; a
snippet sets more) and records the result and the lines that the snippet
and its jobs pushed to `log`, in order. `just probe` awaits the runner's
promise. The same runner works unchanged in swb-js, where the harness of
the tests runs the jobs after the script.
`crates/js/tests/data/gen-promise-cases.js` turns the output into
`promises_cases.js` and `.expected` (and `promises_cases_heavy.*`, the
long chains, which run without the stress mode) for
`crates/js/tests/promises.rs`:

```
just probe --json tools/probes/js-promises.json > probe.json
node crates/js/tests/data/gen-promise-cases.js probe.json crates/js/tests/data
```

The script leaves out one snippet where swb names an object differently
in a message (see the script). `promises_gc.js` (executors, handlers,
thenables, `finally` callbacks, subclasses and the combinators that
allocate and collect while only the queue or the reactions of pending
promises hold their values) has the output of Node.js 22 as expected
output (`just jsdiff` compares; Node.js 22 lacks `Promise.try`, so the
file has a fallback for it). `promises.rs` also tests the embedding API:
the order of the drain, the rejection tracker, host reactions, an error
and a termination inside a job. The hostile tests (`promises_hostile.rs`)
cover a chain of a million `then` calls, promises resolved with promises
100,000 levels deep, thenables that resolve with thenables, `Promise.all`,
`allSettled`, `any` and `race` over a million elements (and under a heap
limit of 64 MiB), endless job loops at the deadline, queues, reaction
lists and rejection lists that grow to the heap limit, recursive
executors and a termination that skips the `catch` handlers.

### Async function tests

`tools/probes/js-async.json` has 279 snippets for Chromium 148 in five
cases, with the runner of `js-promises.json` (it waits with a chain of
`then` jobs): the shape of async functions, arrows and methods
(prototypes, no `prototype`, `length`, `name`, the source text, not
constructors), `AsyncFunction` and `%AsyncFunction.prototype%` (key
order, descriptors, the source that the constructor builds, `new.target`,
subclasses), the messages (the early errors of `await` and of the
constructor's source, throws before the first `await`, in the
parameters, rejections caught in `try`, `catch` and `finally`, thenables
that throw, a `constructor` getter that throws), the order of the jobs
(an `await` of a native promise, a thenable, a subclass and a
non-promise; `return` and `return await`; two functions that interleave;
functions that await each other; re-entrant calls), `arguments`, `this`
in async arrows, `super` in async methods, `await` in loops, `for`-`of`
(with the closing of the iterator), destructuring defaults, template
literals and the other operators, the async frames of `stack` (`at async
f`, their positions and `Error.stackTraceLimit`), and recursion and chains
of 100,000 functions. The case files are made as for the promises:

```
just probe --json tools/probes/js-async.json > probe.json
node crates/js/tests/data/gen-async-cases.js probe.json crates/js/tests/data
```

`crates/js/tests/async_functions.rs` runs `async_cases.js` (267 snippets,
normal and stress mode) and `async_cases_heavy.js` (11, normal mode).
The script leaves out one snippet, which shows V8's `at async Promise.all
(index 0)` line (swb has no lines for built-in functions). `async_gc.js` (suspended frames that hold
registers, `arguments`, cells, `finally` state and iterators while the
functions allocate and collect) has the output of Node.js 22 as expected
output (`just jsdiff`). The file also tests the full text of `stack` with
async frames, that a suspended function waiting for a promise that no
one can settle is collected, a call of an async function from the host,
and terminations: an endless `await` loop ends at the deadline, the
result promise stays pending, no handler runs, and a function that was
suspended resumes in a later task. The hostile tests in
`promises_hostile.rs` cover async recursion 100,000 deep (a `RangeError`
rejection, as in Chromium), chains of 100,000 functions that await each
other, endless `await` loops at the deadline and sets of suspended
functions that grow to the heap limit.

### Async iteration tests

`tools/probes/js-async-iteration.json` has 341 snippets for Chromium 148
in seven cases, with the runner of `js-async.json`: the shape of async
generator functions and methods (prototype chains, `prototype`, key order
and descriptors of `%AsyncGeneratorFunction.prototype%`,
`%AsyncGeneratorPrototype%`, `%AsyncIteratorPrototype%`,
`AsyncGeneratorFunction` and its source text, `Array.fromAsync`), the
queue of requests (several `next` calls before the first settles;
`return` and `throw` on generators that are suspended at the start, at a
`yield`, executing, awaiting and completed; `return` of a promise, a
rejected promise and a thenable; a `constructor` getter; the job order of
each), `for await` (over async generators, sync iterables of promises
with a rejecting one and the close of the sync iterator, objects with
`Symbol.asyncIterator`; `break`, `return`, `throw` and labels with the
awaited close; `return` methods that throw, reject or give a non-object;
results that are not objects; destructuring and lexical bindings),
`yield*` in async generators (async and sync delegates, `throw` and
`return` forwarded or missing, the messages by the form of the operand),
`Array.fromAsync` (iterables, array-likes, async iterables, the mapping
function and `thisArg`, `this` constructors, errors and the close of the
iterator), the async frames of `stack`, and long loops, queues and
`yield*` chains. The case files are made as for the async functions:

```
just probe --json tools/probes/js-async-iteration.json > probe.json
node crates/js/tests/data/gen-async-iteration-cases.js probe.json crates/js/tests/data
```

`crates/js/tests/async_iteration.rs` runs `async_iteration_cases.js` (320
snippets, normal and stress mode) and `async_iteration_cases_heavy.js` (9,
normal mode). The script leaves out 12 snippets where swb follows the
specification or has its own limits, with the reasons in
`gen-async-iteration-cases.js`: V8 resumes a `yield*` delegate with
`next(reason)` when a return value rejects, closes iterators in more error
paths of `Array.fromAsync`, shows the frames of built-in `next` methods,
renders every operand of `for await` in its message, and ends a chain of
5,000 delegating generators. The probe file leaves out the cases where
Chromium's `Array.fromAsync` never settles (a `return` that throws or
rejects during the close; V8 calls it again in every job) and runs no
endless loops. `async_iteration_gc.js` (frames, queues, loop records,
Async-from-Sync Iterators and `Array.fromAsync` states that are held only
by generator objects and reactions while the code allocates and
collects) has the output of Node.js 22 as expected output (`just
jsdiff`). The file also tests that unreachable async generators
(suspended at the start, at a `yield` with waiting requests, at an
`await` that no one can settle) are collected, `next` called from the
host, terminations (an endless `for await` loop ends at the deadline, no
handler or `finally` block runs, a generator suspended during the
termination resumes later, one whose frame was removed is completed),
and the single close of `Array.fromAsync` when `return` throws. The
hostile tests in `async_iteration_hostile.rs` cover a chain of 100,000
`yield*` levels (a `RangeError` rejection at the frame limit) and a chain
of 4,000, `for await` over a million values (an async generator, an
array, an async iterator), a queue of a million requests, `Array.fromAsync`
over a million values, endless async iteration at the deadline and
queues and frames that grow to the heap limit.

### Proxy tests

`tools/probes/js-proxy.json` has 672 snippets for Chromium 148 in 31
cases, made from `crates/js/tests/data/proxy-snippets.txt` by
`crates/js/tests/data/gen-proxy-cases.js` (the format of
`js-regexp-builtin.json`, with a prelude). The prelude defines
`tracer(log, name, target)`: a proxy whose handler is itself a proxy that
logs each trap it is asked for, with its key, and forwards it with
`Reflect`, so a snippet shows which internal methods an operation calls
and in which order. The groups: the shape of `Proxy` and
`Proxy.revocable`, the errors of `new Proxy`, every operation on a revoked
proxy, traps that are not callable, each of the 13 traps with every
invariant violation and V8's message, the trap order of `Object`,
`Reflect`, `JSON` (`stringify`, the `parse` reviver), `for`-`in`, `with`,
destructuring, spread, `instanceof`, `Function.prototype.bind`, the
`Array` methods with a proxy `this` and with a proxy on the prototype
chain of arrays, `IsArray`, `ArraySpeciesCreate`, `IsConcatSpreadable`,
`Object.prototype.toString` and `Function.prototype.toString` of proxies,
the uses of the target scripts (the reactive store and the `with` scope of
ars-js/s06.js, the lazy forwarding object and the `apply` trap of
bbc-js/s2.js, the module namespace of bbc-js/s56.js and s57.js), traps
that allocate, chains of 100 to 1,000,000 proxies and `ownKeys` results of
100,000 keys. The case files:

```
node crates/js/tests/data/gen-proxy-cases.js probe \
  crates/js/tests/data/proxy-snippets.txt tools/probes/js-proxy.json
just probe --json tools/probes/js-proxy.json > probe.json
node crates/js/tests/data/gen-proxy-cases.js cases probe.json crates/js/tests/data
```

`crates/js/tests/builtins_proxy.rs` runs `proxy_cases.js` (653 snippets,
normal and stress mode) and `proxy_cases_heavy.js` (9, normal mode, on an
8 MiB thread). The script leaves out the snippets with `Date` or `WeakMap`
and the five of `KNOWN` in `gen-proxy-cases.js`: in a `with` body V8 skips
the second `HasProperty` of GetBindingValue and SetMutableBinding and
resolves an assignment's target after its right side (swb follows the
specification), and V8 words a `construct` trap that is not callable "is
not a function". `proxy_gc.js` (traps that allocate and collect while the
engine holds targets, handlers, keys, descriptors and results) and
`proxy_console.js` (`console.log` shows the target and runs no trap; a
revoked proxy is `<Revoked Proxy>`) have the output of Node.js 22 as
expected output. The hostile tests in `proxy_hostile.rs` (on an 8 MiB
thread, in the debug build of `cargo test`) cover a chain of a million
proxies with every internal method (V8's `RangeError`; `IsArray` and
`[[Call]]` are loops and work), traps that call their own proxy or revoke
it, `getPrototypeOf` traps that make `instanceof`, `for`-`in` and
`isPrototypeOf` endless (the deadline), `ownKeys` results of a huge
`length` (the deadline or the heap limit), a million keys against a
non-extensible target with a million properties and the duplicate check
over a million keys (linear), and trap results that grow to the heap
limit. The test262 subset has `feature Proxy`, `feature
proxy-missing-checks` and the group `test/built-ins/Proxy`; the tests that
include `proxyTrapsHelper.js` run (the tests with `$262.createRealm` stay
skipped).

### Weak collection tests

`tools/probes/js-weak.json` has 318 snippets for Chromium 148 in 11 cases,
made from `crates/js/tests/data/weak-snippets.txt` by
`crates/js/tests/data/gen-weak-cases.js` (the format of `js-proxy.json`,
without a prelude): the shape of `WeakMap`, `WeakSet`, `WeakRef` and
`FinalizationRegistry` (key order, `length`, `name`, attributes, tags), the
constructors (iterables, adders, closing of the iterator, subclasses,
`Reflect.construct` and the order of the `prototype` read), every method
with valid and invalid keys and V8's messages, the receivers, the upsert
methods (the callable check before the key check, callbacks that change
the map), symbols as keys (registered symbols fail, well-known symbols
work), proxies as keys and targets, the uses of the target scripts (the
module cache of bbc-js/s14.js, the core-js checks of bbc-js/s12.js, the
circular-structure checks with `WeakSet` of bbc-js/s18.js and s47.js, the
reactive store of ars-js/s06.js and others) and large tables, registries
and chains. Nothing in them depends on when a collection runs. The case
files:

```
node crates/js/tests/data/gen-weak-cases.js probe \
  crates/js/tests/data/weak-snippets.txt tools/probes/js-weak.json
just probe --json tools/probes/js-weak.json > probe.json
node crates/js/tests/data/gen-weak-cases.js cases probe.json crates/js/tests/data
```

`crates/js/tests/builtins_weak.rs` runs `weak_cases.js` (311 snippets,
normal and stress mode), `weak_cases_heavy.js` (7, normal mode) and
`weak_console.js` (`console.log` of the weak objects; the expected output
is that of Node.js 22). No snippet differs from the specification, so the
`KNOWN` list of the script is empty. The collector cases are swb-only and
force collections from Rust (`crates/js/tests/weak.rs`, normal and stress
mode; the stress mode uses 5,000 instead of 100,000 entries for the
large cases): a value that references its own key, the memory of dead
entries, chains of 100,000 ephemerons in one table and across 1,000
tables inserted forwards and backwards (a bound on the pause), keys that
only another table's value reaches, `WeakRef` targets before and after
`ClearKeptObjects` (and at the end of `run_jobs`), symbol keys, revoked
proxies, cleanup callbacks (once per target, after the collection, in
order, never for unregistered cells, dead registries or dropped queued
registries, a callback that throws, callbacks that collect and register).
The hostile tests in `weak_hostile.rs` (on an 8 MiB thread) cover a
million entries whose keys die under a heap limit of 32 MiB, a chain of a
million ephemerons inserted backwards, a chain, a table, a kept set and a
registry that grow to the heap limit, a callback that registers a new
target each time (2,000 rounds, bounded memory) and the shell's loop of
cleanup tasks in the stress mode (the deadline ends it), 10,000 callbacks
that throw (one error each) and `getOrInsertComputed` callbacks that
change the map or re-enter without end (V8's `RangeError`). The unit tests
of `object/weak.rs` cover the cells of a registry (reuse, stale
references, tokens). The test262 subset has the features `WeakMap`,
`WeakSet`, `WeakRef`, `FinalizationRegistry` and `symbols-as-weakmap-keys`
and the four groups `test/built-ins/WeakMap`, `WeakSet`, `WeakRef` and
`FinalizationRegistry`; no test there needs a forced collection, and the
four cross-realm tests stay skipped.

### BigInt tests

`tools/probes/js-bigint.json` has 868 snippets for Chromium 148 in 23
cases, made from `crates/js/tests/data/bigint-snippets.txt` by
`crates/js/tests/data/gen-bigint-cases.js` (the format of `js-weak.json`;
a BigInt result shows as `1n`), and five hand-written cases of 10a and
10b whose names start with `limit` (the size limit, the messages, the
times, a literal above the limit, the quoting of long texts in
messages), which the generator keeps: literals in all radixes and with
separators, literals as keys of object literals, classes and patterns,
every operator with every type combination (Numbers, strings, booleans,
`undefined`, `null`, symbols, objects with `valueOf`, wrapper objects),
compound assignment, `++` and `--` in all forms, the relational operators
and `==` with Numbers, strings and booleans, `===`, `Object.is`,
`switch`, `includes`, `indexOf`, `Map` and `Set`, property definitions on
frozen objects, the conversions (`String`, template literals, `Number`,
`parseInt`, `JSON.stringify` with and without `toJSON`, `sort`), the
`TypeError` of the Number functions, the `BigInt` function, `asIntN` and
`asUintN` (with `ToIndex`), the prototype methods and their receivers,
property access on primitives, and V8's messages. The case files:

```
node crates/js/tests/data/gen-bigint-cases.js probe \
  crates/js/tests/data/bigint-snippets.txt tools/probes/js-bigint.json
just probe --json tools/probes/js-bigint.json > probe.json
node crates/js/tests/data/gen-bigint-cases.js cases probe.json crates/js/tests/data
```

`crates/js/tests/builtins_bigint.rs` runs `bigint_cases.js` (850
snippets, normal and stress mode), `bigint_console.js` (`console.log` of
`BigInt` values and wrapper objects; the expected output is that of
Node.js 22), both string widths of `StringToBigInt` and of the
comparisons with strings (also ropes), and uses in loops. The group
`sizes` (values beyond swb's limit of 2^18 bits) and the `KNOWN`
snippets of the generator (ECMA-402 locales, `new Date`, the callee text
of `o[Symbol.iterator]()`) are left out. `crates/js/tests/bigint_hostile.rs`
(on an 8 MiB thread) covers endless loops of the slowest operations on
values at the limit against a deadline of 200 ms (multiplication,
division, `toString` in radixes 10 and 36, powers, `BigInt` of a long
text, shifts, bitwise operators, `asUintN`, comparisons with long
strings, `toLocaleString`), values that grow until a heap limit of
64 MiB, a million temporaries under 32 MiB, `BigInt` of a valid and an
invalid text of 50 million units, 240,000 operations that throw,
endless loops of errors whose messages quote a value at the limit (`big
in big`, `Object.create(big)` and others), literals at and above the
limit (a `SyntaxError` at compile time, also in a function that never
runs, as a key and in a pattern) and literal constants in the stress
mode. The test262 subset has the feature `BigInt` and the groups
`test/built-ins/BigInt` and `test/language/literals/bigint`.

### ArrayBuffer and DataView tests

`tools/probes/js-binary.json` has 733 snippets for Chromium 148 in 21
cases, made from `crates/js/tests/data/binary-snippets.txt` by
`crates/js/tests/data/gen-binary-cases.js` (the format of `js-bigint.json`;
the global helpers `hex`, `filled` and `nt` of the generator read the
bytes with a `DataView`, make a buffer from bytes and make a constructor
whose `prototype` getter runs a function), and four hand-written cases
whose names start with `facts`, which the generator keeps: the
properties of Chromium 148 (`SharedArrayBuffer` and the immutable buffers
are not defined), the allocation limits and their messages, and V8's
largest length and `maxByteLength` by bisection. The snippets cover the
constructors and their conversions (also with `valueOf` side effects and
the order of the checks around `OrdinaryCreateFromConstructor`),
subclasses, the properties and their order, the getters, `isView`,
`slice` with every case of `SpeciesConstructor`, `resize`, `transfer`
and `transferToFixedLength`, views that track a resizable buffer and go
out of bounds, every getter and setter in both byte orders with edge
values (NaN, ±0, ±Infinity, subnormals, values that wrap, `BigInt`s out
of range, binary16 ties), detaching and shrinking in the conversions, the
NaN bits, and V8's messages. The case files:

```
node crates/js/tests/data/gen-binary-cases.js probe \
  crates/js/tests/data/binary-snippets.txt tools/probes/js-binary.json
just probe --json tools/probes/js-binary.json > probe.json
node crates/js/tests/data/gen-binary-cases.js cases probe.json crates/js/tests/data
```

`crates/js/tests/builtins_binary.rs` runs `binary_cases.js` (725
snippets, normal and stress mode; the `KNOWN` snippets of the generator
are left out: the order of `ToIndex` in `new ArrayBuffer` and in
`resize`, the NaN bits of `0 / 0` and of `undefined`), `binary_console.js` (`console.log` of buffers and
views; the expected output is that of Node.js 22) and the forms Node.js
cannot print, the `DataView` paths of the target scripts, and views
across collections. `crates/js/tests/binary_hostile.rs` (on an 8 MiB
thread) covers buffers at and above a heap limit of 64 MiB (a
`RangeError`, also for `resize`, `transfer` and `slice`), buffers kept
until the limit (a `RangeError`, not a termination), a loop that drops
its buffers after the `RangeError` and runs to the deadline, garbage,
detached and sliced buffers that are given back (normal and stress
mode), endless loops of 64 MiB allocations,
slices, transfers, resizes and views against a deadline of 200 ms,
`binary_detach.js` (detaching, shrinking, growing and collecting in
every conversion callback of the 22 `DataView` methods, of the
constructor and of the `ArrayBuffer` methods; expected output from
Node.js 22), and the heap accounting of the bytes (a new buffer, a
transfer, a detached buffer, a collection). The test262 runner has
`$262.detachArrayBuffer` and the harness files `detachArrayBuffer.js` and
`byteConversionValues.js`; the subset has the features `ArrayBuffer`,
`DataView`, the `DataView.prototype.*` names, `resizable-arraybuffer`,
`arraybuffer-transfer`, `Float16Array` and
`align-detached-buffer-semantics-with-web-reality`, and the groups
`test/built-ins/ArrayBuffer` and `test/built-ins/DataView`.

### Typed array tests

`tools/probes/js-typed.json` has 9,245 snippets for Chromium 148, made
from `crates/js/tests/data/typed-snippets.txt` (901 snippets, feature 11b)
and `typed-method-snippets.txt` (8,344 snippets, feature 11c; described
below) by `crates/js/tests/data/gen-typed-cases.js` (the format of
`js-binary.json`;
the global helpers `list`, `rab`, `desc`, `keys`, `det`, `nt` and `sp` of
the generator read the elements by index, make a resizable buffer, show a
property descriptor and the own keys, detach a buffer with `transfer`,
and make a `new.target` with a `prototype` getter and a `constructor`
with a `@@species` getter; the helpers of 11c are described in the
generator), two hand-written cases whose names start with
`facts` (the properties of Chromium 148 and V8's length limits; an
array-like source of length 2^35 is not measured, V8 reads all its
elements), and the cases `detach` and `detach-methods`, which the generator
makes from `crates/js/tests/data/typed_detach.js` and
`typed_methods_detach.js`. The snippets of 11b cover the
properties and their order, the abstract `%TypedArray%`, subclasses,
every form of the constructors with the conversions of the length, the
offset and the elements (all element types with the values of
`byteConversionValues.js`), the order of the observable steps, length
tracking and out-of-bounds arrays on resizable buffers, detaching in the
conversions, the exotic internal methods with odd keys ("-0", "1.5",
"1e+21", "NaN", "4294967295", non-canonical strings) through `in`,
`delete`, `Reflect`, `Object.defineProperty`, `Object.freeze`, proxies,
receivers and prototype chains, the generic `Array.prototype` methods on
typed arrays, the accessors, `set` (also overlapping within one buffer),
`subarray`, `slice` and `from` and `of` with every case of the species
constructor, the iterators, and V8's messages. The case files:

```
node crates/js/tests/data/gen-typed-cases.js probe \
  crates/js/tests/data/typed-snippets.txt \
  crates/js/tests/data/typed-method-snippets.txt tools/probes/js-typed.json
just probe --json tools/probes/js-typed.json > probe.json
node crates/js/tests/data/gen-typed-cases.js cases probe.json crates/js/tests/data
```

`crates/js/tests/builtins_typed.rs` runs `typed_cases.js` (897 snippets,
normal and stress mode; left out: the `KNOWN` snippets of the generator,
`Object.isSealed` of a non-extensible array with elements, the iterator
after a `TypeError` and the arguments of `subarray`'s species
constructor), `typed_methods_cases.js` (feature 11c, 8,263 snippets,
normal and stress mode; see below), `typed_console.js` (`console.log` of typed arrays; the
expected output is that of Node.js 22), the forms that Node.js 22 cannot
show (`Float16Array`, the cut after 100 elements), and the typed array
paths of the target scripts (expected output from Node.js 22).
`crates/js/tests/typed_hostile.rs` (on an 8 MiB thread) covers arrays at
and above a heap limit of 64 MiB (a `RangeError` before any work in
proportion to the length, also for array-like sources, `from`, a copy of
another type, `slice` and an overlapping `set`), V8's length messages and
offsets and lengths up to 2^53 − 1, arrays kept until the limit (a
`RangeError`, normal and stress mode), a loop that drops its arrays after
the `RangeError`, endless and huge sources (array-likes, iterators,
proxies, `from` with a mapping function, `set`, iteration, `for`-`in`,
spread, `Object.keys`, `JSON.stringify`) and endless loops of 64 MiB
copies, conversions, allocations and element writes against a deadline
of 200 ms, a `slice` whose `start` shrinks the array to no element,
`typed_detach.js` (detaching, shrinking, growing and collecting
in every callback of the typed arrays for four element types; the
expected output is Chromium 148's, from the probe case `detach`, except 8
KNOWN lines where swb reads the source of `new T(typedArray)` after the
`prototype` getter of `new.target`, as the specification says), the
overlapping copies of `set` and `slice` within one buffer against a model
written in the script, and the heap accounting (the buffer counts, a
`subarray` adds no bytes, a dropped array gives its buffer back). The
test262 runner loads `testTypedArray.js`, `resizableArrayBufferUtils.js`
and `testAtomics.js`; the subset has the features `TypedArray` and the 11
constructor names (with `Float16Array` of 11a), `test/built-ins/TypedArray`
(with a `dir` line for each method of the prototype),
`test/built-ins/TypedArrayConstructors`, `test/built-ins/Atomics` and
`test/built-ins/Uint8Array`.

The snippets of feature 11c (`typed-method-snippets.txt`, made by a
script that is not in the repository; the text file is the artifact)
cover, in groups whose names start with `m-`: the properties and the
key order of `%TypedArray%.prototype`; the receivers of every method (an
object, `undefined`, an array, a `DataView`, a detached or out-of-bounds
array, a `Proxy`) and the order of the receiver check and the argument
conversions; callbacks that are not functions (the values and V8's three
wordings); every method with the 12 element types (four types get all
cases, the others a third of them plus the conversions) for the values
that differ: −0, NaN, the ends of the integer ranges, `BigInt` elements
and operands, `Float16Array`; the species cases of `map` and `filter` and
`TypedArrayCreateSameType` of `toReversed`, `toSorted` and `with`; the
arguments that detach, shrink, grow or empty a resizable buffer in every
method (`ach` in the generator); the sequence of the calls of a
comparator for sizes 2 to 100 and eight comparators (`sc`); the
`Array.prototype` generics on typed arrays; `Atomics` with each operation
and type, the conversion order, the revalidation, `wait`, `waitAsync`,
`notify`, `isLockFree` and `pause`; and the base64 and hex methods with
the options, the ends of the input, whitespace, padding, the three
`lastChunkHandling` values, and targets of 0 to 8 bytes. The groups
`m-known-*` are probed but not run (swb differs on purpose: the generator
says why for each). `typed_methods_detach.js` runs the callback methods,
the comparators, the argument conversions, the species constructors, the
elements' `toLocaleString`, `Atomics` operands and the option getters of
the base64 methods with the four actions (detach, shrink, grow, collect) for
four element types (648 lines; 8 KNOWN lines).
`crates/js/tests/typed_methods_hostile.rs` (on an 8 MiB thread) runs 40
loops over arrays of 64 MiB (`fill`, `reverse`, `copyWithin`, the
searches, the sorts, `join`, `toBase64`, `fromBase64`, the callback
methods, `Atomics`) against a deadline of 200 ms, single calls of the
sort and `join` over 8 M elements, arrays and strings at a heap limit of
64 MiB (`RangeError` for the new arrays, the sort scratch memory, the list
of `filter` and the output of the decoders and encoders; the end of the
script for the text of `join`; "Invalid string length" above the string
limit), a test at 32 MiB that the memory follows the data (a default sort
of 8 MiB of floats with NaNs, a counting sort of 6 MiB, and 20 MiB of
whitespace or bad characters for the base64 and hex decoders: no
`RangeError`), malformed and huge base64 and hex input (16 M characters of
whitespace, 16 M valid characters then a bad one, an error after a full
target), and collections inside the callbacks and comparators with
`BigInt` elements in the GC stress mode.

### Date tests

`tools/probes/js-date.json` has the snippet cases of `Date` for Chromium
148, made from `crates/js/tests/data/date-snippets.txt` (about 5,500
snippets, in groups) by `crates/js/tests/data/gen-date-cases.js` (the
format of `js-bigint.json`, with a `time_zone` for each case). A group runs
in seven zones: UTC, Europe/Berlin, America/New_York, Asia/Kolkata (a
half-hour offset, no summer time), Australia/Adelaide (a half-hour offset,
southern summer time), Australia/Lord_Howe (a 30-minute change) and
Pacific/Apia (the day 2011-12-30 does not exist); a line `## NAME @ Zone,
Zone` restricts a group, also to the fifteen `EXTRA_ZONES` of the generator
(Europe/London, Europe/Dublin, America/Los_Angeles,
America/Argentina/Buenos_Aires, Asia/Kathmandu, Africa/Casablanca,
Africa/Windhoek, Antarctica/Troll, Asia/Almaty; and, for the equivalent
year of the names, Africa/Cairo, America/Sao_Paulo, Asia/Tehran,
Asia/Amman, America/Santiago, Pacific/Fiji) that only the groups
`names-more`, `names-years`, `names-edge` and `names-edge-1970` use. A
line that starts with `!known ` marks a snippet where swb differs from
Chromium on purpose (ADR 0027 section 8: for `Date.parse`, 501 texts of
the groups `parse-fallback*` and `parse-forms` in six classes, and 27 of
`parse-free`), `!later ` one that needs a feature that is not there yet
(both are probed, not run; no snippet has `!later` since 12b). No
snippet depends on the current time. The groups: `shape` (the properties, their
order and attributes, `Date()` as a function, subclasses and `new.target`),
`methods` and `receivers` (the length, the name and V8's message of every
method for a wrong receiver), `toprimitive`, `ctor` and `utc` (every form
of the arguments, the order of the conversions, huge and non-finite
values, two-digit years, the ends of the range), `getters` and `strings`
(the getters and the string forms of 105 instants from year -271821 to
275760, also the round trip through `Date.parse`), `names` and `names-more`
(the long zone names and the GMT format, in 16 zones, at times that
include the years before 1970 and after 2038), `transitions` (the local times around the changes of
each zone, in both directions, and the setters across them), `setters`
(every setter with every kind of argument on eleven dates, the order of
the conversions, a `valueOf` that changes the date), `parse` (the date
time string format with the forms around each rule, and the output of
`toString` and `toUTCString`), `parse-fallback`, `parse-fallback-more`,
`parse-fallback-long` and `parse-forms` (Chromium's other forms in New
York and Berlin: a table of dates, clocks and zones, a deterministic
sample of random token mixes, long runs, units that are white space or
not, what the constructor and the string forms of `Date` read back; in
`parse-forms` the probes of the separators, the order of the fields, the
clocks and the zones that set the rules of ADR 0027 section 5a, and every
97th text of a generated list of 129,000 dates x clocks x zones),
`parse-free` (the free text before the date and the expanded year at the
start, from the review of 12b),
`names-years` (the zone names on 122 days of 28 years before 1970 and
after 2037, in seven zones with year-dependent rules: the table of
equivalent years), `names-edge` and `names-edge-1970` (where the
equivalent year starts) and `realworld`.

```
node crates/js/tests/data/gen-date-cases.js probe \
  crates/js/tests/data/date-snippets.txt tools/probes/js-date.json
just probe --json tools/probes/js-date.json > probe.json
node crates/js/tests/data/gen-date-cases.js cases probe.json \
  crates/js/tests/data/date-snippets.txt crates/js/tests/data
```

`crates/js/tests/builtins_date.rs` runs `date_cases.js` (the snippets once
and the index list of each zone) in each zone, normally and in the GC
stress mode, against `date_cases_ZONE.expected` (about 18,600 results in
22 zones). It needs
the time zone database of the system (`/usr/share/zoneinfo`) with the 16
zones; the old offsets of the cases come from tzdata and agree with the
ICU data of Chromium 148 in these zones (Europe/Zagreb does not agree
before 1884 in Debian's tzdata, so Berlin is the northern zone). It also
tests the host clock, a POSIX rule as the zone and `console.log` of dates.
The zone names depend on the database in two ways: the saving flag for
the zones of `names-more` (the database must have Dublin's winter time
as `GMT` with a negative saving, or in rearguard form: `zone.rs` handles
both), and the offsets of years before 1900.
`date_hostile.rs` runs: strings of up to 100 M units to `Date.parse` and
the constructor (also as ropes and as the end of a `toString` text), loops
of long parses and of every string form and setter against a deadline of
300 ms, 900 pairs of huge and non-finite values in every position of the
constructor, `Date.UTC` and the setters, the ends of the time range in
six zones, conversions that change the date or collect (also in the GC
stress mode), and a loop of 200,000 dates that the collector frees; for
the written forms: runs of 20 M units of digits, words, white space,
parentheses, NUL units and lone surrogates, and loops of long texts that
end at the deadline (the scan is charged). The
unit tests of `crates/js/src/date/` check the calendar over the range,
`MakeDay` and `MakeTime` at their edges, the zone with the skipped and
repeated times and the eras beyond the range of `jiff`, the formats, the
exact parsers, each form of the ISO variants and the written forms
(`iso_variants.rs`, `written.rs`), the table of equivalent years and the
zone names (`zone_names.rs`, `zone.rs`). The names were also compared with Chromium for
all 484 zones of the system database at 18 instants each (not in the
repository: a probe file made by a script of the scratchpad; the 8,000
results with equal offsets are equal, see ADR 0027 section 6). The data of
the names is made by `just tools js-time-zone-names` (next table). test262 runs `test/built-ins/Date` and
`test/annexB/built-ins/Date` and loads `assertRelativeDateMs.js` and
`dateConstants.js`; the 155 tests of other directories that use `Date`
run too.

### Intl tests

`tools/probes/js-intl.json` has the snippet cases of `Intl` for Chromium 148
(M9 feature 3, ADR 0027 section 10): 1,206 snippets from
`crates/js/tests/data/intl-snippets.txt` in 32 cases, made by
`crates/js/tests/data/gen-intl-cases.js` (the format of `js-date.json`;
a group runs in six zones: UTC, Europe/Berlin, America/New_York,
Asia/Kolkata, Australia/Adelaide and Australia/Lord_Howe, or in the zones
that its `## NAME @ Zone, Zone` line names). The groups: `basics` (the
shape of the objects, the locales, the receiver errors), `matrix` (256
option sets of `DateTimeFormat` in `en-US` and `en-GB` at five instants:
hours 0 and 12, one-digit days, the year boundary; the styles, the hour
cycles, the time zone names), `number` (the options, the errors, the
styles, `-0`, NaN, Infinity, `BigInt` and string values), `rtf` (the
units, the styles, 0, -1, 1, fractions), `tolocale` (the arguments of the
three `Date` methods and of `Number.prototype.toLocaleString`, and
invalid time zones), `misc` (the order of the reads of the options, the
time zone names, the canonical locales, `formatToParts`), `more` and
`inventory` (the calls of Ars Technica, BBC, Craigslist and the
analytics scripts, in six zones), and `fix` (the review fixes: the order
and the checks of the options, the currency digits, the plural of units,
number strings, the names of UTC, the tags, the fractions, the errors of
`null` options; in UTC). A line that starts with `!known ` is a
departure from Chromium (ADR 0027 section 10): it is probed, not run.

```
node crates/js/tests/data/gen-intl-cases.js probe \
  crates/js/tests/data/intl-snippets.txt tools/probes/js-intl.json
just probe --json tools/probes/js-intl.json > probe.json
node crates/js/tests/data/gen-intl-cases.js cases probe.json \
  crates/js/tests/data/intl-snippets.txt crates/js/tests/data
```

(`gen-intl-cases.js show probe.json` prints the results of a probe file as
lines, for a scratch snippet file.) After a change of the snippets, run
the probe three times and compare the outputs; the results must be equal.
`crates/js/tests/builtins_intl.rs` runs `intl_cases.js` in each zone,
normally and in the GC stress mode, against `intl_cases_ZONE.expected`
(1,125 results in the UTC file, 40 to 91 in the others), and tests the departures, 200,000
formatters in a loop and the limits of the options. The unit tests of
`crates/js/src/intl/` check the patterns (`pattern.rs`: the matching, the
widths, the joins, the appended fields), the numbers, the relative times
and the tags. The data of the locales is made by
`just tools js-intl-data` (next table); `tools/tests/test_js_intl_data.py`
tests its readers. The story times of Ars Technica are in the record of
`crates/automation/tests/ars_technica.rs` (`times` in `data/ars-technica.js`;
Chromium's record from `swbtools replay`, three equal runs). test262 runs
the groups `test/intl402/DateTimeFormat`, `NumberFormat`,
`RelativeTimeFormat`, `Intl`, `Date` and `Number`
(`crates/js/test262/subset.txt`; `group_of` counts three components for
`test/intl402/` as for `test/built-ins/`; the tests with the features
`Temporal`, `formatRange`, `dayPeriod`, `NumberFormat-v3` or the harness
file `testIntl.js` are skipped). The hostile cases `intl-formatters-loop-js-on`,
`intl-number-digits-js-on` and `intl-locale-lists-js-on` are in
`tools/swbtools/hostile_cases/write_intl_lazy.py`.

## Web API bindings

The glue between JavaScript and the Web API implementations is generated
from IDL files (ADR 0028 section 5) by `swb-webidl` (`crates/webidl/`)
and checked in. There are two sets (`swb_webidl::binding_sets`):

| Set | IDL | Output |
|-----|-----|--------|
| The browser's | every `.idl` file in `crates/web/idl/` | `crates/web/src/generated/` |
| The tests' | `crates/web/idl/webidl.idl` and `crates/web/tests/idl/test.idl` | `crates/web/tests/generated/` |

After a change of an IDL file or of the generator, run `just bindings`
(`cargo run -q -p swb-webidl`; `--check` only reports the files that
differ) and commit the generated files with the change. The freshness
test (`crates/webidl/tests/freshness.rs`, part of `just test`) runs the
generator in memory and fails if a checked-in file differs or a file in
an output directory is not generated. The generated files are not
formatted by `rustfmt` (`#[rustfmt::skip]` on their `mod`).

An attribute of the type `EventHandler`, `OnErrorEventHandler` or
`OnBeforeUnloadEventHandler` (the event handler IDL attributes, feature
6d1) gets no trait method: the generator writes a getter and a setter that
call `Host::event_handler` and `Host::set_event_handler` with the target
(the node, or the window for `Window`) and the attribute name. The default
host methods answer `null` and ignore the setter, so the test IDL needs no
code for them (a unit test of the generator checks the glue).

- `crates/web/tests/bindings.rs`: the test IDL has one member per type and
  extended attribute that the generator supports (integers with
  `[Clamp]` and `[EnforceRange]`, floats, the string types, nullable,
  optional with defaults, variadic, sequences, records, dictionaries with
  inheritance, enumerations, callback functions and interfaces, promises,
  `any`, `object`, unions, overloads, `[Reflect]` and its variants,
  `[Global]`, `[LegacyUnforgeable]`, `[Replaceable]`, `[PutForwards]`,
  `[SwbCustom]`, static operations, `stringifier`). A test host with a
  fake document implements its traits. Each case is a script whose
  string value (and, after the jobs, the global `out` if the script sets
  it) is compared with the expected text. `crates/web/tests/legacy/` has
  the legacy platform objects and iterable declarations of the test IDL
  (interfaces shaped like `NodeList`, `HTMLCollection`,
  `HTMLOptionsCollection`, `DOMStringMap`, `Storage`, `HTMLFormElement`
  and `Headers`) with their test implementation and cases.
- `crates/web/tests/dom.rs`: the runtime of a document
  (`ScriptRuntime` with a test document that the test parses and lends):
  every case of `tools/probes/web-dom-tree.json` with Chromium's values
  (`tests/dom/cases.rs`, generated from the probe's `--json` output; the
  values where swb departs on purpose are overridden in `SWB_VALUES` of
  `dom.rs` with the reason; none is left since feature 6c2), and the interface objects, property names,
  descriptors, argument checks, `Event` and `DOMException` of the browser's
  glue; also expandos and identity across collections, the live
  `childNodes`, the console buffer, the evaluation forms and the task time
  limit. Unit tests in `web/src/dom/lists.rs` count the rebuilds of the
  caches of `childNodes` and `children` (a loop over a list builds it once;
  the first list built after a change drops the stale caches).
- `crates/web/tests/dom_mutation.rs`: the DOM changes of feature 6a: every
  case of `tools/probes/web-dom-mutation.json` (476 cases: the results and
  the exceptions of the tree changes, the `ParentNode` and `ChildNode`
  methods, `cloneNode`, `normalize`, `compareDocumentPosition`,
  `isEqualNode`, `textContent`, the attribute methods, `Attr`,
  `NamedNodeMap`, `classList`, `dataset`, the node factories,
  `getElementById`, and scripts that remove or move script elements
  during the parse) with Chromium's values
  (`tests/dom_mutation/cases.rs`, generated from the probe's `--json`
  output; `SWB_VALUES` has the two departures: `Attr` is not a `Node`, and
  `setAttribute('Q:C')` changes a namespaced `q:c`),
  each with and without the GC stress mode; also identity and expandos of
  the views across collections, live lists and the node limit.
- `crates/web/tests/dom_query.rs`: the queries and markup of feature 6b:
  every case of `tools/probes/web-dom-query.json` (78 cases, 406 values:
  the selector methods with their `SyntaxError` messages, `:scope`, the
  pseudo-classes of the document's states, the live collections of
  `getElementsBy*` and of the document after changes, `window[name]` with
  several elements, the serialization of void elements, quotes, `&`,
  `template`, `noscript`, raw text elements, `pre`, SVG and MathML
  namespaces and prefixes, `innerHTML`, `outerHTML` (with the text nodes
  that Chromium joins) and `insertAdjacent*` with their exceptions, the
  parse contexts, `template.content`, `DOMParser`, `createHTMLDocument`
  and `createDocumentType`) with Chromium's values
  (`tests/dom_query/cases.rs`, generated from the probe's `--json`
  output; three Chromium runs gave equal values; `SWB_VALUES` has the two
  departures: a new collection at each `getElementsByClassName` call, and
  U+FFFD for a lone surrogate), each with and without the GC stress mode;
  also a loop over live lists that change at each step, queries over a
  tree of 4,000 elements and a read and write of `innerHTML` in a tree
  of 100,000 levels. Unit tests in `web/src/dom/lists.rs` count the
  rebuilds of the lists (the lists of `getElementsBy*` are not
  registered); in `dom/src/parser/tests.rs` the `noscript` parse by
  context, `parse_document` and its limits; in `style/src/query.rs` the
  queries and a selector with many combinators on a deep tree.
- `crates/web/tests/html_elements.rs`: the HTML element interfaces of feature
  6c: every case of `tools/probes/web-html-elements.json` that is not about
  form controls (prototype chains and constructor names of all element
  interfaces, `new` and calls of the constructors, the reflected
  attributes of each interface from `idl/html.idl` with missing, invalid,
  case-folded, negative and overflowing values and with writes of many
  kinds, `HTMLElement` members, URL decomposition of `a` and `area`,
  token lists with `supports`, tables) with Chromium's values
  (`tests/html_elements/cases.rs`, generated from the probe's `--json`
  output; three Chromium runs gave equal values), each with and without
  the GC stress mode; also tests of the element lists with 2,000 to 5,000
  rows, controls and options. The test document resolves URLs against
  its `base` element.
- `crates/web/tests/content_editable.rs`: `contentEditable` and
  `isContentEditable` of feature 12b: every case of
  `tools/probes/web-content-editable.json` (the getter for 16 attribute
  values, the setter with 21 values and Chromium's `SyntaxError`, the
  inheritance through ancestors, the SVG elements that lack the members,
  `:read-write` and `:read-only` for hosts, islands, controls and SVG,
  `tabIndex`) with Chromium's values (`tests/content_editable/cases.rs`,
  generated from the probe's `--json` output, three equal Chromium runs),
  each with and without the GC stress mode.
- `crates/web/tests/svg_elements.rs`: the SVG element interfaces of feature
  6c2: every case of `tools/probes/web-svg-elements.json` (151 queries:
  constructor names and prototype chains of the SVG elements made by
  `createElementNS`, the parser, `innerHTML` and cloning, with unknown names
  and names with other case; `className` as `SVGAnimatedString` with reads,
  writes of every kind of value, the `class` attribute after writes, brand
  checks and `classList`; `ownerSVGElement` and `viewportElement` through
  `symbol`, `image`, `foreignObject` and HTML elements; `dataset`,
  `tabIndex`, `autofocus`; the members of `style`, `script`, `a` and `svg`)
  with Chromium's values (`tests/svg_elements/cases.rs`, generated from the
  probe's `--json` output; three equal Chromium runs), each with and
  without the GC stress mode, and tests of the `className` object across
  collections and of a loop of 20,000 writes. `SWB_VALUES` is empty: the
  probe asks only for the members that swb has (`idl/svg.idl` lists what is
  cut).
- `crates/web/tests/image_option.rs`: `new Image()` and `new Option()`
  (feature 6c2): every case of `tools/probes/web-image-option.json` that
  does not need the form state (the function object: `name`, `length`,
  `prototype`, the descriptors; the arguments and their conversions; the
  calls without `new`, with `call`, `apply` and `Reflect.apply`;
  `Reflect.construct` and `class extends`; the node document; options in
  a `select`), each with and without the GC stress mode, 200 mixed
  objects across a collection, and a loop of 100,000 calls. `SWB_VALUES`:
  `new Image(undefined, 5)` and the non-object `prototype` of `new.target`
  (Web IDL takes the interface prototype; Chromium `Object.prototype`). The `forms-option` cases (the selectedness
  that the fourth argument sets, in a select) run in `script_html.rs`
  (`tests/script_html/option_cases.rs`). The generator tests for
  `[LegacyFactoryFunction]` are in `crates/webidl/src/lib.rs`
  (`a_legacy_factory_function_is_a_constructor_of_the_global_object` and
  the error cases); `Runtime::define_constructor` is tested in
  `crates/js/tests/host_classes.rs` with the test host's `Make2`.
- `crates/engine/tests/script_dom.rs` has two tests of feature 6c2: an image
  made by `new Image()` loads when it goes into the document (and does not
  load before; the width and height arguments size the box), and a class
  change of an SVG element through `className.baseVal`, `classList` and
  `setAttribute` restyles it.
- `crates/engine/tests/script_html.rs`: form controls from scripts
  (feature 6c): the `forms-` cases of the same probe file (input values and
  their dirty flag, `checked` and radio groups, `textarea`, `select`,
  `option`, `form.elements`, `label`, `legend`) run in a page with
  JavaScript on, and checks of what a probe cannot see: a script write
  reaches the fragments, `:checked`, `:valid` and `:placeholder-shown`;
  values survive a move; 20,000 controls and options in a loop; the
  budget of 32 MiB for the values of controls; selects, options and clones
  that keep their state outside the document.
  `SWB_VALUES` has the departures (a color name stays unconverted; a select
  that grows between two reads; `img` is not a named property of a
  form; a control named like a built-in member of its form does not hide
  it; an option that leaves a select without a built state; a removed and
  inserted radio button; a range value after a change of `max`).
- `crates/web/tests/input_events.rs`: the event interfaces of feature 6d1:
  every case of `tools/probes/web-input-events.json` (7 cases, 149
  queries: the constructors, init dictionaries, defaults, conversions and
  error messages of `UIEvent`, `MouseEvent`, `PointerEvent`, `WheelEvent`,
  `KeyboardEvent`, `FocusEvent`, `InputEvent`, `CompositionEvent`,
  `TextEvent`, `SubmitEvent`, `HashChangeEvent`, `MessageEvent`,
  `StorageEvent`, `BeforeUnloadEvent`, `DragEvent`, `TransitionEvent` and the
  device events; `which`, `getModifierState`, `fromElement` and `toElement`,
  tilt and altitude, the `init*` methods; all `createEvent` names with
  their case folding and the names that throw) with Chromium's values
  (`tests/input_events/cases.rs`, generated from the probe's `--json`
  output; three equal Chromium runs), each with and without the GC stress
  mode; also event objects across a collection and a loop of 50,000
  dispatches. `SWB_VALUES` has the departures (`offsetX` and `layerX` after
  the dispatch, the order of the members of `PointerEvent`, `MessagePort`,
  the frozen `ports`, `userActivation`).
- `crates/engine/tests/script_input.rs`: the event handlers, focus, `click()`,
  activation and the form methods of feature 6d1 in a page with JavaScript
  on: every case of `tools/probes/web-input-handlers.json` (10 cases, 234
  queries: handler attributes against properties, `toString`, the scope
  chain with the form and the document, `return false`, the order of
  handlers and listeners, errors in handlers and `window.onerror` with five
  arguments, compile errors with Chromium's messages and line numbers,
  `body` and the window, focus events in Chromium's order with listeners that
  move the focus, `activeElement`, the focus fixup (removal, moves, `hidden` on the element and on an ancestor), the scope chain of `body` handlers, `click()` on
  checkboxes, radio buttons, labels (also a text input in a label) and disabled controls, canceled clicks,
  `dispatchEvent` of clicks, `requestSubmit`, `submit`, `reset` and their
  events and recursion flags) with Chromium's values
  (`tests/script_input/cases.rs`); `SWB_VALUES` has two departures
  (the `toString` of an empty
  attribute, `window.name`). Also what a probe cannot see: the navigation
  that `a.click()` and `form.submit()` start after the task, a canceled
  click that does not follow the link, a fragment link that scrolls, an
  invalid form that is not submitted and gets the focus, the scroll after
  `focus()`, `window.onerror` and `onunhandledrejection` for real errors,
  and `body onload` as the window's handler.
- `crates/web/tests/events.rs`: the event core (feature 5a): every case
  of `tools/probes/web-events.json` with Chromium's values
  (`tests/events/cases.rs`, generated from the probe's `--json` output as
  for `dom.rs`; `SWB_VALUES` overrides the values where swb departs: no
  `signal` option, the `object` type of `PromiseRejectionEvent.promise`), the console lines of
  exceptions in listeners (Chromium's messages of the probe's `error`
  events), the engine's entry for trusted events, an endless listener at
  the time limit, listeners across collections, nested dispatches and
  many listeners on one target. `tests/common/mod.rs` holds the test
  document, the evaluation helpers and the run of probe cases that
  `dom.rs` and `events.rs` share.
- `crates/web/tests/event_loop.rs`: the event loop (feature 5b): every
  case of `tools/probes/web-event-loop.json` (the order of tasks,
  microtasks and timers, the nesting clamp, the arguments, `this` and ids
  of timers, `error` and `unhandledrejection` events and their attributes,
  the checkpoint after callbacks, the clock) with Chromium's values
  (`tests/event_loop/cases.rs`, generated as for `dom.rs`) in virtual
  time, both GC modes; `SWB_VALUES` has the two departures (lines of
  inline scripts count from the script, `reportError` of a value that is
  not an error has no position). Also: console lines of canceled and not
  canceled reports, an error in an `error` listener, compile errors,
  `setInterval(f, 0)`, endless timers and microtask chains at the time
  limit, the budget of long tasks, the heap limit, the timer limit,
  finalization cleanups, evaluations of promises in virtual time and a
  fixed start time. The probe needs the real time of Chromium; with
  `--with-swb` swb runs it in real time too (`swb` without
  `--virtual-time`), and 46 of its 48 rows match.
- `crates/engine/tests/event_loop.rs`: the page's event loop: timers that
  fire through `Page::pump`, virtual time with a fixed start
  (`run_event_loop`), `wait_until_idle` with a timer chain and an
  interval, evaluations of promises that settle later, and the drop of a
  runtime at the heap limit.
- `crates/engine/tests/scripts.rs`: scripts in a page: the inline scripts
  in the parse, DOM changes that reach the engine, the console, a new
  runtime per document, JavaScript off, the page that refuses JavaScript
  without a big stack, `document.title` on the page fixtures with
  JavaScript on (Chromium's values), and `Page::dispatch_event`. `crates/engine/tests/script_memory.rs`
  (one test, its own process) checks that the resident set size comes
  back after a navigation drops a runtime that held about 100 MiB.
- `crates/engine/tests/script_dom.rs`: DOM changes from scripts reach the
  engine (feature 6a): an inserted, moved and removed element changes the
  boxes, `classList`, `id`, `style`, `textContent` and `data` restyle and
  relayout, and an inserted `style`, `link rel=stylesheet` and `img` apply
  and load (the removal drops the sheet; a changed `src` loads again).
  Feature 6b: markup (`insertAdjacentHTML`, `innerHTML`, `outerHTML`) with
  a style, a link, an image and boxes reaches style, layout and the loads,
  its scripts do not run, and the documents of `DOMParser` and
  `createHTMLDocument` are not rendered and load nothing (a node that
  moves into the page does). Feature 7a: `element.style` writes (a
  property, `setProperty` with a priority against a sheet's
  `!important`, `cssText`, `removeProperty`, `display: none`) restyle and
  lay out, and `focus()` after DOM changes computes the styles of the
  element and its ancestors only (the flush counters show no full
  restyle in the task).
- `crates/web/tests/cssom_style.rs`: `element.style` and the `CSS`
  namespace (feature 7a): every case of `tools/probes/web-cssom-style.json`
  (11 cases, 97 queries: the `style` attribute and its block, the property
  names and feature tests, the objects and their descriptors, priorities,
  `cssText`, shorthands, values, the quirks mode, `CSS.supports`,
  `CSS.escape`) with Chromium's values (`tests/cssom_style/cases.rs`,
  generated from the probe's `--json` output; three equal Chromium runs);
  `SWB_VALUES` has three departures (the properties that swb does not
  parse, `font-tech()`, the members of `CSS`); also a loop of 20,000 reads
  and writes and the object across a collection. The values of each
  property are tested in `swb_style` (`cssom/tests.rs`): the 843 values of
  `tools/probes/web-cssom-values.json` (`cssom/chromium_rows.rs`, generated
  from its `--json` output) with the departures listed in the test, and
  the block algorithms (priorities, shorthands from longhands, `cssText`
  parsing, removal, the quirks mode, `CSS.supports`, `CSS.escape`).
  `engine/src/document/tests.rs` has the invalidation from the journal
  (changes in detached subtrees and template contents keep the styles),
  the element styles against the full styles and the flush counters.
- `crates/engine/tests/computed_style.rs`: `getComputedStyle` (feature
  7a2): every case of `tools/probes/web-computed-style.json` (25 cases,
  324 queries: the 843 values of `web-cssom-values.json` read through
  `getComputedStyle` in a box of 400x300, the object and its errors,
  colors, values that layout resolves, grid, fonts, shorthands,
  pseudo-elements, elements that are not rendered or not in the document,
  style changes seen through a live declaration, quirks mode) with
  Chromium's values (`tests/computed_style/cases.rs`, generated from the
  probe's `--json` output with the URLs of the probe's directory written
  `BASE/`; three equal Chromium runs). `SWB_VALUES` lists the departures
  with their reasons (swb's parsers and computed values, the grid track
  sizes, `::marker`, `::placeholder` and the pseudo-elements that swb does
  not style, the number of properties, and three layout differences of
  the backlog). Also: the flush counters of a style value and of a value
  that layout resolves, and the font context that a task lends. The rules
  that need no document are tested in `swb_style::cssom::resolved`.
- `crates/engine/tests/cssom_sheets.rs`: the style sheets and rules of
  scripts (M9 feature 6, ADR 0028 section 10): every case of
  `tools/probes/web-cssom-sheets.json` (14 cases, 90 queries: the owner
  of a sheet after `remove()` and text writes, 25 writes of a `style`
  element's children and data and whether the sheet stays;
  `document.styleSheets`, `sheet`, the sheet attributes and `MediaList`,
  `insertRule` and `deleteRule` with their exceptions, the legacy
  `addRule` and `removeRule`, `CSSRuleList`, `cssText` of each rule kind,
  `selectorText` and `rule.style` with their effect on the computed style,
  grouping rules, `disabled`, the cascade order of inserted rules, the
  interface objects, quirks mode, and the sheets of `link` elements of the
  page's and another origin) with Chromium's values
  (`tests/cssom_sheets/cases.rs`, generated from the probe's `--json`
  output; three equal Chromium runs; after a change of the probe file run
  `uv run --project tools swbtools probe --json tools/probes/web-cssom-sheets.json > chromium.json`
  three times, check that the outputs are equal, then
  `uv run --project tools swbtools cssom-cases chromium.json` and
  `just fmt`; the generator is `tools/swbtools/cssom_cases.py`, tested by
  `tools/tests/test_cssom_cases.py`). The pages and resources come from a
  fake fetcher that serves them as the probe's server does
  (`http://127.0.0.1:8000/case-N/`, the second origin on port 8001).
  `SWB_VALUES` lists the departures with their reasons (the rules that
  swb's parser drops, `@import` and alternate sheets not loaded, the
  members that swb leaves out). Also: a page in the pattern of CSS-in-JS
  libraries (rules inserted into an empty `style` element's sheet at
  computed indexes, before and after the elements exist, groups deleted)
  and the flush counters of rule changes (one stylist build per flush).
  The model is tested in `swb_style::cssom::sheet` (`sheet/tests.rs`) and
  `swb_css` (`parse_rule`, `@keyframes`, `cssom_text`).
- `crates/engine/tests/style_inert.rs`: the properties without effect on
  layout and paint (feature 11c1, ADR 0028 section 10): every case of
  `tools/probes/web-style-inert.json` (6 cases, 48 queries: `transition`
  with its longhands and the `-webkit-` aliases, `will-change`,
  `touch-action`, `perspective`, `perspective-origin`; the values that
  `element.style` writes, the shorthand and its longhands in a block,
  `cssText`, feature tests, `CSS.supports`, the computed values) with
  Chromium's values (`style_inert/cases.rs`, generated from the probe's
  `--json` output; three equal Chromium runs), no departure; and the
  cascade of a sheet into the computed style. The probe tools disable
  transitions with `transition: none !important` in the page, so the
  computed cases write with `!important` in the style attribute. The
  grammar and the rules are tested in `swb_style` (`properties/inert.rs`).
- `crates/web/tests/geometry_matrix.rs`: `DOMMatrix`, `DOMMatrixReadOnly`,
  `WebKitCSSMatrix`, `DOMPoint` and `DOMPointReadOnly` (feature 11c1,
  ADR 0028 section 13): every case of
  `tools/probes/web-geometry-matrix.json` (14 cases, 53 queries: the
  interface objects, property order and descriptors, about 80 matrix strings,
  sequences, dictionaries and typed arrays, attributes and the 2D flag,
  every operation and its `...Self` form, inversion, stringification,
  `toJSON`, points) with Chromium's values
  (`geometry_matrix/cases.rs`, generated from the probe's `--json` output;
  three equal Chromium runs), each with and without the GC stress mode, no
  departure; and the limits of a matrix string. A query that prints a
  matrix writes `-0` as `0` (`F` in the probe), except where a case checks
  the sign of zero (`scale(-1)`, `flipX()`). The math is tested in
  `web/src/matrix.rs` and the string parser in `style/src/transform_list.rs`.
- `crates/engine/tests/geometry.rs`: geometry and scrolling from scripts
  (feature 7b): every case of `tools/probes/web-geometry.json` (25 cases,
  162 queries: `getBoundingClientRect`, `getClientRects`, `offset*`,
  `client*` and `scroll*` of block, inline, positioned, transformed,
  scrolled, flex, grid, table, SVG and `details` boxes, rounding, the root
  and the body in standards and quirks mode, `DOMRect`, the window's
  metrics, `elementFromPoint`, `offsetX` of dispatched events, the scroll
  of `focus()`, `img.width`) and of `tools/probes/web-scroll.json` (14
  cases, 245 queries: the scroll methods, clamping, `scrollIntoView`, the
  order of `scroll` events, huge sizes, the rejected promises of feature
  7b2; the six cases `scroll-margin*`, `scroll-padding*` and
  `scroll-margin-focus` of feature 12a: `scroll-margin` and `scroll-padding`
  for `scrollIntoView()`, `focus()` and the fragment, in the viewport and in
  nested scroll containers, with their computed and declared values; the
  fragment scroll itself is in `tests/scrolling.rs` with the values of
  `tools/probes/web-scroll-fragment.json`) with Chromium's values
  (`geometry/cases.rs`, generated from the probes' `--json` output, three
  equal Chromium runs); `geometry/departures.rs` lists the departures with
  their reasons. Also: the flush counters of geometry reads, a loop of
  style writes and geometry reads that ends at the task deadline, and the
  order of the `scroll` events of script scrolls. The tasks that are due
  run between two queries, as between two calls of the probe.
- `crates/engine/tests/rendering.rs`: the rendered text and the rendering
  update (feature 7b2): every case of `tools/probes/web-inner-text.json`
  (12 cases, 136 queries: `innerText` of blocks, line breaks, hidden and
  replaced content, tables, white space, `text-transform`, the kinds of
  boxes; the `innerText` and `outerText` setters), `web-match-media.json`
  (7 cases, 148 queries: the serialization and evaluation of 110 media
  queries, the `MediaQueryList` interface, `change` events after the
  `viewport` and `colorScheme` steps), `web-render-update.json` (6 cases,
  30 queries: `requestAnimationFrame` and its handles, times and errors, the
  order of the steps of a frame) and `web-svg-geometry.json` (3 cases, 50
  queries: `getBBox`, `getTotalLength`, `createSVGRect`), in virtual time,
  with the steps of the cases; `rendering/departures.rs` lists the
  departures. Also: the flush counters of `innerText`, a
  `requestAnimationFrame` loop of 60 frames in a second of virtual time, a
  callback that never returns, and `change` events after viewport changes.
- `crates/engine/tests/script_processing.rs`: scripts in the HTML parser
  (feature 5c): every case of `tools/probes/web-scripts.json` with
  Chromium's values (`tests/script_processing/cases.rs`, generated from the
  probe's `--json` output), served by a fetcher that delays each resource
  as the probe's server does (real time; the cases run in parallel);
  `SWB_VALUES` has the departures of the `document.write` cases below. Also: the
  load as `page.waitForLoad` sees it (a parser-blocking script delays it;
  a request that a `load` listener starts does not), at most 64 script
  fetches at once, a stopped load (also the `import()` fetches in flight,
  which fail as network errors, `a_stopped_load_fails_the_module_fetches_of_import`),
  and scripts that stopped (time
  limits) while the parser waits or before it reaches more scripts (the
  parse finishes without them). A case without `resources` loads from a
  file, one with `resources` over HTTP (`Case.file`); "the end" of the
  parse differs (ADR 0028 section 8). The order of parser-blocking,
  inline, deferred, async and inserted scripts with style sheets that
  block scripts, `readyState`, `currentScript`, `DOMContentLoaded`,
  `load`, `pageshow`, script element events, skipped types, response
  types and the positions of errors in inline scripts are in the probe.
  `crates/web/tests/document_load.rs` has the unload (`pagehide`,
  `unload`), a parse that goes on after the document's scripts stopped,
  and the readiness without a parse.
  M9 feature 2 (`document.write`, `writeln`, `open`, `close`): the
  32 cases of `tools/probes/web-document-write.json` run in
  `script_processing.rs` too (`document_write_probe_cases`;
  `tests/script_processing/write_cases.rs`, generated from the probe's
  `--json` output of Chromium, three byte-identical runs; the cases that
  load a page from a file have no `resources`), with the departures in
  `SWB_VALUES` (a write or `open()` without an insertion point replaces
  the document in Chromium; swb ignores it). `crates/web/tests/
  document_write.rs` checks the order of nested and external written
  scripts, `currentScript` and `readyState`, the errors, the nesting
  limit, the waiting-text bound and a termination in a written script, each
  also in the GC stress mode; `crates/dom/src/parser/tests.rs` the
  insertion point of the parser.
- Feature 8a1 (`URL`, `URLSearchParams`, `location`, `history`,
  `popstate`, `hashchange`, `structuredClone`):
  `crates/web/tests/url.rs` and `structured_clone.rs` run every case of
  `tools/probes/web-url.json` (27 cases, 787 queries: the interface
  objects, parsing with and without a base on special, `file:`, opaque and
  other URLs, every attribute and setter on six kinds of URL,
  `searchParams` linked both ways, the constructors, methods and iteration
  of `URLSearchParams`) and `tools/probes/web-structured-clone.json` (11
  cases, 177 queries: every type, the errors and their messages, transfer,
  deep and wide graphs) with Chromium's values
  (`tests/url/cases.rs`, `tests/structured_clone/cases.rs`, made from
  `just probe --json` by comparing three runs; `tests/url.rs` lists the
  departures). `tools/probes/web-location-history.json` (37 cases) is
  checked with `just probe --with-swb`: the cases run in a page of their own
  (`"steps": [{"wait": 0}]`, so that the history of the tab does not carry
  over) from an HTTP server (`resources`), and report `history.length`
  relative to the length at `load`. A navigation to another document
  destroys the page that the probe evaluates in, so the cases `nav-*`,
  `set-*`, `replace-other-page`, `assign-other-page` and `reload-keeps-state`
  pass the length before the navigation to the next document in its query
  (`?L0=N`), mark the entry with `history.replaceState({m: 1}, '')` before
  the navigation, and let the next document report the length difference,
  `history.state`, the path, the query and the hash (`"steps": [{"wait":
  700}]` waits for the navigation). A case whose navigation runs during the
  load of the first document can fail in Chromium with "Execution context
  was destroyed" when the probe's wait for fonts races with it; the file
  keeps only cases that were stable, and the boundary of "completely loaded"
  (a `load` handler replaces, a task after `load` pushes) is in
  `script_location.rs`. The `same-url-*` cases log `popstate`/`hashchange`
  with the state and report length and state after a navigation to the URL
  of the document. Its departures are the invalid-URL text of messages, the
  own `valueOf`, `ancestorOrigins` and the symbol of `location`.
  `crates/engine/tests/script_location.rs`
  checks what needs a page: the fragment navigation (URL and length at
  once, `popstate` in the call, `hashchange` as a task, the scroll), the
  entries of `replace`, `assign`, `href`, `reload` and `go(0)` (requests
  counted), traversal between documents with the state of the entry, the
  order of a script's `back()` with the tasks of the page, the cap of 50
  entries after 100,000 `pushState` calls, a `hashchange` handler that
  changes the hash, a `javascript:` URL and the scroll restoration modes;
  `location.replace()` and `assign()` leave the new document no state, a
  navigation to the URL of the document keeps the state, the 64 pending
  traversals and the single reload, and the replace of a navigation before
  the `load` event finished.
  The hostile set has four cases (`push-state-and-hash-loops-js-on`,
  `hash-change-endless-js-on`, `structured-clone-large-js-on`,
  `history-traversal-loop-js-on`).
- Feature 8a2 (`navigator`, `performance`, `PerformanceObserver`, `crypto`,
  `atob`, `btoa`, `TextEncoder`, `TextDecoder`, `requestIdleCallback`,
  `document.hidden`): `crates/web/tests/navigator.rs`, `crypto_encoding.rs`
  and `performance.rs` and `crates/engine/tests/script_idle.rs` run every
  case of `tools/probes/web-navigator.json` (35 queries),
  `web-crypto-encoding.json` (127), `web-performance.json` (183) and
  `web-idle.json` (33) with Chromium's values (`tests/navigator/cases.rs`
  and the others, made from `just probe --json` by comparing three runs),
  in virtual time and with the GC stress mode; the departures are listed in
  the test files with their reasons. A query whose Chromium value depends on
  time or on the machine (random values, `performance.now()`, the number of
  cores) checks a shape. The `performance` file has the navigation entry's
  checks as comparisons (`domInteractive >= 0`) because the web tests'
  virtual clock stands still during the load; the engine runs the page
  with a clock that moves. `script_idle.rs` has what needs a page: the
  order of idle callbacks, timers and microtasks, the deadline that the
  next timer sets, the next period starting after the last ended, the
  `timeout` option, a callback with a timeout that ran before the timeout,
  a loop of idle callbacks (20 a second, and the page is idle for
  `waitForIdle`), `waitForIdle` waiting for a single callback, idle
  callbacks beside an animation frame loop, and `timeRemaining()` ending a
  loop in virtual time. Unit tests are in `base64.rs`, `crypto.rs`,
  `text_codec.rs`, `performance/`, `performance_observer.rs` and
  `crates/webidl` (static attributes, buffer types, frozen arrays). The
  hostile set has five cases (`idle-callback-loops-js-on`,
  `idle-callback-flood-js-on`, `performance-mark-loop-js-on`,
  `text-decoder-huge-js-on`, `random-values-over-limit-js-on`). The
  `lazy_interfaces/globals.txt` list was regenerated from a release build
  (`globals.py`-style: `Reflect.ownKeys(window)` with the attributes of each
  key, printed by `swb --headless --js --eval=...` on the test page).

They run every case with and without the GC stress mode and check that no
collection found a stale root. The expected values come from Chromium
where a real API shows the conversion (`tools/probes/web-bindings.json`,
`just probe tools/probes/web-bindings.json`: `setTimeout` with
`'12abc'`, `tabIndex` for `long`, `Blob.slice` for `[Clamp] long long`,
`getImageData` for `[EnforceRange]`, enumeration, dictionary, sequence,
record and union messages, the descriptors of `Node.prototype` and
`DOMException`) and for indexed and named properties and iterators
(`tools/probes/web-legacy.json`: `NodeList`, `document.forms`,
`dataset`, `localStorage`, `select.options`, a form, `Headers`, and the
immutable prototypes of `window`); the rest follows Web IDL. Where
Chromium departs from Web IDL (the comments of
`crates/web/tests/legacy/cases.rs` list the cases), the tests follow Web
IDL.

- Feature 9a (`MutationObserver`, `IntersectionObserver`, `ResizeObserver`):
  `crates/web/tests/mutation_observer.rs` runs every case of
  `tools/probes/web-mutation-observer.json` (145 queries: the interface, the
  options and their errors, the record lists of 40 DOM operations and of
  form controls, transient registered observers, delivery and its order
  against promises and timers, records from the parser) and
  `crates/engine/tests/script_observers.rs` those of
  `web-intersection-observer.json` (121) and `web-resize-observer.json` (76)
  with Chromium's values (`tests/mutation_observer/cases.rs`,
  `tests/observers_io/cases.rs`, `tests/observers_ro/cases.rs`, made from
  `just probe --json` by comparing three runs), in virtual time and (the web
  tests) with the GC stress mode; the departures are listed in the test
  files with their reasons. A probe query that scrolls or waits uses
  `window.scrollTo` and `setTimeout` in the page (virtual time makes the
  waits free); no query depends on the order of two observers or on the
  number of frames in a time (Chromium varies). The engine file also has
  tests of scrolling the viewport and a scroll container, of a change in a
  timer reaching observers without animation frames, of a page with
  observers going idle, of the resize loop bounded to one callback per frame,
  and of 20,000 targets. The web file has the lifetime of observers (an
  observed observer survives a collection and fires; a disconnected one is
  collected), a callback that mutates without end, a termination in the
  callback of one observer (the later observers keep their records), and
  100,000 removals under a subtree observer. Unit tests are in
  `mutation_registry.rs` (options, bounds, transient registrations,
  restoring the notify set, disconnect) and
  `intersection_observer.rs` (margins, edges, threshold index). The hostile
  set has six cases (`mutation-observer-endless-callback-js-on`,
  `mutation-records-flood-js-on`, `mutation-records-parse-js-on`,
  `mutation-transients-js-on`, `resize-observer-endless-callback-js-on`,
  `intersection-observer-100000-targets-js-on`); the flood, parse and
  transients cases log a marker from a timer after the flood
  (`flood ok`, `parse ok`, `transients ok`), which the case expects, so
  they fail when the scripts of the document were stopped. `lazy_interfaces/globals.txt`
  got seven names.

- Feature 9b (forms from scripts, first half): `crates/automation/tests/
  forms_script.rs` runs every case of `tools/probes/web-forms-script.json`
  (the dirty value, checkedness and option flags before and after a script
  or the user changed a control, `reset()`, type changes, controls that
  scripts insert, move, remove and re-insert, radio groups, form owners,
  the order of `form.elements`, `form.submit()`, `requestSubmit()` and
  `reset()` with submitters, invalid controls, a form outside the
  document, the events of typing, checkbox and radio clicks, a canceled
  click, keys on a select, `focus`/`blur`/`focusin`/`focusout`) and
  `web-forms-selection.json` (the selection members of `input` and
  `textarea`, `setRangeText` with all modes, offsets in UTF-16 units, the
  user's selection by keys and double click) with the input steps and
  Chromium's values (`crates/automation/tests/data/web-forms-script.json`,
  made from `just probe --json` of the files by comparing three runs;
  queries that start with `(async` wait for tasks and run too since
  feature 9b2: they show the `select` and `selectionchange` events).
  Feature 9b2 adds `tools/probes/web-forms-validation.json` (30 cases, 121
  queries: the validity states and the English `validationMessage` of each
  constraint and control type, `setCustomValidity()`, bad input typed with
  steps, the `invalid` events and the focus of `checkValidity()`,
  `reportValidity()` and `requestSubmit()`, `:valid`, `:invalid` and
  `:user-valid` of controls, forms and fieldsets, `labels`) and 15 cases
  of `web-forms-selection.json` (the events of the selection by script and
  by the user); the `type` step of `--steps` types one character at a time
  with the due tasks between, as Playwright does. A step list for
  `selectionchange` must wait between input steps (Chromium merges the
  events of fast steps). Unit tests: `forms/validity.rs` (states, texts,
  numbers in messages, patterns, bounds), `forms/values.rs` (dates as
  numbers and texts). Hostile cases: `set-custom-validity-over-budget-js-on`,
  `pattern-catastrophic-many-inputs`, `pattern-catastrophic-check-validity-js-on`,
  `check-validity-loop-js-on`, `validity-rebuild-loop-js-on`,
  `pattern-cache-loop-js-on`, `pattern-compile-many-inputs`.
  A probe query that must not navigate does not call `form.submit()`: the
  case `form-submit-method` does it as its last query. Unit tests: the
  rebuild of the form state (`forms/mod.rs`: per-option dirtiness, inserted
  options, type changes, moved radio buttons) and `TextEdit` selections in
  UTF-16 units (`edit.rs`). The hostile set has three cases
  (`selection-huge-value-js-on`, `set-range-text-growing-value-js-on`,
  `set-range-text-over-budget-js-on`).

### Console, compression streams, gamepads and the element fast path (M25 step 3a)

- `tools/probes/script-interfaces.json` (the cases `console-shape`, `console-calls`
  and `gamepads`; three equal runs of `swbtools probe --json --compact`) holds
  Chromium 148's values in `crates/web/tests/data/script-interfaces.json`;
  `crates/web/tests/script_interfaces.rs` runs every query in swb, with and
  without the GC stress mode, and lists the departures (`console.context`,
  `createTask` and `memory`; the interfaces `Gamepad`, `GamepadEvent` and the
  window's handlers). The probe tool cannot read Chromium's console text, so
  the text of the methods (labels, `count`, `timeEnd`, `assert`, groups) is
  tested against the Console Standard: `crates/js/tests/vm.rs` (`CONSOLE`) and
  `crates/js/tests/console_limits.rs` (the bounds: 1,000 labels, 1,000
  characters, 20 groups, large and cyclic values).
- `tools/probes/streams-compression.json` (the cases `compression-shape`,
  `compression-bytes`, `compression-chunk-types`, `decompression-errors`,
  `decompression-chunks`, `compression-pipes` and `compression-worker`)
  holds Chromium 148's values in
  `crates/engine/tests/data/streams-compression.json`;
  `crates/engine/tests/streams.rs` compares them (see ADR 0058, "Implementation
  notes (M25 step 3a)"). Record it with
  `uv run --project tools swbtools probe --json --compact tools/probes/streams-compression.json`
  three times; the file is deterministic apart from the departures that the
  probe already hides (the sizes of compressed data, the reasons of zlib).
  `crates/web/tests/streams.rs` runs the file in the GC stress mode and tests
  that a decompression waits for its reader and survives collections;
  `crates/web/src/streams/deflate.rs` has the unit tests of the codecs (also a
  64 MiB bomb that comes one chunk at a time).
- The element fast path (ADR 0026 section 16): `crates/js/tests/fast_paths.rs`
  (`element_writes`, `typed_array_elements`; the expected output is from
  Node.js) and `fast_paths_hostile.rs` (`element_write_loops_end_at_the_deadline`).
  `just jsbench` has the programs `array: a[i] = a[i] + 1`, `Float64Array: ...`,
  `Uint8Array: ...` and the two matrix products (`docs/performance.md`).
- Hostile cases (`tools/swbtools/hostile_cases/compression.py`, run by name with
  `just hostile NAME`): `streams-decompression-bomb-unread`,
  `streams-decompression-bomb-read`, `streams-compression-endless-input`,
  `streams-compression-unread-writes` and
  `streams-console-state-and-large-values`.

### Rule lookup, initial values, Exif orientation, conic gradients, static positions (M25 step 4)

- Probe files (record each with `uv run --project tools swbtools probe --json --compact FILE`
  three times; the runs are equal): `tools/probes/computed-initial.json`,
  `exif-orientation.json`, `css-conic-gradient.json`, `css-conic-gradient-style.json`,
  `img-radius-clip.json` and `static-position-align.json`; the answers are in
  `crates/engine/tests/data/` under the same names. The conic file is the fork's
  (swb-macos 6dba543a) measured again, without its two `border-image` cases.
- `uv run --project tools python tools/make_exif_cases.py` writes the 29 test images of
  `crates/paint/tests/data/exif/` and `tools/probes/exif-orientation.json`. The Exif
  segments are written by hand, so that each file shows one thing: the byte order, the type
  of the value, the place of the entry, a segment after another APP1 segment, cut data.
  Chromium 148 turns JPEG and PNG (also APNG), not WebP.
- `tools/swbtools/hostile_cases/rules_exif_conic.py`: `rules-one-class-20000`,
  `exif-hostile-images` (18 files: an IFD of 65,535 entries over the end of the segment,
  offsets past the end and to the start, a value count of 2^32 - 1, 500 Exif segments, an
  `eXIf` chunk of 1 MiB) and `conic-gradients-10000-stops`.
- A measure of the rule lookup: `a_class_on_every_element_and_rule_gives_the_right_styles` prints the time
  (`--nocapture`): 7 ms with the bucket by the rarest class and 1.27 s without it
  (`SMALL_BUCKET` set to 1,000,000).

- `tools/swbtools/hostile_cases/raster_threads.py` (M25 step 5): `many-large-layers-on-threads`
  (60 layers of 1,280 x 700 px at scale 2), `huge-image-pixel-for-pixel` (8,000 x 6,000 px,
  1:1, scaled and tiled) and `paused-video-shown-and-hidden-in-a-loop` (`media=True`).
- Time of the raster threads: `taskset -c 0 CARGO_TEST_BINARY time_of_a_scaled_canvas --ignored
  --nocapture` against the same without `taskset` (the number of threads follows the cores that
  the process may use), and `cargo test --release -p swb-paint --lib
  parallel::tests::time_of_bands -- --ignored --nocapture`.

### Set values, obsolete members and ARIA (M26 step 1)

- Probe files (record each with `uv run --project tools swbtools probe --json --compact FILE`
  three times; the runs are equal): `tools/probes/computed-set-keywords.json` and
  `obsolete-members.json`; the answers are in `crates/engine/tests/data/` under the same
  names. Both case files are made by a script from the keyword lists that Chromium 148 gives
  for a vocabulary of about 400 words (`setProperty()` and `CSS.supports()` of each property
  with each word); the case files are kept, the script is not. The unit test of the table
  (`the_tables_are_sorted_and_consistent`) checks that each row of `set_keywords.rs` is a
  row of the initial-value table.
- `tools/swbtools/hostile_cases/set_keywords.py`: `set-keywords-6000-rules` (6,000 rules with
  ten properties each, `all: unset`, `!important`, layers and `revert-layer`, on 6,000
  elements: 0.6 s, 133 MiB) and `set-keywords-deep-chain` (3,000 nested elements).

### XML documents (M26 step 2)

- Probe files (record each with `uv run --project tools swbtools probe --json --compact FILE`
  three times; the runs are equal): `tools/probes/dom-xml-parser.json` (from the fork; its
  160 rows are equal in Chrome 159 and Chromium 148), `dom-xml.json` (made from the fork's
  page `dom_members/xml.html`, whose hand-written `xml.txt` of Chrome 159 is not kept; the
  38 rows are equal in Chromium 148), `dom-xml-documents.json`, `web-xhr-xml.json` and
  `web-xhr-send-document.json` (the log of the probe server shows the body and the
  `Content-Type` of the requests). `web-xml.json` (M12) has its tests now. The answers are
  in `crates/engine/tests/data/` under the same names (`web-xhr-send-document.json` has none:
  its values are in `xhr_documents.rs`).
- The rows that depend on the page's origin or on features of later steps are left out of
  the probe rows (`domain`, `scrollingElement`, `designMode`, `dir`, `lastModified`).
- `tools/swbtools/hostile_cases/xml_documents.py`: `dom-parser-xml-huge-js-on`,
  `dom-parser-xml-node-limit-js-on`, `dom-parser-xml-bounds-js-on`,
  `dom-parser-xml-entity-bombs-js-on`, `dom-parser-xml-error-at-the-end-js-on`,
  `xml-serializer-deep-tree-js-on` (200,000 levels), `xml-serializer-namespaces-js-on`,
  `xml-inner-html-setter-js-on` and `xml-cdata-sections-js-on`.

### XPath (M26 step 3)

- Probe file: `tools/probes/dom-xpath.json` (record it with `uv run --project tools swbtools
  probe --json --compact tools/probes/dom-xpath.json` three times; the runs are equal; the
  answers are `crates/engine/tests/data/dom-xpath.json`). The case `limits` has only rows that
  Chromium answers: it crashes the page above 50,000 nested parentheses and 100,000 operators in
  a chain, so no row asks for more. A row that Chromium cannot answer without a crash is not a
  row: `li[$a]` ends the page too.
- The rows that differ in swb are the `DEPARTURES` of `dom_xpath.rs` with their reasons: the
  null string of `namespace-uri()`, lone surrogates, an `Attr` without an owner, the iterators
  that Chromium invalidates for a clone or the value of a control, and the limits.
- `tools/swbtools/hostile_cases/xpath.py`: `xpath-deep-nesting-js-on`,
  `xpath-long-expressions-js-on`, `xpath-big-page-many-evaluations-js-on`,
  `xpath-quadratic-union-js-on`, `xpath-string-of-huge-document-js-on`,
  `xpath-resolver-evaluates-again-js-on` and `xpath-iterator-over-changing-dom-js-on`; each
  expects its `m26 xpath` line in the log.

### The fonts of scripts (M26 step 4)

- Probe file: `tools/probes/font-faces.json` (13 cases; record it with `uv run --project tools
  swbtools probe --json --compact tools/probes/font-faces.json` three times; the runs are equal;
  the answers are `crates/engine/tests/data/font-faces.json`). The page of a case runs a
  scenario at load into the list `L` (one line per row), and the one `js` query waits for
  `done` and reads `L`. The font is `fixtures/fonts/DejaVuSans.ttf`, served as `dv.ttf` by the
  case server (`"http": true`); a buffer is `fetch('dv.ttf')`. The cases: `constructor-errors`,
  `descriptors` (every descriptor with its values, read back as the constructor and the setter
  give them), `sources`, `load-url`, `load-buffer`, `events` (the order of events and promise
  resolutions), `set-members` (`setlike`, rule faces in the set, iteration while the set
  changes), `set-check-load`, `text-uses-face` (widths of text and ink of a canvas with the
  faces), `frames-and-base` and `hostile-small`, then `rule-composite` (review fix: two faces of rules that
  differ in a missing and an initial `font-weight` or `font-style` are one composite font; a
  weight of 700 is not) and `descriptor-rows` (the rows of the unit tests of
  `crates/style/src/font_face/script.rs`, as writes of attributes). The scenarios wait with `setTimeout`, and swb
  loads in virtual time: a row that shows a state between two ticks of the real network (a face
  that is still `loading` 1 ms after `load()`) is not in the file.
- `crates/engine/tests/font_faces.rs` runs the cases; its `departures()` lists each difference
  with its reason (ADR 0051 section 13). Unit tests: `crates/style/src/font_face/script.rs`
  (the descriptors that a script gives), `crates/text/tests/web_fonts.rs`
  `script_faces_match_while_they_are_attached` and
  `rule_faces_with_a_missing_and_an_initial_descriptor_are_one_composite_font`, `crates/webidl/src/lib.rs`
  `output_of_a_setlike`. `canvas_text.rs` `the_set_is_a_set_of_faces_without_length_and_item`
  replaced the test of M18 that had `length` and `fonts[0]`.
- `tools/swbtools/hostile_cases/font_faces.py`: `font-faces-10000-faces-js-on`,
  `font-faces-300-mib-in-pieces-js-on` (12 faces of 30 MB: 8 load, 4 fail at the limit of 256
  MiB), `font-faces-buffers-that-are-no-font-js-on`, `font-faces-load-in-a-loop-js-on`,
  `font-faces-churn-while-text-lays-out-js-on` and
  `font-faces-many-pending-loads-on-a-stalled-server-js-on` (review fix: 1,000 faces of 4
  families on a server that never answers, 4,000 `load()` calls after the load event, with the
  limit of waiting faces); each expects its `m26 fonts` line in the log. A
  page of a file cannot `fetch`: the cases that need the font decode it from base64.

## Python tools: development

- Package: `tools/swbtools/`. Tests: `tools/tests/`. Run `just tools-check`
  before a commit that changes `tools/`.
- `tools/github_swb_records.py` is not part of the package: it makes the
  Chromium data of one test (`crates/automation/tests/github_swb.rs`) and
  runs `swbtools replay` as a command, as a user of the package would.
  The ruff checks of `just tools-check` cover it; it has no tests.
- The tests do not use the network. Tests that start Chromium
  (`tools/tests/test_chromium.py`) use local files, a fixture, or an HTTP
  server on 127.0.0.1. They are skipped if Chromium cannot start.
- Dependencies (licenses): playwright (Apache-2.0), pillow (MIT-CMU),
  numpy (BSD-3-Clause), websockets (BSD-3-Clause), fonttools (MIT).
  Development: pytest
  (MIT), ruff (MIT).

## Review worktree

Reviews and verifications build in a persistent git worktree next to the
main repository, `../swb-review` (or `$SWB_REVIEW_TREE`). It has its own
`target/` directory, so builds there are incremental and never share
output with another tree. `tools/review-tree.sh` (`just review-tree`)
prepares it:

| Command                          | What it does |
|----------------------------------|--------------|
| `just review-tree path`          | Prints the path of the worktree. |
| `just review-tree reset [COMMIT]`| Checks out COMMIT (default: `HEAD` of the main repository) and removes local changes and untracked files. Ignored files (`target/`, `out/`, `tools/.venv`) stay. |
| `just review-tree apply PATCH`   | Resets to `HEAD`, then applies the patch (`git apply --index`). |
| `just review-tree staged`        | Resets to `HEAD`, then applies the staged diff of the main repository. |

The script creates the worktree when it does not exist and marks it with
a file `swb-review-tree` in its git directory
(`git -C ../swb-review rev-parse --absolute-git-dir`). It changes only a
marked worktree, so a wrong `$SWB_REVIEW_TREE` cannot discard the work in
another tree. In the worktree, run commands with `env -u CARGO_TARGET_DIR`
so that cargo uses the worktree's own `target/`. Reset the worktree when
the review is done.

Build output and the Python environment contain absolute paths. After you
move or rename the worktree (`git worktree move`), delete its `target/`
and `tools/.venv`.
Sub-agents that implement a feature work in their own worktrees
(`.claude/worktrees/`), each with its own target directory.

### Editable content (M27 step 4)

- `tools/probes/editing-typing.json` (664 cases), `editing-hosts.json` (45), `editing-events.json`
  (18), `editing-focus.json` (10) and `editing-design.json` (5: `:read-write`, `:read-only`, `isContentEditable` and the style of 10 elements through `designMode` on, off, in other case and with an invalid value; Chromium 148 makes every element editable in design mode, also under `contenteditable=false`; values in `crates/engine/tests/editing/design.json`, run by `design_mode_states`): `contenteditable` hosts with a caret or a selection marked
  in the markup (`put()`), keys and the core commands of `execCommand`, then the markup with the
  selection (`show()`) or the log of the events (`logev()`). They run on `crates/engine/tests/
  editing/page.html` (`html_file`), which has the helpers. The cases come from the fork's
  measurements in Chrome 159 on macOS; the values are Chromium 148 on Linux (three equal runs;
  4 of the 664 typing cases differ from Chrome 159). Alt for words and Meta for undo became
  Control; four cases of Meta+Backspace (delete to the start of the line on macOS) are left out.
- `crates/engine/tests/editing.rs` runs them (`editing/cases.json`, `hosts.json`, `events.json`
  hold the Chromium 148 values, `departures.json` the markup of swb where it differs on purpose,
  with the reason), and tests of the focus, `designMode`, undo and redo, listeners that cancel or
  take over, hostile listeners, odd documents, the painted caret, the caret that scrolls into
  view, the time of keys in large documents and of commands on large selections.
  `deletions_keep_the_other_content` deletes in random content (`SWB_EDIT_SEEDS` sets the
  number, 1500 by default) and checks that all that is not selected stays, with undo and redo.
- `tools/swbtools/hostile_cases/editing.py`: `editing-typing-in-100000-elements-js-on`,
  `editing-enter-and-backspace-in-a-deep-tree-js-on`,
  `editing-listeners-that-change-the-document-js-on`,
  `editing-design-mode-toggled-while-typing-js-on`, `editing-history-limits-js-on`.

### Editable content: the commands (M27 step 5)

- `tools/probes/editing-commands.json` (644 cases: 204 of the fork's cases with the formatting,
  block, link and insert commands, 440 more: `styleWithCSS`, the names of `formatBlock`,
  `justifyNone`, URLs of links and images, 100 `insertHTML` cases, Ctrl+B, Ctrl+I and
  Ctrl+U with typing, `selectAll`, `unselect`), `editing-queries.json` (129 cases: 98 query
  rows, a table of 69 command names in 16 states (`matrix-*`), `fires-*`: the result, markup
  and `input` events of 35 commands in 9 states, the commands in text controls, the input
  types, the settings, odd arguments), `editing-format-events.json` (29: the events of
  Ctrl+B, Ctrl+I, Ctrl+U and of commands, in hosts and in `plaintext-only`) and
  `editing-html.json` (37: `insertHTML` of scripts, handlers, frames and head elements, with
  the result after 300 ms; the last 10 in a `textarea` and an `input`). Chromium 148, three equal runs for each file. 204 of the first 204
  cases have the same value as the fork's Chrome 159.
- `crates/engine/tests/editing.rs` runs them: `measured_cases` (with `editing/commands.json`;
  it opens a new page for the cases with undo and resets `styleWithCSS`), `query_commands`
  (`queries.json`, `query_departures.json`; the commands that Chromium has and no standard
  names are in the test; `findString`, `pasteAndMatchStyle`, `print` and `transpose` are not supported), `the_order_of_events` (with
  `format_events.json`), `insert_html_with_scripts` (`html.json`, `html_departures.json`) and
  `commands_on_large_selections` (every command on 20,000 parts of 5 kinds, and the queries)
  and `commands_give_back_their_fragments` (the arena grows by the inserted nodes of a call and
  no more). The three departure tables fail on a row that equals Chromium's value and on a row
  that no case uses; each row has a reason that says what Chromium and swb do.
- `tools/swbtools/hostile_cases/editing_commands.py`: `editing-every-command-on-20000-elements-js-on`,
  `editing-insert-html-of-10-mb-and-50000-nested-js-on`, `editing-indent-10000-times-js-on`,
  `editing-format-block-in-a-deep-tree-js-on`, `editing-command-from-an-input-listener-js-on`,
  `editing-query-command-state-in-a-loop-js-on`, `editing-rule-and-image-100000-times-js-on`,
  `editing-endless-indent-loop-in-a-deep-tree-js-on`.

### Editing: motion, the clipboard and compositions (M27 step 6)

- `tools/probes/editing-motion.json` (137 cases: the 40 rows of the fork's `motion.json` in
  an editing host and in other content, 15 steps of extending and collapsing, a move from a
  range with each granularity, the arguments of `Selection.modify`, the events of `modify`,
  the caret keys of Linux, presses with one, two and three clicks and a drag),
  `editing-clipboard.json` (118: `Control+c`, `Control+x` and `Control+v` and the others in hosts,
  plain text, text controls and other content, the data of the events, the listeners that
  take over, the commands and their queries, the objects, 14 markups of a paste) and
  `editing-compose.json` (46: the steps of an input method through the new step `ime`, with
  the events, in hosts, in plain text, with bold, selections, and where the composition ends,
  and in text controls). Chromium 148, three equal runs each. A paste in the cases comes
  from a `copy` listener that sets the data (a click is the action of the user that
  `execCommand("copy")` needs); the same steps run in swb.
- The step `ime` of the probe tool (`set:TEXT`, `commit:TEXT`, `cancel`: Chromium's
  `Input.imeSetComposition` and `Input.insertText`; swb's `input.ime` and `Page::compose`) and
  the step `tripleclick`. In swb's `--steps` only, `ime` has the option `repeat` (the hostile
  cases; `{n}` in its text is the number of the repetition). The automation API has `clipboard.get` and `clipboard.set` for the page's clipboard
  (in memory in headless runs).
- `crates/automation/tests/editing_input.rs` runs the three files and compares the queries with
  `tests/data/editing-motion.json`, `editing-clipboard.json` and `editing-compose.json`;
  `tests/data/editing-input-departures.json` has the rows that differ (case, query, swb's value,
  reason; a row that no longer differs fails the test). `SWB_EDITING_INPUT_DEPARTURES=FILE` writes
  the current differences as rows.
- `crates/engine/tests/editing_input.rs`: `hostile_pastes` (46 fragments: nothing of them runs,
  loads a document or lies over the page, and the text stays), `the_clipboard_without_scripts`,
  `a_text_field_shows_a_composition` (the underline in pixels and the caret area),
  `a_composition_ends_with_its_text` and `the_caret_area_follows_the_scroll_offset`.
- `tools/swbtools/hostile_cases/editing_clipboard.py`: `editing-modify-100000-times-in-100000-elements-js-on`,
  `editing-paste-10-mb-of-markup-js-on`, `editing-paste-50000-nested-elements-js-on`,
  `editing-copy-listeners-set-100-mb-js-on`, `editing-composition-with-100000-updates-js-on`,
  `editing-modify-20000-times-in-one-paragraph-of-1-mb-js-on` (ends on the time limit of the task)
  and `editing-data-transfer-100000-types-js-on`. The step option `repeat` belongs to `ime`
  (another step refuses it: `repeat_belongs_to_ime` in `editing_input.rs`).
