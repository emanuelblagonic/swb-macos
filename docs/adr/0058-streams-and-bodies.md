# ADR 0058: Streams and bodies

- Status: accepted (M22 step 2)
- Date: 2026-12-16
- Replaces the statements of ADR 0028 section 12 that swb has no streams
  and that a response is complete when its promise resolves. Uses ADR 0047
  section 5 (the reader of a response body) and ADR 0057 (workers).

## Context

No target page depends on a stream at its load (roadmap, "M22 step 1").
axios on Ars Technica and BBC tests for streams; the search dialog of
videojs.org has a class that extends `TransformStream` and stops without
it; YouTube's player reads its media with `fetch()` and a reader once
`ReadableStream` exists (read in its script). Works items 5 and 6 of M22
ask for the stream classes and for `fetch()` bodies that arrive in
parts.

Chromium 148 was measured with `tools/probes/streams-bodies.json` (7
cases, three equal runs) and with the web platform tests (`just wpt
--chromium`). What shapes the design:

- The body of a `Response` made from bytes or a string is one chunk of any
  size. A Blob comes in chunks of 64 KiB or multiples of it, which change
  from run to run.
- `body` of `new Response()` is `null`, of `new Response("")` a stream
  that is empty. The response to a `HEAD` request has a stream.
- A read by `text()` or `arrayBuffer()` of a stream that fails, or that
  gives a chunk that is not a `Uint8Array`, rejects with `TypeError:
  Failed to fetch`, whatever the stream's own error is.
- A request with a stream as its body needs `duplex: 'half'`, and
  `fetch()` of one rejects over HTTP/1.1.
- Chromium 148 has no `ReadableStream.from` and no `cancel` of a
  transformer.

What swb has: a body is a `Vec<u8>` in the object's data
(`fetch/body.rs`); the loader reads whole bodies, except for media, where
`Fetcher::fetch_stream` gives an open body with redirects, CORS and
cookies done (`fetch_request_with`). `js` has the operations that the
standard's algorithms use: pending promises that the host settles, and
`react_to_promise`, which queues one job for a settlement.

Specifications: Streams (<https://streams.spec.whatwg.org/>), Fetch
"Body mixin" (<https://fetch.spec.whatwg.org/#body-mixin>), Encoding
"stream interfaces" (<https://encoding.spec.whatwg.org/>), File API
(<https://w3c.github.io/FileAPI/>).

## Decision

### 1. Scope

In scope: `ReadableStream` with its default reader and controller,
`cancel`, `tee`, `pipeTo`, `pipeThrough`, `values` and async iteration;
`WritableStream` with its writer and controller; `TransformStream`;
`CountQueuingStrategy` and `ByteLengthQueuingStrategy`;
`TextDecoderStream` and `TextEncoderStream`; `body` of `Request` and
`Response`; `new Response(stream)`; `Blob.stream()`; bodies of `fetch()`
from the network in parts. All of it in pages and in workers.

Out of scope: byte streams (`type: 'bytes'`, the BYOB reader),
`CompressionStream`, the transfer of streams in `postMessage`,
`ReadableStream.from`, streams as request bodies, progressive
`responseText` of `XMLHttpRequest`.

- `new ReadableStream({type: 'bytes'})` throws a `TypeError`, and the
  names of the byte stream classes do not exist. Pages that test for them
  take the normal reader (YouTube's player does it inside `try`).
- `new Request` and `fetch()` throw or reject with a `TypeError` for a
  body that is a `ReadableStream`. axios makes such a request in `try` to
  test for the feature and then sends its uploads the old way. To accept
  the request and fail later, as Chromium does over HTTP/1.1, would break
  these uploads.

### 2. The classes are written in Rust

The algorithms of the Streams Standard are natives in
`crates/web/src/streams/`: one module per class, with the standard's
names for the operations, and the internal slots as Rust data of the
platform objects (`StreamState`, `ReaderState`, ...), traced by the
collector.

The alternative is JavaScript source that the runtime evaluates, as some
engines do. It would be shorter, but a page could see it (functions in
stack traces, the effects of changed prototypes), each runtime would
compile it, and the native parts (bodies, pipes, text) would need a
bridge into it.

**Promises.** Pages see the order in which promises settle. So each "upon
promise" of the standard is one `react_to_promise` with a function and
the stream's object as its data, and "transform promise with" makes a
pending promise that the reaction resolves in its job. For promises that
the algorithms make, no code looks up `then` or `constructor`. The value
that a page's callback returns is converted as Web IDL says, which does
read them (the web platform tests check it).

**Read requests.** The standard describes a read as three sets of steps
(chunk, close, error). In swb it is an enum:

```
ReadRequest = Promise(promise) | Tee(branches) | Pipe(pipe)
            | Iterate(iterator) | Collect(collector)
```

so pipes, tees and `text()` read without promises that a page could see.
`Collect` gathers a body for `text()` and the others.

**Underlying objects.** The same for the other side: a source, a sink and
a transformer is either the page's object with its functions or a native
one (`Bytes`, `Blob`, `Network`, `Tee`, `TransformReadable`,
`TextDecoder`, `TextEncoder`).

**Queues** are `VecDeque`s of a value and its size in the object's data.
Their length counts in the heap (`heap_size`); the values are in the heap
anyway. The limit is the heap limit.

**Recursion.** Enqueue, pull and the pipes call each other. Where the
standard calls on directly, swb does so too, because the standard puts a
promise between two rounds. Review item for step 5.1: no loop of a page
can grow the Rust stack (a `pull` that enqueues synchronously and a
`size` function that enqueues are hostile cases).

### 3. The generator

`swb-webidl` gets `async_iterable<V>` (Web IDL §3.7.10: `values`,
`@@asyncIterator`, the prototype of the iterator with `next` and
`return`, and the chain of ongoing promises) and callback functions that
return promises (a thrown exception becomes a rejected promise). The
underlying objects are `object` arguments that the constructor converts
to a dictionary, as the standard says.

### 4. Bodies

The state of a body becomes:

```
Body = Bytes(shared bytes) | Stream(stream) | Network(incoming)
```

- `body` is `null` for a null body: no body in the constructor, or a
  response with a null body status (101, 103, 204, 205, 304). The response
  to a `HEAD` request has an empty body, so its `body` is a stream. The
  first read of `body` makes the
  stream and keeps it; until then no stream object exists. So pages that
  call only `text()` or `json()` do not pay for streams.
- `bodyUsed` is "the stream is disturbed"; `text()` and the others on a
  body without a stream take the bytes, as now. With a stream they read
  it through `Collect`.
- `clone()` shares the bytes when there is no stream, and tees the
  stream otherwise. The clone of a `Network` body without a stream shares
  the `Incoming` (section 5); each side has its own position in it.
- `new Response(stream)` keeps the page's stream as `body`.
- `Blob.stream()` gives chunks of 64 KiB.
- The messages of the errors are Chromium's (probe cases
  `body-used-and-locked`, `null-bodies`).

### 5. `fetch()` from the network in parts

**Now:** a thread of the loader reads the whole body into memory, and the
promise of `fetch()` resolves then.

**New:** the promise resolves when the head of the response has arrived.
The job uses `fetch_stream` and writes the body into an `Incoming`, a
buffer that the thread and the script's runtime share:

```
Incoming { parts, bytes, state: Open | Ended | Failed(error), cancelled }
```

with a lock and a condition variable. The thread wakes the runtime once
per batch of parts (one wake-up is pending at most), which then runs a
task on the networking source.

**Two modes, because of unread bodies.** A page often starts a `fetch()`
and never reads the body. With a small buffer the thread would wait for
ever and hold one of the loader's 8 threads.

- *Collect* (the start): the thread reads on without waiting. The bytes
  count in the document's budget of 256 MiB; past it the body fails, as
  now. `text()`, `json()` and the others wait for the end.
- *Stream* (from the first read of `body` on): the thread waits when more
  than 1 MiB is in the buffer and goes on when the page has taken half of
  it. The rest of the body stays in the socket, so a page that reads
  slowly holds the sender back.

Only 32 responses of a page can be in stream mode at once, each on a
thread that no longer counts as one of the 8 places. A response past that
number, and one that was cloned, stays in collect mode: its stream gives
the parts as they come, but its thread never waits for the page. So no
number of unread or stalled responses can hold the 8 places.

**A full budget.** The bytes of unread bodies are outside the script heap,
so they cause no collection that would free them. When a request or a part
does not fit, the runtime collects garbage once and tries again before it
fails (as `new MessageChannel()` does at its limit), at most once per
second. A thread that reads a part asks the runtime for this and waits for
the answer.

**Chunks.** A pull gives what is in the buffer as one `Uint8Array` of at
most 2 MiB.

**Ends.** A lost connection errors the stream with `TypeError: network
error` (step 6 measures the message). `cancel()` of the stream and an
abort of the signal set `cancelled`: the thread stops at its next part,
and the loader gives its place to another one, as `Loader::cancel` does
now. An abort also errors the stream (measured in M8: an `AbortError`,
whatever the signal's reason is); this also holds for a body that has
arrived and that the page has not read, as now.

**Owners.** The `Incoming` counts its owners: the `Response` object, its
clones, its stream, and a read that waits (`text()` and the others). It is
cancelled when the last one goes. The read counts by itself: in `(await
fetch(url)).text()` nothing else holds the `Response` while the page waits.

**Virtual time.** Parts would arrive in an order that depends on the
threads. In virtual time a response is therefore delivered when its body
has ended, the head first and then the parts in chunks of 64 KiB, in one
task each. The streaming paths are tested in real time against a local
server that sends in steps.

**What changes for pages.** `await fetch()` returns earlier than today, at
the head. A connection that breaks in the body then rejects `text()`, not
`fetch()`. Both are what the standard says.

### 6. Departures

- What section 1 leaves out.
- The limits of section 5 (Chromium limits the memory per renderer and the
  connections per host).
- In virtual time a response, also its head, arrives when its body has
  ended. A response without an end never arrives there.

### 7. Tests

- The sets `streams` and `bodies` of `just wpt`, in pages and workers. The
  goal is Chromium's number (1,638 and 1,245), except for listed tests; the
  scores must not drop.
- `streams-bodies.json` compared with Chromium's answers
  (`crates/engine/tests/streams.rs`); new cases for the order of promises
  where the web platform tests do not look.
- The network part: a local server that sends in steps, stops, breaks the
  connection, and sends for ever. The test of back pressure counts the
  bytes that the server could send.
- Hostile cases: a stream that enqueues without end, a `pull` that never
  stops, 10,000 nested tees, a pipe into itself through a transform, an
  endless response that nobody reads, 100 endless responses that are read
  one byte at a time while another `fetch()` must answer, thousands of
  bodies that nobody reads, a body that is cloned in a loop.
- New probe cases before step 6: an abort in each state of a response, a
  connection that breaks in the body, the null body statuses, clones of a
  response that is still arriving, and `text()` without a reference to the
  response across a collection.
- The targets keep their scores. The owner tries YouTube playback and
  videojs.org on the live pages (works item 9), because their scripts take
  new paths.

### 8. Features

1. Roadmap step 5.1: the generator parts, `ReadableStream`, the
   strategies, `tee`, async iteration (`implementer-hard`).
2. Step 5.2: `WritableStream`, `TransformStream`, the pipes, the text
   streams (`implementer-hard`: the pipe has the most states).
3. Step 5.3: `body`, `new Response(stream)`, `Blob.stream()` on complete
   bodies (`implementer`).
4. Step 6: the network part, section 5 (`implementer-hard`).

## Consequences

- The size of a response is no longer known when `fetch()` resolves; code
  in swb that needs the whole body (modules, style sheets, images) keeps
  its own path and does not change.
- Bodies can fail after the response was delivered. Each reader of a body
  has an error path that the old design did not need.
- The loader gets a second kind of job with an open end. The media byte
  source has its own (ADR 0047); the two stay apart, because a media
  resource seeks and caches and a body does not.
- Byte streams, request streams and the transfer of streams can be added
  later on the same classes.

## Implementation notes (M22 step 5.1)

- The read requests of this step: `Promise { promise, realm }` (`read()`),
  `Iterate { promise, reader }` and `Tee(tee)`. The underlying source of a
  controller: `Cleared | Page { object, pull, cancel } | Tee { tee,
  second }`. Step 5.2 adds `Pipe` and the native sources of a transform.
- The tee's variables are the data of an internal object (class
  `StreamInternal`, no prototype). The chunk waits there for the microtask
  of the chunk steps (one at a time: `reading`).
- "Resolve p with q" between internal promises is `streams::follow`: a hop
  job, then a reaction to q. So the number of jobs is the standard's
  thenable resolution, without the lookup of `then`. The engine gives
  `Runtime::upon_settlement` (Web IDL "upon fulfillment" and "upon
  rejection" without a `then` lookup) and `fulfill_pending_promise`.
- Recursion: the tee steps that go from one level to the next (the pull's
  read, the close steps, the cancel after both branches) nest at most 32
  deep (`streams::Nesting`). Deeper steps wait in a list that the
  outermost step runs. Paths through a page's callbacks are bounded by the
  engine's re-entry budget. 10,000 nested tees run on a 4 MiB stack.
- Measured in Chromium 148 and followed: read and iterator results list
  `done` before `value`; a thenable chunk of the async iterator is given
  as it is (not followed); `reader.closed` with a wrong `this` rejects with
  the prefix of the getter; the messages of all errors
  (`tools/probes/streams-readable.json`). The generator makes every
  promise-typed attribute getter reject on a wrong `this` (Web IDL
  §3.7.6), also `FontFaceSet.ready`, `Animation.ready` and
  `Animation.finished`.
- Departures where the web platform tests follow the standard and Chromium
  does not: `return` of the iterator has the length 1; `type: 'x'` is a
  `TypeError`. Also: a primitive as the underlying source is a
  `TypeError` (Chromium accepts it), and a `for await` reads `then` once
  less than Chromium.
- From the review: a queue charges its growth to the heap before it grows
  (`Runtime::charge_host_growth`), because a loop that enqueues numbers
  allocates nothing that starts a collection, and a sweep measures the
  queue only then. Web IDL sets the ongoing promise of an async iterator
  to null when the first `next` settles, even when a second `next` waits
  behind it; a `next` or `return` after a `close()` then finds the reader
  released, where the Streams Standard asserts (Chromium 148 hangs). swb
  ends the iteration with `{done: true}`.
- The names are on in all realms from this step: no target page takes a
  new path that fails while `body` is missing (all 18 JS fixtures, and the
  interaction tests of YouTube, Ars Technica and BBC). axios still finds
  no request or response streams and keeps its old path.

## Implementation notes (M22 step 5.2)

- The read requests: `Promise`, `Iterate`, `Tee`, `Pipe`. The sources:
  `Cleared | Page | Tee | Transform`; the sinks: `Cleared | Page |
  Transform`; the transformers: `Cleared | Page | Text`. The text streams
  are transforms whose transformer is the `TextDecoderStream` or
  `TextEncoderStream` object, made with Streams §9.3.1 "set up".
- The pipe's variables are the data of an internal object, which the
  reader's request, the promise reactions and the signal hold. The
  signal keeps its pipes in a list (at most 65,536, as its listeners) and
  runs their abort algorithms with its other abort steps.
- The standard leaves the order of the pipe's jobs open. swb follows
  Chromium 148's, measured with 19 probe cases
  (`tools/probes/streams-writable.json`):
  - the chunk of a read is written one microtask later;
  - the source's close and errors come through the reader's `closed`;
  - the destination's errors come through the writer's `closed` and,
    while the pipe waits for it, through its `ready` (so an erroring
    destination counts then);
  - a destination that is errored, erroring, closing or closed when the
    pipe begins applies the four conditions at once, in the standard's
    order;
  - `currentWrite` is one job after the last write, and the wait for the
    writes is one job after it;
  - the pipe follows the abort and close actions one job later, and the
    cancel action at once;
  - the signal's abort algorithm goes on in a microtask and waits for
    all of its actions.
- Chromium 148 has no `cancel` of a transformer. It uses the sink abort
  and source cancel algorithms of the standard from before `cancel` was
  added: both error the other side at once. swb does the same. The
  transform's sides start with a promise resolved with
  `PromiseResolve(start's result)`, after `start` ran: three jobs in all.
- A change to step 5.1: a page's `start` that returns a promise now
  starts the stream one job later, not three (`PromiseResolve`, as in
  Chromium; probe case `start-results`). This applies to readable streams
  too.
- Recursion: no new nesting kind. Pipes write and abort in microtasks, so
  10,000 chained pipes (by `pipeThrough`, or through the signals of the
  destinations' controllers) run on a 4 MiB stack.
- Memory: the queue of a writable controller, the write requests and the
  read requests charge their growth to the heap before they grow
  (`streams::reserve_one`), as the readable queue of step 5.1 does.
- Departure: swb reads the members of the dictionaries in Web IDL's
  order; Chromium has its own order.
- The search dialog of videojs.org needs `TransformStream`: its module
  extends it (Babel's `wrapNativeSuper`) when it loads. Test
  `the_search_dialog_opens_as_in_chromium`.
- From the review: a shutdown that begins while a chunk that was read
  waits for its write, with a destination that is no longer writable,
  performs its action at once. The chunk's microtask then found the
  shutdown's place holder and finalized the pipe before the action
  settled. The error of the finalization now has its own field
  (`final_error`), and `finalize` runs once.

## Implementation notes (M22 step 5.3)

- The state of a body is `Content` and the stream, if one was made.
  `Content` is `Bytes` (shared by clones), `Stream` (a page's stream) or
  `Used` (a read took the bytes of a body without a stream). The
  `Network` variant of section 4 goes into `Content` in step 6.
- The stream over bytes has the high water mark 0, so a body that nobody
  reads costs a stream object and no copy. A body from a Blob gives
  chunks of 64 KiB, any other body one chunk.
- A read of a whole body (`fetch/consume.rs`) is an internal object with
  a `ReadRequest::Collect`. The reads of a queue go in a loop, and the
  collected bytes charge the heap before they grow. A chunk that is not a
  `Uint8Array`, or an error of the stream, rejects with `TypeError:
  Failed to fetch`.
- The promise of a read settles in a task (`Task::BodyRead`), as
  Chromium's does: one task for bytes, two for a stream, a Blob or a
  clone, and one microtask for an error (probe cases `order-*`). This
  changes the time of every `text()` on every page; before this step a
  read of bytes settled at once.
- `clone()` tees with `cloneForBranch2`: a structured clone of each chunk
  for the second branch. A chunk that cannot be cloned errors both
  branches and cancels the source; Chromium 148 hangs.
- `Blob.stream()` is `Source::Bytes(Blob)`: the pieces of the Blob are
  copied one chunk at a time.
- Departures: no BYOB readers (7 web platform tests per scope). A
  `ReadableStream` as a request body stays a `TypeError`, with Chromium's
  messages for an unusable stream and for a missing `duplex`.
- From the review: a `Uint8Array` chunk whose buffer the page detached
  read as no bytes; it is now a failed read (`TypeError: Failed to
  fetch`), as in Chromium 148. The review found no way to read the bytes
  of an opaque response: its `body` is null.
