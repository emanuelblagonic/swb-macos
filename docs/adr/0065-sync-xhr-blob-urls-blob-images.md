# ADR 0065: Synchronous `XMLHttpRequest` in a window, Blob URLs of subresources, blob images

- Status: accepted (M25 step 2)
- Date: 2026-12-26
- Replaces the statement "a synchronous `open` throws `InvalidAccessError`" in
  ADR 0028 (section 12) and the backlog item that `blob:` URLs of `img`, `link`,
  scripts and modules do not load.

## Context

`open(method, url, false)` of a document threw, `img.src = URL.createObjectURL(blob)`
fired `error`, and `import()` of a Blob URL was refused. Older 3D pages load shaders and
models with synchronous requests; previews of files, code playgrounds and loaders of
models use Blob URLs. The owner of the swb-macos fork (CONTRIBUTORS.md) built all three
parts for macOS; this step takes the code (fork commits a273dbfe, e68bcf2e, 05596c0e,
241ce14c, 2c7499ce), puts it on all systems, and measures every part against Chromium 148
on Linux (the fork's values are Chrome 159 on macOS).

The references are `tools/probes/sync-xhr.json` and `tools/probes/blob-urls.json` (three
equal runs apart from ports, case numbers and UUIDs), with Chromium's answers in
`crates/engine/tests/data/sync-xhr.json` and `blob-urls.json`.
`crates/automation/tests/blob_sync_probe.rs` runs every case in swb against the simulated
probe server of `tests/common/probe_site.rs`; its `DEPARTURES` list the differences.

## Decision

### 1. Synchronous requests in a window

`send()` after `open(…, false)` waits for the answer on the thread of the page, as a
worker does on its own thread (ADR 0057 section 9). No task, microtask or rendering runs
meanwhile (measured: the timer of 0 ms and the microtask run after `send()` returns, a
message of a `MessageChannel` too).

- **Events and states** (measured, same as in a worker): `open()` fires
  `readystatechange` 1; `send()` fires `readystatechange` 4, `load` and `loadend` before
  it returns, nothing at `upload`, no `loadstart` and no `progress`. A network error, a
  CORS failure and an `abort()` in the listener of `readystatechange` 4 make `send()`
  throw `NetworkError` and fire nothing more. An `open()` in that listener makes `send()`
  return without more events. A 404 is an answer.
- **Restrictions of a document** (measured): `open(…, false)` throws `InvalidAccessError`
  if the object has a `timeout` or a `responseType` (also `"text"`), and leaves it unsent
  without an event (`readyState` 0). After it, the setters of `timeout` and `responseType`
  throw `InvalidAccessError` (any value, also `0` and `""`; the check of the state of
  `responseType` comes first: `InvalidStateError` at `LOADING` or `DONE`). `withCredentials`
  and `overrideMimeType` work. A worker keeps its freedom (ADR 0057).
- **The way past the queue.** The completions of the loader wait in one channel that the
  page reads between its tasks. The request uses a `LoaderHandle` of its own, as a worker
  does, so its answer comes to the waiting call and the other completions stay for the
  page. It takes no place in the queue of `fetch()` calls: those calls can end only after
  the script, so it could wait for itself. Its memory counts in the same budget
  (`RequestQueue::reserve`). `Referer` and `Sec-Fetch-*` come from the same signing of the
  request as for an asynchronous one (ADR 0064; measured equal, case `requests`).
- **The bound.** The wait ends when the time of the task ends (5 s, less if the page used
  up its budget of long tasks, ADR 0028 section 13; `Runtime::deadline`). The script
  then ends like any other script that runs too long, and cannot catch that. Chromium waits as long as the server does. A page of swb never
  waits without a bound, because the window cannot close a page that its thread does
  not leave. Without a deadline of the runtime the wait ends after 5 s.
- `fetch()` and `XMLHttpRequest` of a window refuse `about:` URLs (measured: `TypeError`,
  `NetworkError`); before, they gave an empty document.
- A request needs one of the threads for the requests of scripts. If all wait for silent
  servers, the synchronous request waits for them, to its bound.

### 2. `blob:` URLs of the subresources of a document

- **The store.** The Blob URL store belongs to the script runtime of the agent
  (`swb_web::BlobUrlStore`). The runtime hands it to each document that it lends
  (`EngineHost::use_blob_urls`), so a document finds the URLs of its own origin only: a
  sandboxed frame without `allow-same-origin` has the URLs that it made, not those of the
  page, and the page has not its URLs (measured, case `frame-origins`). A frame document
  gets the store when it is made (`Page::blob_urls_of`), as its first loads start then,
  also if it never runs a script (measured: a same-origin `srcdoc` without script finds a
  URL of its parent).
- **The request carries the content** (`swb_net::Request::blob`, `BlobBody`): the owner of
  the store sets it when it makes the request, so a script can revoke the URL after the
  load started. The fetchers answer it like a `data:` URL (`net/src/builtin.rs`), without a
  network; a `blob:` request without content is a network error. No `Referer` or
  `Sec-Fetch-*` goes anywhere: there is no request on the wire (Chromium sends none either).
  The requests that a blob style sheet makes (`url()`, `@font-face`) have no `Referer`
  (measured, case `sheet-requests`), and swb sends none.
- **What loads** (measured in Chromium 148): images whatever the type of the blob if the
  bytes are an image (an SVG image needs `image/svg+xml`); classic scripts of any type,
  also `image/png`; module scripts and `import()` only with a JavaScript type
  (`text/javascript`, `application/javascript`), also a static `import` of another Blob URL;
  a relative import fails (a Blob URL is not hierarchical); `import.meta.url` is the Blob
  URL; fonts of any type; style sheets of any type (see the departure).
- **When the content is taken** (measured): a script, a module and `import()` take it at
  once, so a revoke in the same task is too late for nothing. A style sheet takes it when
  its element is inserted, so a URL that the same task revokes still loads. An image takes
  it after the `src` is set, in a microtask: a revoke in the same synchronous code gives
  `error`, one after `await` does not. A font takes it at the start of its load. In swb a
  script and a module take it at once (`fetch_script_for`); an image or a font at the end of
  the task (`start_subresource`). A style sheet starts at the end of the task as well, so
  the store keeps the entries that a task revoked until the next task begins
  (`BlobUrlStore::end_of_task`, at most 64 MiB and 4,096 entries), and only a request for
  a style sheet finds them. Empty and tiny blobs charge almost no bytes, so the count is a
  bound of its own.
- **The bytes in flight are bounded.** The bytes of the requests that are on their way
  count in a budget of 256 MiB (`MAX_BLOB_BODIES`): one for the top-level document and one
  for all frame documents. A request that does not fit fails as if the URL named nothing,
  with a warning. Without the budget a page could start any number of requests of one
  large blob (a request shares the bytes of a blob of one vector, but the response copies
  them). A blob of several parts is joined once for the request and copied again into the
  response, and the budget counts one copy, so the peak can be twice the budget.
- **Origin-clean.** A `blob:` image that loaded does not taint a canvas: the document finds
  only its own blobs (measured: `getImageData` works).
- Not in this step: `iframe` and `window.open()` of a Blob URL (backlog); media from a
  `blob:` URL of a `Blob` (the media loader reads no blobs; backlog); `@import` of a
  `blob:` sheet (swb loads no `@import`).

### 3. Blob images that nothing names

Each blob image stayed decoded until its document went, so a page that shows the frames of
a camera as blobs grew without a bound. `crates/engine/src/blob_images.rs`:

- An image of a `blob:` URL that no element in the document, no style and no waiting load
  names goes with its pixels.
- An image that only elements outside the document name (`new Image()`) can still be drawn
  into a canvas, also after its URL was revoked. When such images have more than 256 MiB of
  pixels (`MAX_DETACHED_PIXELS`), the pixels of those that were not used for the longest
  time go (`ImageState::Packed`) and come back from the file when an element or a canvas
  needs them. The image used last keeps its pixels at any size, so a script that draws
  one large image again and again does not decode it each time. Past 256 MiB of files
  (`MAX_DETACHED_FILES`) the files go too: a script never tells when it is done with an
  element.
- The search costs a pass over the images. It runs when the images that came since the last
  one have 64 MiB of pixels or are 1,024, and when an image does not fit the budget of the
  frame documents.
- Animated and SVG images keep their state (there is no file to make them from).
- The file of every blob image that loaded stays with it, also of an image that is shown,
  and only the files of detached images count in a budget. In the worst case the files take
  as much memory as the pixels again.
- When a frame document has no room for the pixels of a packed image, `drawImage` of it
  draws nothing (with a warning) and throws nothing.

The bound is tested by counting images and bytes (unit tests in `blob_images.rs`) and by
the hostile case `blob-images-churn-js-on`.

## Departures (rows of `DEPARTURES` in `blob_sync_probe.rs`, `probe_net.rs`)

- A style sheet is applied whatever its type, also for `http:` (Chromium in standards mode:
  only `text/css` or none; the `load` event still fires).
- An image takes the content of its blob after the microtasks of the task, not in the first
  one; an element that sets a revoked URL that another element loaded gets the image (swb
  shares the decoded image of a URL).
- A synchronous request waits no longer than its task may run (section 1).
- `FontFace` has no constructor in swb (not part of this step): the font cases use `@font-face`.

## Consequences

- The page does not answer while a synchronous request waits, as in other browsers; a
  server that needs more than the time of a task ends the script.
- A page that revokes a URL of a blob image keeps the file of the image while an element
  outside the document names it, up to 256 MiB.
- Hostile cases: `sync-xhr-hung-loop-js-on`, `sync-xhr-slow-server-js-on`,
  `blob-urls-revoked-during-loads-js-on`, `blob-urls-tiny-revoke-loop-js-on`,
  `blob-images-churn-js-on`.
