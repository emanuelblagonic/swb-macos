# ADR 0178: Resource Timing, and the stack of a DOMException

- Status: accepted (2026-12-23)
- Since the merge of 2026-12-29 the parts that ADR 0066 covers too follow ADR 0066; this ADR holds for the rest
  (docs/port-differences.md, "Features that began here and that the original has now")
- Applies to: `crates/net/src/timing.rs`, `crates/net/src/loader.rs`,
  `crates/web/src/performance/`, `crates/engine/src/document/resource_entries.rs`,
  `crates/web/src/bindings/dom_exception.rs`

## Context

`performance.getEntriesByType('resource')` was empty, and a `DOMException` had no `stack`.
Pages read both, for reports of speed and errors. The behaviour comes from Resource Timing,
Fetch and measurements of Chrome 159 with pages on two origins of a local server.

## Decision

1. **The loader decides what a page may know.** `swb_net::Completion::timing` holds only the
   end of the response unless every response of the redirect chain passes Fetch's TAO check
   (`Timing-Allow-Origin`, or a same-origin response). Status, content type and coding are
   there for a same-origin or CORS response only. No caller gets the rest.
2. **Who starts a load says its `initiatorType`.** The engine notes the start of each load of
   an element (`document/resource_entries.rs`); the bindings note the calls of scripts
   (`fetch`, XHR, beacons, `EventSource`, tracks, `importScripts`). Both make a
   `swb_web::ResourceLoad`, and `performance/resource.rs` makes the entry of it, before the
   `load` event or the settled promise. A `fetch()` whose body arrives in parts makes its
   entry when the body ends.
3. **What other documents and sheets load stays hidden.** Only a navigation that the attributes
   of a frame's container start has an entry in the parent: the parent must not see where the
   frame's own document goes. A document with a linked style sheet of another origin without CORS
   has no entries of the type `css` at all, because swb does not know which sheet asks (Chrome 159
   hides only the loads of that sheet, measured).
4. **Values swb cannot measure.** `domainLookup*`, `connect*` and `requestStart` are at
   `fetchStart`, as Chrome has them for a reused connection.
5. **The stack of a DOMException is taken when the bindings make one.** It is a writable data
   property that is not enumerable. `new DOMException()` and a structured clone have none, as
   Chrome. The rejection of a pending `play()` promise has none either: building the text
   for 30,000 of them made a test miss its time limit.

## Consequences

- Chrome's `stack` is an accessor whose first line follows a later change of `name`; swb's
  does not.
- Not recorded: the script of a dedicated worker in its owner's timeline, module scripts in a
  worker, the loads of media elements, favicons. `serverTiming` and `navigationId` are not
  there.
