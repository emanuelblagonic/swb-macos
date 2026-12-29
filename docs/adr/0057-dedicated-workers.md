# ADR 0057: Dedicated workers

- Status: accepted (M22 step 2)
- Date: 2026-12-16
- Applies the owner's decisions of 2026-11-20 (workers are real: their
  scripts run in their own runtime on another thread) and 2026-12-16
  (workers have their own time limits). Extends ADR 0028 section 2
  (threads and runtimes) and ADR 0031 sections 5 to 7 and 11 (agents,
  messages, budgets). Replaces the `Worker` stand-in of M12.

## Context

Three targets make workers (`docs/milestone-records.md`,
"M22 step 1: the survey"): the Anubis challenge
of git.kernel.org (classic workers from a Blob URL that hash without a
pause and post their progress), OpenStreetMap (one Blob worker of
MapLibre, 116 messages) and GitHub (a module worker). swb has a stand-in
that takes messages and runs nothing.

Chromium 148 was measured with 36 probe cases
(`tools/probes/web-workers.json`, `workers-modules.json`,
`workers-hls.json`). The results are in docs/player-diagnosis.md, section
9.6; this ADR does not repeat them.

What swb has (read on 2026-12-16, 550c7846):

- A `ScriptRuntime` per origin of a page, all on the page's thread. The
  `js::Runtime` in it is not `Send`, has no thread-local or global state,
  and can be made on any thread.
- `Serialized`, the record of a structured clone, owns its data, so it
  can move to another thread.
- The natives reach the engine through the trait `EngineHost`. Most of its
  methods have a default for a host without an engine.
- The port hub (`message_port/hub.rs`) is plain data, but its counters and
  its sharing are `Rc`, `Cell` and `RefCell`. The same holds for the Blob
  URL store, the bytes of a Blob, the page budgets, the console buffer
  and the page clock.
- A `TerminationHandle` stops a runtime from any thread. The interpreter
  checks it every 10,000 steps.
- In virtual time the page clock moves with the steps of the scripts (ADR
  0028 section 7), so the time of a run does not depend on the machine.

Measured (release build, 20 cores): a `ScriptRuntime` costs about 1 ms and
0.7 to 0.9 MiB. 120 of them, each on its own thread with a 16 MiB stack,
are ready 15 ms after the first call.

Specifications: HTML "Web workers"
(<https://html.spec.whatwg.org/multipage/workers.html>), "Message ports"
(<https://html.spec.whatwg.org/multipage/web-messaging.html#message-ports>),
Web IDL `[Exposed]` and `[Global]`
(<https://webidl.spec.whatwg.org/#Exposed>).

## Decision

### 1. Scope

In scope: `Worker` with classic and module scripts; script files over
http(s), Blob and `data:` URLs (a `file:` URL throws, as in Chromium);
`DedicatedWorkerGlobalScope` with `postMessage`, `close`,
`importScripts`, `location`, `navigator`, the timers, `fetch`,
`XMLHttpRequest` (also synchronous), Blob URLs and the other APIs of
section 3; messages with transfer; errors; `terminate`; nested workers.

Out of scope: `SharedWorker`, service workers, worklets,
`SharedArrayBuffer` and `Atomics.wait`, `OffscreenCanvas` and
`requestAnimationFrame` in workers, Media Source Extensions in workers,
`FileReaderSync`, `BroadcastChannel`, `WebSocket` (both since M27, ADR 0072), Content Security
Policy (swb has none, so `worker-src` does nothing).

Amended: `OffscreenCanvas` with a 2D context is in workers since ADR
0167; `requestAnimationFrame`, the rendering updates of a worker,
canvases with a placeholder element and WebGL (a GPU channel for each
worker) since ADR 0183 section 3.

### 2. One thread and one runtime per worker

Each worker has an operating system thread (`swb-worker-N`, 16 MiB
stack) with a `ScriptRuntime` that the thread makes and drops. The
runtime has one realm, whose global object is a
`DedicatedWorkerGlobalScope`. No object of one runtime can point into
another one: the types of `js` do not allow it.

The alternatives:

- *Several workers on one thread* would let one endless worker stop the
  others, which Anubis's workers would do.
- *A pool of threads with a fixed size* has the same problem when all its
  workers run endless tasks, and saves only 1 ms per worker.
- *A process per worker* protects against crashes, which safe Rust
  already excludes for this code, and needs a serialized protocol for
  everything in section 5.

### 3. The worker global

**Generator.** `swb-webidl` reads `[Exposed]` completely. An interface is
exposed in `Window`, in `DedicatedWorker` or in both (`Worker` and `*`
include `DedicatedWorker`). Each entry of the generated list `GLOBALS`
gets its exposure, and `create_interfaces` takes the traits of the realm:

```
RealmTraits { global: Window | DedicatedWorker, secure: bool }
```

and defines only the names that the realm may have. A member with its own
`[Exposed]` or `[SecureContext]` gets a condition in the generated
`define` function. `secure` is for step 4 of M22 (`isSecureContext`,
`crypto.subtle`); until then it is always true. The class ids stay one
list for both globals, so the brand checks and the lazy creation of
interfaces do not change. `init_global` gets one form per `[Global]`
interface.

**Interfaces.** New: `WorkerGlobalScope`, `DedicatedWorkerGlobalScope`,
`WorkerLocation`, `WorkerNavigator`. The IDL files get back the exposures
that swb had cut. Exposed in workers: `EventTarget`, `Event` and its
subclasses without the UI events, `AbortController`, `AbortSignal`,
`DOMException`, `MessageChannel`, `MessagePort`, `Worker`, `Blob`, `File`,
`FileReader`, `FormData`, `Headers`, `Request`, `Response`,
`XMLHttpRequest` and its relatives, `URL`, `URLSearchParams`,
`TextDecoder`, `TextEncoder`, `Crypto`, `Performance` with its entries and
its observer, `ImageData`, `DOMMatrix`, `DOMPoint`, `DOMRect` and their
read-only forms; the streams when they exist (ADR 0058). The case
`worker-own-property-names` has Chromium's list; the test has the names
that swb lacks.

**State without a document.** A worker's runtime uses the same binding
state as a page: one `DocState`, whose `host` is a new `WorkerHost`
(`engine/src/workers/host.rs`). `WorkerHost` implements `EngineHost` with
an empty `Document`, the URL of the script, its origin, and the network
(section 5). So the listeners, handlers, timers, tasks, error reports,
fetches and the module map work without a second implementation. The
natives of the DOM cannot run: their interfaces are not exposed and no
object of their classes exists in the realm. Where the code says "the
window" it means the global object.

The global `this` value, `self` and `globalThis` are the global object;
there is no `WindowProxy`.

Alternative: split `EngineHost` and `DocState` into a part for every
global and a part for documents. That is cleaner, but it changes the type
of the argument of several hundred natives for no effect that a page can
see. If a worker native needs a distinction, it asks the realm's traits.

### 4. Start of a worker

1. `new Worker(url, options)` checks its arguments as now, makes the port
   pair of section 6, and calls `EngineHost::start_worker` with a
   `WorkerStart`: plain data (URL, type, name, credentials, origin, the
   end of the port for the worker, the clock seed, the shared state of
   section 5). For a `blob:` URL the bytes are taken from the store now:
   a URL that is revoked right after the constructor still works, one
   that was revoked before it gives an `error` event (measured).
2. The engine starts the thread, or puts the start in a queue (section
   9). The constructor never waits for the thread.
3. The thread makes the runtime, fetches the script (mode `same-origin`,
   destination `worker`; a failed fetch, an error status, or a MIME type
   that is not JavaScript for http(s) gives a plain `error` event at the
   `Worker`) and runs it. A `data:` URL gives the worker an opaque
   origin.
4. Then the worker's end of the port starts to deliver. For a module it
   starts when the evaluation returns, also if a top-level `await` waits
   (measured: a message sent before that is lost if the listener comes
   after the `await`).

Note from step 3.3 (measured): for a classic script of the same origin
Chromium does not ask for a JavaScript MIME type. Only `image/*`,
`audio/*`, `video/*`, `text/csv`, and other types under `nosniff`, are an
error: the rule of the classic scripts of a page. The charset of the type
(response, Blob, `data:` URL) decodes the script. swb does the same.

Note from step 3.6 (measured): the thread fetches the root of a module
worker as it fetches a classic script (mode `same-origin`, the credentials
of the constructor, a JavaScript type), then the module map of the worker
loads the graph in its loop (mode `cors`, the same credentials). The port
starts when the evaluation returns, also if a top-level `await` waits. A
module that does not load, parse or link gives a plain `Event` at the
`Worker` and ends the worker. Nested workers use the loader, the origin and
the Blob store of their parent, and the runtime of the parent owns them:
its end ends all workers below.

### 5. State that threads share

| State | Now | With workers |
|---|---|---|
| Port hub (`PortHub`, `Registry`) | `Rc`, `RefCell`, `Cell` | one `Arc` per page; the registry behind a `Mutex` |
| Message budget, port counts, page budgets | `Rc<Cell<..>>` | atomic counters in an `Arc`. A budget is taken in one step (compare and swap, as `ByteBudget` does): a test and then an addition would let 128 threads pass the test together |
| Blob URLs | per runtime | one store per agent, behind a `Mutex`: a runtime of the page and the workers that its documents made (a worker resolves the page's URLs and the page the worker's; measured). Runtimes of other origins keep their own store. An entry goes when it is revoked or when the global that made it ends |
| Bytes of a Blob | `Rc<Vec<u8>>` | `Arc<Vec<u8>>` |
| Console buffer | `Rc<RefCell<..>>` | behind a `Mutex`, still the last 1,000 lines |
| Page clock | `Rc<ClockState>` | stays per thread; a `ClockSeed` (mode, start, time zone) makes a clock with the same page time on another thread |
| Loader | owned by the page, one channel of completions | `Loader::handle(sink)` gives a `LoaderHandle` that is `Send`: the same pools, cookie jar and fetcher, its own destination for completions. A handle that outlives the loader does not keep the pool's threads: the loader takes away the only sender of their queue when it goes (step 3.2: a thread that waits for a request does not see a flag). Requests of handles have ids from 2^61 and are in none of the counts that the page reads |

Rules for the locks:

- No code holds a lock while it calls a script, allocates in a script
  heap, charges steps or runs the time check (`tick`, `charge*`,
  `check_time`: in virtual time the check can block, section 10), or takes
  a second lock. A native copies what it needs, as it does now with
  `RefCell`.
- What is dropped under a lock (a message with its charge, a port entry)
  touches only atomic counters.
- A poisoned lock is used as it is (`PoisonError::into_inner`): the data
  has no state that a panic in the middle can break for another thread,
  and a panic is a bug that the log shows.

The cost for a page without workers is an uncontended lock instead of a
`RefCell` borrow. Step 3.2 measures React's use of `MessageChannel` before
and after; the limit is 5 %.

**Ports in flight.** The hub removes ports that travel in a message that
nothing can deliver any more (the sweep, ADR 0031 section 7). Today the
sweep runs only where no record is between serialization and queue. With
several threads that rule cannot hold by position in the code. So the
registry has a set `in_flight`, which is a root of the sweep. A port is in
it whenever it has neither a home nor a place in a queue:

- it enters in the locked step that detaches it from its runtime, and in
  the locked step that takes its message out of a queue for delivery;
- it leaves in the locked step that puts its message into a queue, that
  gives it a home (adoption), or that closes it.

Notes from step 3.2:

- A record that is in no queue belongs to an `OwnedRecord`. Its drop
  closes the ports that no realm adopted.
- Until step 3.3 the stand-in of the workers leaves the ports of its
  messages to the sweep (`abandon_ports`, removed in step 3.3): a page
  could see that they close at once.
- A mail from another thread is due at the later of the sender's time and
  the receiver's now. With the sender's time alone, the late mail of a
  slow thread would run before an earlier arrival.

**Task numbers.** The hub compares the task in which a port closed with
the running task. The counter becomes atomic; each runtime keeps the
number of its own running task. "Closed in an earlier task" then means:
closed before this task started, on whatever thread.

**Network.** A worker's requests do not go through the page's thread:
otherwise a long task of the page would stop the worker's `fetch()`. All
of them (scripts, `importScripts`, `fetch()`, `XMLHttpRequest`) use the
loader's pool for API requests, never the pool of the page's own loads.
The limits of the `fetch()` calls (`document/api_fetches.rs`) become a
type of which each document has one and all workers of a page share one,
with half of the places: at most 4 of the 8 threads, so that workers that
wait for a silent server do not stop the `fetch()` calls of the page.

Note from step 3.5: the workers take turns for the 4 places; a synchronous
request goes before the other requests of its worker. Past the limit of
16,384 waiting requests each worker may still add 128. Requests of workers
that were told to end do not start.

### 6. Messages

The `Worker` object and the worker global each own one end of an
entangled pair of ports in the hub (HTML "outside port" and "inside
port"). This gives the queue, the order, the budget, the transfer of
`ArrayBuffer`s and ports, and the close of both ends without new code. The
only difference to a `MessagePort` is the target of the `message` event.
The outside end delivers from the start, so a message that arrives before
the page has a listener is lost, as in Chromium.

**Delivery to another thread.** The hub knows a mailbox for each runtime
tag. `postMessage` appends the record to the queue of the port, releases
the lock of the hub, and puts a port mail into the mailbox of the port's
home:

- for a runtime of the page, the page's mail queue, as now; a post from
  another thread also wakes the page's loop (`Loader::waker`, which the
  media threads use);
- for a worker, the channel that its loop waits on.

A port mail is a type of its own with plain data (the home, the port's id,
the due time). `Mail` as it is today cannot cross threads, because a
window message can hold an object of a heap; window messages stay on the
page's thread. A mail that arrives where the port no longer lives does
nothing: the runtime that adopts a port asks for a new mail when it starts
the port, as now.

A post does not need the receiver's thread, so messages leave a worker in
the middle of a long task (Anubis's progress).

**Order.** A mail has the page time of the call as its due time. It gets
its sequence number from the receiver when the receiver takes it from the
mailbox. So messages of one sender arrive in their order, and messages of
different threads in the order of their arrival (Chromium has no fixed
order there either).

**Structured clone.** `Blob` and `File` become items of the record (the
bytes are shared, not copied), because Chromium takes them.

**Tasks** (note from step 3.3, measured). Each message of the two ends is a
task from its arrival on. A `MessagePort` gets the task of the next
message after the listener.

### 7. Errors

An exception that the worker does not handle fires `error` at its global
(`onerror` that returns true, or `preventDefault()`, ends it there). Else
the message, URL, line and column go to the owner, as a mail that counts
in the message budget; they fire an `ErrorEvent` at the `Worker`, and if
nothing cancels it, the owner reports the error at its own global. An
unhandled rejection fires `unhandledrejection` in the worker only. A
script that cannot be fetched or parsed as a module fires a plain
`Event`. All measured.

Console lines of a worker go into the page's buffer and the log with the
worker's URL.

Note from step 3.3: the report of an error is an entry in the queue of the
port, not a mail of its own. So it keeps its place among the messages
(measured), and it goes with the port at `terminate()`.

Note from step 3.5: an error of a script of another origin that
`importScripts()` ran is `Script error.` without details for the global,
and whole for the owner (measured). The place of an error has the number of
its classic script (`SourceLocation::script`, the number of ADR 0034
section 4), and code from `eval` and `Function` has that of the script that
made it. The check must not use the URL: code from a string has none.

### 8. The life of a worker

```
queued -> starting -> running -> closing -> ended
```

- **`close()`** sets `closing`: the running task goes to its end and may
  still post messages; no other task runs.
- **`terminate()`** (from the owner) disentangles the outside port, sets
  the stop flag, calls the termination handle and wakes the thread. It
  returns at once. The owner drops everything that the worker still
  sends. The page never waits for a worker's thread. A worker that is
  still in the queue leaves it. The stop flag decides: the worker tests
  it before every task and after every wait, because the interpreter
  clears the request of the termination handle when it ends one run. The
  end of a run by `terminate()` writes nothing to the console.
  Note from step 3.3: the stop flag and the termination handle are one
  state, which no run clears (`TerminationHandle::terminate_always`).
- **The owner's end**: the removal or navigation of the document, the end
  of its runtime (also by the heap limit), or the end of a parent worker
  terminates its workers.
- **The end of the page** terminates all of them and does not join their
  threads. The end of the process ends the threads.
- **The heap limit** in a worker ends that worker alone, with an `error`
  event at the `Worker` and a warning.
- **Garbage collection.** A `Worker` object with a listener for `message`,
  `messageerror` or `error` is a root while its worker runs. One without
  listeners that no script can reach may be collected. Its worker then
  ends when it is idle: no task, no timer, no request and no live port.
  This is a rule of its own for the outside port: the rule of
  `MessagePort` (an enabled port whose partner is in another heap is a
  root) would keep every `Worker` object for ever, because the outside
  port is enabled from the start.

The number of threads, the queue of starts and the flag "the page has
ended" are behind one lock, so that a thread that ends cannot start a
queued worker of a page that is gone. A thread counts until it has ended,
not until `terminate()`, so that a loop of `new Worker` and `terminate`
cannot pile up threads.

### 9. Time, memory and number

**The loop of a worker** takes its mailbox, runs the due tasks, and waits
for the next mail or timer. Each task ends with a microtask checkpoint, as
on the page. It has no rendering update and no idle callbacks. A
synchronous call (`importScripts`, a synchronous `XMLHttpRequest`) waits on
the same channel for its completion and keeps the other mail for later.

**Time.** A worker has no limit for a task and no budget of long tasks (a
mode of `ScriptRuntime` without a deadline; a very large `Duration` in
the present fields would overflow): an endless task costs a core, and
does not stop the page. The limits of the
page (5 s per task, 30 s and 60 s of long tasks) do not count the time of
workers.

| Resource | Limit | Result |
|---|---|---|
| Threads of workers per page, all frames and nested workers together | 128 | further workers wait in a queue, with one warning; they start when a thread ends |
| Workers in the queue | 1,024 | an `error` event at the `Worker`, a warning |
| Depth of nested workers | 16 (the worker of a document is 1) | the same |
| `Worker` objects of all runtimes of a page, also of refused and ended workers | 32,768 (one runtime has at most half as many, by its ports); each holds about 2.6 KiB outside the heaps | the constructor throws `QuotaExceededError` (step 3.6) |
| Script heaps of all workers of a page | 512 MiB, besides the 1 GiB of the page's runtimes | the worker that reaches its limit ends (section 8) |
| Messages that wait | 65,536 per sender as now; 256 MiB for the workers of a page together | dropped, with one warning until none waits, as now |
| Blob URLs | the limits of ADR 0031 for the shared store. A worker of a `data:` URL has an opaque origin: it can neither read nor revoke the URLs of the page (step 3.3) | as now |
| Requests | the limits of one document for all workers of a page together: 256 MiB, 16,384 that wait; 4 that run (section 5) | as now |
| Timers | the limits of one document for all workers of a page together (1 Mi units, 32 MiB of handler code) | as now |

Chromium has none of these limits. It starts 120 workers (measured). What
the script heap does not count is limited for all workers together, as
for frames (ADR 0031 section 11): a limit per worker would multiply by
128.

**The heap share.** Tasks of different workers run at the same time, so a
limit of the kind "what the others leave" (as for frames) would give the
same rest to each of them. Before each task, a worker's limit is its own
size plus the free part of the 512 MiB divided by the number of workers
that run. One worker can take all of it; 100 workers that grow at the same
time stay near the total.

Note from step 3.3: the script of a worker counts in the same 512 MiB,
besides the copy in its heap, from its load to the end of its first run. A
script that does not fit gives an `error` event. Without this, 128 workers
of one large Blob held many copies that no limit counted.

**Cores.** swb does not limit how many workers run at the same time: the
kernel shares the cores. `navigator.hardwareConcurrency` stays 4, so pages
that ask start at most 4. A page with more endless workers than cores
slows itself and the other programs of the machine, as in Chromium. This
is accepted. The hostile case with 128 endless workers measures how the
page responds; a limit on busy workers would be a new decision.

### 10. Virtual time

Tests and `compare --js` run in virtual time, and their results must not
depend on the speed of threads. In virtual time, the page and its workers
therefore run **one at a time, in the order of their page time**:

- Each worker has its own virtual clock, which starts at the page time of
  the constructor and moves with the steps of its scripts, as the page's
  clock does.
- A coordinator on the page's thread knows the time of the next work of
  each worker. The worker with the earliest time gets a *grant*: it may
  run up to the time of the next work of the others (the page included)
  plus 1 ms. The page's thread waits until the worker has nothing more to
  do before that time or has reached it.
- A task that is longer than its grant stops in the middle: the time check
  of the interpreter (every 10,000 steps, 0.05 ms of page time) calls a
  hook that the host sets, `Runtime::set_time_gate`, and the hook blocks
  the thread until the next grant or the stop flag. The number of steps
  decides where it stops, so every run stops at the same place.
- The page runs a task or a frame of the time T, or jumps to T, only when
  no worker has work before T.
- All workers of the page are in one flat table of the coordinator, also
  nested ones. A worker that is queued or starting has work at the time of
  its constructor until it reports for the first time. With equal times
  the page goes first, then the workers in the order of their creation.
- A post sets the next work of the receiver to the time of the post if
  that is earlier, in the same locked step that fills the mailbox, so that
  the page cannot pass a message on its way to an idle worker.
- A grant ends early when its worker makes work for another one before the
  end of the grant (a post, a new worker): at its next time check it waits
  for a new grant.
- A worker in a synchronous call reports that it waits for the network
  before it blocks.
- A mail is due at the time of its sender, or now if the receiver is
  already past it.
- A worker that waits for the network counts as a pending request of the
  page: the clock does not jump. The order of completions that are in
  flight together depends on the network threads, as for the page today.

The cost is that workers do not run in parallel in tests, and that an
endless worker is slow there: one second of page time is 200 million
steps, 2.4 s of real time for the fastest loop and 10 s and more for
typical code. The timeout of the run ends the wait.

In real time there is no gate, and the page's thread never waits for a
worker. "The page is idle" (`wait_until_idle`) then also asks that no
worker has a due task, a message or a request; each worker publishes this
in an atomic counter.

Notes from step 3.4:

- A worker in the queue has no work until it gets a thread: else 128
  endless workers and one more would stop the clock. It starts at the
  page time at which the worker that had the thread ended.
- A terminated worker ends in its turn, not at once: its end closes ports
  and gives its thread away, which a page can see. After the end of the
  page there are no turns.
- A worker gets its answer from the network when the page would wait or
  jump and no other worker waits for an answer, in the order of the
  table. So the order does not depend on the network threads. A page that
  is busy for 100 ms of page time lets the answers through.
- Each wait of the page for a worker has the deadline of the loop that the
  page runs. After it, the page goes on and logs a warning, and the result
  of that run depends on the machine.
- The real cost of an endless worker depends on its code: 0.7 s for one
  second of page time in the fastest loop, 4.6 s in a loop of calls, 85 s
  in the hash of the challenge page (docs/performance.md).
- The order is what does not depend on the machine. The limits of time of
  the scripts (5 s for a task) stay in real time; a test that compares
  values gives longer ones (`AgentLimits::for_tests`).

Notes from step 3.5:

- A `fetch()` does not block its worker. The answers of all requests of all
  workers come when the page would wait and all are there, in the order of
  the table and of the requests.
- While an answer is missing, tasks that run go on for at most 20 ms of
  page time after the first open request, and the page's clock goes with
  them. Else a script that calls `fetch()` would stop after 1 ms until the
  server answers.
- Late answers of `--replay-slow` are due on the clock of the worker.
- The page's clock does not pass the next timer of the page when it goes
  with the tasks of the workers.

### 11. Departures

- The limits of section 9.
- The APIs that section 1 excludes are missing in the worker global.
- The worker's stack is 16 MiB; a deep recursion ends at the limit of the
  interpreter, as on the page.
- A worker whose `Worker` object was collected ends when it is idle.
  Chromium's rule was not measured.
- A `fetch()` of a worker can wait behind 4 others of the page's workers.
- Chromium still fires an `error` event that the worker sent before
  `terminate()`; swb drops it (section 8; step 3.3).
- Chromium has no depth limit for nested workers (24 levels worked); swb
  stops at 16 (step 3.6).
- Chromium has no limit of `Worker` objects; swb throws past 32,768 in a
  page (section 9; step 3.6).
- A Blob or `data:` module needs a JavaScript MIME type, as from the
  network (HTML, measured). An `import()` of one of another type rejects
  with `TypeError` in swb; in a module worker Chromium fires an `error`
  event at the `Worker` instead (measured, step 3.6).
- Two `import()` calls of one URL that is still loading end in either
  order in Chromium; in swb in the order of the calls (step 3.6).
- Chromium gives the requests of a `data:` worker the origin of the page;
  swb follows HTML (an opaque origin; step 3.5).

### 12. Tests

- The 36 probe cases in real time, compared with Chromium's answers
  (`crates/engine/tests/workers.rs`), and the cases without real waiting
  also in virtual time, twice, with equal results.
- The set `workers` of the web platform tests (`just wpt workers`;
  Chromium passes 118) and the worker form of the other sets.
- Unit tests of the shared hub: the existing tests of the ports run
  against it; new ones post, transfer, close and sweep from several
  threads.
- Hostile cases: 128 endless workers while the page answers input;
  2,000 workers in a loop with and without `terminate`; a worker that
  makes itself again and again; message floods in both directions; a
  worker that fills its heap; ports that travel between two workers in a
  circle; a worker blocked in `importScripts` of a server that does not
  answer when the page goes away; 128 workers in synchronous requests to
  a silent server while the page's own `fetch()` must answer; 128 workers
  that post large messages at the same time (the budget holds).
- After the end of a page, no thread of a worker is left (the test waits
  for the count).

### 13. Features

The plan had three features. The shared state and the virtual time are
each large enough for one of their own:

1. The worker global: `[Exposed]` in the generator, the IDL, `WorkerHost`,
   a test that runs a worker realm on the test's thread
   (`implementer-hard`).
2. The shared state of section 5. No change that a page can see
   (`implementer-hard`).
3. The thread: start, messages, errors, `close`, `terminate`, limits, in
   real time. In virtual time the stand-in stays (`implementer-hard`).
4. Virtual time (section 10). The stand-in goes (`implementer-hard`).
5. The network in workers: `importScripts`, `fetch`, `XMLHttpRequest`
   (also synchronous), the shared request limits (`implementer-hard`).
6. Module workers, `import()` in workers, nested workers (`implementer`).
   Features 5 and 6 were one at first (split 2026-12-17).

## Consequences

- A page can use more than one core for scripts for the first time.
- The port hub, the Blob store and the budgets become types that threads
  share. New code in them must follow the lock rules of section 5; the
  compiler checks `Send` and `Sync`, not the order of locks.
- A runtime that ends on its own thread makes "stop the scripts" of a page
  asynchronous: a worker can run for a short time after the page is gone
  (until its next time check, or the end of a long native call). It can
  then reach nothing but its own heap, its requests and the hub.
- The generator can describe a second global. `SharedWorker` or a service
  worker would add a third with the same mechanism.
