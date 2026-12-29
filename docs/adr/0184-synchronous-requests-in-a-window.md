# ADR 0184: Synchronous `XMLHttpRequest` in a window

- Status: accepted (2026-12-24)
- Since the merge of 2026-12-29 the parts that ADR 0065 covers too follow ADR 0065; this ADR holds for the rest
  (docs/port-differences.md, "Features that began here and that the original has now")
- Applies to: `crates/web/src/xhr.rs`, `crates/web/src/fetch/mod.rs`,
  `crates/engine/src/document/api_fetches.rs`
- Amends: ADR 0028 section 12 (`open(…, false)` threw in a window)

## Context

`open(method, url, false)` of a document threw `InvalidAccessError`,
because the request blocks the thread of the page. Workers have
synchronous requests (ADR 0057 section 9).

Pages still use them in a window. Older 3D pages load their shaders and
models with them, and 28 pages of the Khronos conformance suite did
nothing without them. The specification calls them deprecated, but it
requires them.

The behaviour of Chrome in this ADR is measured in Chrome 159.

## Decision

`send()` waits for the answer on the thread of the page, as a worker does
on its own thread. No task, no microtask and no rendering runs meanwhile.

- **The rules of a document.** `open(…, false)` throws
  `InvalidAccessError` if the object has a response type or a timeout, and
  both cannot be set after it. The checks of the method and of the URL come
  first. The events are those of a worker: `readystatechange` 4, `load` and
  `loadend`.
- **The way past the queue.** The loader's completions wait in one channel
  that the page reads between its tasks. The synchronous request uses a
  `LoaderHandle` of its own, as workers do, so its answer comes to the
  waiting call and the other completions stay for the page. It takes no
  place in the queue of `fetch()` calls: those requests can end only after
  the script, so it could wait for itself. Its memory counts in the same
  budget.
- **The bound.** The wait ends when the time of the task ends (5 s in the
  headless mode, 15 s in a window, less if the page used up its budget of
  long tasks). The script then ends like any other script that runs too
  long, and it cannot catch that. Chrome waits as long as the server does.
  A page of swb never waits without a bound, because the window cannot
  close a page that its thread does not leave.

## Consequences

- The page does not answer while it waits, as in other browsers.
- A server that needs more than the time of a task ends the script; Chrome
  shows the answer.
- The request needs one of the eight threads for the requests of scripts.
  If eight requests of the page wait for silent servers, the synchronous
  request waits for them, to its bound.
