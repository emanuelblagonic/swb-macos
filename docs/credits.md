# Credits and sources of inspiration

This file lists every source that influenced the design or code of swb:
specifications, articles, books, and other projects whose code was read for
ideas. Some parts of swb's code are derived from Chromium, Skia and Servo
code; the entries below say which, and
[THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) lists them with their
licenses. No other code was copied from these projects.

Format: source, license (for code), what it influenced.

## Specifications

- Sources of the macOS port, read as documentation; no text or code is copied unless
  `THIRD_PARTY_NOTICES.md` says so:
  - Apple's documentation of Core Text, Core Audio, Core Foundation, AppKit and IOSurface —
    https://developer.apple.com/documentation/ — `text/src/source/coretext.rs`,
    `media-ffi/csrc/coreaudio.c`, `crates/macos` (ADR 0006, 0047, 0162).
  - RFC 9111, HTTP Caching — the cache in `net` (ADR 0172).
  - RFC 6455 and the WebSockets Standard, https://websockets.spec.whatwg.org/ — ADR 0165.
  - Indexed Database API 3.0, https://w3c.github.io/IndexedDB/ — `crates/idb` (ADR 0169).
  - XML Path Language (XPath) 1.0, https://www.w3.org/TR/xpath-10/ — ADR 0173.
  - Extensible Markup Language (XML) 1.0 (Fifth Edition), https://www.w3.org/TR/xml/, and
    Namespaces in XML 1.0, https://www.w3.org/TR/xml-names/ — the XML parser of `DOMParser`
    (`crates/dom/src/xml/parse.rs`, ADR 0182).
  - Subresource Integrity, https://w3c.github.io/webappsec-subresource-integrity/ — ADR 0176.
  - Referrer Policy, https://w3c.github.io/webappsec-referrer-policy/, and Fetch Metadata Request
    Headers, https://w3c.github.io/webappsec-fetch-metadata/ — `net/src/referrer.rs`,
    `net/src/fetch_metadata.rs`.
  - Compression Standard, https://compression.spec.whatwg.org/, and Console Standard,
    https://console.spec.whatwg.org/ — `swb-web`.
  - CSS Nesting, CSS Scroll Snap, CSS Multi-column Layout, CSS Fragmentation, CSS Transforms 2,
    CSS Images 4 (conic gradients), CSS Masking (drafts at https://drafts.csswg.org/ and
    https://drafts.fxtf.org/) — `css`, `style`, `layout`, `paint` (ADR 0079, 0175).
  - The unofficial draft `execCommand`, https://w3c.github.io/editing/docs/execCommand/ — ADR 0168.
- WHATWG HTML Living Standard — https://html.spec.whatwg.org/ — the IDL
  of `Window`, the members of `Document` and `HTMLDocument`,
  `HTMLElement`, the interfaces of the HTML elements (from
  `HTMLHtmlElement` to `HTMLUnknownElement`, with `HTMLFormControlsCollection`,
  `RadioNodeList`, `HTMLOptionsCollection` and the mixin
  `HTMLHyperlinkElementUtils`), `ErrorEvent`, `PromiseRejectionEvent`,
  `PageTransitionEvent`, `SubmitEvent` and the other HTML events, and the
  event handler mixins, copied into `crates/web/idl/html.idl`
  (BSD-3-Clause for IDL in source code, WHATWG IPR policy 7.1.1); the
  title, body and named-access algorithms, the script type test, the
  reflection rules of content attributes, the form control, select and
  table algorithms, the event handler, focusing, activation and form
  submission algorithms, and the navigation to a `javascript:` URL, of
  `swb-web` and `swb-engine`. The IDL of `CanvasRenderingContext2D` and
  `ImageData` in `crates/web/idl/canvas.idl` (BSD-3-Clause, as above), and
  the 2D context's algorithms (the state, the transform, `fillRect`,
  `clearRect`, `drawImage` with its source and destination rectangles and
  the origin-clean flag, the pixel transfers, the path members with their
  `arc` and `arcTo` algorithms, `clip`, `isPointInPath`, the gradients and the
  rule of the two-circle radial gradient) of `swb-canvas` and `swb-web`
  (ADR 0051).
- WHATWG Web IDL Standard — https://webidl.spec.whatwg.org/ — the
  conversions of `swb-web` (§3.2), overload resolution (§3.6), the
  interface objects and members (§3.7), exceptions and `DOMException`
  (§3.14, §4.3), the grammar of `swb-webidl`. Its `DOMException` IDL is
  copied into `crates/web/idl/webidl.idl` (BSD-3-Clause for IDL in source
  code, WHATWG IPR policy 7.1.1; see THIRD_PARTY_NOTICES.md).
- WHATWG DOM Standard — https://dom.spec.whatwg.org/ — the IDL of
  `Event`, `CustomEvent`, `EventTarget`, `window.event`, `Node`,
  `Document` (with `createEvent`), `DocumentType`,
  `DocumentFragment`, `NodeList`, `Element`, `CharacterData`, `Text`,
  `ProcessingInstruction`, `Comment` and the mixins `ParentNode` and
  `NonDocumentTypeChildNode`, `NodeIterator` and `NodeFilter`, copied
  into `crates/web/idl/dom.idl` (BSD-3-Clause, as above); the event
  listener, dispatch and `composedPath` algorithms of `swb-web`
  (`events/`); the traversal and the pre-removing steps of `NodeIterator`
  (§6, M9 feature 15; `swb_dom::iterator`, `node_iterator.rs`) and Web
  IDL's "call a user object's operation" for the filter.
- W3C Compositing and Blending Level 1 — https://www.w3.org/TR/compositing-1/
  — the Porter-Duff operators and the blend modes (`Lum`, `Sat`,
  `SetLum`, `SetSat`, `ClipColor`, soft-light) in premultiplied form in
  `crates/canvas/src/composite.rs` (ADR 0051).
- W3C CSS Multi-column Layout Module Level 1 and CSS Fragmentation Module
  Level 3 — https://www.w3.org/TR/css-multicol-1/,
  https://www.w3.org/TR/css-break-3/ — the number and width of columns
  (§3.4), balancing, spanners, the places and the rules of breaks
  (`crates/layout/src/columns/`, ADR 0079; the code comes from swb-macos,
  see "Projects").
- W3C High Resolution Time — https://w3c.github.io/hr-time/ — the
  typedef `DOMHighResTimeStamp` in `crates/web/idl/hr-time.idl` (W3C
  Software and Document License 2023; see THIRD_PARTY_NOTICES.md).
- W3C UI Events — https://www.w3.org/TR/uievents/ — the IDL blocks of
  the event interfaces in `crates/web/idl/ui-events.idl` (W3C Software
  and Document License 2023; see THIRD_PARTY_NOTICES.md); the order of
  the focus, mouse, wheel and keyboard events in `swb-engine`
  (`page/events.rs`, `page/input.rs`).
- W3C UI Events KeyboardEvent code values and Input Events Level 2 —
  https://www.w3.org/TR/uievents-code/, https://www.w3.org/TR/input-events-2/
  — the `code` names of the US layout (`engine/src/input.rs`) and the
  `inputType` values of `beforeinput` and `input`.
- W3C Pointer Events Level 4, CSSOM View Module and Pointer Lock 2.0 —
  https://www.w3.org/TR/pointerevents/,
  https://www.w3.org/TR/cssom-view-1/, https://www.w3.org/TR/pointerlock-2/
  — the IDL blocks of `PointerEvent`, `MouseEvent` and `WheelEvent` in
  `crates/web/idl/pointer-events.idl` (W3C Software and Document License
  2023; see THIRD_PARTY_NOTICES.md); the conversion between tilt and
  altitude/azimuth angles of `PointerEvent` (Pointer Events Level 4,
  example 1); the order of the pointer events and their compatibility
  mouse events in `swb-engine` (`page/events.rs`).
- W3C CSS Transitions Level 1 and Device Orientation and Motion —
  https://www.w3.org/TR/css-transitions-1/,
  https://www.w3.org/TR/orientation-event/ — the IDL blocks of
  `TransitionEvent`, `DeviceMotionEvent` and `DeviceOrientationEvent` in
  `crates/web/idl/transition-device-events.idl` (W3C Software and
  Document License 2023; see THIRD_PARTY_NOTICES.md).
- W3C Web Animations Level 1 and CSS Animations Level 2 —
  https://drafts.csswg.org/web-animations-1/,
  https://drafts.csswg.org/css-animations-2/ — the IDL blocks of
  `Animation`, `AnimationEffect`, `KeyframeEffect`, `CSSAnimation` and
  `Document.getAnimations()` in `crates/web/idl/web-animations.idl`, with two
  members of Level 2, https://drafts.csswg.org/web-animations-2/ (W3C
  Software and Document License 2023; see THIRD_PARTY_NOTICES.md); the
  play states, the pending play and pause, the composite order of CSS
  animations, the playback rate, the finish notification, replacement and
  effect composition in `swb-style` (`animation/records.rs`,
  `animation/records/`), and the processing of a keyframes argument in
  `crates/web/src/animations/keyframes.rs`.
- W3C Scalable Vector Graphics (SVG) 2 — https://www.w3.org/TR/SVG2/ —
  the IDL blocks of the element interfaces and `SVGAnimatedString` in
  `crates/web/idl/svg.idl` (W3C Software and Document License 2023; see
  THIRD_PARTY_NOTICES.md); the `ownerSVGElement` and `viewportElement`
  algorithms of `swb-web`.
- W3C SVG 1.1 (Second Edition) — https://www.w3.org/TR/SVG11/ — the
  names and types of the time control of `SVGSVGElement` in
  `crates/web/idl/svg.idl` (written in the SVG 2 IDL conventions). SVG
  Animations Level 2 (https://svgwg.org/specs/animations/) and SMIL 3.0
  Timing and Animation (https://www.w3.org/TR/SMIL3/) — the clock values,
  intervals, active duration, animation function and sandwich of
  `swb-style` (`smil/`, ADR 0049).
- W3C DOM Parsing and Serialization — https://w3c.github.io/DOM-Parsing/
  — the `DOMParser` interface in `crates/web/idl/dom-parsing.idl` (W3C
  Software and Document License 2023; see THIRD_PARTY_NOTICES.md).
- W3C CSS Object Model (CSSOM) — https://drafts.csswg.org/cssom/ — the
  IDL of `CSSStyleDeclaration`, `ElementCSSInlineStyle` and the style
  sheet and rule interfaces in `crates/web/idl/cssom.idl`, with the layer
  rules of CSS Cascade 5 (W3C Software and Document License 2023; see
  THIRD_PARTY_NOTICES.md); the declaration
  block algorithms (set, remove, serialize a declaration block, the
  camel-cased attributes) and `CSS.escape` of `swb_style::cssom`; the
  style sheet algorithms of `swb_style::cssom::sheet` (insert and remove
  a CSS rule, serialize a CSS rule, the sheet list, the
  `selectorText` setter; M9 feature 6). CSS Conditional Rules 3, CSS
  Fonts 4 and CSS Animations 1 — https://drafts.csswg.org/css-conditional-3/,
  https://drafts.csswg.org/css-fonts-4/,
  https://drafts.csswg.org/css-animations-1/ — the IDL of
  `CSSConditionRule`, `CSSMediaRule`, `CSSSupportsRule`,
  `CSSFontFaceRule` and `CSSKeyframesRule` in the same file (same
  license). CSS Conditional Rules 3 §8.1 — `CSS.supports`. CSS
  Values 4 §10.12 — https://drafts.csswg.org/css-values-4/ — the
  simplification of `calc()` sums in the serialization.
- W3C CSSOM View Module, Screen Orientation and Geometry Interfaces
  Module Level 1 — https://drafts.csswg.org/cssom-view/,
  https://www.w3.org/TR/screen-orientation/,
  https://drafts.fxtf.org/geometry/ — the IDL in
  `crates/web/idl/cssom-view.idl` and `crates/web/idl/geometry.idl` (W3C
  Software and Document License 2023; see THIRD_PARTY_NOTICES.md); the
  algorithms of `crates/web/src/cssom_view.rs` and
  `crates/engine/src/document/geometry.rs` (the offset parent, the
  client and scroll metrics, scroll into view, the pending scroll event
  targets); `MediaQueryList` and `MediaQueryListEvent` (IDL added
  2026-10-29), the algorithms of `crates/web/src/media_queries.rs`
  (evaluate media queries and report changes) and the serialization of
  media queries in `swb_css`.
- W3C Scalable Vector Graphics (SVG) 1.1 (Second Edition) —
  https://www.w3.org/TR/SVG11/ — the `SVGRect` interface that Chromium
  still returns from `getBBox` and `createSVGRect`; its IDL in
  `crates/web/idl/svg.idl` describes Chromium's members (four `float`
  attributes, measured).
- WHATWG HTML §2.6.1, reflecting content attributes in IDL attributes —
  the getters and setters of `[Reflect]` in `swb-web`. WHATWG HTML, the
  rendered text collection steps and the `innerText` and `outerText`
  setters (`crates/engine/src/document/inner_text.rs`,
  `crates/web/src/html/inner_text.rs`); animation frames and the order
  of the rendering update (`crates/web/src/animation_frames.rs`,
  `crates/engine/src/page/rendering_update.rs`).
- WHATWG URL, Fetch, Encoding standards — https://url.spec.whatwg.org/,
  https://fetch.spec.whatwg.org/, https://encoding.spec.whatwg.org/
  The IDL of `URL` and `URLSearchParams` is copied into
  `crates/web/idl/url.idl` (BSD-3-Clause for IDL in source code, WHATWG
  IPR policy 7.1.1); the API setters (state override) and the
  `URLSearchParams` algorithms of `crates/web/src/url_api.rs`, on top of
  the `url` crate.
- WHATWG HTML Living Standard, M8 feature 8a1 — the IDL of `Location`,
  `History`, `PopStateEvent` and `structuredClone`, copied into
  `crates/web/idl/html.idl` (BSD-3-Clause, as above); the structured
  serialize and deserialize algorithms (§2.7,
  `crates/web/src/structured.rs`), the `Location` setters, the URL and
  history update steps and the fragment navigation
  (`crates/web/src/location.rs`, `crates/engine/src/document/history_api.rs`).
- W3C Performance Timeline, User Timing, Navigation Timing Level 2,
  Resource Timing, Cooperative Scheduling of Background Tasks, Page
  Visibility Level 2, Web Cryptography Level 2, Pointer Events, WebDriver
  and Tracking Preference Expression, M8 feature 8a2 — the IDL copied
  into `crates/web/idl/` (W3C Software and Document License,
  `THIRD_PARTY_NOTICES.md`); the `mark()` and `measure()` steps
  (`crates/web/src/performance/mod.rs`), the PerformanceObserver tasks
  (`performance_observer.rs`), the idle period steps
  (`idle_callbacks.rs`, `crates/engine/src/page/idle.rs`).
- WHATWG Encoding Standard, Infra Standard and HTML (`Navigator`, `atob`,
  `btoa`), M8 feature 8a2 — the IDL of `TextDecoder`, `TextEncoder` and
  `Navigator` (BSD-3-Clause, as above); the `TextDecoder` algorithms over
  `encoding_rs` and the forgiving-base64 decode (`crates/web/src/base64.rs`,
  `text_codec.rs`). The IDL of `TextDecoderStream` and `TextEncoderStream`
  in `crates/web/idl/encoding.idl` and their algorithms in
  `crates/web/src/streams/text_streams.rs` (M22 step 5.2).
- RFC 9562 (UUID version 4) — `crates/web/src/crypto.rs`.
- WHATWG Streams Standard — https://streams.spec.whatwg.org/ — the IDL of
  `ReadableStream`, `WritableStream`, `TransformStream`, their readers,
  writers and controllers, the pipe options, the queuing strategies and
  the mixin `GenericTransformStream` in `crates/web/idl/streams.idl`
  (BSD-3-Clause for IDL in source code, WHATWG IPR policy 7.1.1); the
  abstract operations of `crates/web/src/streams/` (M22 steps 5.1 and
  5.2, ADR 0058). Web IDL §3.7.10
  (asynchronous iterable declarations) for `emit/async_iter.rs` and
  `bindings/async_iterable.rs`.
- W3C Web Cryptography Level 2, M22 step 4 — the IDL of `SubtleCrypto`
  and `CryptoKey` in `crates/web/idl/webcrypto.idl` (W3C Software and
  Document License, `THIRD_PARTY_NOTICES.md`); the normalization of
  algorithms and the operations of SHA, HMAC, AES-CTR, AES-CBC and AES-GCM
  in `crates/web/src/subtle.rs` (ADR 0059).
- W3C Secure Contexts — https://w3c.github.io/webappsec-secure-contexts/ —
  "Is url potentially trustworthy?" (`crates/net/src/site.rs`) and the
  secure-context flag of realms (ADR 0059 section 2).
- NIST SP 800-38D (GCM), SP 800-38A (CTR and CBC), FIPS 180-4 (SHA) and
  RFC 4231 (HMAC test vectors) — the GCM and CTR constructions in
  `crates/web/src/subtle/primitives.rs` and their test vectors.
- WHATWG HTML (Web Storage, `Document.cookie`), M8 feature 8b — the IDL
  of `Storage` and `document.cookie` (BSD-3-Clause, as above); the
  `Storage` methods and the cookie-averse checks
  (`crates/web/src/storage.rs`, `cookie.rs`).
- WHATWG DOM (mutation observers, §4.3), M8 feature 9a — the IDL of
  `MutationObserver` and `MutationRecord` in `crates/web/idl/dom.idl`
  (BSD-3-Clause, as above); "queue a mutation record" and "notify
  mutation observers" (`crates/web/src/mutation_registry.rs`,
  `mutation_observer.rs`).
- W3C Intersection Observer and Resize Observer Module Level 1, M8
  feature 9a — https://w3c.github.io/IntersectionObserver/ and
  https://drafts.csswg.org/resize-observer/ — the IDL in
  `crates/web/idl/intersection-observer.idl` and `resize-observer.idl`
  (W3C Software and Document License, `THIRD_PARTY_NOTICES.md`); the
  intersection update steps and the gather and broadcast loop of
  resize observations (`crates/web/src/intersection_observer.rs`,
  `resize_observer.rs`). Chromium's record order, entry values and
  error texts come from black-box measurements (ADR 0021).
- WHATWG HTML (forms from scripts), M8 feature 9b1 — the IDL of the
  selection members of `HTMLInputElement` and `HTMLTextAreaElement`
  (BSD-3-Clause, as above); "set the selection range", "set range text"
  (the four selection modes), the dirtiness flag of `option` and the
  selectedness setting algorithm (`crates/web/src/html/text_selection.rs`,
  `crates/engine/src/forms/`, `crates/engine/src/edit.rs`). The other
  rules come from black-box measurements of Chromium (probes
  `web-forms-script.json`, `web-forms-selection.json`; ADR 0021).
- WHATWG HTML (constraint validation), M8 feature 9b2 — the IDL of
  `ValidityState` and of the constraint validation members
  (BSD-3-Clause, as above); the validity states, "statically validate
  the constraints", "interactively validate the constraints", the date
  and time string parsers and `labels`
  (`crates/engine/src/forms/validity.rs`, `values.rs`,
  `crates/web/src/html/validation.rs`). The `validationMessage` texts,
  the order of `invalid` events and focus, and the `select` and
  `selectionchange` event rules come from black-box measurements of
  Chromium (probes `web-forms-validation.json`,
  `web-forms-selection.json`; ADR 0021). The date conversion is in the
  Hinnant entry below.
- WHATWG Fetch and DOM (network from scripts), M8 feature 10a —
  https://fetch.spec.whatwg.org/ and https://dom.spec.whatwg.org/ — the
  IDL in `crates/web/idl/fetch.idl` and of `AbortController` and
  `AbortSignal` in `dom.idl` (BSD-3-Clause, as above); the CORS check,
  the CORS-preflight fetch and its cache, the request, credentials and
  redirect modes, tainting and the filtered responses
  (`crates/net/src/cors.rs`, `cors_fetch.rs`), the `fetch` method,
  `Headers`, `Request`, `Response` and body extraction
  (`crates/web/src/fetch/`), aborting and `AbortSignal.any()`
  (`crates/web/src/abort.rs`). M22 step 5.3: "consume body", "clone a
  body" and the Body mixin over streams (`fetch/body.rs`,
  `fetch/consume.rs`), with the Streams Standard's tee with
  `cloneForBranch2`, and `Blob.stream()` of the File API
  (`streams/body_source.rs`); the order of the tasks and the messages
  come from black-box measurements of Chromium 148
  (`tools/probes/streams-bodies.json`). M22 step 6: "fetch" and "main
  fetch" for a body that arrives in parts, "abort fetch" after the head,
  and the Streams Standard's pull with a promise for the network source
  (`crates/net/src/incoming.rs`, `crates/web/src/fetch/network.rs`,
  `streams/body_source.rs`); the messages and the null body statuses
  come from black-box measurements of Chromium 148
  (`tools/probes/fetch-bodies.json`). The console texts of CORS failures, the
  error messages and the cases where Chromium departs from the standard
  come from black-box measurements of Chromium (probes `web-fetch.json`,
  `web-fetch-cors.json`; ADR 0021).
- WHATWG XMLHttpRequest and HTML, W3C File API and Beacon (network from
  scripts), M8 feature 10b — https://xhr.spec.whatwg.org/,
  https://html.spec.whatwg.org/, https://w3c.github.io/FileAPI/ and
  https://w3c.github.io/beacon/ — the IDL in `crates/web/idl/xhr.idl`
  (BSD-3-Clause, as above), `file-api.idl` and the `sendBeacon` member of
  `navigator-extensions.idl` (W3C Software and Document License);
  `XMLHttpRequest` and its events (`crates/web/src/xhr.rs`), `FormData`,
  the `multipart/form-data` encoding and the `formdata` event,
  `Blob`, `File`, `FileReader` and Blob URLs (`crates/web/src/file_api/`),
  the `load` and `error` events of images and style sheets ("update the
  image data", `crates/web/src/image_events.rs`,
  `crates/engine/src/document/element_events.rs`), `sendBeacon`
  (`crates/web/src/navigator.rs`). The event order of XHR and of images,
  the multipart boundary format, the beacon quota and the error texts
  come from black-box measurements of Chromium (probes `web-xhr.json`,
  `web-image-events.json`, `web-blob-formdata.json`; ADR 0021).
- WICG Network Information API and W3C Device Memory, M20 step 6a —
  https://wicg.github.io/netinfo/ and https://www.w3.org/TR/device-memory/
  — the interface lists, for `navigator.connection` and
  `navigator.deviceMemory` (`crates/web/src/navigator.rs`; the IDL in
  `navigator-extensions.idl` is written for swb, no text copied). The
  members and values come from measurements of Chromium (probe
  `web-navigator-connection.json`; ADR 0021).
- CSS specifications (W3C CSS WG) — https://www.w3.org/Style/CSS/specs.en.html
  - CSS 2.2 (visual formatting model, box model, tables, floats)
  - CSS Syntax Level 3 (tokenizer and parser)
  - Selectors Level 4
  - CSS Cascading and Inheritance Level 4
  - CSS Values and Units Level 4
  - CSS Flexible Box Layout Level 1
  - CSS Grid Layout Level 2
  - CSS Lists 3 and CSS Counter Styles 3 (counters, list item numbers,
    the predefined counter styles in `style/src/counter_style.rs`)
  - CSS Cascade 4/5, Values 4/5, Color 4/5, Variables 1, Display 3,
    Backgrounds 3/4, Fonts 4, Text 3/4, UI 4, Align 3, Images 4, Lists 3,
    Content 3, Overflow 3, Sizing 3, Conditional 3/4 (`selector()`),
    Media Queries 4
  - CSSOM: serialization of identifiers, strings and selectors
    (`css/src/serialize.rs`, `css/src/selector/display.rs`)
  - HTML Living Standard, Rendering section (CC BY 4.0): the user-agent
    stylesheets `crates/style/src/ua.css` and `ua-quirks.css` and the
    presentational hints in `crates/style/src/hints.css` are based on its
    CSS
  - HTML Living Standard, the list of attributes whose values selectors
    match ASCII case-insensitively (`css/src/selector/parse.rs`)
  - Quirks Mode Standard — https://quirks.spec.whatwg.org/
  - HTML Living Standard, interaction and DOM sections: focusable areas and
    sequential focus navigation (`engine/src/focus.rs`), the `innerText`
    algorithm (the copied text, `engine/src/selection.rs`), the HTML
    fragment serialization algorithm (`dom/src/serialize.rs`)
- JSON-RPC 2.0 — https://www.jsonrpc.org/specification — message shape and
  error codes of the automation protocol
- UI Events KeyboardEvent key values — https://www.w3.org/TR/uievents-key/ —
  key names of the engine and the automation protocol
- ECMAScript 2025 Language Specification (ECMA-262, 16th edition) —
  https://tc39.es/ecma262/2025/ — clause 12 (lexical grammar) and Annex
  B.1 (HTML-like comments, legacy octal literals and escapes) —
  `js-syntax/src/lexer/`; §13.2.7.2 and §22.2.6.4 (regular expression
  flags) — `js-regexp`; §6.1.4 and §11.1 (code units and code points) —
  `js-text/src/string16.rs`; clauses 13 to 16 (expressions, statements,
  functions, scripts and their early errors), §9.1 and §10.2.11
  (environments, FunctionDeclarationInstantiation), §10.4.4.7 (mapped
  arguments), §14.7.4.4 (per-iteration bindings), §16.2.1.6.1
  (ParseModule), §19.2.1.1 and §19.2.1.3 (PerformEval,
  EvalDeclarationInstantiation) and Annex B.3.1 to B.3.5 —
  `js-syntax/src/parser/`, `js-syntax/src/scope/`. V8's error messages,
  measured as a black box in Node.js 22 — `js-syntax/src/messages.rs`.
  §6.1.6.1.20 (Number::toString), §7.1 (type conversion), §7.2.13 to
  §7.2.15 (comparison and equality), §10.2 (ordinary function objects),
  §10.4.4.6 (unmapped arguments), clause 13 (operators), §14.7.4.4
  (per-iteration bindings), §16.1.7 (GlobalDeclarationInstantiation) and
  §27.5 (generators) — `js/src/compiler/`, `js/src/vm/`; §14.12
  (`switch`), §14.15 (`try`), §27.5.3 (generator resumption) —
  `js-syntax`, `js/src/compiler/`, `js/src/vm/`; §10.2.4.1
  (%ThrowTypeError%), §20.1 to §20.5 (Object, Function, the error
  constructors), §21.1 (Number), §22.1 (String) and §23.1 (Array) for
  the built-ins in `js/src/builtins/`. V8's run-time error messages,
  measured in Node.js 22 — `js/src/vm/messages.rs`, `js/src/builtins/`.
  The Unicode Character Database 17.0
  (`DerivedCoreProperties.txt`: ID_Start, ID_Continue;
  `DerivedGeneralCategory.txt`: Zs) — `js-text/src/unicode/tables.rs`
  (`swbtools js-unicode-tables`).
- Unicode Standard Annex #14 (line breaking; revisions 51 to 57, for
  Unicode 15.1 to 18.0) and the Unicode Character Database 17.0
  (`LineBreak.txt`, `EastAsianWidth.txt`, `DerivedGeneralCategory.txt`,
  `emoji-data.txt`) — `text/src/linebreak.rs` and its generated
  `linebreak/tables.rs`; CSS Text 3 §5 (`word-break`, `hyphens`); UAX #9
  (bidi)
- RFC 4647 (language tag matching) — `:lang()`
- CSS Fonts 4 §4, §5 and §7 (`@font-face`, font matching, variation
  resolution) — `style/src/font_face.rs`, `text/src/web.rs`; §4 (the descriptors
  `size-adjust`, `ascent-override`, `descent-override`,
  `line-gap-override` and `src: local()`), §6 (`font-feature-settings`)
  and §7 (`font-variation-settings`) — `style/src/font_settings.rs`,
  `style/src/font_face.rs`, `text/src/web.rs`; WOFF 1.0 and
  WOFF 2.0 (W3C) — the container formats and the limits of
  `text/src/decode.rs` (ADR 0022)
- CSS Font Loading Module Level 3 (`FontFace`, `FontFaceSet`: `load()`,
  `check()`, `ready`, `status`; https://drafts.csswg.org/css-font-loading/),
  WHATWG HTML "the 2D rendering context" (text styles, `fillText`,
  `toDataURL`), PNG (W3C Recommendation, the chunks and the CRC-32) —
  `web/idl/css-font-loading.idl`, `web/src/font_loading.rs`,
  `canvas/src/text.rs`, `canvas/src/png.rs` (ADR 0051 section 13)
- SVG 2 (coordinate systems; natural dimensions and the `viewBox`
  transform of SVG images) and CSS Images 3 (natural dimensions, the
  default sizing algorithm, the default object size) — `paint/src/svg/`,
  `layout/src/replaced.rs`
- CSS Images 3 §3.2 `radial-gradient()` (the ending shapes and the
  sizes, §3.2.3 with its degenerate cases; the color stop fixup, §3.4.3;
  color interpolation, §3.5; transition hints, §3.5.3: the exponent that
  makes the color at the hint the average of the two stops) —
  `style/src/values/radial.rs`, `paint/src/raster/radial.rs`,
  `paint/src/raster/gradient.rs` (the shared stop fixup). The pieces of the
  curve of a hint and the rounding of a channel are fitted to the bytes of
  Chromium's answers (`tools/probes/css-radial-gradient.json`; black-box
  measurement, no source code).
- The cache of filter results in `crates/paint/src/raster/filter_cache.rs`
  (ADR 0045, amendment of 2026-12-09): swb's own design (a key of the steps,
  the size and a 128-bit hash of the layer's pixels; least recently used
  eviction). The hash is a multiply-and-rotate lane hash whose multipliers
  are the first 64 bits of the fractional parts of the square roots of 103,
  107, 109, 113 and 127, made odd (numbers that anyone can compute again).
- SVG 2 for inline SVG (ADR 0023): §6.6 presentation attributes and the
  user-agent style sheet (`style/src/svg_attributes.rs`, `ua.css`); §8.2
  the `viewBox` transform and §8.9 units (`layout/src/svg/viewport.rs`,
  `draw.rs`); §9 path data and its error handling, §10 the equivalent
  paths of the basic shapes, Appendix B.2.4 and B.2.5 (elliptical arc
  conversion to the center parameterization, out-of-range radii)
  (`layout/src/svg/path.rs`); §13 fill and stroke properties
  (`style/src/properties/svg.rs`). CSS Transforms 1 (`transform-box`,
  the initial `view-box` reference box) and CSS Color 4 (`currentColor`
  as a computed keyword). The cubic Bézier approximation of circular arcs
  (control points at 4/3 · tan(θ/4) of the radius) is standard geometry.
  Part 2: SVG 2 §5.6 (`use`, the instance tree and its inheritance), §6.1
  (`href`), §8.11 (the bounding box: the fill box), §14.3 and CSS Masking 1
  §5 (`clipPath`, `clipPathUnits`, `clip-rule`, `clip-path`), §13.4 (`shape-rendering`),
  §16.4 (`pointer-events`) — `style/src/cascade/use_instances.rs`,
  `layout/src/svg/clip.rs`, `draw.rs`, `paint/src/hit_path.rs`. The extrema
  of quadratic and cubic Béziers (`SvgPath::fill_bounds`) are the roots of
  the derivative, standard calculus.
- HTML Living Standard, forms: form submission, constructing the entry
  list, implicit submission, value sanitization, radio button groups,
  selectedness, labels, constraint validation (`engine/src/forms/`);
  WHATWG URL `application/x-www-form-urlencoded` serializer; Infra
  newline normalization; RFC 7578 (`multipart/form-data`)
- RFC 6265bis (IETF draft, HTTP State Management Mechanism) — cookie
  parsing, storage, retrieval and `SameSite` (`net/src/cookies/`); the
  non-HTTP API for `document.cookie` (§5.7, §5.8; M8 feature 8b)
- WHATWG Fetch, "append a request `Origin` header" — the `Origin` header
  of `POST` requests
- WHATWG HTML, media elements (§4.8.11,
  https://html.spec.whatwg.org/multipage/media.html) and "potentially
  CORS-enabled request"; WHATWG Fetch, the CORS-safelisted `Range`
  header; RFC 9110 §14 (range requests, `Content-Range`, 206 and 416) —
  the design of media playback and of the media byte source (ADR 0047)
- ITU-R BT.601 and BT.709 (the Y'CbCr matrices, limited and full range)
  — the color conversion of video frames (ADR 0047 section 9; the cap of
  the Cb-to-B coefficient at 2.0 was found by fitting Chromium's pixels,
  not from any source)
- W3C Media Source Extensions (https://w3c.github.io/media-source/) and
  its ISO BMFF byte stream format
  (https://w3c.github.io/mse-byte-stream-format-isobmff/); ISO/IEC
  14496-12 (the ISO base media file format: the boxes of the init and
  media segments, the sample flags), ISO/IEC 14496-1 (the descriptors of
  `esds`), ISO/IEC 14496-15 (`avcC` and the NAL unit length fields) and
  ISO/IEC 14496-3 (AudioSpecificConfig); WHATWG HTML, text tracks and
  `<track>`; W3C WebVTT (https://w3c.github.io/webvtt/); WHATWG Fullscreen
  API (https://fullscreen.spec.whatwg.org/) — the design of ADR 0048 and
  the box reader of its spike (written for swb, not committed). From
  earlier reading: the step had no network, and no page was fetched for it.
  The Chromium error messages that ADR 0048 quotes (for example
  `CHUNK_DEMUXER_ERROR_APPEND_FAILED: ...`) are copied from the output of
  the probe files (`MediaError.message` in Chromium), not from its source.
- W3C WebVTT (https://w3c.github.io/webvtt/: file parsing, cue text
  parsing, the cue settings) and WHATWG HTML (timed text tracks, the
  `track` element, `TextTrack`, `TextTrackCue`; the named character
  references of §13.5 for the Latin-1 names and the typographic ones that
  `webvtt.rs` decodes, written out by hand from the list) — the WebVTT
  parser and the text track objects of M15 step 4a (`crates/web/src/webvtt.rs`,
  `text_tracks.rs`, the IDL in `crates/web/idl/html.idl`)
- W3C SVG 2 (text: §11; painting: `stroke-dasharray` and
  `stroke-dashoffset`, §13) and W3C SVG Animations / SMIL Animation
  (https://www.w3.org/TR/SVG2/, https://www.w3.org/TR/SVG-Animation/,
  https://www.w3.org/TR/smil-animation/; read from memory, not fetched in
  M17 step 1) — the cases of `tools/probes/svg-text.json`, `svg-dash.json`,
  `smil.json` and `smil-clock.json` (which attributes, values and
  boundaries to measure); the expected behaviour comes from the Chromium
  answers in `crates/engine/tests/data/`, not from the documents.
- AV1 Image File Format (AVIF) (Alliance for Open Media,
  https://aomediacodec.github.io/av1-avif/), ISO/IEC 14496-12 (the box
  structure) and ISO/IEC 23008-12 (HEIF items, `grid`, `irot`, `imir`,
  `auxC`) as the AVIF specification cites them, and the AV1 Bitstream and
  Decoding Process Specification (https://aomediacodec.github.io/av1-spec/;
  the matrix coefficients of §6.4.2, the color configuration) — the
  container parser, the grid and the color conversion of the AVIF decoder
  (`crates/paint/src/avif/`, ADR 0055). Read from memory, not fetched.
  The places where Chromium differs from them are measured (ADR 0055
  section 6).
- Graphics Interchange Format version 89a (CompuServe,
  https://www.w3.org/Graphics/GIF/spec-gif89a.txt; the graphic control
  extension, the disposal methods and the application extension
  NETSCAPE2.0 for the loop count), Animated PNG (Mozilla,
  https://wiki.mozilla.org/APNG_Specification; `acTL`, `fcTL`) and the WebP
  container (Google, https://developers.google.com/speed/webp/docs/riff_container;
  `ANIM`, `ANMF`) — the scan of the frame delays and loop counts of animated
  images (`crates/paint/src/image_animation.rs`, ADR 0056) and the cases of
  `tools/swbtools/animated_files.py`. Read from memory, not fetched. The
  delays, loop counts and disposal rules that Chromium applies are measured
  (ADR 0056 section 3), not taken from the documents.
- GNU Lesser General Public License 2.1 (FSF), FFmpeg's `LICENSE.md`
  and its "License and Legal Considerations" checklist
  (https://ffmpeg.org/legal.html; from earlier reading, the page was not
  fetched in M14 step 2) — the license rules of media builds (ADR 0047
  section 2)
- W3C WebAssembly Core Specification 2.0, WebAssembly JavaScript Interface and
  WebAssembly Web API (https://webassembly.github.io/spec/), and the proposals for
  tail calls, exceptions (both forms) and relaxed vector instructions —
  `crates/wasm/`, `crates/web/src/wasm/` (ADR 0170). No text or test was copied; no
  engine was read.
- WebGL 1.0 and WebGL 2.0 Specifications (Khronos Group,
  https://registry.khronos.org/webgl/specs/latest/1.0/ and
  https://registry.khronos.org/webgl/specs/latest/2.0/; fetched in M23
  steps 1 to 3) — the rules of the WebGL context that ADR 0060 records:
  the drawing buffer and its present and clear (WebGL 1 §2.2), the context
  attributes, context loss and restore, the argument checks, the default
  values on a lost context, the shader restrictions that ADR 0061 records.
  The WebGL IDL (https://registry.khronos.org/webgl/specs/latest/1.0/webgl.idl
  and https://registry.khronos.org/webgl/specs/latest/2.0/webgl2.idl, Khronos
  MIT-style license, copied on 2026-12-22 in M23 step 5a3a) is
  `crates/web/idl/webgl.idl` with swb's changes listed at its top
  (`THIRD_PARTY_NOTICES.md`); the two lines of `xrCompatible` and
  `makeXRCompatible` follow the WebXR Device API
  (https://immersive-web.github.io/webxr/). The answers that Chromium gives
  are measured (`tools/probes/webgl-design.json`), not taken from the
  documents.
- OpenGL ES 3.0.6 Specification
  (https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf), OpenGL
  ES Shading Language 3.00 revision 6
  (https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf)
  — the errors and framebuffer rules of the WebGL layer (ADR 0060: §2.5
  errors, §4.3.3 blits, §4.4.4 completeness) and the language, the
  preprocessor, the packing rules and the built-in functions of the shader
  checker `swb-glsl` (ADR 0061).
- EGL 1.5 Specification
  (https://registry.khronos.org/EGL/specs/eglspec.1.5.pdf) and the Khronos
  extensions `KHR_robustness`
  (https://registry.khronos.org/OpenGL/extensions/KHR/KHR_robustness.txt) and
  `KHR_robust_buffer_access_behavior`
  (https://registry.khronos.org/OpenGL/extensions/KHR/KHR_robust_buffer_access_behavior.txt)
  — the display, the contexts with robust access and reset detection, and
  `eglGetProcAddress` in the GPU process (ADR 0060 sections 1, 5, 7 and 8).
- OpenGL 4.1 core profile specification
  (https://registry.khronos.org/OpenGL/specs/gl/glspec41.core.pdf), the
  OpenGL Shading Language 4.10
  (https://registry.khronos.org/OpenGL/specs/gl/GLSLangSpec.4.10.pdf) and
  the public headers of the macOS SDK (`OpenGL/gl3.h`, `OpenGL/OpenGL.h`,
  `OpenGL/CGLTypes.h`, `libproc.h`: names, types and parameter order of
  the functions that `swb-gl-ffi` declares itself) — the backend of WebGL
  on macOS (ADR 0179). What Apple's drivers and compiler do is measured;
  no code from Chromium, ANGLE, Mesa or any other project.
- OpenGL ES Shading Language 1.00 revision 17
  (https://registry.khronos.org/OpenGL/specs/es/2.0/GLSL_ES_Specification_1.00.pdf),
  OpenGL ES 2.0.25
  (https://registry.khronos.org/OpenGL/specs/es/2.0/es_full_spec_2.0.pdf),
  the uniform block sections of OpenGL ES 3.0.6 (§2.12.6) and of the
  shading languages 3.00 and 4.10, and the specifications of eleven
  extensions in the Khronos WebGL extension registry
  (https://registry.khronos.org/webgl/extensions/: `OES_vertex_array_object`,
  `ANGLE_instanced_arrays`, `OES_element_index_uint`,
  `OES_standard_derivatives`, `EXT_shader_texture_lod`, `EXT_frag_depth`,
  `WEBGL_draw_buffers`, `EXT_blend_minmax`, `EXT_sRGB`,
  `WEBGL_depth_texture`, `OES_fbo_render_mipmap`) — uniform blocks, GLSL
  ES 1.00 and WebGL 1 (ADR 0180). The IDL text of `WebGLRenderingContext`
  and of the extensions is in `crates/web/idl/webgl.idl`
  (`THIRD_PARTY_NOTICES.md`). What Chrome 159 does is measured
  (`tools/probes/webgl-shaders.json`); the pages of the Khronos WebGL
  conformance suite (https://registry.khronos.org/webgl/sdk/tests/) were
  opened as web pages in Chrome and in swb and their verdicts counted,
  and none of their code is in the repository. No code from Chromium,
  ANGLE, Mesa or any other project.
- Architecture decision records 0060 (WebGL2 architecture) and 0061 (GLSL
  ES 3.00 shader checker): written for M23 from the documents above and
  from black-box measurements of Chromium; no code from Chromium, ANGLE or
  any other project. The WebGL conformance suite came with step 4 and has
  its own line below.
- The Khronos API registry: `egl.xml` (https://github.com/KhronosGroup/EGL-Registry,
  commit aa39a347) and `gl.xml` (https://github.com/KhronosGroup/OpenGL-Registry,
  commit 6af574a1), Apache-2.0 — the C signatures of the EGL and OpenGL ES
  functions that `swb-gl-ffi` declares (M23 step 5a1): an extract is test
  data of its declaration test (`THIRD_PARTY_NOTICES.md`); the declarations
  themselves are swb's own, written from the EGL 1.5 and OpenGL ES 3.0.6
  specifications and checked against the extract. The values of the
  constants of `swb-gl-ffi` and the protocol enums of `swb-gpu-ipc` were
  checked against the same files.

## Books and articles

- "Web Browser Engineering", Pavel Panchekha and Chris Harrelson —
  https://browser.engineering/ — overall structure of a minimal browser
  (layout tree, display list, the order of pipeline stages).
- Don P. Mitchell and Arun N. Netravali, "Reconstruction Filters in Computer
  Graphics", Computer Graphics 22(4), SIGGRAPH 1988 — the cubic filter with
  B = C = 1/3 of `imageSmoothingQuality = "high"` in
  `crates/canvas/src/image.rs` (ADR 0051 section 9). The choice of B and C
  and of the premultiplied clamp was fitted to the bytes of Chromium's
  answers, not taken from any source code.
- The flattening of arcs and Bezier curves in `crates/canvas/src/path.rs`
  (ADR 0051 section 10): textbook geometry only. An arc of radius `r` and
  sweep `t` is cut into the smallest number `n` of equal steps with
  `r (1 - cos(t / 2n)) <= tol` (the sagitta of a circle's chord:
  elementary trigonometry). A quadratic Bezier curve has the distance
  bound `|p0 - 2 c + p| / (4 n^2)` from the second derivative and the
  error of linear interpolation, `h^2 / 8 * max|B''|` (any numerical
  analysis text, for example Burden and Faires, "Numerical Analysis", the
  interpolation error); a cubic one `3 M / (4 n^2)` with `M` the larger
  second difference of the control points. Only two numbers were fitted to
  the bytes of Chromium's answers (circles of radius 0.5 to 10, ellipses):
  `tol` = 0.2 px and the minimum of 4 steps per quarter turn. An earlier
  version of this code (conics cut into quadratic curves with a bit-length
  rule) had the structure of an existing rasterizer's published method and
  was replaced; the code now has no part of it.
- Xiaolin Wu, "An Efficient Antialiasing Technique", Computer Graphics
  25(4), SIGGRAPH 1991 — the sampling of the canvas hairlines in
  `crates/canvas/src/hairline.rs` (ADR 0052 section 3): one sample per
  pixel column (or row) at the pixel's center, shared by the two nearest
  pixels by their distance to the line. The rounding of the shares, the
  1/64 pixel grid, the ends and the caps were fitted to the bytes of
  Chromium's answers (black-box measurement), not taken from any source
  code.
- The curves of canvas strokes in `crates/canvas/src/path.rs` and
  `stroke/dash.rs` (ADR 0052 sections 2 and 3): the polygons on which the
  dashes of an arc are measured and on which a hairline arc is drawn have 8
  times a power of two sides per turn, the fewest within a sagitta (0.5 and
  0.35 px). The rule was read from Chromium's answers only: the length per
  turn at which `isPointInStroke` finds a dash's end is that of a polygon of
  8, 16, 32 or 64 sides (`tools/probes/canvas-stroke-geometry.json`), and the
  hairline circles of the probe fit 16 and 32 sides; the sagittas are fitted
  to the radii where the count changes. No source code was read.
- The ordered dither of canvas gradients in `crates/canvas/src/gradient.rs`
  (ADR 0051 section 14): an 8 x 8 matrix of 64 distinct thresholds (the table
  `DITHER`) and the offset `(64.5 - k) / 64 - 0.5` of a threshold `k`. Both
  were fitted to the output of Chromium on the probe cases `gradient-dither-*`
  (black-box measurement; no source code read or copied), as the other
  fitted constants of the canvas are.
- Donald E. Knuth, The Art of Computer Programming, vol. 3, §6.4
  (multiplicative hashing with the golden ratio) — the name cache of
  `js-syntax/src/interner.rs`.
- The handle hash of `js-text/src/hash.rs`: the multiply-rotate step of
  the FxHash scheme (Firefox, rustc; MIT/Apache-2.0) and the 64-bit
  finalizer of MurmurHash3 (Austin Appleby, public domain), written from
  their published descriptions; no code copied.
- Jones, Hosking, Moss, The Garbage Collection Handbook (mark-and-sweep
  with a work list, weak tables) and the study memos 3 and 4 (shapes,
  dictionary mode, generational indices, the array density idea of Lua
  5.0) — `js/src/heap/`, `js/src/object/`.
- L. Peter Deutsch and Allan M. Schiffman, "Efficient Implementation of
  the Smalltalk-80 System" (POPL 1984: inline caches), Urs Hölzle, Craig
  Chambers and David Ungar, "Optimizing Dynamically-Typed
  Object-Oriented Languages With Polymorphic Inline Caches" (ECOOP 1991)
  and study memo 3.3 — the monomorphic caches of the property sites
  (M7 13a, `js/src/object/cache.rs`, `js/src/vm/inline_cache.rs`). The
  validation of prototype hits by a watch epoch, the global cache and
  the literal shapes are swb's own design; no engine code was read.
- The Lua 5.2 reference manual, §4.7 (continuations of C functions that
  call Lua), and study memo 1.2 ("resumable native functions") — the
  native loops of M7 13c (`js/src/vm/native_loop.rs`): a native that
  calls script functions in a loop returns its state, and the
  interpreter runs each call as a frame of its own loop. No engine code
  was read.
- The study memos 1 and 2 for the compiler and interpreter (register
  machine with temporaries in stack order after "The Implementation of
  Lua 5.0" and Duktape's design notes; one value stack and frame records
  without host recursion after Duktape and MicroQuickJS; deferred calls
  after MicroQuickJS) — `js/src/compiler/`, `js/src/vm/`. Exceptions
  after study memo 1.4: a handler table per code object (the JVM's
  exception table, CPython 3.11) and the `finally` completion stored in
  two registers (Duktape's design, ECMA-262 §6.2.4 and §14.15);
  termination and the time countdown at calls and jumps after memo 1.5
  (QuickJS) and HTML §8.1.4.5. No code was copied; the sessions read
  only the memos.
- Node.js `util.inspect`, measured as a black box — the output format of
  `console.log` (`js/src/builtins/console.rs`).
- The number conversions of `js-text/src/number/` (M7 feature 4), written
  from the literature, no code read or copied: G. L. Steele Jr. and
  J. L. White, "How to Print Floating-Point Numbers Accurately", PLDI 1990
  (exact fixed-format digit generation for `toFixed`, `toExponential`,
  `toPrecision`); R. G. Burger and R. K. Dybvig, "Printing Floating-Point
  Numbers Quickly and Accurately", PLDI 1996 (the free-format shortest
  digit generation of `toString(radix)` in `shortest.rs`, with unequal
  gaps at powers of two and inclusive ends for even mantissas; the first
  digit place is taken from the value instead of the high end of the
  range); W. D. Clinger, "How to Read Floating Point Numbers
  Accurately", PLDI 1990 (the fast path of an exact integer times an exact
  power of ten); D. E. Knuth, TAOCP vol. 2, §4.3.1 (the quotient estimate
  of Algorithm D, for one-digit quotients); W. Kahan, "Further remarks on
  reducing truncation errors", CACM 8(1), 1965 (compensated summation in
  `Math.hypot`, with the arguments scaled by the largest one; the results
  equal V8's in black-box runs); S. Vigna,
  "Further scramblings of Marsaglia's xorshift generators", Journal of
  Computational and Applied Mathematics 315, 2017 (xorshift128+ of
  `Math.random`, `js/src/vm/random.rs`). `toLocaleString` and
  `Math.sumPrecise` follow Chromium 148, measured (`just probe`).
- The `BigInt` arithmetic of `js-text/src/bigint/` (M7 10a), written
  from the literature, no code of an engine or of a multi-precision
  library read: D. E. Knuth, The Art of Computer Programming, vol. 2,
  3rd edition, §4.3.1 (Algorithms A, S and M for addition, subtraction
  and schoolbook multiplication; Algorithm D for long division, with its
  normalization, the quotient estimate from the top two limbs, the test
  with the third and the add-back step) and §4.6.3 (left-to-right binary
  exponentiation); N. Möller and T. Granlund, "Improved division by
  invariant integers", IEEE Transactions on Computers 60(2), 2011
  (Algorithm 4, the division of two limbs by one with a precomputed
  reciprocal, used in the single-limb division, in `toString` and in the
  quotient estimate of Algorithm D); H. S. Warren, Jr., "Hacker's
  Delight", 2nd edition, §9-2 (the test case of a multiword division that
  needs the add-back step, scaled to 64-bit limbs). The infinite two's
  complement form of the bitwise operators, `asIntN` and `asUintN` follow
  ECMA-262 §6.1.6.2 and §21.2.2. The reference table comes from Python's
  `int`, used as a black box; Chromium's size limit and messages were
  measured (`just probe` `tools/probes/js-bigint.json`).
- H.-J. Boehm, R. Atkinson and M. Plass, "Ropes: an Alternative to
  Strings", Software: Practice and Experience 25(12), 1995 — the ropes
  of `js/src/string/rope.rs` (M7 feature 5a): concatenation nodes with
  the length, short right parts copied into the leaf at the edge, a
  depth limit with a rebalance that turns the leaves in order into a
  balanced tree and joins short adjacent leaves. The chunk size that
  grows with the length, the two-level edge merge and the in-place
  flatten are swb's own (after study memo 4.2); no code read or copied.
- D. E. Knuth, J. H. Morris and V. R. Pratt, "Fast Pattern Matching in
  Strings", SIAM Journal on Computing 6(2), 1977 — the prefix function
  and the single pass of the search for needles of 16 or more code units
  (`js/src/builtins/string_search.rs`, M7 feature 5b); `lastIndexOf`
  runs it over the mirrored strings. Written from the paper's
  description; the charge of the work to the time countdown is swb's own.
  The URI functions, the padding, `split` and `GetSubstitution` follow
  ECMA-262 §19.2.6, §22.1.3 and §B.2; the messages and the V8
  quirks (`trimLeft` in the receiver message of `trimStart`, the
  `RangeError` texts) were measured in Chromium 148 (`just probe`
  `tools/probes/js-strings.json`).
- JSON (M7 feature 5c, `js/src/builtins/json*.rs`), written from
  ECMA-262 §25.5 and ECMA-404, no engine code read: the TC39 proposal
  "JSON.parse source text access" (https://github.com/tc39/proposal-json-parse-with-source;
  in Chromium 148) for `rawJSON`, `isRawJSON`, the parse
  records and the `context` argument of the reviver. The messages of
  `JSON.parse` and the circular structure error, the limits of
  Chromium's recursion and the quirk of a `space` between 0 and 1 were
  measured in Chromium 148 (`just probe` `tools/probes/js-json.json`).
  The parser reads a decimal number with the fast path of Clinger
  (above) when the mantissa is below 2^53 and the decimal exponent is
  at most 22 in magnitude.
- The sort of `Array.prototype.sort` and `toSorted` (M7 feature 6a,
  `js/src/builtins/array_sort.rs`), written from the textbook
  descriptions, no engine code read: binary insertion (D. E. Knuth, The
  Art of Computer Programming, vol. 3, §5.2.1) for runs of 16, then
  bottom-up mergesort with the test that skips the merge of two runs in
  order and insertion sort for small subarrays (R. Sedgewick and K. Wayne,
  "Algorithms", 4th edition, §2.2). The comparisons of integers by their
  decimal digits and the permutation of indices are swb's own. The
  methods follow ECMA-262 §23.1; the messages, the key order and the
  limits (the depth of `flat`) were measured in Chromium 148 (`just
  probe` `tools/probes/js-arrays.json`).
- The sorts of `%TypedArray%.prototype.sort` and `toSorted` (M7 feature
  11c, `js/src/builtins/typed_array_sort.rs`), written from the textbook
  descriptions, no engine code read: the sort with a comparator is the
  top-down mergesort (R. Sedgewick and K. Wayne, "Algorithms", 4th
  edition, §2.2) whose order of comparator calls was measured in
  Chromium 148 (`tools/probes/js-typed.json`, the groups `m-sort-calls`);
  the sort of one-byte and two-byte types is distribution counting (D. E.
  Knuth, The Art of Computer Programming, vol. 3, §5.2); the keys of the
  float and signed integer types whose unsigned order is the numeric order
  (flip the sign bit, or all bits of a negative float) are a common
  technique; the runs, the bottom-up merge and the charge of the time
  countdown are swb's own. The base64 and hex methods of `Uint8Array`
  follow the proposal text (TC39, "ArrayBuffer base64", `FromBase64`,
  `DecodeBase64Chunk`, `FromHex`) and the alphabets of RFC 4648 §4 and §5;
  no base64 library was read, and V8's messages and the cases where V8
  reads on after a full target were measured in Chromium 148.
- The ordered hash table of `Map` and `Set` (M7 feature 6b,
  `js/src/object/table.rs`), written from ECMA-262 §24.1 and §24.2 (the
  list of entries with empty entries for deleted keys) and from the
  textbook descriptions of open addressing with linear probing (D. E.
  Knuth, The Art of Computer Programming, vol. 3, §6.4, with its
  Algorithm R for deletion) and of an ordered hash table as a dense array
  of entries plus an index of positions (a common design; no engine code
  read). The skips over deleted entries use path splitting from
  union-find (R. E. Tarjan and J. van Leeuwen, "Worst-case analysis of
  set union algorithms", Journal of the ACM 31(2), 1984). The compaction
  that corrects the positions of live iterators, the list of cursors
  with its pruning and the epoch of `clear` are swb's own. The hash of numbers and handles is
  the keyed hasher of `js-text`; the hash of strings is the keyed
  `SipHash` of the atom table (J.-P. Aumasson and D. J. Bernstein,
  "SipHash: a fast short-input PRF", 2012, through Rust's standard
  library). The set methods follow ECMA-262 §24.2.4; the messages, the key
  order and the limit of 2^24 entries were measured in Chromium 148
  (`just probe` `tools/probes/js-collections.json`).
- The weak collections (M7 feature 9b, `js/src/object/weak.rs`,
  `js/src/heap/gc.rs`), written from ECMA-262 §9.9 to §9.13, §24.3,
  §24.4, §26.1 and §26.2. The ephemeron marking follows the definition in
  Barry Hayes, "Ephemerons: a new finalization mechanism", OOPSLA 1997 (a
  value is reached only through its reached key); the per-key lists of
  waiting values that make it linear, the two phases and the sweep order
  are swb's own. No engine or collector code was read; the messages and
  the key order were measured in Chromium 148 (`just probe`
  `tools/probes/js-weak.json`), the `console.log` forms in Node.js 22.
- The iterator helpers (M7 feature 6c, `js/src/builtins/iterator*.rs`,
  `js/src/object/iterator_helper.rs`), written from ECMA-262 §27.1 and
  the TC39 iterator sequencing proposal for `Iterator.concat`
  (https://tc39.es/proposal-iterator-sequencing/). The state machines
  that keep the closure variables in the helper object are swb's own;
  the messages and the key order were measured in Chromium 148 (`just
  probe` `tools/probes/js-iterators.json`).
- Howard Hinnant, "chrono-Compatible Low-Level Date Algorithms" —
  https://howardhinnant.github.io/date_algorithms.html — `days_from_civil`
  (`net/src/cookies/date.rs`) and `days_from_civil` and `civil_from_days`
  (M7 feature 12a, `js/src/date/time_value.rs`: the days of the 400-year
  eras, extended to the whole time range of ECMA-262 §21.4.1), and
  `days_from_civil` and `civil_from_days` (M8 feature 9b2,
  `engine/src/forms/values.rs`: the values of the date and time controls
  as numbers).
- `Date` (M7 feature 12a, `js/src/date/`, `js/src/builtins/date*.rs`),
  written from ECMA-262 §21.4 and Annex B.2.3, and the `jiff` library
  (Unlicense OR MIT; the offsets of a zone, the system zone, the
  transitions) used through its documentation; the formats, the key
  order and the messages were measured in Chromium 148 in seven time
  zones (`just probe` `tools/probes/js-date.json`), no engine code read.
  ADR 0027.
- `Date.parse` beyond the spec formats (M7 feature 12b,
  `js/src/date/iso_variants.rs`, `written.rs`): written from RFC 5322
  §3.2.2, §3.3 and §4.3 (the date, the obsolete syntax, the zone names,
  comments), RFC 850 §2.1.2 and RFC 1036 §2.1.2 (`DD-Mon-YY`), ISO C
  `asctime` and RFC 9110 §5.6.7 (the three HTTP date formats), RFC 3339
  §5.6 (a space for `T`, lower case `t` and `z`), ISO 8601-1 (decimal
  fractions, offsets) and ECMA-262 §21.4.1.32. Every other rule
  (separators, optional parts, ranges, two-digit years, the year of a
  date without one, a day past the month end, local time or UTC, what
  is NaN) was measured in Chromium 148 (`just probe`,
  `tools/probes/js-date.json`); no engine or browser code was read, and no
  design of any engine's parser was used (ADR 0025; a first version was
  withdrawn for this reason). ADR 0027.
- Zone names (M7 feature 12b, `zone_names.rs`, `zone.rs`,
  `tools/swbtools/js_time_zone_names.py`): ES5.1 §15.9.1.8 (an
  equivalent year for the daylight saving time), UTS #35 part 4 ("Using
  Time Zone Names", "Metazones": the rules for the long names and the
  localized GMT format) and the data of the Unicode CLDR 48 (`en.xml`,
  `metaZones.xml`, `bcp47/timezone.xml`; Unicode License v3,
  `THIRD_PARTY_NOTICES.md`). Chromium's use of the metazone of the
  present time was measured with 484 zones in Chromium 148, and its
  table of 14 equivalent years (one per weekday of January 1 and leap
  year) with seven zones whose rules change from year to year
  (`just probe`, `tools/probes/js-date.json`, groups `names-years`,
  `names-edge`); no source of any engine, browser or ICU was read. ADR
  0027.
- `Intl` (M9 feature 3, `crates/js/src/intl/`, `builtins/intl*.rs`,
  `tools/swbtools/js_intl_data.py`): ECMA-402 (`DateTimeFormat`,
  `NumberFormat`, `RelativeTimeFormat`, locale negotiation, the
  `toLocale*String` methods) and UTS #35 (Date Format Patterns, Matching
  Skeletons, Number Patterns, Using Time Zone Names). The data are files
  of the Unicode CLDR 48 (`en.xml`, `en_001.xml`, `en_GB.xml`,
  `root.xml`, `supplementalData.xml`; Unicode License v3,
  `THIRD_PARTY_NOTICES.md`). The rules of
  the pattern selection were fitted to black-box measurements of
  Chromium 148 (`tools/probes/js-intl.json`); no source of ICU, ICU4X,
  any engine or browser was read. ADR 0027 section 10.
- `Intl` for all languages (ADR 0166, `crates/js/src/intl/`): ECMA-402
  (all sections), UTS #35 (numbers with compact patterns and plural ranges,
  dates with day periods and intervals, time zone names, locale display names,
  the canonical form of tags), UAX #29 and UTS #10. The libraries are the
  ICU4X crates (their API documentation); the data is CLDR, through
  `rhoella-cldr`. The results were fitted to black-box measurements in
  Chrome 159; no source of ICU, a browser or an engine was read.
- Unicode (M7 feature 5d, `js-text/src/unicode/case.rs`, `normalize.rs`,
  `collate.rs`, `tools/swbtools/js_case_tables.py`, `js_norm_tables.py`),
  written from the Unicode Standard 17.0 and no library read: chapter 3
  (§3.13 Default Case Conversion with the context `Final_Sigma`, Table
  3-17; §3.12 the conjoining Jamo behavior, the Hangul syllable
  algorithms), UAX #15 "Unicode Normalization Forms" (decomposition,
  canonical ordering, canonical composition, the quick check of §9.1),
  UTS #10 (the order of the classes in the default collation table, as a
  description only), and ECMA-262 §22.1.3.12, §22.1.3.15, §22.1.3.28 to
  §22.1.3.31. The data are files of the Unicode Character Database
  17.0.0 (https://www.unicode.org/Public/17.0.0/ucd/: `UnicodeData.txt`,
  `SpecialCasing.txt`, `CaseFolding.txt`, `DerivedCoreProperties.txt`,
  `DerivedNormalizationProps.txt`) in the generated tables, and a sample
  of `NormalizationTest.txt` as test data (Unicode License v3; see
  `THIRD_PARTY_NOTICES.md`). The order of `localeCompare` (four levels
  on the canonical decomposition, the ASCII punctuation order, the order
  of the marks U+0300 to U+036F) is swb's own, measured against Chromium
  148 (`tools/probes/js-unicode.json`).
- Unicode property sets of regular expressions (M7 feature 8c,
  `js-text/src/unicode/property_sets.rs`, `tools/swbtools/js_property_sets.py`),
  written from ECMA-262 §22.2.2.9 (`CompileToCharSet`), UAX #44 (the
  format of the data files) and UTS #51 (the emoji sequence files). The
  data are files of the Unicode Character Database 17.0.0
  (https://www.unicode.org/Public/17.0.0/ucd/: `DerivedGeneralCategory.txt`,
  `Scripts.txt`, `ScriptExtensions.txt`, `PropList.txt`,
  `DerivedCoreProperties.txt`, `DerivedNormalizationProps.txt`,
  `DerivedBinaryProperties.txt`, `emoji/emoji-data.txt`) and of the emoji
  data 17.0.0 (https://www.unicode.org/Public/17.0.0/emoji/:
  `emoji-sequences.txt`, `emoji-zwj-sequences.txt`) in the generated
  table (Unicode License v3; see `THIRD_PARTY_NOTICES.md`). No library
  was read; test262's generated property tests and Chromium 148 probes
  checked the result.
- Chrome's autoplay policy (developer.chrome.com, "Autoplay policy in
  Chrome", documentation, not source) — the rules that M14 step 1 states in
  `docs/media-diagnosis.md` section 4 (muted autoplay, user activation,
  Media Engagement Index, `allow="autoplay"`); the behavior itself was
  measured in Chromium 148 (`tools/probes/media-autoplay.json`).
- FFmpeg's test sources (`testsrc2`, `sine`) and its command line
  (ffmpeg.org documentation) — the test media of `fixtures/media/`
  (`tools/media/generate.py`); the files contain generated test patterns
  only. The three real media files of `fixtures/js/media/` are local and
  not distributed (the Wikimedia file is CC BY-SA 4.0, author DecafPotato).

## Projects

- swb-macos (MIT; https://github.com/emanuelblagonic/swb-macos), Emanuel
  Blagonic's fork of swb: the macOS port and features in shared code.
  Since M25, swb takes features from the fork's commit
  `71049cec3e36f46e1d2f7dd7412c94b52e249ce0` (the fork's later commits
  are not used): its code is adapted to swb's rules, and every expected
  value of its tests is measured again in Chromium 148 (the fork measured
  Chrome 159 on macOS). The commit message of each step names the fork's
  files that it uses. The author is in [CONTRIBUTORS.md](../CONTRIBUTORS.md).
- re_rav1d 0.1.3 (BSD-2-Clause, with a part derived from `dav1d-rs`, MIT;
  https://crates.io/crates/re_rav1d), a Rust port of dav1d (BSD-2-Clause,
  VideoLAN) — a dependency of `swb-paint` (ADR 0055) and `swb-media` (ADR
  0207): the AV1 decoder of AVIF images and video. Read: `Cargo.toml` (features, licenses, dependencies), the
  README and the safe API (`re_rav1d::dav1d`: `Settings`, `Decoder`,
  `Picture`); the size of the unsafe parts was counted. No code is copied
  into swb. The files in `crates/paint/tests/data/avif/` are the output of
  FFmpeg (libaom) and ImageMagick (libheif, libaom) encoders on swb's own
  test images (`base.png`, `blocks.png`, `edges.png`); they hold no part of
  another work.
- FFmpeg 9.0.2 (LGPL-2.1-or-later; https://ffmpeg.org/) — a dependency
  of builds with the `media` feature (ADR 0047). Read for the C boundary:
  the public headers and their API documentation (`libavformat/avformat.h`,
  `avio.h`, `libavcodec/avcodec.h`, `libswscale/swscale.h`,
  `libswresample/swresample.h`, `libavutil/`), `configure --help` and its
  component lists, `LICENSE.md`. No FFmpeg code is copied into swb. M14
  feature 3 started from the spike's boundary (written for swb, ADR 0047)
  and read the installed headers of the build again (`avcodec.h`:
  `max_pixels`; `pixdesc.h`, `channel_layout.h`, `mem.h`); the license
  text `licenses/LGPL-2.1.txt` is FFmpeg's `COPYING.LGPLv2.1`, unchanged.
  M15 step 2 (ADR 0048) used the API documentation of `av_new_packet`,
  `av_packet_new_side_data` with `AV_PKT_DATA_NEW_EXTRADATA`,
  `AVCodecContext.extradata` and `AV_INPUT_BUFFER_PADDING_SIZE` in the
  installed headers for its spike, and the system's `ffprobe` 7.1.5 as a
  reference for the frame tables.
- PipeWire 1.4.2 (MIT; https://pipewire.org/) — the audio output of media
  builds (ADR 0047 section 8). Read: the headers and API documentation of
  `pipewire/stream.h`, `pipewire/thread-loop.h`, `pipewire/version.h` and
  `spa/param/audio/format-utils.h`. No code copied.
- test262 (BSD-3-Clause, Ecma International), commit 2e0a567
  (2026-10-08) — the conformance tests of the JavaScript engine. A
  separate checkout in `out/test262`, not copied into the repository;
  the runner in `js/src/test262/` follows the frontmatter rules of its
  `INTERPRETING.md` and loads its harness files `assert.js` and
  `sta.js`.
- The web platform tests (BSD-3-Clause, web-platform-tests contributors),
  commit 9d4b343 (2026-12-16) — tests of workers, streams, bodies and
  `crypto.subtle` (M22). A separate checkout in `out/wpt`, not copied into
  the repository; `tools/swbtools/wpt.py` makes the pages of the
  `.any.js` files in the form that the project's documentation describes
  and loads its `testharness.js`.
- Anubis 1.28.2 (MIT, Xe Iaso) — the challenge of git.kernel.org (M22). Its
  page scripts were read to find which APIs they use. No code copied.

- `wuff` (MIT, Nico Burns; a port of Google's woff2 decoder, MIT) — a
  dependency for WOFF and WOFF2 decoding; its source was read for the
  robustness audit of ADR 0022. No code copied.

- Chromium / Blink (BSD-3-Clause, parts LGPL) — font selection and
  fallback rules, so that swb picks the same fonts as Chromium on Linux
  (`text` crate, ADR 0006). Files read: Blink `font_cache_skia.cc`,
  `font_cache_linux.cc`, `alternate_font_family.h`,
  `font_platform_data.cc`; Chromium `ui/gfx/font_fallback_linux.cc`,
  `ui/gfx/linux/fontconfig_util.cc`. Also Blink's rounding of font metrics
  on Linux (`SimpleFontData`) and the `vertical-align: sub/super` offsets
  (`layout` crate). No code copied.
- Chromium / Blink LayoutNG table layout (BSD-3-Clause): in
  `third_party/blink/renderer/core/layout/table/`:
  `table_layout_utils.cc/.h`, `table_layout_algorithm.cc`,
  `table_layout_algorithm_types.cc/.h`,
  `table_section_layout_algorithm.cc`, `table_row_layout_algorithm.cc`,
  `table_borders.cc/.h`, `table_node.cc`, `layout_table_cell.cc/.h`,
  `layout_table_column_visitor.h`; in `core/layout/`: `length_utils.cc`
  (table width, auto margins, replaced contributions),
  `block_layout_algorithm.cc` (the `-webkit-` text-align offset, baseline
  propagation), `block_layout_algorithm_utils.cc`, `layout_utils.cc`,
  `block_node.cc`, `inline/inline_box_state.cc/.h`,
  `inline/inline_layout_algorithm.cc`, `inline/logical_line_builder.cc`,
  `inline/inline_item.cc`, `inline/inline_node.cc/.h`,
  `inline/line_breaker.cc` (line height quirks); `core/paint/
  table_painters.cc` (collapsed borders). Read for the algorithms
  (`layout/src/table/`, ADR 0010). Parts of `layout/src/table/columns.rs`,
  `distribute.rs`, `rows.rs`, `cells.rs` and `layout.rs` are derived from
  `table_layout_utils.cc`, `table_layout_algorithm_types.cc/.h` and
  `table_layout_algorithm.cc`; see `THIRD_PARTY_NOTICES.md`.
- Chromium / Blink LayoutNG grid layout (BSD-3-Clause): in
  `third_party/blink/renderer/core/layout/grid/`:
  `grid_layout_algorithm.cc`, `grid_track_sizing_algorithm.cc`,
  `grid_track_collection.cc`, `grid_placement.cc`,
  `grid_layout_utils.cc`, `grid_item.cc`, `grid_baseline_accumulator.h`;
  `core/css/properties/css_parsing_utils.cc`. Read for the ranges and
  sets of tracks, the distribution of extra space, the automatic
  repetitions, the minimum contribution, item alignment, the
  auto-placement cursors, grid baselines, grid value parsing and limits
  (`kGridMaxTracks`), and `TableNode::AllowColumnPercentages`
  (`layout/src/grid/`, `style/src/parse/grid.rs`, ADR 0017). Parts of
  `layout/src/grid/sizing.rs` and of `auto_repetitions` in
  `layout/src/grid/mod.rs` are derived from
  `grid_track_sizing_algorithm.cc/.h` and `grid_layout_utils.cc`; see
  `THIRD_PARTY_NOTICES.md`.
- Chromium / Blink, style: `html.css` and `quirks.css` (user-agent
  defaults, compared with the HTML spec; LGPL-2), `font_size_functions.cc`
  (font size keyword tables; LGPL-2), `font_builder.cc`
  (`CheckForGenericFamilyChange`, the monospace size rule),
  `style_builder_converter.cc` (font size absoluteness), and LayoutNG's
  `CalculateLeadingSpace` (half-leading rounding). Chrome's default font
  settings (`locale_settings_linux.grd`), checked against Chromium 148.
  Until 2026-10-07, the font size keyword tables
  (`style/src/values/keywords.rs`) and the form control, ruby and
  frameset rules of `style/src/ua.css` restated data from `html.css` and
  `font_size_functions.cc`. Data derived from LGPL files is not allowed
  (ADR 0003), so they now use the HTML Standard and values measured in
  Chromium 148 (`swbtools measure`). No code copied.
- Chromium 148, measured with Playwright (behavior, no code read): the
  focus ring of `outline-style: auto` (two rings, offsets, radii), the
  selection colors, `a:any-link:focus-visible { outline-offset: 1px }` in
  `html.css`, the 4 px drag threshold, 40 px arrow-key scrolling and the
  87.5% page step; the scrollable overflow of scroll containers
  (`scrollWidth`, `scrollHeight`), scroll chaining of the wheel and keys,
  scroll into view of nested containers, whole-pixel scroll offsets;
  responsive image selection (candidate order and choice for the device
  pixel ratio, `w` densities, `sizes` with `auto` and negative `calc()`,
  `<source type>` matching, a `<source>` with both a `media` that does
  not match and an unsupported `type`, the dimensions of a selected
  `<source>`, density-corrected sizes); with `swbtools measure`
  (docs/testing.md): the font families whose text fields use the width
  of `0`, the font size keyword tables, the computed styles of form
  controls, ruby and frameset elements, and the `<source>` checks; line
  break opportunities for `word-break: normal | break-all | keep-all`
  and `hyphens: none` (`text/src/linebreak.rs`, written from these
  measurements and UAX #14 only; `swbtools linebreaks`); web fonts:
  supported `format()` and `tech()` values, descriptor validity, which
  faces load for text and line boxes, composite font order, variation
  axis values and the rules for synthetic bold and oblique
  (`tools/probes/web-fonts.json`, ADR 0022); web fonts, part 2: which
  names `local()` matches (full name and PostScript name, ignoring case
  and spaces), how the metric descriptors scale and override the line
  box (overrides are ratios of the adjusted size), the order of the axis
  values (matching, `@font-face` descriptor, property), the serialization
  and the validity of the two settings properties, which of them the
  `font` shorthand resets, and that synthetic bold ignores
  `font-variation-settings` (`tools/probes/web-fonts-2.json`, ADR 0022);
  inline SVG: the sizes of the outer `<svg>` from its `width`, `height`
  and `viewBox` (presentation attributes, natural size, invalid values),
  its baseline and flex behaviour, the content-box clip, presentation
  attribute precedence, `currentColor` inheritance, `url()` paints
  without fallback, fill, stroke, dash, opacity and transform results by
  their ink; part 2: the boxes of `g`, shapes and `use` (fill bounding
  box, degenerate shapes, empty groups, `display: none`), which clip
  references and shapes count, the clip units, transforms and fill rule,
  cycles and invalid references, which pixels the hit test finds, the
  link cursor of SVG `a`, and the values of `shape-rendering` that turn
  anti-aliasing off (`tools/probes/inline-svg.json`, ADR 0023).
  Blink's design names (`ScrollableOverflowCalculator`,
  `ScrollManager::LogicalScroll`, `ScrollRectToVisible`) from
  recollection.
- Chromium / Blink, forms (`layout_text_control.cc` and `LayoutMenuList`
  and its successors are LGPL-2; `ui/native_theme/` is BSD-3-Clause),
  from recollection and confirmed by measurements with Chromium 148: text
  field widths (`layout_text_control.cc`: `GetAvgCharWidth`,
  `HasValidAvgCharWidth`, `PreferredContentLogicalWidth`), select option
  widths and optgroup indentation (`LayoutMenuList::UpdateOptionsWidth`),
  the check mark of `NativeThemeBase::PaintCheckbox`, label activation
  (`HTMLLabelElement::DefaultEventHandler`) and line breaks in pasted
  text (`TextFieldInputType`). The list of families whose text fields use
  the width of `0` (`layout/src/control.rs`) comes from a measurement
  (`swbtools measure text-field-families`, 2026-10-07), not from
  `layout_text_control.cc`. The check mark in `paint/src/control.rs` is
  derived from `ui/native_theme/native_theme_base.cc`; see
  `THIRD_PARTY_NOTICES.md`. No other code copied.
- Chromium (BSD-3-Clause), cookies: `net/cookies/cookie_monster.cc`
  (limits of 180/150 cookies per domain and 3300/3000 in total, LRU
  eviction), `net/cookies/cookie_util.cc` (`GetCookieDomainWithString`:
  the `Domain` attribute rule; `ComputeSameSiteContext`: the same-site
  contexts), `registry_controlled_domains` (unknown registries have no
  registrable domain). No code copied.
- usvg, resvg, svgtypes, simplecss, roxmltree, kurbo (Apache-2.0 OR MIT,
  MIT) — their source was read to mirror their behaviour in the SVG
  limits (`paint/src/svg/`): usvg's size resolution, viewBox transform,
  id and href resolution, caching and recursion; simplecss's selector
  matching; roxmltree's entity limits; kurbo's arc subdivision count.
  No code copied.
- Chromium / Blink (BSD-3-Clause), text layout and shaping (M3), read at
  `main` before the owner's rule of 2026-10-07 (ADR 0021):
  `core/layout/inline/line_breaker.cc/.h` (break rules at element
  boundaries, the `overflow-wrap` retry, the fit tolerance),
  `core/layout/inline/inline_node.cc` (where shaping stops at inline box
  edges, the shaping context),
  `platform/fonts/shaping/shaping_line_breaker.cc` and `shape_result.cc`
  (snapped widths); the synthesis of small capitals and the font size
  rules from recollection. Each rule was then measured in Chromium 148,
  and the code cites the measurements (`layout/src/inline/breaks.rs`,
  `overflow.rs`, `caps.rs`, `shaping.rs`; `text/src/shape.rs`). A first
  line breaker, written after reading Blink's `text_break_iterator.cc`
  (LGPL) and `character_property_data_generator.cc`, was discarded before
  it was committed; `text/src/linebreak.rs` was written in a clean room
  from UAX #14 and measurements (ADR 0021).
- Chromium / Blink LayoutNG floats (BSD-3-Clause), from recollection and
  confirmed by measurements with Chromium 148: the exclusion space and
  layout opportunities, `BlockLayoutAlgorithm::HandleFloat`,
  `NextBorderEdge`, `HandleNewFormattingContext` (margins next to
  floats, `abort_if_cleared`), `HasClearancePastAdjoiningFloats` and the
  forced BFC block offset, `InlineLayoutAlgorithm::Layout`,
  `LineBreaker::HandleFloat`, `ShouldWrapLine`,
  `IsEqualToAvailableFloatInlineSize`, `ComputeMinMaxSizes` with floats
  (`layout/src/floats.rs`, ADR 0015). swb's exclusion space is its own
  model (two step functions in a sorted list of segments), not Chromium's
  shelves. `try_opportunity` in `layout/src/block.rs` is derived from
  `HandleNewFormattingContext`, and `blocks_content_sizes` in
  `layout/src/intrinsic.rs` from `ComputeMinMaxSizes`
  (`core/layout/block_layout_algorithm.cc`); see
  `THIRD_PARTY_NOTICES.md`.
- Chromium / Blink (BSD-3-Clause), counters:
  `core/css/counters_attachment_context.cc/.h` and
  `core/html/list_item_ordinal.cc/.h`, read for the counter scope,
  `list-item` counter and ordinal value rules (`style/src/counters.rs`);
  the rules were measured in Chromium 148 (the unit tests are generated
  from its output). No code copied.
- Chromium / Blink (BSD-3-Clause), positioning, from recollection and
  confirmed by measurements with Chromium 148: static positions in
  inline content (`InlineLayoutAlgorithm::PlaceOutOfFlowObjects`,
  `IsOriginalDisplayInlineType`), inline containing blocks, sticky
  offsets with shifting sticky ancestors
  (`StickyPositionScrollingConstraints`), `clip` on fixed descendants
  (`CssClipFixedPosition`) (`layout/src/positioned.rs`, ADR 0016). The
  sticky offsets in `layout/src/positioned.rs` are derived from
  `core/page/scrolling/sticky_position_scrolling_constraints.cc`; see
  `THIRD_PARTY_NOTICES.md`.
- Servo (layout 2020, MPL-2.0) — the idea of keeping a fragment at the
  static position of a hoisted absolutely positioned box; swb replaces
  it with the laid-out fragment. No code copied for it.
- Servo (MPL-2.0) — `layout/src/collapsed_margin.rs` (`CollapsedMargin`,
  `BlockMargins`) is derived from Servo's `CollapsedMargin` and
  `CollapsedBlockMargins` (`components/layout/fragment_tree/fragment.rs`).
  This file is under the MPL-2.0; see `THIRD_PARTY_NOTICES.md`.
- Servo and Blink — the idea of an ancestor Bloom filter for selector
  matching (`SelectorFilter`), and right-to-left selector matching with
  limited backtracking, which all browser engines use. No code read for
  swb's implementation.
- Björn Ottosson, "A perceptual color space for image processing" — the
  OKLab matrices (`style` crate color conversion), and the sample
  conversion code in CSS Color 4.
- Skia (BSD-3-Clause) — metric selection and synthetic bold/oblique
  parameters (`text` crate). Files read: `SkFontConfigInterface_direct.cpp`,
  `SkFontHost_FreeType.cpp`, `SkScalerContext.cpp`, `SkTextFormatParams.h`.
  The metric-compatible family classes (`METRIC_COMPATIBLE` in
  `text/src/source/fontconfig.rs`) are derived from `GetFontEquivClass`
  in `SkFontConfigInterface_direct.cpp`, and the synthetic bold stroke
  widths (`fake_bold_scale` in `text/src/raster.rs`) from
  `SkTextFormatParams.h`; see `THIRD_PARTY_NOTICES.md`.

## JavaScript engine study (ADR 0025)

`analyst` sessions read these engines on 2026-10-09 and wrote the study
memos in `docs/js-study/`. The memos describe ideas in words and contain
no code. The "Sources" section of each memo lists the files that were
read and the literature. Sessions that design, implement or review swb's
JavaScript engine read only the memos, never the engine source.

- QuickJS (MIT, Fabrice Bellard, Charlie Gordon), commit 535a7c2
  (2026-09-29), including `doc/quickjs.texi` — memos 1 to 5.
- QuickJS-ng (MIT, Fabrice Bellard, Charlie Gordon, Ben Noordhuis, Saúl
  Ibarra Corretgé), commit c359cac (2026-10-09) — memos 1 to 5.
- MicroQuickJS (MIT, Fabrice Bellard, Charlie Gordon), commit 6d4d7eb
  (2026-09-26) — memos 1 to 5.
- MuJS (ISC, Artifex Software), commit aab59f2 (2026-10-06),
  https://codeberg.org/ccxvii/mujs — memos 1 to 5.
- Duktape (MIT, Duktape authors), commit 3afa016 (2026-09-05, 3.0
  development), source and the design notes in `doc/` — memos 1 to 5.

Literature used by the memos (details in each memo): Ierusalimschy, de
Figueiredo, Celes, "The Implementation of Lua 5.0"; Nystrom, Crafting
Interpreters; Shi, Gregg, Beatty, Ertl, "Virtual Machine Showdown"; the
Self papers on maps and polymorphic inline caches (Chambers, Ungar, Lee;
Hölzle, Chambers, Ungar); Brunthaler, "Inline Caching Meets Quickening";
Jones, Hosking, Moss, The Garbage Collection Handbook; Bacon and Rajan
(trial deletion); Hayes (ephemerons); Jonkers (sliding compaction);
Boehm, Atkinson, Plass (ropes); Steele and White, Burger and Dybvig, Gay,
Clinger, Loitsch, Adams (Ryū), Lemire (number conversion); Knuth TAOCP
vol. 2; Brent and Zimmermann, Modern Computer Arithmetic; Russ Cox's
regular expression articles; Davis, Servant, Lee (selective
memoization); RFC 9636 and the IANA time zone database documentation;
the V8 blog, the SpiderMonkey documentation and the WebKit blog
(articles and documentation, not source).

## Bundled data

- Liberation fonts 2.1.5 (Sans, Serif, Mono; Regular, Bold, Italic,
  BoldItalic) — SIL Open Font License 1.1 — `fixtures/fonts/`, test fonts.
- DejaVu Sans 2.37 (Regular, Bold) — Bitstream Vera license, DejaVu changes
  in the public domain — `fixtures/fonts/`, test fonts.

See `fixtures/fonts/README.md` for file details.

- Khronos WebGL conformance suite (Khronos Group; MIT; https://github.com/KhronosGroup/WebGL, commit
  39443210) — the test shaders of `sdk/tests/conformance2/glsl3` with the compile and link verdicts that
  Chromium gave them, in `crates/glsl/tests/data/khronos-glsl3.json` (M23 step 4a, ADR 0061 section 7): the
  reference of the shader checker's conformance score. The pages and the harness were read to find the end
  signal and the shader sources; the license text is kept in `KHRONOS-WEBGL-LICENSE.txt`. See
  `THIRD_PARTY_NOTICES.md`.

## Data in dependencies

- Public Suffix List (Public Suffix List project, Mozilla; **MPL-2.0**) —
  compiled into a table in the `psl` crate (the crate's hand-written code
  is `MIT OR Apache-2.0`; the table is the list, under MPL-2.0) —
  registrable domains for cookies and sites (`net/src/site.rs`). A
  one-off exception to the dependency policy, see ADR 0014 and
  `THIRD_PARTY_NOTICES.md`.
