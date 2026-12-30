# Automation protocol

swb can be driven by other programs: tests, the Python tools, and later a
developer inspector. This document is the protocol reference. The design and
its reasons are in [ADR 0008](adr/0008-automation-protocol.md).

## Starting the server

```
swb --headless --remote-port 0 [--replay DIR] [--test-fonts] [--size WxH] [--js] [URL]
swb --remote-port 9222 [URL]          # with a window
```

- `--js` (or `--javascript on`) starts the session with JavaScript on; the
  default is off. This is the `javascript` option of the session. See
  "The JavaScript setting" below.

- The server listens on 127.0.0.1 only. Port 0 picks a free port.
- swb prints the address on standard output, as the first line:
  `swb: automation server listening on ws://127.0.0.1:PORT/`.
- In headless mode, swb runs until a client sends `browser.close`. With a
  window, closing the window also ends it.
- The server rejects WebSocket handshakes that have an `Origin` header.
  Browsers always send one, so web pages cannot connect; the swb clients do
  not send one.
- There is no authentication: every local process that can connect to the
  port controls the browser. It can also read all cookies with
  `cookies.get`, including `HttpOnly` session cookies, and the values of
  password fields in plain text with `dom.value`. Do not start the
  server in a session that is logged in to accounts that matter, on a
  machine that other users share.
- Limits: at most 16 connections at the same time; a request message is at
  most 1 MiB (a larger one closes the connection with the close code 1009,
  without a response); the handshake must complete in 10 s.

## Messages

All messages are WebSocket text messages with one JSON object.

Request:

```json
{"id": 1, "method": "page.navigate", "params": {"url": "https://senko.net/"}}
```

- `id`: a number or a string. The response repeats it.
- `method`: `domain.verb`.
- `params`: an object. It can be omitted or null if the method has no
  parameters. Unknown parameters are ignored.

Response, success and error:

```json
{"id": 1, "result": {}}
{"id": 1, "error": {"code": -32602, "message": "missing field `url`"}}
```

Error codes:

| Code   | Meaning |
|--------|---------|
| -32700 | The message is not valid JSON (`id` is null). |
| -32600 | The message is not a valid request (`id` is null). |
| -32601 | The method does not exist. |
| -32602 | The parameters are not valid. |
| -32000 | The request failed: no document is loaded, the node does not exist, the node has no box, the screenshot is too large. |

A connection handles its requests in order: the server reads the next
request after it sent the response to the previous one. Several clients
can connect at the same time; all requests go to the same page, and a
waiting `page.waitForLoad`, `page.waitForIdle` or `page.evaluate` of a
promise on one connection does not delay the others (in real time; with
`--virtual-time` the last two run the event loop at once, for at most 30 s
of real time). The server runs
the page's event loop between requests, so timers fire while no request
waits too.
While a request waits, the server does not answer WebSocket pings on that
connection, so clients must not close the connection for a missing pong.
There are no events yet; use `page.waitForLoad` to wait for a load.

## Conventions

- Coordinates are CSS px. Points for input are in viewport coordinates (0,
  0 is the top left corner of the visible area). Boxes are in document
  coordinates, as painted: with the scroll offsets of scroll containers
  applied (as Chromium's `getClientRects` gives them); a transformed
  element gives the bounding box of its transformed border box, and fixed
  and sticky elements move with the scroll position of the page (as
  `getBoundingClientRect()` plus the scroll offset in browsers). Other
  boxes do not depend on the scroll position of the page.
- A rectangle is `[x, y, width, height]`.
- A node ID is an integer (the index of the node in swb's DOM arena). It is
  valid until the next navigation.
- Modifiers are a list of names: `Shift`, `Control` (or `Ctrl`), `Alt`,
  `Meta`.
- Keys are DOM `KeyboardEvent.key` values: one character (`"a"`, `" "`), or
  `Tab`, `Enter`, `Escape`, `Backspace`, `Delete`, `ArrowUp`, `ArrowDown`,
  `ArrowLeft`, `ArrowRight`, `PageUp`, `PageDown`, `Home`, `End`, `Insert`,
  `Pause`, `CapsLock`, `NumLock`, `ScrollLock`, `PrintScreen`, `F1` to `F12`
  (M19 step 4a; their `code`, `keyCode` and `which` are Chromium's, and they
  make no `keypress`). `Space` is accepted for `" "`.

## Methods

### page

| Method | Parameters | Result |
|--------|------------|--------|
| `page.navigate` | `url` (absolute URL) | `{}`. The load continues after the response; use `page.waitForLoad`. A URL with a fragment that equals the URL of the shown document apart from the fragment does not load (unless a load is in progress or the page shows an error): the page scrolls to the fragment, and `page.waitForLoad` returns at once. |
| `page.reload` | — | `{}` |
| `page.back`, `page.forward` | — | `{"navigated": bool}` |
| `page.stop` | — | `{}` |
| `page.waitForLoad` | `timeoutMs` (default 30000, at most 3600000) | `{"loaded": bool}`: false on timeout. Loaded means the document and all its resources (stylesheets, images, background images, fonts) are loaded. With JavaScript on, it means that the document's `load` event fired: that waits for the same resources and for the parse with its scripts (also those that scripts inserted before it); requests that scripts start after the `load` event do not count. A failed navigation counts as loaded: then `page.info` has `loadState` `failed`. |
| `page.waitForIdle` | `quietMs` (default 100), `timeoutMs` (default 30000, at most 3600000) | `{"idle": bool}`: false on timeout. Runs the page's event loop until nothing is loading and no task (timer) of the document is due within `quietMs` of page time. In real time the request waits while the loop runs the timers; with `--virtual-time` the loop runs at once and its clock jumps from timer to timer. A page with an interval shorter than `quietMs` is never idle. |
| `page.info` | — | see below |
| `page.setJavaScript` | `enabled` (boolean) | `{}`. Sets the JavaScript setting. It applies to the next document: the current document keeps the value it was created with, and a reload or a navigation applies the change. See "The JavaScript setting". |
| `page.setAnimations` | `enabled` (boolean) | `{}`. Turns CSS animations and transitions on or off (ADR 0044 section 10; the command line's `--animations on\|off`; on by default). Like the JavaScript setting, it applies to the next document. Off, the `animation-*` and `transition-*` properties of every element compute to their initial values, as in the references of the comparisons with Chromium. |
| `page.setSmoothScrolling` | `enabled` (boolean) | `{}`. The wheel (`input.wheel`) and the scroll keys (`input.key`) scroll over some frames, as in a browser window: a key in 150 ms, a wheel notch in about 195 ms, and `scrollend` follows (ADR 0077). Off by default: they scroll at once (the window turns it on). A step or a `wait` runs the frames. The smooth scrolls of scripts (`scroll-behavior`, `behavior: "smooth"`) do not depend on it. |
| `page.evaluate` | `expression` (string), `timeoutMs` (default 30000, at most 3600000), optional `frameId` | `{"value": V}` or `{"error": "Name: message"}`. Evaluates the expression as a classic script in the global scope of the document (the value of the last expression statement, as Chromium's `Runtime.evaluate`). A promise is awaited through the event loop (its timers run meanwhile; other requests are answered) until it settles or `timeoutMs` passes (then the error is `Error: the promise did not settle in time`); the evaluation handles the rejection of its promise, so no `unhandledrejection` follows. V is the value as JSON: arrays and the enumerable own properties of objects (cycles and functions are `null`), `undefined` is `null`, and `NaN`, `Infinity` and `-Infinity` are `null` and `-0` is `0`, as in `JSON.stringify`; a lone surrogate in a string or key becomes U+FFFD. A thrown value or a rejected promise gives `error`. The call fails (code -32000) if the document has no scripts (JavaScript off). With `frameId`, it evaluates in the frame's document, in the runtime of its origin, which is made at this need; it fails the same way past the budgets of ADR 0031 section 11. |
| `page.frames` | — | `{"frames": [...]}`: the frames of the page in tree order, the top-level frame first (ADR 0031 section 10). Each has `frameId`, `parentId` (`null` for the top-level frame), `url` and `origin` of its document, `name` (the `name` attribute of its `iframe`; empty for the top-level frame), `nodeId` of the `iframe` element in the parent's document (`null` for the top-level frame) and `box`: the content box of the `iframe` in the parent's document coordinates, `[x, y, width, height]`, which is the frame's viewport (`null` for the top-level frame and for an `iframe` without a box). See "Frames". |
| `page.consoleMessages` | optional `frameId` | `{"messages": [{"level", "text", "frameId"}]}`: the console lines of the documents of the page in order (at most the last 1,000, each cut at 16 KiB; with a `frameId`, those of that frame). `level` is `log`, `info`, `warn`, `error` or `debug`; uncaught exceptions and unhandled promise rejections are `error` lines (`Uncaught TypeError: ...`, `Uncaught (in promise) ...`) unless a listener of the window's `error` or `unhandledrejection` event canceled the event. A new document starts with no messages. `frameId` is the frame of the document that logged the line, of any origin; the order is the order of writing across runtimes. With `frameId`, the messages of that frame's document. |
| `page.setViewport` | `width`, `height` (1 to 16384), `scale` (above 0, at most 8; default 1) | `{}`. For headless mode: with a window, the next resize of the window sets the viewport again. The values are the window at zoom 100 %: under a zoom Z the document gets the viewport divided by Z and the scale times Z (ADR 0063 section 1). |
| `page.zoom` | `step`: `"in"`, `"out"` or `"reset"` | `{"changed": bool, "zoom": Z}`. One step of page zoom on Chromium's steps (25 % to 500 %; `reset` is 100 %), as Ctrl+Plus, Ctrl+Minus and Ctrl+0 do (M24 step 3, ADR 0063). The zoom is kept for the host of the page: later documents of the same host name (any port) start at it. |
| `page.setZoom` | `zoom` (0.25 to 5; 1 is 100 %) | `{"changed": bool, "zoom": Z}`. Sets the zoom of the page and of its host to any value of the range, also between the steps. A value outside the range is an error (-32602). |
| `page.screenshot` | `fullPage` (default false) | `{"width", "height", "png"}`: `png` is base64. The size is in device pixels. A full-page screenshot is limited to 128 Mpx; as in Chromium, it shows the page from its top with the layout of the viewport; fixed and sticky boxes are where they are at the page's scroll offset, and scroll containers keep their offsets. |
| `page.scrollTo` | `x`, `y` | `{"scroll": {"x", "y"}}` (whole CSS px, clamped to the content, also on an axis with `overflow: hidden`; a viewport that snaps goes to the nearest snap position) |
| `page.scrollBy` | `dx`, `dy` | `{"scroll": {"x", "y"}}` |

`page.info` result:

```json
{
  "url": "https://senko.net/",
  "title": "Senko's corner of the Web",
  "loadState": "complete",
  "error": null,
  "scroll": {"x": 0.0, "y": 0.0},
  "viewport": {"width": 1280.0, "height": 800.0, "scale": 1.0},
  "zoom": 1.0,
  "contentSize": {"width": 1280.0, "height": 878.6},
  "canGoBack": false,
  "canGoForward": false,
  "focusedNode": null,
  "hoveredLink": null,
  "cursor": "default",
  "javascript": false,
  "documentJavascript": false,
  "frames": 0,
  "flushes": {
    "style": 1, "styleMs": 0.08, "layout": 1, "layoutMs": 0.41,
    "forcedStyle": 0, "forcedStyleMs": 0.0,
    "forcedLayout": 0, "forcedLayoutMs": 0.0,
    "elementStyle": 0, "elementStyleMs": 0.0,
    "stylist": 1, "stylistMs": 0.05, "sheetChanges": 0,
    "containerPasses": 0, "containerPassLimits": 0
  }
}
```

- `loadState`: `idle`, `loadingDocument`, `loadingResources`, `complete` or
  `failed` (the page shows an error document; `error` has the reason).
- `url`: while a navigation is pending, its URL.
- `viewport`: what the document sees: the window at zoom 100 % divided
  by `zoom`, and the scale times `zoom` (`devicePixelRatio`).
- `zoom`: the page zoom (1 is 100 %; `page.zoom`, ADR 0063).
- `cursor`: the CSS cursor keyword for the last pointer position.
- `javascript`: the JavaScript setting (what the next document gets).
- `documentJavascript`: the value that the current document was created
  with (its scripting flag).
- `frames`: the number of frames of the page besides the top-level one
  (the `iframe` elements that have a frame, at any depth; ADR 0031). The
  load state counts their loads: `loadingResources` lasts until the frames
  that the document had before its `load` have loaded.
- `flushes`: the style and layout runs of the current document, as
  counts and milliseconds (ADR 0028 section 9). `style` and `layout`
  count all full runs; `forcedStyle` and `forcedLayout` count the runs
  that a script query caused; `elementStyle` counts the computations of
  the style of one element and its ancestors (for example for `focus()`
  after a DOM change); `stylist` counts the builds of the rule index of
  the style sheets; `sheetChanges` counts the changes of style sheets by
  scripts (CSSOM `insertRule`, `deleteRule` and the other changes of
  rules, M9 feature 6); `containerPasses` counts the extra style and layout
  runs of container queries and `containerPassLimits` the layout flushes that
  stopped at their bound (ADR 0038 section 4).

### Frames

The frames of a page (`iframe` elements with a document; ADR 0031) have
IDs. `page.frames` lists them. The top-level frame has `frameId` 0 and is
the default of every method; a destroyed frame's ID is an error
(code -32000), never another frame. Node IDs are those of the frame's own
document, so a node needs its `frameId`.

These methods take an optional `frameId` in their parameters and then act
on that frame's document, with the viewport, the scroll offsets, the focus
and the coordinates of the frame: `dom.querySelectorAll`,
`dom.querySelector`, `dom.text`, `dom.outerHtml`, `dom.attributes`,
`dom.value`, `dom.box`, `dom.boxes` (the box dump of the frame's document;
`url` is the frame's), `dom.scrollInfo`, `dom.scrollTo`,
`page.evaluate`, `page.consoleMessages`, and the input methods that take a
node or a point: `input.click`, `input.mouseMove`, `input.mouseDown` and
`input.mouseUp`. For these four, `nodeId` is a node of the frame's
document and `x`, `y` are in the frame's viewport; the call sends the input
to the page at the point in the page's viewport (the corner of the frame's
content box and the point; the transforms of the `iframe` elements are not
followed), so the page hit-tests and routes it as for a user: an `iframe`
above the frame, or a transform, can send it elsewhere. Without `frameId`,
a point or a node of the page's own document, and `x`, `y` over the content
of a frame, reach that frame's document as a user's pointer does. The other
methods fail with code -32602 if they get a `frameId`.

`page.evaluate` with a `frameId` runs in the frame's document, in the script
runtime of its origin, which is made at this need: the document gets its realm
if it has none, and a promise is awaited for at most the blocking limit of the
call. A frame past the budgets of realms or runtimes (ADR 0031 section 11) has no
scripts: the call fails with code -32000. `page.consoleMessages` gives the
messages of all documents of the page, of all runtimes, in the order of writing,
each with its `frameId`; with a `frameId`, those of that frame.

`Page::has_script_runtime`, `script_heap_size` and `script_runtime_mut` of the Rust
API mean the top-level document's runtime; `Page::script_heap_total`,
`runtime_count` and `set_agent_limits` cover all runtimes of the page.

`page.info.focusedNode` is the focused element of the page's own document.
When a frame holds the focus, it is `null` and the focus is the frame's (the
page's `document.activeElement` is the `iframe`).

### The JavaScript setting

JavaScript is off by default ([ADR 0025](adr/0025-javascript-approach.md),
[ADR 0028](adr/0028-javascript-in-the-browser.md) section 15). The setting
is a property of the session: `--js` on the command line sets it at the
start, `page.setJavaScript` changes it, `page.info` reports it. A change
applies to the next document, not to the one that is shown; a reload (or
any navigation) applies it. `page.info.documentJavascript` tells what the
shown document has.

With JavaScript on, the document has the scripting flag: the HTML parser
reads `<noscript>` in `head` and `body` as raw text (so `dom.querySelector`
does not find elements inside it, and nothing in it loads); `@media
(scripting)` matches; a `<video>` shows controls only with the `controls`
attribute; `<canvas>` is a replaced element that paints nothing. The
document gets a script runtime: its classic scripts run during the parse,
at their place in the document (ADR 0028 section 8), and events and timers
work. `page.evaluate` and `page.consoleMessages` work. In the GUI, the toolbar
button "JS" and Ctrl+Shift+J flip the setting, and `page.setJavaScript`
works the same. A page whose thread has too small a stack for scripts
keeps JavaScript off whatever sets it: the GUI's page runs on the main
thread, so if the stack limit of the process is below 8 MiB (`ulimit
-s`), `page.setJavaScript true` and the toggle leave it off (the headless
runner and server run the page on a thread with a 16 MiB stack). On macOS
the `swb` executable sets the size of the main thread's stack (16 MiB), and
`ulimit -s` has no effect.

### dom

A `nodeId` stays valid as long as its node exists. A node that left the document and that
no script can reach goes after some time ([ADR 0196](adr/0196-memory-of-removed-nodes.md));
its id is then an unknown node, and never names another one. Clients do not compare ids or
derive an order from them.

| Method | Parameters | Result |
|--------|------------|--------|
| `dom.querySelectorAll` | `selector` | `{"nodeIds": [...]}` in tree order (as `querySelectorAll`). Selectors with a pseudo-element match nothing. |
| `dom.querySelector` | `selector` | `{"nodeId": n}` or `{"nodeId": null}` |
| `dom.text` | `nodeId` | `{"text"}`: the rendered text, as `innerText` (collapsed white space, line breaks between blocks) |
| `dom.outerHtml` | `nodeId` | `{"html"}` (HTML serialization) |
| `dom.attributes` | `nodeId` | `{"attributes": {"name": "value", ...}}` |
| `dom.box` | `nodeId` | `{"rect": [x, y, w, h]}` (the union of the element's border boxes) or `{"rect": null}` |
| `dom.value` | `nodeId` | `{"value", "checked"}`: the current value of a form control (as the `value` IDL attribute; for a select, the value of its first selected option), and the checkedness of a checkbox or radio button or the selectedness of an option. `null` where it does not apply. The value of a password field is returned in plain text. |
| `dom.boxes` | — | the box dump of all elements (format: [testing.md](testing.md), "Box dump") |
| `dom.scrollInfo` | `nodeId` | the scroll state of the element (below), or `null` if it has no box |
| `dom.scrollTo` | `nodeId`, `x`, `y` | Scrolls the element to the offset, clamped to its range, as the DOM's `scrollTo` does (also with `overflow: hidden`). The element that scrolls the page (below) scrolls the page. Other elements that are not scroll containers do not scroll. A scroll container that snaps (`scroll-snap-type`) goes to the snap position nearest to the offset and stays there at the next layouts, as the script call does; the returned state has the snap position. Returns the scroll state; error -32000 if the element has no box. |

`:hover`, `:focus` and the other state pseudo-classes in selectors match
the current state of the page.

Scroll state. For scroll containers and the element that scrolls the
page, these are the values of the DOM properties `scrollLeft`,
`scrollTop`, `scrollWidth`, `scrollHeight`, `clientWidth` and
`clientHeight`, not rounded (scroll offsets are whole CSS px, as in
Chromium; the sizes can have fractions). For other elements they differ
from the DOM (see `scrollable` below):

```json
{
  "scroll": {"x": 0.0, "y": 40.0},
  "scrollWidth": 200.0,
  "scrollHeight": 300.0,
  "clientWidth": 200.0,
  "clientHeight": 100.0,
  "scrollable": true
}
```

- `scrollWidth`, `scrollHeight`: the size of the scrollable overflow
  rectangle, at least the scrollport. `clientWidth`, `clientHeight`: the
  padding box (scrollbars take no space).
- The element that scrolls the page (`document.scrollingElement`): the
  root element; in quirks mode the body, if it is not a scroll container
  (the root element then does not scroll). For it, `scroll` is the page's
  scroll position, `scrollWidth` and `scrollHeight` are the content size,
  and `clientWidth` and `clientHeight` are the viewport size. The body in
  quirks mode also has the viewport size as `clientWidth` and
  `clientHeight` when it is a scroll container (CSSOM View).
- `scrollable`: true for scroll containers (`overflow` `auto`, `scroll`
  or `hidden`) and the element that scrolls the page. For other elements,
  the offset is zero and both sizes are the padding box (the DOM gives
  the overflow extent as `scrollWidth` and `scrollHeight`, and 0 for
  inline elements).
- With `overflow: hidden` on the root (or the body, if the root's is
  `visible`), `dom.scrollTo`, `page.scrollTo` and `page.scrollBy` scroll
  the page as in Chromium, and `contentSize` is the size of the content;
  `input.wheel` and the keys do not scroll the page on that axis.

### input

With a window on macOS, a click on a drop-down select, a click on a file input and a
dialog of a script open a menu or a panel of the system. The server answers nothing until
somebody closes it. Without a window (`--headless`) none of them opens.

The modifier keys `Shift`, `Control`, `Alt` and `Meta` (also `ShiftLeft`, `ShiftRight`, and so on; M23 step 7a) are keys of `input.key`, `input.keyDown` and `input.keyUp`: the page gets `keydown` and `keyup` for them (`key` `Shift`, `code` `ShiftLeft` or `ShiftRight`, `location` 1 or 2, `keyCode` 16, 17, 18, 91 and 92), no `keypress`, and no default action. A modifier that went down with `input.keyDown` stays held until `input.keyUp`: the later keys, clicks and typing carry its flag (`shiftKey`), as in Playwright, and a second `input.keyDown` of a held modifier key has `repeat` true. The `modifiers` parameter of `input.key` and `input.click` presses those keys first (with their events) and releases them after the input, in reverse order. Shift alone makes the keyboard the modality of `:focus-visible`; Control, Alt and Meta alone do not (measured in Chromium 148).

| Method | Parameters | Result |
|--------|------------|--------|
| `input.mouseMove` | point | `{}` |
| `input.mouseDown` | point, `button`, `clickCount` (default 1), `modifiers` | `{}` |
| `input.mouseUp` | point, `button` | `{}` |
| `input.click` | point, `button`, `clickCount` (1 to 3), `modifiers` | `{}`. For `clickCount` n, presses and releases n times with click counts 1 to n. |
| `input.wheel` | `x`, `y`, `dx`, `dy` | `{"scrolled": bool}`. A mouse wheel event at the point (viewport coordinates): scrolls by (`dx`, `dy`) CSS px the innermost scroll container under the point that can scroll in that direction, else the next one in its scroll chain, else the page (positive values scroll down and right). Over the content of a frame the chain starts in the frame's document, goes through the frame's viewport (not for an `iframe` with `scrolling=no`) and continues in the parent from the `iframe`; a wheel that reaches the end of the frame does not move the parent in the same event. |
| `input.key` | `key`, `modifiers` | `{"handled": bool}`. Presses and releases the key. With JavaScript on, the page gets `keydown`, then `keypress` for a printable key or Enter, then `keyup`, at the focused element (the body without one); a listener that cancels `keydown` or `keypress` stops the default action. |
| `input.keyDown` | `key`, `modifiers` | `{"handled": bool}`. Presses the key and does not release it (Playwright's `keyboard.down`; M18 step 5, for a game that steers while a key is held). The page gets `keydown` (and `keypress` for a printable key or Enter). A second `keyDown` of a held key sends another `keydown` with `repeat` false (Playwright sets `repeat`). |
| `input.keyUp` | `key`, `modifiers` | `{}`. Releases the key (`keyboard.up`): the page gets `keyup`. |
| `input.type` | `text` | `{}`. Types the text into the focused text field, text area or editable content, as key presses would (`maxlength` applies). A line break presses Enter (a new line in a text area, implicit submission in a text field); a tab presses Tab (the focus moves to the next element, and typing goes on there). Typing stops when Enter starts a navigation or, with JavaScript off, when the focus leaves editable fields. Error -32000 if no editable field has the focus and JavaScript is off. With JavaScript on, each character of the US keyboard layout is a key press with `keydown`, `keypress`, `beforeinput`, `input` and `keyup` (as Playwright's `keyboard.type`), sent to the focused element or the body even if it is not editable, and typing goes on when the target stops being editable; a character that is not on the US layout is inserted as text without key events, and only into an editable field. |
| `input.browserKey` | `key`, `modifiers`, `action` (`press`, `down` or `up`; default `press`), `repeat` (optional), `numLock` (default true) | `{"handled": bool, "zoom": Z}`. A key as the GUI sends it, with the browser's keys after the page (M24 step 3): `press` is `input.key`, `down` and `up` are `input.keyDown` and `input.keyUp`. With Control (no Alt, no Meta), `=`, `+`, `-` and `0` and the numpad's `+`, `-` and `0` (Num Lock on) zoom in, zoom out and reset, unless a listener cancels the `keydown`; a `keydown` with `repeat` true does not zoom, and these keys give no `keypress` (ADR 0063 section 2). `key` is a DOM key value as for `input.key`, or a numpad key by its `code`: `Numpad0` to `Numpad9`, `NumpadAdd`, `NumpadSubtract`, `NumpadMultiply`, `NumpadDivide`, `NumpadDecimal`, `NumpadEnter` (`location` 3; `numLock` decides the `key` of the digits and the decimal point). `handled`: the page cancelled the key or the key is a zoom key. |
| `input.zoomWheel` | `x`, `y`, `notches` | `{"handled": bool, "zoom": Z}`. A wheel turn with Control held at the point (viewport coordinates): negative `notches` turn up and zoom in. The page gets a `wheel` event with `ctrlKey` and `deltaY` = 120 × `notches` / Z; if a non-passive listener cancels it, the zoom stays; else the zoom takes one step per whole notch (fractions add up across calls; at most the steps to the end of the list), and nothing scrolls. Hold Control with `input.keyDown` for its `keydown` and `keyup`. |
| `input.pointerMotion` | `dx`, `dy` | `{"changed": bool, "locked": bool}`. The relative motion of the mouse while the pointer is locked (M23 step 7a: `pointermove` and `mousemove` at the locked element, with `movementX` and `movementY`; no motion without a lock; `changed`: the listeners changed the page). The headless host grants every `requestPointerLock()` at once, as headless Chromium does. |
| `input.type` | `text` | `{}`. Types the text into the focused text field or text area, as key presses would (`maxlength` applies). A line break presses Enter (a new line in a text area, implicit submission in a text field); a tab presses Tab (the focus moves to the next element, and typing goes on there). Typing stops when Enter starts a navigation or, with JavaScript off, when the focus leaves editable fields. Error -32000 if no editable field has the focus and JavaScript is off. With JavaScript on, each character of the US keyboard layout is a key press with `keydown`, `keypress`, `beforeinput`, `input` and `keyup` (as Playwright's `keyboard.type`), sent to the focused element or the body even if it is not editable, and typing goes on when the target stops being editable; a character that is not on the US layout is inserted as text without key events, and only into an editable field. |
| `input.ime` | `step` (`set`, `commit` or `cancel`), `text` | `{"handled": bool}`. A step of an input method or a dead key (M27 step 6, ADR 0073 section 12): `set` makes `text` the text that is being composed (it starts the composition if none runs), `commit` ends the composition with `text` (without a composition it types the text), `cancel` ends it without text. Editable content gets `compositionstart`, `compositionupdate`, `beforeinput`, `input` and `compositionend` as in Chromium 148; a text control shows the text with an underline and gets the result at the end. `handled` is false if nothing editable has the focus. Error -32602 for another `step`. |
| `clipboard.get` | none | `{"text": string, "html": string or null}`. What a paste reads now. Headless runs have a clipboard of the page in memory (it starts empty, and Ctrl+C, Ctrl+X and `execCommand("copy")` write it); in a window with `--remote-port` it is the system clipboard, so it also holds what other programs copied. |
| `clipboard.set` | `text` (optional), `html` (optional) | `{}`. Replaces what the clipboard has, so that the next Ctrl+V or `input.key` `Control+v` pastes it. Headless: the clipboard of the page in memory, which no other run sees. In a window with `--remote-port`: the system clipboard (it changes what the owner's other programs paste). |

- A point is `x` and `y`, or `nodeId`: the center of the node's box. If
  that center is outside the viewport or hidden by a scroll container, the
  page first scrolls the node into view (every scroll container that
  contains it, then the page); if the center is still hidden (a box
  larger than its scrollport), the point is the center of the visible
  part of the box.
- `button`: `left` (default), `middle`, `right`, `back`, `forward`. Only
  `left` does something yet.
- `clickCount` 2 selects a word, 3 the text of a block.
- Input over the content of an `iframe` goes to the frame's document: the
  pointer, the press and the wheel at the point, and, while a frame holds
  the focus, the keys (also Tab, which enters and leaves frames) and typed
  text. See "Frames" and ADR 0031 section 8.
- The page handles these keys: Tab and Shift+Tab (focus), Enter (follows
  the focused link), Ctrl+A (select all), the arrows, Page Up, Page Down,
  Space, Shift+Space, Home and End (scrolling). The scrolling keys scroll
  the first scroll container that can scroll in their direction in the
  scroll chain of the focused element (or, without one, of the node of the
  last click), else the page. Browser shortcuts of the window (Ctrl+L,
  Ctrl+C, Backspace for back) are not part of the page.
- A focused form control gets keys first: in a text field or text area,
  characters type, and Backspace, Delete, the arrows (Shift selects,
  Control moves by words), Home, End and Ctrl+A edit (on macOS also the
  Option and Command keys of `mac_keys.rs`); Enter submits the
  form of a text field (implicit submission) and adds a line in a text
  area. Space and Enter click buttons; Space toggles checkboxes and radio
  buttons, the arrows move between the radio buttons of a group; the
  arrows, Home, End and characters select an option of a select. A click
  in a text field places the caret; a click on a label clicks its
  control. The form controls are described in
  [ADR 0013](adr/0013-forms.md).

### selection

| Method | Parameters | Result |
|--------|------------|--------|
| `selection.get` | — | `{"text"}`: the selected text as it would be copied (empty without a selection) |
| `selection.selectAll` | — | `{"changed": bool}` |
| `selection.clear` | — | `{"changed": bool}` |

The selection methods act on the focused document: the page's own, or the
frame that holds the focus (copy and select all act on it as a user's do).

### cookies

| Method | Parameters | Result |
|--------|------------|--------|
| `cookies.get` | — | `{"cookies": [...]}`: all cookies of the session, oldest first |
| `cookies.clear` | — | `{}`. Removes all cookies. |

A cookie:

```json
{
  "name": "user",
  "value": "abc",
  "domain": "news.ycombinator.com",
  "hostOnly": true,
  "path": "/",
  "secure": true,
  "httpOnly": true,
  "sameSite": "Default",
  "expires": 1767225600
}
```

- `hostOnly`: true if the cookie had no `Domain` attribute; it is then
  sent only to `domain` itself, not to its subdomains.
- `sameSite`: `Strict`, `Lax`, `None`, or `Default` (no attribute or an
  unknown value; treated as `Lax`).
- `expires`: seconds since the Unix epoch, or `null` for a session cookie.
- With `--replay`, the jar holds only the cookies that scripts stored
  (`document.cookie`, with JavaScript on): fixtures do not store
  `Set-Cookie` headers. `cookies.get` also lists `HttpOnly` cookies. All pages of one swb process share one cookie jar
  ([ADR 0012](adr/0012-cookies.md)).

### browser

| Method | Parameters | Result |
|--------|------------|--------|
| `browser.close` | — | `{}`, then swb exits (also with a window) |

## The window

Only in a window with tabs (macOS, ADR 0163). The methods above act on the page
of the active tab. These act on the whole window, as the user does; positions are
in CSS px from the top left of the window. `modifiers` is a list of `Shift`,
`Control`, `Alt` and `Meta`.

| Method | Parameters | Result |
|--------|------------|--------|
| `window.move` | `x`, `y` | `{}` |
| `window.press`, `window.release` | `button` (`left`, `middle`, `right`), `modifiers` | `{}`; at the place of the last `window.move` |
| `window.wheel` | `dx`, `dy` (CSS px at zoom 1, to the right and down; default 0), `notches` (default false: with it, `dx` and `dy` are turns of a mouse wheel), `phase` (`start` and `end` of a gesture on a trackpad) | `{}`; at the place of the last `window.move` |
| `window.key` | `key` (a character or one of `Enter`, `Escape`, `Tab`, `Backspace`, `ArrowLeft`, `ArrowRight`, `ArrowUp`, `ArrowDown`, `PageUp`, `PageDown`, `Home`, `End`), `modifiers` | `{}` after the press and the release |
| `window.state` | — | `tabs` (titles), `active`, `address`, `addressFocused`, `zoom`, `find` (`current/count` or null) |
| `window.screenshot` | `path` of the PNG file to write, `shown` (default false) | `width`, `height` in device px. The window is drawn again in software; with `shown`, it is the last frame as the graphics card draws it (ADR 0187; an error without the card) |

`window.press` of the right button opens the context menu, which waits for the
user.

On macOS a window with `--remote-port` does not come to the front when it opens, so that it does not
take the keyboard from the user, and a slow page does not hold up the methods `window.*`
(ADR 0191). So the answer of `window.key`, `window.press`, `window.release` and `window.wheel` does not mean that the
page has seen the event or that its result shows: wait for a state, or for the answer of a method of
the page. The exception is `window.screenshot` without `shown`, which waits for the page to draw. A page that
stops working answers its requests with the error -32000 "the page is gone".

## Clients

- Rust: `swb_automation::Client` (blocking). The integration tests in
  `crates/automation/tests/` use it with an in-process
  `swb_automation::HeadlessBrowser`.
- Python: `swbtools.automation.Browser` in `tools/`. `Browser.start()` runs
  `swb --headless --remote-port 0` and connects:

```python
from swbtools import paths
from swbtools.automation import Browser

with Browser.start(fixture=paths.fixture_dir("senko-net")) as browser:
    browser.navigate("https://senko.net/")
    browser.wait_for_load()
    link = browser.query_selector("main a")
    browser.click_node(link)
    png = browser.screenshot()
```

## Example session

```
→ {"id": 1, "method": "page.navigate", "params": {"url": "https://senko.net/"}}
← {"id": 1, "result": {}}
→ {"id": 2, "method": "page.waitForLoad"}
← {"id": 2, "result": {"loaded": true}}
→ {"id": 3, "method": "input.key", "params": {"key": "Tab"}}
← {"id": 3, "result": {"handled": true}}
→ {"id": 4, "method": "page.info"}
← {"id": 4, "result": {"focusedNode": 42, ...}}
```
