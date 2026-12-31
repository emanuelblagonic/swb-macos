# Architecture decision records

The decisions of swb and their reasons. ADR 0001 gives the rules. The
Status column shows what the status line of each file says. Many ADRs
also have dated "Update" or "Amendment" sections in their body; read the
whole file before you rely on a section.

| ADR | Title | Date | Status |
|-----|-------|------|--------|
| 0001 | [Record architecture decisions](0001-record-architecture-decisions.md) | 2026-10-02 | accepted |
| 0002 | [Use Rust](0002-language-rust.md) | 2026-10-02 | accepted |
| 0003 | [Dependency policy](0003-dependency-policy.md) | 2026-10-02 | accepted |
| 0004 | [Engine structure and core libraries](0004-engine-structure.md) | 2026-10-02 | accepted |
| 0005 | [Testing strategy](0005-testing-strategy.md) | 2026-10-02 | accepted |
| 0006 | [Text stack and font matching](0006-text-stack.md) | 2026-10-02 | accepted |
| 0007 | [Style system](0007-style-system.md) | 2026-10-02 | accepted |
| 0008 | [Automation protocol](0008-automation-protocol.md) | 2026-10-02 | accepted |
| 0009 | [Interaction: element states, focus and text selection](0009-interaction.md) | 2026-10-02 | accepted |
| 0010 | [Table layout](0010-table-layout.md) | 2026-10-03 | accepted |
| 0011 | [SVG images](0011-svg-images.md) | 2026-10-03 | accepted |
| 0012 | [Cookies](0012-cookies.md) | 2026-10-02 | accepted |
| 0013 | [HTML forms](0013-forms.md) | 2026-10-03 | accepted |
| 0014 | [License exception for the Public Suffix List (MPL-2.0)](0014-public-suffix-list-license-exception.md) | 2026-10-03 | accepted |
| 0015 | [Floats, clearance and block formatting contexts](0015-floats.md) | 2026-10-04 | accepted |
| 0016 | [Absolute, fixed and sticky positioning and 2D transforms](0016-positioning-and-transforms.md) | 2026-10-04 | accepted |
| 0017 | [Grid layout](0017-grid-layout.md) | 2026-10-04 | accepted |
| 0018 | [CSS masks](0018-css-masks.md) | 2026-10-04 | accepted |
| 0019 | [Scroll containers](0019-scroll-containers.md) | 2026-10-04 | accepted |
| 0020 | [Media elements](0020-media-elements.md) | 2026-10-07 | accepted |
| 0021 | [Code derived from Chromium, Skia and Servo](0021-code-derived-from-other-projects.md) | 2026-10-07 | accepted |
| 0022 | [Web fonts (`@font-face`)](0022-web-fonts.md) | 2026-10-08 | accepted |
| 0023 | [Inline SVG](0023-inline-svg.md) | 2026-10-08 | accepted |
| 0024 | [Rounded overflow clips and image reduction](0024-rounded-clips-and-image-reduction.md) | 2026-10-09 | accepted |
| 0025 | [JavaScript: approach, sources and the on/off setting](0025-javascript-approach.md) | 2026-10-09 | accepted |
| 0026 | [JavaScript engine: architecture of the language core](0026-javascript-engine-architecture.md) | 2026-10-09 | accepted |
| 0027 | [`Date` and time zones](0027-date-and-time-zones.md) | 2026-10-18 | accepted |
| 0028 | [JavaScript in the browser: Web API bindings and engine integration](0028-javascript-in-the-browser.md) | 2026-10-22 | accepted, amended |
| 0029 | [Global memory allocator](0029-global-memory-allocator.md) | 2026-10-30 | accepted |
| 0030 | [User-agent string](0030-user-agent-string.md) | 2026-10-31 | accepted |
| 0031 | [Frames](0031-frames.md) | 2026-11-01 | accepted |
| 0032 | [Lazy loading of images](0032-lazy-loading.md) | 2026-11-01 | accepted |
| 0033 | [backdrop-filter](0033-backdrop-filter.md) | 2026-11-04 | accepted |
| 0034 | [JavaScript modules](0034-javascript-modules.md) | 2026-11-07 | accepted |
| 0035 | [Custom elements](0035-custom-elements.md) | 2026-11-08 | accepted |
| 0036 | [Shadow DOM](0036-shadow-dom.md) | 2026-11-09 | accepted |
| 0037 | [Popover, dialog and the top layer](0037-top-layer.md) | 2026-11-13 | accepted, amended |
| 0038 | [Container queries](0038-container-queries.md) | 2026-11-14 | accepted |
| 0039 | [Live ranges and the selection](0039-range-and-selection.md) | 2026-11-14 | accepted |
| 0040 | [Frames in the GUI](0040-frames-in-the-gui.md) | 2026-11-15 | accepted |
| 0041 | [Style invalidation for element states](0041-style-invalidation.md) | 2026-11-15 | accepted |
| 0042 | [Style invalidation for DOM changes](0042-style-invalidation-for-dom-changes.md) | 2026-11-17 | accepted, amended |
| 0043 | [Blend modes, rounded boxes and resize handles](0043-blend-modes-and-rounded-boxes.md) | 2026-11-19 | accepted |
| 0044 | [CSS animations and transitions](0044-css-animations-and-transitions.md) | 2026-11-20 | accepted, amended |
| 0045 | [Shadows, text wrapping styles, individual transforms and corner shapes](0045-shadows-text-wrap-and-individual-transforms.md) | 2026-11-20 | accepted |
| 0046 | [Wide colors, font variants, gradient tiles and small properties](0046-wide-colors-font-variants-and-small-properties.md) | 2026-11-21 | accepted |
| 0047 | [Media playback](0047-media-playback.md) | 2026-11-24 | accepted |
| 0048 | [Media Source Extensions](0048-media-source-extensions.md) | 2026-11-30 | accepted |
| 0049 | [SMIL animation of inline SVG](0049-smil-animation.md) | 2026-12-04 | accepted |
| 0050 | [SVG text and stroke dashes in inline SVG](0050-svg-text-and-stroke-dashes.md) | 2026-12-04 | accepted |
| 0051 | [Canvas 2D](0051-canvas-2d.md) | 2026-12-08 | accepted |
| 0052 | [Canvas 2D strokes](0052-canvas-2d-strokes.md) | 2026-12-08 | accepted |
| 0053 | [The `ch` and `ex` units from the font](0053-font-relative-units-from-the-font.md) | 2026-12-09 | accepted |
| 0054 | [Function bodies compile at their first call](0054-lazy-function-compilation.md) | 2026-12-10 | accepted (amends an earlier ADR) |
| 0055 | [AVIF images](0055-avif-images.md) | 2026-12-10 | accepted |
| 0056 | [Animated images](0056-animated-images.md) | 2026-12-10 | accepted |
| 0057 | [Dedicated workers](0057-dedicated-workers.md) | 2026-12-16 | accepted |
| 0058 | [Streams and bodies](0058-streams-and-bodies.md) | 2026-12-16 | accepted |
| 0059 | [Web Crypto and secure contexts](0059-web-crypto.md) | 2026-12-18 | accepted |
| 0060 | [WebGL2 architecture](0060-webgl2-architecture.md) | 2026-12-21 | accepted, amended |
| 0061 | [The GLSL ES 3.00 shader checker](0061-glsl-shader-checker.md) | 2026-12-21 | accepted, amended |
| 0062 | [Pointer lock and modifier keys](0062-pointer-lock-and-modifier-keys.md) | 2026-12-22 | accepted, amended |
| 0063 | [Page zoom](0063-page-zoom.md) | 2026-12-24 | accepted |
| 0064 | [The referrer, Fetch Metadata and the refresh of pages](0064-referrer-and-fetch-metadata.md) | 2026-12-26 | accepted |
| 0065 | [Synchronous XHR in a window, Blob URLs of subresources, blob images](0065-sync-xhr-blob-urls-blob-images.md) | 2026-12-26 | accepted |
| 0066 | [Resource Timing, the `stack` of a `DOMException`, observers of other documents](0066-resource-timing-and-exception-stacks.md) | 2026-12-26 | accepted |
| 0067 | [Rule lookup by the rarest class, initial values, Exif orientation, conic gradients, static positions](0067-rule-lookup-exif-conic-gradients-initial-values.md) | 2026-12-26 | accepted |
| 0068 | [The raster on threads](0068-the-raster-on-threads.md) | 2026-12-27 | accepted |
| 0069 | [XML documents, `CDATASection`, `XMLSerializer` and an XML parser](0069-xml-documents-serializer-and-parser.md) | 2026-12-27 | accepted |
| 0070 | [XPath 1.0 (`document.evaluate()`)](0070-xpath-1-0.md) | 2026-12-27 | accepted |
| 0071 | [The rest of the 2D canvas](0071-the-rest-of-the-2d-canvas.md) | 2026-12-27 | accepted |
| 0072 | [`WebSocket`, `EventSource` and `BroadcastChannel`](0072-websocket-event-source-broadcast-channel.md) | 2026-12-28 | accepted (M27 steps 2 and 3: `WebSocket`, `EventSource`, `BroadcastChannel`) |
| 0073 | [Editable content](0073-editable-content.md) | 2026-12-28 | accepted (M27 step 4: the core) |
| 0074 | [CSS nesting](0074-css-nesting.md) | 2026-12-29 | accepted (M28 step 1) |
| 0075 | [A scroll moves the pixels of the last frame](0075-scroll-moves-pixels.md) | 2026-12-29 | accepted (M28 step 2) |
| 0076 | [The Web Animations API](0076-web-animations-api.md) | 2026-12-29 | accepted (M28 steps 3a and 3b: the model, `Element.animate()`, the rest of the interface, the late phase of the collector) |
| 0077 | [The second set of CSS properties](0077-css-properties-second-set.md) | 2026-12-29 | accepted (M28 step 4: `aspect-ratio` on controls, flex and grid containers; step 5: the rare records and the small properties) |
| 0078 | [Faster checks: low priority, jobs without `sleep`, tests in parallel](0078-faster-checks.md) | 2026-12-30 | accepted |
| 0079 | [Multi-column layout](0079-multi-column-layout.md) | 2026-12-31 | accepted (M29 steps 1 to 3: the properties, the layout, the limits, paint and the readers, accuracy) |
