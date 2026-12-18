"""Readable streams (M22 step 5.1, ADR 0058): sources that enqueue without end, a `pull` that
never stops, 10,000 nested tees, a `pull` and a `size` function that enqueue synchronously, and
an endless stream that a page iterates and then stops. The queue of a stream counts in the heap
of its runtime (the limit of a page is 512 MiB); the steps of nested tees wait in a list past a
depth of 32, so no page can grow the native stack (ADR 0058 section 2)."""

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
