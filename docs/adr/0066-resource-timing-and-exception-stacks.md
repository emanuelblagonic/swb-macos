# ADR 0066: Resource Timing, the `stack` of a `DOMException`, observers of other documents

- Status: accepted (M25 step 3b)
- Date: 2026-12-26
- Replaces the statements "swb records no resource entries" (ADR 0028, feature 8a2 of M8),
  "a `DOMException` has no own `stack`" (`bindings/dom_exception.rs`) and "an observer with a
  target of another document gives a `TypeError`" (ADR 0031, feature 12b2), and the backlog
  items about them.

## Context

`performance.getEntriesByType('resource')` was empty (Chromium: one entry for each fetch of a
page), `PerformanceObserver` did not support `resource`, and a `DOMException` that a binding
throws had no `stack`. Pages read the entries for reports of speed, and the `stack` for
reports of errors. The owner of the swb-macos fork (CONTRIBUTORS.md) built Resource Timing and
the exception stack (fork commit 6dba543a, its ADR 0078) and the acceptance of other documents
by the observers (commit ac85ce0d). This step takes the design and the code that fit, on all
systems, and measures every part against Chromium 148 on Linux (the fork's values are Chrome
159 on macOS). The fork has an HTTP cache, preloads and `EventSource`, which main lacks, so
its code for them is left out.

The references are `tools/probes/resource-timing.json` (53 cases; three equal runs apart from
ports and the number of the case folder) with Chromium's answers in
`crates/engine/tests/data/resource-timing.json`. `crates/automation/tests/resource_timing_probe.rs`
runs every case in swb against the simulated probe server of `tests/common/probe_site.rs`; its
`DEPARTURES` list the differences, each with its reason.

## Decision

### 1. Where the times come from

The loader decides what a page may know (`crates/net/src/timing.rs`).

- The network layer notes, per thread, what it saw of one exchange (`Wire`: the protocol
  `http/1.0` or `http/1.1`, the time of the head, the bytes as they came before the content
  codings were undone). `fetch_request_with` resets the note before each hop and takes it after.
- A `Trace` keeps what the hops of one request left: whether Fetch's "TAO check" passed for
  every response of the chain (`Timing-Allow-Origin` lists `*` or the origin of the page, or the
  response is same-origin), when the fetch of the last URL began if a redirect led there, and
  for the last response its status, type and coding (only if the page may read it: same-origin
  or CORS), its `Server-Timing` metrics and its `Content-Length`. An opaque-redirect response
  (`redirect: 'manual'`) gives nothing.
- `Completion::timing` is a `Timing`: the end of the response and, only if the TAO check
  passed, the details (redirect end, head, protocol, sizes, `Server-Timing`). A response of
  another origin without the header gives the end of the response and, if CORS allows it, the
  status and type: the same as in Chromium (measured: `transferSize`, the sizes and all phases
  but `fetchStart` and `responseEnd` are 0). A request that failed has no `Timing`.
- A body that arrives in parts ends later than its head: the thread notes the sizes and the end
  time in the `Incoming` before it ends (`Incoming::outcome`), and the sizes are those of the
  whole body.
- The loader of a script or a style sheet drops the body of an error response in Chromium
  (measured: sizes 0, `transferSize` of the headers); the trace does the same.
- The values that swb cannot measure: `domainLookup*`, `connect*` and `requestStart` are at
  `fetchStart`, `secureConnectionStart` is there for `https`, `transferSize` is the encoded body
  plus 300 bytes (the number of Chromium 148 for every response), and `workerStart`,
  `firstInterimResponseStart` and the router members are 0 (`workerMatchedSourceType` and
  `workerFinalSourceType` are empty).

### 2. Which requests make an entry

Measured in Chromium 148; the engine notes the start of each load of an element
(`engine/src/document/resource_entries.rs`) and the bindings note the calls of scripts
(`fetch()`, `XMLHttpRequest`, `sendBeacon`, `importScripts()`, tracks); `performance/resource.rs`
makes the entry.

- Entries: `http` and `https` loads of `img`, `link` (style sheets), `script` (classic, module,
  dynamic, `import()`), `iframe`, `video` posters, fonts and `url()` images of style sheets
  (`css`), `fetch()`, `XMLHttpRequest` (also synchronous), `sendBeacon` (`beacon`). `data:`
  and `blob:` URLs (also those of step 2) make none.
- A request that failed (refused connection, CORS failure), one that an abort or a timeout
  ended, and a response of status 404 or 500 each make an entry. The first two have the name
  and two times only. An aborted request has its entry at the abort.
- The body of a `fetch()` response makes its entry when the page has read it to its end (a
  `text()`, a stream read to the end), as in Chromium: a response whose body nobody reads has
  none. Up to 4,096 bodies owe an entry; past that the oldest unread body loses its entry, so a
  page that leaves bodies unread (a poll that reads only `ok`) still gets the entries of the
  bodies that it reads later. Other requests make their entry when the response is complete.
- A `fetch()` with `mode: 'no-cors'` to another origin has none (opaque response); an
  opaque-redirect response has one without details.
- `initiatorType`: `link`, `script`, `img`, `css`, `iframe`, `fetch`, `xmlhttprequest`,
  `beacon`, `input`, `object`, `video`, `other` (the imports of a worker). A style sheet or
  a script of the parser in the `head` without `async` or `defer` has `renderBlockingStatus`
  `blocking`.
- Frames: the parent has an entry for the document that the attributes of the container ask
  for, not for a later navigation by script or by the document itself (`location`, a redirect
  of a meta refresh); the frame has its own timeline. What a style sheet of another origin
  without CORS loads has no entry (Chromium hides it; swb does not know which sheet asks, so
  one such sheet hides all loads with `initiatorType` `css` of the document).
- Workers: a worker has its own entries (`fetch()`, `XMLHttpRequest`, `importScripts()`).

### 3. The buffer

As in Resource Timing section 6: a buffer of 250 entries; `setResourceTimingBufferSize`,
`clearResourceTimings`; when the buffer is full the entry waits in a secondary buffer, and a
task fires `resourcetimingbufferfull` (`onresourcetimingbufferfull` too); after the event the
entries that fit move into the buffer, and the rest are dropped and counted
(`droppedEntriesCount` of the first delivery of an observer, as measured: later deliveries
have an empty options object). Bounds, because a page controls the number of requests:

- The buffer and the limit that `setResourceTimingBufferSize` sets are at most 100,000.
- At most 100,000 entries wait for the event. Without a listener the entry is dropped at once.
- The queue of an observer has its bound of `PerformanceObserver` (131,072).
- An entry costs a host object of a few hundred bytes. A page with 130,000 entries in the buffer
  stays far below the heap limit (`crates/web/tests/resource_timing.rs`).

Hostile cases (`tools/swbtools/hostile_cases/resource_timing.py`): 120,000 requests with the page
clearing the buffer, a handler that raises the limit without end, an observer whose callback
makes 500 requests each time, and 20,000 `fetch()` calls whose bodies nobody reads.

### 4. What swb leaves out

- The script of a worker in the timeline of its owner (Chromium: `initiatorType` `other`). The
  worker thread loads it; a message to the owner would be new plumbing.
- `<link rel=preload|prefetch>`, `input type=image` (until ADR 0224) and `object` do not load in swb, so they
  have no entries; `modulepreload` is fetched as a module script (`script`, not `other`).
- The `contentType` of a web font is `font/woff` (Chromium: empty).
- Resource entries in virtual time are made at the response, not at the end of the body.
- No HTTP cache: `deliveryType` is always empty.

### 5. The `stack` of a `DOMException`

A `DOMException` that a binding throws gets an own `stack` (`Runtime::attach_stack`): the text
`Name: message` and one line per frame of the running script, as `Error.captureStackTrace`
makes it, limited by `Error.stackTraceLimit` (measured: with 0, the first line only). Chromium
has an accessor; swb has a writable, configurable, non-enumerable data property with the same
text (measured: assigning, `delete` and `Error.captureStackTrace(e)` behave the same). An
exception from `new DOMException()` or from `structuredClone` has none (measured). The
rejections of `play()` have none either (`create_without_stack`): a page can make thousands at
once, and the text costs too much then.

### 6. Observers of other documents

`ResizeObserver.observe` and `unobserve` take an element of another document of the runtime (a
same-origin frame's) instead of throwing (`[SwbAnyDocument]`). The observer keeps the document
of each target, measures it in that document, and reports entries (measured: sizes, a change of
the size, the entry of the target's own document). An element of a `DOMParser` document or of
the contents of a `template` gets an entry of size 0, as in Chromium. A target that moves to
another document ends its observation (Chromium keeps it), and a frame that is `display: none`
reports no size 0.

`IntersectionObserver.observe` takes such an element without an error. An element of a
`DOMParser` document or a `template` gives no entry, as in Chromium. An element of a frame gives
none either (Chromium reports its intersection with the frame's clip and the observer's
viewport); a `Document` of a frame as `root` is a `TypeError`.

## Consequences

- Tests: `crates/net` (the TAO check, the timing of a completion, a streamed body), `crates/web/tests/resource_timing.rs`
  (the buffer, the event, the bounds, the observer), `crates/automation/tests/resource_timing_probe.rs`
  (53 cases against Chromium 148), the hostile cases.
- The roadmap lists the open items of section 4 and section 6.
