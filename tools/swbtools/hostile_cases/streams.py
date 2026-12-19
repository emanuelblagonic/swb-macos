"""Streams (M22 steps 5.1 to 5.3, ADR 0058): sources that enqueue without end, a `pull` that
never stops, 10,000 nested tees, a `pull` and a `size` function that enqueue synchronously, an
endless stream that a page iterates and then stops; writes without end into a sink that never
resolves, pipes of endless streams, a pipe of a transform into itself, 10,000 chained
`pipeThrough`, a transform that enqueues without end and a `TextDecoderStream` fed without end;
`text()` of an endless stream and of a queue of 200,000 chunks, bodies that nobody reads, a body
cloned in a loop and `Blob.stream()` of a large Blob (step 5.3).
The queues of the streams count in the heap of their runtime (the limit of a page is 512 MiB);
the steps of nested tees wait in a list past a depth of 32, and pipes go on in microtasks, so no
page can grow the native stack (ADR 0058 section 2)."""

from swbtools.hostile_cases.core import Page, case, doc

JS = ("--js", "--settle-ms", "500")
LONG = ("--js", "--settle-ms", "3000")


def page(script: str) -> Page:
    return Page(doc(f"<p>streams</p><script>{script}</script>"))


@case(
    "A `start` that enqueues objects in an endless loop (the queue has no reader): the queue "
    "counts in the heap, and the runtime reaches the heap limit of 512 MiB and is dropped",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="reached the heap limit",
)
def streams_enqueue_without_end() -> Page:
    return page("new ReadableStream({start(c) { for (;;) c.enqueue({a: 1, b: [1, 2]}); }});")


@case(
    "A `start` that enqueues the number 1 in an endless loop: the loop allocates nothing in "
    "the heap, but the queue counts before it grows, so the runtime reaches the heap limit of "
    "512 MiB without the next, doubled block of the queue (until the review of M22 step 5.1 the "
    "queue grew outside the limit until the time limit of the task)",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="reached the heap limit",
)
def streams_enqueue_numbers_without_end() -> Page:
    return page("new ReadableStream({start(c) { for (;;) c.enqueue(1); }});")


@case(
    "A `pull` that enqueues a chunk of 64 KiB at each call, with a high water mark of Infinity: "
    "the pulls follow one another in microtasks until the buffers no longer fit the heap of 512 "
    "MiB; the `Uint8Array` constructor throws a RangeError, which errors the stream",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="streams pull stopped RangeError",
)
def streams_pull_without_end() -> Page:
    return page(
        "const s = new ReadableStream({pull(c) { c.enqueue(new Uint8Array(65536)); }},"
        " {highWaterMark: Infinity}); s.getReader().closed.catch((e) =>"
        " console.warn('streams pull stopped ' + e.name));"
    )


@case(
    "A `pull` that never returns (an endless loop in the callback): the time limit of the task "
    "ends it, and the page goes on",
    swb_args=JS,
    time_limit_s=15,
    rss_limit_mib=1024,
    expect_log="the time limit was exceeded",
)
def streams_pull_that_never_returns() -> Page:
    return page(
        "const r = new ReadableStream({pull() { for (;;) {} }}).getReader(); r.read();"
        " setTimeout(() => console.warn('streams after pull'), 100);"
    )


@case(
    "10,000 nested tees (a branch of each tee is teed again), then a read of the innermost "
    "branch, chunks, a close and a cancel of every level: the steps past a depth of 32 wait for "
    "the outer ones, and all branches get the chunks",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="streams tees done a,b,true",
)
def streams_10000_nested_tees() -> Page:
    return page(
        "(async () => { let c; const root = new ReadableStream({start(x) { c = x; }});"
        " let s = root; const others = []; for (let i = 0; i < 10000; i++) {"
        " const [a, b] = s.tee(); others.push(b); s = a; }"
        " const r = s.getReader(); const p = r.read(); c.enqueue('a'); c.enqueue('b'); c.close();"
        " const got = [(await p).value, (await r.read()).value, (await r.read()).done];"
        " await Promise.all(others.map((b) => b.cancel('x')));"
        " console.warn('streams tees done ' + got.join()); })()"
        ".catch((e) => console.warn('streams tees failed ' + e));"
    )


@case(
    "10,000 nested tees: the page cancels the second branch of each, then the innermost branch, "
    "whose cancel goes up through 10,000 levels to the source in one call",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="streams cancel chain done",
)
def streams_10000_tees_cancelled() -> Page:
    return page(
        "(async () => { let reason; const root = new ReadableStream({cancel(r) { reason = r; }});"
        " let s = root; const pairs = []; for (let i = 0; i < 10000; i++) {"
        " const [a, b] = s.tee(); pairs.push(b); s = a; }"
        " for (const b of pairs) b.cancel('out'); await s.cancel('in');"
        " console.warn('streams cancel chain done ' + Array.isArray(reason)); })()"
        ".catch((e) => console.warn('streams cancel chain failed ' + e));"
    )


@case(
    "A `pull` that enqueues synchronously many times at each call and a reader that reads in a "
    "loop, 200,000 chunks: no recursion, the chunks arrive in order",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="streams sync pull 200000",
)
def streams_pull_enqueues_synchronously() -> Page:
    return page(
        "(async () => { let n = 0; const s = new ReadableStream({pull(c) {"
        " for (let i = 0; i < 100; i++) c.enqueue(n++); if (n >= 200000) c.close(); }});"
        " const r = s.getReader(); let count = 0, ok = true;"
        " for (;;) { const {value, done} = await r.read(); if (done) break;"
        " if (value !== count) ok = false; count++; }"
        " console.warn('streams sync pull ' + (ok ? count : 'out of order')); })();"
    )


@case(
    "A `size` function that enqueues into its own stream and reads from it: each level of the "
    "recursion is a call of a script, so the engine's limit of nested calls ends it with a "
    "RangeError, which errors the stream",
    swb_args=JS,
    time_limit_s=15,
    rss_limit_mib=1024,
    expect_log="streams size recursion errored",
)
def streams_size_that_enqueues() -> Page:
    return page(
        "let c; const s = new ReadableStream({start(x) { c = x; }},"
        " {size(chunk) { c.enqueue(chunk + 1); return 1; }});"
        " try { c.enqueue(0); } catch (e) { }"
        " s.getReader().closed.catch((e) => console.warn('streams size recursion errored '"
        " + e.name));"
    )


@case(
    "Async iteration of an endless stream (a `pull` that enqueues a chunk at each call) that the "
    "page stops after 100,000 chunks with `break`: the stream is canceled and unlocked",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="streams iteration stopped 100000 false",
)
def streams_endless_iteration_stopped() -> Page:
    return page(
        "(async () => { let n = 0, cancelled = false;"
        " const s = new ReadableStream({pull(c) { c.enqueue(n++); },"
        " cancel() { cancelled = true; }});"
        " let seen = 0; for await (const v of s) { if (++seen === 100000) break; }"
        " console.warn('streams iteration stopped ' + seen + ' ' + s.locked"
        " + (cancelled ? '' : ' not cancelled')); })();"
    )


@case(
    "100,000 streams with readers, tees and pending reads that the page drops at once: the "
    "collector frees them, and the memory stays low",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="streams dropped done",
)
def streams_dropped_in_a_loop() -> Page:
    return page(
        "(async () => { for (let round = 0; round < 10; round++) {"
        " for (let i = 0; i < 10000; i++) { const s = new ReadableStream({pull() {}});"
        " const [a, b] = s.tee(); a.getReader().read(); b.values().next(); }"
        " await new Promise((f) => setTimeout(f, 0)); }"
        " console.warn('streams dropped done'); })();"
    )


@case(
    "A pipe of an endless stream (a `pull` that enqueues 64 KiB at each call) into a sink whose "
    "`write` never resolves: the pipe stops at the destination's back pressure, so the memory "
    "stays low and the page goes on",
    swb_args=JS,
    time_limit_s=15,
    rss_limit_mib=1024,
    expect_log="streams stalled pipe waits 1",
)
def streams_pipe_into_stalled_sink() -> Page:
    return page(
        "let writes = 0; new ReadableStream({pull(c) { c.enqueue(new Uint8Array(65536)); }})"
        ".pipeTo(new WritableStream({write() { writes++; return new Promise(() => {}); }}));"
        " setTimeout(() => console.warn('streams stalled pipe waits ' + writes), 200);"
    )


@case(
    "A page that writes `1` without end into a sink whose `write` never resolves, ignoring "
    "`ready`: the write requests and the queue of the controller count in the heap as they grow, "
    "and the runtime reaches the heap limit of 512 MiB",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="reached the heap limit",
)
def streams_write_without_end() -> Page:
    return page(
        "const w = new WritableStream({write() { return new Promise(() => {}); }}).getWriter();"
        " for (;;) w.write(1);"
    )


@case(
    "A transform whose `transform` enqueues the number 1 in an endless loop (a readable high "
    "water mark of 1, so that the transform runs without a reader): the loop allocates "
    "nothing in the heap, but the queue of the readable side counts before it grows, so the "
    "runtime reaches the heap limit of 512 MiB",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="reached the heap limit",
)
def streams_transform_enqueues_without_end() -> Page:
    return page(
        "const t = new TransformStream({transform(chunk, c) { for (;;) c.enqueue(1); }},"
        " undefined, {highWaterMark: 1}); t.writable.getWriter().write(0);"
    )


@case(
    "The readable side of a transform piped into its own writable side, with a chunk that "
    "`start` enqueues and a readable high water mark of 1 (with the default of 0 the pipe waits "
    "for back pressure for ever, as in Chromium): the chunk goes round in microtasks without "
    "end, the time limit of the task ends it, and the page goes on",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log=("the time limit was exceeded", "streams after self pipe"),
)
def streams_pipe_into_itself() -> Page:
    return page(
        "const t = new TransformStream({start(c) { c.enqueue('x'); }}, undefined,"
        " {highWaterMark: 1});"
        " t.readable.pipeTo(t.writable); setTimeout(() => console.warn('streams after self"
        " pipe'), 100);"
    )


@case(
    "10,000 chained `pipeThrough` of identity transforms, 100 chunks through all of them, then a "
    "cancel at the end that goes back to the source: the pipes go on in microtasks, so nothing "
    "nests",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="streams pipe chain 100 x",
)
def streams_10000_chained_pipe_through() -> Page:
    return page(
        "(async () => { let c; let reason; let s = new ReadableStream({start(x) { c = x; },"
        " cancel(r) { reason = r; }}); for (let i = 0; i < 10000; i++)"
        " s = s.pipeThrough(new TransformStream()); const r = s.getReader();"
        " for (let i = 0; i < 100; i++) c.enqueue(i); let n = 0;"
        " for (let i = 0; i < 100; i++) { const {value} = await r.read(); if (value === i) n++; }"
        " await r.cancel('x'); while (reason === undefined) await new Promise((f) =>"
        " setTimeout(f, 0));"
        " console.warn('streams pipe chain ' + n + ' ' + reason); })()"
        ".catch((e) => console.warn('streams pipe chain failed ' + e));"
    )


@case(
    "A `TextDecoderStream` that the page feeds without end with chunks of 64 KiB and that nobody "
    "reads: the writes wait in the queue of the writable side, which counts in the heap, and the "
    "runtime reaches the heap limit of 512 MiB",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="reached the heap limit",
)
def streams_text_decoder_fed_without_end() -> Page:
    return page(
        "const w = new TextDecoderStream().writable.getWriter(); const chunk = new"
        " Uint8Array(65536);"
        " for (;;) w.write(chunk);"
    )


@case(
    "A `TextDecoderStream` that a pipe feeds without end from a `pull` while a reader takes the "
    "strings: the decoder carries the split sequences, and the page reads 2,000 chunks and stops",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="streams decoder read 2000",
)
def streams_text_decoder_endless_pipe() -> Page:
    return page(
        "(async () => { const bytes = new TextEncoder().encode('h\\u00e9llo \\u{1F499} ');"
        " let i = 0; const src = new ReadableStream({pull(c) { c.enqueue(bytes.slice(i % 3, i %"
        " 3 + 5));"
        " c.enqueue(bytes.slice(i % 3 + 5)); i++; }}); const r = src.pipeThrough(new"
        " TextDecoderStream())"
        ".getReader(); let n = 0; for (; n < 2000; n++) await r.read(); await r.cancel();"
        " console.warn('streams decoder read ' + n); })()"
        ".catch((e) => console.warn('streams decoder failed ' + e));"
    )


@case(
    "10,000 pipes whose signals are the signals of the controllers of the destinations of the "
    "pipes before them: one abort goes through all of them in microtasks",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="streams signal chain 10000",
)
def streams_10000_chained_signals() -> Page:
    return page(
        "(async () => { let first; const head = new WritableStream({start(c) { first = c; }});"
        " let signal = first.signal; let last; let aborted = 0;"
        " for (let i = 0; i < 10000; i++) { let ctl;"
        " const ws = new WritableStream({start(c) { ctl = c; }, abort() { aborted++; }});"
        " new ReadableStream().pipeTo(ws, {signal}).catch(() => {}); signal = ctl.signal; last ="
        " ctl; }"
        " await new Promise((f) => setTimeout(f, 0)); head.abort('x');"
        " while (!last.signal.aborted) await new Promise((f) => setTimeout(f, 0));"
        " await new Promise((f) => setTimeout(f, 0));"
        " console.warn('streams signal chain ' + aborted); })()"
        ".catch((e) => console.warn('streams signal chain failed ' + e));"
    )


@case(
    "`text()` of a response whose stream is endless (a `pull` that enqueues 64 KiB at each call): "
    "the collected bytes count in the heap before they grow, so the read ends at the heap limit "
    "of 512 MiB (M22 step 5.3), not at the memory limit of the machine",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="reached the heap limit",
)
def streams_text_of_endless_stream() -> Page:
    return page(
        "new Response(new ReadableStream({pull(c) { c.enqueue(new Uint8Array(65536)); }})).text();"
    )


@case(
    "`text()` of a response whose stream has a queue of 200,000 chunks that is already there: "
    "the read goes in a loop, not by recursion, so the native stack does not grow",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="streams queued text 200000",
)
def streams_text_of_a_long_queue() -> Page:
    return page(
        "(async () => { const s = new ReadableStream({start(c) {"
        " for (let i = 0; i < 200000; i++) c.enqueue(new Uint8Array(1)); c.close(); }},"
        " {highWaterMark: Infinity}); const t = await new Response(s).text();"
        " console.warn('streams queued text ' + t.length); })();"
    )


@case(
    "20,000 responses whose bodies nobody reads, half of them with a stream that a page made "
    "with `body`, and 20,000 `text()` reads of streams that never end, all dropped at once: the "
    "collector frees them (a read waits for nothing that holds it)",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="streams bodies done",
)
def streams_bodies_nobody_reads() -> Page:
    return page(
        "(async () => { for (let round = 0; round < 10; round++) {"
        " for (let i = 0; i < 2000; i++) { const r = new Response('x'.repeat(1000));"
        " if (i % 2) r.body; new Response(new ReadableStream({pull() {}})).text(); }"
        " await new Promise((f) => setTimeout(f, 0)); }"
        " console.warn('streams bodies done'); })();"
    )


@case(
    "A body that is cloned in a loop: 10,000 clones in a chain of a response without a stream "
    "(they share the bytes), and 10,000 clones in a chain of a response with a stream (each "
    "clone tees the stream of the one before, 10,000 nested tees), then a read of the last",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="streams clones 5 5",
)
def streams_body_cloned_in_a_loop() -> Page:
    return page(
        "(async () => { let a = new Response('hello');"
        " for (let i = 0; i < 10000; i++) a = a.clone();"
        " let b = new Response('hello'); b.body; for (let i = 0; i < 10000; i++) b = b.clone();"
        " const [x, y] = [await a.text(), await b.text()];"
        " console.warn('streams clones ' + x.length + ' ' + y.length); })();"
    )


@case(
    "`Blob.stream()` of the largest Blob (63 MiB) read to the end in chunks of 64 KiB, with a "
    "reader and with `text()` of a response: the chunks are made as they are read",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1536,
    expect_log="streams blob 66060288 1008 66060288",
)
def streams_blob_stream_large() -> Page:
    return page(
        "(async () => { const blob = new Blob([new Uint8Array(63 << 20)]);"
        " const r = blob.stream().getReader(); let n = 0, chunks = 0;"
        " for (;;) { const {done, value} = await r.read(); if (done) break; n += value.byteLength;"
        " chunks++; }"
        " const m = (await new Response(blob.stream()).arrayBuffer()).byteLength;"
        " console.warn('streams blob ' + n + ' ' + chunks + ' ' + m); })();"
    )
